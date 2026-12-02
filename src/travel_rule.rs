use reqwest::Method;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Number, Value};

use crate::transactions::transaction_url;
use crate::{
    ApiError, ApplicantId, ChainCode, ChainTransactionId, CurrencyCode, ExternalTransactionId,
    ExternalUserId, LevelName, OwnershipStatus, Participant, Result, SdkLink, SdkToken,
    SumsubClient, TransactionId, WalletAddress, WalletAddressHash,
};

/// Travel Rule operations. Submit transactions through `SumsubClient::transactions()`
/// with `TransactionKind::TravelRule`.
pub struct TravelRule<'a> {
    client: &'a SumsubClient,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitTravelRuleSdk {
    pub user_id: ExternalUserId,
    pub txn_info: TravelRuleSdkTransaction,
    /// Omit to use Sumsub's default TTL.
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_ttl"
    )]
    pub ttl_in_secs: Option<u32>,
    /// Omit to let Sumsub configure the verification level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_name: Option<LevelName>,
}

#[expect(
    clippy::ref_option,
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde passes a field reference"
)]
fn serialize_ttl<S: Serializer>(
    seconds: &Option<u32>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    // The Travel Rule SDK expects a string, unlike the general SDK token endpoint.
    seconds
        .map(|seconds| seconds.to_string())
        .serialize(serializer)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TravelRuleSdkTransaction {
    pub txn_id: ExternalTransactionId,
    pub applicant_wallet_address: WalletAddress,
    pub counterparty_wallet_address: WalletAddress,
    pub amount: Number,
    pub currency_code: CurrencyCode,
    /// Use the chain code returned by Sumsub's available currencies endpoint.
    pub crypto_chain: ChainCode,
    #[serde(flatten)]
    pub direction: TransferDirection,
}

#[derive(Clone, Serialize)]
#[serde(
    tag = "direction",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum TransferDirection {
    /// Deposit: the chain transaction ID is required.
    In { payment_txn_id: ChainTransactionId },
    Out {
        #[serde(skip_serializing_if = "Option::is_none")]
        payment_txn_id: Option<ChainTransactionId>,
    },
}

/// Credentials for a Travel Rule SDK session. Do not log either the token or the link.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TravelRuleSdkSession {
    pub token: SdkToken,
    pub link: SdkLink,
    pub ttl_in_secs: u32,
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum WalletOwner {
    #[serde(rename_all = "camelCase")]
    Known { applicant_id: ApplicantId },
    #[serde(rename_all = "camelCase")]
    Unknown { applicant_participant: Participant },
}

impl WalletOwner {
    fn validate(&self) -> Result<()> {
        match self {
            Self::Known { applicant_id } => {
                applicant_id.path_segment()?;
            }
            Self::Unknown {
                applicant_participant,
            } => {
                applicant_participant
                    .full_name
                    .as_ref()
                    .filter(|name| !name.as_str().trim().is_empty())
                    .ok_or(ApiError::MissingWalletApplicantFullName)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
pub struct WalletImportEntry {
    #[serde(flatten)]
    pub wallet: WalletIdentifier,
    pub asset: CurrencyCode,
    pub chain: ChainCode,
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum WalletIdentifier {
    #[serde(rename_all = "camelCase")]
    Address { wallet_address: WalletAddress },
    #[serde(rename_all = "camelCase")]
    Hash {
        wallet_address_hash: WalletAddressHash,
    },
    #[serde(rename_all = "camelCase")]
    Both {
        wallet_address: WalletAddress,
        wallet_address_hash: WalletAddressHash,
    },
}

impl<'a> TravelRule<'a> {
    pub(crate) fn new(client: &'a SumsubClient) -> Self {
        Self { client }
    }

    pub async fn init_sdk(&self, request: &InitTravelRuleSdk) -> Result<TravelRuleSdkSession> {
        let url = self.client.url(["resources", "tr", "sdk", "init"]);
        self.client.post(url, request).await
    }

    pub async fn set_chain_transaction_id(
        &self,
        id: &TransactionId,
        chain_id: &ChainTransactionId,
    ) -> Result<Option<Value>> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ChainId<'a> {
            payment_txn_id: &'a ChainTransactionId,
        }
        self.client
            .mutate(
                Method::PATCH,
                transaction_url(self.client, id, &["data", "info"])?,
                &ChainId {
                    payment_txn_id: chain_id,
                },
            )
            .await
    }

    /// Send a status-only ownership action (for example, `unconfirmed` to reject).
    /// If Sumsub requires applicant data for confirmation on your account, use
    /// [`Self::confirm_wallet_ownership`].
    pub async fn set_transaction_ownership(
        &self,
        id: &TransactionId,
        status: &OwnershipStatus,
    ) -> Result<Option<Value>> {
        let url = transaction_url(self.client, id, &["ownership", status.path_segment()?])?;
        self.client.post_empty(url).await
    }

    /// Confirm ownership and link an existing or new applicant.
    pub async fn confirm_wallet_ownership(
        &self,
        id: &TransactionId,
        owner: &WalletOwner,
    ) -> Result<Option<Value>> {
        owner.validate()?;
        let url = transaction_url(self.client, id, &["ownership", "confirmed"])?;
        self.client.mutate(Method::POST, url, owner).await
    }

    /// Confirm ownership using the older endpoint from the Postman collection.
    pub async fn confirm_wallet_ownership_legacy(
        &self,
        id: &TransactionId,
        owner: &WalletOwner,
    ) -> Result<Option<Value>> {
        owner.validate()?;
        let url = transaction_url(self.client, id, &["travelRuleOwnership"])?;
        self.client.mutate(Method::POST, url, owner).await
    }

    /// Register deposit addresses your VASP controls. Do not register
    /// counterparty addresses: Sumsub will attribute them to your VASP.
    pub async fn import_wallet_addresses(
        &self,
        entries: &[WalletImportEntry],
    ) -> Result<Option<Value>> {
        let url = self
            .client
            .url(["resources", "kyt", "walletAddress", "import"]);
        self.client.mutate(Method::POST, url, entries).await
    }

    pub async fn update_wallet_address(
        &self,
        id: &TransactionId,
        address: &WalletAddress,
    ) -> Result<Option<Value>> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Update<'a> {
            wallet_address: &'a WalletAddress,
        }
        let url = transaction_url(self.client, id, &["applicantWalletAddress"])?;
        self.client
            .mutate(
                Method::PATCH,
                url,
                &Update {
                    wallet_address: address,
                },
            )
            .await
    }

    pub async fn vasps(&self, limit: u32, offset: u32) -> Result<Value> {
        let mut url = self.client.url(["resources", "vasps", "-"]);
        url.query_pairs_mut()
            .append_pair("limit", &limit.to_string())
            .append_pair("offset", &offset.to_string());
        self.client.get(url).await
    }
}
