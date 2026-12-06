//! Un compito approvato una volta: radice, budget, elenco di comandi.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use xbot_core::{Errore, Risposta, nuovo_id, ora_ms};

use crate::util::{RisultatoDb, tutte_json, una_json};

pub struct Nuovo {
    pub titolo: String,
    pub radice: String,
    pub modo: String,
    pub budget_passi: i64,
    pub budget_ms: i64,
    pub comandi: Vec<Vec<String>>,
}

pub fn crea(conn: &Connection, n: Nuovo) -> Risposta<Value> {
    if !n.radice.starts_with('/')
        || n.radice.contains('\0')
        || n.radice.contains("..")
        || std::path::Path::new(&n.radice).components().count() < 3
    {
        return Err(Errore::non_valida(
            "la radice è un percorso assoluto dentro una cartella, non il disco",
        ));
    }
    let titolo = n.titolo.trim();
    if titolo.is_empty() || titolo.chars().count() > 200 {
        return Err(Errore::non_valida("serve un titolo, al più 200 caratteri"));
    }
    let modo = if n.modo == "chiedi" {
        "chiedi"
    } else {
        "autonomo"
    };
    if !(1..=200).contains(&n.budget_passi) {
        return Err(Errore::non_valida("budget_passi fra 1 e 200"));
    }
    if !(1_000..=4 * 3_600_000).contains(&n.budget_ms) {
        return Err(Errore::non_valida("budget_ms fra 1 secondo e 4 ore"));
    }
    if n.comandi.is_empty() || n.comandi.len() > 40 {
        return Err(Errore::non_valida("servono da 1 a 40 comandi"));
    }
    for c in &n.comandi {
        if c.is_empty() || c.len() > 16 || c.iter().any(|a| a.is_empty() || a.chars().count() > 400)
        {
            return Err(Errore::non_valida(
                "ogni comando ha da 1 a 16 argomenti, ognuno al più 400 caratteri",
            ));
        }
    }
    let id = nuovo_id();
    let comandi = serde_json::to_string(&n.comandi).map_err(|e| Errore::interno(e.to_string()))?;
    conn.execute(
        "INSERT INTO compito (id, titolo, radice, modo, stato, budget_passi, budget_ms,
            passi_fatti, comandi_json, creato_ms, sblocca)
         VALUES (?1, ?2, ?3, ?4, 'in_attesa', ?5, ?6, 0, ?7, ?8, 0)",
        params![
            id.as_str(),
            titolo,
            n.radice,
            modo,
            n.budget_passi,
            n.budget_ms,
            comandi,
            ora_ms()
        ],
    )
    .db()?;
    leggi(conn, id.as_str())
}

pub fn leggi(conn: &Connection, id: &str) -> Risposta<Value> {
    let mut v = una_json(conn, "SELECT * FROM compito WHERE id = ?1", [id])?
        .ok_or_else(|| Errore::nuovo(xbot_core::Codice::NonTrovato, "compito non trovato"))?;
    // `una_json` ha già letto la colonna `_json`.
    let comandi = if v["comandi_json"].is_array() {
        v["comandi_json"].clone()
    } else {
        serde_json::from_str(v["comandi_json"].as_str().unwrap_or("[]"))
            .unwrap_or(Value::Array(Vec::new()))
    };
    v["comandi"] = comandi;
    v["passi"] = json!(passi(conn, id)?);
    Ok(v)
}

pub fn passi(conn: &Connection, id: &str) -> Risposta<Vec<Value>> {
    tutte_json(
        conn,
        "SELECT indice, argv_json, esito, codice, motivo, uscita, ms FROM compito_passo
         WHERE compito_id = ?1 ORDER BY id",
        [id],
    )
}

pub fn approva(conn: &Connection, id: &str) -> Risposta<Value> {
    let n = conn
        .execute(
            "UPDATE compito SET stato = 'in_corso', approvato_ms = ?2, avviato_ms = ?2
             WHERE id = ?1 AND stato = 'in_attesa'",
            params![id, ora_ms()],
        )
        .db()?;
    if n == 0 {
        return Err(Errore::non_valida(
            "il compito non è in attesa di approvazione",
        ));
    }
    leggi(conn, id)
}

pub fn ferma(conn: &Connection, id: &str) -> Risposta<Value> {
    conn.execute(
        "UPDATE compito SET stato = 'fermato', finito_ms = ?2
         WHERE id = ?1 AND stato IN ('in_attesa', 'in_corso', 'cancello')",
        params![id, ora_ms()],
    )
    .db()?;
    leggi(conn, id)
}

pub fn sblocca(conn: &Connection, id: &str) -> Risposta<Value> {
    let n = conn
        .execute(
            "UPDATE compito SET stato = 'in_corso', sblocca = 1 WHERE id = ?1 AND stato = 'cancello'",
            [id],
        )
        .db()?;
    if n == 0 {
        return Err(Errore::non_valida("non c'è un cancello da sbloccare"));
    }
    leggi(conn, id)
}

pub fn stato(conn: &Connection, id: &str) -> Risposta<String> {
    let s: Option<String> = conn
        .query_row("SELECT stato FROM compito WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()
        .db()?;
    s.ok_or_else(|| Errore::nuovo(xbot_core::Codice::NonTrovato, "compito non trovato"))
}

pub fn prendi_sblocco(conn: &Connection, id: &str) -> Risposta<bool> {
    let n: i64 = conn
        .query_row("SELECT sblocca FROM compito WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()
        .db()?
        .unwrap_or(0);
    if n == 1 {
        conn.execute("UPDATE compito SET sblocca = 0 WHERE id = ?1", [id])
            .db()?;
    }
    Ok(n == 1)
}

pub fn concludi(conn: &Connection, id: &str, stato: &str, errore: Option<&str>) -> Risposta<()> {
    conn.execute(
        "UPDATE compito SET stato = ?2, finito_ms = ?3, errore = ?4 WHERE id = ?1",
        params![id, stato, ora_ms(), errore],
    )
    .db()?;
    Ok(())
}

pub fn avanza(conn: &Connection, id: &str) -> Risposta<()> {
    conn.execute(
        "UPDATE compito SET passi_fatti = passi_fatti + 1 WHERE id = ?1",
        [id],
    )
    .db()?;
    Ok(())
}

pub struct RigaPasso<'a> {
    pub indice: i64,
    pub argv: &'a str,
    pub esito: &'a str,
    pub codice: Option<i64>,
    pub motivo: Option<&'a str>,
    pub uscita: Option<&'a str>,
}

pub fn registra_passo(conn: &Connection, id: &str, r: RigaPasso<'_>) -> Risposta<()> {
    conn.execute(
        "INSERT INTO compito_passo (compito_id, indice, argv_json, esito, codice, motivo, uscita, ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            r.indice,
            r.argv,
            r.esito,
            r.codice,
            r.motivo,
            r.uscita,
            ora_ms()
        ],
    )
    .db()?;
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn nasce_in_attesa_e_si_approva_una_volta() {
        let db = crate::db_prova();
        db.con(|c| {
            let v = crea(
                c,
                Nuovo {
                    titolo: "Prova".into(),
                    radice: "/tmp/xbot-prova".into(),
                    modo: "altro".into(),
                    budget_passi: 3,
                    budget_ms: 60_000,
                    comandi: vec![vec!["echo".into(), "ciao".into()]],
                },
            )?;
            assert_eq!(v["modo"], "autonomo");
            assert_eq!(v["stato"], "in_attesa");
            let id = v["id"].as_str().unwrap().to_string();
            assert_eq!(approva(c, &id)?["stato"], "in_corso");
            assert!(approva(c, &id).is_err());
            Ok(())
        })
        .unwrap();
    }
}
