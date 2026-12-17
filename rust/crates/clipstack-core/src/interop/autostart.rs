//! Per-user "run at sign-in" entry, so no admin rights and no scheduled task are involved.
//! The stored command line carries `--silent`: auto-start must not pop the panel.

use std::io;
use std::path::Path;

use windows_sys::Win32::Foundation::WIN32_ERROR;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegSetValueExW,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "ClipStack";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The exact command line stored in the registry for an executable path.
pub fn value_for(executable: &Path) -> String {
    format!("\"{}\" --silent", executable.display())
}

/// Keeps the Run key in sync with the setting, which also repairs a moved executable.
pub fn apply(enabled: bool) -> io::Result<()> {
    let executable = std::env::current_exe()?;
    apply_for(enabled, &executable)
}

pub fn apply_for(enabled: bool, executable: &Path) -> io::Result<()> {
    let subkey = wide(RUN_KEY);
    let mut key: HKEY = std::ptr::null_mut();
    let mut disposition = 0u32;

    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            std::ptr::null(),
            &mut key,
            &mut disposition,
        )
    };
    if status != 0 {
        return Err(registry_error(status));
    }

    let name = wide(VALUE_NAME);
    let result = if enabled {
        let value = wide(&value_for(executable));
        let byte_len = (value.len() * size_of::<u16>()) as u32;
        let status = unsafe {
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                value.as_ptr() as *const u8,
                byte_len,
            )
        };
        check(status)
    } else {
        let status = unsafe { RegDeleteValueW(key, name.as_ptr()) };
        // ERROR_FILE_NOT_FOUND means the value is already absent.
        if status == 0 || status == 2 {
            Ok(())
        } else {
            Err(registry_error(status))
        }
    };

    unsafe {
        RegCloseKey(key);
    }
    result
}

/// Reads back the current command line, `None` when the value does not exist.
pub fn current_value() -> io::Result<Option<String>> {
    use windows_sys::Win32::System::Registry::RegQueryValueExW;

    let subkey = wide(RUN_KEY);
    let mut key: HKEY = std::ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_QUERY_VALUE,
            std::ptr::null(),
            &mut key,
            &mut 0u32,
        )
    };
    if status != 0 {
        return Err(registry_error(status));
    }

    let name = wide(VALUE_NAME);
    let mut value_type = 0u32;
    let mut size = 0u32;
    let query = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut size,
        )
    };

    let result = if query == 2 {
        Ok(None)
    } else if query != 0 {
        Err(registry_error(query))
    } else {
        let mut buffer = vec![0u16; (size as usize).div_ceil(size_of::<u16>())];
        let mut read_size = size;
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                buffer.as_mut_ptr() as *mut u8,
                &mut read_size,
            )
        };
        if status != 0 {
            Err(registry_error(status))
        } else {
            let units = read_size as usize / size_of::<u16>();
            let text = String::from_utf16_lossy(&buffer[..units]);
            Ok(Some(text.trim_end_matches('\0').to_string()))
        }
    };

    unsafe {
        RegCloseKey(key);
    }
    result
}

fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(registry_error(status))
    }
}

fn registry_error(status: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(status as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_exe_and_passes_silent() {
        let value = value_for(Path::new(r"C:\Program Files\ClipStack\ClipStack.exe"));
        assert_eq!(
            value,
            r#""C:\Program Files\ClipStack\ClipStack.exe" --silent"#
        );
    }
}
