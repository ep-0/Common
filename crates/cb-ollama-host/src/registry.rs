//! Read-only registry access (Windows): the Ollama installer's `InstallLocation` (§7.1 "locate exe").
//!
//! The only module of this crate that uses `unsafe` (`RegGetValueW` calls with buffers we own).
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_QWORD, RRF_RT_REG_SZ, RegGetValueW,
};

/// The Inno Setup uninstall key of the Ollama installer.
const OLLAMA_UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{44E83376-CE68-45EB-8FC1-393500EB558C}_is1";

/// `InstallLocation` of the Ollama installer, from HKCU, then HKLM.
pub(crate) fn ollama_install_location() -> Option<PathBuf> {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| read_string(root, OLLAMA_UNINSTALL_KEY, "InstallLocation"))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// The graphics cards Windows knows.
const DISPLAY_ADAPTERS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

/// Memory of the best graphics card in bytes, as its driver wrote it down. `None` when no driver did.
#[must_use]
pub fn graphics_memory_bytes() -> Option<u64> {
    (0..32)
        .filter_map(|n| {
            let card = format!(r"{DISPLAY_ADAPTERS}\{n:04}");
            read_number(HKEY_LOCAL_MACHINE, &card, "HardwareInformation.qwMemorySize")
        })
        .max()
}

/// A 64-bit number, stored as one or as its bytes.
fn read_number(root: HKEY, subkey: &str, value: &str) -> Option<u64> {
    let (subkey, value) = (wide(subkey), wide(value));
    let mut number = 0_u64;
    let mut size = 8_u32;
    // SAFETY: both names are NUL-terminated UTF-16 buffers that outlive the call, and `number` has room for `size`
    // bytes.
    let rc = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_QWORD,
            ptr::null_mut(),
            (&raw mut number).cast(),
            &raw mut size,
        )
    };
    (rc == ERROR_SUCCESS).then_some(number)
}

/// A `REG_SZ` value (expandable strings come back expanded), or `None` if the key or value is missing or unreadable.
fn read_string(root: HKEY, subkey: &str, value: &str) -> Option<String> {
    let subkey = wide(subkey);
    let value = wide(value);
    let mut size: u32 = 0;
    // SAFETY: both names are NUL-terminated UTF-16 buffers that outlive the call; a null data pointer asks only for
    // the size, which is written to `size`.
    let rc = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut size,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    // The value can grow between the two calls; retry a few times.
    for _ in 0..4 {
        let mut buf: Vec<u16> = vec![0; (size as usize).div_ceil(2) + 1];
        let mut bytes = u32::try_from(buf.len() * 2).ok()?;
        // SAFETY: `buf` is writable for `bytes` bytes; the names are as above.
        let rc = unsafe {
            RegGetValueW(
                root,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if rc == ERROR_MORE_DATA {
            size = bytes;
            continue;
        }
        if rc != ERROR_SUCCESS {
            return None;
        }
        let units = (bytes as usize / 2).min(buf.len());
        let text = &buf[..units];
        let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
        return String::from_utf16(&text[..end]).ok();
    }
    None
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_well_known_value() {
        // Present on every Windows installation.
        let product = read_string(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentVersion",
        );
        assert!(product.is_some_and(|v| !v.is_empty()));
    }

    #[test]
    fn missing_keys_and_values_are_none() {
        assert_eq!(
            read_string(HKEY_CURRENT_USER, r"Software\Common\NoSuchKey", "x"),
            None
        );
        assert_eq!(
            read_string(
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                "NoSuchValue-Common"
            ),
            None
        );
        // Whatever the machine has installed, the lookup never panics.
        let _ = ollama_install_location();
    }
}
