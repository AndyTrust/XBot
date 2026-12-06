//! Uso del computer dell'assistente da parte del turno: schede di Chrome su `127.0.0.1`.
//!
//! Leggere e cercare non chiedono. Aprire un indirizzo e chiudere una scheda chiedono sempre
//! il sì in chat. Il diario ha host, id e lunghezze: non il testo della pagina e non la query.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use xbot_core::{StatoRichiesta, TipoRichiesta};

use crate::Stato;
use crate::mcp_interno::{TurnoMcp, strumento};

const TESTO_MAX: usize = 4000;
const ESPRESSIONE: &str = "(() => { const t = (document.body && document.body.innerText) || ''; return t.slice(0, 4000); })()";

pub fn definizioni() -> Vec<Tool> {
    let s = |t: &str| json!({ "type": "string", "description": t });
    vec![
        strumento(
            "computer_schede",
            "Le schede del Chrome del tuo computer: id, titolo e url. Il computer deve essere acceso.",
            json!({}),
            &[],
        ),
        strumento(
            "computer_cerca",
            "Cerca nelle schede aperte (titolo o url). Non apre pagine nuove.",
            json!({ "testo": s("parole da cercare, al più 200 caratteri") }),
            &["testo"],
        ),
        strumento(
            "computer_leggi",
            "Il testo visibile di una scheda, accorciato. Serve a controllare cosa c'è davvero in pagina.",
            json!({ "id": s("id della scheda, da computer_schede") }),
            &["id"],
        ),
        strumento(
            "computer_apri",
            "Apre un indirizzo http o https in una scheda nuova. Chiede sempre il sì in chat. Poi verifica che l'host sia fra le schede.",
            json!({ "url": s("indirizzo http o https, senza utente e password nell'url") }),
            &["url"],
        ),
        strumento(
            "computer_chiudi",
            "Chiude una scheda. Chiede sempre il sì in chat.",
            json!({ "id": s("id della scheda") }),
            &["id"],
        ),
        strumento(
            "computer_controlla",
            "Dice se una scheda ha quell'host. Da richiamare dopo computer_apri per verificare l'esito.",
            json!({ "host": s("host atteso, senza schema, per esempio example.com") }),
            &["host"],
        ),
    ]
}

pub async fn chiama(
    m: &Stato,
    t: &TurnoMcp,
    nome: &str,
    a: &Map<String, Value>,
) -> Result<String, String> {
    let porta = porta_chrome(m, &t.assistente_id)?;
    let base = format!("http://127.0.0.1:{porta}");
    let http = client_locale();
    match nome {
        "computer_schede" => {
            let s = elenco(&http, &base).await?;
            diario(m, "computer.schede", json!({"n": s.len()})).await;
            Ok(json!(s).to_string())
        }
        "computer_cerca" => {
            let q = arg(a, "testo").trim();
            if q.is_empty() || q.chars().count() > 200 {
                return Err("serve un testo, al più 200 caratteri".into());
            }
            let q_low = q.to_lowercase();
            let trovate: Vec<Value> = elenco(&http, &base)
                .await?
                .into_iter()
                .filter(|s| {
                    s["titolo"]
                        .as_str()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&q_low)
                        || s["url"]
                            .as_str()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&q_low)
                })
                .take(20)
                .collect();
            diario(
                m,
                "computer.cerca",
                json!({"n": trovate.len(), "lunghezza": q.chars().count()}),
            )
            .await;
            Ok(json!(trovate).to_string())
        }
        "computer_leggi" => {
            let id = id_scheda(arg(a, "id")).ok_or("id della scheda non valido")?;
            let testo = leggi_testo(&http, &base, porta, id).await?;
            let n = testo.chars().count();
            diario(m, "computer.leggi", json!({"id": id, "caratteri": n})).await;
            Ok(json!({"id": id, "caratteri": n, "testo": testo}).to_string())
        }
        "computer_apri" => {
            let url = url_navigabile(arg(a, "url"))?;
            let host = host_di(&url);
            chiedi(
                m,
                t,
                "Apri una pagina",
                &format!("Si apre {url}"),
                json!({"host": host, "schema": schema_di(&url)}),
            )
            .await?;
            let creata = nuova_scheda(&http, &base, &url).await?;
            let verificato = elenco(&http, &base)
                .await?
                .iter()
                .any(|s| host_di(s["url"].as_str().unwrap_or("")).eq_ignore_ascii_case(&host));
            diario(
                m,
                "computer.apri",
                json!({"host": host, "schema": schema_di(&url), "verificato": verificato}),
            )
            .await;
            Ok(json!({"scheda": creata, "host": host, "verificato": verificato}).to_string())
        }
        "computer_chiudi" => {
            let id = id_scheda(arg(a, "id")).ok_or("id della scheda non valido")?;
            chiedi(
                m,
                t,
                "Chiudi una scheda",
                &format!("Si chiude la scheda {id}"),
                json!({"id": id}),
            )
            .await?;
            chiudi_scheda(&http, &base, id).await?;
            diario(m, "computer.chiudi", json!({"id": id, "esito": "chiusa"})).await;
            Ok(json!({"id": id, "chiusa": true}).to_string())
        }
        "computer_controlla" => {
            let host = arg(a, "host").trim().to_string();
            if host.is_empty()
                || host.len() > 253
                || host.contains(['/', ' ', '@', ':'])
                || host.contains("://")
            {
                return Err("host non utilizzabile".into());
            }
            let trovata = elenco(&http, &base)
                .await?
                .into_iter()
                .find(|s| host_di(s["url"].as_str().unwrap_or("")).eq_ignore_ascii_case(&host));
            let trovato = trovata.is_some();
            diario(
                m,
                "computer.controlla",
                json!({"host": host, "trovato": trovato}),
            )
            .await;
            Ok(json!({
                "host": host,
                "trovato": trovato,
                "id": trovata.as_ref().and_then(|s| s["id"].as_str()),
                "titolo": trovata.as_ref().and_then(|s| s["titolo"].as_str()),
            })
            .to_string())
        }
        _ => Err(format!("strumento sconosciuto: {nome}")),
    }
}

fn arg<'a>(a: &'a Map<String, Value>, k: &str) -> &'a str {
    a.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn porta_chrome(m: &Stato, assistente: &str) -> Result<u16, String> {
    let (_, _, p) = m
        .motore
        .computer()
        .per_turno(assistente)
        .ok_or("il computer dell'assistente è spento")?;
    u16::try_from(p).map_err(|_| "porta di Chrome non valida".to_string())
}

fn client_locale() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap_or_default()
}

/// `http` o `https`, senza utente nell'autorità, al più 2000 caratteri.
pub fn url_navigabile(grezzo: &str) -> Result<String, String> {
    let u = grezzo.trim();
    if u.len() < 8 || u.len() > 2000 || u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("url non utilizzabile".into());
    }
    let resto = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
        .ok_or("solo http o https")?;
    let auth = resto.split(['/', '?', '#']).next().unwrap_or("");
    if auth.is_empty() || auth.contains('@') || auth.contains('[') {
        return Err("host non utilizzabile".into());
    }
    Ok(u.to_string())
}

fn schema_di(url: &str) -> &str {
    if url.starts_with("https://") {
        "https"
    } else {
        "http"
    }
}

pub fn host_di(url: &str) -> String {
    let Some(resto) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return String::new();
    };
    let hostport = resto.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((h, p)) = hostport.rsplit_once(':')
        && !h.is_empty()
        && p.chars().all(|c| c.is_ascii_digit())
    {
        return h.to_string();
    }
    hostport.to_string()
}

pub fn id_scheda(s: &str) -> Option<&str> {
    let s = s.trim();
    if (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some(s)
    } else {
        None
    }
}

fn scheda_di(v: &Value) -> Option<Value> {
    let id = v["id"].as_str()?;
    let id = id_scheda(id)?;
    let tipo = v["type"].as_str().unwrap_or("page");
    if tipo != "page" && tipo != "iframe" {
        return None;
    }
    Some(json!({
        "id": id,
        "titolo": v["title"].as_str().unwrap_or(""),
        "url": v["url"].as_str().unwrap_or(""),
    }))
}

async fn elenco(http: &reqwest::Client, base: &str) -> Result<Vec<Value>, String> {
    let v = leggi_json(http, &format!("{base}/json/list")).await?;
    let lista = v.as_array().ok_or("elenco schede illeggibile")?;
    Ok(lista.iter().filter_map(scheda_di).take(30).collect())
}

async fn leggi_json(http: &reqwest::Client, url: &str) -> Result<Value, String> {
    let r = http
        .get(url)
        .send()
        .await
        .map_err(|_| "Chrome non raggiungibile".to_string())?;
    if !r.status().is_success() {
        return Err(format!("Chrome ha risposto {}", r.status()));
    }
    r.json()
        .await
        .map_err(|_| "risposta di Chrome illeggibile".to_string())
}

async fn nuova_scheda(http: &reqwest::Client, base: &str, url: &str) -> Result<Value, String> {
    let u = format!("{base}/json/new?{}", codifica_query(url));
    let mut r = http
        .put(&u)
        .send()
        .await
        .map_err(|_| "Chrome non raggiungibile".to_string())?;
    if r.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED || r.status().as_u16() == 404 {
        r = http
            .get(&u)
            .send()
            .await
            .map_err(|_| "Chrome non raggiungibile".to_string())?;
    }
    if !r.status().is_success() {
        return Err(format!("Chrome non ha aperto la pagina ({})", r.status()));
    }
    let v: Value = r
        .json()
        .await
        .map_err(|_| "risposta di Chrome illeggibile".to_string())?;
    Ok(scheda_di(&v).unwrap_or(v))
}

async fn chiudi_scheda(http: &reqwest::Client, base: &str, id: &str) -> Result<(), String> {
    let r = http
        .get(format!("{base}/json/close/{id}"))
        .send()
        .await
        .map_err(|_| "Chrome non raggiungibile".to_string())?;
    if r.status().is_success() {
        Ok(())
    } else {
        Err(format!("Chrome non ha chiuso la scheda ({})", r.status()))
    }
}

async fn leggi_testo(
    http: &reqwest::Client,
    base: &str,
    porta: u16,
    id: &str,
) -> Result<String, String> {
    let v = leggi_json(http, &format!("{base}/json/list")).await?;
    let lista = v.as_array().ok_or("elenco schede illeggibile")?;
    let ws = lista
        .iter()
        .find(|s| s["id"].as_str() == Some(id))
        .and_then(|s| s["webSocketDebuggerUrl"].as_str())
        .ok_or("scheda non trovata")?;
    if !ws_consentito(ws, porta) {
        return Err("il debug di Chrome non è su 127.0.0.1".into());
    }
    let t = testo_via_ws(ws).await?;
    Ok(t.chars().take(TESTO_MAX).collect())
}

fn ws_consentito(url: &str, porta: u16) -> bool {
    let prefisso = format!("ws://127.0.0.1:{porta}/");
    url.starts_with(&prefisso) && !url.contains('@') && !url.contains("..")
}

async fn testo_via_ws(url: &str) -> Result<String, String> {
    let (mut ws, _) = tokio::time::timeout(
        Duration::from_secs(8),
        tokio_tungstenite::connect_async(url),
    )
    .await
    .map_err(|_| "Chrome: tempo scaduto".to_string())?
    .map_err(|_| "Chrome: debug non aperto".to_string())?;
    let msg = json!({
        "id": 1,
        "method": "Runtime.evaluate",
        "params": { "expression": ESPRESSIONE, "returnByValue": true }
    });
    use tokio_tungstenite::tungstenite::Message;
    ws.send(Message::text(msg.to_string()))
        .await
        .map_err(|_| "Chrome: debug non aperto".to_string())?;
    let fine = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let resto = fine.saturating_duration_since(tokio::time::Instant::now());
        if resto.is_zero() {
            return Err("Chrome: tempo scaduto".into());
        }
        let m = tokio::time::timeout(resto, ws.next())
            .await
            .map_err(|_| "Chrome: tempo scaduto".to_string())?
            .ok_or("Chrome: debug chiuso")?
            .map_err(|_| "Chrome: debug chiuso".to_string())?;
        let Message::Text(t) = m else { continue };
        let v: Value =
            serde_json::from_str(t.as_str()).map_err(|_| "risposta di Chrome illeggibile")?;
        if v.get("id").and_then(Value::as_i64) != Some(1) {
            continue;
        }
        return testo_da_cdp(&v);
    }
}

fn testo_da_cdp(v: &Value) -> Result<String, String> {
    if v.get("error").is_some() {
        return Err("Chrome non ha letto la pagina".into());
    }
    v["result"]["result"]["value"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "risposta senza testo".into())
}

fn codifica_query(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char);
            }
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

async fn chiedi(
    m: &Stato,
    t: &TurnoMcp,
    strumento_nome: &str,
    descrizione: &str,
    dettaglio: Value,
) -> Result<(), String> {
    let attesa = m.motore.s2().attesa();
    let carico = json!({
        "azione": "use-app",
        "strumento": strumento_nome,
        "descrizione": descrizione,
        "dettaglio": dettaglio,
    });
    let r = crate::richieste::crea(
        m,
        &t.sessione_id,
        TipoRichiesta::PermessoLocale,
        carico,
        Some(attesa),
    )
    .await
    .map_err(|e| e.testo)?;
    let id = r["id"].as_str().unwrap_or_default().to_string();
    let esito = crate::richieste::attendi(m, &id, attesa)
        .await
        .map_err(|e| e.testo)?;
    match esito.esito {
        StatoRichiesta::Approvata => Ok(()),
        StatoRichiesta::Negata => Err("L'utente ha negato.".into()),
        StatoRichiesta::Ritirata => Err("Richiesta ritirata: il turno è stato interrotto.".into()),
        _ => Err("L'utente non ha risposto in tempo.".into()),
    }
}

async fn diario(m: &Stato, tipo: &str, dettaglio: Value) {
    let tipo = tipo.to_string();
    if let Err(e) =
        m.db.esegui(move |c| xbot_db::eventi::scrivi(c, &tipo, &dettaglio))
            .await
    {
        tracing::warn!(errore = %e, "diario del computer non scritto");
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use futures::SinkExt;

    #[test]
    fn url_e_id() {
        assert!(url_navigabile("https://example.com/a").is_ok());
        assert!(url_navigabile("http://127.0.0.1:8787/").is_ok());
        assert!(url_navigabile("javascript:alert(1)").is_err());
        assert!(url_navigabile("file:///etc/passwd").is_err());
        assert!(url_navigabile("https://utente:segreto@example.com/").is_err());
        assert!(url_navigabile("https://example.com/a b").is_err());
        assert_eq!(
            host_di("https://example.com:443/a?token=segreto"),
            "example.com"
        );
        assert_eq!(id_scheda("ABC-1"), Some("ABC-1"));
        assert!(id_scheda("../x").is_none());
        assert!(id_scheda("").is_none());
    }

    #[test]
    fn testo_della_risposta() {
        let v = json!({"id": 1, "result": {"result": {"type": "string", "value": "ciao"}}});
        assert_eq!(testo_da_cdp(&v).unwrap(), "ciao");
        assert!(testo_da_cdp(&json!({"id": 1, "error": {"code": -1}})).is_err());
        assert!(ws_consentito("ws://127.0.0.1:9350/devtools/page/A", 9350));
        assert!(!ws_consentito("ws://altro.example/devtools/page/A", 9350));
        assert!(!ws_consentito("ws://127.0.0.1:1/devtools/page/A", 9350));
    }

    #[tokio::test]
    async fn schede_su_un_chrome_finto() {
        let ascolto = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let porta = ascolto.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = ascolto.accept().await else {
                    break;
                };
                let mut buf = [0u8; 1024];
                let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
                let corpo = r#"[{"id":"ABC","type":"page","title":"Esempio","url":"https://example.com/a?x=1","webSocketDebuggerUrl":"ws://127.0.0.1:1/x"},{"id":"NO","type":"browser","title":"","url":""}]"#;
                let risp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corpo}",
                    corpo.len()
                );
                let _ = tokio::io::AsyncWriteExt::write_all(&mut sock, risp.as_bytes()).await;
            }
        });
        let http = client_locale();
        let s = elenco(&http, &format!("http://127.0.0.1:{porta}"))
            .await
            .unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0]["id"], "ABC");
        assert_eq!(s[0]["titolo"], "Esempio");
    }

    #[tokio::test]
    async fn testo_da_un_debug_finto() {
        let ascolto = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let porta = ascolto.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (stream, _) = ascolto.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let _ = ws.next().await;
            let corpo = r#"{"id":1,"result":{"result":{"type":"string","value":"ciao pagina"}}}"#;
            ws.send(tokio_tungstenite::tungstenite::Message::text(corpo))
                .await
                .unwrap();
        });
        let url = format!("ws://127.0.0.1:{porta}/devtools/page/ABC");
        assert!(ws_consentito(&url, porta));
        assert_eq!(testo_via_ws(&url).await.unwrap(), "ciao pagina");
    }
}
