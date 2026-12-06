# Revisione del codice e strada

Letta sul ramo `cursor/builders-review-718c`, 2026-12-06. I fatti sotto sono il codice di questo ramo. Le stime sono di invasività (file e rischio), non di calendario.

## 1. Architettura, qualità, prove, punti deboli

XBot è un server personale. `xbot-core` ha i tipi e `SegretoTesto`. `xbot-db` è SQLite: `schema.sql` è la versione 1, le migrazioni arrivano alla 014 (schema 14). `xbot-provider` lancia i client ufficiali come processi (`claude_code`, `cursor_agent`, `grok`, e dal lavoratore `codex` e `gemini`). `xbot-server` è axum: accesso, API, SSE, motore dei turni, MCP interno, voce, computer degli assistenti. `xbot-worker` collega un altro computer e vi esegue i turni. `web/` è HTML, CSS e JavaScript in moduli, senza framework e senza build. `voce/` è Python (faster-whisper) e fish.audio.

Il disegno regge. Un turno per sessione. I segreti non stanno nel codice. I processi dei client non ereditano `XBOT_*`. I desktop ascoltano su `127.0.0.1` e l'interfaccia ci arriva dal proxy autenticato. Il diario `evento_sistema` registra le chiusure dei permessi senza il comando (`permesso.risolto`).

Le prove sono `cargo test` con il database in memoria e il provider finto, più i test di integrazione in `crates/server/tests/`. CI (`.github/workflows/ci.yml`) lancia fmt, clippy `-D warnings`, `cargo test` e `node --check` sui JavaScript di `web/` tranne `vendor`.

Punti deboli, verificati nel codice:

- `crates/server/src/computer.rs` è oltre il tetto di 700 righe. Il supervisore dei processi (Xvfb, window manager, x11vnc, Chrome, ttyd) sta tutto lì. Spezzarlo è un cambio a parte.
- Il ciclo di strumenti del modello è quello del client. Il corridore dei compiti (sezione 3) esegue un elenco già scritto. Non pianifica e non chiama sotto-agenti.
- La tabella `radice` delle macchine è nello schema. Il lavoratore non rifiuta ancora un percorso fuori da quelle cartelle.
- La quota di Grok dal client è `None`. Il tetto del router conta i turni, non i token, e solo se `router.limite_settimana` è impostato.
- Il ripiego API è una riga di diario. Il server non chiama `api.x.ai` al posto dell'abbonamento.
- La PWA non ha una schermata per i compiti né per la memoria condivisa. Le rotte ci sono.

### Stabilità di ttyd, del lavoratore e del desktop

Il terminale dell'assistente, sul host di `xbot-server`, è ttyd più tmux (`xbot-{id}`), in ascolto su `127.0.0.1`. Il proxy in `rotte/computer.rs` inoltra HTTP e WebSocket. Un `Location` assoluto verso `127.0.0.1`, `localhost` o `[::1]` sulla porta di ttyd diventa un percorso, così l'iframe resta sull'origine del server. Gli altri host e i percorsi con `..` si scartano. Su questa macchina ttyd e x11vnc non sono installati: il terminale è coperto dagli argomenti (`computer_comandi`) e dal desktop finto di `tests/s2h_computer.rs`, non da un ttyd vivo.

Il lavoratore non trasporta un terminale. Porta i turni sul WebSocket `GET /api/v1/macchine/{id}/canale`, con battito, lease di 60 secondi e `macchina_persa` dopo 10 minuti senza battito. Lo schermo remoto del lavoratore non c'è.

Il desktop dell'assistente è Xvfb, openbox o fluxbox, x11vnc, Chrome. Chrome ha la porta di debug su `127.0.0.1`, `--disable-gpu`, `--ozone-platform=x11`. Non ci sono flag che spengono la rete. Le variabili di proxy passano solo se non contengono credenziali (`@`). Gli strumenti `computer_*` parlano con quella porta. Aprire e chiudere una scheda chiedono in chat. Elencare, cercare, leggere e controllare l'host non chiedono. Il diario ha conteggi, host, schema e lunghezze, non il testo della pagina e non la query.

## 2. Riscrivere in Rust il resto

`web/` resta JavaScript. `voce/trascrivi.py` resta Python. ttyd, Xvfb, x11vnc, Chrome e i client ufficiali restano processi. Riscriverli in Rust non aggiunge un confine di sicurezza che il proxy e `127.0.0.1` non abbiano già, e sostituisce programmi con licenza e prove proprie. Il guadagno di memoria sicura sta nel server, che è già Rust con `unsafe_code = "forbid"`. Raccomandazione: non riscrivere l'interfaccia, la voce, né i processi esterni.

## 3. Cosa è in questo ramo, e cosa resta

### Compiti autonomi

Un compito è una riga `compito`: titolo, radice assoluta (almeno tre componenti di percorso, niente `..`), modo, budget, elenco di comandi. Nasce `in_attesa`. Il modo predefinito, se il corpo non dice `chiedi`, è `autonomo`.

Per accenderlo:

1. `POST /api/v1/compiti` con il cookie di sessione. Corpo: `titolo`, `radice`, `comandi` (lista di liste di argomenti). Facoltativi: `modo` (`autonomo` o `chiedi`), `budget_passi` (predefinito 30, fra 1 e 200), `budget_ms` (predefinito 600000, fra 1 secondo e 4 ore).
2. Un solo `POST /api/v1/compiti/{id}/approva`. Il corridore parte. I comandi nella radice non chiedono conferma uno per uno.
3. `POST /api/v1/compiti/{id}/ferma` scrive `fermato`. Il corridore, al passo o durante l'attesa del figlio, uccide il processo.
4. Se lo stato diventa `cancello`, `POST /api/v1/compiti/{id}/sblocca` lascia passare quel passo una volta e riprende.

I cancelli valgono anche in `autonomo`: shell (`sh`, `bash`, `zsh`, `dash`, `fish`) con `-c` o `-lc`; posta (`mail`, `sendmail`, `mutt`, `msmtp`, `postfix`), `git push`, `git send-email`, `gh` su pr/issue/release/gist, URL con `smtp://`, `api.telegram`, `whatsapp`, `slack.com`, `discord.com`; comandi di pagamento (`stripe`, `paypal`, `checkout`, `pagamento`); argomenti che toccano `.env`, `credentials.json`, `auth.json`, `credenziale.json`, `.netrc`, `id_rsa`, `passwd`, `ssh-keygen`, o una assegnazione `api_key=`, `token=`, `password=`, `secret=`; un percorso fuori dalla radice. Una cancellazione fuori radice ha motivo `cancellazione_fuori`. In modo `chiedi` ogni passo è un cancello.

Il figlio nasce con ambiente pulito, `PATH` del server, `HOME` uguale alla radice, `LANG=C.UTF-8`, stdin chiuso, senza shell. Stdout e stderr restano negli ultimi 8000 byte, poi passano da `redigi`, e in tabella ne restano 2000 caratteri. L'argv in `compito_passo` è redatto. Il corridore gira sull'host di `xbot-server`, non sul lavoratore.

Prove: i cancelli; un `echo` con budget di un passo su due comandi si chiude `budget` e l'uscita contiene il primo testo; un `sleep 30` approvato si chiude `fermato` dopo `ferma`.

### Memoria condivisa

Tabella `memoria_voce`: genere (`fatto`, `decisione`, `compito`, `nota`), testo, fonte (`xbot`, `claude`, `grok`, `cursor`, `file`), chiave unica, giorno, millisecondi. La chiave è SHA-256 del testo in minuscolo con gli spazi chiusi. Un testo uguale non si riscrive. Una riga che dopo la redazione è solo un segreto non si salva.

All'inizio del turno `esegui_turno` accoda fino a 12 voci recenti al testo di sistema, sotto un separatore. I generi in quel blocco sono fatto, decisione, compito e nota. Alla chiusura `nota_turno` scrive una riga di genere `diario`: «Turno {id} con {provider} concluso: {stato}.» Quella riga si cerca e non entra nel testo di sistema: una riga nuova a ogni turno cambierebbe la firma del processo caldo e lo riavvierebbe. La fonte è `xbot`. Il testo del messaggio dell'utente non va nel log.

`POST /api/v1/memoria/importa` con `{"cartella": "/percorso"}` legge `MEMORY.md`, `Memoria.md`, `CLAUDE.md`, `USER.md`, `xbot-memoria.md` e `memory/*.md` (file oltre 200000 byte saltati). Il nome del file sceglie la fonte. `POST /api/v1/memoria/esporta` scrive `xbot-memoria.md`. `MEMORY.md` si sovrascrive solo se manca o se inizia già con `<!-- xbot-memoria -->`. `CLAUDE.md` non si tocca. `POST /api/v1/memoria/cerca` con `{"parole": "..."}` fa un `LIKE` sulle parole (fino a 8). Claude ha anche `memoria_unita_scrivi` e `memoria_unita_cerca`. Grok e Cursor vedono il blocco nel testo di sistema del turno, non quegli strumenti.

Prove: un segreto non resta in tabella e il duplicato collassa; l'import di `CLAUDE.md` e di una nota giornaliera, alla seconda passata, aggiunge zero righe; l'export ha il marcatore e non ha il segreto.

### Router

Spento finché `PUT /api/v1/impostazioni` non scrive `router.attivo` = `1` dentro `valori`. Con il router spento, «auto» resta il primo provider attivo: le prove vecchie non cambiano.

Chiavi: `router.tipo` (`codice`, `contesto`, `visione`, `voce`, `rapido`; predefinito `codice`), `router.limite_settimana` (numero di turni), `router.tetto_giorno` (predefinito `0.143`). Il tetto scatta se i turni di oggi diviso il limite settimanale sono almeno il tetto. Senza limite settimanale il tetto non si applica e il motivo lo dice.

Ordine, solo fra i client di abbonamento presenti: codice → Cursor, Claude Code, Grok, Codex, Gemini; contesto → Claude Code, Grok, Cursor, Gemini, Codex; visione → Claude Code, Grok, Gemini, Cursor; rapido → Grok, Cursor, Gemini, Claude Code, Codex. La voce resta il processo locale (faster-whisper), salvo che `locale` sia fra i falliti. Un errore che sembra un limite (429, rate limit, quota) scrive `router.ultimo_fallito` e la scelta successiva salta quel client.

`POST /api/v1/router` anteprima la scelta e scrive `router.scelta` (tipo, provider, via, motivo). Se non c'è un client e `XAI_API_KEY` è non vuota, `via` è `api` e `provider` è `grok_api`: il motivo dice che il turno non parte. La chiave non si logga.

Prove: Cursor primo per il codice; Cursor fallito passa a Claude; 15 turni su un limite di 100 con tetto `0.143` chiudono per tetto; la voce resta locale; con solo il provider finto e la chiave presente la via è `api` e il turno non parte.

### Terminali, canali, resto del piano

| Pezzo | Stato |
|---|---|
| Terminale web (ttyd sull'host) e Chrome sull'Xvfb | Codice e prove di argomento, proxy e CDP finto. ttyd vivo non verificabile qui: il binario non c'è. |
| Terminale Linux sul lavoratore | Non c'è. Il lavoratore porta i turni, non i byte del tty. |
| Windows (`XBOT_PC_WINDOWS`) | Proxy esistente, indurito. Senza il PC non si verifica il collegamento. |
| WhatsApp | Non c'è codice. Va scritto da zero, con allowlist e permesso `ask`. |
| Telegram | Non c'è. Token nell'ambiente, long polling, allowlist di chat id. |
| Posta in ingresso che apre un turno | Gli strumenti di lettura e la bozza ci sono. L'arrivo non crea un invio. |
| Vincolo `radice` nel lavoratore | Lo schema c'è. Il rifiuto nel lavoratore no. Il corridore dei compiti, sull'host del server, il vincolo lo applica. |

Il confronto con OpenClaw e il piano dei canali stanno in `docs/evaluations/openclaw-vs-xbot.md`. Non si adotta il predefinito di OpenClaw (sandbox spenta, exec sull'host senza domanda).

## 4. Collegamento alla VPS

Il server può girare sulla VPS. I computer esterni si collegano verso il server. Il protocollo non si sostituisce.

`xbot-worker enroll` manda `POST {url}/api/v1/macchine/collega` con un biglietto. Il biglietto dura 15 minuti ed è monouso. La risposta si salva in `credenziale.json` con modo 0600. Poi `xbot-worker run` apre `GET /api/v1/macchine/{id}/canale` con `Authorization: Bearer`. Il genere scritto all'iscrizione è `mac`: è un'etichetta, non il sistema. Il timeout di connessione è 15 secondi. Il battito rinnova il lease a 60 secondi. Un lavoro preso senza battito da 10 minuti fallisce `macchina_persa`. Alla riconnessione il giornale del lavoratore rimanda gli eventi, una volta per `seq`.

Punti in cui il collegamento si rompe, senza cambiare protocollo:

- URL salvato diverso da quello su cui il server ascolta (schema `http` contro `https`, host, porta).
- Biglietto scaduto o già usato: serve un biglietto nuovo, non una credenziale nuova a mano.
- `credenziale.json` illeggibile o con modo diverso da 0600.
- TLS: certificato che il lavoratore non accetta.
- Header `Authorization` assente o credenziale ruotata sul server.
- Lavoratore fermo: il processo non c'è, il lease scade, i lavori presi diventano `macchina_persa`.
- Nessun indirizzo di VPS sta nel repository. Non va aggiunto.

## 5. Collegamento Windows

Nel repository il collegamento Windows è `XBOT_PC_WINDOWS`: un host, non un URL. Il nome Xbox non compare. La porta del terminale è `XBOT_PC_TERMINALE_PORTA` (predefinito 7682), quella dello schermo `XBOT_PC_SCHERMO_PORTA` (predefinito 6081). ttyd sul PC ha base `/term/pc` e sessione tmux `pc`. noVNC è l'altro proxy. L'interfaccia è `web/pc-windows.js`. XBot non avvia quei processi: devono essere già in ascolto. Il cookie di sessione è l'unica porta. Il client HTTP non segue i redirect (`Policy::none`).

In questo ramo `host_accettato` tiene un nome o un IPv4. Rifiuta schema, utente (`@`), percorso, porta incorporata (`host:porta`), `..`, `169.254.169.254`, `0.0.0.0`, `metadata.google.internal`. Un indirizzo pubblico scritto dall'operatore resta valido: rifiutarlo spezzerebbe un collegamento che già funziona. Il proxy accetta GET, HEAD e POST, con timeout di 15 secondi, e non scrive l'URL nel log. Se la variabile è vuota la voce è spenta. Se è valorizzata ma il nome non passa, `GET` dello stato dice che l'host non è utilizzabile, senza ripetere il valore.

Jarvis-Windows è un altro repository, licenza GPL-3. Non si copia qui.

## 6. Come si prova

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`DISPLAY` vuoto: una prova di Grok fallisce se `DISPLAY` è impostato, perché il turno eredita quella variabile di proposito.
