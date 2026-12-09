//! Tipi comuni di City Architect: raster, RNG deterministico, hash stabile,
//! formato del progetto (`city.json`), pacchetto del terreno e intestazioni degli output.

pub mod bundle;
pub mod hash;
pub mod output;
pub mod project;
pub mod raster;
pub mod rng;

pub use raster::Raster;
pub use rng::Rng;

/// Versione del generatore scritta in ogni output. Va aumentata quando un
/// cambio di codice altera i risultati (i test golden lo segnalano).
pub const GENERATOR_VERSION: &str = "0.5.0";

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Json(serde_json::Error),
    Msg(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O: {e}"),
            Error::Json(e) => write!(f, "JSON: {e}"),
            Error::Msg(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

/// Crea un errore con messaggio.
pub fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error::Msg(msg.into()))
}
