#!/bin/sh
# Importa nel container i flussi di esempio di questo modulo (segnaposto, spenti).
# I flussi veri si importano con importa-flussi.sh, da una cartella fuori dal repository.
set -eu
QUI="$(CDPATH= cd -- "$(dirname "$0")" && pwd)"
CONTAINER="${N8N_CONTAINER:-n8n-xbot}"

"$QUI/costruisci.sh" >/dev/null
docker cp "$QUI/flussi/." "$CONTAINER:/tmp/xbot-flussi-esempio"
docker exec "$CONTAINER" n8n import:workflow --separate --input=/tmp/xbot-flussi-esempio
docker exec "$CONTAINER" rm -rf /tmp/xbot-flussi-esempio
echo "esempi importati in $CONTAINER, spenti"
echo "nel nodo sendText sostituisci SEGNAPOSTO_WAHA_API_KEY con la credenziale di n8n"
