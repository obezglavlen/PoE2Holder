//! Secret storage for the POESESSID session cookie (port of `Services/KeychainStore.swift`).
//!
//! The secret is read only when a live search starts; writes and deletes happen in
//! Settings. The value is never logged or persisted in settings; an active live search
//! caches its own copy in memory and drops it on `clear()`.

use zeroize::Zeroizing;

/// Validates a trimmed POESESSID. Value-free `Invalid` on any rejected input.
pub(crate) fn validate_poesessid(value: &str) -> Result<(), SecretError> {
    let len = value.len();
    if len == 0 || len > 128 {
        return Err(SecretError::Invalid);
    }
    let body = value.trim_end_matches('=');
    if body.is_empty() || len - body.len() > 2 {
        return Err(SecretError::Invalid);
    }
    if body
        .bytes()
        .all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'-' | b'/')
        })
    {
        Ok(())
    } else {
        Err(SecretError::Invalid)
    }
}

/// Trim + validate; `None` means the value is empty and should delete the entry.
fn normalize_poesessid(value: &str) -> Result<Option<&str>, SecretError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    validate_poesessid(trimmed)?;
    Ok(Some(trimmed))
}

/// Service name shared with the Swift app.
pub const SERVICE: &str = "com.poe2holder.app";
/// Canonical account for the Path of Exile session cookie.
pub const POESESSID_ACCOUNT: &str = "poesessid";

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("platform error: {0}")]
    Platform(String),
    #[error("invalid value")]
    Invalid,
}

pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, SecretError>;
    /// Empty (or whitespace-only) value deletes the entry, like Swift `savePoesessid`.
    fn set(&self, account: &str, value: &str) -> Result<(), SecretError>;
    /// Not-found counts as success, like Swift `errSecItemNotFound -> errSecSuccess`.
    fn delete(&self, account: &str) -> Result<(), SecretError>;
}

/// Returns the platform secret store.
pub fn default_store() -> Box<dyn SecretStore> {
    #[cfg(target_os = "macos")]
    return Box::new(KeychainStore);
    #[cfg(target_os = "windows")]
    return Box::new(CredentialManagerStore);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return Box::new(UnsupportedStore);
}

// MARK: - macOS Keychain

#[cfg(target_os = "macos")]
#[derive(Debug, Default, Clone, Copy)]
pub struct KeychainStore;

#[cfg(target_os = "macos")]
impl SecretStore for KeychainStore {
    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, SecretError> {
        use security_framework::passwords::{generic_password, PasswordOptions};

        let mut options = PasswordOptions::new_generic_password(SERVICE, account);
        options.set_access_synchronized(Some(false));
        match generic_password(options) {
            Ok(bytes) => {
                if bytes.is_empty() {
                    return Ok(None);
                }
                match String::from_utf8(bytes) {
                    Ok(value) if !value.is_empty() => {
                        validate_poesessid(&value)?;
                        Ok(Some(Zeroizing::new(value)))
                    }
                    Ok(_) => Ok(None),
                    Err(_) => Err(SecretError::Invalid),
                }
            }
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(err) => Err(keychain_error("read", err)),
        }
    }

    fn set(&self, account: &str, value: &str) -> Result<(), SecretError> {
        use security_framework::passwords::{set_generic_password_options, PasswordOptions};

        let trimmed = match normalize_poesessid(value)? {
            Some(value) => value,
            None => return self.delete(account),
        };
        // No `kSecAttrAccessible`: the app is self-signed and unsandboxed, and setting it makes
        // legacy file-based keychain writes fail with errSecMissingEntitlement (-34018).
        // Pin to the local (non-synchronizable) keychain.
        let mut options = PasswordOptions::new_generic_password(SERVICE, account);
        options.set_access_synchronized(Some(false));
        match set_generic_password_options(trimmed.as_bytes(), options) {
            Ok(()) => Ok(()),
            Err(err) => {
                let error = keychain_error("save", err);
                crate::logger::log(&error.to_string());
                Err(error)
            }
        }
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        use security_framework::passwords::{delete_generic_password_options, PasswordOptions};

        let mut options = PasswordOptions::new_generic_password(SERVICE, account);
        options.set_access_synchronized(Some(false));
        match delete_generic_password_options(options) {
            Ok(()) => Ok(()),
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(err) => {
                let error = keychain_error("delete", err);
                crate::logger::log(&error.to_string());
                Err(error)
            }
        }
    }
}

#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

#[cfg(target_os = "macos")]
fn keychain_error(operation: &str, err: security_framework::base::Error) -> SecretError {
    SecretError::Platform(format!(
        "Keychain {operation} failed: status={} ({err})",
        err.code()
    ))
}

// MARK: - Windows Credential Manager

#[cfg(target_os = "windows")]
#[derive(Debug, Default, Clone, Copy)]
pub struct CredentialManagerStore;

#[cfg(target_os = "windows")]
impl SecretStore for CredentialManagerStore {
    fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>, SecretError> {
        use core::ffi::c_void;
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
        use windows_sys::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let target = wide(&target_name(account));
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(SecretError::Platform(format!(
                "Credential Manager read failed: error={code}"
            )));
        }
        if credential.is_null() {
            return Err(SecretError::Platform(
                "Credential Manager read returned a null credential".into(),
            ));
        }

        let decoded = unsafe {
            let size = (*credential).CredentialBlobSize as usize;
            let blob = (*credential).CredentialBlob;
            let result = if blob.is_null() || size == 0 {
                Ok(None)
            } else if size % 2 != 0 {
                Err(SecretError::Invalid)
            } else {
                let raw = std::slice::from_raw_parts(blob, size);
                let bytes = Zeroizing::new(raw.to_vec());
                let units: Zeroizing<Vec<u16>> = Zeroizing::new(
                    bytes
                        .chunks_exact(2)
                        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                        .collect(),
                );
                match String::from_utf16(units.as_slice()) {
                    Ok(value) if value.is_empty() => Ok(None),
                    Ok(value) => match validate_poesessid(&value) {
                        Ok(()) => Ok(Some(Zeroizing::new(value))),
                        Err(_) => Err(SecretError::Invalid),
                    },
                    Err(_) => Err(SecretError::Invalid),
                }
            };
            CredFree(credential as *const c_void);
            result
        };
        decoded
    }

    fn set(&self, account: &str, value: &str) -> Result<(), SecretError> {
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        let trimmed = match normalize_poesessid(value)? {
            Some(value) => Zeroizing::new(value.to_owned()),
            None => return self.delete(account),
        };

        let mut target = wide(&target_name(account));
        let mut user_name = wide(account);
        let blob: Zeroizing<Vec<u8>> = Zeroizing::new(
            trimmed
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect(),
        );
        // Credential Manager blob cap is 2560 bytes (CRED_MAX_CREDENTIAL_BLOB_SIZE).
        if blob.len() > 2560 {
            return Err(SecretError::Invalid);
        }
        let credential = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_ptr() as *mut u8,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user_name.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&credential, 0) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            let error = SecretError::Platform(format!(
                "Credential Manager save failed: error={code}"
            ));
            crate::logger::log(&error.to_string());
            return Err(error);
        }
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
        use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let target = wide(&target_name(account));
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_NOT_FOUND {
                return Ok(());
            }
            let error = SecretError::Platform(format!(
                "Credential Manager delete failed: error={code}"
            ));
            crate::logger::log(&error.to_string());
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn target_name(account: &str) -> String {
    format!("{SERVICE}/{account}")
}

/// NUL-terminated UTF-16 for Win32 `PCWSTR` / `PWSTR` arguments.
#[cfg(target_os = "windows")]
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

// MARK: - Other platforms

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedStore;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl SecretStore for UnsupportedStore {
    fn get(&self, _account: &str) -> Result<Option<Zeroizing<String>>, SecretError> {
        Err(SecretError::Platform(
            "secret storage is unsupported on this platform".into(),
        ))
    }

    fn set(&self, _account: &str, _value: &str) -> Result<(), SecretError> {
        Err(SecretError::Platform(
            "secret storage is unsupported on this platform".into(),
        ))
    }

    fn delete(&self, _account: &str) -> Result<(), SecretError> {
        Err(SecretError::Platform(
            "secret storage is unsupported on this platform".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validator_accepts_cookie_values() {
        for ok in [
            "abcdef0123456789",
            "abc.def-g_h~+/==",
            "abc=",
            "a",
            &"a".repeat(128),
        ] {
            assert!(validate_poesessid(ok).is_ok(), "expected ok: {ok:?}");
        }
    }

    #[test]
    fn validator_rejects_malformed_values() {
        let long = "a".repeat(129);
        for bad in [
            "",
            "   ",
            "a b",
            "abc\r\ndef",
            "abc;def",
            "abc,def",
            "abc\"def",
            "abc\0def",
            "abc☃",
            "abc===",
            "abc===def",
            long.as_str(),
        ] {
            assert!(
                matches!(validate_poesessid(bad), Err(SecretError::Invalid)),
                "expected invalid: {bad:?}"
            );
        }
    }

    #[test]
    fn blank_value_means_delete_valid_means_set() {
        assert!(matches!(normalize_poesessid("   "), Ok(None)));
        assert!(matches!(normalize_poesessid(""), Ok(None)));
        assert!(matches!(normalize_poesessid(" abc123 "), Ok(Some("abc123"))));
        assert!(matches!(
            normalize_poesessid("abc;def"),
            Err(SecretError::Invalid)
        ));
    }

    #[test]
    fn errors_never_contain_the_value() {
        let secret = "s3cr3t;value";
        let err = validate_poesessid(secret).unwrap_err();
        assert!(!err.to_string().contains(secret));
        assert!(!SecretError::Invalid.to_string().contains(secret));
        assert_eq!(SecretError::Invalid.to_string(), "invalid value");
    }
}
