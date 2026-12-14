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

pub struct Storage {
    tx: SyncSender<()>,
    pending: Arc<Mutex<Option<Config>>>,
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
        let pending = Arc::new(Mutex::new(None));
        let slot = pending.clone();
        let worker = thread::Builder::new()
            .name("layout-save".into())
            .spawn(move || {
                let _lock = lock;
                let mut result = Ok(());
                while rx.recv().is_ok() {
                    while rx.recv_timeout(Duration::from_millis(450)).is_ok() {}
                    // Drop the lock before serialization, flushing or renaming.
                    let latest = slot
                        .lock()
                        .map_err(|_| io::Error::other("配置锁失效"))?
                        .take();
                    if let Some(cfg) = latest {
                        result = config::save(&path, &cfg);
                    }
                }
                result
            })?;
        Ok((
            Self {
                tx,
                pending,
                worker,
            },
            cfg,
            recovered,
        ))
    }
    pub fn submit(&self, cfg: Config) -> windows::core::Result<()> {
        use windows::Win32::Foundation::E_FAIL;
        *self.pending.lock().map_err(|_| E_FAIL)? = Some(cfg);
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
}
#[test]
fn burst_flush_and_lock() {
    let dir = std::env::temp_dir().join(format!("tiles-save-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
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
    fs::remove_dir_all(dir).unwrap()
}
