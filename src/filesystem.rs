use crate::{
    model::{Entry, Items},
    platform::{Notify, raw, wide},
};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs, io,
    os::windows::{
        ffi::OsStringExt,
        fs::MetadataExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    sync::{
        Arc,
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::*, Threading::*, WindowsProgramming::DRIVE_REMOTE},
    },
    core::PCWSTR,
};

const RECALL: u32 = FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
pub fn local(path: &Path) -> bool {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return false;
    };
    if !matches!(prefix.kind(), Prefix::Disk(_)) || parts.next() != Some(Component::RootDir) {
        return false;
    }
    let mut p = PathBuf::from(prefix.as_os_str());
    p.push(r"\");
    // SAFETY: only absolute drive paths, NUL-terminated inputs live through each query. No handle retained.
    unsafe {
        if GetDriveTypeW(PCWSTR(wide(&p).as_ptr())) == DRIVE_REMOTE {
            return false;
        }
        for part in parts {
            let Component::Normal(name) = part else {
                return false;
            };
            if matches!(name.as_encoded_bytes().last(), Some(b'.' | b' '))
                || name
                    .as_encoded_bytes()
                    .iter()
                    .any(|b| matches!(*b, 0 | b':'))
            {
                return false;
            }
            p.push(name);
            let a = GetFileAttributesW(PCWSTR(wide(&p).as_ptr()));
            if a == INVALID_FILE_ATTRIBUTES
                || a & (RECALL | FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
                || a & FILE_ATTRIBUTE_DIRECTORY.0 == 0
            {
                return false;
            }
        }
    }
    true
}
fn entry(name: OsString, m: fs::Metadata) -> Arc<Entry> {
    let attrs = m.file_attributes();
    let label = name.to_string_lossy().into_owned();
    let ext = Path::new(&name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    Arc::new(Entry {
        name,
        ext,
        folded: label.to_lowercase(),
        label,
        dir: m.is_dir(),
        hidden: attrs & FILE_ATTRIBUTE_HIDDEN.0 != 0,
        restricted: attrs & (RECALL | FILE_ATTRIBUTE_REPARSE_POINT.0) != 0,
        size: m.file_size(),
        modified: m.last_write_time(),
    })
}
type Index = HashMap<OsString, Arc<Entry>>;
fn scan(dir: &Path) -> io::Result<Index> {
    let mut map = Index::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        if let Ok(m) = item.metadata() {
            let name = item.file_name();
            map.insert(name.clone(), entry(name, m));
        }
    }
    Ok(map)
}
// FILE_NOTIFY_INFORMATION has a 12-byte header followed by an unaligned, non-NUL UTF-16 name.
// Reconcile final state for both sides of a rename, including split notifications.
fn changed(mut data: &[u8], names: &mut HashMap<OsString, bool>) -> Option<()> {
    loop {
        let next = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
        let len = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) as usize;
        if len == 0 || !len.is_multiple_of(2) {
            return None;
        }
        let raw: Vec<_> = data
            .get(12..12 + len)?
            .chunks_exact(2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .collect();
        if raw.iter().any(|x| matches!(x, 0 | 47 | 92 | 58)) || raw == [46] || raw == [46, 46] {
            return None;
        }
        let action = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
        if !(1..=5).contains(&action) {
            return None;
        }
        names.insert(OsString::from_wide(&raw), matches!(action, 2 | 4));
        if next == 0 {
            return Some(());
        }
        if next < 12 + len {
            return None;
        }
        data = data.get(next..)?;
    }
}
fn event(manual: bool) -> io::Result<OwnedHandle> {
    // SAFETY: CreateEventW yields a unique handle, transferred to OwnedHandle exactly once.
    unsafe {
        Ok(OwnedHandle::from_raw_handle(
            CreateEventW(None, manual, false, None)?.0,
        ))
    }
}
type NotifyBuffer = [u32; 8192];
struct Io {
    over: OVERLAPPED,
    buf: NotifyBuffer,
}
struct Watch {
    dir: OwnedHandle,
    signal: OwnedHandle,
    io: Box<std::cell::UnsafeCell<Io>>,
    pending: bool,
    parent: bool,
}
impl Watch {
    fn open(path: &Path, parent: bool) -> io::Result<Self> {
        // SAFETY: new directory handle owned here. The boxed buffer and OVERLAPPED stay pinned by
        // ownership until completion or a synchronous cancellation in Drop.
        unsafe {
            let dir = OwnedHandle::from_raw_handle(
                CreateFileW(
                    PCWSTR(wide(path).as_ptr()),
                    FILE_LIST_DIRECTORY.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_BACKUP_SEMANTICS
                        | FILE_FLAG_OVERLAPPED
                        | FILE_FLAG_OPEN_REPARSE_POINT,
                    None,
                )?
                .0,
            );
            let signal = event(true)?;
            let io = Box::new(std::cell::UnsafeCell::new(Io {
                over: OVERLAPPED {
                    hEvent: raw(&signal),
                    ..Default::default()
                },
                buf: [0; 8192],
            }));
            let mut watch = Self {
                dir,
                signal,
                io,
                pending: false,
                parent,
            };
            watch.arm()?;
            Ok(watch)
        }
    }
    fn arm(&mut self) -> io::Result<()> {
        if self.pending {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        // SAFETY: no operation in flight. Only the kernel accesses the allocation until finish.
        unsafe {
            ResetEvent(raw(&self.signal))?;
            (*self.io.get()).over = OVERLAPPED {
                hEvent: raw(&self.signal),
                ..Default::default()
            };
            ReadDirectoryChangesW(
                raw(&self.dir),
                (&raw mut (*self.io.get()).buf).cast(),
                size_of::<NotifyBuffer>() as u32,
                false,
                if self.parent {
                    FILE_NOTIFY_CHANGE_DIR_NAME
                        | FILE_NOTIFY_CHANGE_SECURITY
                        | FILE_NOTIFY_CHANGE_ATTRIBUTES
                } else {
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_DIR_NAME
                        | FILE_NOTIFY_CHANGE_ATTRIBUTES
                        | FILE_NOTIFY_CHANGE_SIZE
                        | FILE_NOTIFY_CHANGE_LAST_WRITE
                        | FILE_NOTIFY_CHANGE_SECURITY
                },
                None,
                Some(&raw mut (*self.io.get()).over),
                None,
            )?;
            self.pending = true;
        }
        Ok(())
    }
    fn finish(&mut self, names: &mut HashMap<OsString, bool>) -> io::Result<bool> {
        let mut n = 0;
        // SAFETY: wait through completion before reading the kernel-reported byte range.
        let result = unsafe {
            GetOverlappedResult(
                raw(&self.dir),
                &raw const (*self.io.get()).over,
                &mut n,
                true,
            )
        };
        self.pending = false;
        result?;
        // SAFETY: successful completion and bounded length, buffer remains owned until rearm.
        let data = unsafe {
            std::slice::from_raw_parts(
                (*self.io.get()).buf.as_ptr().cast(),
                (n as usize).min(size_of::<NotifyBuffer>()),
            )
        };
        let full = changed(data, names).is_none();
        self.arm()?;
        Ok(full)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if self.pending {
            // SAFETY: cancellation is asynchronous. Drain even if CancelIoEx lost the completion race.
            unsafe {
                let mut n = 0;
                let over = &raw const (*self.io.get()).over;
                let _ = CancelIoEx(raw(&self.dir), Some(over));
                let _ = GetOverlappedResult(raw(&self.dir), over, &mut n, true);
            }
        }
    }
}

pub struct Snapshot {
    pub path: PathBuf,
    pub items: Items,
    pub error: Option<String>,
    pub live: bool,
}
struct Source {
    path: PathBuf,
    watch: Option<Watch>,
    parent: Option<Watch>,
    items: Index,
    names: HashMap<OsString, bool>,
    full: bool,
    due: Option<Instant>,
}
impl Source {
    fn start(path: PathBuf, out: &Notify<Snapshot>) -> Self {
        let mut s = Self {
            parent: path
                .parent()
                .filter(|p| local(p))
                .and_then(|p| Watch::open(p, true).ok()),
            path,
            watch: None,
            items: Index::new(),
            names: HashMap::new(),
            full: true,
            due: None,
        };
        s.publish(out);
        s
    }
    fn update(&mut self) -> io::Result<()> {
        if !local(&self.path) {
            return Err(io::Error::other("目录不可用，或不是普通本地目录"));
        }
        if self.watch.is_none() {
            self.watch = Watch::open(&self.path, false).ok();
            self.full = true;
        }
        if self.full {
            self.items = scan(&self.path)?;
        } else {
            for (name, deleted) in self.names.drain() {
                // The old spelling can still resolve after a case-only rename on NTFS.
                if deleted {
                    self.items.remove(&name);
                    continue;
                }
                let path = self.path.join(&name);
                if let Ok(m) = fs::symlink_metadata(path) {
                    self.items.insert(name.clone(), entry(name, m));
                } else {
                    self.items.remove(&name);
                }
            }
        }
        Ok(())
    }
    fn publish(&mut self, out: &Notify<Snapshot>) {
        let error = self.update().err().map(|e| e.to_string());
        if error.is_some() {
            self.watch = None;
            self.items.clear();
        }
        self.due = None;
        self.names.clear();
        self.full = false;
        out.send(Snapshot {
            path: self.path.clone(),
            items: self.items.values().cloned().collect(),
            error,
            live: self.watch.is_some(),
        });
    }
    fn parent_ready(&mut self) {
        // The directory's own watch cannot detect a rename of the watched root.
        let mut changes = HashMap::new();
        if let Some(parent) = &mut self.parent {
            match parent.finish(&mut changes) {
                Err(_) => self.parent = None,
                Ok(false)
                    if !changes.keys().any(|name| {
                        self.path.file_name().is_some_and(|base| {
                            base.to_string_lossy()
                                .eq_ignore_ascii_case(&name.to_string_lossy())
                        })
                    }) =>
                {
                    return;
                }
                _ => (),
            }
            self.watch = None;
            self.full = true;
            self.due = Some(Instant::now() + Duration::from_millis(110));
        }
    }
    fn ready(&mut self) {
        if let Some(w) = self.watch.as_mut() {
            match w.finish(&mut self.names) {
                Ok(full) => self.full |= full,
                Err(_) => {
                    self.watch = None;
                    self.full = true;
                }
            }
            if self.names.len() > 4096 {
                self.names.clear();
                self.full = true;
            }
            self.due
                .get_or_insert(Instant::now() + Duration::from_millis(110));
        }
    }
}
enum Request {
    Bind(Vec<PathBuf>, bool),
    Shutdown,
}
pub struct Worker {
    signal: Arc<OwnedHandle>,
    tx: Sender<Request>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Worker {
    pub fn start(out: Notify<Snapshot>) -> io::Result<Self> {
        let signal = Arc::new(event(false)?);
        let wake = signal.clone();
        let (tx, rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("directories".into())
            .spawn(move || {
                let mut sources: Vec<Source> = Vec::new();
                loop {
                    let mut handles = vec![raw(&wake)];
                    let mut ids = Vec::new();
                    let mut delay = INFINITE;
                    for (i, s) in sources.iter_mut().enumerate() {
                        if s.due.is_some_and(|d| d <= Instant::now()) {
                            s.publish(&out);
                        }
                        if let Some(d) = s.due {
                            delay = delay.min(
                                d.saturating_duration_since(Instant::now()).as_millis() as u32 + 1,
                            );
                        }
                        if let Some(w) = &s.watch {
                            handles.push(raw(&w.signal));
                            ids.push((i, false));
                        }
                        if let Some(w) = &s.parent {
                            handles.push(raw(&w.signal));
                            ids.push((i, true));
                        }
                    }
                    // SAFETY: 1..=64 handles owned for the whole wait, never closed by other threads.
                    let r = unsafe { WaitForMultipleObjects(&handles, false, delay) };
                    if r == WAIT_TIMEOUT {
                        continue;
                    }
                    if r == WAIT_OBJECT_0 {
                        while let Ok(req) = rx.try_recv() {
                            let Request::Bind(mut paths, refresh) = req else {
                                return;
                            };
                            paths.sort();
                            paths.dedup();
                            sources.retain(|s| !refresh && paths.contains(&s.path));
                            for path in paths {
                                if !sources.iter().any(|s| s.path == path) {
                                    if sources.len() < 31 {
                                        sources.push(Source::start(path, &out));
                                    } else {
                                        out.send(Snapshot {
                                            path,
                                            items: vec![],
                                            error: Some("同时最多监听 31 个目录".into()),
                                            live: false,
                                        });
                                    }
                                }
                            }
                        }
                    } else if let Some(&(i, parent)) = ids.get(r.0.saturating_sub(1) as usize) {
                        if parent {
                            sources[i].parent_ready()
                        } else {
                            sources[i].ready()
                        }
                    } else {
                        break;
                    }
                }
            })?;
        Ok(Self {
            signal,
            tx,
            thread: Some(thread),
        })
    }
    fn request(&self, r: Request) {
        if self.tx.send(r).is_ok() {
            // SAFETY: Arc holds a valid auto-reset event across both threads.
            unsafe {
                let _ = SetEvent(raw(&self.signal));
            }
        }
    }
    pub fn bind(&self, paths: Vec<PathBuf>, refresh: bool) {
        self.request(Request::Bind(paths, refresh))
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.request(Request::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_directory_changes_and_recovery() {
        let root = std::env::temp_dir().join(format!(
            "tiles-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = root.join("portal");
        fs::create_dir_all(&path).unwrap();
        let (tx, rx) = mpsc::channel();
        let worker =
            Worker::start(Notify::new(HWND::default(), crate::platform::UPDATE, tx)).unwrap();
        let next = |check: fn(&Snapshot) -> bool| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let s = rx
                    .recv_timeout(until.saturating_duration_since(Instant::now()))
                    .unwrap();
                if check(&s) {
                    break;
                }
            }
        };
        worker.bind(vec![path.clone(), path.clone()], false);
        next(|s| s.live && s.items.is_empty());
        fs::write(path.join("Hello.TXT"), b"test").unwrap();
        next(|s| s.items.len() == 1 && s.items[0].size == 4);
        fs::rename(path.join("Hello.TXT"), path.join("hello.txt")).unwrap();
        next(|s| s.items.len() == 1 && s.items[0].name == "hello.txt");
        fs::write(path.join("hello.txt"), b"update").unwrap();
        next(|s| s.items.len() == 1 && s.items[0].size == 6);
        fs::remove_file(path.join("hello.txt")).unwrap();
        next(|s| s.live && s.items.is_empty());
        fs::rename(&path, root.join("away")).unwrap();
        next(|s| s.error.is_some());
        fs::create_dir(&path).unwrap();
        next(|s| s.live && s.error.is_none());
        drop(worker);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn merge_and_overflow() {
        let mut names = HashMap::new();
        let mut data = [0u8; 16];
        data[4] = 1;
        data[8] = 2;
        data[12] = b'x';
        for _ in 0..3 {
            changed(&data, &mut names).unwrap();
        }
        assert_eq!(names.len(), 1);
        assert!(changed(&[], &mut names).is_none());
        assert!(changed(&data[..13], &mut names).is_none());
    }
}
