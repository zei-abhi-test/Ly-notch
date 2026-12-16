use std::sync::OnceLock;
use windows::core::{s, w};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsCaps {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub supports_exclude_from_capture: bool,
    pub supports_sparse_package: bool,
    pub is_windows_11: bool,
}

impl OsCaps {
    pub const fn from_version(major: u32, minor: u32, build: u32) -> Self {
        let is_win10_2004_plus = major > 10 || (major == 10 && build >= 19041);
        let is_win11 = major > 10 || (major == 10 && build >= 22000);
        Self {
            major,
            minor,
            build,
            supports_exclude_from_capture: is_win10_2004_plus,
            supports_sparse_package: is_win10_2004_plus,
            is_windows_11: is_win11,
        }
    }

    pub fn detect() -> Self {
        *cached_os_caps()
    }
}

pub fn cached_os_caps() -> &'static OsCaps {
    static CAPS: OnceLock<OsCaps> = OnceLock::new();
    CAPS.get_or_init(detect_via_rtl_get_version)
}

#[repr(C)]
struct OSVERSIONINFOWRaw {
    dw_os_version_info_size: u32,
    dw_major_version: u32,
    dw_minor_version: u32,
    dw_build_number: u32,
    dw_platform_id: u32,
    sz_csd_version: [u16; 128],
}

fn detect_via_rtl_get_version() -> OsCaps {
    type RtlGetVersionFn = unsafe extern "system" fn(*mut OSVERSIONINFOWRaw) -> i32;

    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            return OsCaps::from_version(10, 0, 0);
        };
        let Some(proc) = GetProcAddress(ntdll, s!("RtlGetVersion")) else {
            return OsCaps::from_version(10, 0, 0);
        };
        let rtl_get_version: RtlGetVersionFn = std::mem::transmute(proc);
        let mut info = OSVERSIONINFOWRaw {
            dw_os_version_info_size: std::mem::size_of::<OSVERSIONINFOWRaw>() as u32,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0; 128],
        };
        if rtl_get_version(&mut info) == 0 {
            OsCaps::from_version(
                info.dw_major_version,
                info.dw_minor_version,
                info.dw_build_number,
            )
        } else {
            OsCaps::from_version(10, 0, 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win10_older_build_disables_capture_exclusion() {
        let caps = OsCaps::from_version(10, 0, 18363);
        assert!(!caps.supports_exclude_from_capture);
        assert!(!caps.supports_sparse_package);
        assert!(!caps.is_windows_11);
    }

    #[test]
    fn win10_2004_enables_capture_exclusion_and_sparse_package() {
        let caps = OsCaps::from_version(10, 0, 19041);
        assert!(caps.supports_exclude_from_capture);
        assert!(caps.supports_sparse_package);
        assert!(!caps.is_windows_11);
    }

    #[test]
    fn win11_detected_from_build_22000() {
        let caps = OsCaps::from_version(10, 0, 22631);
        assert!(caps.supports_exclude_from_capture);
        assert!(caps.supports_sparse_package);
        assert!(caps.is_windows_11);
    }

    #[test]
    fn runtime_detect_returns_plausible_windows_version() {
        let caps = OsCaps::detect();
        assert!(caps.major >= 10);
    }
}
