use std::collections::HashSet;
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_NOCHANGEDIR, SIGDN_FILESYSPATH,
};
use windows::core::{w, PCWSTR, PWSTR};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserInfo {
    pub name: String,
    pub exe_path: String,
    pub accent_hex: String,
}

const START_MENU_SUBKEY: PCWSTR = w!("SOFTWARE\\Clients\\StartMenuInternet");

pub fn discover_installed_browsers() -> Vec<BrowserInfo> {
    let mut found = Vec::new();
    let mut seen_paths = HashSet::new();

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        enumerate_browsers_in_hive(root, &mut seen_paths, &mut found);
    }

    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

fn enumerate_browsers_in_hive(
    hive: HKEY,
    seen_paths: &mut HashSet<String>,
    out: &mut Vec<BrowserInfo>,
) {
    let mut clients_key = HKEY::default();
    if unsafe { RegOpenKeyExW(hive, START_MENU_SUBKEY, 0, KEY_READ, &mut clients_key) }.0 != 0 {
        return;
    }

    let mut idx = 0u32;
    let mut name_buf = [0u16; 256];
    loop {
        let mut name_len = name_buf.len() as u32;
        let err = unsafe {
            RegEnumKeyExW(
                clients_key,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if err.0 != 0 {
            break;
        }
        idx += 1;

        let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let mut browser_key = HKEY::default();
        if unsafe { RegOpenKeyExW(clients_key, PCWSTR(name_buf.as_ptr()), 0, KEY_READ, &mut browser_key) }.0
            != 0
        {
            continue;
        }

        let cmd_str = read_reg_default_string(browser_key, w!("shell\\open\\command"));
        let raw_display = read_reg_default_string(browser_key, PCWSTR::null())
            .or_else(|| read_reg_value_string(browser_key, Some(w!("Capabilities")), w!("ApplicationName")));

        unsafe {
            let _ = RegCloseKey(browser_key);
        }

        let Some(cmd) = cmd_str else {
            continue;
        };
        let Some(exe_path) = parse_command_exe_path(&cmd) else {
            continue;
        };
        if !Path::new(&exe_path).exists() {
            continue;
        }

        let canonical_key = exe_path.to_ascii_lowercase();
        if !seen_paths.insert(canonical_key) {
            continue;
        }

        let (name, accent_hex) = normalize_browser_meta(raw_display.as_deref(), &key_name, &exe_path);
        out.push(BrowserInfo {
            name,
            exe_path,
            accent_hex,
        });
    }

    unsafe {
        let _ = RegCloseKey(clients_key);
    }
}

fn read_reg_default_string(parent: HKEY, subkey: PCWSTR) -> Option<String> {
    read_reg_value_string(parent, (!subkey.is_null()).then_some(subkey), PCWSTR::null())
}

fn read_reg_value_string(parent: HKEY, subkey: Option<PCWSTR>, value_name: PCWSTR) -> Option<String> {
    let target_key = if let Some(sub) = subkey {
        let mut k = HKEY::default();
        if unsafe { RegOpenKeyExW(parent, sub, 0, KEY_READ, &mut k) }.0 != 0 {
            return None;
        }
        Some(k)
    } else {
        None
    };

    let hkey = target_key.unwrap_or(parent);
    let mut ty = REG_VALUE_TYPE::default();
    let mut byte_len = 0u32;
    let q1 = unsafe {
        RegQueryValueExW(hkey, value_name, None, Some(&mut ty), None, Some(&mut byte_len))
    };
    let result = if q1.0 == 0 && byte_len >= 2 && (ty == REG_SZ || ty == REG_EXPAND_SZ) {
        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
        let q2 = unsafe {
            RegQueryValueExW(
                hkey,
                value_name,
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr().cast()),
                Some(&mut byte_len),
            )
        };
        if q2.0 == 0 {
            let trimmed_len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..trimmed_len]))
        } else {
            None
        }
    } else {
        None
    };

    if let Some(k) = target_key {
        unsafe {
            let _ = RegCloseKey(k);
        }
    }
    result
}

pub fn parse_command_exe_path(cmd: &str) -> Option<String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let candidate = rest[..end].trim();
        return (!candidate.is_empty()).then(|| candidate.to_string());
    }
    if let Some(idx) = trimmed.to_ascii_lowercase().find(".exe") {
        let candidate = trimmed[..idx + 4].trim();
        return (!candidate.is_empty()).then(|| candidate.to_string());
    }
    let first = trimmed.split_whitespace().next()?;
    (!first.is_empty()).then(|| first.to_string())
}

fn normalize_browser_meta(display: Option<&str>, key_name: &str, exe_path: &str) -> (String, String) {
    let combined = format!(
        "{} {} {}",
        display.unwrap_or(""),
        key_name,
        Path::new(exe_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
    )
    .to_ascii_lowercase();

    if combined.contains("chrome") && !combined.contains("chromium") {
        ("Google Chrome".to_string(), "#4285F4".to_string())
    } else if combined.contains("opera") {
        ("Opera".to_string(), "#FF1B2D".to_string())
    } else if combined.contains("brave") {
        ("Brave".to_string(), "#FB542B".to_string())
    } else if combined.contains("msedge") || combined.contains("microsoft edge") || combined.contains("edge") {
        ("Microsoft Edge".to_string(), "#0078D7".to_string())
    } else if combined.contains("firefox") {
        ("Firefox".to_string(), "#FF7139".to_string())
    } else if combined.contains("vivaldi") {
        ("Vivaldi".to_string(), "#EF3939".to_string())
    } else if combined.contains("arc") {
        ("Arc".to_string(), "#6366F1".to_string())
    } else {
        let label = display
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                Path::new(exe_path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Browser")
                    .to_string()
            });
        (label, "#38BDF8".to_string())
    }
}

pub fn browse_for_browser_exe(owner: HWND) -> Option<String> {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = (|| unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC {
            pszName: w!("Executables (*.exe)"),
            pszSpec: w!("*.exe"),
        }];
        let _ = dialog.SetFileTypes(&filter);
        let opts = dialog.GetOptions().unwrap_or_default();
        let _ = dialog.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR);
        if dialog.Show(owner).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.as_ptr().cast()));
        path
    })();
    if com_ok {
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::parse_command_exe_path;

    #[test]
    fn parses_quoted_and_unquoted_browser_commands() {
        assert_eq!(
            parse_command_exe_path(r#""C:\Program Files\Google\Chrome\Application\chrome.exe" -- "%1""#),
            Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string())
        );
        assert_eq!(
            parse_command_exe_path(r"C:\Users\dev\AppData\Local\Programs\Opera\opera.exe %1"),
            Some(r"C:\Users\dev\AppData\Local\Programs\Opera\opera.exe".to_string())
        );
    }
}
