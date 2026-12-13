//! One replaceable input and output per worker. The UI never waits on directory I/O.
use crate::{
    model::IconKey,
    shell::{self, Decoder, Pixels},
    watch::Directories,
};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

pub const LISTED: u32 = WM_APP + 20;
pub const IMAGES: u32 = WM_APP + 21;
pub const OPENED: u32 = WM_APP + 22;
type Slot<T> = Arc<Mutex<Option<(u64, T)>>>;
pub struct Lane<Q, T> {
    input: Slot<Q>,
    output: Slot<T>,
    generation: Arc<AtomicU64>,
    wake: Option<SyncSender<()>>,
    stopped: mpsc::Receiver<()>,
}
impl<Q: Send + 'static, T: Send + 'static> Lane<Q, T> {
    fn start<F>(
        h: HWND,
        msg: u32,
        name: &str,
        init: impl FnOnce() -> F + Send + 'static,
    ) -> io::Result<Self>
    where
        F: FnMut(Q, &dyn Fn() -> bool) -> T + 'static,
    {
        let (tx, rx) = mpsc::sync_channel(1);
        let (done, stopped) = mpsc::sync_channel(1);
        let lane = Self {
            input: Arc::default(),
            output: Arc::default(),
            generation: Arc::default(),
            wake: Some(tx),
            stopped,
        };
        let (input, output, current) = (
            lane.input.clone(),
            lane.output.clone(),
            lane.generation.clone(),
        );
        let address = h.0 as usize;
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let mut work = None;
                let mut init = Some(init);
                while rx.recv().is_ok() {
                    let job = input.lock().ok().and_then(|mut s| s.take());
                    let Some((id, request)) = job else { continue };
                    let cancelled = || id != current.load(Ordering::Acquire);
                    if cancelled() {
                        continue;
                    }
                    if let Some(create) = init.take() {
                        work = Some(create())
                    }
                    let Some(run) = &mut work else { break };
                    let reply = run(request, &cancelled);
                    if cancelled() {
                        continue;
                    }
                    let old = match output.lock() {
                        Ok(mut s) => s.replace((id, reply)),
                        Err(_) => break,
                    };
                    drop(old);
                    if cancelled() {
                        continue;
                    }
                    // SAFETY: the numeric HWND is only a destination for a pointer-free wakeup.
                    // Results stay in Rust storage. A destroyed window cannot receive a borrow.
                    if unsafe { PostMessageW(Some(HWND(address as _)), msg, WPARAM(0), LPARAM(0)) }
                        .is_err()
                    {
                        break;
                    }
                }
                // Release WIC, Shell and the thread's COM guard on this thread.
                drop(work);
                let _ = done.send(());
            })?;
        Ok(lane)
    }
    pub fn submit(&self, job: Q) -> bool {
        let id = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let Ok(mut input) = self.input.lock() else {
            return false;
        };
        *input = Some((id, job));
        drop(input);
        self.wake
            .as_ref()
            .is_some_and(|tx| matches!(tx.try_send(()), Ok(()) | Err(TrySendError::Full(()))))
    }
    pub fn take(&self) -> Option<T> {
        let (id, value) = self.output.lock().ok()?.take()?;
        (id == self.generation.load(Ordering::Acquire)).then_some(value)
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}
impl<Q, T> Drop for Lane<Q, T> {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        drop(self.wake.take());
        // Called only at shutdown. Do not hang the UI indefinitely inside a slow
        // volume driver or third-party icon handler. Workers own their data.
        let _ = self
            .stopped
            .recv_timeout(std::time::Duration::from_millis(250));
    }
}

pub type Icons = Vec<(IconKey, Option<Pixels>)>;
pub struct Workers {
    pub files: Directories,
    pub hwnd: HWND,
    pub icons: Lane<Vec<IconKey>, Icons>,
    pub open: Lane<PathBuf, bool>,
}
impl Workers {
    pub fn start(h: HWND) -> io::Result<Self> {
        Ok(Self {
            files: Directories::start().map_err(|e| io::Error::other(e.to_string()))?,
            hwnd: h,
            icons: Lane::start(h, IMAGES, "file-icons", || {
                let decoder = Decoder::new().ok();
                move |keys: Vec<IconKey>, cancelled| {
                    keys.into_iter()
                        .take_while(|_| !cancelled())
                        .map(|key| {
                            let pixels = decoder.as_ref().and_then(|d| d.decode(&key).ok());
                            (key, pixels)
                        })
                        .collect()
                }
            })?,
            open: Lane::start(h, OPENED, "shell-open", || {
                |path: PathBuf, _| shell::open(&path).is_ok()
            })?,
        })
    }
}
