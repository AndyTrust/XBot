# Grok webhook bot (optional demo)

This folder is a small standalone program. It is not wired into the XBot server.

XBot itself launches the official `grok` client with the subscription already on the machine. It does not send that subscription to `https://api.x.ai`. This demo is the optional path that does call the HTTP API. It needs its own key, and that key stays in the environment.

## What it does

`POST /webhook` reads a JSON body `{"message": "..."}` (or `{"text": "..."}`) and answers `{"reply": "..."}`. The reply comes from one OpenAI-compatible chat completion:

`POST {XAI_API_BASE}/chat/completions` with `Authorization: Bearer $XAI_API_KEY`.

`GET /salute` returns `{"ok": true}`.

## Run

```bash
cp .env.example .env
# put a real key only in the environment of the process, never in git
export XAI_API_KEY=...
export XAI_MODEL=grok-4
python3 bot.py
```

`.env.example` lists the variable names. The program does not read a dotenv file; export the variables yourself. Default listen address is `127.0.0.1:8788`.

## Test

```bash
python3 -m unittest test_bot.py
```

The test stubs the HTTP call. It does not need a key and does not contact xAI.
