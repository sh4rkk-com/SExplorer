use crate::core::utils::files::{DropEffect, drop_effect};
use crate::gui::dragdrop::{DragDropBackend, DropTargets, NativeDropCommand};
use crate::gui::windows::mainwindow_imp::create_data_object;
use crate::gui::windows::windowsoverrides::request_repaint;
use eframe::egui;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, RwLock};
use windows::Win32::Foundation::{COLORREF, GlobalFree, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STGMEDIUM_0};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, IDropSource, IDropTarget, IDropTarget_Impl, ReleaseStgMedium,
};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
use windows::Win32::System::Ole::{RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
use windows::Win32::UI::Shell::{
    CFSTR_DROPDESCRIPTION, CLSID_DragDropHelper, DROPDESCRIPTION, DROPIMAGE_COPY, DROPIMAGE_MOVE,
    DROPIMAGE_NONE, DROPIMAGETYPE, DSH_ALLOWDROPDESCRIPTIONTEXT, DragQueryFileW, HDROP,
    IDragSourceHelper2, IDropTargetHelper, IShellItemImageFactory, SHCreateItemFromParsingName,
    SHDRAGIMAGE, SHDoDragDrop, SIIGBF_RESIZETOFIT,
};
use windows::core::{Error, HRESULT, Result, implement};

lazy_static::lazy_static! {
    static ref ACTIVE_SHARED: RwLock<Option<Arc<DropShared>>> = RwLock::new(None);
    static ref ACTIVE_HWND: RwLock<Option<isize>> = RwLock::new(None);
}
struct DropShared {
    targets: RwLock<DropTargets>,
    commands: Mutex<VecDeque<NativeDropCommand>>,
    drag_active: RwLock<bool>,
    inbound_drag_active: RwLock<bool>,
    hovered_target: RwLock<Option<PathBuf>>,
    scale_factor: RwLock<f32>,
}

impl DropShared {
    fn new() -> Self {
        Self {
            targets: RwLock::new(DropTargets::default()),
            commands: Mutex::new(VecDeque::new()),
            drag_active: RwLock::new(false),
            inbound_drag_active: RwLock::new(false),
            hovered_target: RwLock::new(None),
            scale_factor: RwLock::new(1.0),
        }
    }

    fn push_command(&self, command: NativeDropCommand) {
        if let Ok(mut queue) = self.commands.lock() {
            queue.push_back(command);
        }
    }

    fn pop_command(&self) -> Option<NativeDropCommand> {
        self.commands.lock().ok()?.pop_front()
    }

    fn targets(&self) -> DropTargets {
        self.targets.read().map(|t| t.clone()).unwrap_or_default()
    }

    fn set_targets(&self, targets: DropTargets) {
        if let Ok(mut current) = self.targets.write() {
            *current = targets;
        }
    }

    fn set_drag_active(&self, active: bool) {
        if let Ok(mut current) = self.drag_active.write() {
            *current = active;
        }
    }

    fn is_drag_active(&self) -> bool {
        self.drag_active.read().map(|v| *v).unwrap_or(false)
    }

    fn set_inbound_drag_active(&self, active: bool) {
        if let Ok(mut current) = self.inbound_drag_active.write() {
            *current = active;
        }
    }

    fn is_inbound_drag_active(&self) -> bool {
        self.inbound_drag_active.read().map(|v| *v).unwrap_or(false)
    }

    fn set_hovered_target(&self, target: Option<PathBuf>) {
        if let Ok(mut current) = self.hovered_target.write() {
            *current = target;
        }
    }

    fn hovered_target(&self) -> Option<PathBuf> {
        self.hovered_target.read().ok().and_then(|v| v.clone())
    }

    fn set_scale_factor(&self, scale_factor: f32) {
        if let Ok(mut current) = self.scale_factor.write() {
            *current = scale_factor.max(0.1);
        }
    }

    fn scale_factor(&self) -> f32 {
        self.scale_factor.read().map(|v| *v).unwrap_or(1.0).max(0.1)
    }
}

/* Drops from other programs. The shell's drop helper draws the source's drag image over
this window, and the drop description gives it Explorer's "Move to" / "Copy to" label. */
#[implement(IDropTarget)]
struct WindowDropTarget {
    helper: Option<IDropTargetHelper>,
    data: RefCell<Option<IDataObject>>,
    sources: RefCell<Vec<PathBuf>>,
    shown: RefCell<Option<(DROPIMAGETYPE, Option<PathBuf>)>>,
}

fn active_shared() -> Option<Arc<DropShared>> {
    ACTIVE_SHARED.read().ok().and_then(|shared| shared.clone())
}

fn active_hwnd() -> Option<HWND> {
    ACTIVE_HWND
        .read()
        .ok()
        .and_then(|hwnd| hwnd.map(|raw| HWND(raw as *mut core::ffi::c_void)))
}

fn hit_test_target_at(pt: windows::Win32::Foundation::POINTL) -> Option<PathBuf> {
    let shared = active_shared()?;
    let hwnd = active_hwnd()?;
    let scale = shared.scale_factor();
    let mut client_pt = POINT { x: pt.x, y: pt.y };
    unsafe {
        if !ScreenToClient(hwnd, &mut client_pt).as_bool() {
            return None;
        }
    }
    let pos = egui::pos2(client_pt.x as f32 / scale, client_pt.y as f32 / scale);
    let targets = shared.targets();

    let ordered = [
        &targets.breadcrumb_target,
        &targets.tab_target,
        &targets.item_target,
    ];

    for region in ordered {
        if let (Some(target), Some(rect)) = (&region.target, region.rect) {
            if rect.contains(pos) {
                return Some(target.clone());
            }
        }
    }

    for region in &targets.nav_targets {
        if let (Some(target), Some(rect)) = (&region.target, region.rect) {
            if rect.contains(pos) {
                return Some(target.clone());
            }
        }
    }

    for region in &targets.item_background_targets {
        if let (Some(target), Some(rect)) = (&region.target, region.rect) {
            if rect.contains(pos) {
                return Some(target.clone());
            }
        }
    }

    None
}

impl WindowDropTarget {
    fn new() -> Self {
        let helper =
            unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok() };
        Self {
            helper,
            data: RefCell::new(None),
            sources: RefCell::new(Vec::new()),
            shown: RefCell::new(None),
        }
    }

    fn decide(
        &self,
        target: Option<&PathBuf>,
        keys: MODIFIERKEYS_FLAGS,
        allowed: DROPEFFECT,
    ) -> Option<DropEffect> {
        let target = target?;
        if crate::core::launch::is_virtual_path(target) || !target.is_dir() {
            return None;
        }
        let effect = drop_effect(
            &self.sources.borrow(),
            target,
            keys.contains(MK_CONTROL),
            keys.contains(MK_SHIFT),
        )?;
        match effect {
            DropEffect::Move if allowed.contains(DROPEFFECT_MOVE) => Some(DropEffect::Move),
            DropEffect::Move | DropEffect::Copy if allowed.contains(DROPEFFECT_COPY) => {
                Some(DropEffect::Copy)
            }
            _ => None,
        }
    }

    fn describe(&self, effect: Option<DropEffect>, target: Option<&PathBuf>) {
        let image = match effect {
            Some(DropEffect::Move) => DROPIMAGE_MOVE,
            Some(DropEffect::Copy) => DROPIMAGE_COPY,
            None => DROPIMAGE_NONE,
        };
        let key = (image, effect.and(target.cloned()));
        if self.shown.borrow().as_ref() == Some(&key) {
            return;
        }
        let Some(data) = self.data.borrow().clone() else {
            return;
        };
        let (message, insert) = match (effect, target) {
            (Some(DropEffect::Move), Some(target)) => ("Move to %1", drop_label(target)),
            (Some(DropEffect::Copy), Some(target)) => ("Copy to %1", drop_label(target)),
            _ => ("", String::new()),
        };
        set_drop_description(&data, image, message, &insert);
        *self.shown.borrow_mut() = Some(key);
    }

    fn reset(&self) {
        self.data.borrow_mut().take();
        self.sources.borrow_mut().clear();
        self.shown.borrow_mut().take();
    }
}

fn to_dropeffect(effect: Option<DropEffect>) -> DROPEFFECT {
    match effect {
        Some(DropEffect::Move) => DROPEFFECT_MOVE,
        Some(DropEffect::Copy) => DROPEFFECT_COPY,
        None => DROPEFFECT(0),
    }
}

fn drop_label(target: &std::path::Path) -> String {
    crate::gui::windows::containers::explorer_chrome::shell_display_name(target)
}

fn set_drop_description(data: &IDataObject, image: DROPIMAGETYPE, message: &str, insert: &str) {
    let fill = |text: &str| {
        let mut buffer = [0u16; 260];
        for (slot, unit) in buffer.iter_mut().zip(text.encode_utf16().take(259)) {
            *slot = unit;
        }
        buffer
    };
    /* DROPDESCRIPTION is packed, so its arrays are built apart and moved in whole. */
    let description = DROPDESCRIPTION {
        r#type: image,
        szMessage: fill(message),
        szInsert: fill(insert),
    };
    unsafe {
        let format_id = RegisterClipboardFormatW(CFSTR_DROPDESCRIPTION);
        if format_id == 0 {
            return;
        }
        let Ok(global) = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<DROPDESCRIPTION>()) else {
            return;
        };
        let locked = GlobalLock(global) as *mut DROPDESCRIPTION;
        if locked.is_null() {
            let _ = GlobalFree(Some(global));
            return;
        }
        locked.write_unaligned(description);
        let _ = GlobalUnlock(global);
        let format = FORMATETC {
            cfFormat: format_id as u16,
            ptd: null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: global },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        };
        /* With fRelease the data object owns the memory only when SetData succeeds. */
        if data.SetData(&format, &medium, true).is_err() {
            let _ = GlobalFree(Some(global));
        }
    }
}

impl IDropTarget_Impl for WindowDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: windows::core::Ref<'_, IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = pdataobj.ok().ok().cloned();
        *self.sources.borrow_mut() = data.as_ref().map(read_paths).unwrap_or_default();
        *self.data.borrow_mut() = data;
        self.shown.borrow_mut().take();
        let target = hit_test_target_at(*pt);
        if let Some(shared) = active_shared() {
            shared.set_drag_active(true);
            shared.set_inbound_drag_active(true);
            shared.set_hovered_target(target.clone());
        }
        request_repaint();
        let allowed = unsafe { *pdweffect };
        let effect = self.decide(target.as_ref(), grfkeystate, allowed);
        self.describe(effect, target.as_ref());
        let result = to_dropeffect(effect);
        unsafe {
            *pdweffect = result;
            if let (Some(helper), Some(hwnd), Some(data)) =
                (&self.helper, active_hwnd(), self.data.borrow().as_ref())
            {
                let point = POINT { x: pt.x, y: pt.y };
                let _ = helper.DragEnter(hwnd, data, &point, result);
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let target = hit_test_target_at(*pt);
        if let Some(shared) = active_shared() {
            shared.set_hovered_target(target.clone());
            shared.set_inbound_drag_active(true);
        }
        request_repaint();
        let allowed = unsafe { *pdweffect };
        let effect = self.decide(target.as_ref(), grfkeystate, allowed);
        self.describe(effect, target.as_ref());
        let result = to_dropeffect(effect);
        unsafe {
            *pdweffect = result;
            if let Some(helper) = &self.helper {
                let point = POINT { x: pt.x, y: pt.y };
                let _ = helper.DragOver(&point, result);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(shared) = active_shared() {
            shared.set_drag_active(false);
            shared.set_inbound_drag_active(false);
            shared.set_hovered_target(None);
        }
        if let Some(helper) = &self.helper {
            let _ = unsafe { helper.DragLeave() };
        }
        self.describe(None, None);
        self.reset();
        request_repaint();
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: windows::core::Ref<'_, IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let target = hit_test_target_at(*pt);
        request_repaint();
        let allowed = unsafe { *pdweffect };
        let data = pdataobj.ok().ok().cloned();
        let sources = data.as_ref().map(read_paths).unwrap_or_default();
        *self.sources.borrow_mut() = sources.clone();
        let effect = self.decide(target.as_ref(), grfkeystate, allowed);
        if let Some(helper) = &self.helper {
            let point = POINT { x: pt.x, y: pt.y };
            if let Some(data) = data.as_ref() {
                let _ = unsafe { helper.Drop(data, &point, to_dropeffect(effect)) };
            }
        }
        if let Some(shared) = active_shared() {
            if let (Some(effect), Some(target_dir)) = (effect, target) {
                shared.push_command(NativeDropCommand::TransferFiles {
                    sources,
                    target_dir,
                    effect,
                });
            }
            shared.set_drag_active(false);
            shared.set_inbound_drag_active(false);
            shared.set_hovered_target(None);
        }
        self.reset();
        /* SExplorer moves the files itself, after this call returns. Reporting a move
        back would let the source delete its originals before that move has run, so a
        move reports no effect, as an optimized move does. */
        unsafe {
            *pdweffect = match effect {
                Some(DropEffect::Copy) => DROPEFFECT_COPY,
                _ => DROPEFFECT(0),
            };
        }
        Ok(())
    }
}

fn read_paths(data_object: &IDataObject) -> Vec<PathBuf> {
    read_hdrop_paths(data_object).unwrap_or_default()
}

fn read_hdrop_paths(data_object: &IDataObject) -> Result<Vec<PathBuf>> {
    unsafe {
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };

        let mut medium: STGMEDIUM = data_object.GetData(&format)?;
        if medium.tymed != TYMED_HGLOBAL.0 as u32 {
            ReleaseStgMedium(&mut medium);
            return Err(Error::from(HRESULT(0x80004005u32 as i32)));
        }

        let hdrop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
        let mut paths = Vec::with_capacity(count as usize);

        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len == 0 {
                continue;
            }

            let mut buf = vec![0u16; (len + 1) as usize];
            let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
            if copied > 0 {
                paths.push(PathBuf::from(String::from_utf16_lossy(
                    &buf[..copied as usize],
                )));
            }
        }

        ReleaseStgMedium(&mut medium);
        Ok(paths)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/dragdrop.rs"]
mod tests;

const DRAG_IMAGE_SIZE: i32 = 96;

fn drag_image_for(path: &std::path::Path) -> Option<SHDRAGIMAGE> {
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&windows::core::HSTRING::from(path.as_os_str()), None)
                .ok()?;
        let bitmap = factory
            .GetImage(
                SIZE {
                    cx: DRAG_IMAGE_SIZE,
                    cy: DRAG_IMAGE_SIZE,
                },
                SIIGBF_RESIZETOFIT,
            )
            .ok()?;
        let mut info = BITMAP::default();
        if GetObjectW(
            bitmap.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut info as *mut BITMAP as *mut core::ffi::c_void),
        ) == 0
        {
            let _ = DeleteObject(bitmap.into());
            return None;
        }
        Some(SHDRAGIMAGE {
            sizeDragImage: SIZE {
                cx: info.bmWidth,
                cy: info.bmHeight,
            },
            ptOffset: POINT {
                x: info.bmWidth / 2,
                y: info.bmHeight / 2 + 24,
            },
            hbmpDragImage: bitmap,
            crColorKey: COLORREF(0xFFFF_FFFF),
        })
    }
}

pub struct WindowsDragDropBackend {
    hwnd: Option<HWND>,
    shared: Arc<DropShared>,
    drop_target: Option<IDropTarget>,
}

impl WindowsDragDropBackend {
    pub fn new(hwnd: Option<HWND>) -> Self {
        let shared = Arc::new(DropShared::new());
        if let Ok(mut active) = ACTIVE_SHARED.write() {
            *active = Some(shared.clone());
        }
        if let Ok(mut active) = ACTIVE_HWND.write() {
            *active = hwnd.map(|h| h.0 as isize);
        }

        let drop_target = hwnd.and_then(|hwnd| {
            let target: IDropTarget = WindowDropTarget::new().into();

            unsafe {
                if RegisterDragDrop(hwnd, &target).is_ok() {
                    Some(target)
                } else {
                    None
                }
            }
        });

        Self {
            hwnd,
            shared,
            drop_target,
        }
    }

    pub fn uninstall(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            let _ = unsafe { RevokeDragDrop(hwnd) };
        }
        self.drop_target = None;
        if let Ok(mut active) = ACTIVE_SHARED.write() {
            *active = None;
        }
        if let Ok(mut active) = ACTIVE_HWND.write() {
            *active = None;
        }
    }
}

impl Drop for WindowsDragDropBackend {
    fn drop(&mut self) {
        self.uninstall();
    }
}

impl DragDropBackend for WindowsDragDropBackend {
    fn begin_file_drag(&self, paths: &[PathBuf]) -> bool {
        if paths.is_empty() {
            return false;
        }

        let Some(data_object) = create_data_object(paths) else {
            return false;
        };

        /* Explorer's drag image is the first item's thumbnail or large icon; drop targets
        may label it with "Move to" / "Copy to". */
        unsafe {
            if let Ok(helper) = CoCreateInstance::<_, IDragSourceHelper2>(
                &CLSID_DragDropHelper,
                None,
                CLSCTX_INPROC_SERVER,
            ) {
                let _ = helper.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32);
                if let Some(image) = drag_image_for(&paths[0]) {
                    if helper.InitializeFromBitmap(&image, &data_object).is_err() {
                        let _ = DeleteObject(image.hbmpDragImage.into());
                    }
                }
            }
        }
        self.shared.set_drag_active(true);
        let result = unsafe {
            SHDoDragDrop(
                self.hwnd,
                &data_object,
                None::<&IDropSource>,
                DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            )
        };
        self.shared.set_drag_active(false);
        self.shared.set_hovered_target(None);

        result.is_ok()
    }

    fn is_drag_active(&self) -> bool {
        self.shared.is_drag_active()
    }

    fn is_inbound_drag_active(&self) -> bool {
        self.shared.is_inbound_drag_active()
    }

    fn hovered_drop_target(&self) -> Option<PathBuf> {
        self.shared.hovered_target()
    }

    fn set_scale_factor(&self, scale_factor: f32) {
        self.shared.set_scale_factor(scale_factor);
    }

    fn update_drop_targets(&self, targets: DropTargets) {
        self.shared.set_targets(targets);
    }

    fn poll_command(&self) -> Option<NativeDropCommand> {
        self.shared.pop_command()
    }
}
