//! Il file di nota predefinito di una cartella di memoria (progetto o cartella comune): quello
//! che il motore mette nel testo di sistema e quello che `leggi_memoria` apre senza un percorso.
//!
//! Le convenzioni viste finché XBot ha un solo file per cartella: `<nome-cartella>.md` (XBot),
//! `Memoria.md` (ripiego storico) e `MEMORIA.md`, tutto maiuscolo, come nella memoria comune di
//! Andrea su OneDrive (`Andrea Brain/Progetti/<progetto>/MEMORIA.md`). Si prova il primo che
//! esiste; se nessuno esiste si dà comunque un nome, per dire chiaramente quale manca.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// I nomi provati dentro `cartella`, in ordine; `<nome-cartella>.md` solo se la cartella ha un
/// nome (non la radice `/`).
fn candidati(cartella: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(nome) = cartella.file_name() {
        let mut nota: OsString = nome.into();
        nota.push(".md");
        v.push(cartella.join(nota));
    }
    v.push(cartella.join("MEMORIA.md"));
    v.push(cartella.join("Memoria.md"));
    v
}

/// Il primo file che esiste fra i candidati; altrimenti il primo candidato (così un errore di
/// lettura dice il nome che ci si aspettava).
pub fn nota_predefinita(cartella: &Path) -> PathBuf {
    let v = candidati(cartella);
    v.iter()
        .find(|p| p.is_file())
        .cloned()
        .or_else(|| v.into_iter().next())
        .unwrap_or_else(|| cartella.join("Memoria.md"))
}

#[cfg(test)]
mod test {
    use super::*;

    fn cartella_prova(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("xbot-memoria-prova-{nome}-{}", nuovo_numero()));
        std::fs::create_dir_all(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        d
    }

    fn nuovo_numero() -> String {
        xbot_core::nuovo_id()
    }

    #[test]
    fn preferisce_il_nome_della_cartella() {
        let d = cartella_prova("progetto-a");
        std::fs::write(
            d.join(format!("{}.md", d.file_name().unwrap().to_string_lossy())),
            "x",
        )
        .unwrap();
        std::fs::write(d.join("MEMORIA.md"), "y").unwrap();
        assert_eq!(
            nota_predefinita(&d).file_name().unwrap(),
            format!("{}.md", d.file_name().unwrap().to_string_lossy()).as_str()
        );
    }

    #[test]
    fn ripiega_su_memoria_maiuscola_alla_andrea_brain() {
        let d = cartella_prova("progetto-b");
        std::fs::write(d.join("MEMORIA.md"), "contenuto").unwrap();
        assert_eq!(nota_predefinita(&d), d.join("MEMORIA.md"));
    }

    #[test]
    fn ripiega_su_memoria_minuscola_se_e_l_unica() {
        let d = cartella_prova("progetto-c");
        std::fs::write(d.join("Memoria.md"), "contenuto").unwrap();
        assert_eq!(nota_predefinita(&d), d.join("Memoria.md"));
    }

    #[test]
    fn senza_nulla_prova_il_primo_nome() {
        let d = cartella_prova("progetto-d");
        let nome_cartella = d.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(nota_predefinita(&d), d.join(format!("{nome_cartella}.md")));
    }
}
