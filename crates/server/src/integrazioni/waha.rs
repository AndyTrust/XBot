//! Webhook di WAHA: `POST /api/v1/integrazioni/waha/webhook`.
//!
//! WAHA firma il corpo grezzo con HMAC-SHA512 (`X-Webhook-Hmac`, algoritmo `sha512`)
//! se `WHATSAPP_HOOK_HMAC_KEY` è impostata. In alternativa, o insieme, manda un header
//! scelto da noi con `WHATSAPP_HOOK_CUSTOM_HEADERS` (qui `X-Api-Key`).
//! Il segreto è `XBOT_WAHA_SEGRETO`, lo stesso valore delle due variabili di WAHA.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha512;
use xbot_core::{Codice, Errore, ora_ms};

use super::{Integrazioni, UltimoEvento, esadecimale, uguale};
use crate::errore_http::RisHttp;
use crate::stato::Stato;

type HmacSha512 = Hmac<Sha512>;

#[derive(Debug, Clone)]
pub(crate) struct EventoWaha {
    pub evento: String,
    pub sessione: String,
    pub proprio: bool,
    pub id_messaggio: String,
    pub da: String,
    pub partecipante: String,
    pub testo: String,
    pub ha_media: bool,
}

pub(crate) enum EsitoEvento {
    Messaggio(EventoWaha),
    Ignorato {
        ev: EventoWaha,
        motivo: &'static str,
    },
    NonValido(&'static str),
}

pub(crate) fn firma(segreto: &str, corpo: &[u8]) -> Option<String> {
    let mut mac = HmacSha512::new_from_slice(segreto.as_bytes()).ok()?;
    mac.update(corpo);
    Some(esadecimale(&mac.finalize().into_bytes()))
}

pub(crate) fn autentica(
    segreto: &str,
    hmac_hdr: Option<&str>,
    algoritmo: Option<&str>,
    api_key: Option<&str>,
    corpo: &[u8],
) -> bool {
    let atteso = firma(segreto, corpo).unwrap_or_default();
    let algo_ok = algoritmo
        .map(|a| a.eq_ignore_ascii_case("sha512"))
        .unwrap_or(true);
    let hmac_ok = algo_ok
        && hmac_hdr
            .map(|h| uguale(&atteso, &h.to_ascii_lowercase()))
            .unwrap_or(false);
    let chiave_ok = api_key.map(|k| uguale(segreto, k)).unwrap_or(false);
    hmac_ok || chiave_ok
}

pub(crate) fn valida(v: &Value, includi_propri: bool) -> EsitoEvento {
    let Some(evento) = v.get("event").and_then(|e| e.as_str()) else {
        return EsitoEvento::NonValido("manca event");
    };
    if evento != "message" {
        return EsitoEvento::Ignorato {
            ev: EventoWaha {
                evento: evento.to_string(),
                sessione: testo_di(v, "session"),
                proprio: false,
                id_messaggio: String::new(),
                da: String::new(),
                partecipante: String::new(),
                testo: String::new(),
                ha_media: false,
            },
            motivo: "evento",
        };
    }
    let payload = v.get("payload").cloned().unwrap_or_else(|| json!({}));
    if !payload.is_object() {
        return EsitoEvento::NonValido("payload non è un oggetto");
    }
    let ev = evento_messaggio(v, &payload);
    if ev.proprio && !includi_propri {
        return EsitoEvento::Ignorato {
            ev,
            motivo: "proprio",
        };
    }
    EsitoEvento::Messaggio(ev)
}

fn evento_messaggio(v: &Value, payload: &Value) -> EventoWaha {
    EventoWaha {
        evento: "message".into(),
        sessione: testo_di(v, "session"),
        proprio: payload
            .get("fromMe")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        id_messaggio: id_messaggio(payload),
        da: testo_di(payload, "from"),
        partecipante: testo_di(payload, "participant"),
        testo: testo_di(payload, "body"),
        ha_media: payload
            .get("hasMedia")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
    }
}

fn testo_di(v: &Value, chiave: &str) -> String {
    v.get(chiave)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

fn id_messaggio(p: &Value) -> String {
    match p.get("id") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(m)) => m
            .get("_serialized")
            .or_else(|| m.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

fn intestazione(h: &HeaderMap, nome: &str) -> Option<String> {
    h.get(nome)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub async fn webhook(State(s): State<Stato>, headers: HeaderMap, body: Bytes) -> RisHttp<Value> {
    let cfg = s.ponte.config();
    let Some(segreto) = cfg.waha_segreto.as_ref() else {
        return Err(Errore::nuovo(
            Codice::IntegrazioneNonConfigurata,
            "manca XBOT_WAHA_SEGRETO",
        )
        .into());
    };
    let ok = autentica(
        segreto.esponi(),
        intestazione(&headers, "x-webhook-hmac").as_deref(),
        intestazione(&headers, "x-webhook-hmac-algorithm").as_deref(),
        intestazione(&headers, "x-api-key").as_deref(),
        &body,
    );
    if !ok {
        tracing::warn!(lunghezza = body.len(), "webhook waha rifiutato");
        return Err(Errore::nuovo(Codice::NonAutorizzato, "segreto del webhook non valido").into());
    }
    let valore: Value =
        serde_json::from_slice(&body).map_err(|_| Errore::non_valida("corpo JSON non valido"))?;
    match valida(&valore, cfg.includi_propri) {
        EsitoEvento::NonValido(t) => Err(Errore::non_valida(t).into()),
        EsitoEvento::Ignorato { ev, motivo } => {
            let nome = ev.evento.clone();
            registra(&s, &ev, Some(motivo), false, false, None);
            tracing::info!(evento = %nome, motivo, lunghezza = ev.testo.len(), "webhook waha ignorato");
            Ok(Json(risposta(false, &nome, Some(motivo), false, false)))
        }
        EsitoEvento::Messaggio(ev) => gestisci(s, cfg, ev, &body).await,
    }
}

async fn gestisci(s: Stato, cfg: Integrazioni, ev: EventoWaha, corpo: &[u8]) -> RisHttp<Value> {
    let url = cfg.webhook_n8n();
    let assistente = cfg.waha_assistente.clone();
    let ha_n8n = url.is_some();
    if !ha_n8n && assistente.is_none() {
        return Err(Errore::nuovo(
            Codice::IntegrazioneNonConfigurata,
            "manca XBOT_N8N_URL o XBOT_WAHA_ASSISTENTE",
        )
        .into());
    }
    tracing::info!(
        evento = %ev.evento,
        lunghezza = ev.testo.len(),
        proprio = ev.proprio,
        "webhook waha"
    );
    let (inoltrato_n8n, errore_n8n) = match url {
        Some(url) => match inoltra_n8n(s.ponte.http(), &url, corpo).await {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        },
        None => (false, None),
    };
    let (inoltrato_assistente, errore_assistente) = match assistente {
        Some(id) => match super::assistente::inoltra(&s, &id, &ev, corpo).await {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        },
        None => (false, None),
    };
    let errore = match (&errore_n8n, &errore_assistente) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (Some(a), None) => Some(a.clone()),
        (None, Some(b)) => Some(b.clone()),
        (None, None) => None,
    };
    registra(
        &s,
        &ev,
        None,
        inoltrato_n8n,
        inoltrato_assistente,
        errore.clone(),
    );
    // Se n8n era il destinatario e non ha preso l'evento, WAHA riprova.
    // Un assistente che fallisce da solo, senza n8n, fa lo stesso.
    // Se n8n ha già preso l'evento, 200: un nuovo tentativo lo ripeterebbe.
    let da_riprovare = errore_n8n.is_some() || (!ha_n8n && errore_assistente.is_some());
    if da_riprovare {
        return Err(Errore::nuovo(
            Codice::InoltroFallito,
            errore.unwrap_or_else(|| "inoltro non riuscito".into()),
        )
        .into());
    }
    Ok(Json(risposta(
        true,
        &ev.evento,
        None,
        inoltrato_n8n,
        inoltrato_assistente,
    )))
}

fn registra(
    s: &Stato,
    ev: &EventoWaha,
    ignorato: Option<&str>,
    inoltrato_n8n: bool,
    inoltrato_assistente: bool,
    errore: Option<String>,
) {
    s.ponte.registra(UltimoEvento {
        ricevuto_ms: ora_ms(),
        evento: ev.evento.clone(),
        sessione: ev.sessione.chars().take(64).collect(),
        da: ev.da.chars().take(64).collect(),
        lunghezza: ev.testo.len(),
        proprio: ev.proprio,
        ignorato: ignorato.map(str::to_string),
        inoltrato_n8n,
        inoltrato_assistente,
        errore,
    });
}

async fn inoltra_n8n(http: &reqwest::Client, url: &str, corpo: &[u8]) -> Result<(), String> {
    let inviato = http
        .post(url)
        .header("content-type", "application/json")
        .body(corpo.to_vec())
        .send()
        .await;
    match inviato {
        Ok(r) if r.status().is_success() => Ok(()),
        Ok(r) => {
            let codice = r.status().as_u16();
            tracing::warn!(codice, "n8n ha rifiutato l'evento");
            Err(format!("n8n ha risposto {codice}"))
        }
        Err(e) => {
            tracing::warn!(errore = %e, "n8n non raggiungibile");
            Err("n8n non raggiungibile".into())
        }
    }
}

fn risposta(
    accettato: bool,
    evento: &str,
    ignorato: Option<&str>,
    inoltrato_n8n: bool,
    inoltrato_assistente: bool,
) -> Value {
    json!({
        "accettato": accettato,
        "evento": evento,
        "ignorato": ignorato,
        "inoltrato_n8n": inoltrato_n8n,
        "inoltrato_assistente": inoltrato_assistente,
    })
}

#[cfg(test)]
mod prove {
    use super::*;

    const CORPO: &str = r#"{"event":"message","session":"default","engine":"WEBJS"}"#;
    /// Il vettore pubblicato da WAHA (corpo `CORPO`, chiave `my-secret-key`).
    const VETTORE_WAHA: &str = "208f8a55dde9e05519e898b10b89bf0d0b3b0fdf11fdbf09b6b90476301b98d8097c462b2b17a6ce93b6b47a136cf2e78a33a63f6752c2c1631777076153fa89";

    #[test]
    fn hmac_coincide_con_il_vettore_di_waha() {
        let firma = firma("my-secret-key", CORPO.as_bytes()).unwrap();
        assert_eq!(firma, VETTORE_WAHA);
        assert!(autentica(
            "my-secret-key",
            Some(VETTORE_WAHA),
            Some("sha512"),
            None,
            CORPO.as_bytes(),
        ));
        assert!(autentica(
            "my-secret-key",
            Some(&VETTORE_WAHA.to_ascii_uppercase()),
            None,
            None,
            CORPO.as_bytes(),
        ));
        assert!(!autentica(
            "my-secret-key",
            Some(VETTORE_WAHA),
            Some("sha256"),
            None,
            CORPO.as_bytes(),
        ));
        assert!(!autentica(
            "altra-chiave",
            Some(VETTORE_WAHA),
            Some("sha512"),
            None,
            CORPO.as_bytes(),
        ));
        assert!(autentica(
            "my-secret-key",
            None,
            None,
            Some("my-secret-key"),
            CORPO.as_bytes(),
        ));
        assert!(!autentica(
            "my-secret-key",
            None,
            None,
            Some("sbagliata"),
            CORPO.as_bytes(),
        ));
        assert!(!autentica(
            "my-secret-key",
            None,
            None,
            None,
            CORPO.as_bytes()
        ));
    }

    #[test]
    fn valida_solo_i_messaggi_degli_altri() {
        let v = serde_json::json!({
            "event": "message",
            "session": "default",
            "payload": { "id": "abc", "from": "111@c.us", "fromMe": false, "body": "ciao", "hasMedia": false }
        });
        match valida(&v, false) {
            EsitoEvento::Messaggio(e) => {
                assert_eq!(e.testo, "ciao");
                assert_eq!(e.da, "111@c.us");
                assert!(!e.proprio);
            }
            _ => panic!("atteso un messaggio"),
        }
        let proprio = serde_json::json!({"event":"message","payload":{"fromMe":true,"body":"io"}});
        match valida(&proprio, false) {
            EsitoEvento::Ignorato {
                motivo: "proprio",
                ev,
            } => assert_eq!(ev.testo, "io"),
            _ => panic!("atteso ignorato"),
        }
        assert!(matches!(valida(&proprio, true), EsitoEvento::Messaggio(_)));
        let altro = serde_json::json!({"event":"session.status","session":"default"});
        assert!(matches!(
            valida(&altro, false),
            EsitoEvento::Ignorato {
                motivo: "evento",
                ..
            }
        ));
        assert!(matches!(
            valida(&serde_json::json!({"session":"default"}), false),
            EsitoEvento::NonValido(_)
        ));
    }
}
