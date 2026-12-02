use std::borrow::Cow;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use url::Url;

use crate::types::serialize_extension_fields;
use crate::{
    ApplicantId, CompanyName, CompanyRegistrationNumber, CountryCode, DateOfBirth, EmailAddress,
    ExternalUserId, FamilyName, GivenName, LevelName, PhoneNumber, PlaceOfBirth, Result,
    ReviewStatus, SourceKey, SumsubClient,
};

/// Applicant operations from the Sumsub App Token Auth collection.
pub struct Applicants<'a> {
    client: &'a SumsubClient,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateApplicant<'a> {
    pub external_user_id: Cow<'a, ExternalUserId>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<ApplicantKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<EmailAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<PhoneNumber>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed_info: Option<FixedInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_key: Option<SourceKey>,
}

impl<'a> CreateApplicant<'a> {
    /// Accepts a borrowed ID or an owned ID.
    pub fn new(external_user_id: impl Into<Cow<'a, ExternalUserId>>) -> Self {
        Self {
            external_user_id: external_user_id.into(),
            kind: None,
            email: None,
            phone: None,
            fixed_info: None,
            source_key: None,
        }
    }

    /// Build a company applicant request for Sumsub's KYB 2.0 flow.
    pub fn company(
        external_user_id: impl Into<Cow<'a, ExternalUserId>>,
        info: CompanyInfo,
    ) -> Self {
        Self {
            kind: Some(ApplicantKind::Company),
            fixed_info: Some(FixedInfo {
                company_info: Some(info),
                ..FixedInfo::default()
            }),
            ..Self::new(external_user_id)
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApplicantKind {
    Individual,
    Company,
}

/// Caller-provided applicant information. Unset fields are not sent.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixedInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<GivenName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<FamilyName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dob: Option<DateOfBirth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<CountryCode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place_of_birth: Option<PlaceOfBirth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub company_info: Option<CompanyInfo>,
}

/// Company identity information for a KYB applicant.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanyInfo {
    pub company_name: CompanyName,
    pub country: CountryCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registration_number: Option<CompanyRegistrationNumber>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incorporated_on: Option<NaiveDate>,
    /// Additional Sumsub fields for the configured level, such as `website` or `address`.
    #[serde(flatten, serialize_with = "serialize_company_details")]
    pub details: Map<String, Value>,
}

impl CompanyInfo {
    pub fn new(company_name: CompanyName, country: CountryCode) -> Self {
        Self {
            company_name,
            country,
            registration_number: None,
            incorporated_on: None,
            details: Map::new(),
        }
    }
}

fn serialize_company_details<S: Serializer>(
    details: &Map<String, Value>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serialize_extension_fields(
        details,
        &[
            "companyName",
            "country",
            "registrationNumber",
            "incorporatedOn",
        ],
        serializer,
    )
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Applicant {
    pub id: ApplicantId,
    pub external_user_id: Option<ExternalUserId>,
    pub email: Option<EmailAddress>,
    pub phone: Option<PhoneNumber>,
    /// The full fixed-info object returned by Sumsub, which can include PII.
    pub fixed_info: Option<Value>,
    /// Fields not modeled by the client, which can include PII.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicantStatus {
    pub review_status: ReviewStatus,
    pub level_name: Option<LevelName>,
    pub review_result: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl<'a> Applicants<'a> {
    pub(crate) fn new(client: &'a SumsubClient) -> Self {
        Self { client }
    }

    pub async fn create(
        &self,
        level_name: &LevelName,
        applicant: &CreateApplicant<'_>,
    ) -> Result<Applicant> {
        let mut url = self.client.url(["resources", "applicants"]);
        url.query_pairs_mut()
            .append_pair("levelName", level_name.as_str());
        self.client.post(url, applicant).await
    }

    pub async fn get(&self, applicant_id: &ApplicantId) -> Result<Applicant> {
        self.client.get(self.url(applicant_id, "one")?).await
    }

    pub async fn status(&self, applicant_id: &ApplicantId) -> Result<ApplicantStatus> {
        self.client.get(self.url(applicant_id, "status")?).await
    }

    /// Update fixed info. The response body, if present, is not used.
    pub async fn update_fixed_info(
        &self,
        applicant_id: &ApplicantId,
        info: &FixedInfo,
    ) -> Result<()> {
        self.client
            .patch(self.url(applicant_id, "fixedInfo")?, info)
            .await
    }

    fn url(&self, applicant_id: &ApplicantId, operation: &str) -> Result<Url> {
        Ok(self.client.url([
            "resources",
            "applicants",
            applicant_id.path_segment()?,
            operation,
        ]))
    }
}
