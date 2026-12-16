use std::mem::size_of;
use std::path::Path;

use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICConvertBitmapSource,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_READ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES,
};
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
use windows::core::{HSTRING, PCWSTR};

pub struct ExtractedIcon {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Extract the OS shell icon for a file/executable path (or extension template when
/// `use_file_attributes` is true) into a 32-bpp pre-multiplied BGRA pixel buffer.
pub fn extract_shell_icon_bgra(
    wic: &IWICImagingFactory,
    path_or_ext: &str,
    use_file_attributes: bool,
) -> Option<ExtractedIcon> {
    let trimmed = path_or_ext.trim();
    if trimmed.is_empty() {
        return None;
    }

    let wide_path = HSTRING::from(trimmed);
    let mut info = SHFILEINFOW::default();
    let flags = SHGFI_ICON
        | SHGFI_LARGEICON
        | if use_file_attributes {
            SHGFI_USEFILEATTRIBUTES
        } else {
            Default::default()
        };
    let attrs = if use_file_attributes {
        FILE_ATTRIBUTE_NORMAL
    } else {
        Default::default()
    };

    let ok = unsafe {
        SHGetFileInfoW(
            &wide_path,
            attrs,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok == 0 || info.hIcon.is_invalid() {
        return None;
    }

    let hicon = info.hIcon;
    let decoded = (|| unsafe {
        let wic_bmp = wic.CreateBitmapFromHICON(hicon).ok()?;
        let converted =
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &wic_bmp).ok()?;
        let mut width = 0u32;
        let mut height = 0u32;
        converted.GetSize(&mut width, &mut height).ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        let stride = width * 4;
        let mut bgra = vec![0u8; (stride * height) as usize];
        converted
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;
        Some(ExtractedIcon {
            width,
            height,
            bgra,
        })
    })();

    unsafe {
        let _ = DestroyIcon(hicon);
    }
    decoded
}

/// Extract a shell icon for a real path on disk, falling back to its `.ext` shell icon.
pub fn extract_file_icon_bgra(wic: &IWICImagingFactory, path: &Path) -> Option<ExtractedIcon> {
    if let Some(full) = path.to_str() {
        if let Some(icon) = extract_shell_icon_bgra(wic, full, false) {
            return Some(icon);
        }
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{s}"))?;
    extract_shell_icon_bgra(wic, &ext, true)
}

/// Best-effort lookup of a known media application's `.exe` path so its real icon can
/// be cached alongside the SMTC source label.
pub fn resolve_media_app_exe(source_app: &str) -> Option<String> {
    let lower = source_app.to_ascii_lowercase();
    let exe_name = if lower.contains("spotify") {
        "Spotify.exe"
    } else if lower.contains("brave") {
        "brave.exe"
    } else if lower.contains("chrome") {
        "chrome.exe"
    } else if lower.contains("edge") || lower.contains("msedge") {
        "msedge.exe"
    } else if lower.contains("firefox") {
        "firefox.exe"
    } else if lower.contains("opera") {
        "opera.exe"
    } else if lower.contains("vlc") {
        "vlc.exe"
    } else {
        return None;
    };

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let subkey = HSTRING::from(format!(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe_name}"
        ));
        if let Some(path) = read_default_reg_sz(root, &subkey) {
            if Path::new(&path).exists() {
                return Some(path);
            }
        }
    }

    if exe_name == "Spotify.exe" {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let p = Path::new(&appdata).join("Spotify").join("Spotify.exe");
            if p.exists() {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn read_default_reg_sz(root: HKEY, subkey: &HSTRING) -> Option<String> {
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(root, subkey, 0, KEY_READ, &mut key) }.0 != 0 {
        return None;
    }
    let mut ty = REG_VALUE_TYPE::default();
    let mut len: u32 = 0;
    let status =
        unsafe { RegQueryValueExW(key, PCWSTR::null(), None, Some(&mut ty), None, Some(&mut len)) };
    if status.0 != 0 || ty != REG_SZ || len < 2 {
        unsafe {
            let _ = RegCloseKey(key);
        }
        return None;
    }
    let mut buf = vec![0u16; (len as usize) / 2];
    let ok = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR::null(),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut len),
        )
    }
    .0 == 0;
    unsafe {
        let _ = RegCloseKey(key);
    }
    if !ok {
        return None;
    }
    let trimmed = buf.split(|&c| c == 0).next().unwrap_or(&[]);
    let val = String::from_utf16_lossy(trimmed)
        .trim_matches('"')
        .trim()
        .to_string();
    (!val.is_empty()).then_some(val)
}

#[cfg(test)]
mod tests {
    use super::resolve_media_app_exe;

    #[test]
    fn unknown_media_source_returns_none() {
        assert!(resolve_media_app_exe("").is_none());
        assert!(resolve_media_app_exe("CustomUnknownPlayer999").is_none());
    }
}
