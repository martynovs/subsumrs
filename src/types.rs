//! Domain values have the same wire representation as strings but cannot be interchanged.

use std::borrow::Cow;

use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::{ApiError, Result};

pub(crate) fn serialize_extension_fields<S: Serializer>(
    fields: &Map<String, Value>,
    reserved: &[&str],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    if reserved.iter().any(|key| fields.contains_key(*key)) {
        return Err(serde::ser::Error::custom(
            "extension fields contain a reserved key",
        ));
    }
    fields.serialize(serializer)
}

macro_rules! string_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

string_type!(
    /// Sumsub's identifier for an applicant.
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(transparent)]
    ApplicantId
);

impl ApplicantId {
    pub(crate) fn path_segment(&self) -> Result<&str> {
        match self.as_str() {
            "" | "." | ".." | "-" => Err(ApiError::InvalidApplicantId),
            id => Ok(id),
        }
    }
}

string_type!(
    /// The caller's user identifier, distinct from Sumsub's applicant ID.
    #[derive(Serialize, Deserialize)]
    #[serde(transparent)]
    ExternalUserId
);
string_type!(
    /// Verification level configured in Sumsub.
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(transparent)]
    LevelName
);

macro_rules! cow_conversions {
    ($name:ident) => {
        impl<'a> From<&'a $name> for Cow<'a, $name> {
            fn from(value: &'a $name) -> Self {
                Self::Borrowed(value)
            }
        }

        impl From<$name> for Cow<'_, $name> {
            fn from(value: $name) -> Self {
                Self::Owned(value)
            }
        }
    };
}

cow_conversions!(ExternalUserId);
cow_conversions!(LevelName);

string_type!(
    /// An open-ended review status returned by Sumsub.
    #[derive(Debug, Deserialize)]
    #[serde(transparent)]
    ReviewStatus
);
string_type!(
    /// Sumsub request correlation identifier, useful when contacting support.
    #[derive(Debug, Deserialize)]
    #[serde(transparent)]
    CorrelationId
);
string_type!(
    /// Sumsub API app token. Not printable via `Debug`.
    AppToken
);
string_type!(
    /// Literal Sumsub app secret key. Not printable via `Debug`.
    SecretKey
);
string_type!(
    /// SDK token to deliver to the frontend. Not printable via `Debug`.
    #[derive(Deserialize)]
    #[serde(transparent)]
    SdkToken
);
string_type!(
    /// Travel Rule SDK session link. Treat it as a credential.
    #[derive(Deserialize)]
    #[serde(transparent)]
    SdkLink
);

macro_rules! wire_string_type {
    ($(#[$doc:meta])* $name:ident) => {
        string_type!(
            $(#[$doc])*
            #[derive(Serialize, Deserialize)]
            #[serde(transparent)]
            $name
        );
    };
}

wire_string_type!(EmailAddress);
wire_string_type!(PhoneNumber);
wire_string_type!(GivenName);
wire_string_type!(FullName);
wire_string_type!(FamilyName);
wire_string_type!(
    /// Date of birth as `YYYY-MM-DD`.
    DateOfBirth
);
wire_string_type!(
    /// ISO 3166-1 alpha-3 country code.
    CountryCode
);
wire_string_type!(PlaceOfBirth);
wire_string_type!(CompanyName);
wire_string_type!(CompanyRegistrationNumber);
wire_string_type!(
    /// Sumsub-assigned transaction ID (the `id` returned by Sumsub).
    TransactionId
);
wire_string_type!(
    /// Caller-assigned transaction identifier (the `txnId` submitted in transaction data).
    ExternalTransactionId
);

impl TransactionId {
    pub(crate) fn path_segment(&self) -> Result<&str> {
        match self.as_str() {
            "" | "." | ".." => Err(ApiError::InvalidTransactionId),
            id => Ok(id),
        }
    }
}

wire_string_type!(NoteId);
wire_string_type!(NoteText);
wire_string_type!(TransactionTag);
wire_string_type!(TransactionTagKind);
wire_string_type!(
    #[derive(PartialOrd, Ord)]
    PropertyKey
);
wire_string_type!(TimeZoneId);
wire_string_type!(TransactionOrder);
wire_string_type!(CurrencyCode);
wire_string_type!(ChainCode);
wire_string_type!(ChainTransactionId);
wire_string_type!(WalletAddress);
wire_string_type!(WalletAddressHash);
wire_string_type!(
    /// Travel Rule ownership action, for example `confirmed`.
    OwnershipStatus
);

impl OwnershipStatus {
    pub(crate) fn path_segment(&self) -> Result<&str> {
        match self.as_str() {
            "" | "." | ".." => Err(ApiError::InvalidOwnershipStatus),
            status => Ok(status),
        }
    }
}

wire_string_type!(PaymentMethodKind);
wire_string_type!(PaymentMethodSubtype);
wire_string_type!(
    /// Sumsub source key used to group records and separate access.
    SourceKey
);
wire_string_type!(PaymentMethodId);
wire_string_type!(PaymentMemo);
wire_string_type!(AccountIdentifier);
wire_string_type!(
    /// Hashed payment account identifier, in the encoding required by Sumsub.
    AccountIdentifierHash
);
