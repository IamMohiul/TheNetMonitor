//! Service settings (settings.json) and the encrypted SMTP password (smtp.bin).

use std::path::PathBuf;

use anyhow::{anyhow, Result};
use netmon_core::fsutil::{read_json_or_default, service_data_dir, write_json};
use netmon_core::model::ServiceSettings;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

fn settings_path() -> PathBuf {
    service_data_dir().join("settings.json")
}

fn secret_path() -> PathBuf {
    service_data_dir().join("smtp.bin")
}

pub fn load() -> ServiceSettings {
    let mut s: ServiceSettings = read_json_or_default(&settings_path());
    s.email.password_set = secret_path().exists();
    s
}

pub fn save(s: &ServiceSettings) -> Result<()> {
    let mut s = s.clone();
    s.plan.reset_day = s.plan.reset_day.clamp(1, 28);
    s.plan.warn_percent = s.plan.warn_percent.clamp(1, 100);
    write_json(&settings_path(), &s)?;
    Ok(())
}

/// Stores the SMTP password encrypted with Windows DPAPI for the service
/// account (LocalSystem), so only the service can read it back.
pub fn set_password(password: &str) -> Result<()> {
    if password.is_empty() {
        let _ = std::fs::remove_file(secret_path());
        return Ok(());
    }
    let data = password.as_bytes();
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            .map_err(|e| anyhow!("could not encrypt the password: {e}"))?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        netmon_core::fsutil::atomic_write(&secret_path(), &bytes)?;
    }
    Ok(())
}

pub fn password() -> Option<String> {
    let enc = std::fs::read(secret_path()).ok()?;
    let input = CRYPT_INTEGER_BLOB { cbData: enc.len() as u32, pbData: enc.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).ok()?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        String::from_utf8(bytes).ok()
    }
}
