# Parità con Grok Bot

Confronto fra l'interfaccia web di XBot e le funzioni che Andrea usa di Grok Bot, per decidere
cosa manca davvero prima di dire che XBot è il suo doppione. La colonna «Grok Bot» viene dalla
descrizione di Andrea e da quello che si sa in giro: chi scrive non ha il codice di Grok Bot
sotto mano, quindi questa colonna va corretta da lui dove sbaglia.

Il confronto guarda le nove aree che Andrea ha indicato il 04/12/2026: chat per bot, gruppi,
memoria, routine, approvazioni, task, notifiche, collegamenti, file.

## Tabella

| Area | XBot oggi | Grok Bot (da verificare) | Manca |
|---|---|---|---|
| Chat per bot | Un assistente per bot, una sessione per conversazione, più sessioni per assistente, generazioni che azzerano la cronologia visibile senza perderla. Streaming SSE, bolle di testo/ragionamento/strumenti. | Una chat per bot, cronologia persistente. | Niente di grosso: XBot ha di più (più sessioni per bot). |
| Gruppi (più bot o bot+utente insieme) | Nessuna chat di gruppo vera. `@menzione` porta un messaggio dell'utente anche nella sessione del bot nominato; un bot può scrivere a un altro con `@nome` (`crates/server/src/menzioni.rs`), con limiti anti-loop (5 invii/10 min per coppia, catene di 3 passi). Sessioni figlie (`figlie.rs`): un bot apre una sotto-sessione di un altro bot e ne vede il risultato nel proprio diario. Lavagna comune (`lavagna.rs`): tutti i bot leggono/scrivono le stesse voci. | Gruppi con più bot (e persone) nella stessa chat. | Una vera chat di gruppo con cronologia condivisa e visibile a tutti i partecipanti insieme (oggi in XBot ogni bot ha la sua chat; le menzioni e le sessioni figlie imitano il gruppo ma non lo sono). |
| Memoria | Due livelli: per assistente (`memoria_cartella`, iniettata nel testo di sistema a ogni turno) e comune a tutti (impostazione `memoria.cartella`, con gli strumenti MCP `leggi_memoria`, `cerca_memoria`, `scrivi_memoria`: cercano e scrivono in tutta la cartella, non solo un file). Più la cassaforte cifrata per i segreti. | Memoria condivisa fra i bot di Andrea (OneDrive «Andrea Brain» + Notion). | Il collegamento con Notion (vedi sotto, in corso) e il puntamento della cartella comune al montaggio OneDrive reale (guida nel report della PR, non serve codice oltre a quanto già fatto in questa PR). |
| Routine | Tabella `routine` per assistente: cron a 5-7 campi, fuso locale, esecuzione con un invio `routine:<id>` nella sessione, esito registrato (`crates/db/src/routine.rs`, `crates/server/src/rotte/routine.rs`, `orologio.rs`). | Routine periodiche (quelle di Andrea girano come unit systemd fuori da XBot, non sul motore interno). | Niente per il motore stesso: la tabella `routine` di XBot già fa questo. Le unit systemd di Andrea (private-jet, revolut, patrimonio…) sono fuori dal repository (vedi la PR di robustezza) e sarebbe da valutare se spostarle dentro al motore come routine vere, ma è una scelta di prodotto, non un bug. |
| Approvazioni | Tabella `richieste`: un bot chiede un consenso (permesso di uno strumento, conferma di un'azione), l'utente approva/nega dalla chat o dalla rotta `/richieste`, scadenza automatica (`crates/server/src/rotte/richieste.rs`, `crates/server/src/richieste.rs`). | Approvazioni prima di un'azione sensibile. | Niente di grosso: il meccanismo c'è ed è usato (collegamenti, cassaforte, permessi degli strumenti). |
| Task (da fare, assegnazioni) | Non c'è una lista di task/to-do propria di XBot: le «routine» sono pianificate nel tempo, le «richieste» sono approvazioni puntuali, le sessioni figlie sono delega di un compito a un altro bot con un risultato che torna. Nessuna vista «cosa c'è da fare» trasversale ai bot. | Una lista di task assegnabili ai bot, con stato. | Una vista dei task aperti (query sulle sessioni/richieste aperte è già quasi tutto il dato: manca l'interfaccia che le raccoglie come lista unica, oggi sparse per bot). |
| Notifiche | Push web standard (VAPID): «tocca a te» quando un turno aspetta un computer spento o un accesso scaduto (`crates/server/src/push.rs`, `rotte/push.rs`). | Notifiche su più canali (push, probabilmente altro). | Da capire quali canali usa davvero Grok Bot oltre il push web prima di aggiungere altro. |
| Collegamenti (servizi esterni) | Catalogo di oltre 40 servizi con OAuth automatico o token (`rotte/catalogo.rs`): Notion, Google, Slack, GitHub, Microsoft 365, Linear, Atlassian, Stripe, e altri; canali MCP esterni in ingresso (`canali.rs`); computer collegati (`macchine.rs`). | Collegamenti equivalenti (Notion compreso). | Notion c'è già nel catalogo e supporta la registrazione automatica (verificato in questa sessione contro il server vero): manca solo che Andrea lo colleghi dall'interfaccia (vedi il report). |
| File | Allegati nelle chat (multipart → blob, spostabili fra sessioni, `rotte/allegati.rs`); cassaforte con import CSV; computer virtuale per bot con terminale e schermo (noVNC) quando serve lavorare su file veri (`computer.rs`). | Gestione file nelle chat. | Niente di grosso per l'uso in chat; XBot non ha un «esplora file» dedicato fuori dal terminale del computer virtuale, da valutare se serve. |

## Priorità proposta

1. Collegare Notion (già pronto nel codice, serve solo l'azione in chat/interfaccia): sblocca da solo buona parte della voce «memoria» e dà a XBot accesso diretto al registro centrale di Andrea.
2. Memoria comune sul montaggio OneDrive reale: puntare `memoria.cartella` e, dove serve, `memoria_cartella` degli assistenti al mount `/mnt/onedrive/Andrea Brain` (fatto in questa PR il controllo di validazione e il ripiego sul nome file `MEMORIA.md`; l'azione di puntamento resta da fare sulla VPS, vedi il report).
3. Vista dei task: la più vicina a mancare davvero, perché oggi il dato (routine, richieste aperte, sessioni figlie in corso) è sparso per bot senza un elenco unico. Da progettare: non è un errore da correggere, è una funzione nuova.
4. Chat di gruppo vera: la più grande differenza strutturale. Oggi XBot imita il gruppo con menzioni, sessioni figlie e lavagna comune; una chat condivisa fra più bot (e l'utente) nello stesso filo è un cambiamento di architettura (sessioni con più partecipanti, non un partecipante con collaboratori) da pianificare a parte, non da improvvisare in una correzione.
5. Notifiche su altri canali: da capire quali canali usa davvero Grok Bot (email? Telegram? altro?) prima di costruire qualcosa che non serve.
6. Un «esplora file» dedicato: utile solo se l'uso reale di Andrea lo richiede più spesso del terminale del computer virtuale che già c'è.

Le voci 1 e 2 sono coperte, in parte, da questa stessa tornata di lavoro (vedi la pull request e il
report). Le voci 3-6 sono proposte, non implementate: vanno decise con Andrea prima di scrivere
codice, perché cambiano cosa XBot fa, non solo come lo fa in modo più affidabile.
