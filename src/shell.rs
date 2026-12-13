use crate::platform::wide;
use std::{
    cell::RefCell,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Ole::*},
        UI::{
            Shell::{Common::ITEMIDLIST, *},
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

pub fn item(path: &Path) -> Result<IShellItem> {
    // SAFETY: caller has initialized COM. Path storage lives through parsing, result is reference counted.
    unsafe { SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None) }
}
pub fn pick(h: HWND) -> Result<PathBuf> {
    // SAFETY: UI STA. Dialog and selection remain on this thread. Free the allocated parsing name once.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_DONTADDTORECENT,
        )?;
        dialog.SetTitle(w!("为卡片选择本地文件夹"))?;
        dialog.Show(Some(h))?;
        let ptr = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(ptr.as_wide()));
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(path)
    }
}
pub fn open(h: HWND, path: &Path) -> Result<()> {
    let path = wide(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as _,
        hwnd: h,
        lpFile: PCWSTR(path.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        fMask: SEE_MASK_NOASYNC,
        ..Default::default()
    };
    // SAFETY: absolute file path, no command-line interpolation. No process handle requested.
    unsafe { ShellExecuteExW(&mut info) }
}
fn folder(path: &Path) -> Result<IShellFolder> {
    // SAFETY: shell returns a COM interface with its own reference in this apartment.
    unsafe { item(path)?.BindToHandler(None, &BHID_SFObject) }
}
pub struct Target(HWND);
impl Target {
    pub fn register(h: HWND, path: &Path) -> Result<Self> {
        // SAFETY: OLE STA pumps messages for the lifetime of this HWND. RegisterDragDrop AddRefs
        // the native folder target. The guard is dropped before destroying or rebinding the window.
        unsafe {
            let target: IDropTarget = folder(path)?.CreateViewObject(h)?;
            RegisterDragDrop(h, &target)?;
        }
        Ok(Self(h))
    }
}
impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: only constructed after successful registration and dropped on the same STA.
        unsafe {
            let _ = RevokeDragDrop(self.0);
        }
    }
}
struct Pidl(*mut ITEMIDLIST);
impl Pidl {
    fn parse(p: &Path) -> Result<Self> {
        let mut id = std::ptr::null_mut();
        // SAFETY: out parameter is writable. Owned result freed with matching COM allocator.
        unsafe {
            SHParseDisplayName(PCWSTR(wide(p).as_ptr()), None, &mut id, 0, None)?;
        }
        Ok(Self(id))
    }
}
impl Drop for Pidl {
    fn drop(&mut self) {
        // SAFETY: owns a successful SHParseDisplayName result.
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}
struct Selected {
    parent: IShellFolder,
    ids: Vec<Pidl>,
}
impl Selected {
    fn new(paths: &[PathBuf]) -> Result<Self> {
        let first = paths.first().ok_or_else(|| Error::from(E_INVALIDARG))?;
        let dir = first.parent().ok_or_else(|| Error::from(E_INVALIDARG))?;
        if paths.iter().any(|p| p.parent() != Some(dir)) {
            return Err(E_INVALIDARG.into());
        }
        Ok(Self {
            parent: folder(dir)?,
            ids: paths
                .iter()
                .map(|p| Pidl::parse(p))
                .collect::<Result<_>>()?,
        })
    }
    fn object<T: Interface>(&self, h: HWND) -> Result<T> {
        // SAFETY: all child IDs refer into live absolute PIDLs and have the same parent.
        unsafe {
            let children: Vec<_> = self
                .ids
                .iter()
                .map(|id| ILFindLastID(id.0).cast_const())
                .collect();
            self.parent.GetUIObjectOf(h, &children, None)
        }
    }
}
pub fn reveal(paths: &[PathBuf]) -> Result<()> {
    let selected = Selected::new(paths)?;
    let dir = Pidl::parse(paths[0].parent().ok_or_else(|| Error::from(E_INVALIDARG))?)?;
    // SAFETY: parent and child ID lists are borrowed only for the call.
    unsafe {
        let ids: Vec<_> = selected
            .ids
            .iter()
            .map(|id| ILFindLastID(id.0).cast_const())
            .collect();
        SHOpenFolderAndSelectItems(dir.0, Some(&ids), 0)
    }
}
pub fn drag(h: HWND, paths: &[PathBuf]) -> Result<()> {
    let data: IDataObject = Selected::new(paths)?.object(h)?;
    // SAFETY: shell supplies its standard IDropSource and negotiates effects with the destination.
    // The source never performs a second delete or move based on the returned effect.
    unsafe {
        SHDoDragDrop(
            Some(h),
            &data,
            None,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
        )?;
    }
    Ok(())
}
fn invoke(h: HWND, menu: &IContextMenu, verb: PCSTR) -> Result<()> {
    let cmd = CMINVOKECOMMANDINFO {
        cbSize: size_of::<CMINVOKECOMMANDINFO>() as _,
        hwnd: h,
        lpVerb: verb,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: verb is a synchronous static string or an offset returned by QueryContextMenu.
    unsafe { menu.InvokeCommand(&cmd) }
}
pub fn clipboard(h: HWND, paths: &[PathBuf], cut: bool) -> Result<()> {
    let menu: IContextMenu = Selected::new(paths)?.object(h)?;
    invoke(h, &menu, if cut { s!("cut") } else { s!("copy") })
}
pub fn paste(h: HWND, path: &Path) -> Result<()> {
    // SAFETY: obtain the actual directory background verb handler in this apartment.
    let menu: IContextMenu = unsafe { folder(path)?.CreateViewObject(h)? };
    invoke(h, &menu, s!("paste"))
}
pub struct Popup(pub HMENU);
impl Popup {
    pub fn new() -> Result<Self> {
        // SAFETY: creates an owned, unattached menu.
        unsafe { Ok(Self(CreatePopupMenu()?)) }
    }
    pub fn add(&self, id: usize, title: &str, check: bool) -> Result<()> {
        let flags = if id == 0 {
            MF_SEPARATOR
        } else if check {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        // SAFETY: Win32 copies the temporary label. IDs are local to this popup.
        unsafe { AppendMenuW(self.0, flags, id, PCWSTR(wide(title).as_ptr())) }
    }
    pub fn show(&self, h: HWND, pos: POINT) -> usize {
        // SAFETY: both window and menu survive the modal menu loop. No borrowed UI state.
        unsafe {
            let _ = SetForegroundWindow(h);
            let id = TrackPopupMenu(
                self.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pos.x,
                pos.y,
                None,
                h,
                None,
            )
            .0;
            let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
            id as usize
        }
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: no parent menu owns this handle.
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}
thread_local! {static ACTIVE:RefCell<Option<(HWND,IContextMenu)>>=const{RefCell::new(None)};}
pub fn forward(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if !matches!(
        m,
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
    ) {
        return None;
    }
    let (owner, menu) = ACTIVE.with_borrow(Clone::clone)?;
    if owner != h {
        return None;
    }
    // SAFETY: pass original menu messages unchanged while the matching Shell popup is active.
    unsafe {
        let mut r = LRESULT(0);
        if let Ok(ext) = menu.cast::<IContextMenu3>() {
            ext.HandleMenuMsg2(m, w, l, Some(&mut r)).ok()?;
        } else {
            menu.cast::<IContextMenu2>()
                .ok()?
                .HandleMenuMsg(m, w, l)
                .ok()?;
        }
        Some(r)
    }
}
pub fn context(h: HWND, paths: &[PathBuf], pos: POINT) -> Result<()> {
    let menu: IContextMenu = Selected::new(paths)?.object(h)?;
    let popup = Popup::new()?;
    // SAFETY: reserved ID range is disjoint from custom commands.
    unsafe {
        menu.QueryContextMenu(popup.0, 0, 1, 0x6fff, CMF_NORMAL)
            .ok()?;
    }
    popup.add(0, "", false)?;
    popup.add(0x7000, "在文件资源管理器中定位", false)?;
    let old = ACTIVE.replace(Some((h, menu.clone())));
    let id = popup.show(h, pos);
    ACTIVE.set(old);
    match id {
        0x7000 => reveal(paths),
        1..=0x6fff => {
            let mut verb = [0u8; 128];
            // SAFETY: buffer is writable and passed with its exact size. Route standard deletion through our prompt.
            let known = unsafe {
                menu.GetCommandString(
                    id - 1,
                    GCS_VERBA,
                    None,
                    PSTR(verb.as_mut_ptr()),
                    verb.len() as u32,
                )
            }
            .is_ok();
            if known && verb.starts_with(b"delete\0") {
                recycle(h, paths)
            } else {
                invoke(h, &menu, PCSTR((id - 1) as _))
            }
        }
        _ => Ok(()),
    }
}
fn operation(h: HWND, delete: bool) -> Result<IFileOperation> {
    // SAFETY: COM stays on the STA and is reference counted. Keep native warnings and conflict UI.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        op.SetOwnerWindow(h)?;
        op.SetOperationFlags(if delete {
            FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOF_ALLOWUNDO | FOF_WANTNUKEWARNING
        } else {
            FOF_ALLOWUNDO | FOFX_ADDUNDORECORD
        })?;
        Ok(op)
    }
}
pub fn rename(h: HWND, path: &Path, name: &str) -> Result<()> {
    if name.trim().is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\0'])
    {
        return Err(Error::new(E_INVALIDARG, "请输入单个有效文件名"));
    }
    if path.file_name().is_some_and(|old| old == name) {
        crate::log("rename unchanged");
        return Ok(());
    }
    let op = operation(h, false)?;
    let source = item(path)?;
    let name = wide(name);
    // SAFETY: the target is one shell item and a leaf name. Shell owns collision UI.
    unsafe {
        op.RenameItem(&source, PCWSTR(name.as_ptr()), None)?;
        op.PerformOperations()
    }
}
pub fn recycle(h: HWND, paths: &[PathBuf]) -> Result<()> {
    let selected = Selected::new(paths)?;
    let names = paths
        .iter()
        .take(4)
        .map(|p| crate::config::folder_name(p))
        .collect::<Vec<_>>()
        .join("\n");
    let more = if paths.len() > 4 { "\n…" } else { "" };
    let question = wide(format!(
        "将选中的 {} 项移到回收站？\n\n{names}{more}\n\n如果 Windows 无法回收，请取消操作。",
        paths.len()
    ));
    // SAFETY: owned PIDLs outlive the shell array creation. No permanent-delete fallback.
    unsafe {
        if MessageBoxW(
            Some(h),
            PCWSTR(question.as_ptr()),
            w!("DesktopTiles"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
        ) != IDYES
        {
            return Ok(());
        }
        let ids: Vec<_> = selected.ids.iter().map(|p| p.0.cast_const()).collect();
        let array = SHCreateShellItemArrayFromIDLists(&ids)?;
        let op = operation(h, true)?;
        op.DeleteItems(&array)?;
        op.PerformOperations()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};

    #[test]
    fn shell_selection_and_drag_negotiation() -> Result<()> {
        let _ole = crate::platform::Ole::start()?;
        let root = std::env::temp_dir().join(format!(
            "tiles-ole-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dest = root.join("destination");
        fs::create_dir_all(&dest).unwrap();
        let files = [root.join("测试.txt"), root.join("b.txt")];
        for file in &files {
            fs::write(file, b"sample").unwrap();
        }
        {
            let selected = Selected::new(&files)?;
            let data: IDataObject = selected.object(HWND::default())?;
            let context: IContextMenu = selected.object(HWND::default())?;
            let menu = Popup::new()?;
            // SAFETY: real Shell objects on the test STA. Negotiate effects but never call Drop
            // or invoke any commands. This does not touch the user's clipboard or recycle bin.
            unsafe {
                context
                    .QueryContextMenu(menu.0, 0, 1, 0x6fff, CMF_NORMAL)
                    .ok()?;
                let folder = folder(&dest)?;
                let _background: IContextMenu = folder.CreateViewObject(HWND::default())?;
                let target: IDropTarget = folder.CreateViewObject(HWND::default())?;
                for (modifier, expected) in [
                    (MK_CONTROL, DROPEFFECT_COPY),
                    (MK_SHIFT, DROPEFFECT_MOVE),
                    (MK_CONTROL | MK_SHIFT, DROPEFFECT_LINK),
                ] {
                    let mut effect = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
                    target.DragEnter(
                        &data,
                        modifier | MK_LBUTTON,
                        POINTL::default(),
                        &mut effect,
                    )?;
                    target.DragLeave()?;
                    assert_eq!(effect, expected);
                }
            }
        }
        fs::remove_dir_all(root).unwrap();
        Ok(())
    }
}
