use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{HeaderValue, ACCEPT, CONTENT_TYPE};
use reqwest::{Method, Response};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use url::{Host, Url};

use crate::{
    auth, AccessTokens, ApiError, AppToken, Applicants, CorrelationId, Result, SecretKey,
    Transactions, TravelRule,
};

struct Body {
    content_type: &'static str,
    bytes: Vec<u8>,
}

impl Body {
    fn json(payload: &(impl Serialize + ?Sized)) -> Result<Self> {
        Ok(Self {
            content_type: "application/json",
            bytes: serde_json::to_vec(payload).map_err(|_private| ApiError::Encode)?,
        })
    }
}

const BASE_URL: &str = "https://api.sumsub.com";

#[derive(Clone)]
pub struct SumsubClient {
    http: reqwest::Client,
    base_url: Url,
    credentials: Arc<Credentials>,
    now: fn() -> SystemTime,
}

struct Credentials {
    app_token: HeaderValue,
    signing_mac: auth::SigningMac,
}

pub struct SumsubClientBuilder {
    credentials: Option<(AppToken, SecretKey)>,
    base_url: String,
    timeout: Duration,
    now: fn() -> SystemTime,
}

impl SumsubClient {
    pub fn builder() -> SumsubClientBuilder {
        SumsubClientBuilder::default()
    }

    pub fn applicants(&self) -> Applicants<'_> {
        Applicants::new(self)
    }

    pub fn access_tokens(&self) -> AccessTokens<'_> {
        AccessTokens::new(self)
    }

    pub fn transactions(&self) -> Transactions<'_> {
        Transactions::new(self)
    }

    pub fn travel_rule(&self) -> TravelRule<'_> {
        TravelRule::new(self)
    }

    pub(crate) fn url(&self, segments: impl IntoIterator<Item = impl AsRef<str>>) -> Url {
        let mut url = self.base_url.clone();
        url.path_segments_mut()
            .expect("validated HTTP origin")
            .extend(segments);
        url
    }

    pub(crate) async fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        let response = self.send(Method::GET, url, None).await?;
        decode(response).await
    }

    pub(crate) async fn get_optional<T: DeserializeOwned>(&self, url: Url) -> Result<Option<T>> {
        optional_json(self.send(Method::GET, url, None).await?).await
    }

    pub(crate) async fn post<T: DeserializeOwned>(
        &self,
        url: Url,
        payload: &impl Serialize,
    ) -> Result<T> {
        let response = self
            .send(Method::POST, url, Some(Body::json(payload)?))
            .await?;
        decode(response).await
    }

    pub(crate) async fn patch(&self, url: Url, payload: &impl Serialize) -> Result<()> {
        self.send(Method::PATCH, url, Some(Body::json(payload)?))
            .await?;
        Ok(())
    }

    pub(crate) async fn mutate(
        &self,
        method: Method,
        url: Url,
        payload: &(impl Serialize + ?Sized),
    ) -> Result<Option<Value>> {
        optional_json(self.send(method, url, Some(Body::json(payload)?)).await?).await
    }

    pub(crate) async fn post_empty(&self, url: Url) -> Result<Option<Value>> {
        optional_json(self.send(Method::POST, url, None).await?).await
    }

    pub(crate) async fn post_ndjson(&self, url: Url, bytes: Vec<u8>) -> Result<Option<Value>> {
        let body = Body {
            content_type: "application/x-ndjson",
            bytes,
        };
        optional_json(self.send(Method::POST, url, Some(body)).await?).await
    }

    async fn send(&self, method: Method, url: Url, body: Option<Body>) -> Result<Response> {
        let timestamp = (self.now)()
            .duration_since(UNIX_EPOCH)
            .map_err(ApiError::Clock)?
            .as_secs()
            .to_string();
        let signature = auth::signature(
            self.credentials.signing_mac.clone(),
            &timestamp,
            &method,
            &url,
            body.as_ref().map_or(&[], |body| body.bytes.as_slice()),
        );
        let mut signature =
            HeaderValue::from_bytes(signature.as_bytes()).expect("hex is a valid header");
        signature.set_sensitive(true);
        let mut request = self
            .http
            .request(method, url)
            .header(ACCEPT, "application/json")
            .header("X-App-Token", self.credentials.app_token.clone())
            .header("X-App-Access-Ts", timestamp)
            .header("X-App-Access-Sig", signature);
        if let Some(body) = body {
            request = request
                .header(CONTENT_TYPE, body.content_type)
                .body(body.bytes);
        }

        let response = request.send().await.map_err(ApiError::transport)?;
        let status = response.status();
        if status.is_success() {
            Ok(response)
        } else {
            Err(ApiError::Http {
                status,
                correlation_id: correlation_id(response).await,
            })
        }
    }
}

async fn decode<T: DeserializeOwned>(response: Response) -> Result<T> {
    let bytes = response.bytes().await.map_err(ApiError::transport)?;
    // JSON errors may quote personal data or an SDK token.
    decode_json(&bytes)
}

async fn optional_json<T: DeserializeOwned>(response: Response) -> Result<Option<T>> {
    let bytes = response.bytes().await.map_err(ApiError::transport)?;
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    decode_json(&bytes).map(Some)
}

fn decode_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|_private| ApiError::Decode)
}

async fn correlation_id(mut response: Response) -> Option<CorrelationId> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ErrorBody {
        correlation_id: Option<CorrelationId>,
    }

    // Only keep the correlation ID, not arbitrary error text that can include applicant data.
    const MAX_ERROR_BODY: usize = 8 * 1024;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_ERROR_BODY - body.len() {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice::<ErrorBody>(&body)
        .ok()?
        .correlation_id
}

impl Default for SumsubClientBuilder {
    fn default() -> Self {
        Self {
            credentials: None,
            base_url: BASE_URL.into(),
            timeout: Duration::from_secs(30),
            // Production wall-clock provider for Sumsub's Unix-second request timestamps.
            now: SystemTime::now,
        }
    }
}

impl SumsubClientBuilder {
    /// Supply the app token and the literal secret key from Sumsub.
    pub fn credential(mut self, app_token: AppToken, secret_key: SecretKey) -> Self {
        self.credentials = Some((app_token, secret_key));
        self
    }

    /// Override the default origin, typically for local mock tests.
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Set the clock for signing timestamps. Defaults to the system wall clock.
    pub fn clock(mut self, now: fn() -> SystemTime) -> Self {
        self.now = now;
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn build(self) -> Result<SumsubClient> {
        let (token, secret_key) = self.credentials.ok_or(ApiError::MissingCredentials)?;
        if token.as_str().trim().is_empty() || secret_key.as_str().trim().is_empty() {
            return Err(ApiError::MissingCredentials);
        }

        let mut app_token =
            HeaderValue::from_str(token.as_str()).map_err(|_private| ApiError::InvalidAppToken)?;
        app_token.set_sensitive(true);
        let base_url = parse_origin(&self.base_url)?;
        let http = reqwest::Client::builder()
            .timeout(self.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never());
        let http = http.build().map_err(ApiError::transport)?;

        Ok(SumsubClient {
            http,
            base_url,
            now: self.now,
            credentials: Arc::new(Credentials {
                app_token,
                signing_mac: auth::signing_mac(&secret_key),
            }),
        })
    }
}

fn parse_origin(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_invalid_url| ApiError::InvalidBaseUrl)?;
    let loopback = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ApiError::InvalidBaseUrl);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ApplicantId;

    #[tokio::test]
    async fn rejects_pre_epoch_time_before_sending_a_request() {
        let client = SumsubClient::builder()
            .credential(AppToken::new("token"), SecretKey::new("secret"))
            .clock(|| UNIX_EPOCH - Duration::from_secs(1))
            .build()
            .unwrap();

        let result = client.applicants().get(&ApplicantId::new("demo")).await;
        assert!(matches!(result, Err(ApiError::Clock(_))));
    }
}
