use crate::config::{self, Config};
use std::{
    fs, io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
    time::Duration,
};

struct Layout {
    pending: Mutex<Option<Config>>,
    write: Mutex<()>,
    path: PathBuf,
}
impl Layout {
    fn flush(&self) -> io::Result<()> {
        // Serialize the snapshot selection together with its write. If the worker
        // has already taken a snapshot, shutdown must wait for that write too.
        let _gate = self
            .write
            .lock()
            .map_err(|_| io::Error::other("写入锁失效"))?;
        let latest = self
            .pending
            .lock()
            .map_err(|_| io::Error::other("配置锁失效"))?
            .take();
        if let Some(cfg) = latest
            && let Err(error) = config::save(&self.path, &cfg)
        {
            // Leave a failed snapshot available for a later explicit flush.
            // A newer submission during the write always wins.
            self.pending
                .lock()
                .map_err(|_| io::Error::other("配置锁失效"))?
                .get_or_insert(cfg);
            return Err(error);
        }
        Ok(())
    }
}
pub struct Storage {
    tx: SyncSender<()>,
    layout: Arc<Layout>,
    worker: thread::JoinHandle<io::Result<()>>,
}
pub fn location(portable: bool) -> io::Result<PathBuf> {
    let base = if portable {
        std::env::current_exe()?
            .parent()
            .ok_or(io::ErrorKind::NotFound)?
            .to_owned()
    } else {
        let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?);
        if !root.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        root.join("DesktopTiles")
    };
    Ok(base.join("config.json"))
}
impl Storage {
    pub fn start(path: PathBuf) -> io::Result<(Self, Config, bool)> {
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("json.lock"))?;
        lock.try_lock()
            .map_err(|e| io::Error::other(format!("无法锁定配置文件 {e}")))?;
        let (cfg, recovered) = config::load(&path)?;
        // A slow disk must not retain a whole layout per user action.
        let (tx, rx) = mpsc::sync_channel(1);
        let layout = Arc::new(Layout {
            pending: Mutex::new(None),
            write: Mutex::new(()),
            path,
        });
        let slot = layout.clone();
        let worker = thread::Builder::new()
            .name("layout-save".into())
            .spawn(move || {
                let _lock = lock;
                while rx.recv().is_ok() {
                    while rx.recv_timeout(Duration::from_millis(450)).is_ok() {}
                    let _ = slot.flush();
                }
                slot.flush()
            })?;
        Ok((Self { tx, layout, worker }, cfg, recovered))
    }
    pub fn submit(&self, cfg: Config) -> windows::core::Result<()> {
        use windows::Win32::Foundation::E_FAIL;
        *self.layout.pending.lock().map_err(|_| E_FAIL)? = Some(cfg);
        match self.tx.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => Ok(()),
            Err(TrySendError::Disconnected(())) => Err(E_FAIL.into()),
        }
    }
    pub fn finish(self) -> io::Result<()> {
        drop(self.tx);
        self.worker
            .join()
            .map_err(|_| io::Error::other("配置写入线程退出"))?
    }
    /// Write the newest submitted layout synchronously. Only a session-ending
    /// message may skip the debounce; normal edits always go through submit.
    pub fn flush(&self) -> windows::core::Result<()> {
        use windows::Win32::Foundation::E_FAIL;
        self.layout
            .flush()
            .map_err(|e| windows::core::Error::new(E_FAIL, e.to_string()))
    }
}
#[test]
fn failed_flush_keeps_latest_for_retry() {
    let fixture = crate::fixture::Fixture::new();
    let dir = fixture.path();
    let path = dir.join("config.json");
    let (storage, mut cfg, _) = Storage::start(path.clone()).unwrap();
    fs::create_dir(&path).unwrap();
    cfg.widgets.push(Default::default());
    storage.submit(cfg.clone()).unwrap();
    assert!(storage.flush().is_err());
    fs::remove_dir(&path).unwrap();
    storage.flush().unwrap();
    assert_eq!(config::load(&path).unwrap().0.widgets.len(), 1);
    cfg.widgets.push(Default::default());
    storage.submit(cfg).unwrap();
    storage.flush().unwrap();
    storage.finish().unwrap();
    assert_eq!(config::load(&path).unwrap().0.widgets.len(), 2);
}
#[test]
fn burst_flush_and_lock() {
    let fixture = crate::fixture::Fixture::new();
    let dir = fixture.path();
    let path = dir.join("config.json");
    let (s, mut cfg, _) = Storage::start(path.clone()).unwrap();
    assert!(Storage::start(path.clone()).is_err());
    for _ in 0..20 {
        cfg.widgets.push(Default::default());
        s.submit(cfg.clone()).unwrap()
    }
    s.finish().unwrap();
    assert_eq!(config::load(&path).unwrap().0.widgets.len(), 20);
    assert!(!path.with_extension("json.bak").exists());
}
