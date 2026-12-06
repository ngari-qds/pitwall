use std::time::Duration;

/// Everything that can go wrong talking to BRAIN, classified so callers can decide what to do.
#[derive(Debug, thiserror::Error)]
pub enum BrainError {
    /// No valid session: sign in (or refresh) and retry.
    #[error("not signed in to BRAIN")]
    Unauthorized,
    /// BRAIN wants a Persona biometric check, completed in a browser at `url`.
    #[error("biometric verification required")]
    BiometricRequired { url: url::Url },
    /// Too many failed sign-ins; BRAIN requires a reCAPTCHA, which only the website can show.
    #[error("BRAIN requires a captcha; sign in on the website once, then try again")]
    CaptchaRequired,
    #[error("email or password is incorrect")]
    InvalidCredentials,
    /// HTTP 429. `retry_after` is BRAIN's requested wait, which can be as long as an hour.
    #[error("rate limited by BRAIN")]
    RateLimited { retry_after: Option<Duration> },
    /// HTTP 429 because every simulation slot of the account is in use (the website and the API
    /// share them). Nothing is wrong with the request: send it again when a slot is free.
    #[error("BRAIN's concurrent-simulation limit is full; waiting for a free slot")]
    ConcurrencyLimit,
    /// HTTP 400 with BRAIN's field-by-field validation messages.
    #[error("BRAIN rejected the request: {0}")]
    Validation(serde_json::Value),
    #[error("BRAIN returned HTTP {status}")]
    Http { status: u16, body: String },
    #[error("network error: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("unexpected response from BRAIN: {0}")]
    Decode(String),
}

impl BrainError {
    /// True for failures worth retrying later without changing the request.
    pub fn is_transient(&self) -> bool {
        match self {
            BrainError::RateLimited { .. } | BrainError::ConcurrencyLimit => true,
            BrainError::Http { status, .. } => *status >= 500 || *status == 408,
            BrainError::Transport(e) => e.is_timeout() || e.is_connect() || e.is_request(),
            _ => false,
        }
    }

    /// True when the session must be restored before anything else can succeed.
    pub fn needs_session(&self) -> bool {
        matches!(
            self,
            BrainError::Unauthorized | BrainError::BiometricRequired { .. } | BrainError::CaptchaRequired
        )
    }
}

pub type Result<T> = std::result::Result<T, BrainError>;
