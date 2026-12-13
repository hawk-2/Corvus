use thiserror::Error;
use tonic::Status;

#[derive(Debug, Error)]
pub enum Error {
    #[error("Invalid configuration: {0}")]
    Configuration(String),

    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    #[error("Authentication required")]
    Unauthenticated,

    #[error("Permission denied")]
    PermissionDenied,

    #[error("The resource does not meet the operation preconditions")]
    FailedPrecondition,

    #[error("Resource not found")]
    NotFound,

    #[error("Unsupported operation: {0}")]
    Unsupported(String),

    #[error("Upstream unavailable")]
    Unavailable,

    #[error("Invalid upstream response: {0}")]
    InvalidResponse(String),

    #[error("Upstream rate limit exceeded")]
    RateLimited,

    #[error("HTTP transport error")]
    Http(#[from] reqwest::Error),

    #[error("JSON decoding error")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<Error> for Status {
    fn from(error: Error) -> Self {
        match error {
            Error::Configuration(_) => Status::internal("Invalid adapter configuration"),

            Error::InvalidRequest(msg) => Status::invalid_argument(msg),

            Error::Unauthenticated => Status::unauthenticated("Authentication required"),

            Error::PermissionDenied => Status::permission_denied("Permission denied"),

            Error::FailedPrecondition => Status::failed_precondition(
                "The resource does not meet the operation preconditions",
            ),

            Error::NotFound => Status::not_found("Resource not found"),

            Error::Unsupported(msg) => Status::unimplemented(msg),

            Error::RateLimited => Status::resource_exhausted("Upstream rate limit"),

            Error::Unavailable | Error::Http(_) => Status::unavailable("Upstream unavailable"),

            Error::InvalidResponse(_) | Error::Json(_) => {
                Status::data_loss("Invalid upstream response")
            }
        }
    }
}
