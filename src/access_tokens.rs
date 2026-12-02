use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::{ExternalUserId, LevelName, Result, SdkToken, SumsubClient};

/// Access token operations from the Sumsub App Token Auth collection.
pub struct AccessTokens<'a> {
    client: &'a SumsubClient,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccessToken<'a> {
    /// The external user ID (not the Sumsub applicant ID).
    pub user_id: Cow<'a, ExternalUserId>,
    pub level_name: Cow<'a, LevelName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl_in_secs: Option<u32>,
}

impl<'a> CreateAccessToken<'a> {
    /// Accepts borrowed or owned IDs and level names.
    pub fn new(
        user_id: impl Into<Cow<'a, ExternalUserId>>,
        level_name: impl Into<Cow<'a, LevelName>>,
    ) -> Self {
        Self {
            user_id: user_id.into(),
            level_name: level_name.into(),
            ttl_in_secs: None,
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessToken {
    pub token: SdkToken,
    pub user_id: ExternalUserId,
}

impl<'a> AccessTokens<'a> {
    pub(crate) fn new(client: &'a SumsubClient) -> Self {
        Self { client }
    }

    pub async fn create(&self, request: &CreateAccessToken<'_>) -> Result<AccessToken> {
        let url = self.client.url(["resources", "accessTokens", "sdk"]);
        self.client.post(url, request).await
    }
}
