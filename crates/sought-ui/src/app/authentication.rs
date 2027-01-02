use sought_fs::auth::{ChallengeRequests, CredentialKey, CredentialStore};
use std::sync::Arc;

/// Application-scoped provider authentication state. The local elevation path
/// retains its own authorization boundary.
pub struct ProviderAuthentication {
    pub requests: ChallengeRequests,
    credentials: Arc<dyn CredentialStore>,
}

impl ProviderAuthentication {
    pub(super) fn new(credentials: Arc<dyn CredentialStore>) -> Self {
        Self {
            requests: ChallengeRequests::default(),
            credentials,
        }
    }

    pub fn credentials(&self) -> &dyn CredentialStore {
        self.credentials.as_ref()
    }

    pub fn forget(&mut self, key: &CredentialKey) {
        self.requests.forget(key);
        self.credentials.forget(key);
    }
}
