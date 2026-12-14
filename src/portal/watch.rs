//! One event-driven directory service for the UI. A source owns its index and
//! watches; subscribing twice to the same directory reuses both.
use crate::{
    index::{Batch, Index},
    jobs::LISTED,
    model::{Listing, Problem, Sort},
    shell,
    watch_io::{self, Ready, Watch},
};
use std::{
    collections::HashMap,
    ffi::OsString,
    os::windows::io::OwnedHandle,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::*, System::Threading::INFINITE, UI::WindowsAndMessaging::PostMessageW},
    core::{Error, Result},
};

#[derive(Default, Clone, Copy, Debug)]
pub struct Stats {
    pub scans: u64,
    pub batches: u64,
    pub overflows: u64,
    pub records: u64,
    pub patches: u64,
    pub live: bool,
}
pub struct Update {
    pub listing: std::result::Result<Arc<Listing>, Problem>,
    pub stats: Stats,
}
struct Mailbox {
    hwnd: usize,
    active: AtomicBool,
    revision: AtomicU64,
    latest: Mutex<Option<(u64, Update)>>,
    #[cfg(test)]
    changed: std::sync::Condvar,
}
impl Mailbox {
    fn send(&self, revision: u64, value: Update) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let Ok(mut slot) = self.latest.lock() else {
            return;
        };
        let notify = slot.is_none();
        *slot = Some((revision, value));
        drop(slot);
        #[cfg(test)]
        self.changed.notify_all();
        if self.hwnd != 0 && notify {
            // SAFETY: only notify the subscribed HWND. The message has no payload
            // or borrowed pointer. The UI takes data from its own mailbox.
            let result =
                unsafe { PostMessageW(Some(HWND(self.hwnd as _)), LISTED, WPARAM(0), LPARAM(0)) };
            if result.is_err()
                && let Ok(mut slot) = self.latest.lock()
            {
                slot.take();
            }
        }
    }
}
struct Client {
    query: Option<Box<crate::search::Query>>,
    mailbox: Arc<Mailbox>,
    sort: Sort,
    show_hidden: bool,
    revision: u64,
}
#[derive(Clone)]
struct Commands {
    event: Arc<OwnedHandle>,
    tx: Sender<Command>,
}
impl Commands {
    fn send(&self, command: Command) -> bool {
        self.tx.send(command).is_ok() && watch_io::wake(&self.event).is_ok()
    }
}
enum Command {
    Bind(u64, PathBuf, Client),
    Reorder(u64, u64, Sort),
    Filter(u64, u64, String),
    Refresh(u64, u64),
    Remove(u64),
    Volumes,
    Exit,
}
pub struct Subscription {
    id: u64,
    mailbox: Arc<Mailbox>,
    commands: Commands,
}
impl Subscription {
    pub fn take(&self) -> Option<Update> {
        let (rev, value) = self.mailbox.latest.lock().ok()?.take()?;
        (rev == self.mailbox.revision.load(Ordering::Acquire)).then_some(value)
    }
    fn next(&self) -> u64 {
        self.mailbox
            .revision
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }
    pub fn order(&self, sort: Sort) -> bool {
        self.commands
            .send(Command::Reorder(self.id, self.next(), sort))
    }
    pub fn filter(&self, text: String) -> bool {
        self.commands
            .send(Command::Filter(self.id, self.next(), text))
    }
    pub fn refresh(&self) -> bool {
        self.commands.send(Command::Refresh(self.id, self.next()))
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        self.mailbox.active.store(false, Ordering::Release);
        self.commands.send(Command::Remove(self.id));
    }
}
pub struct Directories {
    commands: Commands,
    next: AtomicU64,
    stopping: Arc<AtomicBool>,
    wakeups: Arc<AtomicU64>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Directories {
    pub fn start() -> Result<Self> {
        Self::with_capacity(32768)
    }
    fn with_capacity(capacity: u32) -> Result<Self> {
        let event = Arc::new(watch_io::event(false)?);
        let (tx, rx) = mpsc::channel();
        let commands = Commands {
            tx,
            event: event.clone(),
        };
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let wakeups = Arc::new(AtomicU64::new(0));
        let count = wakeups.clone();
        let thread = thread::Builder::new()
            .name("directory-events".into())
            .spawn(move || {
                let mut service = Service {
                    sources: Vec::new(),
                    capacity,
                    stop,
                    wakeups: count,
                };
                if service.run(&rx, &event).is_err() {
                    for source in &mut service.sources {
                        source.contents = None;
                        source.stats.live = false;
                        source.publish(None);
                    }
                }
            })
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
        Ok(Self {
            commands,
            next: AtomicU64::new(0),
            stopping,
            wakeups,
            thread: Some(thread),
        })
    }
    pub fn subscribe(
        &self,
        path: PathBuf,
        sort: Sort,
        show_hidden: bool,
        h: HWND,
    ) -> Option<Subscription> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mailbox = Arc::new(Mailbox {
            hwnd: h.0 as usize,
            active: AtomicBool::new(true),
            revision: AtomicU64::new(0),
            latest: Mutex::new(None),
            #[cfg(test)]
            changed: std::sync::Condvar::new(),
        });
        let client = Client {
            query: None,
            mailbox: mailbox.clone(),
            sort,
            show_hidden,
            revision: 0,
        };
        self.commands
            .send(Command::Bind(id, path, client))
            .then(|| Subscription {
                id,
                mailbox,
                commands: self.commands.clone(),
            })
    }
    pub fn wakeups(&self) -> u64 {
        self.wakeups.load(Ordering::Relaxed)
    }
    pub fn volumes_changed(&self) {
        self.commands.send(Command::Volumes);
    }
}
impl Drop for Directories {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        self.commands.send(Command::Exit);
        if let Some(thread) = self.thread.take() {
            // The UI loop has exited. Join so pending kernel I/O is drained
            // before the last command event or the destination window goes away.
            let _ = thread.join();
        }
    }
}

struct Parent {
    watch: Watch,
    leaf: OsString,
}
impl Parent {
    fn nearest(path: &Path, capacity: u32) -> Option<Self> {
        let mut target = path;
        while let Some(dir) = target.parent() {
            match shell::validate_directory(dir) {
                Ok(()) => {
                    return Some(Self {
                        leaf: target.file_name()?.to_owned(),
                        watch: Watch::new(dir, true, capacity).ok()?,
                    });
                }
                Err(Problem::Missing | Problem::Denied) => target = dir,
                Err(_) => return None,
            }
        }
        None
    }
    fn changed(&mut self) -> Result<bool> {
        let Some(changes) = self.watch.complete()? else {
            return Ok(true);
        };
        Ok(changes.into_iter().any(|c| {
            c.name == self.leaf
                || c.name.to_string_lossy().to_lowercase()
                    == self.leaf.to_string_lossy().to_lowercase()
        }))
    }
}
struct Source {
    path: PathBuf,
    key: PathBuf,
    clients: HashMap<u64, Client>,
    contents: Option<Watch>,
    parent: Option<Parent>,
    reattach: bool,
    retry: Option<Instant>,
    retries: u8,
    batch: Batch,
    index: Index,
    problem: Option<Problem>,
    stats: Stats,
    capacity: u32,
    stop: Arc<AtomicBool>,
}
fn key(path: &Path) -> PathBuf {
    // Resolve aliases only for validated, local, non-placeholder directories.
    if shell::validate_directory(path).is_ok()
        && let Ok(normal) = path.canonicalize()
    {
        return normal;
    }
    path.to_owned()
}
fn cancelled(stop: &AtomicBool, clients: &HashMap<u64, Client>) -> bool {
    stop.load(Ordering::Acquire)
        || !clients
            .values()
            .any(|c| c.mailbox.active.load(Ordering::Acquire))
}
impl Source {
    fn publish(&mut self, only: Option<u64>) {
        for (&id, client) in &self.clients {
            if only.is_some_and(|wanted| wanted != id) {
                continue;
            }
            let listing = match self.problem {
                Some(err) => Err(err),
                None => {
                    let base = self.index.listing(client.sort, client.show_hidden);
                    Ok(match &client.query {
                        Some(query) => query.apply(&base),
                        None => base,
                    })
                }
            };
            client.mailbox.send(
                client.revision,
                Update {
                    listing,
                    stats: self.stats,
                },
            );
        }
    }
    fn rebuild(&mut self, arm: bool) {
        // Arm notifications *before* enumeration. Events racing the scan
        // stay queued and are reconciled against the completed snapshot.
        self.batch = Batch::default();
        let result = (|| {
            shell::validate_directory(&self.path)?;
            if arm && self.capacity > 0 && self.contents.is_none() {
                self.contents = Watch::new(&self.path, false, self.capacity).ok();
            }
            self.stats.scans += 1;
            Index::read(&self.path, || cancelled(&self.stop, &self.clients))
        })();
        match result {
            Ok(index) => {
                self.problem = None;
                self.index = index;
                if self.contents.is_none() {
                    // Enumeration can succeed even when opening the watch failed.
                    self.schedule_retry();
                } else {
                    self.retry = None;
                }
            }
            Err(e) => {
                self.problem = Some(e);
                self.contents = None;
                self.index = Index::default();
                if e == Problem::Unsupported || (e == Problem::Missing && self.parent.is_some()) {
                    // Permanent rejection or a parent already monitoring creation.
                    self.retry = None;
                } else {
                    self.schedule_retry();
                }
            }
        }
        self.stats.live = self.contents.is_some();
        self.publish(None)
    }
    fn schedule_retry(&mut self) {
        // A transient lock, ACL change or share reconnect recovers without
        // polling every second. A directory that stays missing exhausts the
        // budget and then waits for a volume notification or manual refresh.
        if self.capacity == 0 || self.retries >= 8 {
            self.retry = None;
            return;
        }
        let delay = (1u64 << self.retries.min(5)).min(30);
        self.retries = self.retries.saturating_add(1);
        self.retry = Some(Instant::now() + Duration::from_secs(delay));
    }
    fn reconnect(&mut self) {
        self.contents = None;
        self.parent = None;
        if self.capacity > 0 {
            self.parent = Parent::nearest(&self.path, self.capacity);
        }
        self.key = key(&self.path);
        self.reattach = false;
        self.rebuild(true)
    }
    fn retry_watch(&mut self) {
        self.retry = None;
        if self.problem.is_some() {
            self.reconnect();
            return;
        }
        // Do not enumerate a readable directory repeatedly just because its
        // filesystem does not support notifications. Reconcile once on recovery.
        if shell::validate_directory(&self.path).is_err() {
            self.reconnect();
            return;
        }
        match Watch::new(&self.path, false, self.capacity) {
            Ok(watch) => {
                self.contents = Some(watch);
                self.rebuild(false);
            }
            Err(_) => self.schedule_retry(),
        }
    }
    fn ready(&mut self, parent: bool) {
        let now = Instant::now();
        if parent {
            let Some(p) = &mut self.parent else { return };
            match p.changed() {
                Ok(false) => return,
                Ok(true) => {
                    self.contents = None;
                    self.reattach = true;
                }
                Err(_) => {
                    // A failed read is not a retry timer. If the direct parent
                    // vanished, attach to its nearest surviving ancestor once.
                    self.parent = None;
                    if self
                        .path
                        .parent()
                        .is_some_and(|p| shell::validate_directory(p) == Err(Problem::Missing))
                    {
                        self.parent = Parent::nearest(&self.path, self.capacity);
                    }
                }
            }
            self.batch.add(None, now);
        } else {
            let Some(w) = &mut self.contents else { return };
            match w.complete() {
                Ok(changes) => {
                    self.retries = 0;
                    if let Some(records) = &changes {
                        self.stats.records += records.len() as u64;
                    } else {
                        self.stats.overflows += 1;
                    }
                    self.batch.add(changes, now)
                }
                Err(_) => {
                    self.contents = None;
                    // Some providers accept a read and complete it with an error.
                    // Back off even when initial submission succeeded.
                    self.batch.add(None, now);
                }
            }
        }
    }
    fn flush(&mut self) {
        let batch = std::mem::take(&mut self.batch);
        self.stats.batches += 1;
        if self.reattach {
            self.reconnect()
        } else if batch.full {
            self.rebuild(false)
        } else {
            match self
                .index
                .patch(&self.path, batch, || cancelled(&self.stop, &self.clients))
            {
                Ok(true) => {
                    self.stats.patches += 1;
                    self.publish(None);
                }
                Ok(false) => (),
                Err(()) => self.rebuild(false),
            }
        }
    }
}

const MAX_WATCHED: usize = 31;

struct Service {
    wakeups: Arc<AtomicU64>,
    sources: Vec<Source>,
    capacity: u32,
    stop: Arc<AtomicBool>,
}
impl Service {
    fn bind(&mut self, id: u64, path: PathBuf, client: Client) {
        if !client.mailbox.active.load(Ordering::Acquire) {
            return;
        }
        let canonical = key(&path);
        if let Some(source) = self
            .sources
            .iter_mut()
            .find(|s| s.path == path || s.key == canonical)
        {
            source.clients.insert(id, client);
            source.publish(Some(id));
            return;
        }
        // WaitForMultipleObjects accepts 64 handles. Reserve two per source and
        // one for commands. Beyond that budget, still provide manual refresh.
        let watching = self.sources.iter().filter(|s| s.capacity != 0).count() < MAX_WATCHED;
        let mut source = Source {
            path,
            key: canonical,
            clients: HashMap::from([(id, client)]),
            contents: None,
            parent: None,
            reattach: false,
            retry: None,
            retries: 0,
            batch: Batch::default(),
            index: Index::default(),
            problem: None,
            stats: Stats::default(),
            capacity: if watching { self.capacity } else { 0 },
            stop: self.stop.clone(),
        };
        source.reconnect();
        self.sources.push(source);
    }
    fn command(&mut self, c: Command) {
        match c {
            Command::Bind(id, path, client) => self.bind(id, path, client),
            Command::Remove(id) => {
                let mut released = false;
                self.sources.retain_mut(|s| {
                    s.clients.remove(&id);
                    let keep = !s.clients.is_empty();
                    released |= !keep && s.capacity != 0;
                    keep
                });
                // An unsubscribe frees at most one pair of wait handles.
                // Re-arm before scanning to cover edits made in manual mode.
                if released
                    && let Some(waiting) = self
                        .sources
                        .iter_mut()
                        .filter(|s| s.capacity == 0 && !cancelled(&self.stop, &s.clients))
                        .min_by_key(|s| s.clients.keys().min().copied())
                {
                    waiting.capacity = self.capacity;
                    waiting.reconnect();
                }
            }
            Command::Filter(id, revision, text) => {
                for s in &mut self.sources {
                    if let Some(c) = s.clients.get_mut(&id) {
                        c.query = crate::search::Query::parse(&text).map(Box::new);
                        c.revision = revision;
                        s.publish(Some(id));
                        break;
                    }
                }
            }
            Command::Reorder(id, revision, sort) => {
                for s in &mut self.sources {
                    if let Some(c) = s.clients.get_mut(&id) {
                        c.sort = sort;
                        c.revision = revision;
                        s.publish(Some(id));
                        break;
                    }
                }
            }
            Command::Refresh(id, revision) => {
                for s in &mut self.sources {
                    if let Some(c) = s.clients.get_mut(&id) {
                        c.revision = revision;
                        s.retries = 0;
                        s.reconnect();
                        break;
                    }
                }
            }
            Command::Volumes => {
                for s in &mut self.sources {
                    if s.contents.is_none() || shell::validate_directory(&s.path).is_err() {
                        s.reconnect()
                    }
                }
            }
            Command::Exit => (),
        }
    }
    fn run(&mut self, rx: &Receiver<Command>, signal: &OwnedHandle) -> Result<()> {
        while !self.stop.load(Ordering::Acquire) {
            for source in &mut self.sources {
                if source.batch.due.is_some_and(|due| due <= Instant::now()) {
                    source.flush()
                }
            }
            let now = Instant::now();
            for source in &mut self.sources {
                if source.retry.is_some_and(|due| due <= now) {
                    source.retry_watch();
                }
            }
            let mut timeout = INFINITE;
            let mut events = Vec::new();
            let mut ids = Vec::new();
            for (index, source) in self.sources.iter().enumerate() {
                if let Some(due) = source.batch.due {
                    timeout = timeout
                        .min(due.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
                }
                if let Some(due) = source.retry {
                    timeout = timeout
                        .min(due.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
                }
                if let Some(parent) = &source.parent {
                    events.push(&parent.watch);
                    ids.push((index, true));
                }
                if let Some(watch) = &source.contents {
                    events.push(watch);
                    ids.push((index, false));
                }
            }
            let ready = watch_io::wait(signal, &events, timeout)?;
            self.wakeups.fetch_add(1, Ordering::Relaxed);
            match ready {
                Ready::Command => {
                    while let Ok(command) = rx.try_recv() {
                        if matches!(command, Command::Exit) || self.stop.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        self.command(command);
                    }
                }
                Ready::Timer => (),
                Ready::Watch(position) => {
                    let (index, parent) = ids[position];
                    self.sources[index].ready(parent);
                    // Windows selects the lowest signalled index first. Put the
                    // just-serviced source last so busy folders don't starve others.
                    if self.sources.len() > 1 {
                        self.sources.rotate_left(index + 1);
                    }
                }
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests;
