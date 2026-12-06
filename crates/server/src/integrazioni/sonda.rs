//! `GET /api/v1/integrazioni/n8n`: stato del collegamento, per la sezione Automazioni.
//! La sonda non registra il corpo delle risposte.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use super::FLUSSI;
use crate::errore_http::RisHttp;
use crate::stato::Stato;

pub async fn stato(State(s): State<Stato>) -> RisHttp<Value> {
    Ok(Json(riassunto(&s).await))
}

async fn riassunto(s: &Stato) -> Value {
    let cfg = s.ponte.config();
    let n8n = match &cfg.n8n_url {
        Some(url) => {
            let (ok, motivo) = sonda_n8n(s.ponte.http(), url).await;
            json!({
                "configurato": true,
                "raggiungibile": ok,
                "motivo": motivo,
                "editor": cfg.n8n_percorso,
            })
        }
        None => json!({
            "configurato": false,
            "raggiungibile": null,
            "motivo": null,
            "editor": cfg.n8n_percorso,
        }),
    };
    let chiave = cfg.waha_chiave.as_ref().map(|c| c.esponi().to_string());
    let waha = match &cfg.waha_url {
        Some(url) => {
            let (ok, motivo) =
                chiedi(s.ponte.http(), &format!("{url}/ping"), chiave.as_deref()).await;
            json!({
                "configurato": true,
                "raggiungibile": ok,
                "motivo": motivo,
            })
        }
        None => json!({ "configurato": false, "raggiungibile": null, "motivo": null }),
    };
    let ultimo = s.ponte.ultimo().map(|e| {
        json!({
            "ricevuto_ms": e.ricevuto_ms,
            "evento": e.evento,
            "sessione": e.sessione,
            "da": e.da,
            "lunghezza": e.lunghezza,
            "proprio": e.proprio,
            "ignorato": e.ignorato,
            "inoltrato_n8n": e.inoltrato_n8n,
            "inoltrato_assistente": e.inoltrato_assistente,
            "errore": e.errore,
        })
    });
    let flussi: Vec<Value> = FLUSSI
        .iter()
        .map(|f| {
            json!({
                "id": f.id,
                "nome": f.nome,
                "file": f.file,
                "webhook": f.webhook,
            })
        })
        .collect();
    json!({
        "n8n": n8n,
        "waha": waha,
        "segreto_webhook": cfg.waha_segreto.is_some(),
        "assistente": cfg.waha_assistente,
        "webhook_n8n": cfg.webhook_n8n().is_some(),
        "ultimo_evento": ultimo,
        "flussi": flussi,
    })
}

async fn sonda_n8n(http: &reqwest::Client, base: &str) -> (bool, Option<String>) {
    let (ok, motivo) = chiedi(http, &format!("{base}/healthz"), None).await;
    if ok {
        return (true, None);
    }
    if motivo.as_deref() == Some("http_404") {
        return chiedi(http, &format!("{base}/n8n/healthz"), None).await;
    }
    (ok, motivo)
}

async fn chiedi(http: &reqwest::Client, url: &str, chiave: Option<&str>) -> (bool, Option<String>) {
    let mut req = http.get(url);
    if let Some(k) = chiave {
        req = req.header("X-Api-Key", k);
    }
    match tokio::time::timeout(Duration::from_secs(2), req.send()).await {
        Ok(Ok(r)) if r.status().is_success() => (true, None),
        Ok(Ok(r)) => (false, Some(format!("http_{}", r.status().as_u16()))),
        Ok(Err(_)) => (false, Some("rete".into())),
        Err(_) => (false, Some("tempo".into())),
    }
}
