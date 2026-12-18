//! Model keys in Windows Credential Manager: one generic credential per
//! variable, readable only by this Windows user. See [`crate::keys`].

use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW, CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::keys;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The saved key for `variable`, if any.
pub fn read(variable: &str) -> Option<String> {
    let target = wide(&keys::target(variable));
    let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: CredReadW allocates the credential; it is read once and
    // freed with CredFree before returning.
    unsafe {
        CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred).ok()?;
        let c = &*cred;
        let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let key = String::from_utf8(blob.to_vec()).ok();
        CredFree(cred as *const _);
        key
    }
}

/// Save `key` for `variable`, replacing an earlier one.
pub fn write(variable: &str, key: &str) -> Result<(), String> {
    let mut target = wide(&keys::target(variable));
    let mut user = wide("Freefall");
    let mut blob = key.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: every pointer in `cred` points into a buffer alive for the call.
    unsafe { CredWriteW(&cred, 0) }.map_err(|e| format!("cannot save the key in Credential Manager: {e}"))
}

/// Every saved key, put in this process's environment so the brain the app
/// starts reads them. Returns the variables set.
pub fn load_into_env() -> Vec<&'static str> {
    let mut set = Vec::new();
    for (_, variable, _) in keys::PROVIDERS {
        if let Some(key) = read(variable) {
            set_env(variable, &key);
            set.push(variable);
        }
    }
    set
}

pub fn set_env(variable: &str, key: &str) {
    // SAFETY: on Windows the environment block is guarded by the OS
    // (SetEnvironmentVariableW); only the UI thread writes it, and the brain
    // reads its own copy when it starts.
    unsafe { std::env::set_var(variable, key) }
}
