//! Lettura di GitHub e decisione «si può aggiornare».
//!
//! Modo `ramo`: il commit in testa al ramo (`/commits/<ramo>`) e il confronto
//! `/compare/<installato>...<remoto>`. `ahead` = l'installato è un antenato, si può aggiornare.
//! `behind` e `diverged` = l'installato ha commit che il remoto non ha: niente tasto.
//! Modo `release`: l'ultima Release, confrontata per numeri di versione.

use std::time::Duration;

use serde_json::Value;

use super::Impostazioni;

/// Quanto vale un controllo (6 ore).
pub const DURATA_CACHE_MS: i64 = 6 * 60 * 60 * 1000;
/// Un «Controlla adesso» non richiama GitHub se l'ultimo controllo è più recente di così.
pub const INTERVALLO_FORZA_MS: i64 = 30_000;

/// Il commit o il tag letto da GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remota {
    pub tag: String,
    pub note_url: Option<String>,
    pub data: Option<String>,
    pub autore: Option<String>,
    pub messaggio_commit: Option<String>,
}

/// Se il tasto «Aggiorna ora» si può offrire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decisione {
    pub disponibile: Option<bool>,
    pub bloccato: bool,
    pub messaggio: Option<String>,
    /// `aggiornabile`, `aggiornato`, `bloccato`, `sconosciuto`.
    pub stato: &'static str,
}

impl Decisione {
    pub fn aggiornabile() -> Self {
        Self {
            disponibile: Some(true),
            bloccato: false,
            messaggio: None,
            stato: "aggiornabile",
        }
    }

    pub fn aggiornato() -> Self {
        Self {
            disponibile: Some(false),
            bloccato: false,
            messaggio: None,
            stato: "aggiornato",
        }
    }

    pub fn bloccato(ramo: &str) -> Self {
        Self {
            disponibile: Some(false),
            bloccato: true,
            messaggio: Some(messaggio_blocco(ramo)),
            stato: "bloccato",
        }
    }

    pub fn non_verifico(ramo: &str) -> Self {
        Self {
            disponibile: Some(false),
            bloccato: true,
            messaggio: Some(format!(
                "Non verifico se la versione installata è su {ramo}: aggiornamento bloccato"
            )),
            stato: "bloccato",
        }
    }

    pub fn sconosciuto() -> Self {
        Self {
            disponibile: None,
            bloccato: false,
            messaggio: None,
            stato: "sconosciuto",
        }
    }
}

/// La frase quando l'installato non è un antenato del remoto.
pub fn messaggio_blocco(ramo: &str) -> String {
    format!("La versione installata ha modifiche che non sono su {ramo}: aggiornamento bloccato")
}

/// `ahead` = aggiornabile, `identical` = già quella, `behind` e `diverged` = bloccato.
pub fn decisione_da_stato(stato: &str, ramo: &str) -> Decisione {
    match stato {
        "ahead" => Decisione::aggiornabile(),
        "identical" => Decisione::aggiornato(),
        "behind" | "diverged" => Decisione::bloccato(ramo),
        _ => Decisione::non_verifico(ramo),
    }
}

/// Vero se la cache copre ancora questo momento. Con `forza`, vale solo l'intervallo minimo.
pub fn cache_ancora_valida(
    forza: bool,
    ora: i64,
    cached_ms: i64,
    intervallo_forza_ms: i64,
) -> bool {
    let eta = ora.saturating_sub(cached_ms);
    if forza {
        intervallo_forza_ms > 0 && eta < intervallo_forza_ms
    } else {
        eta < DURATA_CACHE_MS
    }
}

/// Due hash dello stesso commit (intero, o uno prefisso di almeno 7 cifre esadecimali).
pub fn stesso_commit(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.eq_ignore_ascii_case(b) && e_hex(a) {
        return true;
    }
    prefisso_hex(a, b) || prefisso_hex(b, a)
}

fn e_hex(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn prefisso_hex(corto: &str, lungo: &str) -> bool {
    (7..40).contains(&corto.len())
        && lungo.len() == 40
        && corto.bytes().all(|c| c.is_ascii_hexdigit())
        && lungo
            .to_ascii_lowercase()
            .starts_with(&corto.to_ascii_lowercase())
}

/// Il push è un avanti veloce a partire dal commit installato, oppure è lo stesso commit.
/// `None` se serve il confronto su GitHub (per esempio un push forzato).
pub fn prova_locale(
    installata: &str,
    prima: &str,
    commit: &str,
    forzato: bool,
) -> Option<Decisione> {
    if stesso_commit(installata, commit) {
        return Some(Decisione::aggiornato());
    }
    if !forzato && !prima.is_empty() && stesso_commit(installata, prima) {
        return Some(Decisione::aggiornabile());
    }
    None
}

pub fn repo_valido(repo: &str) -> bool {
    let Some((a, b)) = repo.split_once('/') else {
        return false;
    };
    let ok = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
    };
    ok(a) && ok(b)
}

pub fn ramo_valido(ramo: &str) -> bool {
    !ramo.is_empty()
        && !ramo.starts_with('-')
        && !ramo.contains("..")
        && !ramo.starts_with('/')
        && !ramo.ends_with('/')
        && ramo
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b'/'))
}

fn codifica_ref(r: &str) -> String {
    let mut o = String::new();
    for b in r.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char);
            }
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// La Release `remota` è più nuova di quella in opera? Con due versioni numeriche si confrontano
/// i numeri; altrimenti (un hash di commit) è nuova se è diversa.
pub fn piu_nuova(remota: &str, installata: &str) -> bool {
    let pulisci = |v: &str| v.trim().trim_start_matches(['v', 'V']).to_string();
    if pulisci(remota) == pulisci(installata) {
        return false;
    }
    match (numeri(remota), numeri(installata)) {
        (Some(r), Some(i)) => r > i,
        _ => true,
    }
}

fn numeri(v: &str) -> Option<Vec<u64>> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    if v.is_empty() {
        return None;
    }
    v.split('.').map(|p| p.parse().ok()).collect()
}

pub fn prima_riga(t: &str) -> String {
    let riga = t.lines().next().unwrap_or("").trim();
    let mut s: String = riga.chars().take(200).collect();
    if riga.chars().count() > 200 {
        s.push('…');
    }
    s
}

async fn chiedi(imp: &Impostazioni, percorso: &str) -> Result<Value, String> {
    if !repo_valido(&imp.repo) {
        return Err("XBOT_REPO non è nel formato proprietario/nome".into());
    }
    let url = format!(
        "{}/repos/{}{percorso}",
        imp.api.trim_end_matches('/'),
        imp.repo
    );
    let cliente = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(format!("XBot/{}", xbot_core::VERSIONE))
        .build()
        .map_err(|e| format!("client HTTP: {e}"))?;
    let r = cliente
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("GitHub non risponde: {e}"))?;
    let stato = r.status();
    if !stato.is_success() {
        return Err(format!("GitHub risponde {}", stato.as_u16()));
    }
    r.json()
        .await
        .map_err(|e| format!("risposta di GitHub non valida: {e}"))
}

/// L'ultima Release, oppure il commit in testa al ramo. Nessun clone.
pub async fn leggi_remota(imp: &Impostazioni) -> Result<Remota, String> {
    if imp.sorgente == "release" {
        leggi_release(imp).await
    } else {
        leggi_ramo(imp).await
    }
}

async fn leggi_release(imp: &Impostazioni) -> Result<Remota, String> {
    let v = chiedi(imp, "/releases/latest").await?;
    let tag = v["tag_name"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .ok_or("la Release non ha tag_name")?
        .to_string();
    Ok(Remota {
        tag,
        note_url: v["html_url"].as_str().map(str::to_string),
        data: None,
        autore: None,
        messaggio_commit: None,
    })
}

async fn leggi_ramo(imp: &Impostazioni) -> Result<Remota, String> {
    if !ramo_valido(&imp.ramo) {
        return Err(format!("ramo «{}» non valido", imp.ramo));
    }
    let v = chiedi(imp, &format!("/commits/{}", codifica_ref(&imp.ramo))).await?;
    let tag = v["sha"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .ok_or("il commit non ha sha")?
        .to_string();
    let autore = v["author"]["login"]
        .as_str()
        .or_else(|| v["commit"]["author"]["name"].as_str())
        .map(str::to_string);
    let messaggio = v["commit"]["message"].as_str().map(prima_riga);
    Ok(Remota {
        tag,
        note_url: v["html_url"].as_str().map(str::to_string),
        data: v["commit"]["committer"]["date"]
            .as_str()
            .map(str::to_string),
        autore,
        messaggio_commit: messaggio.filter(|m| !m.is_empty()),
    })
}

/// Confronta l'installato col remoto. Un 404 o uno stato ignoto non offre l'aggiornamento.
pub async fn confronta(
    imp: &Impostazioni,
    installata: &str,
    remoto: &str,
) -> Result<Decisione, String> {
    if stesso_commit(installata, remoto) {
        return Ok(Decisione::aggiornato());
    }
    let percorso = format!(
        "/compare/{}...{}",
        codifica_ref(installata),
        codifica_ref(remoto)
    );
    match chiedi(imp, &percorso).await {
        Err(e) if e.contains("404") || e.contains("422") => Ok(Decisione::non_verifico(&imp.ramo)),
        Err(e) => Err(e),
        Ok(v) => Ok(decisione_da_stato(
            v["status"].as_str().unwrap_or(""),
            &imp.ramo,
        )),
    }
}

/// Decide se l'aggiornamento si può offrire. In modo `release` conta solo il numero di versione.
pub async fn decidi(
    imp: &Impostazioni,
    installata: &str,
    remota: &Remota,
) -> Result<Decisione, String> {
    if imp.sorgente == "release" {
        return Ok(if piu_nuova(&remota.tag, installata) {
            Decisione::aggiornabile()
        } else {
            Decisione::aggiornato()
        });
    }
    if stesso_commit(installata, &remota.tag) {
        return Ok(Decisione::aggiornato());
    }
    confronta(imp, installata, &remota.tag).await
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn confronto_dei_tag() {
        assert!(piu_nuova("v2026.10.26", "v2026.10.25"));
        assert!(piu_nuova("v2026.10.25.1", "v2026.10.25"));
        assert!(!piu_nuova("v2026.10.25", "2026.10.25"));
        assert!(!piu_nuova("v2026.10.24", "v2026.10.25"));
        assert!(piu_nuova("v2026.10.25", "0.1.0"));
        assert!(piu_nuova("v2026.10.25", "abc1234"));
        assert!(!piu_nuova("abc1234", "abc1234"));
    }

    #[test]
    fn stati_del_confronto() {
        let frase =
            "La versione installata ha modifiche che non sono su main: aggiornamento bloccato";
        assert_eq!(messaggio_blocco("main"), frase);
        assert_eq!(
            decisione_da_stato("ahead", "main"),
            Decisione::aggiornabile()
        );
        assert_eq!(
            decisione_da_stato("identical", "main"),
            Decisione::aggiornato()
        );
        let dietro = decisione_da_stato("behind", "main");
        let divergente = decisione_da_stato("diverged", "main");
        assert!(dietro.bloccato && divergente.bloccato);
        assert_eq!(dietro.disponibile, Some(false));
        assert_eq!(dietro.messaggio.as_deref(), Some(frase));
        assert_eq!(divergente.messaggio.as_deref(), Some(frase));
        let ignoto = decisione_da_stato("boh", "main");
        assert!(ignoto.bloccato);
        assert_eq!(ignoto.disponibile, Some(false));
        assert!(ignoto.messaggio.unwrap().contains("Non verifico"));
    }

    #[test]
    fn stesso_commit_e_prova_locale() {
        let pieno = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        assert!(stesso_commit(pieno, pieno));
        assert!(stesso_commit("aaaaaaa", pieno));
        assert!(!stesso_commit("bbbbbbb", pieno));
        assert!(!stesso_commit("v2026.10.25", pieno));
        assert!(!stesso_commit("", pieno));
        assert_eq!(
            prova_locale(
                pieno,
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                pieno,
                false
            ),
            Some(Decisione::aggiornato())
        );
        let prima = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        assert_eq!(
            prova_locale(prima, prima, pieno, false),
            Some(Decisione::aggiornabile())
        );
        assert_eq!(prova_locale(prima, prima, pieno, true), None);
        assert_eq!(prova_locale("0.1.0", prima, pieno, false), None);
    }

    #[test]
    fn cache_e_forza() {
        assert!(cache_ancora_valida(false, 1_000, 0, INTERVALLO_FORZA_MS));
        assert!(!cache_ancora_valida(
            false,
            DURATA_CACHE_MS,
            0,
            INTERVALLO_FORZA_MS
        ));
        assert!(cache_ancora_valida(true, 10_000, 0, INTERVALLO_FORZA_MS));
        assert!(!cache_ancora_valida(
            true,
            INTERVALLO_FORZA_MS,
            0,
            INTERVALLO_FORZA_MS
        ));
        assert!(!cache_ancora_valida(true, 0, 0, 0));
    }

    #[test]
    fn nomi_validi() {
        assert!(repo_valido("AndyTrust/XBot"));
        assert!(repo_valido("prova/xbot"));
        assert!(!repo_valido("AndyTrust"));
        assert!(!repo_valido("a/b/c"));
        assert!(!repo_valido("../XBot"));
        assert!(ramo_valido("main"));
        assert!(ramo_valido("feature/x"));
        assert!(!ramo_valido(".."));
        assert!(!ramo_valido("-main"));
        assert!(!ramo_valido(""));
    }
}
