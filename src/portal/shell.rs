//! Shell UI and icon extraction. No COM interface leaves its creating thread.
use crate::model::{IconKey, Problem};
use std::{
    ffi::{OsStr, OsString},
    marker::PhantomData,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf, Prefix},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Imaging::*,
        Storage::FileSystem::*,
        System::{Com::*, WindowsProgramming::*},
        UI::{
            Controls::{IImageList, ILD_TRANSPARENT},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

pub const RESTRICTED: u32 = FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
    | FILE_ATTRIBUTE_REPARSE_POINT.0;
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
pub struct Apartment(PhantomData<Rc<()>>);
impl Apartment {
    pub fn start(model: COINIT) -> Result<Self> {
        // SAFETY: one balanced COM reference on this thread, including S_FALSE.
        // The Rc marker prevents moving the guard across threads.
        unsafe {
            CoInitializeEx(None, model | COINIT_DISABLE_OLE1DDE).ok()?;
        }
        Ok(Self(PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: successfully initialized on this same thread. Local COM objects drop first.
        unsafe { CoUninitialize() }
    }
}
struct OwnedName(PWSTR);
impl Drop for OwnedName {
    fn drop(&mut self) {
        // SAFETY: IShellItem::GetDisplayName transferred one task-allocator string.
        unsafe {
            CoTaskMemFree(Some(self.0.0.cast()));
        }
    }
}
pub fn pick(owner: HWND) -> Result<Option<PathBuf>> {
    // SAFETY: UI STA, live owner and local COM references. Copy the Unicode name
    // before releasing the task allocation, including on early return.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()?
                | FOS_PICKFOLDERS
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST
                | FOS_DONTADDTORECENT
                | FOS_NOCHANGEDIR,
        )?;
        dialog.SetTitle(w!("选择要显示的本地文件夹"))?;
        if let Err(e) = dialog.Show(Some(owner)) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(e);
        }
        let name = OwnedName(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?);
        Ok(Some(PathBuf::from(OsString::from_wide(name.0.as_wide()))))
    }
}
fn attributes(path: &Path) -> std::result::Result<u32, Problem> {
    let path = wide(path);
    // SAFETY: checked absolute path and a terminated buffer live throughout the call.
    let attrs = unsafe { GetFileAttributesW(PCWSTR(path.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        Err(std::io::Error::last_os_error().into())
    } else {
        Ok(attrs)
    }
}
pub fn validate_directory(path: &Path) -> std::result::Result<(), Problem> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(Problem::Unsupported);
    };
    if !matches!(prefix.kind(), Prefix::Disk(_)) || parts.next() != Some(Component::RootDir) {
        return Err(Problem::Unsupported);
    }
    let mut part = PathBuf::from(prefix.as_os_str());
    part.push(r"\");
    // SAFETY: ask for the type of an absolute drive root, never pass UNC or device paths.
    let drive = unsafe { GetDriveTypeW(PCWSTR(wide(&part).as_ptr())) };
    match drive {
        DRIVE_REMOVABLE | DRIVE_FIXED | DRIVE_RAMDISK | DRIVE_CDROM => (),
        DRIVE_REMOTE => return Err(Problem::Unsupported),
        _ => return Err(Problem::Unavailable),
    }
    for segment in parts {
        let Component::Normal(name) = segment else {
            return Err(Problem::Unsupported);
        };
        // Rust and legacy Shell APIs can resolve trailing dots/spaces differently.
        if matches!(name.as_encoded_bytes().last(), Some(b'.' | b' '))
            || name
                .as_encoded_bytes()
                .iter()
                .any(|b| matches!(*b, 0 | b':'))
        {
            return Err(Problem::Unsupported);
        }
        part.push(name);
        let attrs = attributes(&part)?;
        if attrs & RESTRICTED != 0 {
            return Err(Problem::Unsupported);
        }
        if attrs & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
            return Err(Problem::Missing);
        }
    }
    Ok(())
}
pub fn open(path: &Path) -> Result<()> {
    if path
        .file_name()
        .is_none_or(|n| matches!(n.as_encoded_bytes().last(), Some(b'.' | b' ')))
    {
        return Err(E_INVALIDARG.into());
    }
    let _com = Apartment::start(COINIT_APARTMENTTHREADED)?;
    let parent = path.parent().ok_or(E_INVALIDARG)?;
    validate_directory(parent).map_err(|_| Error::from(E_ACCESSDENIED))?;
    let flags = attributes(path).map_err(|_| Error::from(E_FAIL))?;
    if flags & RESTRICTED != 0 {
        return Err(E_ACCESSDENIED.into());
    }
    let wide = wide(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        lpFile: PCWSTR(wide.as_ptr()),
        fMask: SEE_MASK_NOASYNC,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: only explicit double-clicks on one exact enumerated absolute path.
    // No parameters, verb override or process handle. The worker STA stays alive
    // through synchronous Shell dispatch, preserving the OS's normal user prompts.
    unsafe { ShellExecuteExW(&mut info) }
}

pub struct Pixels {
    pub size: (u32, u32),
    pub bytes: Vec<u8>,
}
struct Icon(HICON);
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: IImageList::GetIcon and SHGFI_ICON both return caller-owned icons.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}
pub struct Decoder {
    wic: IWICImagingFactory,
    list: Option<IImageList>,
    _com: Apartment,
}
impl Decoder {
    pub fn new() -> Result<Self> {
        let com = Apartment::start(COINIT_MULTITHREADED)?;
        // SAFETY: the worker keeps all COM objects on its MTA and releases them
        // before the apartment. A missing extra-large image list has a fallback.
        unsafe {
            Ok(Self {
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                list: SHGetImageList(SHIL_EXTRALARGE as i32).ok(),
                _com: com,
            })
        }
    }
    fn icon(&self, key: &IconKey) -> Result<Icon> {
        let (name, attrs, use_attrs) = match key {
            IconKey::Folder => (wide("folder"), FILE_ATTRIBUTE_DIRECTORY, true),
            IconKey::Type(ext) => (wide(format!("file.{ext}")), FILE_ATTRIBUTE_NORMAL, true),
            IconKey::Local(p, _) => {
                if p.parent()
                    .is_some_and(|dir| validate_directory(dir).is_ok())
                    && attributes(p).is_ok_and(|a| a & RESTRICTED == 0)
                {
                    (wide(p), FILE_ATTRIBUTE_NORMAL, false)
                } else {
                    let ext = p.extension().unwrap_or_default().to_string_lossy();
                    (wide(format!("file.{ext}")), FILE_ATTRIBUTE_NORMAL, true)
                }
            }
        };
        let flags = if use_attrs {
            SHGFI_USEFILEATTRIBUTES
        } else {
            SHGFI_FLAGS(0)
        };
        let mut info = SHFILEINFOW::default();
        let cb = size_of::<SHFILEINFOW>() as u32;
        // SAFETY: native buffers are valid for the calls. The system image list
        // returned by SHGetFileInfoW is borrowed. Only the extracted HICON is owned.
        unsafe {
            if let Some(list) = &self.list
                && SHGetFileInfoW(
                    PCWSTR(name.as_ptr()),
                    attrs,
                    Some(&mut info),
                    cb,
                    flags | SHGFI_SYSICONINDEX,
                ) != 0
                && let Ok(icon) = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0)
            {
                return Ok(Icon(icon));
            }
            if SHGetFileInfoW(
                PCWSTR(name.as_ptr()),
                attrs,
                Some(&mut info),
                cb,
                flags | SHGFI_ICON | SHGFI_LARGEICON,
            ) == 0
                || info.hIcon.is_invalid()
            {
                return Err(E_FAIL.into());
            }
            Ok(Icon(info.hIcon))
        }
    }
    pub fn decode(&self, key: &IconKey) -> Result<Pixels> {
        let icon = self.icon(key)?;
        // SAFETY: icon lives until WIC copies it. Cap dimensions before allocation,
        // convert to premultiplied BGRA and copy exactly stride * height bytes.
        unsafe {
            let src = self.wic.CreateBitmapFromHICON(icon.0)?;
            let converter = self.wic.CreateFormatConverter()?;
            converter.Initialize(
                &src,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut w, mut h) = (0, 0);
            converter.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 || w > 128 || h > 128 {
                return Err(E_FAIL.into());
            }
            let mut bytes = vec![0; (w * h * 4) as usize];
            converter.CopyPixels(std::ptr::null(), w * 4, &mut bytes)?;
            Ok(Pixels {
                size: (w, h),
                bytes,
            })
        }
    }
}
