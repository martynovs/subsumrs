use std::fmt::Write as _;

use hmac::{Hmac, KeyInit, Mac};
use reqwest::Method;
use sha2::Sha256;
use url::Url;

use crate::SecretKey;

pub(crate) type SigningMac = Hmac<Sha256>;

pub(crate) fn signing_mac(secret: &SecretKey) -> SigningMac {
    SigningMac::new_from_slice(secret.as_str().as_bytes()).expect("HMAC accepts any key length")
}

/// Sign the serialized path and query and the exact bytes that will be sent.
pub(crate) fn signature(
    mut mac: SigningMac,
    timestamp: &str,
    method: &Method,
    url: &Url,
    body: &[u8],
) -> String {
    mac.update(timestamp.as_bytes());
    mac.update(method.as_str().as_bytes());
    mac.update(url.path().as_bytes());
    if let Some(query) = url.query() {
        mac.update(b"?");
        mac.update(query.as_bytes());
    }
    mac.update(body);

    let mut hex = String::with_capacity(64);
    for byte in mac.finalize().into_bytes() {
        write!(hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_encoded_target_and_exact_body() {
        let url = Url::parse(
            "https://api.sumsub.com/resources/applicants?levelName=basic+kyc%2F%E2%98%83",
        )
        .unwrap();
        assert_eq!(
            signature(
                signing_mac(&SecretKey::new("test-secret")),
                "1700000000",
                &Method::POST,
                &url,
                br#"{"externalUserId":"demo"}"#,
            ),
            "764ec4adfdbaf9d39bb3bc870eefeef9c96f3ab601330d7ca6d67c70a395b454"
        );
    }
}
