//! macOS code-signing requirement & Authorization Services policy constants and builders.
//!
//! Kept platform-independent so requirement formatting and input validation are covered
//! by unit tests on every OS (including Linux CI).

/// Default macOS application bundle identifier for `sought`.
pub const DEFAULT_APP_BUNDLE_ID: &str = "org.sought.app";

/// Default macOS XPC Mach service / privileged helper identifier.
pub const DEFAULT_HELPER_SERVICE_ID: &str = "org.sought.helper";

/// Dedicated Authorization Services right checked by the helper via `AuthorizationCopyRights`.
pub const AUTH_RIGHT_NAME: &str = "org.sought.helper.fs";

/// Exact byte length of macOS `AuthorizationExternalForm` (`kAuthorizationExternalFormLength`).
pub const AUTHORIZATION_EXTERNAL_FORM_LEN: usize = 32;

/// Compile-time configured macOS application bundle identifier.
pub fn app_bundle_id() -> &'static str {
    option_env!("SOUGHT_MACOS_APP_ID").unwrap_or(DEFAULT_APP_BUNDLE_ID)
}

/// Compile-time configured macOS privileged helper identifier / Mach service name.
pub fn helper_service_id() -> &'static str {
    option_env!("SOUGHT_MACOS_HELPER_ID").unwrap_or(DEFAULT_HELPER_SERVICE_ID)
}

/// Compile-time configured Apple Developer Team ID (`subject.OU`, 10 uppercase alphanumeric chars).
pub fn team_id() -> Option<&'static str> {
    option_env!("SOUGHT_MACOS_TEAM_ID").filter(|s| !s.is_empty())
}

/// Validate that a Team ID is a 10-character uppercase ASCII alphanumeric Apple Developer Team ID.
pub fn validate_team_id(team_id: &str) -> Result<(), String> {
    if team_id.len() != 10 || !team_id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
        return Err(format!(
            "Invalid macOS Team ID '{team_id}': expected 10 uppercase ASCII alphanumeric characters"
        ));
    }
    Ok(())
}

/// Validate that a bundle/service identifier contains only safe reverse-DNS characters.
pub fn validate_identifier(identifier: &str) -> Result<(), String> {
    if identifier.is_empty()
        || !identifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return Err(format!(
            "Invalid macOS code-signing identifier '{identifier}'"
        ));
    }
    Ok(())
}

/// Build an Apple Code Signing Requirement string that verifies:
/// - Apple-anchored Developer ID Application signing chain
/// - Exact application/helper bundle identifier (`identifier "<id>"`)
/// - Exact Apple Developer Team ID (`certificate leaf[subject.OU] = "<TEAM_ID>"`)
pub fn build_code_signing_requirement(identifier: &str, team_id: &str) -> Result<String, String> {
    validate_identifier(identifier)?;
    validate_team_id(team_id)?;
    Ok(format!(
        "anchor apple generic and identifier \"{identifier}\" \
         and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ \
         and certificate leaf[field.1.2.840.113635.100.6.13] /* exists */ \
         and certificate leaf[subject.OU] = \"{team_id}\""
    ))
}

/// Strictly decide whether a macOS XPC failure may fall back to the local debug-only helper.
///
/// - In release builds (`!debug_assertions`), **never** falls back.
/// - Even in debug builds, **never** falls back on user cancellation, authentication failure,
///   peer code-signing failure, or IPC failure — only when the XPC Mach service is genuinely
///   unconfigured/unavailable locally.
pub fn should_fallback_to_dev_osascript(err: &crate::ElevationError, is_debug: bool) -> bool {
    is_debug && matches!(err, crate::ElevationError::Unavailable(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ElevationError;

    #[test]
    fn requirement_verifies_both_identifier_and_team_id() {
        let app_req = build_code_signing_requirement("org.sought.app", "AB12CD34EF").unwrap();
        assert!(app_req.contains("anchor apple generic"));
        assert!(app_req.contains("identifier \"org.sought.app\""));
        assert!(app_req.contains("certificate leaf[subject.OU] = \"AB12CD34EF\""));

        let helper_req =
            build_code_signing_requirement("org.sought.helper", "AB12CD34EF").unwrap();
        assert!(helper_req.contains("identifier \"org.sought.helper\""));
        assert!(helper_req.contains("certificate leaf[subject.OU] = \"AB12CD34EF\""));
        assert_ne!(app_req, helper_req);
    }

    #[test]
    fn rejects_invalid_team_id_and_identifier() {
        assert!(build_code_signing_requirement("org.sought.app", "").is_err());
        assert!(build_code_signing_requirement("org.sought.app", "SHORT").is_err());
        assert!(build_code_signing_requirement("org.sought.app", "AB12CD34E\"").is_err());
        assert!(build_code_signing_requirement("org.sought.app\" or true", "AB12CD34EF").is_err());
        assert!(build_code_signing_requirement("", "AB12CD34EF").is_err());
    }

    #[test]
    fn macos_fallback_never_triggers_on_auth_cancel_ipc_or_release() {
        assert!(!should_fallback_to_dev_osascript(&ElevationError::Cancelled, true));
        assert!(!should_fallback_to_dev_osascript(
            &ElevationError::AuthFailed("code signature rejected".into()),
            true
        ));
        assert!(!should_fallback_to_dev_osascript(
            &ElevationError::IpcError("broken pipe".into()),
            true
        ));
        assert!(should_fallback_to_dev_osascript(
            &ElevationError::Unavailable("not configured".into()),
            true
        ));
        assert!(!should_fallback_to_dev_osascript(
            &ElevationError::Unavailable("not configured".into()),
            false
        ));
    }
}
