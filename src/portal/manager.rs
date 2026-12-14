//! Window ownership stays on the message-pump thread. Never hold a registry
//! borrow over creation, destruction, modal UI or another call into User32.
use super::*;
use std::collections::HashMap;

pub struct Manager {
    cards: RefCell<HashMap<usize, Rc<App>>>,
    graphics: Rc<Graphics>,
    pool: jobs::Pool,
    pub diagnostics: bool,
    pub tray: std::cell::OnceCell<tray::Tray>,
    pub hidden: Cell<bool>,
    pub storage: RefCell<Option<storage::Storage>>,
    pub settings: RefCell<config::Settings>,
    pub modal: Cell<bool>,
}
thread_local! {
    static CURRENT:RefCell<Weak<Manager>>=const{RefCell::new(Weak::new())};
}
pub fn current() -> Option<Rc<Manager>> {
    CURRENT.with(|slot| slot.borrow().upgrade())
}
impl Manager {
    pub fn start(diagnostics: bool) -> Result<Rc<Self>> {
        let owner = Rc::new(Self {
            cards: RefCell::default(),
            graphics: Rc::new(Graphics::new()?),
            pool: jobs::Pool::start().map_err(|e| Error::new(E_FAIL, e.to_string()))?,
            diagnostics,
            tray: Default::default(),
            hidden: Cell::new(false),
            storage: RefCell::default(),
            settings: RefCell::default(),
            modal: Cell::new(false),
        });
        CURRENT.with(|slot| *slot.borrow_mut() = Rc::downgrade(&owner));
        Ok(owner)
    }
    pub fn get(&self, h: HWND) -> Option<Rc<App>> {
        self.cards.borrow().get(&(h.0 as usize)).cloned()
    }
    pub fn count(&self) -> usize {
        self.cards.borrow().len()
    }
    pub fn first(&self, h: HWND) -> bool {
        self.cards.borrow().keys().next() == Some(&(h.0 as usize))
    }
    pub fn remove(&self, h: HWND) {
        let removed = self.cards.borrow_mut().remove(&(h.0 as usize));
        if removed.is_some() && self.count() == 0 {
            // SAFETY: only the last card ends this thread's pump.
            unsafe { PostQuitMessage(0) }
        }
    }
    fn windows(&self) -> Vec<Rc<App>> {
        self.cards.borrow().values().cloned().collect()
    }
    pub fn show_all(&self, visible: bool) -> Result<()> {
        self.hidden.set(!visible);
        for app in self.windows() {
            if visible {
                // SAFETY: restore only a minimized card without giving it focus.
                unsafe {
                    if IsIconic(app.h).as_bool() {
                        let _ = ShowWindow(app.h, SW_SHOWNOACTIVATE);
                    }
                }
                app.host.show()?;
                app.change_layout(None, true)?;
            } else {
                // SAFETY: no registry borrow during synchronous visibility callbacks.
                unsafe {
                    let _ = ShowWindow(app.h, SW_HIDE);
                }
            }
        }
        Ok(())
    }
    pub fn arrange(&self) -> Result<bool> {
        let mut fixed = Vec::new();
        let mut movable = Vec::new();
        for app in self.windows() {
            // SAFETY: inspect only owned windows, without borrowing the registry.
            if app.moving.get() || unsafe { IsIconic(app.h) }.as_bool() {
                return Ok(false);
            }
            let r = display::bounds(app.h)?;
            if app.state.borrow().locked {
                fixed.push(r);
            } else {
                movable.push((app, r));
            }
        }
        movable.sort_by_cached_key(|(app, r)| {
            (std::cmp::Reverse(r.h), app.state.borrow().saved.id.clone())
        });
        let mut planned = Vec::new();
        for (app, r) in movable {
            let work = display::work_area(app.h)?;
            let Some(slot) = display::free_slot(r, work, &fixed, px(12, display::dpi(app.h)))
            else {
                return Ok(false);
            };
            fixed.push(slot);
            planned.push((app, slot));
        }
        for (app, r) in planned {
            display::place(app.h, r)?;
            let mut w = app.state.borrow().saved.clone();
            w.collapsed = app.state.borrow().expanded.is_some();
            display::remember(app.h, &mut w)?;
            app.state.borrow_mut().saved = w;
        }
        Ok(true)
    }
    pub fn all_locked(&self) -> bool {
        self.cards
            .borrow()
            .values()
            .all(|app| app.state.borrow().locked)
    }
    pub fn lock_all(&self, locked: bool) -> Result<()> {
        for app in self.windows() {
            app.state.borrow_mut().locked = locked;
            app.frame.invalidate(None)?;
        }
        Ok(())
    }
    pub fn apply_theme(&self, theme: config::Theme) -> Result<()> {
        let dark = match theme {
            config::Theme::System => system_dark(),
            config::Theme::Dark => true,
            config::Theme::Light => false,
        };
        for app in self.windows() {
            app.state.borrow_mut().dark = dark;
            app.frame.invalidate(None)?;
        }
        Ok(())
    }
    pub fn recover(&self, resume: bool) {
        let apps = self.windows();
        if resume && let Some(app) = apps.first() {
            app.workers.files.volumes_changed();
        }
        for app in apps {
            if app.moving.get() {
                continue;
            }
            let mut config = app.state.borrow().saved.clone();
            config.collapsed = app.state.borrow().expanded.is_some();
            // SAFETY: query owned window without retaining any mutable state.
            if unsafe { IsIconic(app.h) }.as_bool() {
                app.pending_layout.set(true);
                continue;
            }
            if let Ok(r) = display::restore(&config) {
                let _ = display::place(app.h, r);
            }
            if !self.hidden.get() {
                let _ = app.host.show();
                let _ = app.change_layout(Some(display::dpi(app.h)), resume);
            }
        }
    }
    pub fn save(&self) -> Result<()> {
        let storage = self.storage.borrow();
        let Some(writer) = storage.as_ref() else {
            return Ok(());
        };
        let mut cfg = config::Config {
            settings: self.settings.borrow().clone(),
            ..Default::default()
        };
        let cards: Vec<_> = self.cards.borrow().values().cloned().collect();
        for app in cards {
            let mut w = app.state.borrow().saved.clone();
            // Only an explicit user move/resize commits a new monitor. A
            // temporary fallback after unplug must not replace the home screen.
            let mut s = app.state.borrow_mut();
            w.collapsed = s.expanded.is_some();
            w.path = s.path.clone().unwrap_or_default();
            w.title = s.custom.clone().unwrap_or_default();
            w.locked = s.locked;
            w.view = if s.grid.list {
                config::View::List
            } else {
                config::View::Grid
            };
            w.sort.field = match s.sort {
                model::Sort::Name => config::Field::Name,
                model::Sort::Size => config::Field::Size,
                model::Sort::Modified => config::Field::Modified,
            };
            w.sort.ascending = s.sort == model::Sort::Name;
            s.saved = w.clone();
            cfg.widgets.push(w);
        }
        cfg.widgets.sort_by(|a, b| a.id.cmp(&b.id));
        writer.submit(cfg)
    }
    pub fn add(&self, path: Option<PathBuf>) -> Result<()> {
        self.create(path, None)
    }
    pub fn create(&self, path: Option<PathBuf>, saved: Option<config::Widget>) -> Result<()> {
        let handles: Vec<_> = self.cards.borrow().values().map(|a| a.h).collect();
        let mut occupied = Vec::new();
        let mut work = RECT::default();
        // SAFETY: User32 copies rectangles into stack storage. All handles are
        // ours and the static procedure handles messages before registration.
        let window = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&raw mut work).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )?;
            for h in handles {
                let mut r = RECT::default();
                if GetWindowRect(h, &mut r).is_ok() {
                    occupied.push(r)
                }
            }
            Window::create(
                CLASS,
                TITLE,
                Some(procedure),
                if let Some(w) = &saved {
                    display::restore(w)?.native()
                } else {
                    placement(work, &occupied, GetDpiForSystem().max(96))
                },
                WS_EX_LAYERED,
                CS_DBLCLKS,
            )?
        };
        let h = window.handle();
        // SAFETY: the guard remains the last field of this UI-thread card.
        let dpi = unsafe { GetDpiForWindow(h) };
        if dpi == 0 {
            return Err(E_FAIL.into());
        }
        let frame = Frame::new(h);
        let mut state = State::new(
            frame.size()?,
            dpi,
            match self.settings.borrow().theme {
                config::Theme::System => system_dark(),
                config::Theme::Dark => true,
                config::Theme::Light => false,
            },
        );
        if let Some(w) = saved {
            state.custom = (!w.title.is_empty()).then(|| w.title.clone());
            state.locked = w.locked;
            state.grid.list = w.view == config::View::List;
            state.sort = match w.sort.field {
                config::Field::Size => model::Sort::Size,
                config::Field::Modified => model::Sort::Modified,
                _ => model::Sort::Name,
            };
            state.expanded = w.collapsed.then(|| (px(w.size.height, dpi), dpi));
            state.saved = w;
        } else {
            state.saved = config::Widget::folder(PathBuf::new(), self.count());
        }
        if state.saved.monitor.id.is_none() && state.saved.monitor.interface.is_none() {
            display::remember(h, &mut state.saved)?;
        }
        let app = Rc::new(App {
            moving: Cell::new(false),
            pending_layout: Cell::new(false),
            h,
            host: DesktopHost::attach(h, Strategy::Anchor)?,
            workers: self.pool.connect(h),
            state: RefCell::new(state),
            frame,
            graphics: self.graphics.clone(),
            pressed: Cell::new(None),
            drag: Cell::new(None),
            minimized: Cell::new(false),
            picking: Cell::new(false),
            diagnostics: self.diagnostics,
            origin: Cell::new(POINT::default()),
            target: RefCell::default(),
            _window: window,
        });
        self.cards.borrow_mut().insert(h.0 as usize, app.clone());
        if let Some(dir) = path {
            app.state.borrow_mut().bind(dir, &app.workers)
        }
        if let Err(e) = app.host.show().and_then(|_| app.change_layout(None, true)) {
            self.remove(h);
            return Err(e);
        }
        Ok(())
    }
}

// Prefer a free rectangle, otherwise minimize overlap while leaving other
// title bars accessible. No rearrangement or writes to existing windows.
fn placement(work: RECT, others: &[RECT], dpi: u32) -> RECT {
    let width = px(START.0, dpi).min(work.right - work.left);
    let height = px(START.1, dpi).min(work.bottom - work.top);
    let gap = px(12, dpi);
    let bounds = |x: i32, y: i32| {
        let left = x.clamp(work.left, work.right - width);
        let top = y.clamp(work.top, work.bottom - height);
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    };
    let center = bounds(
        work.left + (work.right - work.left - width) / 2,
        work.top + (work.bottom - work.top - height) / 3,
    );
    if others.is_empty() {
        return center;
    }
    let mut choices = vec![center];
    for r in others {
        choices.extend([
            bounds(r.right + gap, r.top),
            bounds(r.left - width - gap, r.top),
            bounds(r.left, r.bottom + gap),
            bounds(r.left, r.top - height - gap),
            bounds(r.left + gap * 3, r.top + gap * 3),
        ]);
    }
    for x in [work.left + gap, work.right - width - gap] {
        for y in [work.top + gap, work.bottom - height - gap] {
            choices.push(bounds(x, y))
        }
    }
    choices
        .into_iter()
        .min_by_key(|a| {
            others
                .iter()
                .map(|b| {
                    let w = (a.right.min(b.right) - a.left.max(b.left)).max(0) as i64;
                    let h = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0) as i64;
                    let same = (a.top - b.top).abs() < gap * 2 && (a.left - b.left).abs() < gap * 2;
                    w * h
                        + if same {
                            width as i64 * height as i64 * others.len() as i64
                        } else {
                            0
                        }
                })
                .sum::<i64>()
        })
        .unwrap_or(center)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn place_inside_work_area_without_covering_first() {
        let work = RECT {
            left: 20,
            top: 50,
            right: 1940,
            bottom: 1070,
        };
        let first = placement(work, &[], 120);
        let second = placement(work, &[first], 120);
        assert!(first.right <= second.left || second.right <= first.left);
        assert!(
            second.left >= work.left
                && second.right <= work.right
                && second.top >= work.top
                && second.bottom <= work.bottom
        );
        let small = RECT {
            left: 0,
            top: 0,
            right: 320,
            bottom: 240,
        };
        assert_eq!(placement(small, &[], 120), small);
    }
}
