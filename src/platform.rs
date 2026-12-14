use std::{
    ffi::OsStr,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    sync::mpsc::Sender,
};
use windows::{
    Win32::{Foundation::*, System::Ole::*, UI::WindowsAndMessaging::*},
    core::*,
};
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
pub fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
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
pub fn singleton() -> Result<Option<OwnedHandle>> {
    // SAFETY: CreateMutex returns a new owned handle even for an existing named object.
    unsafe {
        let h = windows::Win32::System::Threading::CreateMutexW(
            None,
            false,
            w!("Local\\DesktopTiles.v1"),
        )?;
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let owned = OwnedHandle::from_raw_handle(h.0);
        Ok((!exists).then_some(owned))
    }
}
pub const UPDATE: u32 = WM_APP + 1;
pub const ICON: u32 = WM_APP + 2;
pub struct Notify<T> {
    to: usize,
    msg: u32,
    tx: Sender<T>,
}
impl<T> Notify<T> {
    pub fn new(h: HWND, msg: u32, tx: Sender<T>) -> Self {
        Self {
            to: h.0 as usize,
            msg,
            tx,
        }
    }
    pub fn send(&self, item: T) {
        if self.tx.send(item).is_ok() {
            // SAFETY: numeric destination is only used to post a wakeup, no borrowed data crosses threads.
            unsafe {
                let _ = PostMessageW(Some(HWND(self.to as _)), self.msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}
pub fn alert(h: Option<HWND>, s: &str) {
    // SAFETY: text lives through the synchronous call. Owner is borrowed.
    unsafe {
        MessageBoxW(
            h,
            PCWSTR(wide(s).as_ptr()),
            w!("DesktopTiles"),
            MB_OK | MB_ICONWARNING,
        );
    }
}
