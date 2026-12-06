//! Webhook firmato di GitHub: solo l'avviso di un push sul ramo seguito.
//!
//! Verifica `X-Hub-Signature-256` (HMAC-SHA256, confronto a tempo costante). Se
//! `XBOT_GITHUB_WEBHOOK_SECRET` manca, risponde 404. Un push valido invalida la cache e
//! segna commit, autore e messaggio. Non lancia `installa.sh` e non riavvia niente.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use xbot_core::ora_ms;

use super::remoto::{self, Decisione, Remota, prima_riga};
use super::{Impostazioni, invalida_cache};
use crate::cliente::IpCliente;
use crate::push::{self, Notifica};
use crate::stato::Stato;

/// Corpo massimo del webhook (1 MiB).
pub const LIMITE_WEBHOOK: usize = 1024 * 1024;
const MASSIMO_RICHIESTE: u32 = 30;
const FINESTRA_MS: i64 = 60_000;

struct Avviso {
    commit: String,
    autore: String,
    messaggio: String,
    data: Option<String>,
    ms: i64,
    ramo: String,
    repo: String,
    decisione: Option<Decisione>,
}

enum OrigineSegreto {
    Ambiente,
    Assente,
    Valore(String),
}

static AVVISO: Mutex<Option<Avviso>> = Mutex::new(None);
static NOTIFICATO: Mutex<Option<String>> = Mutex::new(None);
static SEGRETO: Mutex<OrigineSegreto> = Mutex::new(OrigineSegreto::Ambiente);
static LIMITE: AtomicUsize = AtomicUsize::new(LIMITE_WEBHOOK);
static CONTEGGI: LazyLock<Mutex<HashMap<String, (i64, u32)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn lock_avviso() -> std::sync::MutexGuard<'static, Option<Avviso>> {
    AVVISO.lock().unwrap_or_else(|e| e.into_inner())
}

/// Per le prove: `None` legge l'ambiente, `Some(None)` è il webhook spento, `Some(Some)` è il segreto.
#[doc(hidden)]
pub fn imposta_segreto_per_prove(v: Option<Option<String>>) {
    let mut g = SEGRETO.lock().unwrap_or_else(|e| e.into_inner());
    *g = match v {
        None => OrigineSegreto::Ambiente,
        Some(None) => OrigineSegreto::Assente,
        Some(Some(s)) => OrigineSegreto::Valore(s),
    };
}

#[doc(hidden)]
pub fn imposta_limite_per_prove(n: Option<usize>) {
    LIMITE.store(n.unwrap_or(LIMITE_WEBHOOK), Ordering::SeqCst);
}

pub(super) fn azzera() {
    *lock_avviso() = None;
    *NOTIFICATO.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *CONTEGGI.lock().unwrap_or_else(|e| e.into_inner()) = HashMap::new();
    imposta_segreto_per_prove(None);
    imposta_limite_per_prove(None);
}

fn segreto() -> Option<String> {
    let g = SEGRETO.lock().unwrap_or_else(|e| e.into_inner());
    match &*g {
        OrigineSegreto::Assente => None,
        OrigineSegreto::Valore(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        OrigineSegreto::Ambiente => std::env::var("XBOT_GITHUB_WEBHOOK_SECRET")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    }
}

/// Se l'avviso dice che l'aggiornamento è bloccato e l'installato non è già il commit nuovo.
pub(super) fn motivo_blocco(installata: &str) -> Option<String> {
    let g = lock_avviso();
    let a = g.as_ref()?;
    let d = a.decisione.as_ref()?;
    if !d.bloccato || remoto::stesso_commit(installata, &a.commit) {
        return None;
    }
    d.messaggio.clone()
}

/// Se l'avviso è ancora fresco e la decisione c'è, il GET non richiama GitHub.
pub(super) fn pronto(
    imp: &Impostazioni,
    forza: bool,
    ora: i64,
) -> Option<(Remota, Decisione, i64)> {
    let a = {
        let g = lock_avviso();
        g.as_ref()?.clone_dati()
    };
    if imp.sorgente == "release" || a.ramo != imp.ramo || a.repo != imp.repo {
        return None;
    }
    if !remoto::cache_ancora_valida(forza, ora, a.ms, imp.intervallo_forza_ms) {
        return None;
    }
    let d = a.decisione.clone()?;
    Some((a.remota(imp), d, a.ms))
}

struct DatiAvviso {
    commit: String,
    ramo: String,
    repo: String,
    ms: i64,
    decisione: Option<Decisione>,
    autore: String,
    messaggio: String,
    data: Option<String>,
}

impl Avviso {
    fn clone_dati(&self) -> DatiAvviso {
        DatiAvviso {
            commit: self.commit.clone(),
            ramo: self.ramo.clone(),
            repo: self.repo.clone(),
            ms: self.ms,
            decisione: self.decisione.clone(),
            autore: self.autore.clone(),
            messaggio: self.messaggio.clone(),
            data: self.data.clone(),
        }
    }
}

impl DatiAvviso {
    fn remota(&self, imp: &Impostazioni) -> Remota {
        Remota {
            tag: self.commit.clone(),
            note_url: Some(format!(
                "https://github.com/{}/commit/{}",
                imp.repo, self.commit
            )),
            data: self.data.clone(),
            autore: Some(self.autore.clone()).filter(|s| !s.is_empty()),
            messaggio_commit: Some(self.messaggio.clone()).filter(|s| !s.is_empty()),
        }
    }
}

fn hmac_sha256(chiave: &[u8], messaggio: &[u8]) -> [u8; 32] {
    const BLOCCO: usize = 64;
    let mut chiave_blocco = [0u8; BLOCCO];
    if chiave.len() > BLOCCO {
        let h = Sha256::digest(chiave);
        chiave_blocco[..h.len()].copy_from_slice(&h);
    } else {
        chiave_blocco[..chiave.len()].copy_from_slice(chiave);
    }
    let mut ipad = [0u8; BLOCCO];
    let mut opad = [0u8; BLOCCO];
    for i in 0..BLOCCO {
        ipad[i] = chiave_blocco[i] ^ 0x36;
        opad[i] = chiave_blocco[i] ^ 0x5c;
    }
    let mut interno = Sha256::new();
    interno.update(ipad);
    interno.update(messaggio);
    let interno = interno.finalize();
    let mut esterno = Sha256::new();
    esterno.update(opad);
    esterno.update(interno);
    let out = esterno.finalize();
    let mut mac = [0u8; 32];
    mac.copy_from_slice(&out);
    mac
}

fn a_hex(b: &[u8]) -> String {
    const CIFRE: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for byte in b {
        s.push(CIFRE[(byte >> 4) as usize] as char);
        s.push(CIFRE[(byte & 0xf) as usize] as char);
    }
    s
}

fn da_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut o = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        o.push((val_hex(bytes[i])? << 4) | val_hex(bytes[i + 1])?);
        i += 2;
    }
    Some(o)
}

fn val_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Confronto a tempo costante dei 32 byte del MAC. Le lunghezze diverse sono false.
pub fn uguali_tempo_costante(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn firma_valida(segreto: &str, corpo: &[u8], intestazione: &str) -> bool {
    let mac = hmac_sha256(segreto.as_bytes(), corpo);
    let Some(hex) = intestazione.trim().strip_prefix("sha256=") else {
        return false;
    };
    let Some(data) = da_hex(hex.trim()) else {
        return false;
    };
    uguali_tempo_costante(&mac, &data)
}

/// Intestazione `X-Hub-Signature-256` per le prove. Non è un segreto: il segreto lo passa chi chiama.
#[doc(hidden)]
pub fn intestazione_firma(segreto: &str, corpo: &[u8]) -> String {
    format!("sha256={}", a_hex(&hmac_sha256(segreto.as_bytes(), corpo)))
}

#[derive(Debug, PartialEq, Eq)]
enum EsitoEvento {
    Ping,
    Ignora,
    Push(DatiPush),
}

#[derive(Debug, PartialEq, Eq)]
struct DatiPush {
    commit: String,
    prima: String,
    forzato: bool,
    autore: String,
    messaggio: String,
    data: Option<String>,
}

fn classifica(evento: &str, repo: &str, ramo: &str, corpo: &Value) -> EsitoEvento {
    if evento == "ping" {
        return EsitoEvento::Ping;
    }
    if evento != "push" {
        return EsitoEvento::Ignora;
    }
    let nome = corpo["repository"]["full_name"].as_str().unwrap_or("");
    if nome != repo {
        return EsitoEvento::Ignora;
    }
    if corpo["ref"].as_str() != Some(&format!("refs/heads/{ramo}")) {
        return EsitoEvento::Ignora;
    }
    let dopo = corpo["after"].as_str().unwrap_or("");
    if dopo.is_empty() || dopo.chars().all(|c| c == '0') {
        return EsitoEvento::Ignora;
    }
    let hc = &corpo["head_commit"];
    if hc.is_null() {
        return EsitoEvento::Ignora;
    }
    let commit = hc["id"].as_str().unwrap_or(dopo);
    if commit.is_empty() {
        return EsitoEvento::Ignora;
    }
    let autore = hc["author"]["username"]
        .as_str()
        .or_else(|| hc["author"]["name"].as_str())
        .or_else(|| corpo["pusher"]["name"].as_str())
        .unwrap_or("")
        .to_string();
    EsitoEvento::Push(DatiPush {
        commit: commit.to_string(),
        prima: corpo["before"].as_str().unwrap_or("").to_string(),
        forzato: corpo["forced"].as_bool().unwrap_or(false),
        autore,
        messaggio: hc["message"].as_str().map(prima_riga).unwrap_or_default(),
        data: hc["timestamp"].as_str().map(str::to_string),
    })
}

fn consenti(mappa: &mut HashMap<String, (i64, u32)>, chiave: &str, ora: i64, massimo: u32) -> bool {
    let voce = mappa.entry(chiave.to_string()).or_insert((ora, 0));
    if ora.saturating_sub(voce.0) >= FINESTRA_MS {
        *voce = (ora, 1);
        return true;
    }
    if voce.1 >= massimo {
        return false;
    }
    voce.1 += 1;
    true
}

fn intestazione<'a>(h: &'a HeaderMap, nome: &str) -> &'a str {
    h.get(nome).and_then(|v| v.to_str().ok()).unwrap_or("")
}

fn errore(stato: StatusCode, codice: &str, testo: &str) -> (StatusCode, Json<Value>) {
    (
        stato,
        Json(json!({"errore": {"codice": codice, "testo": testo}})),
    )
}

fn salva(imp: &Impostazioni, dati: &DatiPush, decisione: Option<Decisione>, ms: i64) {
    *lock_avviso() = Some(Avviso {
        commit: dati.commit.clone(),
        autore: dati.autore.clone(),
        messaggio: dati.messaggio.clone(),
        data: dati.data.clone(),
        ms,
        ramo: imp.ramo.clone(),
        repo: imp.repo.clone(),
        decisione,
    });
}

async fn avvisa(s: &Stato, commit: &str, messaggio: &str) {
    {
        let mut g = NOTIFICATO.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_deref() == Some(commit) {
            return;
        }
        *g = Some(commit.to_string());
    }
    let corpo = if messaggio.trim().is_empty() {
        "C'è un commit nuovo su main".into()
    } else {
        prima_riga(messaggio)
    };
    let n = Notifica {
        tipo: "aggiornamento",
        titolo: "Aggiornamento disponibile".into(),
        corpo,
        sessione_id: None,
        assistente_id: None,
    };
    if let Err(e) = push::notifica(s, &reqwest::Client::new(), n).await {
        tracing::warn!(errore = %e, "notifica di aggiornamento non mandata");
    }
}

/// `POST /aggiornamenti/webhook-github`. Non avvia l'aggiornamento.
pub async fn webhook(
    State(s): State<Stato>,
    ip: IpCliente,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    if body.len() > LIMITE.load(Ordering::SeqCst) {
        return errore(
            StatusCode::PAYLOAD_TOO_LARGE,
            "corpo_troppo_grande",
            "corpo troppo grande",
        );
    }
    let Some(segreto) = segreto() else {
        return errore(StatusCode::NOT_FOUND, "non_trovato", "webhook disabilitato");
    };
    let chiave =
        ip.0.map(|i| i.to_string())
            .unwrap_or_else(|| "sconosciuto".into());
    let ora = ora_ms();
    let ammesso = {
        let mut m = CONTEGGI.lock().unwrap_or_else(|e| e.into_inner());
        consenti(&mut m, &chiave, ora, MASSIMO_RICHIESTE)
    };
    if !ammesso {
        return errore(
            StatusCode::TOO_MANY_REQUESTS,
            "troppi_tentativi",
            "troppe richieste al webhook: riprova tra un minuto",
        );
    }
    let firma = intestazione(&headers, "x-hub-signature-256");
    if firma.is_empty() {
        return errore(StatusCode::UNAUTHORIZED, "non_autorizzato", "firma assente");
    }
    if !firma_valida(&segreto, &body, firma) {
        return errore(
            StatusCode::UNAUTHORIZED,
            "non_autorizzato",
            "firma non valida",
        );
    }
    let evento = intestazione(&headers, "x-github-event");
    let corpo: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let imp = Impostazioni::correnti();
    match classifica(evento, &imp.repo, &imp.ramo, &corpo) {
        EsitoEvento::Ping => (
            StatusCode::OK,
            Json(json!({"accettato": true, "avviato": false, "evento": "ping"})),
        ),
        EsitoEvento::Ignora => (
            StatusCode::OK,
            Json(json!({"accettato": false, "avviato": false, "ignorato": true})),
        ),
        EsitoEvento::Push(dati) => {
            let installata = xbot_core::versione_installata(&s.servizi.cartella_dati);
            let decisione = if imp.sorgente == "release" {
                None
            } else if let Some(d) =
                remoto::prova_locale(&installata, &dati.prima, &dati.commit, dati.forzato)
            {
                Some(d)
            } else {
                match remoto::confronta(&imp, &installata, &dati.commit).await {
                    Ok(d) => Some(d),
                    Err(e) => {
                        tracing::warn!(errore = %e, "confronto del webhook non riuscito");
                        None
                    }
                }
            };
            let disponibile = decisione.as_ref().and_then(|d| d.disponibile);
            tracing::info!(
                commit = %dati.commit,
                caratteri = dati.messaggio.len(),
                "webhook: push accettato, nessun avvio"
            );
            salva(&imp, &dati, decisione, ora);
            invalida_cache();
            if disponibile == Some(true) {
                avvisa(&s, &dati.commit, &dati.messaggio).await;
            }
            (
                StatusCode::OK,
                Json(json!({
                    "accettato": true,
                    "avviato": false,
                    "disponibile": disponibile,
                    "commit": dati.commit,
                })),
            )
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn hmac_rfc_e_firma() {
        let chiave = [0x0bu8; 20];
        let mac = hmac_sha256(&chiave, b"Hi There");
        assert_eq!(
            a_hex(&mac),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        let corpo = br#"{"ref":"refs/heads/main"}"#;
        let h = intestazione_firma("segreto-di-prova", corpo);
        assert!(firma_valida("segreto-di-prova", corpo, &h));
        assert!(firma_valida(
            "segreto-di-prova",
            corpo,
            &h.to_ascii_uppercase().replace("SHA256=", "sha256=")
        ));
        assert!(!firma_valida("altro", corpo, &h));
        assert!(!firma_valida("segreto-di-prova", corpo, ""));
        assert!(!firma_valida("segreto-di-prova", corpo, "sha256=00"));
        assert!(!uguali_tempo_costante(&[1, 2], &[1]));
        assert!(uguali_tempo_costante(&[1, 2], &[1, 2]));
        assert!(!uguali_tempo_costante(&[1, 2], &[1, 3]));
    }

    #[test]
    fn solo_push_su_main_del_repo() {
        let spinge = |repo: &str, rami: &str, nome: &str| {
            classifica(
                "push",
                repo,
                "main",
                &json!({
                    "ref": format!("refs/heads/{rami}"),
                    "before": "a".repeat(40),
                    "after": "b".repeat(40),
                    "forced": false,
                    "repository": {"full_name": nome},
                    "head_commit": {
                        "id": "b".repeat(40),
                        "message": "prima riga\nseconda",
                        "author": {"name": "Ada", "username": "ada"}
                    }
                }),
            )
        };
        match spinge("AndyTrust/XBot", "main", "AndyTrust/XBot") {
            EsitoEvento::Push(d) => {
                assert_eq!(d.autore, "ada");
                assert_eq!(d.messaggio, "prima riga");
                assert!(!d.forzato);
            }
            altro => panic!("{altro:?}"),
        }
        assert_eq!(
            spinge("AndyTrust/XBot", "sviluppo", "AndyTrust/XBot"),
            EsitoEvento::Ignora
        );
        assert_eq!(
            spinge("AndyTrust/XBot", "main", "altro/XBot"),
            EsitoEvento::Ignora
        );
        assert_eq!(
            classifica("ping", "AndyTrust/XBot", "main", &json!({})),
            EsitoEvento::Ping
        );
        assert_eq!(
            classifica("pull_request", "AndyTrust/XBot", "main", &json!({})),
            EsitoEvento::Ignora
        );
        assert_eq!(
            classifica(
                "push",
                "AndyTrust/XBot",
                "main",
                &json!({"ref": "refs/heads/main", "after": "0".repeat(40), "repository": {"full_name": "AndyTrust/XBot"}})
            ),
            EsitoEvento::Ignora
        );
    }

    #[test]
    fn limite_semplice() {
        let mut m = HashMap::new();
        for _ in 0..30 {
            assert!(consenti(&mut m, "1.2.3.4", 1_000, 30));
        }
        assert!(!consenti(&mut m, "1.2.3.4", 1_000, 30));
        assert!(consenti(&mut m, "5.6.7.8", 1_000, 30));
        assert!(consenti(&mut m, "1.2.3.4", 1_000 + FINESTRA_MS, 30));
    }
}
