//! Reconcile exact names, without reading payloads or walking subdirectories.
use crate::{
    model::{Entry, Listing, Problem, Sort},
    shell,
    watch_io::{self, Change},
};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    fs,
    os::windows::fs::MetadataExt,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::Storage::FileSystem::*;

const QUIET: Duration = Duration::from_millis(90);
const MAX_DELAY: Duration = Duration::from_millis(350);
const MAX_NAMES: usize = 4096;

#[derive(Default)]
pub struct Batch {
    pub names: HashMap<OsString, bool>,
    pub full: bool,
    first: Option<Instant>,
    pub due: Option<Instant>,
}
impl Batch {
    pub fn add(&mut self, changes: Option<Vec<Change>>, now: Instant) {
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + QUIET).min(first + MAX_DELAY));
        if self.full {
            return;
        }
        if let Some(changes) = changes {
            for change in changes {
                // Net state wins, even if old and new names arrived in different packets.
                self.names.insert(change.name, change.remove);
                if self.names.len() > MAX_NAMES {
                    self.full = true;
                    self.names.clear();
                    break;
                }
            }
        } else {
            self.full = true;
            self.names.clear();
        }
    }
}
#[derive(Default)]
pub struct Index {
    // Retain nonvisible names too, so a change in hidden attributes can be
    // reflected without scanning the directory to recompute the skipped count.
    entries: BTreeMap<OsString, Option<Arc<Entry>>>,
    items: [Option<Arc<Vec<Arc<Entry>>>>; 2],
    sorted: HashMap<(Sort, bool), Arc<Listing>>,
}
fn entry(path: &Path, name: &OsString, attrs: u32, size: u64, modified: u64) -> Arc<Entry> {
    Arc::new(Entry::new(
        path,
        name.clone(),
        attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
        attrs & shell::RESTRICTED != 0,
        attrs & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0,
        size,
        modified,
    ))
}
impl Index {
    pub fn read(path: &Path, cancelled: impl Fn() -> bool) -> Result<Self, Problem> {
        shell::validate_directory(path)?;
        let mut data = Self::default();
        for item in fs::read_dir(path)? {
            if cancelled() {
                return Err(Problem::Unavailable);
            }
            let item = item?;
            let name = item.file_name();
            // DirEntry carries Windows enumeration metadata. Never follow a link.
            let value = item.metadata().ok().map(|meta| {
                entry(
                    path,
                    &name,
                    meta.file_attributes(),
                    meta.file_size(),
                    meta.last_write_time(),
                )
            });
            data.entries.insert(name, value);
        }
        if cancelled() {
            return Err(Problem::Unavailable);
        }
        Ok(data)
    }
    /// Return Err if the notification cannot be reconciled safely (e.g. a DOS
    /// alternate name). In this case the caller must publish only after rescanning.
    pub fn patch(
        &mut self,
        folder: &Path,
        batch: Batch,
        cancelled: impl Fn() -> bool,
    ) -> Result<bool, ()> {
        shell::validate_directory(folder).map_err(|_| ())?;
        let mut changed = false;
        for (name, remove) in batch.names {
            if cancelled() {
                return Err(());
            }
            if remove {
                // On NTFS the old case may still resolve after a case-only rename.
                let gone = self.entries.remove(&name).is_some();
                if !gone && name.as_encoded_bytes().contains(&b'~') {
                    return Err(());
                }
                changed |= gone;
                continue;
            }
            match watch_io::lookup(&folder.join(&name)).map_err(|_| ())? {
                None => changed |= self.entries.remove(&name).is_some(),
                Some((actual, record)) => {
                    if actual != name {
                        return Err(());
                    }
                    let size =
                        (u64::from(record.nFileSizeHigh) << 32) | u64::from(record.nFileSizeLow);
                    let time = record.ftLastWriteTime;
                    let modified =
                        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
                    let v = Some(entry(
                        folder,
                        &name,
                        record.dwFileAttributes,
                        size,
                        modified,
                    ));
                    if self.entries.get(&name) != Some(&v) {
                        self.entries.insert(name, v);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.items = Default::default();
            self.sorted.clear();
        }
        Ok(changed)
    }
    pub fn listing(&mut self, sort: Sort, show_hidden: bool) -> Arc<Listing> {
        let items = self.items[usize::from(show_hidden)].get_or_insert_with(|| {
            Arc::new(
                self.entries
                    .values()
                    .flatten()
                    .filter(|e| show_hidden || !e.hidden)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        });
        let skipped = self.entries.len() - items.len();
        self.sorted
            .entry((sort, show_hidden))
            .or_insert_with(|| Arc::new(Listing::sorted(items.clone(), skipped, sort)))
            .clone()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::PCWSTR;
    #[test]
    fn burst_keeps_last_action_and_bounded_deadline() {
        let mut b = Batch::default();
        let t = Instant::now();
        for i in 0..10 {
            b.add(
                Some(vec![Change {
                    name: "same".into(),
                    remove: i % 2 == 1,
                }]),
                t + Duration::from_millis(i * 30),
            );
        }
        assert_eq!(b.names.len(), 1);
        assert_eq!(b.names.get(&OsString::from("same")), Some(&true));
        assert_eq!(b.due, Some(t + MAX_DELAY));
        b.add(None, t + MAX_DELAY);
        assert!(b.full && b.names.is_empty());
        b.add(
            Some(vec![Change {
                name: "later".into(),
                remove: false,
            }]),
            t + MAX_DELAY,
        );
        assert!(b.names.is_empty())
    }
    #[test]
    fn unique_name_limit() {
        let mut b = Batch::default();
        b.add(
            Some(
                (0..=MAX_NAMES)
                    .map(|n| Change {
                        name: n.to_string().into(),
                        remove: false,
                    })
                    .collect(),
            ),
            Instant::now(),
        );
        assert!(b.full && b.names.is_empty());
    }
    #[test]
    fn nonlocal_and_device_paths_are_not_enumerated() {
        for p in [
            r"\\server\share",
            r"\\?\C:\Windows",
            r"C:relative",
            r"C:\..\private",
        ] {
            assert!(matches!(
                Index::read(Path::new(p), || false),
                Err(Problem::Unsupported)
            ));
        }
    }
    #[test]
    fn real_directory_and_cancellation() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"));
        let files = Index::read(path, || false)
            .unwrap()
            .listing(Sort::Name, false);
        assert!(files.items.iter().any(|e| e.name == "Cargo.toml"));
        assert!(matches!(
            Index::read(path, || true),
            Err(Problem::Unavailable)
        ));
        assert!(matches!(
            Index::read(&path.join("Cargo.toml"), || false),
            Err(Problem::Missing)
        ));
    }
    #[test]
    fn hidden_entries_are_kept_but_filtered_per_setting() {
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.path();
        let hidden = root.join("hidden.txt");
        std::fs::write(root.join("visible.txt"), b"v").unwrap();
        std::fs::write(&hidden, b"h").unwrap();
        let wide = shell::wide(&hidden);
        // SAFETY: `wide` is a NUL-terminated UTF-16 buffer that outlives the call.
        unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_HIDDEN).unwrap() };
        let mut index = Index::read(root, || false).unwrap();
        let visible = index.listing(Sort::Name, false);
        assert_eq!(visible.items.len(), 1);
        assert_eq!(visible.items[0].name, "visible.txt");
        assert_eq!(visible.skipped, 1);
        let all = index.listing(Sort::Name, true);
        assert_eq!(all.items.len(), 2);
        assert_eq!(all.skipped, 0);
        // Switching the setting back must not reuse the filtered snapshot.
        assert_eq!(index.listing(Sort::Name, false).items.len(), 1);
        assert!(Arc::ptr_eq(
            &visible.items,
            &index.listing(Sort::Size, false).items
        ));
        assert!(Arc::ptr_eq(
            &all.items,
            &index.listing(Sort::Modified, true).items
        ));
    }
}
