"""The webhook replies through a fake xAI response. No API key and no network."""

import json
import os
import threading
import unittest
import urllib.request
from http.server import ThreadingHTTPServer

import bot


class RispostaFinta:
    def __init__(self, dati: dict):
        self._dati = dati

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def read(self):
        return json.dumps(self._dati).encode()


def apri_finto(richiesta, timeout=60):
    assert richiesta.get_header("Authorization") == "Bearer test-key"
    assert richiesta.full_url.endswith("/chat/completions")
    corpo = json.loads(richiesta.data.decode())
    assert corpo["model"] == "grok-test"
    assert corpo["messages"][0]["content"]
    return RispostaFinta(
        {"choices": [{"message": {"content": "risposta finta"}}]}
    )


class Prove(unittest.TestCase):
    def setUp(self):
        self._env = {
            k: os.environ.get(k)
            for k in ("XAI_API_KEY", "XAI_MODEL", "XAI_API_BASE")
        }
        os.environ["XAI_API_KEY"] = "test-key"
        os.environ["XAI_MODEL"] = "grok-test"
        os.environ["XAI_API_BASE"] = "https://api.example.test/v1"

    def tearDown(self):
        for k, v in self._env.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v

    def test_completa_con_api_finta(self):
        self.assertEqual(bot.completa("ciao", apri=apri_finto), "risposta finta")

    def test_senza_chiave_non_chiama_la_rete(self):
        os.environ["XAI_API_KEY"] = ""

        def vietato(*args, **kwargs):
            raise AssertionError("la rete non va chiamata")

        with self.assertRaises(bot.MancaChiave):
            bot.completa("ciao", apri=vietato)

    def test_webhook_http(self):
        originale = bot.Gestore.completa
        bot.Gestore.completa = staticmethod(lambda messaggio, apri=None: "eco " + messaggio)
        server = ThreadingHTTPServer(("127.0.0.1", 0), bot.Gestore)
        filo = threading.Thread(target=server.serve_forever, daemon=True)
        filo.start()
        try:
            porta = server.server_address[1]
            corpo = json.dumps({"message": "demo"}).encode()
            richiesta = urllib.request.Request(
                f"http://127.0.0.1:{porta}/webhook",
                data=corpo,
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            with urllib.request.urlopen(richiesta, timeout=5) as risposta:
                dati = json.load(risposta)
            self.assertEqual(dati, {"reply": "eco demo"})
            with urllib.request.urlopen(
                f"http://127.0.0.1:{porta}/salute", timeout=5
            ) as risposta:
                self.assertEqual(json.load(risposta)["ok"], True)
        finally:
            server.shutdown()
            bot.Gestore.completa = originale


if __name__ == "__main__":
    unittest.main()
