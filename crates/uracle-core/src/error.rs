use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("http request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid header: {0}")]
    Header(#[from] reqwest::header::InvalidHeaderValue),

    #[error("invalid header name: {0}")]
    HeaderName(#[from] reqwest::header::InvalidHeaderName),

    #[error("invalid url: {0}")]
    Url(#[from] url::ParseError),

    #[error("bad response: {0}")]
    BadResponse(String),

    #[error("cancelled")]
    Cancelled,

    #[error("encrypted / DRM-protected streams are not supported by design")]
    EncryptedStream,

    #[error("live streams are not supported, only VOD playlists")]
    LiveStream,

    #[error("unsupported format: {0}")]
    Unsupported(String),
}

impl Error {
    pub fn code(&self) -> u32 {
        match self {
            Error::Cancelled => 2,
            Error::EncryptedStream => 3,
            Error::LiveStream => 4,
            Error::Unsupported(_) => 5,
            _ => 1,
        }
    }
}
