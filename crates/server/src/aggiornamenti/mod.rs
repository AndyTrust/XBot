//! Aggiornamenti per chi installa.
//!
//! - `GET /aggiornamenti`: versione in opera (`versione.txt`) e, in modo `ramo` (predefinito),
//!   il commit in testa a `XBOT_RAMO` (predefinito `main`). L'aggiornamento si offre solo se
//!   il commit installato è un antenato di quello remoto. Cache di 6 ore; `?forza=1` la rifà,
//!   ma non prima di 30 secondi. Un errore di rete dà `disponibile: null` e `errore`, mai 500.
//! - `POST /aggiornamenti/avvia`: lancia staccato `XBOT_AGGIORNA_COMANDO`. Non parte se l'ultimo
//!   controllo ha bloccato l'aggiornamento.
//! - `POST /aggiornamenti/webhook-github`: avviso firmato di un push. Non installa e non riavvia.
//!
//! Variabili: `XBOT_REPO` (predefinito `AndyTrust/XBot`), `XBOT_AGGIORNAMENTO`
//! (`avvisa` | `auto` | `no`), `XBOT_AGGIORNAMENTO_SORGENTE` (`ramo` | `release`),
//! `XBOT_RAMO`, `XBOT_SORGENTE`, `XBOT_AGGIORNA_COMANDO`, `XBOT_VERSIONE_FILE`,
//! `XBOT_GITHUB_API`, `XBOT_GITHUB_WEBHOOK_SECRET`.

mod remoto;
mod webhook;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use xbot_core::{Codice, Errore, ora_ms};

use crate::errore_http::ErroreHttp;
use crate::stato::Stato;
use remoto::{Decisione, Remota, cache_ancora_valida, decidi, leggi_remota};

pub use remoto::{DURATA_CACHE_MS, INTERVALLO_FORZA_MS, piu_nuova};
pub use webhook::{
    LIMITE_WEBHOOK, imposta_limite_per_prove, imposta_segreto_per_prove, intestazione_firma,
    webhook,
};

const REPO_PREDEFINITO: &str = "AndyTrust/XBot";
const API_PREDEFINITA: &str = "https://api.github.com";

/// Le impostazioni del controllo, dall'ambiente o date dalle prove.
#[derive(Debug, Clone)]
pub struct Impostazioni {
    pub repo: String,
    pub api: String,
    pub modo: String,
    /// `ramo` (predefinito) o `release`.
    pub sorgente: String,
    /// Ramo seguito in modo `ramo` (predefinito `main`).
    pub ramo: String,
    /// Minimo tra due controlli forzati. Le prove possono metterlo a 0.
    pub intervallo_forza_ms: i64,
}

/// Le impostazioni imposte dalle prove al posto dell'ambiente (l'ambiente non si cambia senza
/// `unsafe`).
static PER_PROVE: Mutex<Option<Impostazioni>> = Mutex::new(None);

/// Per le prove: usa queste impostazioni invece dell'ambiente (`None` torna all'ambiente).
#[doc(hidden)]
pub fn imposta_per_prove(imp: Option<Impostazioni>) {
    let mut g = PER_PROVE.lock().unwrap_or_else(|e| e.into_inner());
    *g = imp;
}

#[doc(hidden)]
pub fn azzera_per_prove() {
    *lock_cache() = None;
    webhook::azzera();
}

impl Impostazioni {
    /// Quelle delle prove, se ci sono, altrimenti quelle dell'ambiente.
    pub fn correnti() -> Self {
        PER_PROVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(Self::da_ambiente)
    }

    pub fn da_ambiente() -> Self {
        let leggi = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let modo = match leggi("XBOT_AGGIORNAMENTO").as_deref() {
            Some(m @ ("avvisa" | "auto" | "no")) => m.to_string(),
            _ => "avvisa".into(),
        };
        let sorgente = match leggi("XBOT_AGGIORNAMENTO_SORGENTE").as_deref() {
            Some("release") => "release".into(),
            _ => "ramo".into(),
        };
        let ramo = leggi("XBOT_RAMO").unwrap_or_else(|| "main".into());
        Self {
            repo: leggi("XBOT_REPO").unwrap_or_else(|| REPO_PREDEFINITO.into()),
            api: leggi("XBOT_GITHUB_API")
                .unwrap_or_else(|| API_PREDEFINITA.into())
                .trim_end_matches('/')
                .to_string(),
            modo,
            sorgente,
            ramo,
            intervallo_forza_ms: INTERVALLO_FORZA_MS,
        }
    }
}

/// Un controllo in cache: per quale repository, quando, con quale esito e i confronti già fatti.
#[derive(Debug, Clone)]
struct ConfrontoMemorizzato {
    installato: String,
    remoto: String,
    esito: Result<Decisione, String>,
}

#[derive(Debug, Clone)]
struct Controllo {
    chiave: String,
    ms: i64,
    esito: Result<Remota, String>,
    confronti: Vec<ConfrontoMemorizzato>,
}

struct Lettura {
    remota: Result<Remota, String>,
    decisione: Result<Decisione, String>,
    ms: i64,
}

static CACHE: Mutex<Option<Controllo>> = Mutex::new(None);
static IN_CORSO: Mutex<Option<std::process::Child>> = Mutex::new(None);

fn lock_cache() -> std::sync::MutexGuard<'static, Option<Controllo>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

fn chiave(imp: &Impostazioni) -> String {
    format!("{}|{}|{}|{}", imp.api, imp.repo, imp.sorgente, imp.ramo)
}

pub(super) fn invalida_cache() {
    *lock_cache() = None;
}

fn memorizza(
    chiave: String,
    ms: i64,
    esito: Result<Remota, String>,
    confronti: Vec<ConfrontoMemorizzato>,
) {
    *lock_cache() = Some(Controllo {
        chiave,
        ms,
        esito,
        confronti,
    });
}

fn aggiungi_confronto(installato: &str, remoto: &str, esito: Result<Decisione, String>) {
    let mut g = lock_cache();
    if let Some(c) = g.as_mut() {
        c.confronti
            .retain(|x| x.installato != installato || x.remoto != remoto);
        c.confronti.push(ConfrontoMemorizzato {
            installato: installato.to_string(),
            remoto: remoto.to_string(),
            esito,
        });
    }
}

/// Il messaggio di blocco in cache, se l'ultimo controllo ha detto di non aggiornare.
pub fn motivo_blocco(installata: &str) -> Option<String> {
    if let Some(t) = webhook::motivo_blocco(installata) {
        return Some(t);
    }
    let g = lock_cache();
    let c = g.as_ref()?;
    let r = c.esito.as_ref().ok()?;
    let conf = c
        .confronti
        .iter()
        .find(|x| x.installato == installata && x.remoto == r.tag)?;
    match &conf.esito {
        Ok(d) if d.bloccato => Some(
            d.messaggio
                .clone()
                .unwrap_or_else(|| "aggiornamento bloccato".into()),
        ),
        _ => None,
    }
}

async fn leggi(imp: &Impostazioni, installata: &str, forza: bool, ora: i64) -> Lettura {
    let chiave = chiave(imp);
    let pronto = {
        let g = lock_cache();
        g.as_ref()
            .filter(|c| {
                c.chiave == chiave && cache_ancora_valida(forza, ora, c.ms, imp.intervallo_forza_ms)
            })
            .cloned()
    };
    if let Some(c) = pronto {
        return completa(imp, installata, c).await;
    }
    let esito = leggi_remota(imp).await;
    let decisione = match &esito {
        Ok(r) => decidi(imp, installata, r).await,
        Err(_) => Ok(Decisione::sconosciuto()),
    };
    let confronti = match &esito {
        Ok(r) => vec![ConfrontoMemorizzato {
            installato: installata.to_string(),
            remoto: r.tag.clone(),
            esito: decisione.clone(),
        }],
        Err(_) => Vec::new(),
    };
    let ms = ora;
    memorizza(chiave, ms, esito.clone(), confronti);
    Lettura {
        remota: esito,
        decisione,
        ms,
    }
}

async fn completa(imp: &Impostazioni, installata: &str, c: Controllo) -> Lettura {
    let Ok(r) = c.esito.clone() else {
        return Lettura {
            remota: c.esito,
            decisione: Ok(Decisione::sconosciuto()),
            ms: c.ms,
        };
    };
    if let Some(g) = c
        .confronti
        .iter()
        .find(|x| x.installato == installata && x.remoto == r.tag)
    {
        return Lettura {
            remota: Ok(r),
            decisione: g.esito.clone(),
            ms: c.ms,
        };
    }
    let decisione = decidi(imp, installata, &r).await;
    aggiungi_confronto(installata, &r.tag, decisione.clone());
    Lettura {
        remota: Ok(r),
        decisione,
        ms: c.ms,
    }
}

/// Il corpo di `GET /aggiornamenti`.
fn corpo(
    installata: &str,
    data_installata: Option<&str>,
    lettura: &Lettura,
    imp: &Impostazioni,
) -> Value {
    let ramo = if imp.sorgente == "release" {
        Value::Null
    } else {
        json!(imp.ramo)
    };
    let mut v = json!({
        "versione_installata": installata,
        "data_installata": data_installata,
        "controllato_ms": lettura.ms,
        "modo": imp.modo,
        "sorgente": imp.sorgente,
        "ramo": ramo,
    });
    match &lettura.remota {
        Err(e) => {
            v["versione_remota"] = Value::Null;
            v["disponibile"] = Value::Null;
            v["bloccato"] = json!(false);
            v["messaggio"] = Value::Null;
            v["note_url"] = Value::Null;
            v["data_remota"] = Value::Null;
            v["autore"] = Value::Null;
            v["messaggio_commit"] = Value::Null;
            v["stato"] = json!("sconosciuto");
            v["errore"] = json!(e);
        }
        Ok(r) => {
            v["versione_remota"] = json!(r.tag);
            v["note_url"] = json!(r.note_url);
            v["data_remota"] = json!(r.data);
            v["autore"] = json!(r.autore);
            v["messaggio_commit"] = json!(r.messaggio_commit);
            match &lettura.decisione {
                Err(e) => {
                    v["disponibile"] = Value::Null;
                    v["bloccato"] = json!(false);
                    v["messaggio"] = Value::Null;
                    v["stato"] = json!("sconosciuto");
                    v["errore"] = json!(e);
                }
                Ok(d) => {
                    v["disponibile"] = match d.disponibile {
                        Some(b) => json!(b),
                        None => Value::Null,
                    };
                    v["bloccato"] = json!(d.bloccato);
                    v["messaggio"] = json!(d.messaggio);
                    v["stato"] = json!(d.stato);
                }
            }
        }
    }
    v
}

#[derive(Deserialize)]
pub struct Forza {
    #[serde(default)]
    pub forza: Option<String>,
}

/// `GET /aggiornamenti[?forza=1]`.
pub async fn stato(State(s): State<Stato>, Query(f): Query<Forza>) -> Json<Value> {
    let imp = Impostazioni::correnti();
    let forza = matches!(f.forza.as_deref(), Some("1" | "true" | "si"));
    let (installata, data) = xbot_core::dettaglio_versione(&s.servizi.cartella_dati);
    let ora = ora_ms();
    let lettura = if let Some((r, d, ms)) = webhook::pronto(&imp, forza, ora) {
        Lettura {
            remota: Ok(r),
            decisione: Ok(d),
            ms,
        }
    } else {
        leggi(&imp, &installata, forza, ora).await
    };
    Json(corpo(&installata, data.as_deref(), &lettura, &imp))
}

/// Il comando dell'aggiornamento: `XBOT_AGGIORNA_COMANDO` (lanciato con `sh -c`), altrimenti
/// `<XBOT_SORGENTE>/installa.sh --aggiorna --si` e, in modo `ramo`, `--ramo <ramo>`.
pub fn comando() -> Option<(String, Vec<String>)> {
    let leggi = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    if let Some(c) = leggi("XBOT_AGGIORNA_COMANDO") {
        return Some(("sh".into(), vec!["-c".into(), c]));
    }
    let sorgente = PathBuf::from(leggi("XBOT_SORGENTE")?);
    let imp = Impostazioni::correnti();
    let mut argomenti = vec!["--aggiorna".into(), "--si".into()];
    if imp.sorgente != "release" && remoto::ramo_valido(&imp.ramo) {
        argomenti.push("--ramo".into());
        argomenti.push(imp.ramo);
    }
    Some((
        sorgente.join("installa.sh").to_string_lossy().into_owned(),
        argomenti,
    ))
}

/// Lancia l'aggiornamento staccato dal server (nuovo gruppo di processi), con l'uscita in
/// `<dati>/aggiornamenti.log`. Errore se il modo è `no`, se manca il comando o se uno è in corso.
pub fn avvia_in(
    dati: &Path,
    modo: &str,
    cmd: Option<(String, Vec<String>)>,
) -> Result<u32, Errore> {
    if modo == "no" {
        return Err(Errore::nuovo(
            Codice::AggiornamentiDisattivati,
            "gli aggiornamenti dall'app sono spenti (XBOT_AGGIORNAMENTO=no)",
        ));
    }
    let Some((prog, argomenti)) = cmd else {
        return Err(Errore::nuovo(
            Codice::SorgenteSconosciuta,
            "non so dove sta il sorgente: serve XBOT_SORGENTE (o XBOT_AGGIORNA_COMANDO)",
        ));
    };
    let mut g = IN_CORSO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(figlio) = g.as_mut()
        && matches!(figlio.try_wait(), Ok(None))
    {
        return Err(Errore::nuovo(
            Codice::InCorso,
            "un aggiornamento è già in corso",
        ));
    }
    std::fs::create_dir_all(dati)
        .map_err(|e| Errore::interno(format!("{}: {e}", dati.display())))?;
    let log = dati.join("aggiornamenti.log");
    let apri = || {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .map_err(|e| Errore::interno(format!("{}: {e}", log.display())))
    };
    let (out, err) = (apri()?, apri()?);
    {
        use std::io::Write;
        let mut o = &out;
        let _ = writeln!(
            o,
            "--- {} aggiornamento avviato dall'app",
            chrono::Local::now().format("%Y-%m-%d %H:%M")
        );
    }
    let mut c = std::process::Command::new(&prog);
    c.args(&argomenti)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    let figlio = c
        .spawn()
        .map_err(|e| Errore::interno(format!("{prog} non parte: {e}")))?;
    let pid = figlio.id();
    *g = Some(figlio);
    tracing::info!(pid, "aggiornamento avviato");
    Ok(pid)
}

/// `POST /aggiornamenti/avvia` → 202 `{avviato: true}`.
pub async fn avvia(State(s): State<Stato>) -> Result<(StatusCode, Json<Value>), ErroreHttp> {
    let imp = Impostazioni::correnti();
    let dati = s.servizi.cartella_dati.clone();
    let installata = xbot_core::versione_installata(&dati);
    if let Some(t) = motivo_blocco(&installata) {
        return Err(Errore::nuovo(Codice::RichiestaNonValida, t).into());
    }
    let pid = tokio::task::spawn_blocking(move || avvia_in(&dati, &imp.modo, comando()))
        .await
        .map_err(|e| Errore::interno(e.to_string()))??;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "avviato": true, "pid": pid })),
    ))
}

#[cfg(test)]
mod test {
    use super::*;

    fn lettura_err(testo: &str) -> Lettura {
        Lettura {
            remota: Err(testo.into()),
            decisione: Ok(Decisione::sconosciuto()),
            ms: 5,
        }
    }

    fn imp(modo: &str) -> Impostazioni {
        Impostazioni {
            repo: "AndyTrust/XBot".into(),
            api: "https://api.github.com".into(),
            modo: modo.into(),
            sorgente: "ramo".into(),
            ramo: "main".into(),
            intervallo_forza_ms: INTERVALLO_FORZA_MS,
        }
    }

    #[test]
    fn corpo_con_errore_e_blocco() {
        let i = imp("avvisa");
        let v = corpo("0.1.0", None, &lettura_err("GitHub non risponde"), &i);
        assert_eq!(v["disponibile"], Value::Null);
        assert_eq!(v["errore"], "GitHub non risponde");
        assert_eq!(v["versione_installata"], "0.1.0");
        assert_eq!(v["bloccato"], false);
        let lettura = Lettura {
            remota: Ok(Remota {
                tag: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
                note_url: Some("https://x/c".into()),
                data: Some("2026-12-06T12:00:00Z".into()),
                autore: None,
                messaggio_commit: None,
            }),
            decisione: Ok(Decisione::bloccato("main")),
            ms: 5,
        };
        let v = corpo(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            Some("2026-10-25 18:00"),
            &lettura,
            &i,
        );
        assert_eq!(v["disponibile"], false);
        assert_eq!(v["bloccato"], true);
        assert_eq!(v["stato"], "bloccato");
        assert!(
            v["messaggio"]
                .as_str()
                .unwrap()
                .contains("non sono su main")
        );
        assert!(v.get("errore").is_none());
        assert_eq!(v["data_installata"], "2026-10-25 18:00");
        assert_eq!(v["data_remota"], "2026-12-06T12:00:00Z");
    }

    #[test]
    fn modo_no_e_sorgente() {
        let dir = std::env::temp_dir().join(format!("xbot-agg-{}", xbot_core::nuovo_id()));
        let e = avvia_in(&dir, "no", Some(("true".into(), vec![]))).unwrap_err();
        assert_eq!(e.codice, Codice::AggiornamentiDisattivati);
        let e = avvia_in(&dir, "avvisa", None).unwrap_err();
        assert_eq!(e.codice, Codice::SorgenteSconosciuta);
    }

    #[test]
    fn un_avvio_alla_volta() {
        let dir = std::env::temp_dir().join(format!("xbot-agg-{}", xbot_core::nuovo_id()));
        let lento = Some(("sh".into(), vec!["-c".into(), "sleep 2; echo fatto".into()]));
        avvia_in(&dir, "avvisa", lento.clone()).unwrap();
        let e = avvia_in(&dir, "auto", lento).unwrap_err();
        assert_eq!(e.codice, Codice::InCorso);
        std::thread::sleep(std::time::Duration::from_millis(2300));
        avvia_in(&dir, "avvisa", Some(("true".into(), vec![]))).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let log = std::fs::read_to_string(dir.join("aggiornamenti.log")).unwrap();
        assert!(
            log.contains("fatto") && log.matches("aggiornamento avviato").count() == 2,
            "{log}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
