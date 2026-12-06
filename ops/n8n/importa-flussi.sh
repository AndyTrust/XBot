#!/bin/sh
# Importa in n8n i flussi reali che stanno solo sulla VPS.
# Non copia nulla nel repository e rifiuta una cartella dentro il clone.
set -eu

CARTELLA="${XBOT_N8N_FLUSSI:-/var/lib/xbot/n8n-flussi}"
CONTAINER="${N8N_CONTAINER:-n8n-xbot}"
QUI="$(CDPATH= cd -- "$(dirname "$0")" && pwd)"

if [ ! -d "$CARTELLA" ]; then
  echo "manca la cartella $CARTELLA" >&2
  exit 1
fi

if git -C "$QUI" rev-parse --show-toplevel >/dev/null 2>&1; then
  RADICE="$(git -C "$QUI" rev-parse --show-toplevel)"
  case "$CARTELLA" in
    "$RADICE"|"$RADICE"/*)
      echo "i flussi reali non stanno nel repository ($CARTELLA)" >&2
      exit 1
      ;;
  esac
fi

# Il compose monta la cartella su /flussi in sola lettura.
docker exec "$CONTAINER" n8n import:workflow --separate --input=/flussi
echo "importati i file di $CARTELLA nel container $CONTAINER"
echo "attivali dall'editor: l'import li lascia spenti"
