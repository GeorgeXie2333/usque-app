use super::*;

fn action() -> Request {
    Request {
        operation_id: Uuid::new_v4().to_string(),
        expected_token: Uuid::new_v4().to_string(),
        expected_revision: "fresh".into(),
        enabled: true,
        ..Default::default()
    }
}

#[test]
fn activation_and_revocation_have_independent_preconditions() {
    let mut r = action();
    assert!(valid_action(&r));
    r.enabled = false;
    assert!(!valid_action(&r));
    r.expected_revision.clear();
    assert!(valid_action(&r));
    r.reviewed_apps.push("unconfirmed".into());
    assert!(!valid_action(&r));
    for id in [
        String::new(),
        Uuid::nil().to_string(),
        Uuid::new_v4().simple().to_string(),
    ] {
        assert!(!valid_action(&Request {
            expected_token: id.clone(),
            ..action()
        }));
        assert!(!valid_action(&Request {
            operation_id: id,
            ..action()
        }));
    }
}

#[test]
fn an_inclusion_scope_must_be_complete_bounded_and_explicit() {
    let protected = r"C:\Program Files\Vendor\safe.exe".to_string();
    let direct = r"C:\Program Files\Vendor\bypass.exe".to_string();
    let settings = PerAppProxySettings {
        mode: PerAppMode::Include,
        included_apps: vec![protected.clone()],
        excluded_apps: vec![direct.clone(), protected.to_ascii_uppercase()],
    };
    for scope in [
        vec![],
        vec![protected.clone()],
        vec![direct.clone()],
        vec![protected.clone(), protected.to_ascii_uppercase()],
        vec![protected.clone(), r"C:\unreviewed.exe".into()],
        vec![protected.clone(), direct.clone(), direct.clone()],
    ] {
        assert!(ReviewedApps::select(settings.clone(), scope).is_err());
    }
    let selection =
        ReviewedApps::select(settings, vec![protected.clone(), direct.clone()]).unwrap();
    assert_eq!(selection.direct, [direct]);
    assert_eq!(selection.protected, [protected]);
}

#[test]
fn direct_exception_never_expands_from_a_dormant_list() {
    let settings = PerAppProxySettings {
        mode: PerAppMode::Exclude,
        included_apps: vec![r"C:\safe.exe".into()],
        excluded_apps: vec![r"C:\selected.exe".into()],
    };
    assert!(ReviewedApps::select(settings.clone(), vec![r"C:\extra.exe".into()]).is_err());
    let result = ReviewedApps::select(settings.clone(), vec![]).unwrap();
    assert_eq!(result.direct, [r"C:\selected.exe"]);
    assert!(result.protected.is_empty());
    let large = PerAppProxySettings {
        excluded_apps: (0..=MAX_IMAGES)
            .map(|n| format!(r"C:\app{n}.exe"))
            .collect(),
        ..settings
    };
    assert!(matches!(
        ReviewedApps::select(large, vec![]),
        Err(ControlServiceError::PerAppSession("PER_APP_SESSION_LIMIT"))
    ));
}

#[test]
fn session_requests_never_serialize_local_identity_or_tokens() {
    let value = "sensitive";
    let request = v1::ControlRequest {
        request_id: "r".into(),
        payload: Some(v1::control_request::Payload::SetPerAppRuntime(Request {
            enabled: true,
            expected_token: value.into(),
            expected_revision: value.into(),
            operation_id: value.into(),
            reviewed_apps: vec![value.into()],
        })),
    };
    assert!(!format!("{request:?}").contains(value));
    assert!(!serde_json::to_string(&request).unwrap().contains(value));
    let status = Status {
        token: value.into(),
        operation_id: value.into(),
        applied_revision: value.into(),
        ..Default::default()
    };
    assert!(!format!("{status:?}").contains(value));
    assert!(!serde_json::to_string(&status).unwrap().contains(value));
}
