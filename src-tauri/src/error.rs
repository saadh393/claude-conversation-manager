use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Already exists: {0}")]
    Conflict(String),
    #[error("Invalid data: {0}")]
    Invalid(String),
    #[error("Claude app control failed: {0}")]
    Process(String),
    #[allow(dead_code)] // only built on non-macOS, non-Windows targets
    #[error("This operating system is not supported")]
    Unsupported,
    #[error("Another operation is still running")]
    Busy,
    #[error("File error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    fn kind(&self) -> &'static str {
        match self {
            AppError::NotFound(_) => "not_found",
            AppError::Conflict(_) => "conflict",
            AppError::Invalid(_) => "invalid",
            AppError::Process(_) => "process",
            AppError::Unsupported => "unsupported",
            AppError::Busy => "busy",
            AppError::Io(_) => "io",
            AppError::Json(_) => "json",
        }
    }
}

/// Sent to the frontend as `{ kind, message }` so the UI can react per kind.
impl Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("AppError", 2)?;
        st.serialize_field("kind", self.kind())?;
        st.serialize_field("message", &self.to_string())?;
        st.end()
    }
}
