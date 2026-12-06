# XBot

Italiano: [README.md](README.md).

XBot is a personal server for talking to your own assistants from one installable web app, on a computer or a phone. Each assistant runs the official client of a subscription you already have: Claude Code, Cursor, Grok, and, from a connected computer, Codex or Gemini. The server keeps the chats, a memory folder, an encrypted vault, connections to external services, routines, and voice. The engine is Rust. The interface is a PWA with no framework and no build step. Other computers connect to the server and run work there.

XBot starts those clients as processes with your login. You sign in to each client yourself, in a terminal or from the app (Settings, Models and quota). XBot does not use API keys in place of the subscriptions. An optional HTTP demo that does call the xAI API lives in [examples/grok-webhook-bot](examples/grok-webhook-bot) and is not part of the server.

## Architecture

| Piece | Role |
|---|---|
| `xbot-server` | axum HTTP API, session cookie, SSE chat, turn engine, internal MCP, voice, assistant desktops |
| `xbot-worker` | a computer that enrolls with a short-lived ticket and runs turns over a WebSocket |
| `xbot-provider` | one process adapter per official client, plus a fake provider for tests |
| `xbot-db` | SQLite, migrations, repositories, vault |
| `xbot-core` | ids, errors, `SegretoTesto` |
| `web/` | the PWA, served by the server at `/` and `/app/` |
| `voce/` | local transcription and text normalization |

### Data flow

1. `POST /api/v1/accesso` checks the password and, when configured, a TOTP code, then sets an HttpOnly session cookie. A trusted-device cookie can skip the code later.
2. The app creates an assistant and a session. A session names a provider, a model, and optionally a machine.
3. `POST /api/v1/sessioni/{id}/invii` stores the user message and starts one turn. A second send while a turn is running waits.
4. The engine builds the request: profile, active skills text, memory files, attachment paths, and the machine permission (`never`, `ask`, or `always`).
5. The provider process streams events. The engine rewrites one assistant row for text deltas, adds a row per tool call, and closes the turn.
6. `GET /api/v1/sessioni/{id}/flusso` is server-sent events. The bus only signals that a row changed; the client re-reads the row from the database.

### Vault

The vault key is derived with Argon2id from `XBOT_CASSAFORTE_CHIAVE`. Secret fields are XChaCha20-Poly1305 blobs: version byte, 24-byte nonce, ciphertext and tag. The voice id is bound into the encryption, so a blob moved to another voice does not decrypt. Tokens for connections are stored the same way and are not written into the chat.

### MCP

Claude Code turns receive XBot's own MCP server on a Unix socket, with tools for assistants, the vault, connections, child sessions, and permissions. External clients can call `/mcp` with a bearer token and only the tools that token was granted. Grok and Cursor turns receive the assistant's enabled connections, not the internal XBot server: Grok gets them as `[mcp_servers.*]` in an isolated config file. A tool that needs approval becomes a request in the chat. The user answers there; a "always" answer is stored as a permission rule.

### Routines

A routine is a cron expression or an interval of at least five seconds. When it is due, the server creates an ordinary send in the assistant's current session, on that assistant's default machine.

### Voice

`POST /api/v1/trascrivi` runs `voce/trascrivi.py` (faster-whisper) on the server. ffmpeg is required. `POST /api/v1/sintesi` streams speech from fish.audio when `FISH_API_KEY` and `XBOT_FISH_VOCE` are set. The paid model falls back once to the free model on HTTP 402. The app also has a hands-free voice chat. Audio files are deleted after transcription. See [docs/evaluations/grok-voice-and-remote-machines.md](docs/evaluations/grok-voice-and-remote-machines.md) for a note on the Grok Voice API. That path is not implemented.

### Agents and computers

On the server, a provider with `attivo = 1` and no remote machine is loaded in-process. A provider that exists only on a connected computer is not loaded on the server; the turn becomes a job on that computer's WebSocket. The worker heartbeats; the lease is 60 seconds, and a taken job with no heartbeat for 10 minutes fails as `macchina_persa`.

On a Linux server, each assistant can also have a desktop: Xvfb, a window manager, x11vnc, Chrome, and ttyd with tmux. Those processes listen on `127.0.0.1` and use the host network. Chrome's debug port is `127.0.0.1` only. Claude Code, through the internal MCP server, can list, search and read tabs, and open or close one: opening and closing ask in the chat, and the diary records the host and the outcome, not the page text. The browser sees the screen and the terminal through the server. A redirect from ttyd to `127.0.0.1` is rewritten to a path, so the iframe stays on the server. A separate Windows view exists only when `XBOT_PC_WINDOWS` is a hostname or an IPv4, with no scheme and no port: XBot proxies an already running ttyd (`XBOT_PC_TERMINALE_PORTA`, default 7682, base `/term/pc`) and noVNC (`XBOT_PC_SCHERMO_PORTA`, default 6081). It does not start them. The proxy allows GET, HEAD, and POST, times out after 15 seconds, and does not log the URL.

### Approved tasks

`POST /api/v1/compiti` creates a task. The body is `titolo`, `radice` (an absolute directory, at least three path components), and `comandi` (a list of argument lists, no shell). `modo` defaults to `autonomo`. `budget_passi` defaults to 30 (1–200). `budget_ms` defaults to 600000 (1 second to 4 hours). One `POST /api/v1/compiti/{id}/approva` starts it. After that the runner executes the commands in the task root without a confirmation for each one. `POST /api/v1/compiti/{id}/ferma` stops it. Every command and a short result go to `compito_passo`. The child process gets a cleared environment, `PATH`, and `HOME` set to the root.

These still stop the task until `POST /api/v1/compiti/{id}/sblocca`: a shell invoked with `-c` or `-lc`, outgoing mail or a `git push` / `gh` post, a path outside the root, a delete outside the root, a payment command, or an argument that names a secret file (`.env`, `auth.json`, `credenziale.json`, and the same family). Mode `chiedi` stops at every step. The web app has no screen for this yet: the calls are the API, with the session cookie.

### Shared memory

The table `memoria_voce` is one store for every provider. At the start of a turn the engine appends up to twelve recent entries to the system text. At the end it writes a diary line (turn id, provider, outcome). That line is stored and searchable. It is left out of the system text, so a warm client is not restarted on every turn. `POST /api/v1/memoria/importa` with `{"cartella":"/percorso"}` reads `MEMORY.md`, `Memoria.md`, `CLAUDE.md`, `USER.md`, `xbot-memoria.md`, and `memory/*.md`, drops secret-shaped lines, and skips text already stored. `POST /api/v1/memoria/esporta` writes `xbot-memoria.md` in that folder. It overwrites `MEMORY.md` only when the file is missing or already starts with `<!-- xbot-memoria -->`. It does not overwrite `CLAUDE.md`. `POST /api/v1/memoria/cerca` with `{"parole":"..."}` searches. Claude Code can also call `memoria_unita_scrivi` and `memoria_unita_cerca`.

### Provider routing

Routing is off until `PUT /api/v1/impostazioni` sets `router.attivo` to `1`. An automatic provider choice then prefers a subscription client: coding uses Cursor, then Claude Code, then Grok; long context uses Claude Code first; a quick task uses Grok first; voice stays on the local faster-whisper process. Optional keys: `router.tipo` (`codice`, `contesto`, `visione`, `voce`, `rapido`), `router.limite_settimana` (a turn count), `router.tetto_giorno` (default `0.143`, so about 14.3% of that weekly count per day). If the weekly count is unset, the cap is not applied and the reason says so. A rate-limit failure stores `router.ultimo_fallito`; the next automatic choice skips that client. `POST /api/v1/router` previews a choice and writes `router.scelta` with the reason. If no subscription client is available and `XAI_API_KEY` is set, the decision is logged as an API fallback. The server does not start that API turn.

## Quick start

Requirements: macOS or Linux, git, a C compiler, python3, curl, Rust 1.99 or newer, and at least one of `claude`, `agent` (Cursor), or `grok`. Voice needs ffmpeg. A Linux server that should show assistant desktops also needs Xvfb, openbox or fluxbox, x11vnc, ttyd, tmux, and Chrome.

```bash
git clone https://github.com/AndyTrust/XBot.git
cd XBot
./installa.sh
```

The script asks for the orchestrator name (default XBot) and the mode, builds, creates the user, password, and TOTP, installs the service, and prints the URL. Running it again updates the programs and the interface. The database, secrets, and user stay.

| Mode | Where | Address |
|---|---|---|
| `locale` | your Mac or PC | `http://127.0.0.1:8787/app/` |
| `vps` | a Linux server, user `xbot`, data in `/var/lib/xbot` | `https://<your domain>/app/` behind Caddy |
| `worker` | another computer attached to an existing server | ticket from the server, then `./installa.sh --modo worker ...` |

Settings live in `~/.config/xbot/xbot.env` or `/etc/xbot/xbot.env`. Every variable is listed in [xbot.env.esempio](xbot.env.esempio).

A manual loop, with the fake provider and no subscription:

```bash
BIN=target/debug/xbot-server
export XBOT_DB=/tmp/xbot-prova/xbot.sqlite
XBOT_PASSWORD='demo-password' $BIN impianta --nome Demo --finto
XBOT_WEB="$PWD/web" $BIN
```

`impianta` reads the password from `XBOT_PASSWORD` (at least 8 characters). `--finto` registers the fake provider, which replies with the reversed text in three pieces. `[fallisci]` in the text makes the turn fail.

## How XBot uses Grok

Grok in XBot is the official CLI (`grok`, package `@xai-official/grok`), not a call to `https://api.x.ai`. The adapter is `crates/provider/src/grok.rs`. Sign-in is `grok login --device-auth`. XBot can start that command; you complete it. Quota from this client is not read (`quota` returns nothing).

Which process runs depends on warm processes. `XBOT_CALDO_MINUTI` defaults to 15. Any value other than `0` keeps one `grok` process per session. `0` closes it at the end of the turn and uses the headless CLI instead.

### Headless CLI

Used when warm processes are off. `grok` does not read the prompt on stdin. The text goes in `--single=`, the system prompt in `--rules=`. A new session gets a UUID in `--session-id=`; the next turn uses `--resume=<id>`. The form `--option=value` is used so a prompt that starts with `-` is not parsed as a flag.

```text
grok --single=<user text and attachment paths>
     --output-format streaming-json
     --session-id=<uuid>          # or --resume=<id>
     -m <model>                   # when the session has one
     --reasoning-effort <level>   # when the level is a short token
     --rules=<system prompt>      # profile, memory, instructions
```

The machine permission (`never`, `ask`, `always`; `plan` counts as never, `bypassPermissions` as always) becomes flags:

| Permission | Flags |
|---|---|
| never | `--deny=Bash --deny=Edit --deny=Write --deny=MCPTool --permission-mode dontAsk` |
| ask | `--permission-mode dontAsk` |
| always | `--always-approve` |

Headless mode has nobody to answer a prompt. `dontAsk` denies what would have been asked. Reads stay allowed. If a write is denied for that reason, the chat gets a warning that says the machine permission is not "always".

Each stdout line is one JSON event: `text`, `thought`, `tool_call`, `tool_call_update`, `usage`, `end` (last, with `sessionId` and token counts), or `error`. Those become chat rows.

Concrete case. The session provider is `grok`, the model is `grok-4.5`, warm processes are off, and the machine permission is `always`. The user sends "Add a function that reverses a string, and a test." XBot spawns one `grok` process with `--single` set to that sentence, `--always-approve`, and `--rules` set to the assistant profile plus memory. If Grok edits a file and runs the test, the `tool_call` lines show up in the chat, and the `end` line closes the turn with the token counts. The same chat, sent again, goes out with `--resume` and the session id from the first `end`.

### ACP, the warm process

Used by default. The process is:

```text
grok agent [--always-approve] -m <model> stdio
```

`--always-approve` is added only when the permission is `always`. The protocol is JSON-RPC, one message per line, observed with grok 1.0.70:

1. `initialize`. XBot announces no filesystem and no terminal capability of its own.
2. `session/load` when the chat already has a Grok session id, otherwise `session/new`. The new-session params are the working directory, `mcpServers: []`, and, when there is a system prompt, `_meta.rules`. Grok chooses the session id.
3. Wait until Grok says its MCP servers are ready, at most 60 seconds (see below).
4. `session/set_config_option` with `configId: reasoning_effort` when a level was requested.
5. `session/prompt` with the user text. `session/update` chunks become text, reasoning, and tool rows.

A `session/request_permission` is answered with `allow-once` or `reject-once`:

| Permission | Answer |
|---|---|
| always | `allow-once` (the process was also started with `--always-approve`) |
| never | `reject-once`, and a warning in the chat |
| ask, with the in-app permission callback | the user is asked; allow or reject follows the answer |
| ask, with no callback | `reject-once` |

The callback is registered for Grok turns on the server, on the same internal socket Claude Code uses for permission prompts. A denial is a refusal, not a cancelled turn: the following `stopReason: cancelled` is reported as a refusal.

### GROK_HOME

Without an isolated home, `grok` would load the operator's Claude and Cursor config: MCP servers, hooks, skills, global rules, `~/.grok` memory, and the code index. XBot points both `HOME` and `GROK_HOME` at a directory it owns (`$XBOT_DATI/grok-home`, or `~/.xbot/grok-home`, or `<worker>/grok-home`). It also sets `GROK_MEMORY=0`, `GROK_SUBAGENTS=0`, `GROK_TELEMETRY_ENABLED=0`, `GROK_FEEDBACK_ENABLED=0`, and `GROK_DISABLE_AUTOUPDATER=1`.

Inside that directory, written on every start:

- `auth.json` is a symlink to `~/.grok/auth.json` (a mode `0600` copy if the symlink cannot be made). A newer real file is copied back, so a refreshed token is not lost.
- `sessions` is a symlink to `~/.grok/sessions`.
- `config.toml` turns off telemetry, feedback, code indexing, memory, subagents, and the Claude, Cursor, and Codex compatibility imports. `shell_environment_policy` sets `HOME` back to the real home for commands Grok launches.
- `requirements.toml` sets `allow_managed_hooks_only = true`, which is what disables hooks that would otherwise come from Claude and Cursor plugins.

Commands Grok runs therefore see the real home. Grok itself does not.

### MCP wait

`session/new` in the ACP call sends `mcpServers: []`. The connections for that turn are not passed there. They are appended to `config.toml` in a per-session home (`grok-home/sessioni/<session id>`), as `[mcp_servers.<name>]` with `startup_timeout_sec = 60`. A stdio server gets the real `HOME`, so it can still find its own files.

Grok 1.0.70 answers `session/new` before those servers finish `initialize`, and the first prompt would otherwise see no MCP tools. XBot reads Grok's own notifications before that first prompt: `_x.ai/mcp/servers_updated`, `_x.ai/mcp/init_progress`, `_x.ai/mcp/server_status`, and `_x.ai/mcp_initialized`. It waits until every declared server has finished or the 60 second cap is hit. On the cap, the turn starts anyway and the chat gets a warning that the connections did not answer. Unknown requests from Grok during the wait get JSON-RPC error `-32601`.

## Optional API demo

[examples/grok-webhook-bot](examples/grok-webhook-bot) is a separate program: an HTTP webhook in, one chat-completion call to `https://api.x.ai/v1` out, key from `XAI_API_KEY`. It is not used by `xbot-server`. The tests mock the API.

## Security

- Password and TOTP. Five failures in five minutes from one address return `429 troppi_tentativi`.
- Secrets are generated by the installer. The env file is mode `0600` (`0640` on the server).
- The cookie secret also encrypts the TOTP seed. Rotate it only with `xbot-server ruota-segreto`.
- Closing a local permission or a command review writes `permesso.risolto` in the system diary: request id, session id, type, outcome, and whether it was saved as "always". The command text is not copied into that row.
- Do not put secrets, env files, or personal data in issues.

## License

[LICENSE](LICENSE) (MIT). Third-party code (noVNC, pako): [AVVISI-TERZI.md](AVVISI-TERZI.md).

People and agents changing the code should read [AGENTS.md](AGENTS.md). Before a change: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`.
