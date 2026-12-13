use crate::{
    jobs::{Icons, Read, Workers},
    layout::{Grid, Hit},
    model::{IconKey, Listing, Problem, Selection, Sort},
    shell::Pixels,
};
use desktop_host::cache::Cache;
use std::{collections::HashSet, path::PathBuf};
use windows::Win32::Foundation::SIZE;

pub struct Picture {
    pub id: u64,
    pub pixels: Pixels,
}
pub struct State {
    pub path: Option<PathBuf>,
    pub listing: Option<Listing>,
    pub problem: Option<Problem>,
    pub sort: Sort,
    pub selected: Selection,
    pub hover: Option<Hit>,
    pub grid: Grid,
    pub dark: bool,
    pub pending: bool,
    pub opening: bool,
    pub notice: Option<&'static str>,
    pub pictures: Cache<IconKey, Option<Picture>>,
    pub received: u64,
    pub requested: u64,
    pub scans: u64,
    pub opened: u64,
    pub last_click: Option<usize>,
    wheel: i32,
}
impl State {
    pub fn new(size: SIZE, dpi: u32, dark: bool) -> Self {
        Self {
            path: None,
            listing: None,
            problem: None,
            sort: Sort::Name,
            selected: Selection::default(),
            hover: None,
            grid: Grid::new(size, dpi, 0, 0),
            dark,
            pending: false,
            opening: false,
            notice: None,
            pictures: Cache::new(128),
            received: 0,
            requested: 0,
            scans: 0,
            opened: 0,
            last_click: None,
            wheel: 0,
        }
    }
    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .map(|path| {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| "DesktopTiles".into())
    }
    pub fn size(&self) -> SIZE {
        SIZE {
            cx: (self.grid.width * self.grid.dpi as f32 / 96.).round() as i32,
            cy: (self.grid.height * self.grid.dpi as f32 / 96.).round() as i32,
        }
    }
    pub fn layout(&mut self, size: SIZE, dpi: u32, row: usize, workers: &Workers) {
        let count = self.listing.as_ref().map_or(0, |l| l.items.len());
        self.grid = Grid::new(size, dpi, count, row);
        self.hover = None;
        self.last_click = None;
        self.request_icons(workers);
    }
    fn request_icons(&mut self, workers: &Workers) {
        workers.icons.cancel();
        let Some(list) = &self.listing else { return };
        let mut keys = Vec::new();
        let mut seen = HashSet::new();
        for i in self.grid.visible() {
            let Some(entry) = list.at(i) else { continue };
            if self.pictures.get(&entry.key).is_none() && seen.insert(&entry.key) {
                keys.push(entry.key.clone());
            }
        }
        if !keys.is_empty() {
            self.requested += keys.len() as u64;
            if !workers.icons.submit(keys) {
                self.notice = Some("系统图标暂不可用")
            }
        }
    }
    pub fn install_icons(&mut self, icons: Icons) {
        for (key, value) in icons {
            let image = value.map(|pixels| {
                self.received += 1;
                Picture {
                    id: self.received,
                    pixels,
                }
            });
            self.pictures.insert(key, image);
        }
    }
    pub fn bind(&mut self, path: PathBuf, workers: &Workers) {
        self.path = Some(path.clone());
        let previous = self.listing.take();
        self.selected = Selection::default();
        self.problem = None;
        self.notice = None;
        self.wheel = 0;
        self.layout(self.size(), self.grid.dpi, 0, workers);
        self.scans += 1;
        self.pending = workers
            .files
            .submit(Read::Folder(path, self.sort, previous));
        if !self.pending {
            self.problem = Some(Problem::Unavailable)
        }
    }
    pub fn resort(&mut self, workers: &Workers) -> bool {
        let Some(list) = &self.listing else {
            return false;
        };
        if self.pending {
            return false;
        }
        let next = self.sort.next();
        self.pending = workers
            .files
            .submit(Read::Order(list.items.clone(), list.skipped, next));
        if self.pending {
            self.sort = next
        } else {
            self.notice = Some("排序暂不可用")
        }
        self.last_click = None;
        true
    }
    pub fn install(&mut self, result: Result<Listing, Problem>, workers: &Workers) {
        self.pending = false;
        match result {
            Ok(list) => {
                if let Some(old) = &self.listing {
                    self.selected.remap(old, &list)
                }
                self.listing = Some(list);
                self.problem = None;
            }
            Err(problem) => {
                self.listing = None;
                self.problem = Some(problem);
            }
        }
        let row = self.selected.index().unwrap_or(0) / self.grid.cols;
        self.layout(self.size(), self.grid.dpi, row, workers);
    }
    pub fn scroll(&mut self, row: usize, workers: &Workers) -> bool {
        let next = row.min(self.grid.max_row);
        if next == self.grid.first_row {
            return false;
        }
        self.layout(self.size(), self.grid.dpi, next, workers);
        true
    }
    pub fn wheel(&mut self, delta: i32, workers: &Workers) -> bool {
        self.wheel += delta;
        let rows = self.wheel / 120;
        self.wheel %= 120;
        self.scroll(
            self.grid.first_row.saturating_add_signed(-(rows as isize)),
            workers,
        )
    }
    pub fn select(&mut self, index: Option<usize>) -> bool {
        self.last_click = index;
        let changed = self.selected.set(index, self.grid.count);
        self.notice.take().is_some() || changed
    }
    pub fn open(&mut self, i: usize, workers: &Workers) -> bool {
        if self.pending
            || self.opening
            || self.selected.index() != Some(i)
            || self.last_click.take() != Some(i)
        {
            return false;
        }
        let Some((dir, file)) = self
            .path
            .as_ref()
            .zip(self.listing.as_ref().and_then(|list| list.at(i)))
        else {
            return false;
        };
        self.opening = workers.open.submit(dir.join(&file.name));
        self.notice = if self.opening {
            None
        } else {
            Some("无法打开此项目")
        };
        true
    }
    pub fn status(&self) -> u64 {
        if self.pending {
            return 1;
        }
        match self.problem {
            Some(Problem::Missing) => 4,
            Some(Problem::Denied) => 5,
            Some(Problem::Unsupported) => 6,
            Some(Problem::Unavailable) => 7,
            None if self.path.is_none() => 0,
            None if self.grid.count == 0 => 2,
            None => 3,
        }
    }
}
