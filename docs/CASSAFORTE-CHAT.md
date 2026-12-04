# Cassaforte in chat

Le credenziali stanno in un posto solo: la cassaforte cifrata di XBot. L'assistente le usa per nome. Il valore non compare in chat, nei log né nel testo che torna al modello.

| Bisogno | Strumento | Dove sta il valore |
|---|---|---|
| Login di un sito (utente e password) | `cassaforte_salva` con genere `accesso` | Voce `accesso`. La password è cifrata. |
| Token o chiave API | `cassaforte_salva` con genere `segreto` | Voce `segreto`. Dal messaggio dopo arriva come variabile d'ambiente, a quell'assistente o a tutti. |
| Carta | `cassaforte_salva` con genere `carta` | Numero cifrato. Scadenza, intestatario e ultime 4 cifre nel riferimento, in chiaro. Il CVC non si chiede e non si salva. |
| Servizio MCP o OAuth (Google, Notion, Slack…) | `collegamento_aggiungi` | Il token sta sul collegamento, non in una voce della cassaforte. Il consenso OAuth è un link, non una password. |
| Usare un valore già salvato | `cassaforte_elenco`, poi `cassaforte_chiedi` | Se l'utente approva, il valore va in un file privato del turno e sparisce a fine turno. |
| Cambiare password, token o numero | `cassaforte_aggiorna` con l'id (o il titolo, se è unico) | Si riapre il campo protetto. Il genere non cambia. |
| Togliere una voce | `cassaforte_elimina` | L'utente conferma in chat. Il valore non viene mostrato. |

I contatti restano sulla pagina Cassaforte: sono in chiaro per scelta e non sono credenziali.

Una carta creata quando il CVC si cifrava lo perde al primo aggiornamento, anche solo del titolo. Una carta nuova che porta il campo `cvc` viene rifiutata.
