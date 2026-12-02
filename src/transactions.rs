use std::collections::BTreeMap;

use chrono::NaiveDate;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use reqwest::Method;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use url::Url;

use crate::types::serialize_extension_fields;
use crate::{
    AccountIdentifier, AccountIdentifierHash, ApiError, ApplicantId, ChainCode, CurrencyCode,
    ExternalTransactionId, ExternalUserId, FullName, LevelName, NoteId, NoteText, PaymentMemo,
    PaymentMethodId, PaymentMethodKind, PaymentMethodSubtype, PropertyKey, Result, SdkToken,
    SourceKey, SumsubClient, TimeZoneId, TransactionDate, TransactionId, TransactionOrder,
    TransactionTag, TransactionTagKind,
};

pub struct Transactions<'a> {
    client: &'a SumsubClient,
}

/// Transaction data shared by Transaction Monitoring and Travel Rule.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionData {
    pub txn_id: ExternalTransactionId,
    #[serde(rename = "type")]
    pub kind: TransactionKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub txn_date: Option<TransactionDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<TimeZoneId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_key: Option<SourceKey>,
    pub applicant: Participant,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterparty: Option<Participant>,
    /// Type-specific financial details; the collection shows several different shapes.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub info: Map<String, Value>,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub user_platform_event_info: Map<String, Value>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub props: TransactionProperties,
}

impl TransactionData {
    pub fn new(
        txn_id: ExternalTransactionId,
        kind: TransactionKind,
        applicant: Participant,
    ) -> Self {
        Self {
            txn_id,
            kind,
            txn_date: None,
            zone_id: None,
            source_key: None,
            applicant,
            counterparty: None,
            info: Map::new(),
            user_platform_event_info: Map::new(),
            props: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum TransactionKind {
    Finance,
    Kyc,
    UserPlatformEvent,
    TravelRule,
}

#[derive(Clone, Serialize)]
pub struct Participant {
    #[serde(rename = "type")]
    pub kind: ParticipantKind,
    #[serde(rename = "externalUserId", skip_serializing_if = "Option::is_none")]
    pub external_user_id: Option<ExternalUserId>,
    #[serde(rename = "fullName", skip_serializing_if = "Option::is_none")]
    pub full_name: Option<FullName>,
    /// Build-specific fields such as `address`, `paymentMethod`, or `device`.
    /// Serialization rejects keys that are already modeled as fields.
    #[serde(flatten, serialize_with = "serialize_participant_details")]
    pub details: Map<String, Value>,
}

impl Participant {
    pub fn new(kind: ParticipantKind) -> Self {
        Self {
            kind,
            external_user_id: None,
            full_name: None,
            details: Map::new(),
        }
    }

    fn require_external_user_id(&self) -> Result<()> {
        self.external_user_id
            .as_ref()
            .filter(|id| !id.as_str().trim().is_empty())
            .ok_or(ApiError::MissingApplicantExternalUserId)?;
        Ok(())
    }
}

fn serialize_participant_details<S: Serializer>(
    details: &Map<String, Value>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serialize_extension_fields(details, &["type", "externalUserId", "fullName"], serializer)
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ParticipantKind {
    Individual,
    Company,
}

pub type TransactionProperties = BTreeMap<PropertyKey, Value>;

#[derive(Clone, Deserialize)]
pub struct AssignedTransactionTag {
    pub label: TransactionTag,
    #[serde(rename = "type")]
    pub kind: TransactionTagKind,
}

#[derive(Clone, Default)]
pub struct NewApplicantOptions {
    pub level_name: Option<LevelName>,
    pub access_token: Option<SdkToken>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportTransaction {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applicant_id: Option<ApplicantId>,
    pub data: TransactionData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<ImportReview>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TransactionTag>,
}

impl ImportTransaction {
    pub fn new(applicant_id: Option<ApplicantId>, data: TransactionData) -> Self {
        Self {
            applicant_id,
            data,
            review: None,
            tags: Vec::new(),
        }
    }
}

/// A decision to preserve when scoring of imported transactions is disabled.
#[derive(Clone, Copy, Serialize)]
#[serde(
    tag = "reviewStatus",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ImportReview {
    Completed { review_result: ImportReviewResult },
    OnHold,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReviewResult {
    pub review_answer: ReviewAnswer,
}

fn encode_import(items: &[ImportTransaction], score_saved_txns: bool) -> Result<Vec<u8>> {
    if items.len() > 1000 {
        return Err(ApiError::ImportBatchTooLarge);
    }

    let mut body = Vec::new();
    for item in items {
        if score_saved_txns && item.review.is_some() {
            return Err(ApiError::ImportReviewRequiresScoringDisabled);
        }
        match &item.applicant_id {
            Some(id) => {
                id.path_segment()?;
            }
            None => item.data.applicant.require_external_user_id()?,
        }
        serde_json::to_writer(&mut body, item).map_err(|_private| ApiError::Encode)?;
        body.push(b'\n');
    }
    Ok(body)
}

#[derive(Clone, Copy)]
pub struct ImportOptions {
    /// Ask Sumsub to continue past per-row server errors. Invalid local payloads
    /// still fail before the request is sent.
    pub ignore_errors: bool,
    pub score_saved_txns: bool,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ReviewAnswer {
    Green,
    Red,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CurrencyKind {
    Crypto,
    Fiat,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPaymentMethod {
    pub data: PaymentMethodData,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub institution_info: Map<String, Value>,
    pub external_id: PaymentMethodId,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodData {
    #[serde(rename = "type")]
    pub kind: PaymentMethodKind,
    #[serde(flatten)]
    pub account: PaymentAccount,
    /// Required for non-native tokens when registering a crypto wallet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crypto_chain: Option<ChainCode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency_code: Option<CurrencyCode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memo: Option<PaymentMemo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_name: Option<FullName>,
    /// Expiration date for a bank card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_type: Option<PaymentMethodSubtype>,
}

impl PaymentMethodData {
    pub fn new(kind: PaymentMethodKind, account: PaymentAccount) -> Self {
        Self {
            kind,
            account,
            crypto_chain: None,
            currency_code: None,
            memo: None,
            full_name: None,
            valid_until: None,
            sub_type: None,
        }
    }
}

/// Identify a payment account without requiring its raw identifier.
#[derive(Clone, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum PaymentAccount {
    Identifier {
        account_identifier: AccountIdentifier,
    },
    Hash {
        account_identifier_hash: AccountIdentifierHash,
    },
    Both {
        account_identifier: AccountIdentifier,
        account_identifier_hash: AccountIdentifierHash,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteRequest<'a> {
    txn_id: &'a TransactionId,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a NoteId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'a NoteText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<&'a [TransactionTag]>,
}

impl<'a> Transactions<'a> {
    pub(crate) fn new(client: &'a SumsubClient) -> Self {
        Self { client }
    }

    /// Submit transaction monitoring or Travel Rule data for an existing applicant.
    pub async fn submit(&self, applicant: &ApplicantId, data: &TransactionData) -> Result<Value> {
        let url = submission_url(self.client, applicant.path_segment()?);
        self.client.post(url, data).await
    }

    /// Submit transaction data and let Sumsub resolve or create the applicant.
    pub async fn submit_for_new_applicant(
        &self,
        data: &TransactionData,
        options: &NewApplicantOptions,
    ) -> Result<Value> {
        data.applicant.require_external_user_id()?;
        let mut url = submission_url(self.client, "-");
        if let Some(level_name) = &options.level_name {
            url.query_pairs_mut()
                .append_pair("levelName", level_name.as_str());
        }
        if let Some(access_token) = &options.access_token {
            url.query_pairs_mut()
                .append_pair("accessToken", access_token.as_str());
        }
        self.client.post(url, data).await
    }

    pub async fn import(
        &self,
        items: &[ImportTransaction],
        options: ImportOptions,
    ) -> Result<Option<Value>> {
        let mut url = self
            .client
            .url(["resources", "kyt", "misc", "txns", "import"]);
        url.query_pairs_mut()
            .append_pair("ignoreErrors", &options.ignore_errors.to_string())
            .append_pair("scoreSavedTxns", &options.score_saved_txns.to_string());
        self.client
            .post_ndjson(url, encode_import(items, options.score_saved_txns)?)
            .await
    }

    pub async fn add_note(
        &self,
        id: &TransactionId,
        note: &NoteText,
        tags: &[TransactionTag],
    ) -> Result<Option<Value>> {
        let payload = NoteRequest {
            txn_id: id,
            id: None,
            note: Some(note),
            tags: Some(tags),
        };
        self.client
            .mutate(Method::POST, self.notes_url(), &payload)
            .await
    }

    pub async fn notes(&self, id: &TransactionId) -> Result<Value> {
        self.client
            .get(transaction_url(self.client, id, &["notes"])?)
            .await
    }

    pub async fn edit_note(
        &self,
        id: &TransactionId,
        note_id: &NoteId,
        note: &NoteText,
        tags: &[TransactionTag],
    ) -> Result<Option<Value>> {
        let payload = NoteRequest {
            txn_id: id,
            id: Some(note_id),
            note: Some(note),
            tags: Some(tags),
        };
        self.client
            .mutate(Method::PATCH, self.notes_url(), &payload)
            .await
    }

    pub async fn remove_note(&self, id: &TransactionId, note_id: &NoteId) -> Result<Option<Value>> {
        let payload = NoteRequest {
            txn_id: id,
            id: Some(note_id),
            note: None,
            tags: None,
        };
        self.client
            .mutate(Method::DELETE, self.notes_url(), &payload)
            .await
    }

    pub async fn add_tags(
        &self,
        id: &TransactionId,
        tags: &[TransactionTag],
    ) -> Result<Option<Value>> {
        self.client
            .mutate(
                Method::POST,
                transaction_url(self.client, id, &["tags"])?,
                tags,
            )
            .await
    }

    /// List assigned tags. A response without a body means no tags are assigned.
    pub async fn tags(&self, id: &TransactionId) -> Result<Vec<AssignedTransactionTag>> {
        let tags = self
            .client
            .get_optional(transaction_url(self.client, id, &["tags"])?)
            .await?;
        Ok(tags.unwrap_or_default())
    }

    pub async fn remove_tags(
        &self,
        id: &TransactionId,
        tags: &[TransactionTag],
    ) -> Result<Option<Value>> {
        self.client
            .mutate(
                Method::DELETE,
                transaction_url(self.client, id, &["tags"])?,
                tags,
            )
            .await
    }

    pub async fn complete_review(
        &self,
        id: &TransactionId,
        answer: ReviewAnswer,
    ) -> Result<Option<Value>> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Review {
            review_answer: ReviewAnswer,
        }
        self.client
            .mutate(
                Method::POST,
                transaction_url(self.client, id, &["review", "status", "completed"])?,
                &Review {
                    review_answer: answer,
                },
            )
            .await
    }

    pub async fn change_properties(
        &self,
        id: &TransactionId,
        props: &TransactionProperties,
        unset_key: Option<&PropertyKey>,
    ) -> Result<Option<Value>> {
        let mut url = transaction_url(self.client, id, &["props"])?;
        if let Some(key) = unset_key {
            url.query_pairs_mut().append_pair("unsetKey", key.as_str());
        }
        self.client.mutate(Method::PATCH, url, props).await
    }

    pub async fn rescore(&self, id: &TransactionId) -> Result<Option<Value>> {
        self.client
            .post_empty(transaction_url(self.client, id, &["-", "score"])?)
            .await
    }

    pub async fn get(&self, id: &TransactionId) -> Result<Value> {
        self.client
            .get(transaction_url(self.client, id, &["one"])?)
            .await
    }

    pub async fn get_by_external_id(&self, id: &ExternalTransactionId) -> Result<Value> {
        const MATRIX_VALUE: &AsciiSet = &NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'.')
            .remove(b'_')
            .remove(b'~');
        let mut url = self.client.url(["resources", "kyt", "txns"]);
        // Keep the matrix syntax literal, but escape any delimiters in the caller's ID.
        url.set_path(&format!(
            "{}/-;data.txnId={}/one",
            url.path(),
            utf8_percent_encode(id.as_str(), MATRIX_VALUE)
        ));
        self.client.get(url).await
    }

    pub async fn find_finance(&self, limit: u32, order: &TransactionOrder) -> Result<Value> {
        let mut url = self
            .client
            .url(["resources", "kyt", "txns", "query", "-;data.type=finance"]);
        url.query_pairs_mut()
            .append_pair("limit", &limit.to_string())
            .append_pair("order", order.as_str());
        self.client.get(url).await
    }

    pub async fn currencies(&self, kind: CurrencyKind) -> Result<Value> {
        let mut url = self.client.url(["resources", "kyt", "currency"]);
        let kind = match kind {
            CurrencyKind::Crypto => "crypto",
            CurrencyKind::Fiat => "fiat",
        };
        url.query_pairs_mut().append_pair("type", kind);
        self.client.get(url).await
    }

    pub async fn add_payment_method(
        &self,
        applicant: &ApplicantId,
        method: &AddPaymentMethod,
    ) -> Result<Option<Value>> {
        let url = self.client.url([
            "resources",
            "applicants",
            applicant.path_segment()?,
            "payments",
        ]);
        self.client.mutate(Method::POST, url, method).await
    }

    fn notes_url(&self) -> Url {
        self.client.url(["resources", "kyt", "txns", "notes"])
    }
}

pub(crate) fn transaction_url(
    client: &SumsubClient,
    id: &TransactionId,
    suffix: &[&str],
) -> Result<Url> {
    let prefix = ["resources", "kyt", "txns", id.path_segment()?];
    Ok(client.url(prefix.into_iter().chain(suffix.iter().copied())))
}

fn submission_url(client: &SumsubClient, applicant: &str) -> Url {
    client.url([
        "resources",
        "applicants",
        applicant,
        "kyt",
        "txns",
        "-",
        "data",
    ])
}
