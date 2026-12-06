//! Esecuzione di un compito già approvato.
//!
//! Il modo predefinito è `autonomo`: i comandi nella radice partono senza un sì a ogni passo.
//! Restano i cancelli (messaggi verso terzi, cancellazioni fuori dalla radice, pagamenti,
//! segreti, shell) e i tasti di stop, di passi e di tempo. Il diario è `compito_passo`.

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use xbot_core::Risposta;
use xbot_db::Db;
use xbot_db::compiti::{self};
use xbot_db::memoria::redigi;

pub enum Verdetto {
    Libero,
    Cancello(&'static str),
}

const SHELL: &[&str] = &["sh", "bash", "zsh", "dash", "fish"];
const POSTA: &[&str] = &["mail", "sendmail", "mutt", "msmtp", "postfix"];
const CANCELLA: &[&str] = &["rm", "rmdir", "unlink", "shred"];

pub fn valuta(argv: &[String], radice: &Path, modo: &str) -> Verdetto {
    let Some(prog) = argv.first() else {
        return Verdetto::Cancello("vuoto");
    };
    let nome = Path::new(prog)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(prog);
    if SHELL.contains(&nome) && argv.iter().any(|a| a == "-c" || a == "-lc") {
        return Verdetto::Cancello("shell");
    }
    let uniti = argv.join(" ").to_lowercase();
    if POSTA.contains(&nome)
        || (nome == "git" && argv.iter().any(|a| a == "push" || a == "send-email"))
        || (nome == "gh"
            && argv
                .iter()
                .any(|a| a == "pr" || a == "issue" || a == "release" || a == "gist"))
        || argv.iter().any(|a| {
            let l = a.to_lowercase();
            l.contains("smtp://")
                || l.contains("api.telegram")
                || l.contains("whatsapp")
                || l.contains("slack.com")
                || l.contains("discord.com")
        })
    {
        return Verdetto::Cancello("messaggio");
    }
    if uniti.contains("stripe")
        || uniti.contains("paypal")
        || uniti.contains("checkout")
        || uniti.contains("pagamento")
    {
        return Verdetto::Cancello("pagamento");
    }
    if argv.iter().any(|a| {
        let l = a.to_lowercase();
        l.contains("api_key=")
            || l.contains("api-key=")
            || l.contains("token=")
            || l.contains("password=")
            || l.contains("secret=")
            || l.ends_with(".env")
            || l.ends_with("credentials.json")
            || l.ends_with("auth.json")
            || l.ends_with("credenziale.json")
            || l.ends_with(".netrc")
            || l.ends_with("id_rsa")
    }) || nome == "passwd"
        || nome == "ssh-keygen"
    {
        return Verdetto::Cancello("segreto");
    }
    let cancella = CANCELLA.contains(&nome);
    for a in argv.iter().skip(1) {
        if !sembra_percorso(a) {
            continue;
        }
        if !dentro(radice, a) {
            return Verdetto::Cancello(if cancella {
                "cancellazione_fuori"
            } else {
                "fuori_radice"
            });
        }
    }
    if modo == "chiedi" {
        return Verdetto::Cancello("chiedi");
    }
    Verdetto::Libero
}

fn sembra_percorso(a: &str) -> bool {
    a.starts_with('/') || a.starts_with('~') || a.starts_with("./") || a.contains("..")
}

fn dentro(radice: &Path, arg: &str) -> bool {
    if arg.starts_with('~') {
        return false;
    }
    let unito = if Path::new(arg).is_absolute() {
        PathBuf::from(arg)
    } else {
        radice.join(arg)
    };
    let base = radice
        .canonicalize()
        .unwrap_or_else(|_| radice.to_path_buf());
    normalizza(&unito).starts_with(&base)
}

fn normalizza(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            altro => out.push(altro),
        }
    }
    out
}

/// Corre finché i comandi finiscono, un budget scade, il compito è fermato o un cancello chiede il sì.
pub async fn esegui(db: &Db, id: &str) -> Risposta<()> {
    let id = id.to_string();
    let dati = db
        .esegui({
            let id = id.clone();
            move |c| compiti::leggi(c, &id)
        })
        .await?;
    if dati["stato"] != "in_corso" {
        return Ok(());
    }
    let radice = PathBuf::from(dati["radice"].as_str().unwrap_or(""));
    if !radice.is_dir() {
        return db
            .esegui({
                let id = id.clone();
                move |c| compiti::concludi(c, &id, "fallito", Some("la radice non c'è"))
            })
            .await;
    }
    let modo = dati["modo"].as_str().unwrap_or("autonomo").to_string();
    let budget_passi = dati["budget_passi"].as_i64().unwrap_or(1);
    let budget_ms = dati["budget_ms"].as_i64().unwrap_or(1_000);
    let avviato = dati["avviato_ms"].as_i64().unwrap_or(0);
    let comandi = dati["comandi"].as_array().cloned().unwrap_or_default();
    let mut indice = dati["passi_fatti"].as_i64().unwrap_or(0);
    while indice < comandi.len() as i64 {
        if let Some(fine) =
            fermo_o_budget(db, &id, indice, budget_passi, budget_ms, avviato).await?
        {
            return db
                .esegui({
                    let id = id.clone();
                    move |c| compiti::concludi(c, &id, fine, None)
                })
                .await;
        }
        let argv: Vec<String> = comandi[indice as usize]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let sblocco = db
            .esegui({
                let id = id.clone();
                move |c| compiti::prendi_sblocco(c, &id)
            })
            .await?;
        match valuta(&argv, &radice, &modo) {
            Verdetto::Cancello(motivo) if !sblocco => {
                registra(
                    db,
                    &id,
                    Diario {
                        indice,
                        argv: &argv,
                        esito: "bloccato",
                        codice: None,
                        motivo: Some(motivo),
                        uscita: None,
                    },
                )
                .await?;
                return db
                    .esegui({
                        let id = id.clone();
                        move |c| compiti::concludi(c, &id, "cancello", Some(motivo))
                    })
                    .await;
            }
            _ => {}
        }
        let (codice, uscita) = lancia(db, &id, &argv, &radice).await;
        let stato_ora = db
            .esegui({
                let id = id.clone();
                move |c| compiti::stato(c, &id)
            })
            .await?;
        if stato_ora == "fermato" {
            registra(
                db,
                &id,
                Diario {
                    indice,
                    argv: &argv,
                    esito: "fermato",
                    codice,
                    motivo: Some("fermato"),
                    uscita: Some(&uscita),
                },
            )
            .await?;
            return Ok(());
        }
        let esito = if codice == Some(0) {
            "eseguito"
        } else {
            "errore"
        };
        registra(
            db,
            &id,
            Diario {
                indice,
                argv: &argv,
                esito,
                codice,
                motivo: None,
                uscita: Some(&uscita),
            },
        )
        .await?;
        if codice != Some(0) {
            return db
                .esegui({
                    let id = id.clone();
                    move |c| {
                        compiti::concludi(
                            c,
                            &id,
                            "fallito",
                            Some("un comando è uscito diverso da zero"),
                        )
                    }
                })
                .await;
        }
        indice += 1;
        db.esegui({
            let id = id.clone();
            move |c| compiti::avanza(c, &id)
        })
        .await?;
    }
    db.esegui(move |c| compiti::concludi(c, &id, "riuscito", None))
        .await
}

async fn fermo_o_budget(
    db: &Db,
    id: &str,
    indice: i64,
    budget_passi: i64,
    budget_ms: i64,
    avviato: i64,
) -> Risposta<Option<&'static str>> {
    let stato = db
        .esegui({
            let id = id.to_string();
            move |c| compiti::stato(c, &id)
        })
        .await?;
    if stato == "fermato" {
        return Ok(Some("fermato"));
    }
    if indice >= budget_passi {
        return Ok(Some("budget"));
    }
    if xbot_core::ora_ms().saturating_sub(avviato) >= budget_ms {
        return Ok(Some("budget"));
    }
    Ok(None)
}

struct Diario<'a> {
    indice: i64,
    argv: &'a [String],
    esito: &'a str,
    codice: Option<i64>,
    motivo: Option<&'a str>,
    uscita: Option<&'a str>,
}

async fn registra(db: &Db, id: &str, d: Diario<'_>) -> Risposta<()> {
    let argv = json!(d.argv.iter().map(|a| redigi(a)).collect::<Vec<_>>()).to_string();
    let uscita = d.uscita.map(|u| {
        let t = redigi(u);
        t.chars().take(2000).collect::<String>()
    });
    let motivo = d.motivo.map(str::to_string);
    let id = id.to_string();
    let esito = d.esito.to_string();
    let indice = d.indice;
    let codice = d.codice;
    db.esegui(move |c| {
        compiti::registra_passo(
            c,
            &id,
            compiti::RigaPasso {
                indice,
                argv: &argv,
                esito: &esito,
                codice,
                motivo: motivo.as_deref(),
                uscita: uscita.as_deref(),
            },
        )
    })
    .await
}

async fn lancia(db: &Db, id: &str, argv: &[String], radice: &Path) -> (Option<i64>, String) {
    let Some(prog) = argv.first() else {
        return (None, "comando vuoto".into());
    };
    let mut cmd = Command::new(prog);
    cmd.args(argv.iter().skip(1))
        .current_dir(radice)
        .env_clear()
        .env(
            "PATH",
            std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into()),
        )
        .env("HOME", radice)
        .env("LANG", "C.UTF-8")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut figlio = match cmd.spawn() {
        Ok(f) => f,
        Err(e) => return (None, format!("non parte: {e}")),
    };
    let out = figlio.stdout.take().map(|r| tokio::spawn(leggi_pipe(r)));
    let err = figlio.stderr.take().map(|r| tokio::spawn(leggi_pipe(r)));
    let stato = loop {
        tokio::select! {
            r = figlio.wait() => break r,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                let idc = id.to_string();
                let fermo = db
                    .esegui(move |c| compiti::stato(c, &idc))
                    .await
                    .ok()
                    .is_some_and(|s| s == "fermato");
                if fermo {
                    let _ = figlio.kill().await;
                }
            }
        }
    };
    let mut testo = String::new();
    if let Some(t) = out
        && let Ok(Ok(b)) = tokio::time::timeout(Duration::from_secs(1), t).await
    {
        testo.push_str(&String::from_utf8_lossy(&b));
    }
    if let Some(t) = err
        && let Ok(Ok(b)) = tokio::time::timeout(Duration::from_secs(1), t).await
        && !b.is_empty()
    {
        testo.push('\n');
        testo.push_str(&String::from_utf8_lossy(&b));
    }
    match stato {
        Ok(s) => (s.code().map(i64::from), testo),
        Err(e) => (None, format!("attesa: {e}\n{testo}")),
    }
}

async fn leggi_pipe<R: AsyncReadExt + Unpin>(mut r: R) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        match r.read(&mut tmp).await {
            Ok(0) | Err(_) => break,
            Ok(n) if buf.len() < 8000 => {
                let n = n.min(8000 - buf.len());
                buf.extend_from_slice(&tmp[..n]);
            }
            Ok(_) => {}
        }
    }
    buf
}

#[cfg(test)]
mod test {
    use super::*;
    use xbot_db::compiti::Nuovo;

    fn radice() -> PathBuf {
        let p = std::env::temp_dir().join(format!("xbot-auto-{}", xbot_core::nuovo_id().as_str()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn i_cancelli_tengono() {
        let r = Path::new("/tmp/xbot-radice");
        assert!(matches!(
            valuta(&["echo".into(), "ciao".into()], r, "autonomo"),
            Verdetto::Libero
        ));
        assert!(matches!(
            valuta(
                &["bash".into(), "-c".into(), "rm -rf /".into()],
                r,
                "autonomo"
            ),
            Verdetto::Cancello("shell")
        ));
        assert!(matches!(
            valuta(&["git".into(), "push".into()], r, "autonomo"),
            Verdetto::Cancello("messaggio")
        ));
        assert!(matches!(
            valuta(
                &["curl".into(), "https://api.stripe.com/pay".into()],
                r,
                "autonomo"
            ),
            Verdetto::Cancello("pagamento")
        ));
        assert!(matches!(
            valuta(&["echo".into(), "token=abc".into()], r, "autonomo"),
            Verdetto::Cancello("segreto")
        ));
        assert!(matches!(
            valuta(&["rm".into(), "/etc/passwd".into()], r, "autonomo"),
            Verdetto::Cancello("cancellazione_fuori")
        ));
        assert!(matches!(
            valuta(&["echo".into(), "ciao".into()], r, "chiedi"),
            Verdetto::Cancello("chiedi")
        ));
    }

    #[tokio::test]
    async fn corre_da_solo_e_il_fermo_blocca() {
        let db = Db::apri(":memory:").unwrap();
        let dir = radice();
        let id = db
            .esegui({
                let dir = dir.clone();
                move |c| {
                    let v = compiti::crea(
                        c,
                        Nuovo {
                            titolo: "Eco".into(),
                            radice: dir.display().to_string(),
                            modo: "autonomo".into(),
                            budget_passi: 1,
                            budget_ms: 60_000,
                            comandi: vec![
                                vec!["echo".into(), "uno".into()],
                                vec!["echo".into(), "due".into()],
                            ],
                        },
                    )?;
                    let id = v["id"].as_str().unwrap().to_string();
                    compiti::approva(c, &id)?;
                    Ok(id)
                }
            })
            .await
            .unwrap();
        esegui(&db, &id).await.unwrap();
        let v = db
            .esegui({
                let id = id.clone();
                move |c| compiti::leggi(c, &id)
            })
            .await
            .unwrap();
        assert_eq!(v["stato"], "budget");
        assert_eq!(v["passi_fatti"], 1);
        let uscita = v["passi"][0]["uscita"].as_str().unwrap();
        assert!(uscita.contains("uno"));
        db.esegui({
            let id = id.clone();
            move |c| compiti::ferma(c, &id)
        })
        .await
        .unwrap();
        // già concluso: ferma non riapre. Un compito in corso si ferma prima del passo.
        let dir2 = radice();
        let id2 = db
            .esegui({
                let dir2 = dir2.clone();
                move |c| {
                    let v = compiti::crea(
                        c,
                        Nuovo {
                            titolo: "Fermo".into(),
                            radice: dir2.display().to_string(),
                            modo: "autonomo".into(),
                            budget_passi: 5,
                            budget_ms: 60_000,
                            comandi: vec![vec!["sleep".into(), "30".into()]],
                        },
                    )?;
                    let id = v["id"].as_str().unwrap().to_string();
                    compiti::approva(c, &id)?;
                    Ok(id)
                }
            })
            .await
            .unwrap();
        let db2 = db.clone();
        let id_c = id2.clone();
        let lavoro = tokio::spawn(async move { esegui(&db2, &id_c).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        db.esegui({
            let id2 = id2.clone();
            move |c| compiti::ferma(c, &id2)
        })
        .await
        .unwrap();
        tokio::time::timeout(Duration::from_secs(3), lavoro)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let v = db.esegui(move |c| compiti::leggi(c, &id2)).await.unwrap();
        assert_eq!(v["stato"], "fermato");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }
}
