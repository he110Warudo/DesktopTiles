//! Windows integration tests use isolated folders and the actual kernel API.
use super::*;
use std::{
    collections::BTreeSet,
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("watch-test-{}-{nanos}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn child(&self, name: &str) -> PathBuf {
        let p = self.0.join(name);
        fs::create_dir(&p).unwrap();
        p
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        // Only the unique directory created by this test, under this package's
        // target directory. Never traverse a replacement symlink or junction.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        if let (Ok(base), Ok(resolved)) = (root.canonicalize(), self.0.canonicalize())
            && resolved.parent() == Some(base.as_path())
            && resolved.file_name() == self.0.file_name()
            && resolved
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("watch-test-"))
        {
            let _ = fs::remove_dir_all(resolved);
        }
    }
}
fn attach(d: &Directories, path: &Path) -> Subscription {
    d.subscribe(path.to_owned(), Sort::Name, HWND::default())
        .unwrap()
}
fn receive(s: &Subscription, wait: Duration) -> Option<Update> {
    let m = &s.mailbox;
    let value = m.latest.lock().unwrap();
    let (mut slot, _) = m
        .changed
        .wait_timeout_while(value, wait, |v| v.is_none())
        .unwrap();
    let (rev, data) = slot.take()?;
    assert_eq!(rev, m.revision.load(Ordering::Acquire));
    Some(data)
}
fn next(s: &Subscription) -> Update {
    receive(s, Duration::from_secs(6)).expect("no live directory update")
}
fn list(s: &Subscription) -> (Arc<Listing>, Stats) {
    let update = next(s);
    assert!(update.stats.live);
    (update.listing.unwrap(), update.stats)
}

#[test]
fn shared_source_independent_sort_and_unsubscribe() {
    let f = Fixture::new();
    let p = f.child("共享");
    let other = f.child("独立");
    let service = Directories::start().unwrap();
    let first = attach(&service, &p);
    let (a, _) = list(&first);
    let second = attach(&service, &p.join("."));
    let (b, _) = list(&second);
    assert!(Arc::ptr_eq(&a, &b));
    let separate = attach(&service, &other);
    list(&separate);
    fs::write(p.join("a"), b"x").unwrap();
    fs::write(p.join("b"), b"longer").unwrap();
    let (a, stats) = list(&first);
    let (b, _) = list(&second);
    assert_eq!(stats.scans, 1);
    assert_eq!(a.items.len(), 2);
    assert!(Arc::ptr_eq(&a, &b));
    assert!(second.order(Sort::Size));
    let (sorted, _) = list(&second);
    assert!(Arc::ptr_eq(&a.items, &sorted.items));
    assert_eq!(a.at(0).unwrap().name, "a");
    assert_eq!(sorted.at(0).unwrap().name, "b");
    assert!(receive(&first, Duration::from_millis(175)).is_none());
    assert!(receive(&separate, Duration::from_millis(175)).is_none());
    drop(first);
    fs::remove_file(p.join("b")).unwrap();
    let (remaining, stats) = list(&second);
    assert_eq!(remaining.items.len(), 1);
    assert_eq!(stats.scans, 1);
}
#[test]
fn modify_rename_move_recover_and_delete() {
    let f = Fixture::new();
    let p = f.child("files");
    let service = Directories::start().unwrap();
    let sub = attach(&service, &p);
    assert!(list(&sub).0.items.is_empty());
    let src = p.join("a.txt");
    fs::write(&src, b"1").unwrap();
    assert_eq!(list(&sub).0.at(0).unwrap().size, 1);
    fs::write(&src, b"123456").unwrap();
    assert_eq!(list(&sub).0.at(0).unwrap().size, 6);
    let dst = p.join("A.txt");
    fs::rename(src, &dst).unwrap();
    let (renamed, stats) = list(&sub);
    assert_eq!(renamed.items.len(), 1);
    assert_eq!(renamed.at(0).unwrap().name, "A.txt");
    assert_eq!(stats.scans, 1);
    fs::create_dir(p.join("子目录")).unwrap();
    assert!(list(&sub).0.at(0).unwrap().folder);
    let moved = f.0.join("moved");
    fs::rename(&p, &moved).unwrap();
    assert!(matches!(next(&sub).listing, Err(Problem::Missing)));
    fs::rename(&moved, &p).unwrap();
    assert_eq!(list(&sub).0.items.len(), 2);
    fs::remove_dir(p.join("子目录")).unwrap();
    fs::remove_file(dst).unwrap();
    assert!(list(&sub).0.items.is_empty());
    fs::remove_dir(&p).unwrap();
    assert!(matches!(next(&sub).listing, Err(Problem::Missing)));
    fs::create_dir(&p).unwrap();
    assert!(list(&sub).0.items.is_empty());
}
#[test]
fn actual_overflow_reconciles_and_rearms() {
    let f = Fixture::new();
    let path = f.child("small-buffer");
    // A single long record exceeds the submitted 64 bytes. No synthetic
    // notification or mocked return value is involved.
    let service = Directories::with_capacity(64).unwrap();
    let sub = attach(&service, &path);
    list(&sub);
    let long = "文".repeat(80);
    fs::write(path.join(&long), b"one").unwrap();
    let (items, before) = list(&sub);
    println!("real overflow {before:?}");
    assert!(before.overflows >= 1 && before.scans >= 2);
    assert_eq!(items.at(0).unwrap().name, OsString::from(long));
    fs::create_dir(path.join("new")).unwrap();
    let (after, stats) = list(&sub);
    assert_eq!(after.items.len(), 2);
    assert_eq!(stats.scans, before.scans);
    assert!(stats.patches > before.patches);
}
#[test]
fn large_burst_matches_all_names_on_disk() {
    let f = Fixture::new();
    let path = f.child("burst");
    let service = Directories::start().unwrap();
    let sub = attach(&service, &path);
    list(&sub);
    for i in 0..1500 {
        let src = path.join(format!("old-{i}"));
        let dst = path.join(format!("新-{i}.txt"));
        fs::write(&src, b"one").unwrap();
        fs::rename(src, &dst).unwrap();
        if i % 3 == 0 {
            fs::remove_file(dst).unwrap();
        }
    }
    let expected: BTreeSet<_> = fs::read_dir(&path)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    let until = Instant::now() + Duration::from_secs(12);
    let stats = loop {
        let (snapshot, c) = list(&sub);
        let actual: BTreeSet<_> = snapshot.items.iter().map(|e| e.name.clone()).collect();
        if actual == expected {
            break c;
        }
        assert!(Instant::now() < until, "did not converge: {c:?}");
    };
    println!(
        "1500 creates + 1500 renames + 500 deletes, {} exact names {stats:?}",
        expected.len()
    );
    assert_eq!(expected.len(), 1000);
    assert!(stats.batches < 100 && stats.records > 0);
}
#[test]
fn rapid_cancellation_drains_pending_reads() {
    let f = Fixture::new();
    let dir = f.child("shutdown");
    let start = Instant::now();
    for _ in 0..24 {
        let service = Directories::start().unwrap();
        let sub = attach(&service, &dir);
        list(&sub);
        drop(service);
        drop(sub);
    }
    println!("24 shutdowns with pending reads: {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn missing_ancestor_recovers_in_stages_and_idle_wait_does_not_wake() {
    let f = Fixture::new();
    let parent = f.0.join("not-yet");
    let dir = parent.join("child");
    let service = Directories::start().unwrap();
    let sub = attach(&service, &dir);
    assert!(matches!(next(&sub).listing, Err(Problem::Missing)));
    fs::create_dir(&parent).unwrap();
    assert!(matches!(next(&sub).listing, Err(Problem::Missing)));
    fs::create_dir(&dir).unwrap();
    assert!(list(&sub).0.items.is_empty());
    let before = service.wakeups();
    assert!(receive(&sub, Duration::from_millis(450)).is_none());
    assert_eq!(service.wakeups(), before);
}

#[test]
fn manual_fallback_does_not_poll() {
    let f = Fixture::new();
    let dir = f.child("manual");
    let service = Directories::with_capacity(0).unwrap();
    let sub = attach(&service, &dir);
    let initial = next(&sub);
    assert!(!initial.stats.live);
    assert!(initial.listing.unwrap().items.is_empty());
    let before = service.wakeups();
    fs::write(dir.join("first"), "document").unwrap();
    assert!(receive(&sub, Duration::from_millis(400)).is_none());
    assert_eq!(service.wakeups(), before);
    assert!(sub.refresh());
    assert_eq!(next(&sub).listing.unwrap().items.len(), 1);
}

#[test]
fn freed_watch_slot_promotes_manual_source_and_catches_up() {
    let fixture = Fixture::new();
    let paths: Vec<_> = (0..=MAX_WATCHED)
        .map(|i| fixture.child(&i.to_string()))
        .collect();
    let service = Directories::start().unwrap();
    let mut live = Vec::new();
    for path in &paths[..MAX_WATCHED] {
        let sub = attach(&service, path);
        list(&sub);
        live.push(sub);
    }
    let path = &paths[MAX_WATCHED];
    let waiting = attach(&service, path);
    assert!(!next(&waiting).stats.live);
    fs::write(path.join("before.txt"), "a").unwrap();
    drop(live.pop());
    assert_eq!(list(&waiting).0.items.len(), 1);
    fs::write(path.join("after.txt"), "b").unwrap();
    let (items, stats) = list(&waiting);
    assert_eq!(items.items.len(), 2);
    assert_eq!(stats.scans, 2);
}
