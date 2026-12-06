# n8n e WAHA dentro XBot

n8n e il gateway WhatsApp WAHA stanno nel modulo. XBot riceve i messaggi, li consegna al flusso e, se serve, a un assistente. L'editor di n8n si apre dalla PWA, dietro lo stesso login.

I file in `flussi/` sono esempi. I flussi veri restano sulla VPS, in `/var/lib/xbot/n8n-flussi`, e non entrano nel repository (`.gitignore`: `ops/n8n-xbot/`, `ops/n8n-posta/`, `n8n-flussi/`, `ops/n8n/reali/`).

## File

```
ops/n8n/
├── README.md
├── docker-compose.n8n.yml    n8n + WAHA, rete di XBot, porte solo su 127.0.0.1
├── .env.esempio              variabili del compose, segnaposto al posto dei segreti
├── caddy-n8n.txt             blocco da incollare nel Caddyfile, non applicato da solo
├── costruisci.sh             controlla gli esempi
├── importa-esempi.sh         importa gli esempi nel container
├── importa-flussi.sh         importa i flussi veri dalla cartella della VPS
└── flussi/
    ├── waha-messaggio.json   webhook in entrata, path waha-messaggio
    └── manda-whatsapp.json   POST http://waha:3000/api/sendText
```

`costruisci.sh` controlla che il JSON sia valido e che ci sia la parola `SEGNAPOSTO`.

## Variabili di XBot

Stanno in `xbot.env.esempio`. Sul servizio `xbot` servono almeno:

```
XBOT_N8N_URL=http://127.0.0.1:5678
XBOT_N8N_WEBHOOK_URL=http://127.0.0.1:5678/n8n/webhook/waha-messaggio
XBOT_N8N_PERCORSO=/n8n/
XBOT_WAHA_URL=http://127.0.0.1:3000
XBOT_WAHA_CHIAVE=<WAHA_API_KEY, solo per la sonda>
XBOT_WAHA_SEGRETO=<segreto del webhook, uguale a WHATSAPP_HOOK_HMAC_KEY>
XBOT_WAHA_ASSISTENTE=<id assistente, oppure vuoto>
XBOT_WAHA_INCLUDI_PROPRI=0
```

`XBOT_WAHA_SEGRETO` e `XBOT_WAHA_CHIAVE` sono due segreti diversi. Il primo autentica WAHA verso XBot. Il secondo è la chiave con cui XBot, se serve, chiama WAHA. Senza `XBOT_WAHA_SEGRETO` il webhook risponde 503.

Con `N8N_PATH=/n8n/` il webhook interno è `/n8n/webhook/waha-messaggio`. Senza quel prefisso è `/webhook/waha-messaggio` e si può omettere `XBOT_N8N_WEBHOOK_URL`.

## Webhook

`POST /api/v1/integrazioni/waha/webhook`

Non usa il cookie di sessione. Il corpo è il JSON di WAHA. XBot accetta la richiesta se vale una delle due:

- header `X-Webhook-Hmac` uguale all'HMAC-SHA512 esadecimale del corpo grezzo, chiave `XBOT_WAHA_SEGRETO`. Se c'è `X-Webhook-Hmac-Algorithm` deve essere `sha512`;
- header `X-Api-Key` uguale allo stesso segreto (WAHA lo manda con `WHATSAPP_HOOK_CUSTOM_HEADERS`).

L'evento `message` viene inoltrato. Gli altri eventi rispondono 200 con `"ignorato":"evento"`, così WAHA non riprova. I messaggi con `fromMe: true` sono ignorati, salvo `XBOT_WAHA_INCLUDI_PROPRI=1`: un invio fatto da `manda_whatsapp` non rientra come messaggio nuovo.

Risposta quando l'inoltro riesce:

```json
{"accettato":true,"evento":"message","ignorato":null,"inoltrato_n8n":true,"inoltrato_assistente":false}
```

Se n8n non risponde, lo stato è 502 `inoltro_fallito` e WAHA riprova. Il testo del messaggio non va nei log: si registrano evento, lunghezza e l'esito.

`GET /api/v1/integrazioni/n8n` richiede il login e alimenta Impostazioni → Automazioni (n8n).

## WAHA sulla VPS

Indirizzo pubblico del server: `https://xbot.srv1318511.hstgr.cloud`.

Variabili del container `waha` (stesso segreto di `XBOT_WAHA_SEGRETO`, non la `WAHA_API_KEY`):

```
WHATSAPP_HOOK_URL=https://xbot.srv1318511.hstgr.cloud/api/v1/integrazioni/waha/webhook
WHATSAPP_HOOK_EVENTS=message
WHATSAPP_HOOK_HMAC_KEY=<XBOT_WAHA_SEGRETO>
WHATSAPP_HOOK_CUSTOM_HEADERS=X-Api-Key:<XBOT_WAHA_SEGRETO>
WHATSAPP_HOOK_RETRIES_POLICY=linear
WHATSAPP_HOOK_RETRIES_DELAY_SECONDS=2
WHATSAPP_HOOK_RETRIES_ATTEMPTS=4
```

Il formato dell'header è `Nome:Valore`, senza spazio, come nella documentazione di WAHA. Più header si separano con `;`.

La configurazione globale non compare in `GET /api/sessions`. Dopo il cambio delle variabili il container va ricreato. In alternativa, sulla sessione già accesa, dall'host:

```bash
curl -s -X POST http://127.0.0.1:3000/api/sessions/default \
  -H "Content-Type: application/json" \
  -H "X-Api-Key: $WAHA_API_KEY" \
  -d "{\"name\":\"default\",\"config\":{\"webhooks\":[{\"url\":\"https://xbot.srv1318511.hstgr.cloud/api/v1/integrazioni/waha/webhook\",\"events\":[\"message\"],\"hmac\":{\"key\":\"$XBOT_WAHA_SEGRETO\"},\"customHeaders\":[{\"name\":\"X-Api-Key\",\"value\":\"$XBOT_WAHA_SEGRETO\"}]}]}}"
```

Poi avviare di nuovo la sessione, se WAHA l'ha fermata. La chiave HMAC è testo UTF-8, non base64.

## Compose

```bash
cd ops/n8n
cp .env.esempio .env
# riempire i segnaposto; .env non si committa
mkdir -p /var/lib/xbot/n8n-flussi
docker network create xbot   # oppure XBOT_RETE con la rete che Caddy usa già
docker compose --env-file .env -f docker-compose.n8n.yml up -d
```

`n8n-xbot` e `waha` sono i nomi dei container. Se sulla VPS esistono già, non rilanciare il compose sopra di loro: si allineano le variabili a mano. Le porte pubblicate sono `127.0.0.1:5678` e `127.0.0.1:3000`. Fra i container l'indirizzo di WAHA è `http://waha:3000`.

I flussi veri si importano da quella cartella, montata in sola lettura su `/flussi`:

```bash
XBOT_N8N_FLUSSI=/var/lib/xbot/n8n-flussi ./importa-flussi.sh
```

Lo script si ferma se la cartella è dentro il clone. Gli esempi, con i segnaposto, si importano con `./importa-esempi.sh`. Nel nodo `sendText` si sostituisce `SEGNAPOSTO_WAHA_API_KEY` con la credenziale di n8n (oppure con `{{$env.WAHA_API_KEY}}`: il compose passa `WAHA_API_KEY` al container). L'import lascia i flussi spenti.

## Caddy

Il blocco è `caddy-n8n.txt`. Va dentro il sito di XBot, prima del `reverse_proxy` verso il server. `forward_auth` chiama `GET /api/v1/io`: 200 con il cookie, 401 senza. È lo stesso controllo usato per `/vps-desktop/`. Se Caddy è un container, `reverse_proxy` punta a `n8n-xbot:5678` e `forward_auth` all'indirizzo con cui quel container raggiunge XBot.

n8n va avviato con `N8N_PATH=/n8n/`: il prefisso non si toglie. Il webhook di WAHA non passa da questo `handle`: arriva a XBot sul reverse proxy generale.

Dopo l'incolla: `caddy reload`. Questo modulo non modifica il Caddyfile da solo.

## Interfaccia

Impostazioni → Automazioni (n8n) mostra se n8n e WAHA rispondono, l'ultimo evento (senza il testo), l'elenco dei flussi di esempio e il link all'editor `/n8n/`.
