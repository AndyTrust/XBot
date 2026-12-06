//! Argomenti e ambiente del desktop dell'assistente.
//!
//! Il terminale è ttyd su `127.0.0.1`, sessione tmux `xbot-<id>`, cartella di lavoro della
//! sessione. Chrome resta sullo stesso schermo e sulla rete dell'host: il debug è solo su
//! `127.0.0.1`. I proxy dell'host passano solo se non portano credenziali.

use std::path::Path;

use crate::computer::{self, ALTEZZA, LARGHEZZA};

/// Nome della sessione tmux del terminale. Lo usano ttyd e lo spegnimento.
pub fn sessione_tmux(id: &str) -> String {
    format!("xbot-{id}")
}

/// Argomenti di ttyd, dopo il programma. `-W` accetta i comandi; `-i` resta su localhost.
pub fn argomenti_ttyd(id: &str, porta: i64, cwd: &Path) -> Vec<String> {
    vec![
        "-i".into(),
        "127.0.0.1".into(),
        "-p".into(),
        porta.to_string(),
        "-W".into(),
        "-b".into(),
        computer::base_terminale(id),
        "-w".into(),
        cwd.to_string_lossy().into_owned(),
        "tmux".into(),
        "new".into(),
        "-A".into(),
        "-s".into(),
        sessione_tmux(id),
    ]
}

/// Argomenti di Chrome, dopo il programma. L'ultima voce è la pagina iniziale.
pub fn argomenti_chrome(porta: i64, profilo: &Path, root: bool) -> Vec<String> {
    let mut a = vec![
        "--remote-debugging-address=127.0.0.1".into(),
        format!("--remote-debugging-port={porta}"),
        format!("--user-data-dir={}", profilo.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-dev-shm-usage".into(),
        "--disable-gpu".into(),
        "--password-store=basic".into(),
        "--ozone-platform=x11".into(),
        format!("--window-size={LARGHEZZA},{ALTEZZA}"),
        "--window-position=0,0".into(),
        "--start-maximized".into(),
    ];
    if root {
        a.push("--no-sandbox".into());
    }
    a.push("about:blank".into());
    a
}

const PROXY: &[&str] = &[
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
];

/// Proxy dell'host da passare a Chrome e al terminale. Un valore con utente e password non passa.
pub fn proxy_di_rete(vars: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (k, v) in vars {
        if PROXY.contains(&k.as_str()) && valore_proxy_ok(&v) {
            out.push((k, v));
        }
    }
    out
}

fn valore_proxy_ok(v: &str) -> bool {
    let v = v.trim();
    if v.is_empty() || v.len() > 300 || v.chars().any(char::is_control) {
        return false;
    }
    let dopo = v.split_once("://").map(|(_, r)| r).unwrap_or(v);
    let host = dopo.split(['/', '?', '#']).next().unwrap_or(dopo);
    !host.contains('@')
}

/// `Location` di ttyd da rimandare al browser. Un indirizzo assoluto verso la porta locale
/// diventa un percorso: il browser resta sull'origine di XBot. Un altro host non si inoltra.
pub fn location_per_il_browser(valore: &str, porta: u16) -> Option<String> {
    let v = valore.trim();
    if v.starts_with('/') && !v.starts_with("//") && !v.contains("..") {
        return Some(v.to_string());
    }
    let resto = v
        .strip_prefix("http://")
        .or_else(|| v.strip_prefix("https://"))?;
    let (host, percorso) = match resto.split_once('/') {
        Some((h, p)) => (h, format!("/{p}")),
        None => (resto, "/".to_string()),
    };
    let attesi = [
        format!("127.0.0.1:{porta}"),
        format!("localhost:{porta}"),
        format!("[::1]:{porta}"),
    ];
    if attesi.iter().any(|a| host.eq_ignore_ascii_case(a)) && !percorso.contains("..") {
        Some(percorso)
    } else {
        None
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn terminale_su_localhost_e_tmux() {
        let a = argomenti_ttyd("A1", 7950, Path::new("/lavoro"));
        assert!(a.windows(2).any(|p| p == ["-i", "127.0.0.1"]));
        assert!(a.windows(2).any(|p| p == ["-W", "-b"]));
        assert!(
            a.iter()
                .any(|s| s == "/api/v1/assistenti/A1/computer/terminale")
        );
        assert!(a.windows(2).any(|p| p == ["-s", "xbot-A1"]));
        assert_eq!(sessione_tmux("A1"), "xbot-A1");
        assert!(!a.iter().any(|s| s.contains("proxy-server")));
    }

    #[test]
    fn chrome_resta_in_locale_e_non_spegne_la_rete() {
        let a = argomenti_chrome(9350, Path::new("/casa/chrome"), false);
        assert!(
            a.iter()
                .any(|s| s == "--remote-debugging-address=127.0.0.1")
        );
        assert!(a.iter().any(|s| s == "--remote-debugging-port=9350"));
        assert_eq!(a.last().map(String::as_str), Some("about:blank"));
        assert!(!a.iter().any(|s| s.contains("no-sandbox")));
        assert!(!a.iter().any(|s| {
            s.contains("disable-background-networking") || s.contains("proxy-server")
        }));
        let root = argomenti_chrome(1, Path::new("/c"), true);
        assert!(root.iter().any(|s| s == "--no-sandbox"));
    }

    #[test]
    fn proxy_senza_credenziali() {
        let v = proxy_di_rete(
            [
                ("http_proxy".into(), "http://cache.interno:3128".into()),
                (
                    "https_proxy".into(),
                    "http://utente:segreto@cache:3128".into(),
                ),
                ("NO_PROXY".into(), "localhost,127.0.0.1".into()),
                ("XBOT_SEGRETO_COOKIE".into(), "x".into()),
                ("PATH".into(), "/bin".into()),
            ]
            .into_iter(),
        );
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].1, "http://cache.interno:3128");
        assert!(v.iter().any(|(k, _)| k == "NO_PROXY"));
        assert!(!v.iter().any(|(_, val)| val.contains("segreto")));
    }

    #[test]
    fn location_non_esce_dall_origine() {
        assert_eq!(
            location_per_il_browser(
                "http://127.0.0.1:7950/api/v1/assistenti/A1/computer/terminale/",
                7950
            )
            .as_deref(),
            Some("/api/v1/assistenti/A1/computer/terminale/")
        );
        assert_eq!(
            location_per_il_browser("/gia/relativo", 1).as_deref(),
            Some("/gia/relativo")
        );
        assert!(location_per_il_browser("http://altro.example/x", 7950).is_none());
        assert!(location_per_il_browser("/a/../../etc", 1).is_none());
    }
}
