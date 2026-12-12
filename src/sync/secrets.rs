//! The GitHub sign-in and the sync passphrase live in the system's own
//! secret store (Windows Credential Manager), never in Snekkie's files.

pub const GITHUB: &str = "github";
pub const PASSPHRASE: &str = "sync-passphrase";

#[cfg(windows)]
fn target(name: &str) -> Vec<u16> {
    format!("Snekkie/{name}").encode_utf16().chain(Some(0)).collect()
}

#[cfg(windows)]
pub fn store(name: &str, secret: &str) -> Result<(), String> {
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredWriteW,
    };
    let mut target = target(name);
    let mut user: Vec<u16> = "Snekkie".encode_utf16().chain(Some(0)).collect();
    let mut blob = secret.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        CredentialBlobSize: u32::try_from(blob.len()).map_err(|_| "secret too large")?,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: user.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: every pointer refers to a live, NUL-terminated buffer for the call.
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(format!("Could not save to Windows Credential Manager: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(windows)]
pub fn load(name: &str) -> Result<Option<String>, String> {
    use windows_sys::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW};
    let target = target(name);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `target` is NUL-terminated; on success `found` is freed below.
    if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
        let error = std::io::Error::last_os_error();
        // ERROR_NOT_FOUND
        return if error.raw_os_error() == Some(1168) {
            Ok(None)
        } else {
            Err(format!("Could not read Windows Credential Manager: {error}"))
        };
    }
    // SAFETY: CredReadW succeeded, so `found` points at a credential whose
    // blob is `CredentialBlobSize` bytes long.
    let bytes = unsafe {
        let credential = &*found;
        let bytes = if credential.CredentialBlob.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize).to_vec()
        };
        CredFree(found.cast());
        bytes
    };
    String::from_utf8(bytes).map(Some).map_err(|_| "The saved sign-in is damaged. Sign in again.".into())
}

#[cfg(windows)]
pub fn delete(name: &str) -> Result<(), String> {
    use windows_sys::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
    let target = target(name);
    // SAFETY: `target` is NUL-terminated.
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(1168) {
            return Err(format!("Could not remove from Windows Credential Manager: {error}"));
        }
    }
    Ok(())
}

// shortcut: no secret store off Windows yet; add the Secret Service and Keychain before shipping sync there.
#[cfg(not(windows))]
const UNSUPPORTED: &str = "Sync sign-in is only available on Windows for now.";

#[cfg(not(windows))]
pub fn store(_name: &str, _secret: &str) -> Result<(), String> {
    Err(UNSUPPORTED.into())
}

#[cfg(not(windows))]
pub fn load(_name: &str) -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(not(windows))]
pub fn delete(_name: &str) -> Result<(), String> {
    Ok(())
}

pub fn supported() -> bool {
    cfg!(windows)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn secrets_round_trip_through_credential_manager() {
        let name = format!("test-{}", crate::sync::crypto::random_id());
        assert_eq!(load(&name).unwrap(), None);
        store(&name, "ghu_example").unwrap();
        assert_eq!(load(&name).unwrap().as_deref(), Some("ghu_example"));
        store(&name, "replaced").unwrap();
        assert_eq!(load(&name).unwrap().as_deref(), Some("replaced"));
        delete(&name).unwrap();
        assert_eq!(load(&name).unwrap(), None);
        delete(&name).unwrap();
    }
}
