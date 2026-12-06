//! Il canale locale fra `mcp-ponte` e il lavoratore.
//!
//! Su Unix è il socket `<cartella>/xbot.sock` (0600). Su Windows Tokio non ha i
//! socket Unix: si ascolta su `127.0.0.1` e il percorso è un file di testo
//! `127.0.0.1:<porta>`. Il gettone resta il controllo d'accesso. La porta non
//! esce dalla macchina.

use std::path::Path;

#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;
#[cfg(windows)]
pub type Stream = tokio::net::TcpStream;

/// Vero se un altro lavoratore risponde già su questo percorso.
pub async fn occupato(percorso: &Path) -> bool {
    collega(percorso).await.is_ok()
}

pub async fn collega(percorso: &Path) -> std::io::Result<Stream> {
    #[cfg(unix)]
    {
        tokio::net::UnixStream::connect(percorso).await
    }
    #[cfg(windows)]
    {
        let testo = std::fs::read_to_string(percorso)?;
        let addr = testo.trim();
        if addr.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file del canale vuoto",
            ));
        }
        tokio::net::TcpStream::connect(addr).await
    }
}

pub struct Ascolto {
    #[cfg(unix)]
    interno: tokio::net::UnixListener,
    #[cfg(windows)]
    interno: tokio::net::TcpListener,
}

impl Ascolto {
    pub async fn accetta(&self) -> std::io::Result<Stream> {
        Ok(self.interno.accept().await?.0)
    }
}

/// Apre il canale e, su Unix, mette il socket a 0600.
pub async fn ascolta(percorso: &Path) -> std::io::Result<Ascolto> {
    #[cfg(unix)]
    {
        if percorso.exists() {
            let _ = std::fs::remove_file(percorso);
        }
        let interno = tokio::net::UnixListener::bind(percorso)?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(percorso, std::fs::Permissions::from_mode(0o600));
        Ok(Ascolto { interno })
    }
    #[cfg(windows)]
    {
        let interno = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let porta = interno.local_addr()?.port();
        if let Some(d) = percorso.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(percorso, format!("127.0.0.1:{porta}"))?;
        Ok(Ascolto { interno })
    }
}
