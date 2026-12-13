//! A fixed pair of workers, each with one replaceable request per window.
//! Only mailboxes and owned data cross the UI boundary. Never send COM pointers.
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
        mpsc::{self, Sender},
    },
    thread,
};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

pub const LISTED: u32 = WM_APP + 20;
pub const IMAGES: u32 = WM_APP + 21;
pub const OPENED: u32 = WM_APP + 22;

use desktop_host::cache::Cache;
use std::rc::Rc;

struct Mail<Q, T> {
    address: usize,
    generation: AtomicU64,
    input: Mutex<Option<(u64, Q)>>,
    output: Mutex<Option<(u64, T)>>,
}
struct Queue<Q, T> {
    tx: Option<Sender<Arc<Mail<Q, T>>>>,
    stopped: mpsc::Receiver<()>,
}
impl<Q: Send + 'static, T: Send + 'static> Queue<Q, T> {
    fn start<F>(
        msg: u32,
        name: &str,
        init: impl FnOnce() -> F + Send + 'static,
    ) -> io::Result<Rc<Self>>
    where
        F: FnMut(Q, &dyn Fn() -> bool) -> T + 'static,
    {
        let (tx, rx) = mpsc::channel::<Arc<Mail<Q, T>>>();
        let (done, stopped) = mpsc::channel();
        thread::Builder::new().name(name.into()).spawn(move || {
            let mut init = Some(init);
            let mut work = None;
            while let Ok(mail) = rx.recv() {
                let Some((id, request)) = mail.input.lock().ok().and_then(|mut slot| slot.take())
                else {
                    continue;
                };
                let cancelled = || id != mail.generation.load(Ordering::Acquire);
                if cancelled() {
                    continue;
                }
                if let Some(create) = init.take() {
                    work = Some(create());
                }
                let Some(run) = &mut work else { break };
                let reply = run(request, &cancelled);
                if cancelled() {
                    continue;
                }
                if let Ok(mut out) = mail.output.lock() {
                    *out = Some((id, reply));
                }
                // SAFETY: no payload, each live HWND can only take data from its
                // own mailbox. Closing a window never stops the shared queue.
                if !cancelled() {
                    unsafe {
                        let _ =
                            PostMessageW(Some(HWND(mail.address as _)), msg, WPARAM(0), LPARAM(0));
                    }
                }
            }
            drop(work);
            let _ = done.send(());
        })?;
        Ok(Rc::new(Self {
            tx: Some(tx),
            stopped,
        }))
    }
    fn connect(self: &Rc<Self>, h: HWND) -> Lane<Q, T> {
        Lane {
            queue: self.clone(),
            mail: Arc::new(Mail {
                address: h.0 as usize,
                generation: AtomicU64::new(0),
                input: Mutex::default(),
                output: Mutex::default(),
            }),
        }
    }
}
impl<Q, T> Drop for Queue<Q, T> {
    fn drop(&mut self) {
        drop(self.tx.take());
        // Never wait indefinitely for a third-party Shell handler on exit.
        let _ = self
            .stopped
            .recv_timeout(std::time::Duration::from_millis(250));
    }
}
pub struct Lane<Q, T> {
    queue: Rc<Queue<Q, T>>,
    mail: Arc<Mail<Q, T>>,
}
impl<Q, T> Lane<Q, T> {
    pub fn submit(&self, job: Q) -> bool {
        let id = self
            .mail
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let Ok(mut input) = self.mail.input.lock() else {
            return false;
        };
        // One FIFO position per pending card, even during a long scroll.
        if input.replace((id, job)).is_some() {
            return true;
        }
        self.queue
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send(self.mail.clone()).is_ok())
    }
    pub fn take(&self) -> Option<T> {
        let (id, value) = self.mail.output.lock().ok()?.take()?;
        (id == self.mail.generation.load(Ordering::Acquire)).then_some(value)
    }
    pub fn cancel(&self) {
        self.mail.generation.fetch_add(1, Ordering::AcqRel);
    }
}
impl<Q, T> Drop for Lane<Q, T> {
    fn drop(&mut self) {
        self.cancel()
    }
}

pub type Icons = Vec<(IconKey, Option<Arc<Pixels>>)>;
pub struct Pool {
    files: Rc<Directories>,
    icons: Rc<Queue<Vec<IconKey>, Icons>>,
    open: Rc<Queue<PathBuf, bool>>,
}
pub struct Workers {
    pub files: Rc<Directories>,
    pub hwnd: HWND,
    pub icons: Lane<Vec<IconKey>, Icons>,
    pub open: Lane<PathBuf, bool>,
}
impl Pool {
    pub fn connect(&self, h: HWND) -> Workers {
        Workers {
            files: self.files.clone(),
            hwnd: h,
            icons: self.icons.connect(h),
            open: self.open.connect(h),
        }
    }
    pub fn start() -> io::Result<Self> {
        Ok(Self {
            files: Rc::new(Directories::start().map_err(|e| io::Error::other(e.to_string()))?),
            icons: Queue::start(IMAGES, "file-icons", || {
                let decoder = Decoder::new().ok();
                let mut shared = Cache::new(128);
                move |keys: Vec<IconKey>, cancelled| {
                    keys.into_iter()
                        .take_while(|_| !cancelled())
                        .map(|key| {
                            let pixels = shared.get(&key).cloned().or_else(|| {
                                let p = Arc::new(decoder.as_ref()?.decode(&key).ok()?);
                                shared.insert(key.clone(), p.clone());
                                Some(p)
                            });
                            (key, pixels)
                        })
                        .collect()
                }
            })?,
            open: Queue::start(OPENED, "shell-open", || {
                |path: PathBuf, _| shell::open(&path).is_ok()
            })?,
        })
    }
}
