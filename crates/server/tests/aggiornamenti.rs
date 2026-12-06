//! Prove degli aggiornamenti: un finto GitHub su 127.0.0.1, cache, `?forza=1` con intervallo
//! minimo, modo `ramo` (antenato, indietro, divergente) e webhook firmato. Una sola prova:
//! la cache è comune.

mod comune;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use comune::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use xbot_server::aggiornamenti::{Impostazioni, imposta_per_prove, intestazione_firma};

const REMOTO: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ANTENATO: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const AVANTI: &str = "cccccccccccccccccccccccccccccccccccccccc";
const DIVERSO: &str = "dddddddddddddddddddddddddddddddddddddddd";
const DAL_WEBHOOK: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const FRASE: &str =
    "La versione installata ha modifiche che non sono su main: aggiornamento bloccato";
const SEGRETO: &str = "segreto-di-prova";

struct Conta {
    release: AtomicUsize,
    commit: AtomicUsize,
    compare: AtomicUsize,
}

/// Finto GitHub: Release, commit del ramo e compare. Lo stato del compare dipende dalla base.
async fn finto_github() -> (String, Arc<Conta>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let indirizzo = format!("http://{}", l.local_addr().unwrap());
    let conta = Arc::new(Conta {
        release: AtomicUsize::new(0),
        commit: AtomicUsize::new(0),
        compare: AtomicUsize::new(0),
    });
    let c = conta.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else {
                break;
            };
            let c = c.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let richiesta = String::from_utf8_lossy(&buf[..n]).to_string();
                let riga = richiesta.lines().next().unwrap_or("");
                let path = riga.split_whitespace().nth(1).unwrap_or("");
                let buona = richiesta.to_lowercase().contains("user-agent: xbot/")
                    && richiesta.contains("application/vnd.github+json");
                let (stato, corpo) = if !buona {
                    ("404 Not Found", r#"{"message":"Not Found"}"#.to_string())
                } else if path == "/repos/prova/xbot/releases/latest" {
                    c.release.fetch_add(1, Ordering::SeqCst);
                    (
                        "200 OK",
                        r#"{"tag_name":"v2099.1.1","html_url":"https://esempio.it/note/v2099.1.1"}"#
                            .to_string(),
                    )
                } else if path == "/repos/prova/xbot/commits/main" {
                    c.commit.fetch_add(1, Ordering::SeqCst);
                    (
                        "200 OK",
                        format!(
                            r#"{{"sha":"{REMOTO}","html_url":"https://esempio.it/commit/{REMOTO}","commit":{{"message":"in cima\n","committer":{{"date":"2026-12-06T12:00:00Z"}}}},"author":{{"login":"git"}}}}"#
                        ),
                    )
                } else if path.starts_with("/repos/prova/xbot/compare/") {
                    c.compare.fetch_add(1, Ordering::SeqCst);
                    let stato_git = if path.contains(&format!("{AVANTI}...{REMOTO}")) {
                        "behind"
                    } else if path.contains(&format!("{DIVERSO}...{REMOTO}")) {
                        "diverged"
                    } else if path.contains(&format!("{REMOTO}...{REMOTO}")) {
                        "identical"
                    } else if path.contains(&format!("{ANTENATO}...{REMOTO}")) {
                        "ahead"
                    } else {
                        ""
                    };
                    if stato_git.is_empty() {
                        ("404 Not Found", r#"{"message":"Not Found"}"#.to_string())
                    } else {
                        ("200 OK", format!(r#"{{"status":"{stato_git}"}}"#))
                    }
                } else {
                    ("404 Not Found", r#"{"message":"Not Found"}"#.to_string())
                };
                let r = format!(
                    "HTTP/1.1 {stato}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{corpo}",
                    corpo.len()
                );
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    (indirizzo, conta)
}

fn imposta(api: &str, sorgente: &str, intervallo: i64) {
    imposta_per_prove(Some(Impostazioni {
        repo: "prova/xbot".into(),
        api: api.into(),
        modo: "no".into(),
        sorgente: sorgente.into(),
        ramo: "main".into(),
        intervallo_forza_ms: intervallo,
    }));
}

fn scrivi_versione(p: &Prova, id: &str) {
    let f = p.stato.servizi.cartella_dati.join("versione.txt");
    std::fs::write(&f, format!("{id} 2026-10-25 18:00\n")).unwrap();
    assert_eq!(
        xbot_core::versione_installata(&p.stato.servizi.cartella_dati),
        id
    );
}

async fn webhook(
    p: &Prova,
    evento: &str,
    firma: Option<&str>,
    corpo: &Value,
) -> (StatusCode, Value) {
    let bytes = corpo.to_string();
    let mut r = Request::builder()
        .method("POST")
        .uri("/api/v1/aggiornamenti/webhook-github")
        .header("content-type", "application/json")
        .header("x-github-event", evento);
    if let Some(f) = firma {
        r = r.header("x-hub-signature-256", f);
    }
    let risp = p
        .app
        .clone()
        .oneshot(r.body(Body::from(bytes)).unwrap())
        .await
        .unwrap();
    let stato = risp.status();
    let byte = risp.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&byte).unwrap_or(Value::Null);
    (stato, v)
}

fn push(riferimento: &str, prima: &str, dopo: &str, repo: &str) -> Value {
    json!({
        "ref": riferimento,
        "before": prima,
        "after": dopo,
        "forced": false,
        "repository": {"full_name": repo},
        "head_commit": {
            "id": dopo,
            "message": "sistema il tasto",
            "timestamp": "2026-12-06T12:00:00Z",
            "author": {"name": "Ada", "username": "ada"}
        }
    })
}

#[tokio::test]
async fn controllo_ramo_forza_e_webhook() {
    xbot_server::aggiornamenti::azzera_per_prove();
    let (api, conta) = finto_github().await;
    imposta(&api, "release", 30_000);
    let p = prova(5).await;
    let (s, v, _) = p.chiama("GET", "/api/v1/salute", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["versione_installata"], xbot_core::VERSIONE);

    let (s, _, _) = p.chiama("GET", "/api/v1/aggiornamenti", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let c = p.entra().await;
    let (s, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti", None, Some(&c))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["versione_installata"], xbot_core::VERSIONE);
    assert_eq!(v["versione_remota"], "v2099.1.1");
    assert_eq!(v["disponibile"], true);
    assert_eq!(v["bloccato"], false);
    assert_eq!(v["modo"], "no");
    assert_eq!(v["sorgente"], "release");
    assert_eq!(v["note_url"], "https://esempio.it/note/v2099.1.1");
    assert_eq!(conta.release.load(Ordering::SeqCst), 1);

    // Entro 30 secondi «Controlla adesso» non richiama GitHub. A intervallo 0 sì.
    let (_, v2, _) = p
        .chiama("GET", "/api/v1/aggiornamenti", None, Some(&c))
        .await;
    assert_eq!(v2["controllato_ms"], v["controllato_ms"]);
    p.chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(conta.release.load(Ordering::SeqCst), 1);
    imposta(&api, "release", 0);
    p.chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(conta.release.load(Ordering::SeqCst), 2);

    let (s, v, _) = p
        .chiama("POST", "/api/v1/aggiornamenti/avvia", None, Some(&c))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(v["errore"]["codice"], "aggiornamenti_disattivati");

    imposta("http://127.0.0.1:9", "release", 0);
    let (s, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["disponibile"], Value::Null);
    assert!(v["errore"].as_str().unwrap().contains("GitHub"), "{v}");

    // Modo ramo: senza un commit verificabile non si offre l'aggiornamento.
    imposta(&api, "ramo", 0);
    let (s, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["disponibile"], false);
    assert_eq!(v["bloccato"], true);
    assert_eq!(v["sorgente"], "ramo");
    assert_eq!(v["ramo"], "main");
    assert!(
        v["messaggio"].as_str().unwrap().contains("Non verifico"),
        "{v}"
    );

    scrivi_versione(&p, ANTENATO);
    let (s, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["versione_installata"], ANTENATO);
    assert_eq!(v["versione_remota"], REMOTO);
    assert_eq!(v["disponibile"], true);
    assert_eq!(v["bloccato"], false);
    assert_eq!(v["stato"], "aggiornabile");
    assert_eq!(v["data_remota"], "2026-12-06T12:00:00Z");
    assert_eq!(v["data_installata"], "2026-10-25 18:00");
    assert!(conta.compare.load(Ordering::SeqCst) >= 1);

    scrivi_versione(&p, AVANTI);
    let (_, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(v["disponibile"], false, "{v}");
    assert_eq!(v["bloccato"], true);
    assert_eq!(v["messaggio"], FRASE);
    let log_blocco = p.stato.servizi.cartella_dati.join("aggiornamenti.log");
    let prima_blocco = std::fs::read_to_string(&log_blocco).unwrap_or_default();
    let (s, v, _) = p
        .chiama("POST", "/api/v1/aggiornamenti/avvia", None, Some(&c))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["errore"]["codice"], "richiesta_non_valida");
    assert_eq!(
        std::fs::read_to_string(&log_blocco).unwrap_or_default(),
        prima_blocco
    );

    scrivi_versione(&p, DIVERSO);
    let (_, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(v["disponibile"], false, "{v}");
    assert_eq!(v["bloccato"], true);
    assert_eq!(v["messaggio"], FRASE);

    scrivi_versione(&p, REMOTO);
    let (_, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti?forza=1", None, Some(&c))
        .await;
    assert_eq!(v["disponibile"], false, "{v}");
    assert_eq!(v["bloccato"], false);
    assert_eq!(v["stato"], "aggiornato");

    // Webhook: firma, ramo, repo. Non scrive il registro di un avvio.
    scrivi_versione(&p, ANTENATO);
    let log = p.stato.servizi.cartella_dati.join("aggiornamenti.log");
    let prima_log = std::fs::read_to_string(&log).unwrap_or_default();
    xbot_server::aggiornamenti::imposta_segreto_per_prove(Some(None));
    let corpo = push("refs/heads/main", ANTENATO, DAL_WEBHOOK, "prova/xbot");
    let (s, v) = webhook(&p, "push", None, &corpo).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["errore"]["codice"], "non_trovato");

    xbot_server::aggiornamenti::imposta_segreto_per_prove(Some(Some(SEGRETO.into())));
    let (s, v) = webhook(&p, "push", None, &corpo).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["errore"]["testo"], "firma assente");
    let (s, v) = webhook(&p, "push", Some("sha256=0000"), &corpo).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["errore"]["testo"], "firma non valida");

    let firma = intestazione_firma(SEGRETO, corpo.to_string().as_bytes());
    let (s, v) = webhook(&p, "push", Some(&firma), &corpo).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["accettato"], true);
    assert_eq!(v["avviato"], false);
    assert_eq!(v["disponibile"], true);
    assert_eq!(v["commit"], DAL_WEBHOOK);
    assert_eq!(std::fs::read_to_string(&log).unwrap_or_default(), prima_log);

    let (_, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti", None, Some(&c))
        .await;
    assert_eq!(v["versione_remota"], DAL_WEBHOOK, "{v}");
    assert_eq!(v["disponibile"], true);
    assert_eq!(v["autore"], "ada");
    assert_eq!(v["messaggio_commit"], "sistema il tasto");
    assert_eq!(v["bloccato"], false);

    let altro = push(
        "refs/heads/sviluppo",
        ANTENATO,
        "f".repeat(40).as_str(),
        "prova/xbot",
    );
    let firma_altro = intestazione_firma(SEGRETO, altro.to_string().as_bytes());
    let (s, v) = webhook(&p, "push", Some(&firma_altro), &altro).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["ignorato"], true);
    assert_eq!(v["avviato"], false);
    let (_, v, _) = p
        .chiama("GET", "/api/v1/aggiornamenti", None, Some(&c))
        .await;
    assert_eq!(v["versione_remota"], DAL_WEBHOOK, "{v}");

    let repo = push(
        "refs/heads/main",
        ANTENATO,
        "ab".repeat(20).as_str(),
        "altro/XBot",
    );
    let firma_repo = intestazione_firma(SEGRETO, repo.to_string().as_bytes());
    let (s, v) = webhook(&p, "push", Some(&firma_repo), &repo).await;
    assert_eq!(v["ignorato"], true, "{s} {v}");

    let ping = json!({"zen": "prova"});
    let firma_ping = intestazione_firma(SEGRETO, ping.to_string().as_bytes());
    let (s, v) = webhook(&p, "ping", Some(&firma_ping), &ping).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["evento"], "ping");
    assert_eq!(v["avviato"], false);
    assert_eq!(std::fs::read_to_string(&log).unwrap_or_default(), prima_log);

    xbot_server::aggiornamenti::imposta_limite_per_prove(Some(8));
    let grosso = json!({"ref": "x", "dati": "a".repeat(40)});
    let firma_grosso = intestazione_firma(SEGRETO, grosso.to_string().as_bytes());
    let (s, v) = webhook(&p, "push", Some(&firma_grosso), &grosso).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE, "{v}");

    xbot_server::aggiornamenti::azzera_per_prove();
}
