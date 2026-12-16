use std::ffi::c_void;
use std::mem::size_of;
use std::time::Instant;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{GetIfTable, MIB_IFTABLE, MIB_IF_TYPE_LOOPBACK};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::w;

use crate::core::sysmon::SysMonSample;

const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DiskPerformanceRaw {
    bytes_read: i64,
    bytes_written: i64,
    read_time: i64,
    write_time: i64,
    idle_time: i64,
    read_count: u32,
    write_count: u32,
    queue_depth: u32,
    split_count: u32,
    query_time: i64,
    storage_device_number: u32,
    storage_manager_name: [u16; 8],
}

pub struct SysMonCollector {
    prev_cpu: Option<(u64, u64, u64)>,
    prev_disk: Option<(i64, i64, i64, i64)>,
    prev_net_bytes: Option<u64>,
    prev_instant: Option<Instant>,
}

impl Default for SysMonCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl SysMonCollector {
    pub fn new() -> Self {
        Self {
            prev_cpu: None,
            prev_disk: None,
            prev_net_bytes: None,
            prev_instant: None,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn sample(&mut self) -> SysMonSample {
        let now = Instant::now();
        let elapsed_s = self
            .prev_instant
            .map(|t| (now - t).as_secs_f64().max(0.05))
            .unwrap_or(1.0);
        self.prev_instant = Some(now);

        let cpu_pct = self.sample_cpu();
        let (mem_pct, mem_used_gb, mem_total_gb) = sample_memory();
        let (disk_pct, disk_mb_s) = self.sample_disk(elapsed_s);
        let net_kbps = self.sample_net(elapsed_s);

        SysMonSample {
            cpu_pct,
            mem_pct,
            mem_used_gb,
            mem_total_gb,
            disk_pct,
            disk_mb_s,
            net_kbps,
        }
    }

    fn sample_cpu(&mut self) -> f32 {
        let (mut idle, mut kernel, mut user) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default());
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
            return 0.0;
        }
        let idle_u = ft_u64(idle);
        let kern_u = ft_u64(kernel);
        let user_u = ft_u64(user);

        let pct = if let Some((pi, pk, pu)) = self.prev_cpu {
            let d_idle = idle_u.saturating_sub(pi);
            let d_kern = kern_u.saturating_sub(pk);
            let d_user = user_u.saturating_sub(pu);
            let total = d_kern + d_user;
            if total > 0 {
                let busy = total.saturating_sub(d_idle);
                ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            }
        } else {
            0.0
        };
        self.prev_cpu = Some((idle_u, kern_u, user_u));
        pct
    }

    fn sample_disk(&mut self, elapsed_s: f64) -> (f32, f32) {
        if let Some((bytes_rw, read_write_t, idle_t)) = query_physical_drive_perf() {
            let (pct, mb_s) = if let Some((prev_bytes, prev_rw_t, prev_idle_t, _)) = self.prev_disk {
                let d_bytes = (bytes_rw - prev_bytes).max(0) as f64;
                let d_rw_t = (read_write_t - prev_rw_t).max(0) as f64;
                let d_idle_t = (idle_t - prev_idle_t).max(0) as f64;
                let denom = d_rw_t + d_idle_t;
                let pct = if denom > 0.0 {
                    ((d_rw_t / denom) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    0.0
                };
                let mb_s = (d_bytes / (elapsed_s * 1_048_576.0)).max(0.0) as f32;
                (pct, mb_s)
            } else {
                (0.0, 0.0)
            };
            self.prev_disk = Some((bytes_rw, read_write_t, idle_t, 0));
            return (pct, mb_s);
        }
        (query_c_drive_used_pct(), 0.0)
    }

    fn sample_net(&mut self, elapsed_s: f64) -> f32 {
        let total_bytes = query_total_net_octets();
        let kbps = if let Some(prev) = self.prev_net_bytes {
            let delta = total_bytes.saturating_sub(prev) as f64;
            (delta / (elapsed_s * 1024.0)).max(0.0) as f32
        } else {
            0.0
        };
        self.prev_net_bytes = Some(total_bytes);
        kbps
    }
}

fn ft_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn sample_memory() -> (f32, f32, f32) {
    let mut ms = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() && ms.ullTotalPhys > 0 {
        let total_gb = (ms.ullTotalPhys as f64 / 1_073_741_824.0) as f32;
        let used_gb =
            ((ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys)) as f64 / 1_073_741_824.0) as f32;
        (ms.dwMemoryLoad as f32, used_gb, total_gb)
    } else {
        (0.0, 0.0, 0.0)
    }
}

fn query_physical_drive_perf() -> Option<(i64, i64, i64)> {
    let handle: HANDLE = unsafe {
        CreateFileW(
            w!(r"\\.\PhysicalDrive0"),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?
    };
    let mut perf = DiskPerformanceRaw::default();
    let mut bytes_returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_PERFORMANCE,
            None,
            0,
            Some((&mut perf as *mut DiskPerformanceRaw).cast::<c_void>()),
            size_of::<DiskPerformanceRaw>() as u32,
            Some(&mut bytes_returned),
            None,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok.then_some((
        perf.bytes_read + perf.bytes_written,
        perf.read_time + perf.write_time,
        perf.idle_time,
    ))
}

fn query_c_drive_used_pct() -> f32 {
    let mut total = 0u64;
    let mut free = 0u64;
    if unsafe { GetDiskFreeSpaceExW(w!(r"C:\"), None, Some(&mut total), Some(&mut free)) }.is_ok()
        && total > 0
    {
        (((total.saturating_sub(free)) as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    }
}

fn query_total_net_octets() -> u64 {
    let mut size = 0u32;
    unsafe {
        let _ = GetIfTable(None, &mut size, false);
    }
    if size < size_of::<MIB_IFTABLE>() as u32 {
        return 0;
    }
    let mut buf = vec![0u8; size as usize];
    let table_ptr = buf.as_mut_ptr().cast::<MIB_IFTABLE>();
    let err = unsafe { GetIfTable(Some(table_ptr), &mut size, false) };
    if err != 0 {
        return 0;
    }

    let table = unsafe { &*table_ptr };
    let count = table.dwNumEntries as usize;
    let rows = unsafe { std::slice::from_raw_parts(table.table.as_ptr(), count) };
    let mut sum = 0u64;
    for row in rows {
        if row.dwType != MIB_IF_TYPE_LOOPBACK {
            sum = sum.saturating_add(row.dwInOctets as u64 + row.dwOutOctets as u64);
        }
    }
    sum
}
