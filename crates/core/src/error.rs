use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

/// Messages are shown to clinic staff as they are, so they say what to do next.
#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("Ya quedó registrada tu {kind} a las {at}. Espera un minuto si necesitas marcar otra cosa.")]
    DoublePunch { kind: &'static str, at: String },
    #[error("Esa marca ya no corresponde. Vuelve a elegir tu nombre e inténtalo de nuevo.")]
    WrongAction,
    #[error("PIN incorrecto. Te quedan {left} intentos.")]
    WrongPin { left: i64 },
    #[error("Demasiados intentos. Espera {seconds} segundos.")]
    Locked { seconds: i64 },
    #[error("Usuario o contraseña incorrectos.")]
    WrongPassword,
    #[error("El disco está lleno. Libera espacio y vuelve a intentarlo.")]
    DiskFull,
    #[error("El archivo de datos está dañado: {0}")]
    Damaged(String),
    #[error("Estos datos son de una versión más nueva del checador. Instala la versión más reciente.")]
    NewerData,
    #[error("No se pudo leer o guardar los datos: {0}")]
    Db(rusqlite::Error),
    #[error("No se pudo usar el archivo o la carpeta: {0}")]
    Io(std::io::Error),
    #[error("No se pudo crear el archivo de Excel: {0}")]
    Xlsx(#[from] rust_xlsxwriter::XlsxError),
    #[error("No se pudo crear el archivo CSV: {0}")]
    Csv(#[from] csv::Error),
}

impl Error {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Error::Invalid(msg.into())
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        match e.sqlite_error_code() {
            Some(DiskFull) => Error::DiskFull,
            Some(DatabaseCorrupt | NotADatabase) => Error::Damaged(e.to_string()),
            _ => Error::Db(e),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::StorageFull { Error::DiskFull } else { Error::Io(e) }
    }
}
