-- Migrazione 014 (2026-12-06): memoria condivisa fra i provider e compiti con un solo sì.

CREATE TABLE memoria_voce (
    id TEXT PRIMARY KEY,
    genere TEXT NOT NULL,
    testo TEXT NOT NULL,
    fonte TEXT NOT NULL,
    chiave TEXT NOT NULL UNIQUE,
    giorno TEXT NOT NULL,
    ms INTEGER NOT NULL
);

CREATE INDEX memoria_voce_ms ON memoria_voce (ms);

CREATE TABLE compito (
    id TEXT PRIMARY KEY,
    titolo TEXT NOT NULL,
    radice TEXT NOT NULL,
    modo TEXT NOT NULL,
    stato TEXT NOT NULL,
    budget_passi INTEGER NOT NULL,
    budget_ms INTEGER NOT NULL,
    passi_fatti INTEGER NOT NULL DEFAULT 0,
    comandi_json TEXT NOT NULL,
    creato_ms INTEGER NOT NULL,
    approvato_ms INTEGER,
    avviato_ms INTEGER,
    finito_ms INTEGER,
    errore TEXT,
    sblocca INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE compito_passo (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    compito_id TEXT NOT NULL REFERENCES compito(id),
    indice INTEGER NOT NULL,
    argv_json TEXT NOT NULL,
    esito TEXT NOT NULL,
    codice INTEGER,
    motivo TEXT,
    uscita TEXT,
    ms INTEGER NOT NULL
);
