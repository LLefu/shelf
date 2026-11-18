//! Secrets (API keys, store tokens) live in Windows Credential Manager, never in the database.
//! They show up under "Windows Credentials" as `Shelf:<name>`.

use crate::error::Result;

#[cfg(windows)]
mod imp {
    use crate::error::{Error, Result};
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    /// Shelf writes UTF-8, but credentials entered via `cmdkey` or the Credential Manager UI are UTF-16.
    pub(super) fn decode_blob(bytes: &[u8]) -> String {
        let looks_utf16 = bytes.len() >= 2 && bytes.len() % 2 == 0 && bytes.iter().skip(1).step_by(2).all(|&b| b == 0);
        if looks_utf16 {
            let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&wide)
        } else {
            String::from_utf8_lossy(bytes).into_owned()
        }
    }

    fn target(name: &str) -> HSTRING {
        HSTRING::from(format!("Shelf:{name}"))
    }

    fn is_not_found(e: &windows::core::Error) -> bool {
        e.code() == ERROR_NOT_FOUND.to_hresult()
    }

    pub fn get(name: &str) -> Result<Option<String>> {
        unsafe {
            let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
            match CredReadW(&target(name), CRED_TYPE_GENERIC, None, &mut cred) {
                Ok(()) => {
                    let c = &*cred;
                    let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
                    let value = decode_blob(bytes);
                    CredFree(cred as *const _);
                    Ok(Some(value))
                }
                Err(e) if is_not_found(&e) => Ok(None),
                Err(e) => Err(Error(format!("Couldn't read from Credential Manager: {}", e.message()))),
            }
        }
    }

    pub fn set(name: &str, value: &str) -> Result<()> {
        let target = target(name);
        let mut user: Vec<u16> = "Shelf".encode_utf16().chain([0]).collect();
        let mut blob = value.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr() as *mut u16),
            UserName: PWSTR(user.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        unsafe { CredWriteW(&cred, 0) }
            .map_err(|e| Error(format!("Couldn't save to Credential Manager: {}", e.message())))
    }

    pub fn delete(name: &str) -> Result<()> {
        match unsafe { CredDeleteW(&target(name), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(e) if is_not_found(&e) => Ok(()),
            Err(e) => Err(Error(format!("Couldn't remove from Credential Manager: {}", e.message()))),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::error::Result;
    pub fn get(_: &str) -> Result<Option<String>> {
        Ok(None)
    }
    pub fn set(_: &str, _: &str) -> Result<()> {
        Err("Secure storage is only implemented on Windows".into())
    }
    pub fn delete(_: &str) -> Result<()> {
        Ok(())
    }
}

pub const STEAM_API_KEY: &str = "steam_api_key";
pub const SGDB_API_KEY: &str = "sgdb_api_key";
/// Steam sign-in (family library): short-lived access token, and the long-lived refresh token.
pub const STEAM_WEB_TOKEN: &str = "steam_web_token";
pub const STEAM_REFRESH_TOKEN: &str = "steam_refresh_token";

pub fn get(name: &str) -> Result<Option<String>> {
    imp::get(name)
}

pub fn set(name: &str, value: &str) -> Result<()> {
    imp::set(name, value)
}

pub fn delete(name: &str) -> Result<()> {
    imp::delete(name)
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn roundtrip() {
        let name = format!("test-{}", std::process::id());
        assert_eq!(super::get(&name).unwrap(), None);
        super::set(&name, "s3cret").unwrap();
        assert_eq!(super::get(&name).unwrap().as_deref(), Some("s3cret"));
        super::delete(&name).unwrap();
        assert_eq!(super::get(&name).unwrap(), None);
    }

    #[test]
    fn decodes_utf8_and_utf16() {
        assert_eq!(super::imp::decode_blob(b"abc123"), "abc123");
        let wide: Vec<u8> = "abc123".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        assert_eq!(super::imp::decode_blob(&wide), "abc123");
    }
}
