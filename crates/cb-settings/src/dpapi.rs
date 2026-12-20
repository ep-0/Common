//! DPAPI wrappers for `secrets.bin` (owned by the `settings` unit; private).
//!
//! `CryptProtectData` / `CryptUnprotectData` for the current user (windows-sys `Win32_Security_Cryptography`). This is
//! one of the two modules of this crate allowed to use `unsafe` (with `#[allow(unsafe_code)]` on the module), the other
//! being `fsx` (`ReplaceFileW`, `MoveFileExW`). The output buffer is released with `LocalFree`; key values are never
//! logged.
//!
//! A fixed, app-specific entropy value is mixed in, so a blob is only readable by this app's code running as the same
//! Windows user (DPAPI's user scope is the real protection; the entropy keeps other programs that call
//! `CryptUnprotectData` blindly from reading it). Plaintext buffers are wiped (best effort) before they are released.

#![allow(unsafe_code)]

use std::{io, iter, ptr, slice};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

use crate::error::SettingsError;

/// Mixed into every blob; changing it makes existing `secrets.bin` files unreadable, so it keeps the product's first
/// name.
const ENTROPY: &[u8] = b"CommonBook/secrets.bin/v1";

/// Stored in the blob in clear text (not secret).
const DESCRIPTION: &str = concat!(cb_types::app_name!(), " API keys");

/// A byte buffer that is overwritten with zeros when dropped (best effort: the compiler is kept from eliding the
/// writes, but copies made elsewhere, e.g. by a serializer, are not covered).
#[derive(Default)]
pub(crate) struct Wiped(pub(crate) Vec<u8>);

impl Drop for Wiped {
    fn drop(&mut self) {
        // Zero the whole allocation, not only the initialized part.
        let capacity = self.0.capacity();
        self.0.clear();
        self.0.resize(capacity, 0);
        std::hint::black_box(&self.0);
    }
}

/// Encrypts `plain` for the current Windows user (no UI is ever shown).
pub(crate) fn protect(plain: &[u8]) -> Result<Vec<u8>, SettingsError> {
    let input = blob_of(plain)?;
    let entropy = blob_of(ENTROPY)?;
    let description: Vec<u16> = DESCRIPTION.encode_utf16().chain(iter::once(0)).collect();
    let mut out = LocalBlob::new(false);
    // SAFETY: `input` and `entropy` describe live slices of the stated lengths that the API only reads;
    // `description` is a NUL-terminated UTF-16 string that outlives the call; the reserved and prompt pointers may be
    // null; `out.blob` receives a LocalAlloc'd buffer that `LocalBlob` frees exactly once.
    let ok = unsafe {
        CryptProtectData(
            &input,
            description.as_ptr(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out.blob,
        )
    };
    if ok == 0 {
        return Err(SettingsError::Dpapi(format!(
            "CryptProtectData failed: {}",
            io::Error::last_os_error()
        )));
    }
    Ok(out.as_slice().to_vec())
}

/// Decrypts a blob made by [`protect`] for the same Windows user.
pub(crate) fn unprotect(cipher: &[u8]) -> Result<Wiped, SettingsError> {
    let input = blob_of(cipher)?;
    let entropy = blob_of(ENTROPY)?;
    let mut out = LocalBlob::new(true);
    // SAFETY: as in `protect`; the description out-pointer is null (not requested).
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out.blob,
        )
    };
    if ok == 0 {
        return Err(SettingsError::Dpapi(format!(
            "CryptUnprotectData failed: {}",
            io::Error::last_os_error()
        )));
    }
    Ok(Wiped(out.as_slice().to_vec()))
}

/// A read-only blob over `data` (the APIs never write through an input blob's pointer).
fn blob_of(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB, SettingsError> {
    let len = u32::try_from(data.len())
        .map_err(|_| SettingsError::Dpapi("data is too large for DPAPI".into()))?;
    Ok(CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: data.as_ptr().cast_mut(),
    })
}

/// An output blob allocated by DPAPI with LocalAlloc; freed (and, for plaintext, wiped first) on drop.
struct LocalBlob {
    blob: CRYPT_INTEGER_BLOB,
    wipe_on_drop: bool,
}

impl LocalBlob {
    fn new(wipe_on_drop: bool) -> Self {
        Self {
            blob: CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: ptr::null_mut(),
            },
            wipe_on_drop,
        }
    }

    fn as_slice(&self) -> &[u8] {
        if self.blob.pbData.is_null() || self.blob.cbData == 0 {
            return &[];
        }
        // SAFETY: DPAPI returned a buffer of exactly `cbData` bytes at `pbData`, owned by `self` until drop.
        unsafe { slice::from_raw_parts(self.blob.pbData, self.blob.cbData as usize) }
    }
}

impl Drop for LocalBlob {
    fn drop(&mut self) {
        if self.blob.pbData.is_null() {
            return;
        }
        if self.wipe_on_drop {
            // SAFETY: `pbData` points at `cbData` writable bytes owned by this blob.
            unsafe { ptr::write_bytes(self.blob.pbData, 0, self.blob.cbData as usize) };
        }
        // SAFETY: `pbData` was allocated by DPAPI with LocalAlloc and is freed exactly once, here. The return value
        // (non-null on failure) is ignored: there is nothing useful to do about a failed free.
        unsafe { LocalFree(self.blob.pbData.cast()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_for_the_current_user() {
        let secret = br#"{"v":1,"openalex_key":"oa-123"}"#;
        let cipher = protect(secret).expect("protect");
        assert!(!cipher.is_empty());
        assert!(
            !cipher.windows(6).any(|w| w == b"oa-123"),
            "the key must not appear in clear text"
        );
        let plain = unprotect(&cipher).expect("unprotect");
        assert_eq!(plain.0, secret);
        // Two encryptions of the same text differ (random salt), and both decrypt.
        let again = protect(secret).expect("protect");
        assert_ne!(cipher, again);
        assert_eq!(unprotect(&again).expect("unprotect").0, secret);
    }

    #[test]
    fn empty_input_round_trips() {
        let cipher = protect(b"").expect("protect");
        assert!(unprotect(&cipher).expect("unprotect").0.is_empty());
    }

    #[test]
    fn garbage_and_tampered_blobs_fail_cleanly() {
        let err = unprotect(b"not a dpapi blob").err().expect("garbage fails");
        assert!(matches!(err, SettingsError::Dpapi(_)), "{err:?}");
        let mut cipher = protect(b"secret").expect("protect");
        let last = cipher.len() - 1;
        cipher[last] ^= 0xFF;
        assert!(matches!(unprotect(&cipher), Err(SettingsError::Dpapi(_))));
    }
}
