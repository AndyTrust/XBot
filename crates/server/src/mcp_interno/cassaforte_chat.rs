//! Cassaforte dalla chat: salva, aggiorna, elimina.
//!
//! L'utente scrive password, token e numero di carta nel campo protetto. Il valore va cifrato
//! e all'assistente torna solo l'id. Il CVC non si chiede e non si salva.

use serde_json::{Map, Value, json};
use xbot_core::GenereCassaforte;
use xbot_db::cassaforte_voci::{self, DatiVoce};

use super::TurnoMcp;
use super::collega::chiedi_campi_con;
use super::strumenti::Esito;
use crate::Stato;

fn da<T>(r: xbot_core::Risposta<T>) -> Result<T, String> {
    r.map_err(|e| e.testo)
}

fn arg<'a>(a: &'a Map<String, Value>, k: &str) -> &'a str {
    a.get(k).and_then(Value::as_str).map_or("", str::trim)
}

fn campo(v: &Map<String, Value>, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn variabile_ok(v: &str) -> bool {
    xbot_db::cassaforte_generi::variabile_valida(v)
        && !xbot_db::cassaforte_generi::variabile_vietata(v)
}

fn numero_pulito(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

/// `MM/AA` → (mese, anno). Il testo scritto dall'utente non torna nell'errore.
fn scadenza(s: &str) -> Result<(i64, i64), String> {
    let Some((mm, aa)) = s.trim().split_once('/') else {
        return Err("La scadenza si scrive MM/AA, per esempio 12/27.".into());
    };
    let mese: i64 = mm.parse().unwrap_or(0);
    let anno: i64 = aa.parse().unwrap_or(-1);
    if !(1..=12).contains(&mese) || aa.len() != 2 || !(0..=99).contains(&anno) {
        return Err("La scadenza vuole il mese fra 01 e 12 e l'anno su due cifre.".into());
    }
    Ok((mese, 2000 + anno))
}

fn scadenza_testo(rif: &Value) -> String {
    let n = |k: &str| {
        rif.get(k).and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    };
    match (n("exp_month"), n("exp_year")) {
        (Some(m), Some(a)) if (1..=12).contains(&m) => format!("{m:02}/{:02}", a.rem_euclid(100)),
        _ => String::new(),
    }
}

/// `cassaforte_salva`: password, token o carta. Al bot torna solo l'id.
pub async fn cassaforte_salva(m: &Stato, t: &TurnoMcp, a: &Map<String, Value>) -> Esito {
    let titolo = arg(a, "titolo");
    if titolo.is_empty() {
        return Err("serve il titolo della voce (es. «Gmail personale», «Token Hostinger»)".into());
    }
    let detto_cvc = a.contains_key("cvc") || a.contains_key("cvv");
    match arg(a, "genere") {
        "carta" => salva_carta(m, t, a, titolo, detto_cvc).await,
        "accesso" => salva_credenziale(m, t, a, titolo, true).await,
        "" | "segreto" => salva_credenziale(m, t, a, titolo, false).await,
        _ => Err(
            "genere: «accesso» (utente e password), «carta» (numero e scadenza, mai il CVC) \
                  o «segreto» (token o chiave)"
                .into(),
        ),
    }
}

async fn salva_credenziale(
    m: &Stato,
    t: &TurnoMcp,
    a: &Map<String, Value>,
    titolo: &str,
    accesso: bool,
) -> Esito {
    let k = m.servizi.chiave().map_err(|e| e.testo)?;
    let variabile = if accesso {
        String::new()
    } else {
        nome_variabile(titolo, arg(a, "variabile"))
    };
    let sito = arg(a, "sito");
    let mut campi = Vec::new();
    if accesso {
        campi.push(
            json!({ "nome": "utente", "etichetta": "Utente o email", "tipo": "testo",
            "obbligatorio": false, "valore": arg(a, "utente") }),
        );
    }
    campi.push(json!({ "nome": "valore",
        "etichetta": if accesso { "Password" } else { "Valore" },
        "tipo": "segreto", "obbligatorio": true }));
    let motivo = arg(a, "motivo");
    let aiuto = (!motivo.is_empty()).then(|| motivo.to_string());
    let mut v = chiedi_campi_con(
        m,
        t,
        &format!("Salva in cassaforte «{titolo}»"),
        aiuto,
        campi,
        !accesso,
    )
    .await?;
    let per_tutti = v.get("ambito").and_then(Value::as_str) == Some("tutti");
    v.remove("ambito");
    let valore = campo(&v, "valore");
    let utente = {
        let u = campo(&v, "utente");
        if u.is_empty() {
            arg(a, "utente").to_string()
        } else {
            u
        }
    };
    let (genere, rif, cam) = if accesso {
        let mut r = Map::new();
        if !utente.is_empty() {
            r.insert("utente".into(), Value::from(utente));
        }
        (
            GenereCassaforte::Accesso,
            r,
            json!({ "password": valore })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        )
    } else {
        (
            GenereCassaforte::Segreto,
            json!({ "variabile": variabile, "descrizione": motivo })
                .as_object()
                .cloned()
                .unwrap_or_default(),
            json!({ "valore": valore })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        )
    };
    let assistenti = if accesso {
        None
    } else if per_tutti {
        let tutti = da(m.db.esegui(|c| xbot_db::assistenti::elenca(c, false)).await)?;
        Some(
            tutti
                .iter()
                .filter_map(|x| x["id"].as_str().map(str::to_string))
                .collect(),
        )
    } else {
        Some(vec![t.assistente_id.clone()])
    };
    let id = scrivi(
        m,
        k,
        DatiVoce {
            genere: Some(genere),
            titolo: Some(titolo.to_string()),
            siti: (!sito.is_empty()).then(|| vec![sito.to_string()]),
            riferimento: Some(rif),
            campi: Some(cam),
            assistenti,
            origine: Some("chat".into()),
        },
    )
    .await?;
    tracing::info!(voce = %id, "cassaforte: voce salvata dalla chat");
    Ok(format!(
        "Salvato in cassaforte: voce {id} «{titolo}».{dove} Il valore non lo vedi. In questo turno, \
         se ti serve subito, chiama `cassaforte_chiedi` con {{id: \"{id}\", motivo}}.",
        dove = if accesso {
            String::new()
        } else {
            format!(
                " Dal prossimo messaggio arriva come variabile d'ambiente `{variabile}` {} \
                 (sul Mac e sulla VPS).",
                if per_tutti {
                    "a tutti gli assistenti"
                } else {
                    "a te"
                }
            )
        }
    ))
}

/// Il nome si sistema prima di aprire il box: un nome riservato non fa perdere il valore.
fn nome_variabile(titolo: &str, chiesto: &str) -> String {
    let variabile = if chiesto.is_empty() {
        xbot_db::cassaforte_voci::nome_variabile(titolo, &Value::Null)
            .trim_start_matches("XBOT_CASSAFORTE_")
            .to_string()
    } else {
        chiesto.to_uppercase()
    };
    if variabile_ok(&variabile) {
        return variabile;
    }
    let pulito: String = variabile
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    let altro = format!("SEGRETO_{}", pulito.trim_matches('_'));
    if variabile_ok(&altro) {
        altro
    } else {
        "SEGRETO".into()
    }
}

async fn salva_carta(
    m: &Stato,
    t: &TurnoMcp,
    a: &Map<String, Value>,
    titolo: &str,
    detto_cvc: bool,
) -> Esito {
    let motivo = arg(a, "motivo");
    let mut aiuto = String::from(
        "Il numero resta cifrato. Il codice di sicurezza (CVC) non si salva: va chiesto solo al momento del pagamento.",
    );
    if !motivo.is_empty() {
        aiuto = format!("{motivo}\n{aiuto}");
    }
    let v = chiedi_campi_con(
        m,
        t,
        &format!("Carta «{titolo}»"),
        Some(aiuto),
        vec![
            json!({ "nome": "intestatario", "etichetta": "Intestatario", "tipo": "testo",
                "valore": arg(a, "intestatario") }),
            json!({ "nome": "numero", "etichetta": "Numero della carta", "tipo": "segreto",
                "obbligatorio": true }),
            json!({ "nome": "scadenza", "etichetta": "Scadenza (MM/AA)", "tipo": "testo",
                "obbligatorio": true }),
        ],
        false,
    )
    .await?;
    let numero = numero_pulito(&campo(&v, "numero"));
    if numero.is_empty() {
        return Err("Serve il numero della carta.".into());
    }
    let (mese, anno) = scadenza(&campo(&v, "scadenza"))?;
    let intestatario = campo(&v, "intestatario");
    let mut rif = Map::new();
    rif.insert("exp_month".into(), json!(mese));
    rif.insert("exp_year".into(), json!(anno));
    if !intestatario.is_empty() {
        rif.insert("intestatario".into(), Value::from(intestatario));
    }
    rif.insert("nome_breve".into(), Value::from(titolo));
    let last4 = numero.get(numero.len().saturating_sub(4)..).unwrap_or("");
    let sito = arg(a, "sito");
    let k = m.servizi.chiave().map_err(|e| e.testo)?;
    let id = scrivi(
        m,
        k,
        DatiVoce {
            genere: Some(GenereCassaforte::Carta),
            titolo: Some(titolo.to_string()),
            siti: (!sito.is_empty()).then(|| vec![sito.to_string()]),
            riferimento: Some(rif),
            campi: Some(
                json!({ "numero": numero })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            ),
            assistenti: None,
            origine: Some("chat".into()),
        },
    )
    .await?;
    tracing::info!(voce = %id, "cassaforte: carta salvata dalla chat");
    let nota = if detto_cvc {
        " Il codice di sicurezza indicato non è stato chiesto né salvato."
    } else {
        " Il codice di sicurezza non si salva."
    };
    Ok(format!(
        "Salvata in cassaforte: voce {id} «{titolo}», carta •••• {last4}, scadenza {mese:02}/{aa:02}.{nota} \
         Il numero non lo vedi. Per usarla, `cassaforte_chiedi` con {{id: \"{id}\", motivo}}.",
        aa = anno % 100
    ))
}

/// `cassaforte_aggiorna`: riapre il campo protetto e sostituisce il valore. Il genere non cambia.
pub async fn cassaforte_aggiorna(m: &Stato, t: &TurnoMcp, a: &Map<String, Value>) -> Esito {
    let voce = trova(m, arg(a, "id"), arg(a, "titolo")).await?;
    let id = voce["id"].as_str().unwrap_or("").to_string();
    let titolo = voce["titolo"].as_str().unwrap_or("").to_string();
    if id.is_empty() {
        return Err("voce senza id".into());
    }
    let d = match voce["genere"].as_str().unwrap_or("") {
        "accesso" => dati_accesso(m, t, &voce, &titolo).await?,
        "carta" => dati_carta(m, t, &voce, &titolo).await?,
        "segreto" => dati_segreto(m, t, &titolo).await?,
        "contatto" => {
            return Err("I contatti si modificano dalla pagina Cassaforte.".into());
        }
        _ => return Err("genere non gestito in chat".into()),
    };
    let k = m.servizi.chiave().map_err(|e| e.testo)?;
    let id2 = id.clone();
    da(m.db
        .esegui(move |c| cassaforte_voci::aggiorna(c, &k, &id2, &d))
        .await)?;
    tracing::info!(voce = %id, "cassaforte: voce aggiornata dalla chat");
    Ok(format!(
        "Aggiornata la voce {id} «{titolo}». Il valore nuovo non lo vedi. Per usarla, \
         `cassaforte_chiedi` con {{id: \"{id}\", motivo}}."
    ))
}

async fn dati_accesso(
    m: &Stato,
    t: &TurnoMcp,
    voce: &Value,
    titolo: &str,
) -> Result<DatiVoce, String> {
    let utente = voce["riferimento"]["utente"].as_str().unwrap_or("");
    let v = chiedi_campi_con(
        m,
        t,
        &format!("Aggiorna «{titolo}»"),
        None,
        vec![
            json!({ "nome": "utente", "etichetta": "Utente o email", "tipo": "testo", "valore": utente }),
            json!({ "nome": "valore", "etichetta": "Password", "tipo": "segreto", "obbligatorio": true }),
        ],
        false,
    )
    .await?;
    let password = campo(&v, "valore");
    if password.is_empty() {
        return Err("Serve la password.".into());
    }
    let mut rif = Map::new();
    let utente = campo(&v, "utente");
    if !utente.is_empty() {
        rif.insert("utente".into(), Value::from(utente));
    }
    Ok(DatiVoce {
        riferimento: Some(rif),
        campi: Some(
            json!({ "password": password })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        ),
        ..DatiVoce::default()
    })
}

async fn dati_carta(
    m: &Stato,
    t: &TurnoMcp,
    voce: &Value,
    titolo: &str,
) -> Result<DatiVoce, String> {
    let rif = &voce["riferimento"];
    let last4 = rif["last4"].as_str().unwrap_or("");
    let v = chiedi_campi_con(
        m,
        t,
        &format!("Carta «{titolo}»"),
        Some(format!(
            "Ultime 4 cifre: {last4}. Lascia il numero vuoto per non cambiarlo. Il codice di sicurezza (CVC) non si salva."
        )),
        vec![
            json!({ "nome": "intestatario", "etichetta": "Intestatario", "tipo": "testo",
                "valore": rif["intestatario"].as_str().unwrap_or("") }),
            json!({ "nome": "numero", "etichetta": "Numero della carta", "tipo": "segreto" }),
            json!({ "nome": "scadenza", "etichetta": "Scadenza (MM/AA)", "tipo": "testo",
                "valore": scadenza_testo(rif) }),
        ],
        false,
    )
    .await?;
    let numero = numero_pulito(&campo(&v, "numero"));
    let scadenza_t = campo(&v, "scadenza");
    let intestatario = campo(&v, "intestatario");
    if numero.is_empty() && scadenza_t.is_empty() && intestatario.is_empty() {
        return Err("Nessun campo compilato.".into());
    }
    let mut riferimento = Map::new();
    if !scadenza_t.is_empty() {
        let (mese, anno) = scadenza(&scadenza_t)?;
        riferimento.insert("exp_month".into(), json!(mese));
        riferimento.insert("exp_year".into(), json!(anno));
    }
    if !intestatario.is_empty() {
        riferimento.insert("intestatario".into(), Value::from(intestatario));
    }
    let campi = if numero.is_empty() {
        None
    } else {
        Some(
            json!({ "numero": numero })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        )
    };
    Ok(DatiVoce {
        riferimento: (!riferimento.is_empty()).then_some(riferimento),
        campi,
        ..DatiVoce::default()
    })
}

async fn dati_segreto(m: &Stato, t: &TurnoMcp, titolo: &str) -> Result<DatiVoce, String> {
    let v = chiedi_campi_con(
        m,
        t,
        &format!("Aggiorna «{titolo}»"),
        None,
        vec![json!({ "nome": "valore", "etichetta": "Valore", "tipo": "segreto", "obbligatorio": true })],
        false,
    )
    .await?;
    let valore = campo(&v, "valore");
    if valore.is_empty() {
        return Err("Serve il valore.".into());
    }
    Ok(DatiVoce {
        campi: Some(
            json!({ "valore": valore })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        ),
        ..DatiVoce::default()
    })
}

/// `cassaforte_elimina`: l'utente conferma in chat. Il valore non compare.
pub async fn cassaforte_elimina(m: &Stato, t: &TurnoMcp, a: &Map<String, Value>) -> Esito {
    let voce = trova(m, arg(a, "id"), arg(a, "titolo")).await?;
    let id = voce["id"].as_str().unwrap_or("").to_string();
    let titolo = voce["titolo"].as_str().unwrap_or("").to_string();
    if id.is_empty() {
        return Err("voce senza id".into());
    }
    let extra = if voce["genere"] == "carta" {
        format!(
            " Carta •••• {}.",
            voce["riferimento"]["last4"].as_str().unwrap_or("")
        )
    } else {
        String::new()
    };
    let (stato, ris) = da(super::permesso::attendi(
        m,
        t,
        xbot_core::TipoRichiesta::Domanda,
        json!({
            "testo": format!("Eliminare «{titolo}» dalla cassaforte?{extra} Il valore cifrato sparisce."),
            "opzioni": ["Elimina", "Annulla"],
            "turno_id": t.turno_id,
        }),
        m.motore.s2().attesa(),
    )
    .await)?;
    if stato != "approvata" || ris["valori"]["scelta"].as_str() != Some("Elimina") {
        return Err("Eliminazione annullata.".into());
    }
    let id2 = id.clone();
    da(m.db
        .esegui(move |c| cassaforte_voci::elimina(c, &id2))
        .await)?;
    tracing::info!(voce = %id, "cassaforte: voce eliminata dalla chat");
    Ok(format!("Eliminata la voce {id} «{titolo}»."))
}

async fn trova(m: &Stato, id: &str, titolo: &str) -> Result<Value, String> {
    if !id.is_empty() {
        let id = id.to_string();
        return da(m.db.esegui(move |c| cassaforte_voci::leggi(c, &id)).await);
    }
    if titolo.is_empty() {
        return Err("serve l'id della voce (da cassaforte_elenco) o il titolo".into());
    }
    let titolo = titolo.to_string();
    let voci = da(m
        .db
        .esegui({
            let titolo = titolo.clone();
            move |c| cassaforte_voci::cerca(c, None, Some(&titolo))
        })
        .await)?;
    let esatte: Vec<Value> = voci
        .into_iter()
        .filter(|v| {
            v["titolo"]
                .as_str()
                .unwrap_or("")
                .eq_ignore_ascii_case(&titolo)
        })
        .collect();
    match esatte.as_slice() {
        [una] => Ok(una.clone()),
        [] => Err(format!("nessuna voce «{titolo}»")),
        _ => Err(format!("più voci si chiamano «{titolo}»: usa l'id")),
    }
}

async fn scrivi(
    m: &Stato,
    k: std::sync::Arc<xbot_db::cassaforte::Chiave>,
    d: DatiVoce,
) -> Result<String, String> {
    da(m.db.esegui(move |c| cassaforte_voci::crea(c, &k, &d)).await)
}
