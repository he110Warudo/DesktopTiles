use crate::{
    config::Widget,
    desktop,
    filesystem::Snapshot,
    icons::Key,
    model::{self, Items, Layout, Rect, Selection, px},
    renderer::Surface,
    shell::Target,
};
use std::{collections::HashSet, path::PathBuf, sync::Arc};
use windows::Win32::{Foundation::*, Graphics::Gdi::InvalidateRect};

pub struct Card {
    pub h: HWND,
    pub cfg: Widget,
    pub data: Option<Arc<Snapshot>>,
    pub items: Items,
    pub selection: Selection,
    pub hover: Option<usize>,
    pub scroll: i32,
    pub down: Option<(i32, i32, usize, bool)>,
    pub surface: Option<Surface>,
    pub target: Option<Target>,
    pub focused: bool,
    pub tip: Option<crate::ui::Tooltip>,
}
impl Card {
    pub fn new(h: HWND, cfg: Widget) -> Self {
        Self {
            h,
            cfg,
            data: None,
            items: vec![],
            selection: Selection::default(),
            hover: None,
            scroll: 0,
            down: None,
            surface: None,
            target: None,
            focused: false,
            tip: None,
        }
    }
    pub fn layout(&self) -> Layout {
        let dpi = desktop::dpi(self.h);
        let r = desktop::bounds(self.h).unwrap_or_default();
        Layout::new(
            &self.cfg,
            model::dip(r.w, dpi),
            model::dip(r.h, dpi),
            self.items.len(),
            self.scroll,
        )
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter(|e| self.selection.names.contains(&e.name))
            .map(|e| self.cfg.path.join(&e.name))
            .collect()
    }
    pub fn update(&mut self) {
        let new = self
            .data
            .as_ref()
            .map(|s| model::sorted(&s.items, &self.cfg))
            .unwrap_or_default();
        self.selection.reconcile(&self.items, &new);
        self.items = new;
        self.down = None;
        self.hover = None;
        self.tip = None;
        self.scroll = self.layout().scroll;
        self.redraw()
    }
    pub fn redraw(&self) {
        self.dirty(None)
    }
    fn dirty(&self, r: Option<Rect>) {
        let d = desktop::dpi(self.h);
        let area = r.map(|r| RECT {
            left: px(r.x, d) - 2,
            top: px(r.y, d) - 2,
            right: px(r.x + r.w, d) + 2,
            bottom: px(r.y + r.h, d) + 2,
        });
        // SAFETY: InvalidateRect copies the optional rectangle synchronously.
        unsafe {
            let _ = InvalidateRect(Some(self.h), area.as_ref().map(std::ptr::from_ref), false);
        }
    }
    pub fn set_hover(&mut self, next: Option<usize>) {
        if self.hover == next {
            return;
        }
        let l = self.layout();
        self.tip = None;
        for i in [self.hover, next].into_iter().flatten() {
            self.dirty(Some(l.rect(i)))
        }
        self.hover = next;
    }
    pub fn images(&self, ready: &HashSet<Key>, thumbs: bool) {
        if self.cfg.collapsed || ready.is_empty() {
            return;
        }
        let l = self.layout();
        for i in l.visible() {
            if ready.contains(&Key::for_item(&self.cfg.path, &self.items[i], thumbs)) {
                self.dirty(Some(l.rect(i)))
            }
        }
    }
}
