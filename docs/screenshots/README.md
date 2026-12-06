# Screenshots

Images in this folder were taken in a clean demo. Names, messages, and passwords are fake. No phone numbers, no real accounts.

## Produced here

- `web-accesso.png`: the login screen of the local server, fake provider, no TOTP.
- `web-chat.png`: a demo assistant and a demo session. The user text is fake. The reply is the fake provider, which reverses the text. It is not a Grok reply.
- `terminale-provider-finto.png`: the same turn from `curl` against `127.0.0.1`. The provider is `finto`, not the `grok` CLI.

The `grok` binary is not installed in this environment, and there is no WhatsApp client. Those shots are not invented.

## For the owner to capture

Use fake chat data. Do not include real names, phone numbers, message text from a real account, or a real domain.

1. WhatsApp, in action. XBot has no WhatsApp channel. OpenClaw does (`extensions/whatsapp`, WhatsApp Web via Baileys). If the shot is of XBot, it has to be whatever external bridge you actually use, with a chat that was typed for the demo. If you do not have that bridge, skip the shot. Do not paste a screenshot from another product and label it XBot.
2. Grok, headless. A terminal on a machine where `grok` is logged in, showing one XBot turn with `XBOT_CALDO_MINUTI=0`: the process command line is `grok --single=... --output-format streaming-json`, and the chat shows the tool rows. Crop the home directory if it is identifying.
3. Grok, ACP. Same machine with the default warm process (`XBOT_CALDO_MINUTI` unset or `15`): one session stays on `grok agent ... stdio`, a second message in the same chat does not spawn a second process, and a permission prompt appears when the machine permission is `ask`.
4. `GROK_HOME`. `ls` of the isolated home (`$XBOT_DATI/grok-home` or `~/.xbot/grok-home`) showing `config.toml`, `requirements.toml`, and the `auth.json` symlink. Do not open `auth.json`.
