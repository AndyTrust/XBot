"""A standalone webhook that replies with the xAI Grok API.

This demo is not the XBot server. XBot talks to Grok by launching the official
`grok` client. This process calls the HTTP API and needs XAI_API_KEY.
"""

from __future__ import annotations

import json
import os
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class MancaChiave(RuntimeError):
    pass


class ErroreApi(RuntimeError):
    pass


def base_api() -> str:
    return os.environ.get("XAI_API_BASE", "https://api.x.ai/v1").rstrip("/")


def completa(messaggio: str, apri=None) -> str:
    """One chat-completions call. `apri` replaces urllib in tests."""
    chiave = os.environ.get("XAI_API_KEY", "").strip()
    if not chiave:
        raise MancaChiave("XAI_API_KEY is not set")
    modello = os.environ.get("XAI_MODEL", "grok-4").strip() or "grok-4"
    corpo = json.dumps(
        {
            "model": modello,
            "messages": [{"role": "user", "content": messaggio}],
        }
    ).encode()
    richiesta = urllib.request.Request(
        base_api() + "/chat/completions",
        data=corpo,
        headers={
            "Authorization": "Bearer " + chiave,
            "Content-Type": "application/json",
        },
        method="POST",
    )
    apri = apri or urllib.request.urlopen
    try:
        with apri(richiesta, timeout=60) as risposta:
            dati = json.load(risposta)
    except urllib.error.HTTPError as e:
        raise ErroreApi(f"HTTP {e.code}") from e
    except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as e:
        raise ErroreApi(str(e)) from e
    try:
        return dati["choices"][0]["message"]["content"]
    except (KeyError, IndexError, TypeError) as e:
        raise ErroreApi("risposta senza testo") from e


class Gestore(BaseHTTPRequestHandler):
    completa = staticmethod(completa)

    def log_message(self, fmt: str, *args) -> None:
        return

    def do_GET(self) -> None:  # noqa: N802
        if self.path.split("?", 1)[0] == "/salute":
            self._json(200, {"ok": True})
            return
        self._json(404, {"errore": "non_trovato"})

    def do_POST(self) -> None:  # noqa: N802
        if self.path.split("?", 1)[0] != "/webhook":
            self._json(404, {"errore": "non_trovato"})
            return
        lunghezza = int(self.headers.get("Content-Length", "0") or "0")
        if lunghezza > 1_000_000:
            self._json(413, {"errore": "corpo_troppo_grande"})
            return
        grezzo = self.rfile.read(lunghezza)
        try:
            corpo = json.loads(grezzo.decode() or "{}")
        except (UnicodeDecodeError, json.JSONDecodeError):
            self._json(400, {"errore": "json_non_valido"})
            return
        if not isinstance(corpo, dict):
            self._json(400, {"errore": "json_non_valido"})
            return
        messaggio = corpo.get("message", corpo.get("text", ""))
        if not isinstance(messaggio, str) or not messaggio.strip():
            self._json(400, {"errore": "messaggio_mancante"})
            return
        try:
            testo = self.completa(messaggio)
        except MancaChiave:
            self._json(503, {"errore": "chiave_assente"})
            return
        except ErroreApi:
            self._json(502, {"errore": "api"})
            return
        self._json(200, {"reply": testo})

    def _json(self, stato: int, corpo: dict) -> None:
        dati = json.dumps(corpo).encode()
        self.send_response(stato)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(dati)))
        self.end_headers()
        self.wfile.write(dati)


def servi(host: str, porta: int) -> None:
    ThreadingHTTPServer((host, porta), Gestore).serve_forever()


def main() -> None:
    host = os.environ.get("WEBHOOK_HOST", "127.0.0.1")
    porta = int(os.environ.get("WEBHOOK_PORT", "8788"))
    servi(host, porta)


if __name__ == "__main__":
    main()
