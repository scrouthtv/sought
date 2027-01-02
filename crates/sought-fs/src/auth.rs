//! Provider challenges and session credentials. These values never participate in a saved locator.

use crate::RequestIntent;
use crate::mounts::MountId;
use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::Instant;

/// Opaque, nonsecret account and purpose identifiers. Scope is an ephemeral
/// identifier allocated by the application's access boundary.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialKey {
    pub provider: String,
    pub account: String,
    pub purpose: String,
    pub scope: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChallengeKind {
    Password,
    Token,
    InteractiveSignIn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthChallenge {
    pub key: CredentialKey,
    pub kind: ChallengeKind,
}

/// Opaque provider credential. Only the provider's authorized authentication step
/// should access the bytes.
pub struct Credential(Vec<u8>);

impl Credential {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Credential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Credential([redacted])")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialLifetime {
    OneShot,
    Session,
}

pub trait CredentialStore: Send + Sync {
    fn remember(
        &self,
        key: CredentialKey,
        credential: Credential,
        lifetime: CredentialLifetime,
        expires_at: Instant,
    );
    fn acquire(&self, key: &CredentialKey, now: Instant) -> Option<Credential>;
    fn forget(&self, key: &CredentialKey);
}

struct StoredCredential {
    secret: Credential,
    lifetime: CredentialLifetime,
    expires_at: Instant,
}

#[derive(Default)]
pub struct MemoryCredentialStore {
    entries: Mutex<HashMap<CredentialKey, StoredCredential>>,
}

impl CredentialStore for MemoryCredentialStore {
    fn remember(
        &self,
        key: CredentialKey,
        credential: Credential,
        lifetime: CredentialLifetime,
        expires_at: Instant,
    ) {
        self.entries.lock().unwrap().insert(
            key,
            StoredCredential {
                secret: credential,
                lifetime,
                expires_at,
            },
        );
    }

    fn acquire(&self, key: &CredentialKey, now: Instant) -> Option<Credential> {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|_, entry| entry.expires_at > now);
        match entries.get(key)?.lifetime {
            CredentialLifetime::OneShot => entries.remove(key).map(|entry| entry.secret),
            CredentialLifetime::Session => entries
                .get(key)
                .map(|entry| Credential(entry.secret.0.clone())),
        }
    }

    fn forget(&self, key: &CredentialKey) {
        self.entries.lock().unwrap().remove(key);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndpointRole {
    Source,
    Destination,
}

/// Bind a continuation to its exact owner. Each independently initiated request
/// supplies a fresh request ID, even when every other field is equal.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChallengeOwner {
    pub request: u64,
    pub tab: u64,
    pub mount: MountId,
    pub generation: u64,
    pub operation: Option<u64>,
    pub item: Option<u64>,
    pub action: String,
    pub role: EndpointRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetrySafety {
    ReadOnly,
    VerifiedUnpublished,
    UnknownPublication,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptId(u64);

struct PendingChallenge {
    challenge: AuthChallenge,
    prompt: PromptId,
    expires_at: Instant,
}

/// Tracks only ownership and lifetime. It never keeps credentials or starts I/O.
/// Callers still revalidate their specific operation immediately before retrying.
#[derive(Default)]
pub struct ChallengeRequests {
    next_prompt: u64,
    outstanding: HashMap<ChallengeOwner, PendingChallenge>,
}

impl ChallengeRequests {
    pub fn request(
        &mut self,
        owner: ChallengeOwner,
        challenge: AuthChallenge,
        intent: RequestIntent,
        safety: RetrySafety,
        now: Instant,
        expires_at: Instant,
    ) -> Option<PromptId> {
        self.outstanding
            .retain(|_, pending| pending.expires_at > now);
        if !matches!(intent, RequestIntent::Interactive | RequestIntent::Transfer)
            || safety == RetrySafety::UnknownPublication
            || expires_at <= now
        {
            return None;
        }
        let prompt = self
            .outstanding
            .values()
            .find(|pending| pending.challenge == challenge)
            .map(|pending| pending.prompt)
            .unwrap_or_else(|| {
                self.next_prompt += 1;
                PromptId(self.next_prompt)
            });
        self.outstanding.insert(
            owner,
            PendingChallenge {
                challenge,
                prompt,
                expires_at,
            },
        );
        Some(prompt)
    }

    /// Consume one owner's matching continuation. A completion for another owner,
    /// another prompt, or an expired request has no effect on a current request.
    pub fn complete(
        &mut self,
        prompt: PromptId,
        owner: &ChallengeOwner,
        now: Instant,
    ) -> Option<AuthChallenge> {
        let pending = self.outstanding.get(owner)?;
        if pending.prompt != prompt {
            return None;
        }
        self.outstanding
            .remove(owner)
            .filter(|pending| pending.expires_at > now)
            .map(|pending| pending.challenge)
    }

    pub fn cancel(&mut self, owner: &ChallengeOwner) {
        self.outstanding.remove(owner);
    }

    pub fn cancel_tab(&mut self, tab: u64) {
        self.outstanding.retain(|owner, _| owner.tab != tab);
    }

    pub fn cancel_operation(&mut self, operation: u64) {
        self.outstanding
            .retain(|owner, _| owner.operation != Some(operation));
    }

    pub fn forget(&mut self, key: &CredentialKey) {
        self.outstanding
            .retain(|_, pending| &pending.challenge.key != key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mounts::{MountError, MountErrorKind, MountRegistry};
    use crate::{LookupError, LookupErrorKind, MockFs};
    use std::{sync::Arc, time::Duration};

    fn challenge(scope: u64) -> AuthChallenge {
        AuthChallenge {
            key: CredentialKey {
                provider: "fixture".into(),
                account: "account".into(),
                purpose: "inspect".into(),
                scope,
            },
            kind: ChallengeKind::Password,
        }
    }

    fn owner(request: u64, tab: u64) -> ChallengeOwner {
        let mount = MountRegistry::new(Arc::new(MockFs::new(false)))
            .local("/".into())
            .mount
            .id();
        ChallengeOwner {
            request,
            tab,
            mount,
            generation: 1,
            operation: Some(5),
            item: Some(9),
            action: "read".into(),
            role: EndpointRole::Source,
        }
    }

    #[test]
    fn concurrent_prompts_share_only_matching_scopes_and_late_approval_cannot_resume() {
        let now = Instant::now();
        let expiry = now + Duration::from_secs(5);
        let mut requests = ChallengeRequests::default();
        let old = owner(1, 1);
        let live = owner(2, 2);
        let other_scope = owner(3, 3);
        let mut request = |owner: ChallengeOwner, scope| {
            requests
                .request(
                    owner,
                    challenge(scope),
                    RequestIntent::Interactive,
                    RetrySafety::ReadOnly,
                    now,
                    expiry,
                )
                .unwrap()
        };
        let prompt = request(old.clone(), 1);
        assert_eq!(request(live.clone(), 1), prompt);
        let isolated = request(other_scope.clone(), 2);
        assert_ne!(isolated, prompt);
        requests.cancel_tab(old.tab);
        assert!(requests.complete(prompt, &old, now).is_none());
        assert!(requests.complete(prompt, &other_scope, now).is_none());
        assert_eq!(requests.complete(prompt, &live, now), Some(challenge(1)));
        assert!(requests.complete(prompt, &live, now).is_none());
        assert!(requests.complete(isolated, &other_scope, expiry).is_none());
    }

    #[test]
    fn speculative_requests_and_uncertain_writes_cannot_prompt() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(5);
        let mut requests = ChallengeRequests::default();
        for intent in [RequestIntent::Hover, RequestIntent::Background] {
            assert!(
                requests
                    .request(
                        owner(1, 4),
                        challenge(1),
                        intent,
                        RetrySafety::ReadOnly,
                        now,
                        deadline
                    )
                    .is_none()
            );
        }
        assert!(
            requests
                .request(
                    owner(2, 4),
                    challenge(1),
                    RequestIntent::Transfer,
                    RetrySafety::UnknownPublication,
                    now,
                    deadline
                )
                .is_none()
        );
    }

    #[test]
    fn credentials_are_scoped_consumed_once_or_forgotten_and_debug_is_redacted() {
        let store = MemoryCredentialStore::default();
        let key = challenge(1).key;
        let now = Instant::now();
        let expires = now + Duration::from_secs(5);
        let credential = Credential::new(b"private credential".to_vec());
        assert_eq!(format!("{credential:?}"), "Credential([redacted])");
        store.remember(
            key.clone(),
            credential,
            CredentialLifetime::OneShot,
            expires,
        );
        assert!(store.acquire(&challenge(2).key, now).is_none());
        assert_eq!(
            store.acquire(&key, now).unwrap().expose(),
            b"private credential"
        );
        assert!(store.acquire(&key, now).is_none());
        store.remember(
            key.clone(),
            Credential::new(vec![1]),
            CredentialLifetime::Session,
            expires,
        );
        assert!(store.acquire(&key, expires).is_none());
        store.remember(
            key.clone(),
            Credential::new(vec![2]),
            CredentialLifetime::Session,
            expires,
        );
        store.forget(&key);
        assert!(store.acquire(&key, now).is_none());
    }

    #[test]
    fn provider_challenge_remains_distinct_from_local_denial_across_mount_errors() {
        let error = MountError::from(LookupError::authentication(challenge(1)));
        assert_eq!(
            error.kind,
            MountErrorKind::Lookup(LookupErrorKind::AuthenticationRequired)
        );
        assert_eq!(error.challenge.as_deref(), Some(&challenge(1)));
        assert_eq!(error.to_string(), "Provider authentication required");
        let denied = MountError::from(LookupError::new(
            LookupErrorKind::PermissionDenied,
            "denied",
        ));
        assert!(denied.challenge.is_none());
    }
}
