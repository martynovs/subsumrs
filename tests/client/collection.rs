use serde_json::{json, Map, Value};
use subsum::{
    AccountIdentifier, AccountIdentifierHash, AddPaymentMethod, ApiError, ApplicantId, ChainCode,
    ChainTransactionId, CurrencyCode, CurrencyKind, ExternalTransactionId, ExternalUserId,
    FullName, ImportOptions, ImportReview, ImportReviewResult, ImportTransaction,
    InitTravelRuleSdk, LevelName, NewApplicantOptions, NoteId, NoteText, OwnershipStatus,
    Participant, ParticipantKind, PaymentAccount, PaymentMemo, PaymentMethodData, PaymentMethodId,
    PaymentMethodKind, PaymentMethodSubtype, PropertyKey, ReviewAnswer, SdkToken, SourceKey,
    TransactionData, TransactionId, TransactionKind, TransactionOrder, TransactionProperties,
    TransactionTag, TransferDirection, TravelRuleSdkTransaction, WalletAddress, WalletAddressHash,
    WalletIdentifier, WalletImportEntry, WalletOwner,
};
use wiremock::matchers::{body_bytes, body_json, header, query_param};
use wiremock::{MockServer, Request, ResponseTemplate};

use super::{client, signed};

async fn mock(
    server: &MockServer,
    verb: &str,
    route: &str,
    body: Option<Value>,
    query: &[(&str, &str)],
    status: u16,
) {
    let mut request = signed(verb, route);
    for (name, value) in query {
        request = request.and(query_param(*name, *value));
    }
    if let Some(body) = body {
        request = request
            .and(header("content-type", "application/json"))
            .and(body_json(body));
    } else {
        request = request.and(|request: &Request| request.body.is_empty());
    }
    let mut response = ResponseTemplate::new(status);
    if status != 204 {
        response = response.set_body_json(json!({"ok": true}));
    }
    request.respond_with(response).expect(1).mount(server).await;
}

fn data(id: &str, kind: TransactionKind) -> TransactionData {
    TransactionData::new(
        ExternalTransactionId::new(id),
        kind,
        Participant::new(ParticipantKind::Individual),
    )
}

#[tokio::test]
async fn submits_monitoring_and_travel_rule_data() {
    let server = MockServer::start().await;
    mock(
        &server,
        "POST",
        "/resources/applicants/a%2F1/kyt/txns/-/data",
        Some(json!({
            "txnId": "existing-1", "type": "finance", "applicant": {"type": "individual"},
            "txnDate": "2025-04-04 13:50:00+0100", "sourceKey": "tenant-1",
            "info": {"direction": "out", "amount": 10}
        })),
        &[],
        200,
    )
    .await;
    mock(&server, "POST", "/resources/applicants/-/kyt/txns/-/data", Some(json!({
        "txnId": "new-1", "type": "travelRule",
        "applicant": {"type": "company", "externalUserId": "customer-1", "fullName": "Test Company"}
    })), &[("levelName", "travel rule"), ("accessToken", "token+value")], 200).await;
    let client = client(&server);
    let txns = client.transactions();
    let mut finance = data("existing-1", TransactionKind::Finance);
    finance.txn_date = Some("2025-04-04 13:50:00+0100".parse().unwrap());
    finance.source_key = Some(SourceKey::new("tenant-1"));
    finance.info = Map::from_iter([
        ("direction".into(), json!("out")),
        ("amount".into(), json!(10)),
    ]);
    assert_eq!(
        txns.submit(&ApplicantId::new("a/1"), &finance)
            .await
            .unwrap(),
        json!({"ok": true})
    );
    let mut travel = data("new-1", TransactionKind::TravelRule);
    travel.applicant = Participant::new(ParticipantKind::Company);
    travel.applicant.external_user_id = Some(ExternalUserId::new("customer-1"));
    travel.applicant.full_name = Some(FullName::new("Test Company"));
    assert_eq!(
        txns.submit_for_new_applicant(
            &travel,
            &NewApplicantOptions {
                level_name: Some(LevelName::new("travel rule")),
                access_token: Some(SdkToken::new("token+value")),
            }
        )
        .await
        .unwrap(),
        json!({"ok": true})
    );

    signed("POST", "/resources/applicants/-/kyt/txns/-/data")
        .and(|request: &Request| request.url.query().is_none())
        .and(body_json(json!({
            "txnId": "new-2", "type": "finance",
            "applicant": {"type": "individual", "externalUserId": "customer-2"}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true})))
        .expect(1)
        .mount(&server)
        .await;
    let mut finance = data("new-2", TransactionKind::Finance);
    finance.applicant.external_user_id = Some(ExternalUserId::new("customer-2"));
    assert_eq!(
        txns.submit_for_new_applicant(&finance, &NewApplicantOptions::default())
            .await
            .unwrap(),
        json!({"ok": true})
    );
}

#[tokio::test]
async fn imports_two_transactions_as_exact_ndjson_bytes() {
    let server = MockServer::start().await;
    let bytes = concat!(
        r#"{"applicantId":"a-1","data":{"txnId":"txn-1","type":"finance","applicant":{"type":"individual"}},"review":{"reviewStatus":"completed","reviewResult":{"reviewAnswer":"RED"}},"tags":["test"]}"#,
        "\n",
        r#"{"data":{"txnId":"txn-2","type":"userPlatformEvent","applicant":{"type":"individual","externalUserId":"customer-2"}},"review":{"reviewStatus":"onHold"}}"#,
        "\n"
    );
    signed("POST", "/resources/kyt/misc/txns/import")
        .and(query_param("ignoreErrors", "true"))
        .and(query_param("scoreSavedTxns", "false"))
        .and(header("content-type", "application/x-ndjson"))
        .and(body_bytes(bytes))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"imported": 2})))
        .expect(1)
        .mount(&server)
        .await;
    let mut existing = data("txn-2", TransactionKind::UserPlatformEvent);
    existing.applicant.external_user_id = Some(ExternalUserId::new("customer-2"));
    let mut first = ImportTransaction::new(
        Some(ApplicantId::new("a-1")),
        data("txn-1", TransactionKind::Finance),
    );
    first.review = Some(ImportReview::Completed {
        review_result: ImportReviewResult {
            review_answer: ReviewAnswer::Red,
        },
    });
    first.tags = vec![TransactionTag::new("test")];
    let mut second = ImportTransaction::new(None, existing);
    second.review = Some(ImportReview::OnHold);
    let result = client(&server)
        .transactions()
        .import(
            &[first, second],
            ImportOptions {
                ignore_errors: true,
                score_saved_txns: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(result, Some(json!({"imported": 2})));
}

#[tokio::test]
async fn rejects_bulk_imports_that_would_drop_decisions_or_exceed_the_limit() {
    let server = MockServer::start().await;
    let client = client(&server);
    let txns = client.transactions();
    let mut row = ImportTransaction::new(
        Some(ApplicantId::new("a-1")),
        data("txn-1", TransactionKind::Finance),
    );
    row.review = Some(ImportReview::OnHold);
    let options = ImportOptions {
        ignore_errors: false,
        score_saved_txns: true,
    };
    let result = txns.import(std::slice::from_ref(&row), options).await;
    assert!(matches!(
        result,
        Err(ApiError::ImportReviewRequiresScoringDisabled)
    ));
    let result = txns.import(&vec![row; 1001], options).await;
    assert!(matches!(result, Err(ApiError::ImportBatchTooLarge)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn manages_notes_and_tags_with_signed_json_bodies() {
    let server = MockServer::start().await;
    let notes = "/resources/kyt/txns/notes";
    let tags = "/resources/kyt/txns/t-1/tags";
    mock(
        &server,
        "POST",
        notes,
        Some(json!({"txnId":"t-1","note":"check","tags":["test"]})),
        &[],
        200,
    )
    .await;
    mock(
        &server,
        "GET",
        "/resources/kyt/txns/t-1/notes",
        None,
        &[],
        200,
    )
    .await;
    mock(
        &server,
        "PATCH",
        notes,
        Some(json!({"txnId":"t-1","id":"n-1","note":"updated","tags":[]})),
        &[],
        204,
    )
    .await;
    mock(
        &server,
        "DELETE",
        notes,
        Some(json!({"txnId":"t-1","id":"n-1"})),
        &[],
        204,
    )
    .await;
    mock(&server, "POST", tags, Some(json!(["test"])), &[], 204).await;
    mock(&server, "DELETE", tags, Some(json!(["test"])), &[], 204).await;
    let client = client(&server);
    let txns = client.transactions();
    let id = TransactionId::new("t-1");
    let note_id = NoteId::new("n-1");
    let tags = [TransactionTag::new("test")];
    assert_eq!(
        txns.add_note(&id, &NoteText::new("check"), &tags)
            .await
            .unwrap(),
        Some(json!({"ok":true}))
    );
    assert_eq!(txns.notes(&id).await.unwrap(), json!({"ok":true}));
    assert_eq!(
        txns.edit_note(&id, &note_id, &NoteText::new("updated"), &[])
            .await
            .unwrap(),
        None
    );
    assert_eq!(txns.remove_note(&id, &note_id).await.unwrap(), None);
    assert_eq!(txns.add_tags(&id, &tags).await.unwrap(), None);
    assert_eq!(txns.remove_tags(&id, &tags).await.unwrap(), None);
}

#[tokio::test]
async fn reads_assigned_tags_and_accepts_empty_responses() {
    let server = MockServer::start().await;
    for (id, body) in [
        (
            "tagged",
            Some(json!([{"label":"test","type":"userDefined"}])),
        ),
        ("empty-array", Some(json!([]))),
        ("empty-body", None),
    ] {
        let mut response = ResponseTemplate::new(200);
        if let Some(body) = body {
            response = response.set_body_json(body);
        }
        signed("GET", &format!("/resources/kyt/txns/{id}/tags"))
            .respond_with(response)
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = client(&server);
    let txns = client.transactions();
    let tags = txns.tags(&TransactionId::new("tagged")).await.unwrap();
    let [tag] = tags.as_slice() else {
        panic!("expected exactly one assigned tag")
    };
    assert_eq!(tag.label.as_str(), "test");
    assert_eq!(tag.kind.as_str(), "userDefined");
    for id in ["empty-array", "empty-body"] {
        assert!(txns.tags(&TransactionId::new(id)).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn reviews_rescores_and_queries_transactions() {
    let server = MockServer::start().await;
    mock(
        &server,
        "POST",
        "/resources/kyt/txns/t-1/review/status/completed",
        Some(json!({"reviewAnswer":"GREEN"})),
        &[],
        204,
    )
    .await;
    mock(
        &server,
        "PATCH",
        "/resources/kyt/txns/t-1/props",
        Some(json!({"limit":"50"})),
        &[("unsetKey", "old/key")],
        204,
    )
    .await;
    mock(
        &server,
        "POST",
        "/resources/kyt/txns/t-1/-/score",
        None,
        &[],
        204,
    )
    .await;
    mock(
        &server,
        "GET",
        "/resources/kyt/txns/t-1/one",
        None,
        &[],
        200,
    )
    .await;
    mock(
        &server,
        "GET",
        "/resources/kyt/txns/-;data.txnId=id%2Fa%3Bb%3Dc%20d%2B%25/one",
        None,
        &[],
        200,
    )
    .await;
    mock(
        &server,
        "GET",
        "/resources/kyt/txns/query/-;data.type=finance",
        None,
        &[("limit", "10"), ("order", "-createdAt")],
        200,
    )
    .await;
    for kind in ["crypto", "fiat"] {
        mock(
            &server,
            "GET",
            "/resources/kyt/currency",
            None,
            &[("type", kind)],
            200,
        )
        .await;
    }
    let client = client(&server);
    let txns = client.transactions();
    let id = TransactionId::new("t-1");
    assert_eq!(
        txns.complete_review(&id, ReviewAnswer::Green)
            .await
            .unwrap(),
        None
    );
    let updates = TransactionProperties::from([(PropertyKey::new("limit"), json!("50"))]);
    assert_eq!(
        txns.change_properties(&id, &updates, Some(&PropertyKey::new("old/key")))
            .await
            .unwrap(),
        None
    );
    assert_eq!(txns.rescore(&id).await.unwrap(), None);
    assert_eq!(txns.get(&id).await.unwrap(), json!({"ok":true}));
    assert_eq!(
        txns.get_by_external_id(&ExternalTransactionId::new("id/a;b=c d+%"))
            .await
            .unwrap(),
        json!({"ok":true})
    );
    assert_eq!(
        txns.find_finance(10, &TransactionOrder::new("-createdAt"))
            .await
            .unwrap(),
        json!({"ok":true})
    );
    for kind in [CurrencyKind::Crypto, CurrencyKind::Fiat] {
        assert_eq!(txns.currencies(kind).await.unwrap(), json!({"ok":true}));
    }
}

#[tokio::test]
async fn adds_an_applicant_payment_method() {
    let server = MockServer::start().await;
    mock(
        &server,
        "POST",
        "/resources/applicants/a-1/payments",
        Some(json!({
            "data": {"type": "bankAccount", "accountIdentifier": "test-1"},
            "institutionInfo": {"code": "BIC"}, "externalId": "payment-1"
        })),
        &[],
        200,
    )
    .await;
    let result = client(&server)
        .transactions()
        .add_payment_method(
            &ApplicantId::new("a-1"),
            &AddPaymentMethod {
                data: PaymentMethodData::new(
                    PaymentMethodKind::new("bankAccount"),
                    PaymentAccount::Identifier {
                        account_identifier: AccountIdentifier::new("test-1"),
                    },
                ),
                institution_info: Map::from_iter([("code".into(), json!("BIC"))]),
                external_id: PaymentMethodId::new("payment-1"),
            },
        )
        .await
        .unwrap();
    assert_eq!(result, Some(json!({"ok":true})));
}

#[test]
fn serializes_cardholder_data_and_payment_subtypes() {
    let account = PaymentAccount::Identifier {
        account_identifier: AccountIdentifier::new("test-1"),
    };
    let mut card = PaymentMethodData::new(PaymentMethodKind::new("bankCard"), account.clone());
    card.full_name = Some(FullName::new("Test Applicant"));
    card.valid_until = Some("2030-12-01".parse().unwrap());
    assert_eq!(
        serde_json::to_value(card).unwrap(),
        json!({
            "type": "bankCard", "accountIdentifier": "test-1", "fullName": "Test Applicant", "validUntil": "2030-12-01"
        })
    );
    let mut wallet = PaymentMethodData::new(PaymentMethodKind::new("eWallet"), account);
    wallet.sub_type = Some(PaymentMethodSubtype::new("PayPal"));
    assert_eq!(
        serde_json::to_value(wallet).unwrap(),
        json!({
            "type": "eWallet", "accountIdentifier": "test-1", "subType": "PayPal"
        })
    );
}

#[tokio::test]
async fn adds_a_payment_method_without_exposing_the_raw_identifier() {
    let server = MockServer::start().await;
    mock(&server, "POST", "/resources/applicants/a-1/payments", Some(json!({
        "data": {"type": "cryptoWallet", "accountIdentifierHash": "test-hash", "cryptoChain": "XRP", "currencyCode": "USDT", "memo": "123"},
        "externalId": "payment-2"
    })), &[], 204).await;
    let mut data = PaymentMethodData::new(
        PaymentMethodKind::new("cryptoWallet"),
        PaymentAccount::Hash {
            account_identifier_hash: AccountIdentifierHash::new("test-hash"),
        },
    );
    data.crypto_chain = Some(ChainCode::new("XRP"));
    data.currency_code = Some(CurrencyCode::new("USDT"));
    data.memo = Some(PaymentMemo::new("123"));
    let result = client(&server)
        .transactions()
        .add_payment_method(
            &ApplicantId::new("a-1"),
            &AddPaymentMethod {
                data,
                institution_info: Map::new(),
                external_id: PaymentMethodId::new("payment-2"),
            },
        )
        .await
        .unwrap();
    assert_eq!(result, None);
}

#[tokio::test]
async fn initializes_travel_rule_sdk_for_both_transfer_directions() {
    const AMOUNT: &str = "0.123456789012345678";
    let amount: serde_json::Number = AMOUNT.parse().unwrap();
    let server = MockServer::start().await;
    let client = client(&server);
    for (direction, wire_direction, wire_hash) in [
        (
            TransferDirection::Out {
                payment_txn_id: None,
            },
            "out",
            None,
        ),
        (
            TransferDirection::In {
                payment_txn_id: ChainTransactionId::new("on-chain-1"),
            },
            "in",
            Some("on-chain-1"),
        ),
    ] {
        let mut txn_info = json!({
            "txnId": "txn-1", "applicantWalletAddress": "address-1", "counterpartyWalletAddress": "address-2",
            "amount": amount, "currencyCode": "ETH", "cryptoChain": "ETH", "direction": wire_direction
        });
        if let Some(hash) = wire_hash {
            txn_info["paymentTxnId"] = json!(hash);
        }
        let overrides_defaults = wire_direction == "out";
        let mut payload = json!({"userId": "customer-1", "txnInfo": txn_info});
        if overrides_defaults {
            payload["levelName"] = json!("travel-rule-sdk");
            payload["ttlInSecs"] = json!("1800");
        }
        signed("POST", "/resources/tr/sdk/init")
            .and(body_json(payload))
            .and(|r: &Request| std::str::from_utf8(&r.body).is_ok_and(|s| s.contains(AMOUNT)))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "token": "test-sdk-token", "link": "https://example.test/websdk/p/test", "ttlInSecs": 1800
            })))
            .expect(1)
            .mount(&server)
            .await;
        let result = client
            .travel_rule()
            .init_sdk(&InitTravelRuleSdk {
                user_id: ExternalUserId::new("customer-1"),
                level_name: overrides_defaults.then(|| LevelName::new("travel-rule-sdk")),
                ttl_in_secs: overrides_defaults.then_some(1800),
                txn_info: TravelRuleSdkTransaction {
                    txn_id: ExternalTransactionId::new("txn-1"),
                    applicant_wallet_address: WalletAddress::new("address-1"),
                    counterparty_wallet_address: WalletAddress::new("address-2"),
                    amount: amount.clone(),
                    currency_code: CurrencyCode::new("ETH"),
                    crypto_chain: ChainCode::new("ETH"),
                    direction,
                },
            })
            .await
            .unwrap();
        assert_eq!(result.token.as_str(), "test-sdk-token");
        assert_eq!(result.link.as_str(), "https://example.test/websdk/p/test");
        assert_eq!(result.ttl_in_secs, 1800);
    }
}

#[tokio::test]
async fn lists_vasps() {
    let server = MockServer::start().await;
    mock(
        &server,
        "GET",
        "/resources/vasps/-",
        None,
        &[("limit", "10"), ("offset", "2")],
        200,
    )
    .await;
    assert_eq!(
        client(&server).travel_rule().vasps(10, 2).await.unwrap(),
        json!({"ok":true})
    );
}

#[tokio::test]
async fn manages_travel_rule_ownership_and_chain_id() {
    let server = MockServer::start().await;
    mock(
        &server,
        "PATCH",
        "/resources/kyt/txns/t-1/data/info",
        Some(json!({"paymentTxnId":"chain-1"})),
        &[],
        204,
    )
    .await;
    mock(
        &server,
        "POST",
        "/resources/kyt/txns/t-1/ownership/confirmed",
        None,
        &[],
        204,
    )
    .await;
    for route in ["ownership/confirmed", "travelRuleOwnership"] {
        let path = format!("/resources/kyt/txns/t-1/{route}");
        for owner in [
            json!({"applicantId":"a-1"}),
            json!({
                "applicantParticipant":{"type":"individual","externalUserId":"customer-1","fullName":"Test Applicant"}
            }),
        ] {
            mock(&server, "POST", &path, Some(owner), &[], 204).await;
        }
    }
    let client = client(&server);
    let travel = client.travel_rule();
    let id = TransactionId::new("t-1");
    assert_eq!(
        travel
            .set_chain_transaction_id(&id, &ChainTransactionId::new("chain-1"))
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        travel
            .set_transaction_ownership(&id, &OwnershipStatus::new("confirmed"))
            .await
            .unwrap(),
        None
    );
    let mut participant = Participant::new(ParticipantKind::Individual);
    participant.external_user_id = Some(ExternalUserId::new("customer-1"));
    participant.full_name = Some(FullName::new("Test Applicant"));
    for owner in [
        WalletOwner::Known {
            applicant_id: ApplicantId::new("a-1"),
        },
        WalletOwner::Unknown {
            applicant_participant: participant,
        },
    ] {
        assert_eq!(
            travel.confirm_wallet_ownership(&id, &owner).await.unwrap(),
            None
        );
        assert_eq!(
            travel
                .confirm_wallet_ownership_legacy(&id, &owner)
                .await
                .unwrap(),
            None
        );
    }
}

#[tokio::test]
async fn imports_and_updates_wallet_addresses() {
    let server = MockServer::start().await;
    mock(
        &server,
        "POST",
        "/resources/kyt/walletAddress/import",
        Some(json!([
            {"walletAddress":"address-1", "asset":"ETH", "chain":"ETH"},
            {"walletAddressHash":"hash-1", "asset":"USDT", "chain":"ETH"}
        ])),
        &[],
        204,
    )
    .await;
    mock(
        &server,
        "PATCH",
        "/resources/kyt/txns/t-1/applicantWalletAddress",
        Some(json!({"walletAddress":"address-2"})),
        &[],
        204,
    )
    .await;
    let client = client(&server);
    let travel = client.travel_rule();
    let id = TransactionId::new("t-1");
    let entries = [
        WalletImportEntry {
            wallet: WalletIdentifier::Address {
                wallet_address: WalletAddress::new("address-1"),
            },
            asset: CurrencyCode::new("ETH"),
            chain: ChainCode::new("ETH"),
        },
        WalletImportEntry {
            wallet: WalletIdentifier::Hash {
                wallet_address_hash: WalletAddressHash::new("hash-1"),
            },
            asset: CurrencyCode::new("USDT"),
            chain: ChainCode::new("ETH"),
        },
    ];
    assert_eq!(
        travel.import_wallet_addresses(&entries).await.unwrap(),
        None
    );
    assert_eq!(
        travel
            .update_wallet_address(&id, &WalletAddress::new("address-2"))
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn rejects_missing_applicant_identifiers_and_reserved_keys_without_sending() {
    let server = MockServer::start().await;
    let client = client(&server);
    let txns = client.transactions();
    let transaction = data("txn-1", TransactionKind::Finance);
    let result = txns.submit(&ApplicantId::new("-"), &transaction).await;
    assert!(matches!(result, Err(ApiError::InvalidApplicantId)));

    let result = txns
        .submit_for_new_applicant(&transaction, &NewApplicantOptions::default())
        .await;
    assert!(matches!(
        result,
        Err(ApiError::MissingApplicantExternalUserId)
    ));
    let mut transaction = transaction;
    transaction.applicant.external_user_id = Some(ExternalUserId::new("  "));
    let result = txns
        .import(
            &[
                ImportTransaction::new(
                    Some(ApplicantId::new("a-1")),
                    data("valid", TransactionKind::Finance),
                ),
                ImportTransaction::new(None, transaction),
            ],
            ImportOptions {
                ignore_errors: true,
                score_saved_txns: false,
            },
        )
        .await;
    assert!(matches!(
        result,
        Err(ApiError::MissingApplicantExternalUserId)
    ));

    for key in ["type", "externalUserId", "fullName"] {
        let mut transaction = data("txn-1", TransactionKind::Finance);
        transaction
            .applicant
            .details
            .insert(key.into(), json!("unexpected"));
        let result = txns.submit(&ApplicantId::new("a-1"), &transaction).await;
        assert!(matches!(result, Err(ApiError::Encode)));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn rejects_invalid_wallet_owners_without_sending() {
    let server = MockServer::start().await;
    let client = client(&server);
    let travel = client.travel_rule();
    let id = TransactionId::new("t-1");
    let unknown = WalletOwner::Unknown {
        applicant_participant: Participant::new(ParticipantKind::Individual),
    };
    let result = travel.confirm_wallet_ownership(&id, &unknown).await;
    assert!(matches!(
        result,
        Err(ApiError::MissingWalletApplicantFullName)
    ));
    let invalid = WalletOwner::Known {
        applicant_id: ApplicantId::new("-"),
    };
    let result = travel.confirm_wallet_ownership_legacy(&id, &invalid).await;
    assert!(matches!(result, Err(ApiError::InvalidApplicantId)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn rejects_invalid_route_segments_without_a_request() {
    let server = MockServer::start().await;
    let client = client(&server);
    assert!(matches!(
        client.transactions().get(&TransactionId::new("..")).await,
        Err(ApiError::InvalidTransactionId)
    ));
    let result = client
        .travel_rule()
        .set_transaction_ownership(&TransactionId::new("t-1"), &OwnershipStatus::new("."))
        .await;
    assert!(matches!(result, Err(ApiError::InvalidOwnershipStatus)));
    assert!(server.received_requests().await.unwrap().is_empty());
}
