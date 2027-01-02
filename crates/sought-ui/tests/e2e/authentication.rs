use crate::common::TestHarness;
use sought_fs::RequestIntent;
use sought_fs::auth::{
    AuthChallenge, ChallengeKind, ChallengeOwner, Credential, CredentialKey, CredentialLifetime,
    EndpointRole, RetrySafety,
};
use sought_fs::mounts::MountRegistry;
use sought_ui::app::{Message, Side};
use std::time::{Duration, Instant};

#[test]
fn closing_the_owner_tab_rejects_late_provider_authentication() {
    let mut h = TestHarness::new_with_fixture();
    h.update(Message::TabNew(Side::Left));
    let tab = h.app.active_panel().id;
    let mount = MountRegistry::new(h.fs.clone())
        .local("/".into())
        .mount
        .id();
    let owner = ChallengeOwner {
        request: 1,
        tab,
        mount,
        generation: 1,
        operation: None,
        item: None,
        action: "read".into(),
        role: EndpointRole::Source,
    };
    let key = CredentialKey {
        provider: "fixture".into(),
        account: "account".into(),
        purpose: "read".into(),
        scope: 5,
    };
    let now = Instant::now();
    let expires = now + Duration::from_secs(60);
    let prompt = h
        .app
        .authentication
        .requests
        .request(
            owner.clone(),
            AuthChallenge {
                kind: ChallengeKind::Password,
                key: key.clone(),
            },
            RequestIntent::Interactive,
            RetrySafety::ReadOnly,
            now,
            expires,
        )
        .unwrap();
    h.update(Message::TabClose(Side::Left, 1));
    assert_ne!(h.app.active_panel().id, tab);
    assert!(
        h.app
            .authentication
            .requests
            .complete(prompt, &owner, now)
            .is_none()
    );
    assert!(h.launcher.take_events().is_empty());

    h.app.authentication.credentials().remember(
        key.clone(),
        Credential::new(vec![42]),
        CredentialLifetime::Session,
        expires,
    );
    assert!(
        h.app
            .authentication
            .credentials()
            .acquire(&key, now)
            .is_some()
    );
    h.app.authentication.forget(&key);
    assert!(
        h.app
            .authentication
            .credentials()
            .acquire(&key, now)
            .is_none()
    );
}
