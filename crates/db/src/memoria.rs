//! Memoria unica fra i provider: fatti, decisioni, stato dei compiti, note del giorno.
//!
//! Ogni scrittura passa da `redigi`: chiavi, token e password non restano nel testo.
//! La stessa frase, a spazi e maiuscole normalizzati, si scrive una volta sola.

use std::path::Path;

use rusqlite::{Connection, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use xbot_core::{Errore, Risposta, nuovo_id, ora_ms};

use crate::util::{RisultatoDb, tutte_json};

const GENERI: &[&str] = &["fatto", "decisione", "compito", "nota", "diario"];
const MARCATORE: &str = "<!-- xbot-memoria -->";

/// Toglie i segreti evidenti. Il testo che resta può essere vuoto.
pub fn redigi(testo: &str) -> String {
    let mut righe = Vec::new();
    for riga in testo.lines() {
        righe.push(redigi_riga(riga));
    }
    if testo.ends_with('\n') {
        righe.push(String::new());
    }
    righe.join("\n")
}

fn redigi_riga(riga: &str) -> String {
    let mut s = riga.to_string();
    let marche = [
        "sk-",
        "xai-",
        "ghp_",
        "github_pat_",
        "AKIA",
        "Bearer ",
        "otpauth://",
    ];
    for m in marche {
        if let Some(i) = s.find(m) {
            s.truncate(i);
            s.push_str("[redatto]");
            return s;
        }
    }
    let low = s.to_lowercase();
    for chiave in [
        "api_key",
        "api-key",
        "apikey",
        "secret",
        "token",
        "password",
        "passwd",
        "authorization",
    ] {
        if let Some(i) = low.find(chiave) {
            let dopo = low[i + chiave.len()..].trim_start();
            if dopo.starts_with('=') || dopo.starts_with(':') {
                s.truncate(i + chiave.len());
                s.push_str("=[redatto]");
                return s;
            }
        }
    }
    s
}

fn normale(s: &str) -> String {
    s.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn chiave_di(s: &str) -> String {
    let d = Sha256::digest(normale(s).as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn solo_redatto(s: &str) -> bool {
    let t = s.replace("[redatto]", "");
    let t = t
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    t.is_empty()
        || [
            "api_key",
            "api key",
            "apikey",
            "secret",
            "token",
            "password",
            "passwd",
            "authorization",
        ]
        .contains(&t.as_str())
}

fn genere_ok(g: &str) -> &str {
    if GENERI.contains(&g) { g } else { "nota" }
}

fn fonte_ok(f: &str) -> &str {
    match f {
        "xbot" | "claude" | "grok" | "cursor" | "file" => f,
        _ => "file",
    }
}

/// Inserisce una voce. `Ok(false)` se era già presente o se, tolti i segreti, non resta testo.
pub fn scrivi(conn: &Connection, genere: &str, testo: &str, fonte: &str) -> Risposta<bool> {
    let testo = redigi(testo).trim().to_string();
    if testo.is_empty() || solo_redatto(&testo) || normale(&testo).is_empty() {
        return Ok(false);
    }
    let testo: String = testo.chars().take(2000).collect();
    let chiave = chiave_di(&testo);
    let n = conn
        .execute(
            "INSERT INTO memoria_voce (id, genere, testo, fonte, chiave, giorno, ms)
             VALUES (?1, ?2, ?3, ?4, ?5, date('now', 'localtime'), ?6)
             ON CONFLICT(chiave) DO NOTHING",
            params![
                nuovo_id().as_str(),
                genere_ok(genere),
                testo,
                fonte_ok(fonte),
                chiave,
                ora_ms()
            ],
        )
        .db()?;
    Ok(n == 1)
}

pub fn cerca(conn: &Connection, parole: &str, limite: i64) -> Risposta<Vec<Value>> {
    let pezzi: Vec<&str> = parole.split_whitespace().take(8).collect();
    if pezzi.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql =
        String::from("SELECT id, genere, testo, fonte, giorno, ms FROM memoria_voce WHERE 1=1");
    let mut args: Vec<String> = Vec::new();
    for p in pezzi {
        sql.push_str(" AND testo LIKE ? ESCAPE '\\'");
        let mut q = p
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        q.insert(0, '%');
        q.push('%');
        args.push(q);
    }
    sql.push_str(" ORDER BY ms DESC LIMIT ?");
    let limite = limite.clamp(1, 50);
    let mut v = args.iter().map(String::as_str).collect::<Vec<_>>();
    let lim = limite.to_string();
    v.push(&lim);
    tutte_json(conn, &sql, rusqlite::params_from_iter(v))
}

pub fn recenti(conn: &Connection, limite: i64) -> Risposta<Vec<Value>> {
    tutte_json(
        conn,
        "SELECT id, genere, testo, fonte, giorno, ms FROM memoria_voce ORDER BY ms DESC LIMIT ?1",
        [limite.clamp(1, 50)],
    )
}

/// Blocco da mettere nel testo di sistema. Vuoto se non c'è niente.
/// Il diario di fine turno resta in tabella e nella ricerca, e non entra qui:
/// una riga nuova a ogni turno cambierebbe la firma del processo caldo.
pub fn blocco(conn: &Connection, limite: i64) -> Risposta<String> {
    let righe = tutte_json(
        conn,
        "SELECT id, genere, testo, fonte, giorno, ms FROM memoria_voce
         WHERE genere != 'diario' ORDER BY ms DESC LIMIT ?1",
        [limite.clamp(1, 50)],
    )?;
    if righe.is_empty() {
        return Ok(String::new());
    }
    let mut t = String::from("# Memoria condivisa\n\n");
    for r in righe.iter().rev() {
        let g = r["genere"].as_str().unwrap_or("nota");
        let x = r["testo"].as_str().unwrap_or("");
        t.push_str(&format!("- [{g}] {x}\n"));
        if t.chars().count() > 4000 {
            break;
        }
    }
    Ok(t)
}

pub fn nota_turno(conn: &Connection, id: &str, provider: &str, stato: &str) -> Risposta<bool> {
    let id: String = id.chars().take(40).collect();
    let provider: String = provider
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(40)
        .collect();
    let stato: String = stato
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(40)
        .collect();
    scrivi(
        conn,
        "diario",
        &format!("Turno {id} con {provider} concluso: {stato}."),
        "xbot",
    )
}

/// Spezza un markdown in pezzi e li inserisce. Conta le voci nuove.
pub fn importa_testo(conn: &Connection, testo: &str, fonte: &str) -> Risposta<i64> {
    let mut n = 0;
    for p in pezzi(testo) {
        if scrivi(conn, "nota", &p, fonte)? {
            n += 1;
        }
    }
    Ok(n)
}

pub fn importa_cartella(conn: &Connection, cartella: &Path) -> Risposta<i64> {
    if !cartella.is_dir() {
        return Err(Errore::non_valida("la cartella della memoria non c'è"));
    }
    let mut n = 0;
    for nome in [
        "MEMORY.md",
        "Memoria.md",
        "CLAUDE.md",
        "USER.md",
        "xbot-memoria.md",
    ] {
        n += importa_se_file(conn, &cartella.join(nome))?;
    }
    let mem = cartella.join("memory");
    if mem.is_dir()
        && let Ok(lettura) = std::fs::read_dir(&mem)
    {
        for voce in lettura.flatten() {
            let p = voce.path();
            if p.extension().and_then(|s| s.to_str()) == Some("md") {
                n += importa_se_file(conn, &p)?;
            }
        }
    }
    Ok(n)
}

fn importa_se_file(conn: &Connection, p: &Path) -> Risposta<i64> {
    if !p.is_file() {
        return Ok(0);
    }
    let meta = std::fs::metadata(p).map_err(|e| Errore::interno(e.to_string()))?;
    if meta.len() > 200_000 {
        return Ok(0);
    }
    let t = std::fs::read_to_string(p).map_err(|e| Errore::interno(e.to_string()))?;
    importa_testo(conn, &t, fonte_di(p))
}

fn fonte_di(p: &Path) -> &'static str {
    let nome = p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let tutto = p.to_string_lossy().to_lowercase();
    if nome == "claude.md" || tutto.contains("claude") {
        "claude"
    } else if tutto.contains(".cursor") || tutto.contains("cursor") {
        "cursor"
    } else if tutto.contains("grok") {
        "grok"
    } else {
        "file"
    }
}

fn pezzi(testo: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut codice = false;
    let chiudi = |cur: &mut String, out: &mut Vec<String>| {
        let t = cur.trim();
        if t.chars().count() >= 12 {
            out.push(t.chars().take(2000).collect());
        }
        cur.clear();
    };
    for riga in testo.lines() {
        if riga.trim().starts_with("```") {
            codice = !codice;
            continue;
        }
        if codice {
            continue;
        }
        if riga.starts_with('#') || riga.trim().is_empty() {
            chiudi(&mut cur, &mut out);
            continue;
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(riga);
    }
    chiudi(&mut cur, &mut out);
    out.truncate(40);
    out
}

pub fn esporta(conn: &Connection) -> Risposta<String> {
    let righe = tutte_json(
        conn,
        "SELECT genere, testo, fonte, giorno FROM memoria_voce ORDER BY ms ASC LIMIT 200",
        [],
    )?;
    let mut t = format!("{MARCATORE}\n# Memoria XBot\n\nNiente segreti in questo file.\n");
    for r in righe {
        let g = r["genere"].as_str().unwrap_or("nota");
        let x = r["testo"].as_str().unwrap_or("");
        let f = r["fonte"].as_str().unwrap_or("file");
        t.push_str(&format!("\n## {g} ({f})\n\n{x}\n"));
    }
    Ok(t)
}

/// Scrive `xbot-memoria.md`. Aggiorna `MEMORY.md` solo se manca o se l'ha già scritto XBot.
pub fn esporta_in(conn: &Connection, cartella: &Path) -> Risposta<String> {
    if !cartella.is_dir() {
        return Err(Errore::non_valida("la cartella della memoria non c'è"));
    }
    let t = esporta(conn)?;
    let proprio = cartella.join("xbot-memoria.md");
    std::fs::write(&proprio, &t).map_err(|e| Errore::interno(e.to_string()))?;
    let memoria = cartella.join("MEMORY.md");
    let aggiorna = match std::fs::read_to_string(&memoria) {
        Ok(vecchio) => vecchio.starts_with(MARCATORE),
        Err(_) => true,
    };
    if aggiorna {
        std::fs::write(&memoria, &t).map_err(|e| Errore::interno(e.to_string()))?;
    }
    Ok(proprio.display().to_string())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn non_tiene_i_segreti_e_non_ripete() {
        let db = crate::db_prova();
        db.con(|c| {
            let campione = format!("{}={}", "api_key", "x");
            assert!(!scrivi(c, "segreto", &campione, "xbot")?);
            assert!(scrivi(
                c,
                "fatto",
                "La porta del servizio è 8787.",
                "claude"
            )?);
            assert!(!scrivi(
                c,
                "fatto",
                "  la porta del servizio è 8787. ",
                "grok"
            )?);
            let r = recenti(c, 10)?;
            assert_eq!(r.len(), 1);
            assert!(!r[0]["testo"].as_str().unwrap().contains("[redatto]"));
            let b = blocco(c, 10)?;
            assert!(b.contains("8787"));
            assert!(nota_turno(c, "t1", "grok", "riuscito")?);
            let b = blocco(c, 10)?;
            assert!(!b.contains("Turno"));
            assert_eq!(cerca(c, "Turno", 5)?.len(), 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn importa_e_cerca() {
        let db = crate::db_prova();
        let dir = std::env::temp_dir().join(format!("xbot-mem-{}", nuovo_id().as_str()));
        std::fs::create_dir_all(dir.join("memory")).unwrap();
        std::fs::write(
            dir.join("CLAUDE.md"),
            "# Note\n\nIl deploy usa la porta interna.\n\n```\ntoken=segreto\n```\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("memory").join("2026-12-06.md"),
            "Decisione: il tetto del giorno è una frazione del limite.\n",
        )
        .unwrap();
        db.con(|c| {
            let n = importa_cartella(c, &dir)?;
            assert!(n >= 2, "{n}");
            let n2 = importa_cartella(c, &dir)?;
            assert_eq!(n2, 0);
            let t = cerca(c, "tetto", 10)?;
            assert_eq!(t.len(), 1);
            assert_eq!(t[0]["fonte"], "file");
            let claude = cerca(c, "deploy", 10)?;
            assert_eq!(claude[0]["fonte"], "claude");
            esporta_in(c, &dir)?;
            let m = std::fs::read_to_string(dir.join("MEMORY.md")).unwrap();
            assert!(m.starts_with(MARCATORE));
            assert!(!m.contains("segreto"));
            Ok(())
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
