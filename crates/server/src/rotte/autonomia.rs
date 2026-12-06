//! Compiti autonomi, memoria condivisa e scelta del provider.

use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use xbot_core::Errore;
use xbot_db::compiti::Nuovo;

use crate::errore_http::{Corpo, RisHttp};
use crate::stato::Stato;

#[derive(Deserialize)]
pub struct CorpoCompito {
    pub titolo: String,
    pub radice: String,
    #[serde(default)]
    pub modo: Option<String>,
    #[serde(default)]
    pub budget_passi: Option<i64>,
    #[serde(default)]
    pub budget_ms: Option<i64>,
    pub comandi: Vec<Vec<String>>,
}

pub async fn crea(State(s): State<Stato>, Corpo(b): Corpo<CorpoCompito>) -> RisHttp<Value> {
    let modo = b.modo.unwrap_or_else(|| "autonomo".into());
    let budget_passi = b.budget_passi.unwrap_or(30);
    let budget_ms = b.budget_ms.unwrap_or(600_000);
    let comandi = b.comandi;
    let titolo = b.titolo;
    let radice = b.radice;
    Ok(Json(
        s.db.esegui(move |c| {
            xbot_db::compiti::crea(
                c,
                Nuovo {
                    titolo,
                    radice,
                    modo,
                    budget_passi,
                    budget_ms,
                    comandi,
                },
            )
        })
        .await?,
    ))
}

pub async fn leggi(State(s): State<Stato>, Path(id): Path<String>) -> RisHttp<Value> {
    Ok(Json(
        s.db.esegui(move |c| xbot_db::compiti::leggi(c, &id))
            .await?,
    ))
}

pub async fn approva(State(s): State<Stato>, Path(id): Path<String>) -> RisHttp<Value> {
    let v =
        s.db.esegui({
            let id = id.clone();
            move |c| xbot_db::compiti::approva(c, &id)
        })
        .await?;
    let db = s.db.clone();
    tokio::spawn(async move {
        if let Err(e) = crate::autonomia::esegui(&db, &id).await {
            tracing::warn!(errore = %e, "compito non eseguito");
        }
    });
    Ok(Json(v))
}

pub async fn ferma(State(s): State<Stato>, Path(id): Path<String>) -> RisHttp<Value> {
    Ok(Json(
        s.db.esegui(move |c| xbot_db::compiti::ferma(c, &id))
            .await?,
    ))
}

pub async fn sblocca(State(s): State<Stato>, Path(id): Path<String>) -> RisHttp<Value> {
    let v =
        s.db.esegui({
            let id = id.clone();
            move |c| xbot_db::compiti::sblocca(c, &id)
        })
        .await?;
    let db = s.db.clone();
    tokio::spawn(async move {
        if let Err(e) = crate::autonomia::esegui(&db, &id).await {
            tracing::warn!(errore = %e, "compito non ripreso");
        }
    });
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct CorpoCartella {
    pub cartella: String,
}

fn cartella_ok(s: &str) -> Result<PathBuf, Errore> {
    if s.contains('\0') || s.contains("..") || !s.starts_with('/') {
        return Err(Errore::non_valida("la cartella è un percorso assoluto"));
    }
    let p = PathBuf::from(s);
    if !p.is_dir() {
        return Err(Errore::non_valida("la cartella non c'è"));
    }
    Ok(p)
}

pub async fn importa_memoria(
    State(s): State<Stato>,
    Corpo(b): Corpo<CorpoCartella>,
) -> RisHttp<Value> {
    let p = cartella_ok(&b.cartella)?;
    let n =
        s.db.esegui(move |c| xbot_db::memoria::importa_cartella(c, &p))
            .await?;
    Ok(Json(json!({ "nuove": n })))
}

pub async fn esporta_memoria(
    State(s): State<Stato>,
    Corpo(b): Corpo<CorpoCartella>,
) -> RisHttp<Value> {
    let p = cartella_ok(&b.cartella)?;
    let file =
        s.db.esegui(move |c| xbot_db::memoria::esporta_in(c, &p))
            .await?;
    Ok(Json(json!({ "file": file })))
}

#[derive(Deserialize)]
pub struct CorpoCerca {
    pub parole: String,
}

pub async fn cerca_memoria(State(s): State<Stato>, Corpo(b): Corpo<CorpoCerca>) -> RisHttp<Value> {
    let parole = b.parole;
    let v =
        s.db.esegui(move |c| xbot_db::memoria::cerca(c, &parole, 20))
            .await?;
    Ok(Json(json!({ "voci": v })))
}

#[derive(Deserialize)]
pub struct CorpoRouter {
    #[serde(default)]
    pub tipo: Option<String>,
    #[serde(default)]
    pub disponibili: Option<Vec<String>>,
    #[serde(default)]
    pub falliti: Option<Vec<String>>,
}

pub async fn instrada(State(s): State<Stato>, Corpo(b): Corpo<CorpoRouter>) -> RisHttp<Value> {
    let tipo = b.tipo.unwrap_or_else(|| "codice".into());
    let disp = b.disponibili.unwrap_or_default();
    let falliti = b.falliti.unwrap_or_default();
    let v = s.db.esegui(move |c| {
        let limite = xbot_db::impostazioni::leggi(c, "router.limite_settimana")?.and_then(|v| v.as_i64());
        let tetto = xbot_db::impostazioni::leggi(c, "router.tetto_giorno")?
            .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|n| n as f64)))
            .unwrap_or(0.143);
        let oggi: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM turno WHERE date(iniziato_ms / 1000, 'unixepoch', 'localtime') = date('now', 'localtime')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| Errore::interno(e.to_string()))?;
        let d = crate::router_scelta::scegli(&crate::router_scelta::Domanda {
            tipo: &tipo,
            disponibili: &disp,
            falliti: &falliti,
            turni_oggi: oggi,
            limite_settimana: limite,
            tetto_giorno: tetto,
            chiave_api: std::env::var("XAI_API_KEY").ok().is_some_and(|s| !s.trim().is_empty()),
        });
        xbot_db::eventi::scrivi(
            c,
            "router.scelta",
            &json!({"tipo": tipo, "provider": d.provider, "via": d.via, "motivo": d.motivo}),
        )?;
        Ok(json!({"provider": d.provider, "via": d.via, "motivo": d.motivo}))
    }).await?;
    Ok(Json(v))
}
