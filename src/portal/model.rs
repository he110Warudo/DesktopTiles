use std::{
    cmp::Ordering,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sort {
    Name,
    Modified,
    Size,
}
impl Sort {
    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::Modified,
            Self::Modified => Self::Size,
            Self::Size => Self::Name,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Modified => "最新",
            Self::Size => "大小",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum IconKey {
    Folder,
    Type(String),
    Local(PathBuf, u64),
}
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub folder: bool,
    pub hidden: bool,
    pub key: IconKey,
    pub(super) folded: String,
    pub size: u64,
    pub modified: u64,
}
impl Entry {
    pub fn new(
        root: &Path,
        name: OsString,
        folder: bool,
        restricted: bool,
        hidden: bool,
        size: u64,
        modified: u64,
    ) -> Self {
        let folded = name.to_string_lossy().to_lowercase();
        let ext = Path::new(&folded)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let key = if folder {
            IconKey::Folder
        } else if !restricted && matches!(ext, "exe" | "ico") {
            IconKey::Local(root.join(&name), modified)
        } else {
            IconKey::Type(ext.to_owned())
        };
        Self {
            name,
            folder,
            hidden,
            key,
            folded,
            size,
            modified,
        }
    }
}
pub struct Listing {
    pub items: Arc<Vec<Arc<Entry>>>,
    pub order: Vec<usize>,
    pub skipped: usize,
}
impl Listing {
    pub fn sorted(items: Arc<Vec<Arc<Entry>>>, skipped: usize, sort: Sort) -> Self {
        let mut order: Vec<_> = (0..items.len()).collect();
        order.sort_unstable_by(|&i, &j| {
            let (a, b) = (&items[i], &items[j]);
            b.folder
                .cmp(&a.folder)
                .then_with(|| match sort {
                    Sort::Name => Ordering::Equal,
                    Sort::Modified => b.modified.cmp(&a.modified),
                    Sort::Size => b.size.cmp(&a.size),
                })
                .then_with(|| a.folded.cmp(&b.folded))
                .then_with(|| a.name.cmp(&b.name))
        });
        Self {
            items,
            order,
            skipped,
        }
    }
    pub fn at(&self, index: usize) -> Option<&Entry> {
        self.items.get(*self.order.get(index)?).map(Arc::as_ref)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Missing,
    Denied,
    Unsupported,
    Unavailable,
}
impl From<io::Error> for Problem {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::Missing,
            io::ErrorKind::PermissionDenied => Self::Denied,
            _ => Self::Unavailable,
        }
    }
}
impl Problem {
    pub fn label(self) -> &'static str {
        match self {
            Self::Missing => "找不到这个文件夹",
            Self::Denied => "没有权限读取此文件夹",
            Self::Unsupported => "请选择普通本地文件夹",
            Self::Unavailable => "此文件夹暂时不可用",
        }
    }
}
#[derive(Default)]
pub struct Selection(Option<usize>);
impl Selection {
    pub fn index(&self) -> Option<usize> {
        self.0
    }
    pub fn set(&mut self, i: Option<usize>, count: usize) -> bool {
        let next = i.filter(|&i| i < count);
        let changed = next != self.0;
        self.0 = next;
        changed
    }
    pub fn remap(&mut self, old: &Listing, new: &Listing) {
        self.0 = self.0.and_then(|i| old.at(i)).and_then(|selected| {
            new.order
                .iter()
                .position(|&i| new.items[i].name == selected.name)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorts_preserve_real_identity_and_folder_priority() {
        let root = Path::new(r"C:\local");
        let data = Arc::new(vec![
            Arc::new(Entry::new(root, "z.txt".into(), false, false, false, 3, 80)),
            Arc::new(Entry::new(root, "a.txt".into(), false, false, false, 1, 33)),
            Arc::new(Entry::new(root, "Last".into(), true, false, false, 0, 0)),
            Arc::new(Entry::new(root, "B.txt".into(), false, false, false, 9, 44)),
        ]);
        let a = Listing::sorted(data.clone(), 0, Sort::Name);
        let b = Listing::sorted(data.clone(), 0, Sort::Modified);
        let c = Listing::sorted(data, 0, Sort::Size);
        assert_eq!(a.order, [2, 1, 3, 0]);
        assert_eq!(b.order, [2, 0, 3, 1]);
        assert_eq!(c.order, [2, 3, 0, 1]);
        let mut sel = Selection::default();
        assert!(sel.set(Some(1), 4));
        assert!(!sel.set(Some(1), 4));
        sel.remap(&a, &b);
        assert_eq!(sel.index(), Some(3));
        assert!(sel.set(Some(4), 4));
        assert_eq!(sel.index(), None);
    }
    #[test]
    fn placeholders_do_not_use_per_file_icons() {
        for name in ["sync.exe", "图标.ico", "share.lnk"] {
            let e = Entry::new(
                Path::new(r"C:\local"),
                name.into(),
                false,
                true,
                false,
                1,
                0,
            );
            assert!(matches!(e.key, IconKey::Type(_)));
        }
        assert_eq!(
            Problem::from(io::Error::from_raw_os_error(5)),
            Problem::Denied
        );
        assert_eq!(
            Problem::from(io::Error::from_raw_os_error(3)),
            Problem::Missing
        );
    }
}
