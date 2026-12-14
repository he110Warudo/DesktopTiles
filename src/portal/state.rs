use crate::{
    jobs::{Icons, Workers},
    layout::{Grid, Hit},
    model::{IconKey, Listing, Problem, Selection, Sort},
    shell::Pixels,
    watch::{Stats, Subscription, Update},
};
use desktop_tiles::cache::Cache;
use std::{collections::HashSet, path::PathBuf, sync::Arc};
use windows::Win32::Foundation::SIZE;

pub struct Picture {
    pub id: u64,
    pub pixels: Arc<Pixels>,
}
pub struct State {
    pub saved: crate::config::Widget,
    pub custom: Option<String>,
    pub locked: bool,
    pub expanded: Option<(i32, u32)>,
    pub path: Option<PathBuf>,
    pub listing: Option<Arc<Listing>>,
    pub subscription: Option<Subscription>,
    pub stats: Stats,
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
    pub opened: u64,
    pub last_click: Option<usize>,
    wheel: i32,
}
impl State {
    pub fn new(size: SIZE, dpi: u32, dark: bool) -> Self {
        Self {
            saved: Default::default(),
            custom: None,
            locked: false,
            expanded: None,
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
            subscription: None,
            stats: Stats::default(),
            opened: 0,
            last_click: None,
            wheel: 0,
        }
    }
    pub fn title(&self) -> String {
        if let Some(title) = &self.custom {
            return title.clone();
        }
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
        let count = self.listing.as_ref().map_or(0, |l| l.order.len());
        self.grid = Grid::with_view(size, dpi, count, row, self.grid.list);
        self.hover = None;
        self.last_click = None;
        self.request_icons(workers);
    }
    fn request_icons(&mut self, workers: &Workers) {
        workers.icons.cancel();
        if self.expanded.is_some() {
            return;
        }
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
        self.notice = None;
        self.last_click = None;
        if self.path.as_ref() == Some(&path)
            && let Some(sub) = &self.subscription
        {
            self.pending = sub.refresh();
            if !self.pending {
                self.notice = Some("监听已停止，请更换文件夹")
            }
            return;
        }
        self.subscription = None;
        self.path = Some(path.clone());
        self.listing = None;
        self.stats = Stats::default();
        self.selected = Selection::default();
        self.problem = None;
        self.wheel = 0;
        self.layout(self.size(), self.grid.dpi, 0, workers);
        self.subscription =
            workers
                .files
                .subscribe(path, self.sort, self.saved.show_hidden, workers.hwnd);
        self.pending = self.subscription.as_ref().is_some_and(|sub| {
            self.saved.filter.is_empty() || sub.filter(self.saved.filter.clone())
        });
        if !self.pending {
            self.problem = Some(Problem::Unavailable)
        }
    }
    pub fn resort(&mut self) -> bool {
        if self.listing.is_none() || self.pending {
            return false;
        }
        let next = self.sort.next();
        self.pending = self
            .subscription
            .as_ref()
            .is_some_and(|sub| sub.order(next));
        if self.pending {
            self.sort = next;
        } else {
            self.notice = Some("排序暂不可用")
        }
        self.last_click = None;
        true
    }
    pub fn install(&mut self, update: Update, workers: &Workers) {
        let mut row = self.grid.first_row;
        self.stats = update.stats;
        match update.listing {
            Ok(list) => {
                if let Some(old) = &self.listing {
                    let was_visible = self
                        .selected
                        .index()
                        .is_some_and(|i| self.grid.visible().contains(&i));
                    self.selected.remap(old, &list);
                    if let Some(index) = self.selected.index() {
                        let target = index / self.grid.cols;
                        if self.pending {
                            row = target;
                        } else if was_visible {
                            row = row
                                .min(target)
                                .max((target + 1).saturating_sub(self.grid.rows));
                        }
                    }
                }
                self.listing = Some(list);
                self.problem = None;
            }
            Err(problem) => {
                self.listing = None;
                self.selected = Selection::default();
                self.problem = Some(problem);
                row = 0;
            }
        }
        self.pending = false;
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
