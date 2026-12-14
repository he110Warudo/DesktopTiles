//! Shell-owned IDataObject, IDropTarget and IDropSource on the UI STA.
use crate::shell::wide;
use std::{
    cell::RefCell,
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
// OLE initialization belongs to this thread. Only start may construct the guard.
pub struct Ole(std::marker::PhantomData<std::rc::Rc<()>>);
impl Ole {
    pub fn start() -> Result<Self> {
        // SAFETY: called on the UI thread, balanced by the local guard after all Shell objects drop.
        unsafe {
            OleInitialize(None)?;
        }
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: one matching successful initialization on this thread.
        unsafe { OleUninitialize() }
    }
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
    for p in paths {
        check_parent(p)?;
        identity(p)?;
    }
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
pub fn directory_identity(path: &Path) -> Result<Identity> {
    crate::shell::validate_directory(path).map_err(|_| Error::from(E_ACCESSDENIED))?;
    file_id(path)
}
pub fn paste(h: HWND, path: &Path, expected: &Identity) -> Result<()> {
    expected.check_directory(path)?;
    // SAFETY: obtain the actual directory background verb handler in this apartment.
    let menu: IContextMenu = unsafe { folder(path)?.CreateViewObject(h)? };
    let popup = Popup::new()?;
    // SAFETY: let the folder initialize its paste handler with a live local menu.
    unsafe {
        menu.QueryContextMenu(popup.0, 0, 1, 0x6fff, CMF_NORMAL)
            .ok()?;
    }
    expected.check_directory(path)?;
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
/// Restores the previously active menu even if the popup fails or panics.
struct Active(Option<(HWND, IContextMenu)>);
impl Drop for Active {
    fn drop(&mut self) {
        let previous = self.0.take();
        // Release the outgoing COM reference after the RefCell borrow ends.
        drop(ACTIVE.replace(previous));
    }
}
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
    let path = paths.first().ok_or(E_INVALIDARG)?;
    check_parent(path)?;
    let original = identity(path)?;
    let menu: IContextMenu = Selected::new(paths)?.object(h)?;
    let popup = Popup::new()?;
    // SAFETY: reserved ID range is disjoint from custom commands.
    unsafe {
        menu.QueryContextMenu(popup.0, 0, 1, 0x6fff, CMF_NORMAL)
            .ok()?;
    }
    popup.add(0, "", false)?;
    popup.add(0x7000, "在文件资源管理器中定位", false)?;
    popup.add(0x7001, "重命名…", false)?;
    popup.add(0x7002, "移到回收站…", false)?;
    let id = {
        let _active = Active(ACTIVE.replace(Some((h, menu.clone()))));
        popup.show(h, pos)
    };
    if id == 0 {
        return Ok(());
    }
    check_parent(path)?;
    original.check(path)?;
    match id {
        0x7001 => edit_name(h, path, &original),
        0x7002 => recycle(h, paths),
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
            if known && verb[..5].eq_ignore_ascii_case(b"copy\0") {
                clipboard(h, paths, false)
            } else if known && verb[..4].eq_ignore_ascii_case(b"cut\0") {
                clipboard(h, paths, true)
            } else if known && verb[..7].eq_ignore_ascii_case(b"rename\0") {
                edit_name(h, path, &original)
            } else if known && verb[..7].eq_ignore_ascii_case(b"delete\0") {
                recycle(h, paths)
            } else {
                invoke(h, &menu, PCSTR((id - 1) as _))
            }
        }
        _ => Ok(()),
    }
}
fn edit_name(h: HWND, path: &Path, id: &Identity) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(E_INVALIDARG)?;
    if let Some(next) = crate::title::rename(h, name.to_string())? {
        rename(h, path, &next, id)?
    }
    Ok(())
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
fn perform(op: &IFileOperation) -> Result<()> {
    // SAFETY: caller owns this operation on the current STA. A successful
    // HRESULT can still indicate a cancelled or partially completed batch.
    unsafe {
        op.PerformOperations()?;
        if op.GetAnyOperationsAborted()?.as_bool() {
            return Err(Error::new(
                ERROR_CANCELLED.to_hresult(),
                "操作已取消或未全部完成",
            ));
        }
    }
    Ok(())
}
// Compare identities on both sides of modal UI. Do not hold N open handles
// across user input. This detects replacement, not a lock on Shell dispatch.
#[derive(Eq, PartialEq)]
pub struct Identity(u64, [u8; 16]);

pub fn identity(path: &Path) -> Result<Identity> {
    let leaf = path.file_name().ok_or(E_INVALIDARG)?;
    if matches!(leaf.as_encoded_bytes().last(), Some(b'.' | b' ')) {
        return Err(Error::new(
            E_INVALIDARG,
            "文件名末尾有点或空格，请在资源管理器中操作",
        ));
    }
    file_id(path)
}
fn file_id(path: &Path) -> Result<Identity> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::Storage::FileSystem::*;
    let file = std::fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)
        .map_err(|e| Error::new(E_ACCESSDENIED, format!("无法核对文件身份：{e}")))?;
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the File owns the handle for this synchronous metadata query.
    // FileIdInfo writes exactly the aligned FILE_ID_INFO local, no payload I/O.
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )?;
    }
    if info.FileId.Identifier == [0; 16] {
        return Err(Error::new(
            E_FAIL,
            "无法取得可靠的文件标识，请在资源管理器中操作",
        ));
    }
    Ok(Identity(info.VolumeSerialNumber, info.FileId.Identifier))
}
impl Identity {
    fn check_directory(&self, path: &Path) -> Result<()> {
        if *self != directory_identity(path)? {
            return Err(Error::new(E_FAIL, "粘贴目标已被替换，请重新选择文件夹"));
        }
        Ok(())
    }
    fn check(&self, path: &Path) -> Result<()> {
        if *self != identity(path)? {
            return Err(Error::new(
                E_FAIL,
                "确认期间目标已被替换，操作已停止。请刷新后重新选择。",
            ));
        }
        Ok(())
    }
}
fn check_parent(path: &Path) -> Result<()> {
    if !path
        .parent()
        .is_some_and(|p| crate::shell::validate_directory(p).is_ok())
    {
        return Err(Error::new(
            E_ACCESSDENIED,
            "目录已更改或不可用，请刷新后重新选择",
        ));
    }
    Ok(())
}
fn move_without_replace(source: &Path, dest: &Path) -> Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    let source = wide(source);
    let dest = wide(dest);
    // SAFETY: both terminated buffers live through the synchronous call.
    // Never request replacement, even if the destination changed after validation.
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(dest.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
}
pub fn rename(h: HWND, path: &Path, name: &str, expected: &Identity) -> Result<()> {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "AUX" | "PRN" | "NUL" | "CON" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|p| {
        base.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }) || name.chars().any(char::is_control)
        || name.trim().is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\0'])
    {
        return Err(Error::new(E_INVALIDARG, "请输入单个有效文件名"));
    }
    if path.file_name().is_some_and(|old| old == name) {
        return Ok(());
    }
    check_parent(path)?;
    expected.check(path)?;
    // Fail closed on existing names, including case-insensitive aliases.
    let dest = path.with_file_name(name);
    let same_entry = |dest: &Path| {
        identity(dest).is_ok_and(|id| id == *expected)
            && path
                .file_name()
                .is_some_and(|old| old.to_string_lossy().to_lowercase() == name.to_lowercase())
    };
    match std::fs::symlink_metadata(&dest) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Ok(_) if same_entry(&dest) => {
            return move_without_replace(path, &dest);
        }
        _ => {
            return Err(Error::new(
                ERROR_ALREADY_EXISTS.to_hresult(),
                "目标已存在或无法核对",
            ));
        }
    }
    let op = operation(h, false)?;
    let source = item(path)?;
    let name = wide(name);
    // SAFETY: the target is one shell item and a leaf name. Shell owns collision UI.
    unsafe {
        op.RenameItem(&source, PCWSTR(name.as_ptr()), None)?;
        perform(&op)
    }
}
pub fn recycle(h: HWND, paths: &[PathBuf]) -> Result<()> {
    let expected = paths
        .iter()
        .map(|p| identity(p))
        .collect::<Result<Vec<_>>>()?;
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
    // SAFETY: synchronous UI uses a live question buffer and static title.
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
    }
    check_parent(paths.first().ok_or(E_INVALIDARG)?)?;
    for (path, id) in paths.iter().zip(expected) {
        id.check(path)?;
    }
    let selected = Selected::new(paths)?;
    // SAFETY: the owned PIDLs remain live until the array has copied them.
    unsafe {
        let ids: Vec<_> = selected.ids.iter().map(|p| p.0.cast_const()).collect();
        let array = SHCreateShellItemArrayFromIDLists(&ids)?;
        let op = operation(h, true)?;
        op.DeleteItems(&array)?;
        perform(&op)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};

    #[test]
    fn paste_rejects_replaced_directory_before_accessing_clipboard() -> Result<()> {
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.path();
        let dst = root.join("目标");
        fs::create_dir(&dst).unwrap();
        let id = directory_identity(&dst)?;
        id.check_directory(&dst)?;
        fs::rename(&dst, root.join("old")).unwrap();
        fs::create_dir(&dst).unwrap();
        assert!(id.check_directory(&dst).is_err());
        Ok(())
    }

    #[test]
    fn replacement_during_confirmation_is_rejected() -> Result<()> {
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.path();
        let path = root.join("同名.txt");
        fs::write(&path, "original").unwrap();
        let expected = identity(&path)?;
        expected.check(&path)?;
        fs::rename(&path, root.join("original.txt")).unwrap();
        fs::write(&path, "replacement").unwrap();
        assert!(expected.check(&path).is_err());
        assert!(rename(HWND::default(), &path, "new.txt", &expected).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        Ok(())
    }

    #[test]
    fn shell_selection_and_drag_negotiation() -> Result<()> {
        let _ole = Ole::start()?;
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.path();
        let dest = root.join("destination");
        fs::create_dir(&dest).unwrap();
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
        Ok(())
    }

    #[test]
    fn local_shell_drop_and_rename() -> Result<()> {
        let _ole = Ole::start()?;
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.path();
        let dest = root.join("out");
        fs::create_dir(&dest).unwrap();
        let h = HWND::default();
        let source = root.join("sample.txt");
        fs::write(&source, b"original").unwrap();
        let occupied = root.join("occupied.txt");
        fs::write(&occupied, b"keep").unwrap();
        let id = identity(&source)?;
        for bad in [
            "..",
            "NUL.txt",
            "../outside",
            "name:stream",
            "occupied.txt",
            "file.",
        ] {
            assert!(rename(h, &source, bad, &id).is_err());
        }
        assert_eq!(fs::read(occupied).unwrap(), b"keep");
        rename(h, &source, "测试.txt", &id)?;
        assert!(!source.exists());
        assert_eq!(fs::read(root.join("测试.txt")).unwrap(), b"original");
        for (name, key, expected) in [
            ("copy.txt", MK_CONTROL, DROPEFFECT_COPY),
            ("move.txt", MK_SHIFT, DROPEFFECT_MOVE),
            ("link.txt", MK_CONTROL | MK_SHIFT, DROPEFFECT_LINK),
        ] {
            let src = root.join(name);
            fs::write(&src, name).unwrap();
            let data: IDataObject = Selected::new(std::slice::from_ref(&src))?.object(h)?;
            let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
            let mut effect = allowed;
            // SAFETY: test STA owns both objects. Use only new test files and
            // an isolated target. Shell may complete the transfer asynchronously.
            unsafe {
                let target: IDropTarget = folder(&dest)?.CreateViewObject(h)?;
                target.DragEnter(&data, key | MK_LBUTTON, POINTL::default(), &mut effect)?;
                assert_eq!(effect, expected);
                effect = allowed;
                target.DragOver(key | MK_LBUTTON, POINTL::default(), &mut effect)?;
                assert_eq!(effect, expected);
                effect = allowed;
                target.Drop(&data, key, POINTL::default(), &mut effect)?;
            }
            let done = || {
                if expected == DROPEFFECT_LINK {
                    fs::read_dir(&dest).unwrap().flatten().any(|f| {
                        f.path().extension().is_some_and(|e| e == "lnk")
                            && f.metadata().unwrap().len() > 0
                    })
                } else {
                    fs::read(dest.join(name)).is_ok_and(|bytes| bytes == name.as_bytes())
                }
            };
            for _ in 0..150 {
                if done() && src.exists() == (expected != DROPEFFECT_MOVE) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(done(), "no destination for {name}");
            assert_eq!(src.exists(), expected != DROPEFFECT_MOVE);
        }
        Ok(())
    }

    #[test]
    fn case_only_rename_keeps_the_same_file() -> Result<()> {
        let _ole = Ole::start()?;
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.path();
        let source = root.join("Case.txt");
        fs::write(&source, b"case").unwrap();
        let occupied = root.join("unrelated.txt");
        fs::write(&occupied, b"keep").unwrap();
        // Exercise the final filesystem call independently of the metadata precheck.
        assert!(move_without_replace(&source, &occupied).is_err());
        assert_eq!(fs::read(&occupied).unwrap(), b"keep");
        assert_eq!(fs::read(&source).unwrap(), b"case");
        fs::remove_file(occupied).unwrap();
        let id = identity(&source)?;
        rename(HWND::default(), &source, "CASE.txt", &id)?;
        let names = fs::read_dir(root)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect::<Vec<_>>();
        assert_eq!(names, vec![std::ffi::OsString::from("CASE.txt")]);
        assert_eq!(fs::read(root.join("CASE.txt")).unwrap(), b"case");
        Ok(())
    }
}

#[cfg(test)]
mod lifecycle {
    use super::*;
    use crate::shell::Decoder;
    use desktop_tiles::Window;

    unsafe extern "system" fn test_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: forward the original User32 callback unchanged. No Rust user code.
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    fn apartment() -> Result<APTTYPE> {
        let mut kind = APTTYPE::default();
        let mut qualifier = APTTYPEQUALIFIER::default();
        // SAFETY: both output values are stack locals. Query only this thread.
        unsafe {
            CoGetApartmentType(&mut kind, &mut qualifier)?;
        }
        Ok(kind)
    }

    #[test]
    fn icon_decoder_balances_mta_on_worker_exit() {
        std::thread::spawn(|| {
            assert_eq!(apartment().unwrap_err().code(), CO_E_NOTINITIALIZED);
            let decoder = Decoder::new().unwrap();
            assert_eq!(apartment().unwrap(), APTTYPE_MTA);
            drop(decoder);
            assert_eq!(apartment().unwrap_err().code(), CO_E_NOTINITIALIZED);
        })
        .join()
        .unwrap();
    }

    fn check_registration() -> Result<()> {
        assert_eq!(apartment().unwrap_err().code(), CO_E_NOTINITIALIZED);
        let ole = Ole::start()?;
        assert!(matches!(apartment()?, APTTYPE_MAINSTA | APTTYPE_STA));
        let nested = Ole::start()?;
        drop(nested);
        // SAFETY: static class, forwarding callback, no borrowed window data.
        // Keep this test window hidden and release all targets on this STA.
        let win = unsafe {
            Window::create(
                w!("DesktopTiles.OleLifetimeTest"),
                w!("Test"),
                Some(test_proc),
                RECT::default(),
                WINDOW_EX_STYLE::default(),
                WNDCLASS_STYLES::default(),
            )?
        };
        let path = std::env::current_dir().unwrap();
        for _ in 0..64 {
            let guard = Target::register(win.handle(), &path)?;
            let duplicate = Target::register(win.handle(), &path);
            assert!(matches!(duplicate, Err(e) if e.code() == DRAGDROP_E_ALREADYREGISTERED));
            drop(guard);
            // SAFETY: a second revoke on our live hidden window must report
            // that the previous guard has already unregistered the target.
            let result = unsafe { RevokeDragDrop(win.handle()) };
            assert_eq!(result.unwrap_err().code(), DRAGDROP_E_NOTREGISTERED);
        }
        drop(win);
        drop(ole);
        assert_eq!(apartment().unwrap_err().code(), CO_E_NOTINITIALIZED);
        Ok(())
    }

    #[test]
    fn revoke_before_window_destruction_and_uninitialize_sta() {
        std::thread::spawn(|| check_registration().unwrap())
            .join()
            .unwrap();
    }
}
