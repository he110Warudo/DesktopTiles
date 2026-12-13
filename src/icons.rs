use crate::{
    model::{Cache, Entry},
    platform::{Notify, wide},
    shell,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, Imaging::*},
        Storage::FileSystem::*,
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

#[derive(Hash, PartialEq, Eq, Clone)]
pub enum Key {
    Folder,
    Type(String),
    File(PathBuf, u64, bool),
}
impl Key {
    pub fn for_item(dir: &Path, e: &Entry, thumbnails: bool) -> Self {
        if e.dir {
            return Self::Folder;
        }
        let thumb = thumbnails
            && matches!(
                e.ext.as_str(),
                "jpg" | "jpeg" | "png" | "bmp" | "webp" | "gif" | "tiff"
            );
        if !e.restricted && (thumb || matches!(e.ext.as_str(), "exe" | "ico" | "lnk")) {
            Self::File(dir.join(&e.name), e.modified, thumb)
        } else {
            Self::Type(e.ext.clone())
        }
    }
}
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}
pub type Loaded = (Key, Option<Pixels>);
pub struct Icons {
    cache: Cache<Key, Option<Pixels>>,
    pending: HashSet<Key>,
    tx: SyncSender<Key>,
    rx: Receiver<Loaded>,
}
impl Icons {
    pub fn start(h: HWND) -> std::io::Result<Self> {
        let (tx, requests) = mpsc::sync_channel::<Key>(96);
        let (send, rx) = mpsc::channel();
        let out = Notify::new(h, crate::platform::ICON, send);
        thread::Builder::new()
            .name("shell-images".into())
            .spawn(move || {
                // SAFETY: worker owns its MTA. WIC and shell objects die before uninitialization.
                unsafe {
                    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                        return;
                    }
                    if let Ok(factory) = CoCreateInstance::<_, IWICImagingFactory>(
                        &CLSID_WICImagingFactory,
                        None,
                        CLSCTX_INPROC_SERVER,
                    ) {
                        for key in requests {
                            let image = load(&factory, &key).ok();
                            out.send((key, image));
                        }
                    }
                    CoUninitialize();
                }
            })?;
        Ok(Self {
            cache: Cache::new(192),
            pending: HashSet::new(),
            tx,
            rx,
        })
    }
    pub fn receive(&mut self) -> HashSet<Key> {
        let mut finished = HashSet::new();
        while let Ok((k, p)) = self.rx.try_recv() {
            self.pending.remove(&k);
            finished.insert(k.clone());
            self.cache.insert(k, p);
        }
        finished
    }
    pub fn get(&mut self, k: &Key) -> Option<&Pixels> {
        if self.cache.get(k).is_none()
            && !self.pending.contains(k)
            && self.tx.try_send(k.clone()).is_ok()
        {
            self.pending.insert(k.clone());
        }
        self.cache.get(k)?.as_ref()
    }
}
struct Icon(HICON);
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: SHGFI_ICON returned a caller-owned HICON.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}
struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: caller owns the GetImage bitmap, never selected into a DC.
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
fn load(factory: &IWICImagingFactory, k: &Key) -> Result<Pixels> {
    // SAFETY: only ordinary local files use a real path. The WIC factory copies GDI inputs.
    unsafe {
        if let Key::File(path, _, thumb) = k {
            let attrs = GetFileAttributesW(PCWSTR(wide(path).as_ptr()));
            if attrs
                & (FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
                    | FILE_ATTRIBUTE_REPARSE_POINT)
                    .0
                == 0
                && let Ok(item) = shell::item(path)
                && let Ok(image) = item.cast::<IShellItemImageFactory>()
                && let Ok(bmp) = image.GetImage(
                    SIZE { cx: 96, cy: 96 },
                    if *thumb {
                        SIIGBF_RESIZETOFIT
                    } else {
                        SIIGBF_ICONONLY
                    },
                )
            {
                let bmp = Bitmap(bmp);
                if let Ok(source) =
                    factory.CreateBitmapFromHBITMAP(bmp.0, HPALETTE::default(), WICBitmapUseAlpha)
                    && let Ok(decoded) = pixels(factory, &source)
                {
                    return Ok(decoded);
                }
            }
        }
        let (fake, attrs) = match k {
            Key::Folder => ("folder".into(), FILE_ATTRIBUTE_DIRECTORY),
            Key::Type(ext) => (format!("file.{ext}"), FILE_ATTRIBUTE_NORMAL),
            Key::File(path, ..) => (
                format!(
                    "file.{}",
                    path.extension().unwrap_or_default().to_string_lossy()
                ),
                FILE_ATTRIBUTE_NORMAL,
            ),
        };
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(wide(fake).as_ptr()),
            attrs,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as _,
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
        );
        if ok == 0 || info.hIcon.is_invalid() {
            return Err(E_FAIL.into());
        }
        let icon = Icon(info.hIcon);
        let source = factory.CreateBitmapFromHICON(icon.0)?;
        pixels(factory, &source)
    }
}
fn pixels(factory: &IWICImagingFactory, source: &IWICBitmap) -> Result<Pixels> {
    // SAFETY: cap dimensions before allocation and pass the exact premultiplied BGRA stride.
    unsafe {
        let conv = factory.CreateFormatConverter()?;
        conv.Initialize(
            source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > 128 || h > 128 {
            return Err(E_FAIL.into());
        }
        let mut data = vec![0; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
        Ok(Pixels { w, h, data })
    }
}
