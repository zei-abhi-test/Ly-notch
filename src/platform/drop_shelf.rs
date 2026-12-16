use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, LPARAM, POINTL, WPARAM,
};
use windows::Win32::System::Com::{
    IBindCtx, IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, DragQueryFileW, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists,
    HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{implement, HRESULT, PCWSTR, Result};

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

#[implement(IDropTarget)]
struct DropTargetImpl {
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
}

impl DropTargetImpl {
    fn has_hdrop(pdataobj: Option<&IDataObject>) -> bool {
        let Some(obj) = pdataobj else {
            return false;
        };
        let fmt = hdrop_formatetc();
        unsafe { obj.QueryGetData(&fmt) == HRESULT(0) }
    }

    fn wake(&self) {
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

impl IDropTarget_Impl for DropTargetImpl_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let valid = DropTargetImpl::has_hdrop(pdataobj);
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if valid { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            }
        }
        if valid {
            let _ = self.event_tx.send(PlatformEvent::ShelfDragState(true));
            self.wake();
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        let _ = self.event_tx.send(PlatformEvent::ShelfDragState(false));
        self.wake();
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let _ = self.event_tx.send(PlatformEvent::ShelfDragState(false));

        let Some(obj) = pdataobj else {
            if !pdweffect.is_null() {
                unsafe { *pdweffect = DROPEFFECT_NONE };
            }
            self.wake();
            return Ok(());
        };

        let fmt = hdrop_formatetc();
        let mut medium: STGMEDIUM = match unsafe { obj.GetData(&fmt) } {
            Ok(m) => m,
            Err(_) => {
                if !pdweffect.is_null() {
                    unsafe { *pdweffect = DROPEFFECT_NONE };
                }
                self.wake();
                return Ok(());
            }
        };

        let paths = unsafe { extract_paths_from_hdrop(&medium) };
        unsafe {
            ReleaseStgMedium(&mut medium);
        }

        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if paths.is_empty() {
                    DROPEFFECT_NONE
                } else {
                    DROPEFFECT_COPY
                };
            }
        }

        if !paths.is_empty() {
            let _ = self.event_tx.send(PlatformEvent::FilesDropped(paths));
        }
        self.wake();
        Ok(())
    }
}

#[implement(IDropSource)]
struct DropSourceImpl;

impl IDropSource_Impl for DropSourceImpl_Impl {
    fn QueryContinueDrag(
        &self,
        fescapepressed: windows::Win32::Foundation::BOOL,
        grfkeystate: MODIFIERKEYS_FLAGS,
    ) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            return DRAGDROP_S_DROP;
        }
        HRESULT(0)
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

pub struct DropShelfTarget {
    hwnd: HWND,
    _target: IDropTarget,
}

impl DropShelfTarget {
    pub fn register(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> Result<Self> {
        let target: IDropTarget = DropTargetImpl { hwnd, event_tx }.into();
        unsafe {
            RegisterDragDrop(hwnd, &target)?;
        }
        Ok(Self {
            hwnd,
            _target: target,
        })
    }
}

impl Drop for DropShelfTarget {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.hwnd);
        }
    }
}

pub fn is_primary_mouse_button_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn start_drag_out(paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return false;
    }

    let mut pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
    for path in paths {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        if !pidl.is_null() {
            pidls.push(pidl);
        }
    }

    if pidls.is_empty() {
        return false;
    }

    let const_pidls: Vec<*const ITEMIDLIST> = pidls.iter().map(|&p| p as *const ITEMIDLIST).collect();
    let array_res = unsafe { SHCreateShellItemArrayFromIDLists(&const_pidls) };

    for pidl in pidls {
        unsafe {
            ILFree(Some(pidl as *const ITEMIDLIST));
        }
    }

    let Ok(array) = array_res else {
        return false;
    };

    let Ok(data_obj) =
        (unsafe { array.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) })
    else {
        return false;
    };

    let source: IDropSource = DropSourceImpl.into();
    let mut effect = DROPEFFECT_NONE;
    let hr = unsafe {
        DoDragDrop(
            &data_obj,
            &source,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        )
    };
    hr == DRAGDROP_S_DROP
}

fn hdrop_formatetc() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

unsafe fn extract_paths_from_hdrop(medium: &STGMEDIUM) -> Vec<PathBuf> {
    if medium.tymed != TYMED_HGLOBAL.0 as u32 {
        return Vec::new();
    }
    let hglobal = unsafe { medium.u.hGlobal };
    if hglobal.is_invalid() {
        return Vec::new();
    }
    let hdrop = HDROP(hglobal.0);
    let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
    let mut paths = Vec::with_capacity(count as usize);

    for i in 0..count {
        let needed = unsafe { DragQueryFileW(hdrop, i, None) };
        if needed == 0 {
            continue;
        }
        let mut buf = vec![0u16; (needed + 1) as usize];
        let written = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
        if written > 0 {
            paths.push(PathBuf::from(String::from_utf16_lossy(
                &buf[..written as usize],
            )));
        }
    }
    paths
}
