//! Webhook WAHA e stato di n8n: segreto, HMAC, inoltro, assistente.

mod comune;

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::Request;
use comune::*;
use xbot_server::integrazioni::Integrazioni;

const CORPO_VETTORE: &str = r#"{"event":"message","session":"default","engine":"WEBJS"}"#;
const HMAC_VETTORE: &str = "208f8a55dde9e05519e898b10b89bf0d0b3b0fdf11fdbf09b6b90476301b98d8097c462b2b17a6ce93b6b47a136cf2e78a33a63f6752c2c1631777076153fa89";

fn ponte(segreto: &str, webhook: Option<String>, assistente: Option<String>) -> Integrazioni {
    Integrazioni::da_valori(xbot_server::integrazioni::ValoriIntegrazioni {
        waha_segreto: Some(segreto.into()),
        waha_url: Some("http://127.0.0.1:1".into()),
        waha_chiave: None,
        n8n_url: None,
        n8n_webhook_url: webhook,
        n8n_percorso: None,
        waha_assistente: assistente,
        includi_propri: None,
    })
    .unwrap()
}

async fn n8n_finto() -> (String, Arc<Mutex<Vec<u8>>>) {
    let ricevuti = Arc::new(Mutex::new(Vec::new()));
    let copia = ricevuti.clone();
    let app = axum::Router::new().route(
        "/webhook/waha-messaggio",
        axum::routing::post(move |body: Bytes| {
            let copia = copia.clone();
            async move {
                copia.lock().unwrap().extend_from_slice(&body);
                StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (
        format!("http://127.0.0.1:{port}/webhook/waha-messaggio"),
        ricevuti,
    )
}

async fn post(p: &Prova, corpo: &str, header: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut r = Request::builder()
        .method("POST")
        .uri("/api/v1/integrazioni/waha/webhook")
        .header(header::CONTENT_TYPE, "application/json");
    for (k, v) in header {
        r = r.header(*k, *v);
    }
    let req = r.body(Body::from(corpo.to_string())).unwrap();
    let risp = p.app.clone().oneshot(req).await.unwrap();
    let stato = risp.status();
    let byte = risp.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&byte).unwrap_or(Value::Null);
    (stato, v)
}

#[tokio::test]
async fn senza_segreto_il_webhook_e_spento() {
    let p = prova(5).await;
    let (s, v) = post(&p, CORPO_VETTORE, &[]).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    assert_eq!(v["errore"]["codice"], "integrazione_non_configurata");
}

#[tokio::test]
async fn hmac_e_chiave_inoltrano_a_n8n_e_lo_stato_e_protetto() {
    let p = prova(5).await;
    let (url, ricevuti) = n8n_finto().await;
    p.stato
        .ponte
        .imposta(ponte("my-secret-key", Some(url), None));

    let (s, v) = post(&p, CORPO_VETTORE, &[("x-api-key", "sbagliata")]).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["errore"]["codice"], "non_autorizzato");

    let (s, v) = post(
        &p,
        CORPO_VETTORE,
        &[
            ("x-webhook-hmac", HMAC_VETTORE),
            ("x-webhook-hmac-algorithm", "sha512"),
        ],
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["accettato"], true);
    assert_eq!(v["inoltrato_n8n"], true);
    assert_eq!(v["inoltrato_assistente"], false);
    let corpo = ricevuti.lock().unwrap().clone();
    assert_eq!(corpo, CORPO_VETTORE.as_bytes());

    let altro = r#"{"event":"session.status","session":"default"}"#;
    ricevuti.lock().unwrap().clear();
    let (s, v) = post(&p, altro, &[("x-api-key", "my-secret-key")]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["ignorato"], "evento");
    assert!(ricevuti.lock().unwrap().is_empty());

    let proprio =
        r#"{"event":"message","session":"default","payload":{"fromMe":true,"body":"io"}}"#;
    let (s, v) = post(&p, proprio, &[("x-api-key", "my-secret-key")]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["accettato"], false);
    assert_eq!(v["ignorato"], "proprio");

    let (s, v, _) = p
        .chiama("GET", "/api/v1/integrazioni/n8n", None, None)
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
    let c = p.entra().await;
    let (s, v, _) = p
        .chiama("GET", "/api/v1/integrazioni/n8n", None, Some(&c))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["segreto_webhook"], true);
    assert_eq!(v["waha"]["raggiungibile"], false);
    assert_eq!(v["ultimo_evento"]["ignorato"], "proprio");
    assert_eq!(v["ultimo_evento"]["lunghezza"], 2);
    assert!(v["ultimo_evento"]["errore"].is_null());
    let flussi = v["flussi"].as_array().unwrap();
    assert_eq!(flussi.len(), 2);
    assert_eq!(flussi[0]["id"], "waha-messaggio");
    assert_eq!(flussi[1]["webhook"], "/webhook/manda-whatsapp");
    assert!(!v.to_string().contains("my-secret-key"));
}

#[tokio::test]
async fn il_messaggio_arriva_alla_sessione_whatsapp() {
    let p = prova(5).await;
    let c = p.entra().await;
    let (aid, _sid) = p.sessione(&c).await;
    p.stato
        .ponte
        .imposta(ponte("chiave-di-prova", None, Some(aid)));
    let corpo = r#"{"event":"message","session":"default","payload":{"id":"m1","from":"390000000000@c.us","fromMe":false,"body":"ciao dal telefono"}}"#;
    let (s, v) = post(&p, corpo, &[("x-api-key", "chiave-di-prova")]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["inoltrato_assistente"], true);
    assert_eq!(v["inoltrato_n8n"], false);
    let sid: String =
        p.db.con(|conn| {
            Ok(conn
                .query_row(
                    "SELECT id FROM sessione WHERE titolo = 'WhatsApp'",
                    [],
                    |r| r.get(0),
                )
                .unwrap())
        })
        .unwrap();
    let righe = p.righe(&c, &sid, 0).await;
    let testo = righe.to_string();
    assert!(testo.contains("ciao dal telefono"), "{testo}");
    assert!(testo.contains("390000000000@c.us"), "{testo}");
    assert!(!testo.contains("chiave-di-prova"), "{testo}");
}
