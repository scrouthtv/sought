use super::{MountError, MountErrorKind, MountResult, NEXT_ID};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

struct GrantState {
    id: u64,
    expiry: Instant,
    revoked: AtomicBool,
}

/// The external authorizer owns this token. The registry does not authorize or elevate I/O.
/// Dropping or revoking it invalidates every scope referring to this grant.
pub struct MountGrant(Arc<GrantState>);

impl MountGrant {
    pub fn new(expiry: Instant) -> Self {
        Self(Arc::new(GrantState {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            expiry,
            revoked: AtomicBool::new(false),
        }))
    }

    pub fn revoke(&self) {
        self.0.revoked.store(true, Ordering::Release);
    }
}

impl Drop for MountGrant {
    fn drop(&mut self) {
        self.revoke();
    }
}

#[derive(Clone, Default)]
pub struct AccessScope {
    principal: String,
    grant: Option<(u64, Weak<GrantState>)>,
}

impl AccessScope {
    pub fn ordinary(principal: impl Into<String>) -> Self {
        Self {
            principal: principal.into(),
            grant: None,
        }
    }

    pub fn approved(principal: impl Into<String>, grant: &MountGrant) -> Self {
        Self {
            principal: principal.into(),
            grant: Some((grant.0.id, Arc::downgrade(&grant.0))),
        }
    }

    pub fn principal(&self) -> &str {
        &self.principal
    }

    pub fn is_approved(&self) -> bool {
        self.grant.is_some()
    }

    pub fn check(&self) -> MountResult<()> {
        if self.grant.as_ref().is_some_and(|(_, grant)| {
            grant.upgrade().is_none_or(|grant| {
                grant.revoked.load(Ordering::Acquire) || Instant::now() >= grant.expiry
            })
        }) {
            return Err(MountError::new(
                MountErrorKind::AccessExpired,
                "Mount grant expired",
            ));
        }
        Ok(())
    }

    pub(super) fn key(&self) -> ScopeKey {
        ScopeKey {
            principal: self.principal.clone(),
            grant: self.grant.as_ref().map(|(id, _)| *id),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct ScopeKey {
    principal: String,
    grant: Option<u64>,
}
