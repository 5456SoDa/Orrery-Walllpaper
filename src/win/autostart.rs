//! Autostart registration in the per-user Run key.
//!
//! Windows launches every command stored in
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` when the user logs on.
//! Orrery registers itself there with `--minimized`, so it starts in the tray
//! instead of showing its window.

use std::path::Path;

use anyhow::{Context, bail};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::core::PCWSTR;

/// The Run key Windows reads at logon.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The value name Orrery registers under.
const VALUE_NAME: &str = "Orrery";

/// The command line that starts Orrery minimized to the tray.
pub fn autostart_command(exe: &Path) -> String {
    format!("\"{}\" --minimized", exe.display())
}

/// Whether Orrery is registered to start at logon.
pub fn is_autostart_enabled() -> anyhow::Result<bool> {
    Ok(read_run_command(RUN_KEY, VALUE_NAME)?.is_some())
}

/// Register or unregister Orrery for autostart at logon.
pub fn set_autostart(enabled: bool) -> anyhow::Result<()> {
    if enabled {
        let exe = std::env::current_exe().context("locating the Orrery executable")?;
        write_run_command(RUN_KEY, VALUE_NAME, &autostart_command(&exe))
    } else {
        delete_run_command(RUN_KEY, VALUE_NAME)
    }
}

/// Read a string value from `HKCU\<key_path>`, or `None` when it is absent.
pub fn read_run_command(key_path: &str, value_name: &str) -> anyhow::Result<Option<String>> {
    let path = wide(key_path);
    let name = wide(value_name);
    let Some(key) =
        open_key(&path, KEY_READ).with_context(|| format!(r"opening HKCU\{key_path}"))?
    else {
        return Ok(None);
    };

    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let result = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    result
        .ok()
        .with_context(|| format!(r"reading value {value_name} from HKCU\{key_path}"))?;
    if kind != REG_SZ {
        bail!(r"value {value_name} in HKCU\{key_path} is not a string");
    }

    // The value is UTF-16, two bytes per unit.
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    let result = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    result
        .ok()
        .with_context(|| format!(r"reading value {value_name} from HKCU\{key_path}"))?;

    let text = String::from_utf16_lossy(&buffer[..size as usize / 2]);
    Ok(Some(text.trim_end_matches('\0').to_owned()))
}

/// Write a string value under `HKCU\<key_path>`, creating the key if needed.
pub fn write_run_command(key_path: &str, value_name: &str, command: &str) -> anyhow::Result<()> {
    let path = wide(key_path);
    let name = wide(value_name);
    let mut raw_key = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut raw_key,
            None,
        )
    }
    .ok()
    .with_context(|| format!(r"creating HKCU\{key_path}"))?;
    let key = Key(raw_key);

    let data: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let bytes: Vec<u8> = data.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&bytes)) }
        .ok()
        .with_context(|| format!(r"writing value {value_name} to HKCU\{key_path}"))
}

/// Delete a string value under `HKCU\<key_path>`; a missing key or value is
/// not an error.
pub fn delete_run_command(key_path: &str, value_name: &str) -> anyhow::Result<()> {
    let path = wide(key_path);
    let name = wide(value_name);
    let Some(key) =
        open_key(&path, KEY_SET_VALUE).with_context(|| format!(r"opening HKCU\{key_path}"))?
    else {
        return Ok(());
    };

    let result = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    result
        .ok()
        .with_context(|| format!(r"deleting value {value_name} from HKCU\{key_path}"))
}

/// A registry key that is closed when it goes out of scope.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Open `HKCU\<path>`, returning `None` when the key does not exist.
fn open_key(path: &[u16], access: REG_SAM_FLAGS) -> anyhow::Result<Option<Key>> {
    let mut key = HKEY::default();
    let result = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            access,
            &mut key,
        )
    };
    if result == ERROR_FILE_NOT_FOUND || result == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    result.ok()?;
    Ok(Some(Key(key)))
}

/// A NUL-terminated UTF-16 copy of `text`.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_command_quotes_the_executable_path() {
        assert_eq!(
            autostart_command(Path::new(r"C:\Program Files\Orrery\orrery.exe")),
            r#""C:\Program Files\Orrery\orrery.exe" --minimized"#
        );
    }
}
