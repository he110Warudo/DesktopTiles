use std::ops::Range;
use windows::Win32::{
    Foundation::*, Graphics::Direct2D::Common::D2D_RECT_F, UI::WindowsAndMessaging::*,
};
pub const MIN: (i32, i32) = (344, 244);
pub const MAX: (i32, i32) = (1050, 874);
pub const START: (i32, i32) = (472, 400);
pub const FOLDED: i32 = 58;
pub const TOP: f32 = 62.;
pub const FOOT: f32 = 42.;
pub fn px(dip: i32, dpi: u32) -> i32 {
    ((dip as i64 * dpi as i64 + 48) / 96) as i32
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
pub fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Exit,
    Add,
    Edit,
    Lock,
    Fold,
    View,
    Folder,
    Search,
    Sort,
    Refresh,
    Close,
    Choose,
    Item(usize),
    Track,
    Empty,
}
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub list: bool,
    pub width: f32,
    pub height: f32,
    pub dpi: u32,
    pub count: usize,
    pub cols: usize,
    pub rows: usize,
    pub first_row: usize,
    pub max_row: usize,
    cell_w: f32,
    cell_h: f32,
}
impl Grid {
    pub fn new(size: SIZE, dpi: u32, count: usize, first: usize) -> Self {
        Self::with_view(size, dpi, count, first, false)
    }
    pub fn with_view(size: SIZE, dpi: u32, count: usize, first: usize, list: bool) -> Self {
        let scale = 96. / dpi as f32;
        let (width, height) = (size.cx as f32 * scale, size.cy as f32 * scale);
        let w = (width - 32.).max(1.);
        let h = (height - TOP - FOOT).max(1.);
        let cols = if list {
            1
        } else {
            ((w / 104.) as usize).clamp(1, 10)
        };
        let rows = if list {
            ((h / 42.) as usize).clamp(1, 20)
        } else {
            ((h / 94.) as usize).clamp(1, 9)
        };
        let max_row = count.div_ceil(cols).saturating_sub(rows);
        Self {
            list,
            width,
            height,
            dpi,
            count,
            cols,
            rows,
            first_row: first.min(max_row),
            max_row,
            cell_w: w / cols as f32,
            cell_h: h / rows as f32,
        }
    }
    pub fn visible(self) -> Range<usize> {
        let start = self.first_row * self.cols;
        start..start.saturating_add(self.rows * self.cols).min(self.count)
    }
    /// Retain the old top item, but keep a previously visible selection in view.
    pub fn resized_row(self, next: Self, selected: Option<usize>) -> usize {
        let old = self.visible();
        let mut row = old.start / next.cols;
        if let Some(i) = selected.filter(|i| old.contains(i)) {
            let target = i / next.cols;
            row = row.min(target).max((target + 1).saturating_sub(next.rows));
        }
        row.min(next.max_row)
    }
    pub fn cell(self, i: usize) -> D2D_RECT_F {
        let x = 12. + (i % self.cols) as f32 * self.cell_w;
        let y = TOP + (i / self.cols - self.first_row) as f32 * self.cell_h;
        rect(x + 3., y + 3., self.cell_w - 6., self.cell_h - 6.)
    }
    pub fn area(self, r: D2D_RECT_F) -> RECT {
        let scale = self.dpi as f32 / 96.;
        RECT {
            left: ((r.left * scale).floor() as i32 - 2).max(0),
            top: ((r.top * scale).floor() as i32 - 2).max(0),
            right: (r.right * scale).ceil() as i32 + 2,
            bottom: (r.bottom * scale).ceil() as i32 + 2,
        }
    }
    pub fn thumb(self) -> D2D_RECT_F {
        let h = self.height - TOP - FOOT;
        let len = (h * self.rows as f32 / (self.rows + self.max_row) as f32).max(24.);
        rect(
            self.width - 13.,
            TOP + (h - len) * self.first_row as f32 / self.max_row.max(1) as f32,
            4.,
            len,
        )
    }
    pub fn row_at(self, y: f32, offset: f32) -> usize {
        let thumb = self.thumb();
        let travel = (self.height - TOP - FOOT - (thumb.bottom - thumb.top)).max(1.);
        (((y - TOP - offset) / travel).clamp(0., 1.) * self.max_row as f32).round() as usize
    }
    pub fn button(self, hit: Hit) -> D2D_RECT_F {
        match hit {
            Hit::Fold => rect(self.width - 189., 13., 32., 32.),
            Hit::View => rect(self.width - 153., self.height - 36., 32., 28.),
            Hit::Lock => rect(self.width - 118., self.height - 36., 32., 28.),
            Hit::Edit => rect(self.width - 83., self.height - 36., 32., 28.),
            Hit::Exit => rect(self.width - 188., self.height - 36., 32., 28.),
            Hit::Add => rect(self.width - 48., self.height - 36., 32., 28.),
            Hit::Folder => rect(14., 11., 38., 36.),
            Hit::Search => rect(self.width - 153., 13., 30., 32.),
            Hit::Sort => rect(self.width - 123., 13., 40., 32.),
            Hit::Refresh => rect(self.width - 81., 13., 32., 32.),
            Hit::Close => rect(self.width - 46., 13., 32., 32.),
            Hit::Choose => rect(self.width / 2. - 66., self.height / 2. + 29., 132., 34.),
            Hit::Item(i) if self.visible().contains(&i) => self.cell(i),
            Hit::Track => rect(self.width - 19., TOP, 13., self.height - TOP - FOOT),
            _ => rect(0., 0., self.width, self.height),
        }
    }
    pub fn point(self, p: POINT) -> (f32, f32) {
        (
            p.x as f32 * 96. / self.dpi as f32,
            p.y as f32 * 96. / self.dpi as f32,
        )
    }
    pub fn folded(self) -> bool {
        self.height < TOP
    }
    pub fn hit(self, p: POINT) -> Option<Hit> {
        let (x, y) = self.point(p);
        if x < 0. || x >= self.width || y < 0. || y >= self.height {
            return None;
        }
        for hit in [
            Hit::Folder,
            Hit::Fold,
            Hit::Search,
            Hit::Sort,
            Hit::Refresh,
            Hit::Close,
        ] {
            if contains(self.button(hit), x, y) {
                return Some(hit);
            }
        }
        if self.folded() || y < TOP - 4. {
            return None;
        }
        for hit in [Hit::Exit, Hit::View, Hit::Lock, Hit::Edit, Hit::Add] {
            if contains(self.button(hit), x, y) {
                return Some(hit);
            }
        }
        if self.count == 0 && contains(self.button(Hit::Choose), x, y) {
            return Some(Hit::Choose);
        }
        if self.max_row > 0 && contains(self.button(Hit::Track), x, y) {
            return Some(Hit::Track);
        }
        if let Some(i) = self.visible().find(|&i| contains(self.cell(i), x, y)) {
            return Some(Hit::Item(i));
        }
        Some(Hit::Empty)
    }
    pub fn nonclient(self, p: POINT, locked: bool) -> u32 {
        if locked {
            return HTCLIENT;
        }
        if self.folded() {
            return if self.hit(p).is_some() {
                HTCLIENT
            } else {
                HTCAPTION
            };
        }
        let (x, y) = self.point(p);
        match (x < 6., x >= self.width - 6., y < 6., y >= self.height - 6.) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ if self.hit(p).is_some() => HTCLIENT,
            _ => HTCAPTION,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_fold_lock_and_controls() {
        for dpi in [96, 120, 144, 168, 192] {
            let size = SIZE {
                cx: px(MIN.0, dpi),
                cy: px(MIN.1, dpi),
            };
            let list = Grid::with_view(size, dpi, 50, 0, true);
            assert_eq!(list.cols, 1);
            assert_eq!(list.visible(), 0..3);
            for hit in [
                Hit::Exit,
                Hit::View,
                Hit::Lock,
                Hit::Edit,
                Hit::Add,
                Hit::Fold,
            ] {
                let r = list.button(hit);
                assert_eq!(
                    list.hit(POINT {
                        x: px(r.left as i32 + 12, dpi),
                        y: px(r.top as i32 + 12, dpi)
                    }),
                    Some(hit)
                );
            }
            let folded = Grid::new(
                SIZE {
                    cy: px(FOLDED, dpi),
                    ..size
                },
                dpi,
                0,
                0,
            );
            assert!(folded.folded());
            let p = POINT {
                x: px(88, dpi),
                y: 22,
            };
            assert_eq!(folded.nonclient(p, false), HTCAPTION);
            assert_eq!(list.nonclient(p, true), HTCLIENT);
            assert_eq!(list.nonclient(POINT::default(), true), HTCLIENT);
        }
    }
    #[test]
    fn shrinking_restores_the_last_selected_item() {
        let wide = Grid::new(SIZE { cx: 740, cy: 520 }, 96, 4097, usize::MAX);
        let small = Grid::new(SIZE { cx: 472, cy: 400 }, 96, 4097, 0);
        let next = wide.resized_row(small, Some(4096));
        assert_eq!(next, small.max_row);
        assert_eq!(
            wide.resized_row(small, Some(0)),
            wide.visible().start / small.cols
        );
    }
    #[test]
    fn only_visible_slots_at_every_dpi() {
        for dpi in [96, 120, 144, 168, 192, 240] {
            let size = SIZE {
                cx: px(START.0, dpi),
                cy: px(START.1, dpi),
            };
            let first = Grid::new(size, dpi, 100_003, 0);
            assert_eq!(first.visible(), 0..12);
            let last = Grid::new(size, dpi, 100_003, usize::MAX);
            assert_eq!(last.visible().end, 100_003);
            assert!(last.visible().len() <= 12);
            for i in last.visible() {
                let r = last.cell(i);
                let p = POINT {
                    x: px(r.left as i32 + 12, dpi),
                    y: px(r.top as i32 + 12, dpi),
                };
                assert_eq!(last.hit(p), Some(Hit::Item(i)));
                assert_eq!(last.nonclient(p, false), HTCLIENT);
            }
            assert_eq!(last.row_at(0., 0.), 0);
            assert_eq!(last.row_at(last.height, 0.), last.max_row);
            assert_eq!(Grid::new(size, dpi, 0, 80).visible(), 0..0);
        }
    }
}
