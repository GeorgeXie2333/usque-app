use super::*;
use usque_core::chain_exit::ImportError;
use usque_core::group_routing::{Binding, Exit, Group};

mod updates;
const A: &[u8] = include_bytes!("../../../../usque-geo/data/services/openai.mrs");
const B: &[u8] = include_bytes!("../../../../usque-geo/data/services/netflix.mrs");

struct TestCipher;
impl ProfileCipher for TestCipher {
    fn seal(&self, id: Uuid, value: &[u8]) -> Result<Vec<u8>, ImportError> {
        let mut result = id.as_bytes().to_vec();
        result.extend(value.iter().rev());
        Ok(result)
    }
    fn open(&self, id: Uuid, value: &[u8]) -> Result<Zeroizing<Vec<u8>>, ImportError> {
        if !value.starts_with(id.as_bytes()) {
            return Err(ImportError::new(0, "source", "wrong_fixture"));
        }
        Ok(Zeroizing::new(value[16..].iter().rev().copied().collect()))
    }
}

#[tokio::test]
async fn uploads_are_scoped_to_their_ticket_offset_and_reset_epoch() {
    let lib = Library::default();
    let dir = tempfile::tempdir().unwrap();
    let id = Uuid::new_v4();
    let half = A.len() / 2;
    let message = |ticket: Uuid, offset: usize, last: bool, data: &[u8]| {
        json!({
            "op":"import","ticket":ticket,"offset":offset,"last":last,"chunk":STANDARD.encode(data)
        })
        .to_string()
    };
    let p = Profile::default();
    let owner = &lib;
    let root = dir.path();
    let profile = &p;
    let config = &usque_core::storage::ConfigStore::new(root.join("profiles-v2.json"));
    let send = |raw: String| async move { owner.command(&raw, profile, config, None, None).await };
    let first = message(id, 0, false, &A[..half]);
    let last = message(id, half, true, &A[half..]);
    assert_eq!(send(first.clone()).await.unwrap(), json!({"more":true}));
    assert!(
        send(message(Uuid::new_v4(), half, true, &A[half..]))
            .await
            .is_err()
    );
    let epoch = lib.epoch();
    lib.clear();
    assert!(send(last.clone()).await.is_err());
    assert!(
        lib.stage(
            RuleStore::new(dir.path()),
            Zeroizing::new(A.to_vec()),
            None,
            &epoch
        )
        .await
        .is_err()
    );
    assert!(!dir.path().join("routing-mrs").exists());
    send(first).await.unwrap();
    let receipt = send(last.clone()).await.unwrap();
    assert_eq!(receipt["kind"], "domain");
    assert_eq!(receipt["count"], 29);
    assert_eq!(
        receipt["source"]["digest"],
        usque_geo::catalog::fingerprint(A)
    );
    assert!(send(last).await.is_err());
    assert!(send(message(id, 0, true, b"not mrs")).await.is_err());
    assert!(send(message(id, 0, false, b"a")).await.is_ok());
    assert!(send(message(id, usize::MAX, true, b"b")).await.is_err());
}

#[tokio::test]
async fn subscriptions_never_fall_back_to_physical_network_or_expose_the_url_and_rollback_is_verified()
 {
    let lib = Library::default();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let store = RuleStore::new(root);
    let url = "https://example.org/service.mrs?auth=sensitive-marker";
    let key = store.store_source(url, &TestCipher).unwrap();
    let blob = std::fs::read(root.join("routing-mrs").join(format!("{key}.source"))).unwrap();
    assert!(!String::from_utf8_lossy(&blob).contains("sensitive-marker"));
    let group = Uuid::new_v4();
    let rule = Uuid::new_v4();
    let (digest, _, _) = store.stage(A, None).unwrap();
    let (previous, _, _) = store.stage(B, None).unwrap();
    let profile = Profile {
        group_routing: Some(Box::new(Plan {
            revision: 8,
            enabled: true,
            groups: vec![Group {
                id: group,
                name: "test".into(),
                primary: Exit::Home,
                enabled: true,
                require_udp: false,
                backups: vec![],
            }],
            domains: vec![Binding {
                id: rule,
                name: "service".into(),
                group,
                enabled: true,
                source: Source::Https {
                    geoip: None,
                    subscription_id: key,
                    digest: digest.clone(),
                    previous: Some(previous.clone()),
                    skipped: None,
                },
            }],
            ..Default::default()
        })),
        ..Default::default()
    };
    let send = |request: Value| {
        let lib = &lib;
        let profile = &profile;
        async move {
            let config = usque_core::storage::ConfigStore::new(root.join("profiles-v2.json"));
            lib.command(
                &request.to_string(),
                profile,
                &config,
                Some(&TestCipher),
                None,
            )
            .await
        }
    };
    for unsafe_url in [
        "http://rules.invalid/a",
        "https://127.0.0.1/a",
        "https://user:password@example.org/a",
    ] {
        assert_eq!(
            send(json!({"op":"subscribe","url":unsafe_url}))
                .await
                .unwrap_err(),
            "MRS_INVALID_URL"
        );
    }
    assert_eq!(
        send(json!({"op":"subscribe","url":url})).await.unwrap_err(),
        WAITING
    );
    assert_eq!(
        send(json!({"op":"subscribe","geoip":"PT"}))
            .await
            .unwrap_err(),
        WAITING
    );
    assert_eq!(
        send(json!({"op":"subscribe","geoip":"DE","url":url}))
            .await
            .unwrap_err(),
        INVALID
    );
    assert_eq!(
        send(json!({"op":"refresh","id":rule})).await.unwrap_err(),
        WAITING
    );
    let status = send(json!({"op":"status"})).await.unwrap();
    assert!(!status.to_string().contains("sensitive-marker"));
    assert!(
        !serde_json::to_string(&profile)
            .unwrap()
            .contains("sensitive-marker")
    );
    let undo = send(json!({"op":"rollback","id":rule})).await.unwrap();
    assert_eq!(undo["source"]["digest"], previous);
    assert_eq!(undo["source"]["skipped"], digest);
    assert_eq!(profile.active_groups().unwrap().revision, 8);
    std::fs::write(
        root.join("routing-mrs").join(format!("{previous}.mrs")),
        b"broken",
    )
    .unwrap();
    assert!(send(json!({"op":"rollback","id":rule})).await.is_err());
    assert!(store.verify(&digest, Kind::Domain).is_ok());
}
