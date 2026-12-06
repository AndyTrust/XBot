//! Consegna il testo di un messaggio WhatsApp a una sessione dell'assistente scelto.
//! Il testo non entra nei log: qui si tengono solo l'id e la lunghezza.

use sha2::{Digest, Sha256};
use xbot_core::Risposta;

use super::esadecimale;
use super::waha::EventoWaha;
use crate::motore::DatiInvio;
use crate::stato::Stato;

pub async fn inoltra(
    s: &Stato,
    assistente_id: &str,
    ev: &EventoWaha,
    corpo: &[u8],
) -> Result<(), String> {
    let sid = sessione(s, assistente_id).await.map_err(|e| e.testo)?;
    let esito = s
        .motore
        .invia(
            &sid,
            DatiInvio {
                id: id_invio(&ev.id_messaggio, corpo),
                testo: testo_di(ev),
                allegati: serde_json::json!([]),
                risposta_a: None,
                provider: None,
                macchina: None,
                origine: "canale:waha".into(),
                composto_ms: None,
            },
        )
        .await
        .map_err(|e| e.testo)?;
    match esito.stato.as_str() {
        "accettato" | "duplicato" => Ok(()),
        _ => {
            let codice = esito
                .rifiuto
                .as_ref()
                .and_then(|v| v.get("codice"))
                .and_then(|c| c.as_str())
                .unwrap_or("rifiutato");
            Err(codice.to_string())
        }
    }
}

/// Sempre la sessione intitolata «WhatsApp», creata se manca.
async fn sessione(s: &Stato, assistente_id: &str) -> Risposta<String> {
    let db = s.db.clone();
    let id = assistente_id.to_string();
    db.esegui(move |c| {
        xbot_db::assistenti::leggi(c, &id)?;
        let elenco = xbot_db::sessioni::elenca(c, &id, false)?;
        if let Some(gia) = elenco
            .iter()
            .find(|s| s.titolo.as_deref() == Some("WhatsApp"))
        {
            return Ok(gia.id.clone());
        }
        let n = xbot_db::sessioni::NuovaSessione {
            titolo: Some("WhatsApp".into()),
            ..Default::default()
        };
        Ok(xbot_db::sessioni::crea(c, &id, &n)?.id)
    })
    .await
}

fn testo_di(ev: &EventoWaha) -> String {
    let da = if ev.da.is_empty() {
        "sconosciuto"
    } else {
        ev.da.as_str()
    };
    let mut t = format!("Messaggio WhatsApp da {da}");
    if !ev.partecipante.is_empty() {
        t.push_str(&format!(" ({})", ev.partecipante));
    }
    if !ev.sessione.is_empty() {
        t.push_str(&format!(" · sessione {}", ev.sessione));
    }
    t.push_str(".\n");
    if ev.testo.trim().is_empty() {
        t.push_str(if ev.ha_media {
            "Allegato senza testo."
        } else {
            "Senza testo."
        });
    } else {
        let n = ev.testo.chars().count();
        t.extend(ev.testo.chars().take(8_000));
        if n > 8_000 {
            t.push_str("\n[testo troncato]");
        }
    }
    t
}

/// Id stabile di 64 caratteri: un nuovo tentativo di WAHA non apre un secondo turno.
fn id_invio(id_messaggio: &str, corpo: &[u8]) -> String {
    let mut h = Sha256::new();
    if id_messaggio.is_empty() {
        h.update(b"corpo:");
        h.update(corpo);
    } else {
        h.update(b"waha:");
        h.update(id_messaggio.as_bytes());
    }
    esadecimale(&h.finalize())
}
