# Grok Voice and remote computers

Evaluation only. Nothing in this note is implemented. Sources are the XBot tree as of this branch and the public xAI voice docs checked on 2026-12-06 (`POST /v1/tts`, `POST /v1/stt`, and the matching WebSocket endpoints on `api.x.ai`). Prices move; they are not repeated here.

## Voice today

Transcription is local. `POST /api/v1/trascrivi` accepts one audio part up to 25 MB, writes a temp file, and runs `voce/trascrivi.py` with the Python from `XBOT_VOCE_PYTHON` (default `python3`) and a 120 second timeout. The script is faster-whisper. The JSON result is returned with `motore: "faster-whisper"`. A missing script is `voce_non_configurata`. The temp file is removed. The message text is not logged.

Speech uses fish.audio. `POST /api/v1/sintesi` needs `FISH_API_KEY` and a voice id (`XBOT_FISH_VOCE` or the request). The call is `POST` to `XBOT_FISH_URL` (default `https://api.fish.audio/v1/tts`) with a bearer token, a `model` header (default `s2.1-pro`), JSON `{text, reference_id, format: mp3, latency: balanced, prosody.speed}`, and a 120 second timeout. Speed is clamped to 0.5–2.0. Text is capped at 5000 characters by the route. HTTP 402 on a paid model retries once with `s2.1-pro-free`; a second 402 is `credito_voce_finito`. The audio body is streamed back. Before synthesis, `voce/normalizza.py` expands numbers, times, and abbreviations; if that script fails, the original text is spoken.

The hands-free chat in the PWA uses these two routes. There is no Grok voice client in the tree.

## (a) Grok Voice API

What the public API adds, relative to the code above:

- Speech to text: `POST https://api.x.ai/v1/stt` for a file, and `wss://api.x.ai/v1/stt` for a stream. Auth is `Authorization: Bearer $XAI_API_KEY`. The stream defaults to model `grok-voice-transcribe-2.0`, PCM or telephony codecs, optional interim results, and a language hint.
- Text to speech: `POST https://api.x.ai/v1/tts` and `wss://api.x.ai/v1/tts`. The JSON body needs `text` and `language`. `voice_id` defaults to `eve` in the docs. Speed is documented as 0.7–1.5. Output defaults to MP3. Unary text is capped at 60 000 characters; the socket is the path for longer text.
- Both are cloud calls. The audio leaves the machine. That is the same shape as fish.audio, and the opposite of faster-whisper.

Approach. Keep faster-whisper as the default transcription: no key, audio stays on the server, the installer already knows how to build the venv (`./installa.sh --con-voce`). Add Grok as an optional engine behind `XAI_API_KEY`, selected by a setting, with the same route shapes (`trascrivi` / `sintesi`) so the PWA does not grow a second client. For speech, Grok can sit next to fish.audio: one key, a voice id, a language, and a fallback when the key or the credit is missing. Do not remove fish.audio in the same change; existing installs have `FISH_API_KEY` and a reference voice. Map the speed clamp explicitly (XBot allows 0.5–2.0, the Grok docs allow 0.7–1.5). Streaming TTS matches the current fish response, which is already a streamed body. Streaming STT would replace the "upload a file, wait up to 120 s" path and is a separate change in `web/voce.js` and `web/manilibere.js`.

Security. `XAI_API_KEY` is a secret of the same class as `FISH_API_KEY`: environment only, `SegretoTesto` if it is held in the process, never logged, never written into a chat row. Voice audio is personal data. A cloud STT path needs to be off unless the operator set the key on purpose. The product claim is that XBot does not replace subscription clients with API keys. Voice is already an exception for fish.audio. Grok voice must stay that kind of exception, not a back door that also sends chat turns to `api.x.ai`.

Effort. The server side is `crates/server/src/voce.rs` and `crates/server/src/rotte/voce.rs`: one more HTTP client, a config struct, and the tests in `crates/server/tests/s2_voce.rs` pointed at a local fake, the same way fish is tested with `XBOT_FISH_URL`. The web side is the two voice modules, only if the engine name or the error codes change. A streaming microphone is larger: it needs a WebSocket proxy and a different client. Normalization can stay in front of either TTS.

Recommendation. Augment, do not replace. Local faster-whisper remains the default. Grok TTS is a reasonable optional alternative to fish.audio when the operator already has an xAI key. Grok STT is optional and off by default, because it sends audio off the machine.

## (b) Remote computers as terminal and monitor

Three different things already exist. They are not one feature.

1. Agent jobs. `xbot-worker enroll <url> <ticket>` posts to `/api/v1/macchine/collega`. The ticket is single use and lasts 15 minutes. The worker stores a credential (mode `0600`) and opens `GET /api/v1/macchine/{id}/canale` with `Authorization: Bearer`. Frames carry jobs. The worker runs the official client (Claude, Cursor, Grok, Codex, Gemini) in a working directory. Secrets travel only in the live job frame; the saved `carico_json` keeps names and the length of the system prompt, not values. Heartbeat lease is 60 seconds. No heartbeat for 10 minutes fails the job as `macchina_persa`. A dropped socket does not cancel the turn: the worker replays its journal and the server applies each `seq` once. This works for any OS the Rust binary runs on, including a Linux VPS. It is not a terminal and not a screen.

2. Assistant desktops, Linux, on the same host as `xbot-server`. `crates/server/src/computer.rs` starts Xvfb, openbox or fluxbox, x11vnc, Chrome, and ttyd with tmux, all bound to `127.0.0.1`, as children of the server, with an environment that does not inherit `XBOT_*`. The PWA sees the screen through a WebSocket proxy to x11vnc and the terminal through a proxy to ttyd. No extra port is published. This is a terminal and a monitor, with the host's network, and only for that Linux machine.

3. One Windows PC. `XBOT_PC_WINDOWS` is a host (the comment in `rotte/pc_windows.rs` gives a Docker-network gateway as the example). If it is set, `GET /api/v1/pc-windows` says the view is active, and the PWA opens a full-screen iframe. The terminal is proxied to ttyd at base path `/term/pc` (tmux session `pc`). The screen is proxied to noVNC / websockify. The routes sit behind the session cookie. XBot does not install, start, or configure the Windows services, Caddy, or the bridge. Without the variable the API returns `attivo: false` and the UI hides the entry.

### Linux VPS

Approach. Keep using `xbot-worker` for agent turns. That is the supported remote path and it already isolates provider processes in a per-machine `GROK_HOME` when the worker runs Grok. For a terminal and a monitor, do not publish VNC or ttyd on the VPS. Run them on `127.0.0.1` on the VPS and carry the bytes on the existing machine WebSocket, the same way the server already proxies ttyd and x11vnc for a local desktop. A new frame type (`terminale`, `schermo`) is enough; a second public port is not.

Security. A remote shell is the host. The worker credential is the key: protect the enroll ticket, keep the credential file `0600`, and do not log frame bodies. Interactive shell and screen should require the machine permission `ask` for the first open, then the same rules as a local command (`permesso_azione`, and the `permesso.risolto` diary row). The VPS must not inherit the server's vault key. Today the job frame can contain decrypted connection env for that turn; a terminal frame must not. Clipboard and file copy from the screen are a data path and should be off until there is an explicit grant.

Effort. Protocol and hub: `crates/server/src/canale_macchina.rs`, `crates/worker/src/protocollo.rs`, `crates/worker/src/canale.rs`. Process supervision can follow `computer.rs`, but the processes live on the worker, so the server only proxies. UI: `web/macchine.js` and the computer page. Tests already fake a worker socket in `crates/server/tests/s2e_macchine.rs` and a fake desktop in `tests/desktop-finto.py`. This is a new stream in a protocol that today carries jobs, plus lifecycle (who starts Xvfb, what happens when the worker reconnects). It is a large change. It does not require a new authentication scheme.

### Windows PC

Approach. The PWA half is done (`web/pc-windows.js`, `rotte/pc_windows.rs`). What is missing is a supported way to run the ttyd session and the VNC bridge on a Windows machine the operator owns, and to reach them without putting `XBOT_PC_WINDOWS` on a routable address. Two paths:

- Short: document the current proxy. The operator runs ttyd and a VNC bridge where the server can reach them on a private network, sets `XBOT_PC_WINDOWS` to that host, and uses the existing iframe. XBot stays a reverse proxy.
- Parity with the Linux worker: a Windows build of `xbot-worker` enrolls the PC, and the terminal bytes move on the machine channel. A Windows screen is not Xvfb. It would be a Windows VNC or RDP bridge started by the operator, with the worker only tunneling. XBot should not ship an RDP client and should not store Windows passwords.

Security. `XBOT_PC_WINDOWS` is a raw host string. A wrong value makes the logged-in PWA a proxy to that host and port. Keep it off the public internet; the cookie is the only gate, and the proxy does not add a second check of the upstream. Tunneling through the worker removes that host string. Do not put the Windows login password in the vault and then replay it. Do not log the terminal stream.

Effort. The short path is documentation and a careful default (empty variable, UI hidden), which is the code today. The worker tunnel is large, and the Windows screen depends on software XBot does not manage. Agent turns on Windows are the smaller step: build `xbot-worker` for Windows and enroll it. The protocol is already OS-agnostic (`os` and `arch` are sent at enroll). A terminal still needs a Windows-side ttyd or ConPTY bridge that does not exist in this repo.

Recommendation. Use `xbot-worker` for agent work on both a Linux VPS and a Windows PC. Keep remote desktops off the public internet: local bind plus the existing authenticated proxy, later a stream on the machine channel. Do not treat `XBOT_PC_WINDOWS` as a general Windows connector; it is a private-network proxy to services the operator already runs.
