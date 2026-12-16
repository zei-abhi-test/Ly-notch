use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, ShellExecuteW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{w, PCWSTR};

use crate::core::shelf::{ShelfItem, ShelfItemKind};

const MAX_CLIPBOARD_DIB_BYTES: usize = 8 * 1024 * 1024;
const MAX_CLIPBOARD_TEXT_CHARS: usize = 8192;

static LAST_SELF_CLIP_SEQ: AtomicU32 = AtomicU32::new(0);

pub struct ClipboardListener {
    hwnd: HWND,
}

impl ClipboardListener {
    pub fn start(hwnd: HWND) -> windows::core::Result<Self> {
        unsafe {
            AddClipboardFormatListener(hwnd)?;
        }
        Ok(Self { hwnd })
    }
}

impl Drop for ClipboardListener {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveClipboardFormatListener(self.hwnd);
        }
    }
}

pub fn capture_clipboard_on_update() -> Vec<ShelfItemKind> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    if seq != 0 && seq == LAST_SELF_CLIP_SEQ.load(Ordering::Acquire) {
        return Vec::new();
    }

    if is_sensitive_clipboard() {
        return Vec::new();
    }

    if unsafe { OpenClipboard(None) }.is_err() {
        return Vec::new();
    }

    let items = unsafe {
        if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            read_clipboard_files()
        } else if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() {
            read_clipboard_dib().into_iter().collect()
        } else if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            read_clipboard_text().into_iter().collect()
        } else {
            Vec::new()
        }
    };

    unsafe {
        let _ = CloseClipboard();
    }
    items
}

pub fn copy_shelf_item_to_clipboard(item: &ShelfItem) -> bool {
    if unsafe { OpenClipboard(None) }.is_err() {
        return false;
    }

    let ok = unsafe {
        if EmptyClipboard().is_err() {
            false
        } else {
            match &item.kind {
                ShelfItemKind::Text { text } => write_unicode_text(text),
                ShelfItemKind::Link { url } => write_unicode_text(url),
                ShelfItemKind::Image { bmp_bytes, .. } => {
                    if bmp_bytes.len() > 14 {
                        write_dib(&bmp_bytes[14..])
                    } else {
                        false
                    }
                }
                ShelfItemKind::File { path, .. } => {
                    write_unicode_text(&path.display().to_string())
                }
            }
        }
    };

    unsafe {
        let _ = CloseClipboard();
    }
    if ok {
        let seq = unsafe { GetClipboardSequenceNumber() };
        LAST_SELF_CLIP_SEQ.store(seq, Ordering::Release);
    }
    ok
}

pub fn open_shelf_file(path: &PathBuf) {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn is_sensitive_clipboard() -> bool {
    unsafe {
        let ignore_fmt = RegisterClipboardFormatW(w!("ClipboardViewerIgnore"));
        if ignore_fmt != 0 && IsClipboardFormatAvailable(ignore_fmt).is_ok() {
            return true;
        }
        let exclude_fmt =
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        exclude_fmt != 0 && IsClipboardFormatAvailable(exclude_fmt).is_ok()
    }
}

unsafe fn read_clipboard_files() -> Vec<ShelfItemKind> {
    let Ok(handle) = (unsafe { GetClipboardData(CF_HDROP.0 as u32) }) else {
        return Vec::new();
    };
    let hdrop = HDROP(handle.0);
    let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
    let mut out = Vec::with_capacity(count.min(12) as usize);
    for i in 0..count.min(12) {
        let needed = unsafe { DragQueryFileW(hdrop, i, None) };
        if needed == 0 {
            continue;
        }
        let mut buf = vec![0u16; (needed + 1) as usize];
        let written = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
        if written > 0 {
            let path = PathBuf::from(String::from_utf16_lossy(&buf[..written as usize]));
            let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            out.push(ShelfItemKind::File { path, size_bytes });
        }
    }
    out
}

unsafe fn read_clipboard_dib() -> Option<ShelfItemKind> {
    let handle = unsafe { GetClipboardData(CF_DIB.0 as u32) }.ok()?;
    let hglobal = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(hglobal) };
    if size < 40 || size > MAX_CLIPBOARD_DIB_BYTES {
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) } as *const u8;
    if ptr.is_null() {
        return None;
    }
    let dib = unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec();
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }

    let (width, height, bmp_bytes) = build_bmp_from_dib(&dib)?;
    Some(ShelfItemKind::Image {
        width,
        height,
        bmp_bytes,
    })
}

pub fn build_bmp_from_dib(dib: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    if header_size < 40 || (header_size as usize) > dib.len() {
        return None;
    }
    let width = i32::from_le_bytes(dib[4..8].try_into().ok()?).unsigned_abs();
    let height = i32::from_le_bytes(dib[8..12].try_into().ok()?).unsigned_abs();
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return None;
    }
    let bpp = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
    let mask_bytes: u32 = if header_size == 40 && compression == 3 { 12 } else { 0 };
    let palette_entries = if clr_used > 0 {
        clr_used
    } else if bpp <= 8 {
        1u32 << bpp
    } else {
        0
    };
    let pixel_offset = 14u32 + header_size + mask_bytes + palette_entries * 4;
    let total_size = 14u32.checked_add(dib.len() as u32)?;

    let mut bmp = Vec::with_capacity(total_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&total_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some((width, height, bmp))
}

unsafe fn read_clipboard_text() -> Option<ShelfItemKind> {
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT.0 as u32) }.ok()?;
    let hglobal = HGLOBAL(handle.0);
    let ptr = unsafe { GlobalLock(hglobal) } as *const u16;
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while len < MAX_CLIPBOARD_TEXT_CHARS && unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    let s = String::from_utf16_lossy(slice);
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }

    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        Some(ShelfItemKind::Link {
            url: trimmed.to_string(),
        })
    } else {
        Some(ShelfItemKind::Text {
            text: s.trim_end_matches('\0').to_string(),
        })
    }
}

unsafe fn write_unicode_text(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    let Ok(hglobal) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }) else {
        return false;
    };
    let ptr = unsafe { GlobalLock(hglobal) } as *mut u16;
    if ptr.is_null() {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hglobal);
        SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(hglobal.0)).is_ok()
    }
}

unsafe fn write_dib(dib: &[u8]) -> bool {
    let Ok(hglobal) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, dib.len()) }) else {
        return false;
    };
    let ptr = unsafe { GlobalLock(hglobal) } as *mut u8;
    if ptr.is_null() {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(dib.as_ptr(), ptr, dib.len());
        let _ = GlobalUnlock(hglobal);
        SetClipboardData(CF_DIB.0 as u32, HANDLE(hglobal.0)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::build_bmp_from_dib;

    #[test]
    fn constructs_valid_bmp_header_from_packed_dib() {
        let mut dib = vec![0u8; 40 + 4 * 4];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        let (w, h, bmp) = build_bmp_from_dib(&dib).expect("valid dib");
        assert_eq!((w, h), (2, 2));
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(bmp.len(), 14 + dib.len());
    }
}
