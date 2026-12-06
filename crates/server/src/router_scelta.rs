//! Scelta del provider per un compito.
//!
//! Prima i client dell'abbonamento già attivi (Cursor, Claude Code, Grok, Codex, Gemini).
//! La chiave `XAI_API_KEY` è solo un ripiego registrato: questo server non avvia un turno
//! contro l'API. Il tetto del giorno è una frazione del limite settimanale, se è impostato.

use rusqlite::Connection;
use serde_json::json;
use xbot_core::{Errore, Risposta};
use xbot_db::{eventi, impostazioni};

pub struct Domanda<'a> {
    pub tipo: &'a str,
    pub disponibili: &'a [String],
    pub falliti: &'a [String],
    pub turni_oggi: i64,
    pub limite_settimana: Option<i64>,
    pub tetto_giorno: f64,
    pub chiave_api: bool,
}

pub struct Decisione {
    pub provider: Option<String>,
    pub via: String,
    pub motivo: String,
}

fn ordine(tipo: &str) -> &'static [&'static str] {
    match tipo {
        "contesto" => &["claude_code", "grok", "cursor_agent", "gemini", "codex"],
        "visione" => &["claude_code", "grok", "gemini", "cursor_agent"],
        "voce" => &[],
        "rapido" => &["grok", "cursor_agent", "gemini", "claude_code", "codex"],
        _ => &["cursor_agent", "claude_code", "grok", "codex", "gemini"],
    }
}

pub fn scegli(d: &Domanda<'_>) -> Decisione {
    if let Some(lim) = d.limite_settimana.filter(|n| *n > 0) {
        let quota = d.turni_oggi as f64 / lim as f64;
        if quota >= d.tetto_giorno {
            return Decisione {
                provider: None,
                via: "tetto".into(),
                motivo: format!(
                    "tetto giornaliero raggiunto: {quota:.3} del limite settimanale di {lim} turni (soglia {:.3})",
                    d.tetto_giorno
                ),
            };
        }
    }
    let nota = if d.limite_settimana.filter(|n| *n > 0).is_none() {
        " Tetto giornaliero non applicato: manca il limite settimanale."
    } else {
        ""
    };
    if d.tipo == "voce" && !d.falliti.iter().any(|f| f == "locale") {
        return Decisione {
            provider: None,
            via: "locale".into(),
            motivo: format!("voce sul processo locale (faster-whisper).{nota}"),
        };
    }
    let mut saltati = Vec::new();
    for p in ordine(d.tipo) {
        if d.falliti.iter().any(|f| f == p) {
            saltati.push(format!("{p} saltato dopo un errore"));
            continue;
        }
        if d.disponibili.iter().any(|x| x == p) {
            let extra = if saltati.is_empty() {
                String::new()
            } else {
                format!(" {}", saltati.join("; "))
            };
            return Decisione {
                provider: Some((*p).to_string()),
                via: "abbonamento".into(),
                motivo: format!("{p} per «{}»: client di abbonamento.{extra}{nota}", d.tipo),
            };
        }
    }
    if d.chiave_api {
        return Decisione {
            provider: Some("grok_api".into()),
            via: "api".into(),
            motivo: format!(
                "nessun client di abbonamento disponibile: ripiego sulla chiave API, senza avviare un turno da qui.{nota}"
            ),
        };
    }
    Decisione {
        provider: None,
        via: "nessuno".into(),
        motivo: format!("nessun provider attivo per «{}».{nota}", d.tipo),
    }
}

pub fn sembra_limite(codice: &str, testo: &str) -> bool {
    let u = format!("{codice} {testo}").to_lowercase();
    [
        "429",
        "rate limit",
        "quota",
        "too many requests",
        "troppi_tentativi",
    ]
    .iter()
    .any(|k| u.contains(k))
}

/// Se `router.attivo` è acceso, sceglie e scrive il motivo nel diario. `Ok(None)`: router spento.
pub fn per_auto(c: &Connection, ids: &[String]) -> Risposta<Option<String>> {
    let acceso = impostazioni::leggi(c, "router.attivo")?
        .and_then(|v| v.as_bool().or_else(|| v.as_i64().map(|n| n == 1)))
        .unwrap_or(false);
    if !acceso {
        return Ok(None);
    }
    let tipo = impostazioni::leggi(c, "router.tipo")?
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "codice".into());
    let limite = impostazioni::leggi(c, "router.limite_settimana")?.and_then(|v| v.as_i64());
    let tetto = impostazioni::leggi(c, "router.tetto_giorno")?
        .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|n| n as f64)))
        .unwrap_or(0.143);
    let fallito = impostazioni::leggi(c, "router.ultimo_fallito")?
        .and_then(|v| v.as_str().map(str::to_string));
    let falliti: Vec<String> = fallito.into_iter().collect();
    let oggi: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM turno WHERE date(iniziato_ms / 1000, 'unixepoch', 'localtime') = date('now', 'localtime')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let d = scegli(&Domanda {
        tipo: &tipo,
        disponibili: ids,
        falliti: &falliti,
        turni_oggi: oggi,
        limite_settimana: limite,
        tetto_giorno: tetto,
        chiave_api: std::env::var("XAI_API_KEY")
            .ok()
            .is_some_and(|s| !s.trim().is_empty()),
    });
    eventi::scrivi(
        c,
        "router.scelta",
        &json!({"tipo": tipo, "provider": d.provider, "via": d.via, "motivo": d.motivo}),
    )?;
    match d.via.as_str() {
        "abbonamento" => Ok(d.provider),
        "tetto" => Err(Errore::non_valida(d.motivo)),
        "api" => Err(Errore::non_valida(d.motivo)),
        _ => Err(Errore::non_valida(d.motivo)),
    }
}

pub fn segna_esito(c: &Connection, provider: &str, fallito_per_limite: bool) -> Risposta<()> {
    if fallito_per_limite {
        impostazioni::scrivi(c, "router.ultimo_fallito", &json!(provider))?;
    } else if impostazioni::leggi(c, "router.ultimo_fallito")?
        .and_then(|v| v.as_str().map(str::to_string))
        .as_deref()
        == Some(provider)
    {
        impostazioni::scrivi(c, "router.ultimo_fallito", &json!(null))?;
    }
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn abbonamento_prima_e_tetto() {
        let disp = ids(&["grok", "claude_code", "cursor_agent"]);
        let d = scegli(&Domanda {
            tipo: "codice",
            disponibili: &disp,
            falliti: &[],
            turni_oggi: 10,
            limite_settimana: Some(100),
            tetto_giorno: 0.143,
            chiave_api: true,
        });
        assert_eq!(d.provider.as_deref(), Some("cursor_agent"));
        assert_eq!(d.via, "abbonamento");
        let d = scegli(&Domanda {
            tipo: "codice",
            disponibili: &disp,
            falliti: &["cursor_agent".into()],
            turni_oggi: 0,
            limite_settimana: Some(100),
            tetto_giorno: 0.143,
            chiave_api: false,
        });
        assert_eq!(d.provider.as_deref(), Some("claude_code"));
        assert!(d.motivo.contains("cursor_agent saltato"));
        let d = scegli(&Domanda {
            tipo: "rapido",
            disponibili: &disp,
            falliti: &[],
            turni_oggi: 15,
            limite_settimana: Some(100),
            tetto_giorno: 0.143,
            chiave_api: true,
        });
        assert_eq!(d.via, "tetto");
        assert!(d.provider.is_none());
        let d = scegli(&Domanda {
            tipo: "voce",
            disponibili: &disp,
            falliti: &[],
            turni_oggi: 0,
            limite_settimana: None,
            tetto_giorno: 0.143,
            chiave_api: true,
        });
        assert_eq!(d.via, "locale");
        let solo = ids(&["finto"]);
        let d = scegli(&Domanda {
            tipo: "codice",
            disponibili: &solo,
            falliti: &[],
            turni_oggi: 0,
            limite_settimana: None,
            tetto_giorno: 0.143,
            chiave_api: true,
        });
        assert_eq!(d.via, "api");
        assert!(d.motivo.contains("senza avviare un turno"));
        assert!(sembra_limite("quota_superata", "rate limit"));
    }
}
