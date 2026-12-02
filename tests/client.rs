use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use serde_json::json;
use sha2::Sha256;
use subsum::{
    ApiError, AppToken, ApplicantId, CompanyInfo, CompanyName, CompanyRegistrationNumber,
    CountryCode, CreateAccessToken, CreateApplicant, DateOfBirth, ExternalUserId, FixedInfo,
    GivenName, LevelName, PlaceOfBirth, SecretKey, SourceKey, SumsubClient,
};
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockBuilder, MockServer, Request, ResponseTemplate};

#[path = "client/collection.rs"]
mod collection;

const SIGNING_TIMESTAMP: u64 = 1_700_000_000;

fn fixed_clock() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(SIGNING_TIMESTAMP)
}

fn assert_signed(req: &Request) -> bool {
    let Some(timestamp) = req
        .headers
        .get("X-App-Access-Ts")
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    if timestamp.parse::<u64>() != Ok(SIGNING_TIMESTAMP) {
        return false;
    }

    let mut target = req.url.path().to_owned();
    if let Some(query) = req.url.query() {
        target.push('?');
        target.push_str(query);
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(b"test-secret").unwrap();
    mac.update(format!("{timestamp}{}{target}", req.method).as_bytes());
    mac.update(&req.body);
    let expected = mac.finalize().into_bytes();
    req.headers.get("X-App-Access-Sig").is_some_and(|sig| {
        let bytes = sig.as_bytes();
        let (pairs, remainder) = bytes.as_chunks::<2>();
        remainder.is_empty()
            && pairs.len() == expected.len()
            && pairs.iter().zip(expected).all(|(pair, byte)| {
                std::str::from_utf8(pair)
                    .ok()
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    == Some(byte)
            })
    })
}

fn signed(verb: &str, route: &str) -> MockBuilder {
    Mock::given(method(verb))
        .and(path(route))
        .and(header("X-App-Token", "test-token"))
        .and(header("accept", "application/json"))
        .and(assert_signed)
}

fn client(server: &MockServer) -> SumsubClient {
    SumsubClient::builder()
        .credential(AppToken::new("test-token"), SecretKey::new("test-secret"))
        .base_url(server.uri())
        .clock(fixed_clock)
        .build()
        .unwrap()
}

#[tokio::test]
async fn creates_and_reads_an_applicant_and_updates_fixed_info() {
    let server = MockServer::start().await;
    signed("POST", "/resources/applicants")
        .and(query_param("levelName", "basic kyc/☃"))
        .and(header("content-type", "application/json"))
        .and(body_json(json!({
            "externalUserId": "demo", "sourceKey": "tenant-1",
            "fixedInfo": { "country": "GBR", "placeOfBirth": "London" }
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "a/1" })))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/resources/applicants/a%2F1/one")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "a/1", "externalUserId": "demo", "inspectionId": "inspection-1"
        })))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/resources/applicants/a%2F1/status")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "reviewStatus": "completed", "reviewResult": { "reviewAnswer": "GREEN" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    signed("PATCH", "/resources/applicants/a%2F1/fixedInfo")
        .and(body_json(
            json!({ "firstName": "Test", "dob": "1990-01-01" }),
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let applicants = client.applicants();
    let mut new = CreateApplicant::new(ExternalUserId::new("demo"));
    new.source_key = Some(SourceKey::new("tenant-1"));
    new.fixed_info = Some(FixedInfo {
        country: Some(CountryCode::new("GBR")),
        place_of_birth: Some(PlaceOfBirth::new("London")),
        ..FixedInfo::default()
    });
    let created = applicants
        .create(&LevelName::new("basic kyc/☃"), &new)
        .await
        .unwrap();
    let read = applicants.get(&created.id).await.unwrap();
    assert_eq!(
        read.external_user_id.as_ref().map(ExternalUserId::as_str),
        Some("demo")
    );
    assert_eq!(read.extra["inspectionId"], "inspection-1");
    let status = applicants.status(&created.id).await.unwrap();
    assert_eq!(status.review_status.as_str(), "completed");
    applicants
        .update_fixed_info(
            &created.id,
            &FixedInfo {
                first_name: Some(GivenName::new("Test")),
                dob: Some(DateOfBirth::new("1990-01-01")),
                ..FixedInfo::default()
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn creates_a_kyb_company_applicant() {
    let server = MockServer::start().await;
    signed("POST", "/resources/applicants")
        .and(query_param("levelName", "company-data-only"))
        .and(body_json(json!({
            "externalUserId": "company-1", "type": "company",
            "fixedInfo": {"companyInfo": {
                "companyName": "Test Company", "country": "GBR", "registrationNumber": "01234567",
                "incorporatedOn": "2015-01-01", "website": "example.test"
            }}
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(json!({ "id": "company-applicant-1" })),
        )
        .expect(1)
        .mount(&server)
        .await;
    let mut info = CompanyInfo::new(CompanyName::new("Test Company"), CountryCode::new("GBR"));
    info.registration_number = Some(CompanyRegistrationNumber::new("01234567"));
    info.incorporated_on = Some("2015-01-01".parse().unwrap());
    info.details.insert("website".into(), json!("example.test"));
    let user = ExternalUserId::new("company-1");
    let level = LevelName::new("company-data-only");
    let client = client(&server);
    let applicant = client
        .applicants()
        .create(&level, &CreateApplicant::company(&user, info))
        .await
        .unwrap();
    assert_eq!(applicant.id.as_str(), "company-applicant-1");
}

#[tokio::test]
async fn creates_an_sdk_access_token() {
    let server = MockServer::start().await;
    signed("POST", "/resources/accessTokens/sdk")
        .and(body_json(
            json!({ "userId": "demo", "levelName": "basic-kyc-level", "ttlInSecs": 600 }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "token": "test-sdk-token", "userId": "demo"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let user = ExternalUserId::new("demo");
    let level = LevelName::new("basic-kyc-level");
    let mut request = CreateAccessToken::new(&user, &level);
    assert!(matches!(request.user_id, std::borrow::Cow::Borrowed(_)));
    assert!(matches!(request.level_name, std::borrow::Cow::Borrowed(_)));
    request.ttl_in_secs = Some(600);
    let result = client(&server)
        .access_tokens()
        .create(&request)
        .await
        .unwrap();
    assert_eq!(result.token.as_str(), "test-sdk-token");
    assert_eq!(result.user_id.as_str(), "demo");
}

#[tokio::test]
async fn exposes_http_status_and_correlation_id_but_not_error_body() {
    let server = MockServer::start().await;
    signed("GET", "/resources/applicants/missing/one")
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "correlationId": "request-123", "description": "private information"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let Err(err) = client(&server)
        .applicants()
        .get(&ApplicantId::new("missing"))
        .await
    else {
        panic!("expected API error");
    };
    assert!(!format!("{err:?}").contains("private information"));
    assert!(
        matches!(err, ApiError::Http { status, correlation_id: Some(id) }
        if status.as_u16() == 404 && id.as_str() == "request-123")
    );
}

#[tokio::test]
async fn does_not_follow_redirects() {
    let server = MockServer::start().await;
    signed("GET", "/resources/applicants/demo/one")
        .respond_with(ResponseTemplate::new(307).insert_header("Location", "/redirect"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/redirect"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let result = client(&server)
        .applicants()
        .get(&ApplicantId::new("demo"))
        .await;
    assert!(matches!(result, Err(ApiError::Http { status, .. }) if status.as_u16() == 307));
}

#[test]
fn rejects_missing_credentials_and_insecure_remote_origins() {
    assert!(matches!(
        SumsubClient::builder().build(),
        Err(ApiError::MissingCredentials)
    ));
    for (token, secret) in [(" ", "valid"), ("valid", " ")] {
        let result = SumsubClient::builder()
            .credential(AppToken::new(token), SecretKey::new(secret))
            .build();
        assert!(matches!(result, Err(ApiError::MissingCredentials)));
    }
    assert!(matches!(
        SumsubClient::builder()
            .credential(AppToken::new("token\n"), SecretKey::new("secret"))
            .build(),
        Err(ApiError::InvalidAppToken)
    ));
    for origin in [
        "not a URL",
        "http://example.com",
        "https://example.com/path",
    ] {
        let result = SumsubClient::builder()
            .credential(AppToken::new("token"), SecretKey::new("secret"))
            .base_url(origin)
            .build();
        assert!(matches!(result, Err(ApiError::InvalidBaseUrl)));
    }
}

#[test]
fn allows_http_for_localhost_and_ipv6_loopback() {
    for origin in ["http://localhost:1234", "http://[::1]:1234"] {
        SumsubClient::builder()
            .credential(AppToken::new("token"), SecretKey::new("secret"))
            .base_url(origin)
            .build()
            .unwrap();
    }
}

#[tokio::test]
async fn rejects_applicant_ids_that_cannot_be_path_segments() {
    let server = MockServer::start().await;
    let client = client(&server);
    for id in ["", ".", ".."] {
        let result = client.applicants().get(&ApplicantId::new(id)).await;
        assert!(matches!(result, Err(ApiError::InvalidApplicantId)));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn returns_decode_error_without_retaining_response_body() {
    let server = MockServer::start().await;
    signed("GET", "/resources/applicants/demo/one")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": { "private": "info" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let result = client(&server)
        .applicants()
        .get(&ApplicantId::new("demo"))
        .await;
    assert!(matches!(result, Err(ApiError::Decode)));
}

#[tokio::test]
async fn times_out_and_strips_the_applicant_url_from_transport_errors() {
    let server = MockServer::start().await;
    let received = Arc::new(tokio::sync::Notify::new());
    let signal = Arc::clone(&received);
    signed("GET", "/resources/applicants/demo/one")
        .respond_with(move |_: &Request| {
            signal.notify_one();
            ResponseTemplate::new(200).set_delay(Duration::from_secs(60))
        })
        .expect(1)
        .mount(&server)
        .await;
    let deadline = Duration::from_secs(30);
    let client = SumsubClient::builder()
        .credential(AppToken::new("test-token"), SecretKey::new("test-secret"))
        .base_url(server.uri())
        .clock(fixed_clock)
        .timeout(deadline)
        .build()
        .unwrap();
    let mut request =
        tokio::spawn(async move { client.applicants().get(&ApplicantId::new("demo")).await });
    tokio::select! {
        () = received.notified() => {}
        _ = &mut request => panic!("request finished before reaching the mock"),
    }
    tokio::time::pause();
    tokio::time::advance(deadline).await;
    let result = request.await.unwrap();
    assert!(
        matches!(result, Err(ApiError::Transport(error)) if error.is_timeout() && error.url().is_none())
    );
}

#[tokio::test]
async fn bounds_error_body_reads() {
    let server = MockServer::start().await;
    signed("GET", "/resources/applicants/demo/one")
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "correlationId": "request-123", "description": "x".repeat(8192)
        })))
        .expect(1)
        .mount(&server)
        .await;
    let result = client(&server)
        .applicants()
        .get(&ApplicantId::new("demo"))
        .await;
    assert!(
        matches!(result, Err(ApiError::Http { status, correlation_id: None }) if status.as_u16() == 500)
    );
}
