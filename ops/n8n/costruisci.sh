#!/bin/sh
# Controlla i flussi di esempio e stampa il comando del compose.
# Non parla con n8n e non legge segreti.
set -eu
cd "$(dirname "$0")"

python3 - << 'PY'
import json, pathlib, sys
qui = pathlib.Path(".")
file = sorted((qui / "flussi").glob("*.json"))
if len(file) < 2:
    sys.exit("in flussi/ servono almeno i due esempi")
for p in file:
    testo = p.read_text(encoding="utf-8")
    json.loads(testo)
    if "SEGNAPOSTO" not in testo:
        sys.exit(f"{p.name}: manca un segnaposto")
    for vietato in ("eyJ", "BEGIN ", "sk-", "whsec_"):
        if vietato in testo:
            sys.exit(f"{p.name}: contiene «{vietato}», non è un esempio")
    print(f"ok {p.name}")
invio = (qui / "flussi" / "manda-whatsapp.json").read_text(encoding="utf-8")
if "http://waha:3000/api/sendText" not in invio:
    sys.exit("manda-whatsapp.json non chiama sendText")
entrata = (qui / "flussi" / "waha-messaggio.json").read_text(encoding="utf-8")
if "waha-messaggio" not in entrata:
    sys.exit("waha-messaggio.json non ha il percorso del webhook")
PY

echo "esempi a posto"
echo "avvio (sulla VPS, dopo aver copiato .env.esempio in .env):"
echo "  docker compose --env-file .env -f docker-compose.n8n.yml up -d"
