//! The secrets as generic credentials in Windows Credential Manager. A credential holds at most
//! 2560 bytes, so the JSON is spread over numbered credentials `io.fibe.worki/0`, `/1`, ….

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use windows_sys::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};

const PREFIX: &str = "io.fibe.worki";
const PART_BYTES: usize = 5 * 512;

fn target(part: usize) -> Vec<u16> {
    format!("{PREFIX}/{part}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect()
}

fn read_part(part: usize) -> Option<Vec<u8>> {
    let name = target(part);
    let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `name` is NUL-terminated; on success the credential is ours until `CredFree`.
    unsafe {
        if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) == 0 {
            return None;
        }
        let blob = std::slice::from_raw_parts(
            (*credential).CredentialBlob,
            (*credential).CredentialBlobSize as usize,
        )
        .to_vec();
        CredFree(credential.cast());
        Some(blob)
    }
}

fn write_part(part: usize, bytes: &[u8]) -> Result<()> {
    let mut name = target(part);
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: every pointer in `credential` outlives the call, which only reads them.
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        bail!(
            "could not save to Credential Manager: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}

fn delete_part(part: usize) -> bool {
    let name = target(part);
    // SAFETY: `name` is NUL-terminated.
    unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 }
}

pub fn exists() -> bool {
    read_part(0).is_some()
}

pub fn key_names() -> Option<Vec<String>> {
    None
}

pub fn read() -> Option<BTreeMap<String, String>> {
    let json: Vec<u8> = (0..).map_while(read_part).flatten().collect();
    serde_json::from_slice(&json).ok()
}

pub fn write(map: &BTreeMap<String, String>) -> Result<()> {
    let json = serde_json::to_vec(map)?;
    for (part, bytes) in json.chunks(PART_BYTES).enumerate() {
        write_part(part, bytes)?;
    }
    let mut stale = json.chunks(PART_BYTES).len();
    while delete_part(stale) {
        stale += 1;
    }
    Ok(())
}

pub fn check() -> Option<crate::Check> {
    None
}
