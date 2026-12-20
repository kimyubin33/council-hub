#![allow(clippy::unwrap_used)]

use core_types::{DocumentStatus, ErrorCode, ErrorResponse, Money, RecordKind, Role, UserId};
use serde_json::{from_str, from_value, json, to_value};
use uuid::{Uuid, Variant};

#[test]
fn only_v7_ids_are_accepted_across_the_database_and_json_boundaries() {
    let id = UserId::generate();
    let uuid = Uuid::from(id);
    assert_eq!(uuid.get_version_num(), 7);
    assert_eq!(uuid.get_variant(), Variant::RFC4122);
    assert_ne!(id, UserId::generate());
    assert_eq!(UserId::try_from(uuid), Ok(id));
    let text = id.to_string();
    assert_eq!(text.parse(), Ok(id));
    assert_eq!(to_value(id).unwrap(), json!(text));
    assert_eq!(from_value::<UserId>(json!(text)).unwrap(), id);

    for invalid in [
        "invalid",
        "00000000-0000-0000-0000-000000000000",
        "019b36f0-7000-4000-8000-000000000008",
        "019b36f0-7000-7000-c000-000000000008",
    ] {
        assert!(invalid.parse::<UserId>().is_err());
        assert!(from_value::<UserId>(json!(invalid)).is_err());
    }
}

#[test]
fn membership_role_keys_are_unambiguous_and_keep_the_totp_policy() {
    for (key, role, required) in [
        ("PRESIDENT", Role::President, true),
        ("VICE_PRESIDENT", Role::VicePresident, true),
        ("TREASURER", Role::Treasurer, true),
        ("DEPT_LEAD", Role::DeptLead, false),
        ("AUDITOR", Role::Auditor, false),
        ("ADMIN", Role::Admin, false),
    ] {
        assert_eq!(to_value(role).unwrap(), json!(key));
        assert_eq!(from_value::<Role>(json!(key)).unwrap(), role);
        assert_eq!(role.requires_totp(), required);
    }
    assert!(from_value::<Role>(json!("UNKNOWN")).is_err());
    assert_eq!(to_value(RecordKind::Minutes).unwrap(), json!("minutes"));
    assert_eq!(
        to_value(DocumentStatus::InReview).unwrap(),
        json!("InReview")
    );
}

#[test]
fn budget_error_matches_plan_20_1_in_both_directions() {
    let response = ErrorResponse::from(ErrorCode::BudgetExceeded {
        remaining: Money::new(120_000).unwrap(),
        requested: Money::new(350_000).unwrap(),
    });
    let expected = json!({"error": {
        "code": "BUDGET_EXCEEDED",
        "message": "예산 잔액을 넘습니다.",
        "detail": {"remaining": 120000, "requested": 350000}
    }});
    assert_eq!(to_value(&response).unwrap(), expected);
    assert_eq!(
        from_value::<ErrorResponse>(expected.clone()).unwrap(),
        response
    );

    let mut bad = expected;
    bad["error"]["detail"]["requested"] = json!(-1);
    assert!(from_value::<ErrorResponse>(bad).is_err());
    assert!(
        from_str::<ErrorResponse>(r#"{"error":{"code":"BUDGET_EXCEEDED","message":""}}"#).is_err()
    );
}

#[test]
fn generic_api_errors_do_not_require_financial_details() {
    let response = ErrorResponse::from(ErrorCode::Forbidden);
    let value = to_value(&response).unwrap();
    assert_eq!(value["error"]["code"], "FORBIDDEN");
    assert!(value["error"].get("detail").is_none());
    assert_eq!(from_value::<ErrorResponse>(value).unwrap(), response);
}
