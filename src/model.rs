use crate::config::{Field, View, Widget};
use std::{collections::HashSet, ffi::OsString, path::Path, sync::Arc};
pub const HEADER: i32 = 48;
pub fn px(dip: i32, dpi: u32) -> i32 {
    (dip as f64 * dpi as f64 / 96.).round() as i32
}
pub fn dip(px: i32, dpi: u32) -> i32 {
    (px as f64 * 96. / dpi.max(1) as f64).round() as i32
}

#[derive(Default, Debug, Clone, Copy, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn fit(self, work: Self) -> Self {
        let w = self.w.min(work.w);
        let h = self.h.min(work.h);
        Self {
            x: self.x.clamp(work.x, work.x + work.w - w),
            y: self.y.clamp(work.y, work.y + work.h - h),
            w,
            h,
        }
    }
}
#[derive(Default, Debug)]
pub struct Entry {
    pub name: OsString,
    pub label: String,
    pub folded: String,
    pub ext: String,
    pub dir: bool,
    pub hidden: bool,
    pub restricted: bool,
    pub size: u64,
    pub modified: u64,
}
impl Entry {
    pub fn display(&self, show: bool) -> &str {
        if self.dir || show {
            &self.label
        } else {
            Path::new(&self.label)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&self.label)
        }
    }
}
pub type Items = Vec<Arc<Entry>>;
pub fn sorted(items: &[Arc<Entry>], w: &Widget) -> Items {
    let types: Vec<_> = w
        .filter
        .split([',', ' ', ';'])
        .map(|s| s.trim().trim_start_matches('.').to_lowercase())
        .filter(|x| !x.is_empty())
        .collect();
    let mut result: Vec<_> = items
        .iter()
        .filter(|i| {
            (w.show_hidden || !i.hidden) && (types.is_empty() || i.dir || types.contains(&i.ext))
        })
        .cloned()
        .collect();
    result.sort_unstable_by(|a, b| {
        b.dir.cmp(&a.dir).then_with(|| {
            let order = match w.sort.field {
                Field::Name => a.folded.cmp(&b.folded),
                Field::Size => a.size.cmp(&b.size),
                Field::Modified => a.modified.cmp(&b.modified),
                Field::Type => a.ext.cmp(&b.ext),
            }
            .then_with(|| a.folded.cmp(&b.folded))
            .then_with(|| a.name.cmp(&b.name));
            if w.sort.ascending {
                order
            } else {
                order.reverse()
            }
        })
    });
    result
}
#[derive(Default)]
pub struct Selection {
    pub names: HashSet<OsString>,
    pub focus: Option<usize>,
    anchor: Option<usize>,
}
impl Selection {
    pub fn choose(&mut self, items: &Items, i: usize, ctrl: bool, shift: bool) {
        let Some(entry) = items.get(i) else { return };
        if !ctrl {
            self.names.clear()
        }
        if shift {
            let start = self.anchor.unwrap_or(0).min(items.len() - 1);
            self.names.extend(
                items[start.min(i)..=start.max(i)]
                    .iter()
                    .map(|e| e.name.clone()),
            );
        } else {
            self.anchor = Some(i);
            if !ctrl || !self.names.remove(&entry.name) {
                self.names.insert(entry.name.clone());
            }
        }
        self.focus = Some(i);
    }
    pub fn reconcile(&mut self, old: &Items, new: &Items) {
        let find = |idx: Option<usize>| {
            let name = &old.get(idx?)?.name;
            new.iter().position(|e| e.name == *name)
        };
        self.focus = find(self.focus);
        self.anchor = find(self.anchor);
        if !self.names.is_empty() {
            self.names = new
                .iter()
                .filter(|e| self.names.contains(&e.name))
                .map(|e| e.name.clone())
                .collect();
        }
    }
}
#[derive(Clone, Copy)]
pub struct Layout {
    pub width: i32,
    pub height: i32,
    pub columns: i32,
    pub row: i32,
    pub scroll: i32,
    pub max_scroll: i32,
    pub count: usize,
}
impl Layout {
    pub fn new(w: &Widget, width: i32, height: i32, count: usize, scroll: i32) -> Self {
        let size = w.appearance.icon_size;
        let (columns, row) = match w.view {
            View::Grid => (((width - 20) / (size + 48).max(90)).max(1), size + 51),
            View::List => (1, size.clamp(22, 48) + 18),
        };
        let rows = (count as i32 + columns - 1) / columns;
        let max_scroll = (rows.saturating_mul(row) - (height - HEADER - 12)).max(0);
        Self {
            width,
            height,
            columns,
            row,
            scroll: scroll.clamp(0, max_scroll),
            max_scroll,
            count,
        }
    }
    pub fn visible(&self) -> std::ops::Range<usize> {
        let start = self.scroll / self.row * self.columns;
        let end = ((self.scroll + (self.height - HEADER).max(0) + self.row - 1) / self.row)
            * self.columns;
        start as usize..(end as usize).min(self.count)
    }
    pub fn rect(&self, i: usize) -> Rect {
        let width = (self.width - 20).max(1) / self.columns;
        Rect {
            x: 10 + i as i32 % self.columns * width,
            y: HEADER + 4 + i as i32 / self.columns * self.row - self.scroll,
            w: width - 2,
            h: self.row - 2,
        }
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if y < HEADER || y >= self.height - 5 {
            return None;
        }
        self.visible().find(|&i| {
            let r = self.rect(i);
            x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
        })
    }
    pub fn reveal(&self, i: usize) -> i32 {
        let r = self.rect(i);
        (self.scroll + (r.y - HEADER - 4).min(0) + (r.y + r.h - self.height + 6).max(0))
            .clamp(0, self.max_scroll)
    }
}
pub struct Cache<K, V> {
    items: std::collections::HashMap<K, (u64, V)>,
    tick: u64,
    limit: usize,
}
impl<K: std::hash::Hash + Eq + Clone, V> Cache<K, V> {
    pub fn new(limit: usize) -> Self {
        Self {
            items: Default::default(),
            tick: 0,
            limit,
        }
    }
    pub fn get(&mut self, k: &K) -> Option<&V> {
        let (last, v) = self.items.get_mut(k)?;
        self.tick += 1;
        *last = self.tick;
        Some(v)
    }
    pub fn insert(&mut self, k: K, v: V) {
        self.tick += 1;
        self.items.insert(k, (self.tick, v));
        if self.items.len() > self.limit
            && let Some(old) = self
                .items
                .iter()
                .min_by_key(|(_, v)| v.0)
                .map(|(k, _)| k.clone())
        {
            self.items.remove(&old);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpi_and_restore() {
        for dpi in [96, 120, 144, 192] {
            assert_eq!(dip(px(-123, dpi), dpi), -123);
        }
        let work = Rect {
            x: -1920,
            y: 0,
            w: 1920,
            h: 1040,
        };
        let fitted = Rect {
            x: 5000,
            y: -80,
            w: 400,
            h: 1200,
        }
        .fit(work);
        assert_eq!(
            fitted,
            Rect {
                x: -400,
                y: 0,
                w: 400,
                h: 1040
            }
        );
    }
    #[test]
    fn virtual_scroll() {
        let l = Layout::new(&Widget::default(), 420, 350, 100_000, i32::MAX);
        assert!(l.visible().len() < 25 && l.visible().contains(&99_999));
        let r = l.rect(99_999);
        assert_eq!(l.hit(r.x + 1, r.y + 1), Some(99_999));
        assert_eq!(l.hit(15, 15), None);
    }
    fn items() -> Items {
        ["b", "c", "a", "d"]
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                Arc::new(Entry {
                    name: s.into(),
                    folded: s.into(),
                    size: i as u64,
                    dir: i == 3,
                    ..Default::default()
                })
            })
            .collect()
    }
    #[test]
    fn sort_and_filter() {
        let mut w = Widget::default();
        assert_eq!(sorted(&items(), &w)[1].name, "a");
        w.sort.field = Field::Size;
        w.sort.ascending = false;
        assert_eq!(sorted(&items(), &w)[3].name, "b");
        w.filter = "txt".into();
        assert_eq!(sorted(&items(), &w).len(), 1);
    }
    #[test]
    fn selection() {
        let mut s = Selection::default();
        let rows = items();
        s.choose(&rows, 1, false, false);
        s.choose(&rows, 3, false, true);
        s.choose(&rows, 2, true, false);
        assert_eq!(s.names.len(), 2);
        s.reconcile(&rows, &sorted(&rows, &Widget::default()));
        assert_eq!(s.focus, Some(1));
        assert!(s.names.contains(&OsString::from("c")));
    }
    #[test]
    fn lru() {
        let mut c = Cache::new(2);
        c.insert(1, 1);
        c.insert(2, 2);
        c.get(&1);
        c.insert(3, 3);
        assert!(c.get(&2).is_none());
        assert_eq!(c.get(&1), Some(&1));
    }
}
