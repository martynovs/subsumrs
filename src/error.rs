use reqwest::StatusCode;

use crate::CorrelationId;

pub type Result<T> = std::result::Result<T, ApiError>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ApiError {
    #[error("Sumsub app token and secret key are required")]
    MissingCredentials,
    #[error("invalid Sumsub app token header")]
    InvalidAppToken,
    #[error("base URL must be an HTTPS origin (HTTP is allowed for loopback only)")]
    InvalidBaseUrl,
    #[error("invalid applicant ID")]
    InvalidApplicantId,
    #[error("applicant external user ID is required when no Sumsub applicant ID is provided")]
    MissingApplicantExternalUserId,
    #[error("wallet ownership confirmation for a new applicant requires a full name")]
    MissingWalletApplicantFullName,
    #[error("disable scoring to preserve an imported review decision")]
    ImportReviewRequiresScoringDisabled,
    #[error("Sumsub accepts at most 1000 transactions per import request")]
    ImportBatchTooLarge,
    #[error("invalid transaction ID")]
    InvalidTransactionId,
    #[error("invalid ownership status")]
    InvalidOwnershipStatus,
    #[error("system clock is before the Unix epoch")]
    Clock(#[source] std::time::SystemTimeError),
    #[error("could not encode the Sumsub request body")]
    Encode,
    #[error("Sumsub HTTP request failed")]
    Transport(#[source] reqwest::Error),
    #[error("Sumsub returned HTTP {status}")]
    Http {
        status: StatusCode,
        correlation_id: Option<CorrelationId>,
    },
    #[error("could not decode the Sumsub response")]
    Decode,
}

impl ApiError {
    pub(crate) fn transport(error: reqwest::Error) -> Self {
        Self::Transport(error.without_url())
    }
}
