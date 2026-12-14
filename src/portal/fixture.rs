//! Temporary directories shared by the on-disk tests. Never reuse an existing tree.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Fixture {
    path: PathBuf,
    base: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        // Supply Shell parsing APIs with native separators throughout the path.
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp");
        fs::create_dir_all(&base).unwrap();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = base.join(format!(
            "case-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let base = base.canonicalize().unwrap();
        fs::create_dir(&path).unwrap();
        Self { path, base }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn child(&self, name: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::create_dir(&path).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Reject a redirected directory. Never follow a replacement junction.
        if let Ok(resolved) = self.path.canonicalize()
            && resolved.parent() == Some(self.base.as_path())
            && resolved.file_name() == self.path.file_name()
            && let Err(error) = fs::remove_dir_all(resolved)
        {
            eprintln!("Test directory cleanup failed for {:?}: {error}", self.path);
        }
    }
}
