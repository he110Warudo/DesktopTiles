//! Win32 lifetime boundary for asynchronous directory notifications.
//! One outstanding read per handle. Only the watcher thread owns the requests.
use std::{
    cell::UnsafeCell,
    ffi::OsString,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::*, Threading::*},
    },
    core::*,
};

pub fn handle(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}
pub fn event(manual: bool) -> Result<OwnedHandle> {
    // SAFETY: unique unnamed event. The owned wrapper closes it exactly once.
    unsafe {
        Ok(OwnedHandle::from_raw_handle(
            CreateEventW(None, manual, false, None)?.0,
        ))
    }
}
pub fn wake(h: &OwnedHandle) -> Result<()> {
    // SAFETY: the sender retains a live reference to the command event.
    unsafe { SetEvent(handle(h)) }
}
pub enum Ready {
    Command,
    Timer,
    Watch(usize),
}
pub fn wait(signal: &OwnedHandle, events: &[&Watch], timeout: u32) -> Result<Ready> {
    let mut handles = Vec::with_capacity(events.len() + 1);
    handles.push(handle(signal));
    handles.extend(events.iter().map(|w| handle(&w.event)));
    if handles.len() > 64 {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: borrowed threadsafe command event plus distinct live per-read events,
    // no other thread may close any handle for the duration of this wait.
    let result = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
    match result {
        WAIT_TIMEOUT => Ok(Ready::Timer),
        WAIT_OBJECT_0 => Ok(Ready::Command),
        WAIT_FAILED => Err(Error::from_thread()),
        n if (n.0 as usize) < handles.len() => Ok(Ready::Watch(n.0 as usize - 1)),
        _ => Err(E_UNEXPECTED.into()),
    }
}
struct Request {
    over: OVERLAPPED,
    // FILE_NOTIFY_INFORMATION requires DWORD alignment.
    data: [u32; 8192],
}
pub struct Watch {
    directory: OwnedHandle,
    event: OwnedHandle,
    request: Box<UnsafeCell<Request>>,
    pending: bool,
    filter: FILE_NOTIFY_CHANGE,
    capacity: u32,
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}
impl Watch {
    pub fn new(path: &Path, parent: bool, capacity: u32) -> Result<Self> {
        if !(64..=32768).contains(&capacity) || !capacity.is_multiple_of(4) {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: local directory validated by the caller. No inheritance,
        // no traversal of the final reparse point, and no write access.
        let directory = unsafe {
            let file = CreateFileW(
                PCWSTR(wide(path).as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )?;
            OwnedHandle::from_raw_handle(file.0)
        };
        let mut filter = FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_SECURITY;
        if !parent {
            filter |= FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_CREATION;
        }
        let mut watch = Self {
            directory,
            event: event(true)?,
            pending: false,
            filter,
            capacity,
            request: Box::new(UnsafeCell::new(Request {
                over: OVERLAPPED::default(),
                data: [0; 8192],
            })),
        };
        watch.arm()?;
        Ok(watch)
    }
    fn arm(&mut self) -> Result<()> {
        if self.pending {
            return Err(E_UNEXPECTED.into());
        }
        let ptr = self.request.get();
        // SAFETY: stable allocation behind UnsafeCell. The previous request has
        // completed. Only Windows may access these fields until completion. The
        // validated length is in bytes, no larger than the aligned array.
        unsafe {
            ResetEvent(handle(&self.event))?;
            (*ptr).over = OVERLAPPED {
                hEvent: handle(&self.event),
                ..Default::default()
            };
            ReadDirectoryChangesW(
                handle(&self.directory),
                (&raw mut (*ptr).data).cast(),
                self.capacity,
                false,
                self.filter,
                None,
                Some(&raw mut (*ptr).over),
                None,
            )?;
        }
        self.pending = true;
        Ok(())
    }
    /// None means the kernel discarded records. The caller must reconcile from disk.
    pub fn complete(&mut self) -> Result<Option<Vec<Change>>> {
        if !self.pending {
            return Err(E_UNEXPECTED.into());
        }
        let ptr = self.request.get();
        let mut bytes = 0;
        // SAFETY: the signalled event belongs to this request. Wait for the I/O
        // result before forming a reference to the buffer or reusing OVERLAPPED.
        let result = unsafe {
            GetOverlappedResult(
                handle(&self.directory),
                &raw const (*ptr).over,
                &mut bytes,
                true,
            )
        };
        self.pending = false;
        let changes = match result {
            Err(e) if e.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => None,
            Err(e) => return Err(e),
            Ok(()) if bytes == 0 || bytes > self.capacity => None,
            Ok(()) => {
                // SAFETY: completed I/O, initialized and range-checked bytes.
                // parse copies all names before the backing storage is reused.
                let data = unsafe {
                    std::slice::from_raw_parts(
                        (&raw const (*ptr).data).cast::<u8>(),
                        bytes as usize,
                    )
                };
                parse(data)
            }
        };
        self.arm()?;
        Ok(changes)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if self.pending {
            let ptr = self.request.get();
            // SAFETY: cancellation only requests completion. Even ERROR_NOT_FOUND
            // can mean the read just completed. Drain it before freeing the buffer,
            // OVERLAPPED, event or directory. No other thread closes these handles.
            unsafe {
                let over = &raw const (*ptr).over;
                let mut n = 0;
                let _ = CancelIoEx(handle(&self.directory), Some(over));
                let _ = GetOverlappedResult(handle(&self.directory), over, &mut n, true);
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub name: OsString,
    pub remove: bool,
}
fn parse(mut data: &[u8]) -> Option<Vec<Change>> {
    let mut result = Vec::new();
    loop {
        let next = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
        let action = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
        let len = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) as usize;
        if !(1..=5).contains(&action) || len == 0 || !len.is_multiple_of(2) {
            return None;
        }
        let end = 12usize.checked_add(len)?;
        let raw: Vec<_> = data
            .get(12..end)?
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        if raw == [46]
            || raw == [46, 46]
            || raw.iter().any(|&c| matches!(c, 0 | 42 | 47 | 58 | 63 | 92))
        {
            return None;
        }
        result.push(Change {
            name: OsString::from_wide(&raw),
            remove: matches!(action, 2 | 4),
        });
        if next == 0 {
            return Some(result);
        }
        if next < end || !next.is_multiple_of(4) {
            return None;
        }
        data = data.get(next..)?;
    }
}

struct Find(HANDLE);
impl Drop for Find {
    fn drop(&mut self) {
        // SAFETY: FindFirstFileW succeeded. This handle requires FindClose.
        unsafe {
            let _ = FindClose(self.0);
        }
    }
}
/// Read the directory record without following a symlink or reading file contents.
pub fn lookup(path: &Path) -> Result<Option<(OsString, WIN32_FIND_DATAW)>> {
    let mut record = WIN32_FIND_DATAW::default();
    // SAFETY: the filename is one validated leaf without wildcard syntax. The
    // local output record is filled synchronously, the search handle is scoped.
    let result = unsafe { FindFirstFileW(PCWSTR(wide(path).as_ptr()), &mut record) };
    let _guard = match result {
        Ok(h) => Find(h),
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = record
        .cFileName
        .iter()
        .position(|&n| n == 0)
        .ok_or(E_UNEXPECTED)?;
    Ok(Some((
        OsString::from_wide(&record.cFileName[..len]),
        record,
    )))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn record(action: u32, name: &str) -> Vec<u8> {
        let mut buf = vec![0; 4];
        buf.extend_from_slice(&action.to_le_bytes());
        buf.extend_from_slice(&((name.encode_utf16().count() * 2) as u32).to_le_bytes());
        buf.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        buf
    }
    #[test]
    fn rename_records_and_malformed_packets() {
        let mut old = record(4, "原名");
        old[..4].copy_from_slice(&16u32.to_le_bytes());
        old.extend_from_slice(&record(5, "新名😀"));
        assert_eq!(
            parse(&old),
            Some(vec![
                Change {
                    name: "原名".into(),
                    remove: true
                },
                Change {
                    name: "新名😀".into(),
                    remove: false
                }
            ])
        );
        for bad in [
            vec![],
            vec![0; 12],
            record(8, "x"),
            record(1, ".."),
            record(1, "*"),
            record(2, "a/b"),
            old[..18].to_vec(),
        ] {
            assert!(parse(&bad).is_none());
        }
        old[0] = 4;
        assert!(parse(&old).is_none());
    }
}
