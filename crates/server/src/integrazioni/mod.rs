//! n8n e WAHA: variabili d'ambiente, ultimo evento, elenco dei flussi di esempio.
//! I segreti non escono da `SegretoTesto` e non finiscono nei log.

mod assistente;
pub(crate) mod sonda;
pub mod waha;

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use xbot_core::{Errore, Risposta, SegretoTesto};

/// Un flusso di esempio in `ops/n8n/flussi/`. I flussi veri restano sulla VPS.
pub struct Flusso {
    pub id: &'static str,
    pub nome: &'static str,
    pub file: &'static str,
    /// Percorso dentro n8n, senza il prefisso di `N8N_PATH`.
    pub webhook: &'static str,
}

pub const FLUSSI: &[Flusso] = &[
    Flusso {
        id: "waha-messaggio",
        nome: "WhatsApp in entrata",
        file: "ops/n8n/flussi/waha-messaggio.json",
        webhook: "/webhook/waha-messaggio",
    },
    Flusso {
        id: "manda-whatsapp",
        nome: "Manda WhatsApp",
        file: "ops/n8n/flussi/manda-whatsapp.json",
        webhook: "/webhook/manda-whatsapp",
    },
];

/// Impostazioni lette da `XBOT_N8N_*` e `XBOT_WAHA_*`.
#[derive(Clone, Debug)]
pub struct Integrazioni {
    pub waha_segreto: Option<SegretoTesto>,
    pub waha_url: Option<String>,
    pub waha_chiave: Option<SegretoTesto>,
    pub n8n_url: Option<String>,
    pub n8n_webhook_url: Option<String>,
    pub n8n_percorso: String,
    pub waha_assistente: Option<String>,
    pub includi_propri: bool,
}

impl Default for Integrazioni {
    fn default() -> Self {
        Self {
            waha_segreto: None,
            waha_url: None,
            waha_chiave: None,
            n8n_url: None,
            n8n_webhook_url: None,
            n8n_percorso: "/n8n/".into(),
            waha_assistente: None,
            includi_propri: false,
        }
    }
}

/// Valori già letti dall'ambiente, per le prove senza toccare il processo.
pub struct ValoriIntegrazioni {
    pub waha_segreto: Option<String>,
    pub waha_url: Option<String>,
    pub waha_chiave: Option<String>,
    pub n8n_url: Option<String>,
    pub n8n_webhook_url: Option<String>,
    pub n8n_percorso: Option<String>,
    pub waha_assistente: Option<String>,
    pub includi_propri: Option<String>,
}

impl Integrazioni {
    pub fn da_ambiente() -> Risposta<Self> {
        let leggi = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Self::da_valori(ValoriIntegrazioni {
            waha_segreto: leggi("XBOT_WAHA_SEGRETO"),
            waha_url: leggi("XBOT_WAHA_URL"),
            waha_chiave: leggi("XBOT_WAHA_CHIAVE"),
            n8n_url: leggi("XBOT_N8N_URL"),
            n8n_webhook_url: leggi("XBOT_N8N_WEBHOOK_URL"),
            n8n_percorso: leggi("XBOT_N8N_PERCORSO"),
            waha_assistente: leggi("XBOT_WAHA_ASSISTENTE"),
            includi_propri: leggi("XBOT_WAHA_INCLUDI_PROPRI"),
        })
    }

    pub fn da_valori(v: ValoriIntegrazioni) -> Risposta<Self> {
        let n8n_webhook_url = v
            .n8n_webhook_url
            .as_deref()
            .map(|u| url_http("XBOT_N8N_WEBHOOK_URL", u))
            .transpose()?;
        if let Some(u) = &n8n_webhook_url
            && u.contains("/api/v1/integrazioni/waha/webhook")
        {
            return Err(Errore::non_valida(
                "XBOT_N8N_WEBHOOK_URL non può essere il webhook di XBot: il giro si chiuderebbe",
            ));
        }
        Ok(Self {
            waha_segreto: v.waha_segreto.map(SegretoTesto::from),
            waha_url: v
                .waha_url
                .as_deref()
                .map(|u| url_http("XBOT_WAHA_URL", u))
                .transpose()?,
            waha_chiave: v.waha_chiave.map(SegretoTesto::from),
            n8n_url: v
                .n8n_url
                .as_deref()
                .map(|u| url_http("XBOT_N8N_URL", u))
                .transpose()?,
            n8n_webhook_url,
            n8n_percorso: percorso(v.n8n_percorso)?,
            waha_assistente: id_assistente(v.waha_assistente)?,
            includi_propri: flag("XBOT_WAHA_INCLUDI_PROPRI", v.includi_propri)?,
        })
    }

    /// Dove XBot consegna l'evento. Se manca l'URL dedicato, è la base più il percorso di esempio.
    pub fn webhook_n8n(&self) -> Option<String> {
        if let Some(u) = &self.n8n_webhook_url {
            return Some(u.clone());
        }
        self.n8n_url
            .as_ref()
            .map(|b| format!("{b}/webhook/waha-messaggio"))
    }
}

fn url_http(nome: &str, v: &str) -> Risposta<String> {
    if v.chars().any(char::is_whitespace) {
        return Err(Errore::non_valida(format!("{nome} contiene spazi")));
    }
    if !(v.starts_with("http://") || v.starts_with("https://")) {
        return Err(Errore::non_valida(format!(
            "{nome} vuole un indirizzo http:// o https://"
        )));
    }
    let resto = v
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let host = resto.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') {
        return Err(Errore::non_valida(format!(
            "{nome} non accetta utente e password nell'indirizzo"
        )));
    }
    Ok(v.trim_end_matches('/').to_string())
}

fn percorso(v: Option<String>) -> Risposta<String> {
    let p = v.unwrap_or_else(|| "/n8n/".into());
    let caratteri = p
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/-._".contains(c));
    if !p.starts_with('/')
        || !p.ends_with('/')
        || p.contains("..")
        || p.contains("//")
        || !caratteri
    {
        return Err(Errore::non_valida(
            "XBOT_N8N_PERCORSO vuole un percorso assoluto che finisce con /",
        ));
    }
    Ok(p)
}

fn flag(nome: &str, v: Option<String>) -> Risposta<bool> {
    match v.as_deref() {
        None | Some("0") => Ok(false),
        Some("1") => Ok(true),
        Some(altro) => Err(Errore::non_valida(format!(
            "{nome} vuole 1 o 0, non «{altro}»"
        ))),
    }
}

fn id_assistente(v: Option<String>) -> Risposta<Option<String>> {
    let Some(v) = v else {
        return Ok(None);
    };
    let ok = v.len() <= 64
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !ok {
        return Err(Errore::non_valida("XBOT_WAHA_ASSISTENTE: id non valido"));
    }
    Ok(Some(v))
}

/// L'ultimo evento visto dal processo. Il testo del messaggio non si tiene.
#[derive(Clone, Debug)]
pub struct UltimoEvento {
    pub ricevuto_ms: i64,
    pub evento: String,
    pub sessione: String,
    pub da: String,
    pub lunghezza: usize,
    pub proprio: bool,
    pub ignorato: Option<String>,
    pub inoltrato_n8n: bool,
    pub inoltrato_assistente: bool,
    pub errore: Option<String>,
}

/// Stato mutabile del ponte, dentro `Arc` dello stato del server.
pub struct Ponte {
    config: Mutex<Integrazioni>,
    ultimo: Mutex<Option<UltimoEvento>>,
    http: reqwest::Client,
}

fn blocco<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Ponte {
    pub fn nuovo() -> Risposta<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(8))
            .no_proxy()
            .build()
            .map_err(|e| Errore::interno(format!("client delle integrazioni: {e}")))?;
        Ok(Self {
            config: Mutex::new(Integrazioni::default()),
            ultimo: Mutex::new(None),
            http,
        })
    }

    pub fn imposta(&self, c: Integrazioni) {
        *blocco(&self.config) = c;
    }

    pub fn config(&self) -> Integrazioni {
        blocco(&self.config).clone()
    }

    pub fn registra(&self, e: UltimoEvento) {
        *blocco(&self.ultimo) = Some(e);
    }

    pub fn ultimo(&self) -> Option<UltimoEvento> {
        blocco(&self.ultimo).clone()
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }
}

pub(crate) fn esadecimale(b: &[u8]) -> String {
    const CIFRE: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for byte in b {
        s.push(CIFRE[(byte >> 4) as usize] as char);
        s.push(CIFRE[(byte & 0x0f) as usize] as char);
    }
    s
}

/// Confronto che non si ferma al primo byte diverso.
pub(crate) fn uguale(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut d = a.len() ^ b.len();
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        d |= usize::from(x ^ y);
    }
    d == 0
}

#[cfg(test)]
mod prove {
    use super::*;

    fn vuoti() -> ValoriIntegrazioni {
        ValoriIntegrazioni {
            waha_segreto: None,
            waha_url: None,
            waha_chiave: None,
            n8n_url: None,
            n8n_webhook_url: None,
            n8n_percorso: None,
            waha_assistente: None,
            includi_propri: None,
        }
    }

    #[test]
    fn compone_il_webhook_dalla_base() {
        let mut v = vuoti();
        v.n8n_url = Some("http://127.0.0.1:5678/".into());
        let c = Integrazioni::da_valori(v).unwrap();
        assert_eq!(
            c.webhook_n8n().as_deref(),
            Some("http://127.0.0.1:5678/webhook/waha-messaggio")
        );
        assert_eq!(c.n8n_percorso, "/n8n/");
    }

    #[test]
    fn rifiuta_indirizzi_con_segreto_o_giro() {
        let mut v = vuoti();
        v.n8n_url = Some("http://utente:segreto@n8n:5678".into());
        assert!(Integrazioni::da_valori(v).is_err());
        let mut v = vuoti();
        v.n8n_webhook_url = Some("http://127.0.0.1:8787/api/v1/integrazioni/waha/webhook".into());
        assert!(Integrazioni::da_valori(v).is_err());
        let mut v = vuoti();
        v.includi_propri = Some("forse".into());
        assert!(Integrazioni::da_valori(v).is_err());
    }

    #[test]
    fn flussi_di_esempio_hanno_solo_segnaposto() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ops/n8n/flussi");
        let mut visti = 0;
        for f in FLUSSI {
            let nome = f.file.rsplit('/').next().unwrap_or(f.file);
            let testo = std::fs::read_to_string(dir.join(nome)).unwrap();
            serde_json::from_str::<serde_json::Value>(&testo).unwrap();
            assert!(testo.contains("SEGNAPOSTO"), "{nome}");
            assert!(!testo.contains("eyJ"), "{nome}");
            assert!(!testo.contains("BEGIN "), "{nome}");
            visti += 1;
        }
        assert_eq!(visti, 2);
    }
}
