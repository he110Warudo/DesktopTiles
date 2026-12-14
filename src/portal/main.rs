#![windows_subsystem = "windows"]

mod card;
mod config;
mod display;
#[cfg(test)]
mod fixture;
mod index;
mod jobs;
mod layout;
mod manager;
mod model;
mod recovery;
mod search;
mod settings;
mod shell;
mod state;
mod storage;
mod title;
mod transfer;
mod tray;
mod watch;
mod watch_io;
use desktop_tiles::{
    DesktopHost, Strategy, Window,
    frame::{Frame, point, system_dark},
    message_loop,
    renderer::Graphics,
};
use jobs::{IMAGES, LISTED, OPENED, Workers};
use layout::{Grid, Hit, MAX, MIN, START, px, rect};
use state::State;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::{ClientToScreen, ScreenToClient},
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*,
        },
    },
    core::*,
};
const CLASS: PCWSTR = w!("DesktopTiles.FolderPortal");
const TITLE: PCWSTR = w!("DesktopTiles");
const STATS: u32 = WM_APP + 10;
const SNAPSHOT: u32 = WM_APP + 13;

struct App {
    h: HWND,
    host: DesktopHost,
    workers: Workers,
    frame: Frame,
    graphics: Rc<Graphics>,
    state: RefCell<State>,
    pressed: Cell<Option<Hit>>,
    drag: Cell<Option<f32>>,
    minimized: Cell<bool>,
    moving: Cell<bool>,
    pending_layout: Cell<bool>,
    picking: Cell<bool>,
    diagnostics: bool,
    origin: Cell<POINT>,
    target: RefCell<Option<transfer::Target>>,
    _window: Window,
}
impl App {
    fn grid(&self) -> Grid {
        self.state.borrow().grid
    }
    fn change_layout(&self, dpi: Option<u32>, forced: bool) -> Result<()> {
        if !self.frame.visible() {
            return Ok(());
        }
        let size = self.frame.size()?;
        let mut state = self.state.borrow_mut();
        if size.cx <= 0 || size.cy <= 0 {
            return Ok(());
        }
        let grid = state.grid;
        let dpi = dpi.unwrap_or(grid.dpi);
        if !forced && size == state.size() && dpi == grid.dpi {
            return Ok(());
        }
        let next = Grid::with_view(size, dpi, grid.count, 0, grid.list);
        let row = grid.resized_row(next, state.selected.index());
        state.layout(size, dpi, row, &self.workers);
        drop(state);
        self.pressed.set(None);
        self.drag.set(None);
        self.frame.invalidate(None)
    }
    fn fold(&self) -> Result<()> {
        let g = self.grid();
        let previous = self.state.borrow().expanded;
        let size = self.frame.size()?;
        let height = match previous {
            Some((cy, dpi)) => {
                ((cy as i64 * g.dpi as i64 + dpi as i64 / 2) / dpi as i64).clamp(1, 4096) as i32
            }
            None => px(layout::FOLDED, g.dpi),
        };
        self.state.borrow_mut().expanded = if previous.is_some() {
            None
        } else {
            Some((size.cy, g.dpi))
        };
        // SAFETY: only resize our live window, reentrant layout holds no borrows.
        if let Err(e) = unsafe {
            SetWindowPos(
                self.h,
                None,
                0,
                0,
                size.cx,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
            )
        } {
            self.state.borrow_mut().expanded = previous;
            return Err(e);
        }
        Ok(())
    }
    fn pick(&self) -> Result<()> {
        let Some(owner) = manager::current() else {
            return Ok(());
        };
        if owner.modal.replace(true) {
            return Ok(());
        }
        // A modal COM dialog pumps messages. Do not borrow the card across Show.
        self.picking.set(true);
        let result = shell::pick(self.h);
        owner.modal.set(false);
        self.picking.set(false);
        self.host.show()?;
        match result {
            Ok(Some(dir)) => {
                drop(self.target.take());
                self.state.borrow_mut().bind(dir, &self.workers)
            }
            Ok(None) => return Ok(()),
            Err(_) => self.state.borrow_mut().notice = Some("未能打开目录选择器"),
        }
        self.frame.invalidate(None)
    }
    fn set_query(&self, text: String) -> Result<()> {
        let mut s = self.state.borrow_mut();
        if s.saved.filter != text {
            if let Some(sub) = &s.subscription {
                if !sub.filter(text.clone()) {
                    s.notice = Some("筛选暂不可用");
                    drop(s);
                    return self.frame.invalidate(None);
                }
                s.pending = true;
            }
            s.saved.filter = text;
            s.notice = None;
            s.selected = Default::default();
            s.listing = None;
            let (size, dpi) = (s.size(), s.grid.dpi);
            s.layout(size, dpi, 0, &self.workers);
        }
        drop(s);
        self.frame.invalidate(None)
    }
    fn click(&self, hit: Hit) -> Result<()> {
        let Some(owner) = manager::current() else {
            return Ok(());
        };
        if hit == Hit::Search {
            if owner.modal.replace(true) {
                return Ok(());
            }
            self.picking.set(true);
            let initial = self.state.borrow().saved.clone();
            let result = search::show(self.h, &initial);
            owner.modal.set(false);
            self.picking.set(false);
            self.host.show()?;
            if let Some(o) = result? {
                {
                    let mut state = self.state.borrow_mut();
                    state.saved.snap_edges = o.edges;
                    state.saved.snap_grid = o.grid;
                    state.saved.palette = o.palette;
                }
                self.set_query(o.text)?;
            }
            return Ok(());
        }
        if hit == Hit::Choose && self.state.borrow().pending {
            return Ok(());
        }
        if hit == Hit::Choose
            && self.state.borrow().listing.is_some()
            && !self.state.borrow().saved.filter.is_empty()
        {
            return self.set_query(String::new());
        }
        if matches!(hit, Hit::Folder | Hit::Choose) {
            return self.pick();
        }
        match hit {
            Hit::Exit => {
                if !owner.modal.get() {
                    owner.save()?;
                    // SAFETY: exit this thread's pump with all cards still registered.
                    unsafe { PostQuitMessage(0) }
                }
                return Ok(());
            }
            Hit::Close => {
                if owner.count() == 1 {
                    owner.save()?;
                }
                if !self.picking.get() {
                    owner.remove(self.h)
                }
                return Ok(());
            }
            Hit::Add => {
                if owner.add(None).is_err() {
                    self.state.borrow_mut().notice = Some("无法创建卡片");
                    self.frame.invalidate(None)?;
                }
                return Ok(());
            }
            Hit::Fold => return self.fold(),
            Hit::Edit => {
                if owner.modal.replace(true) {
                    return Ok(());
                }
                self.picking.set(true);
                let initial = self.state.borrow().custom.clone().unwrap_or_default();
                let result = title::edit(self.h, initial);
                owner.modal.set(false);
                self.picking.set(false);
                match result {
                    Ok(Some(name)) => {
                        self.state.borrow_mut().custom = (!name.is_empty()).then_some(name)
                    }
                    Ok(None) => {}
                    Err(_) => self.state.borrow_mut().notice = Some("无法打开名称编辑器"),
                }
                self.host.show()?;
                return self.frame.invalidate(None);
            }
            _ => {}
        }
        let changed = {
            let mut s = self.state.borrow_mut();
            match hit {
                Hit::Lock => {
                    s.locked = !s.locked;
                    true
                }
                Hit::View => {
                    let g = s.grid;
                    let size = s.size();
                    let next = Grid::with_view(size, g.dpi, g.count, 0, !g.list);
                    let row = g.resized_row(next, s.selected.index());
                    s.grid = next;
                    s.layout(size, g.dpi, row, &self.workers);
                    true
                }
                Hit::Sort => s.resort(),
                Hit::Refresh => {
                    if let Some(p) = s.path.clone() {
                        s.bind(p, &self.workers);
                        true
                    } else {
                        false
                    }
                }
                Hit::Item(i) => s.select(Some(i)),
                Hit::Empty => s.select(None),
                _ => false,
            }
        };
        if changed {
            self.frame.invalidate(None)?
        }
        Ok(())
    }
    fn hover(&self, next: Option<Hit>) -> Result<()> {
        let old = self.state.borrow().hover;
        if old == next {
            return Ok(());
        }
        if old.is_none() && next.is_some() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.h,
                dwHoverTime: 0,
            };
            // SAFETY: the OS copies this registration, no borrowed state escapes.
            unsafe {
                TrackMouseEvent(&mut track)?;
            }
        }
        let grid = self.grid();
        self.state.borrow_mut().hover = next;
        for hit in [old, next]
            .into_iter()
            .flatten()
            .filter(|&hit| hit != Hit::Empty)
        {
            self.frame.invalidate(Some(grid.area(grid.button(hit))))?;
            if !grid.folded() && !matches!(hit, Hit::Item(_)) {
                self.frame.invalidate(Some(grid.area(rect(
                    15.,
                    grid.height - 38.,
                    grid.width - 30.,
                    34.,
                ))))?;
            }
        }
        Ok(())
    }
    fn scroll_to(&self, row: usize) -> Result<()> {
        if self.state.borrow_mut().scroll(row, &self.workers) {
            self.pressed.set(None);
            self.frame.invalidate(None)?
        }
        Ok(())
    }
    fn refresh_drop(&self) {
        if self.frame.lost_target() {
            drop(self.target.take());
            return;
        }
        let path = {
            let state = self.state.borrow();
            state.listing.as_ref().and_then(|_| state.path.clone())
        };
        let Some(dir) = path else {
            drop(self.target.take());
            return;
        };
        if self.target.borrow().is_some() {
            return;
        }
        match transfer::Target::register(self.h, &dir) {
            Ok(target) => {
                if self.state.borrow().path.as_ref() == Some(&dir)
                    && self.state.borrow().listing.is_some()
                {
                    *self.target.borrow_mut() = Some(target)
                }
            }
            Err(_) => self.state.borrow_mut().notice = Some("无法注册拖放目标"),
        }
    }
    fn shell_action(&self, p: POINT, drag: bool) -> Result<()> {
        let Some(owner) = manager::current() else {
            return Ok(());
        };
        if owner.modal.get() || self.grid().folded() {
            return Ok(());
        }
        let (dir, path) = {
            let mut state = self.state.borrow_mut();
            if state.pending {
                return Ok(());
            }
            let Some(dir) = state.path.clone() else {
                return Ok(());
            };
            let path = match state.grid.hit(p) {
                Some(Hit::Item(i)) => {
                    let Some(entry) = state.listing.as_ref().and_then(|l| l.at(i)) else {
                        return Ok(());
                    };
                    let path = dir.join(&entry.name);
                    state.select(Some(i));
                    state.last_click = None;
                    Some(path)
                }
                Some(Hit::Empty | Hit::Choose | Hit::Folder)
                    if !drag && state.listing.is_some() =>
                {
                    None
                }
                _ => return Ok(()),
            };
            (dir, path)
        };
        self.frame.invalidate(None)?;
        owner.modal.set(true);
        self.picking.set(true);
        let result = (|| -> Result<()> {
            shell::validate_directory(&dir).map_err(|_| Error::from(E_ACCESSDENIED))?;
            let mut screen = p;
            // SAFETY: User32 converts a copied point on this live UI window.
            unsafe {
                ClientToScreen(self.h, &mut screen).ok()?;
            }
            if let Some(path) = path {
                if drag {
                    transfer::drag(self.h, &[path])
                } else {
                    transfer::context(self.h, &[path], screen)
                }
            } else {
                let destination = transfer::directory_identity(&dir)?;
                let popup = transfer::Popup::new()?;
                popup.add(1, "粘贴到此文件夹", false)?;
                if popup.show(self.h, screen) == 1 {
                    transfer::paste(self.h, &dir, &destination)?;
                }
                Ok(())
            }
        })();
        self.picking.set(false);
        owner.modal.set(false);
        self.host.show()?;
        if let Err(e) = result {
            self.state.borrow_mut().notice = Some(if e.code() == ERROR_CANCELLED.to_hresult() {
                "操作已取消"
            } else if e.code() == ERROR_ALREADY_EXISTS.to_hresult() {
                "同名项目已存在，未覆盖"
            } else {
                "操作未完成，请检查名称、位置或权限"
            });
            self.frame.invalidate(None)?;
        }
        Ok(())
    }
    fn down(&self, p: POINT) -> Result<()> {
        let grid = self.grid();
        let hit = grid.hit(p);
        self.origin.set(p);
        self.pressed.set(hit);
        // SAFETY: capture is limited to the UI's own button gesture.
        unsafe {
            SetCapture(self.h);
        }
        if hit == Some(Hit::Track) {
            let (_, y) = grid.point(p);
            let t = grid.thumb();
            let offset = if y >= t.top && y <= t.bottom {
                y - t.top
            } else {
                (t.bottom - t.top) / 2.
            };
            self.drag.set(Some(offset));
            self.scroll_to(grid.row_at(y, offset))?;
        }
        Ok(())
    }
    fn up(&self, p: POINT) -> Result<()> {
        let pressed = self.pressed.take();
        let dragging = self.drag.take().is_some();
        // SAFETY: release only our capture. WM_CAPTURECHANGED can arrive synchronously.
        unsafe {
            if GetCapture() == self.h {
                ReleaseCapture()?;
            }
        }
        if !dragging
            && let Some(hit) = pressed
            && Some(hit) == self.grid().hit(p)
        {
            self.click(hit)?;
            if matches!(
                hit,
                Hit::Add
                    | Hit::Close
                    | Hit::Edit
                    | Hit::Folder
                    | Hit::Choose
                    | Hit::Search
                    | Hit::Sort
                    | Hit::Lock
                    | Hit::View
                    | Hit::Fold
            ) && let Some(owner) = manager::current()
                && owner.count() > 0
            {
                owner.save()?;
            }
        }
        Ok(())
    }
    fn result(&self, msg: u32) -> Result<()> {
        {
            let mut s = self.state.borrow_mut();
            match msg {
                LISTED => {
                    let Some(result) = s.subscription.as_ref().and_then(watch::Subscription::take)
                    else {
                        return Ok(());
                    };
                    let old_count = s.grid.count;
                    s.install(result, &self.workers);
                    let hidden = s.expanded.is_some() && (old_count == 0) == (s.grid.count == 0);
                    drop(s);
                    self.refresh_drop();
                    if hidden {
                        return Ok(());
                    }
                    self.pressed.set(None);
                    self.drag.set(None);
                }
                IMAGES => {
                    let Some(icons) = self.workers.icons.take() else {
                        return Ok(());
                    };
                    s.install_icons(icons);
                    if s.expanded.is_some() {
                        return Ok(());
                    }
                    let grid = s.grid;
                    drop(s);
                    return self.frame.invalidate(Some(grid.area(rect(
                        10.,
                        layout::TOP,
                        grid.width - 25.,
                        grid.height - layout::TOP - layout::FOOT,
                    ))));
                }
                OPENED => {
                    let Some(ok) = self.workers.open.take() else {
                        return Ok(());
                    };
                    s.opening = false;
                    if ok {
                        s.opened += 1;
                    } else {
                        s.notice = Some("无法打开，请检查本地文件及其权限")
                    }
                }
                _ => return Ok(()),
            }
        }
        self.frame.invalidate(None)
    }
    fn stats(&self, n: usize, owner: &manager::Manager) -> LRESULT {
        let Ok(s) = self.state.try_borrow() else {
            return LRESULT(-1);
        };
        let Ok(surface) = self.frame.surface.try_borrow() else {
            return LRESULT(-1);
        };
        let v = match n {
            0 => surface.frames,
            1 => s.status(),
            2 => s.grid.count as u64,
            3 => s.grid.visible().start as u64,
            4 => s.grid.visible().end as u64,
            5 => s.selected.index().map_or(0, |i| (i + 1) as u64),
            6 => s.requested,
            7 => s.received,
            8 => s.pictures.len() as u64,
            9 => s.stats.scans,
            10 => s.opened,
            11 => s.sort as u64,
            12 => s.grid.dpi as u64,
            13 => s.grid.max_row as u64,
            14 => s
                .grid
                .visible()
                .filter(|&i| {
                    s.listing
                        .as_ref()
                        .and_then(|l| l.at(i))
                        .is_some_and(|e| e.folder)
                })
                .count() as u64,
            15 => self.frame.invalidations.get(),
            16 => surface.draws,
            17 => s.stats.live as u64,
            18 => s.stats.batches,
            19 => s.stats.overflows,
            20 => s.stats.records,
            21 => s.stats.patches,
            22 => s
                .listing
                .as_ref()
                .and_then(|list| list.at(0))
                .map_or(0, |e| e.size),
            23 => s
                .listing
                .as_ref()
                .and_then(|list| list.at(0))
                .map_or(0, |e| e.modified),
            24 => self.workers.files.wakeups(),
            25 => s.grid.list as u64,
            26 => s.locked as u64,
            27 => s.expanded.is_some() as u64,
            28 => manager::current().map_or(0, |x| x.count()) as u64,
            32 => owner.tray.get().map_or(0, |t| t.recovery.count.get()),
            33 => owner.tray.get().is_some_and(|t| t.recovery.paused()) as u64,
            34 => owner.tray.get().is_some_and(|t| t.recovery.registered) as u64,
            31 => s.dark as u64,
            30 => self.target.borrow().is_some() as u64,
            29 => s.custom.as_ref().map_or(0, |x| x.chars().count()) as u64,
            _ => return LRESULT(-1),
        };
        LRESULT(v as isize)
    }
}

fn handle(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Result<Option<LRESULT>> {
    let Some(owner) = manager::current() else {
        return Ok(None);
    };
    if let Some(tray) = owner.tray.get()
        && h == tray.hwnd()
    {
        // Handle the session broadcast once for the whole group. The query
        // can be cancelled, so defer blocking disk I/O until confirmed exit.
        if m == WM_QUERYENDSESSION {
            return Ok(Some(LRESULT(1)));
        }
        if m == WM_ENDSESSION {
            if w.0 != 0 {
                let _ = owner.save();
                if let Some(writer) = owner.storage.borrow().as_ref() {
                    let _ = writer.flush();
                }
            }
            return Ok(Some(LRESULT(0)));
        }
        return Ok(tray.handle(&owner, m, w, l));
    }
    let Some(a) = owner.get(h) else {
        return Ok(None);
    };
    if let Some(value) = transfer::forward(h, m, w, l) {
        return Ok(Some(value));
    }
    if matches!(m, WM_CLOSE | WM_DESTROY) {
        if m == WM_DESTROY || !a.picking.get() {
            if owner.count() == 1 {
                owner.save()?;
            }
            owner.remove(h);
            if owner.count() > 0 {
                owner.save()?;
            }
        }
        return Ok(Some(LRESULT(0)));
    }
    if m == WM_ENTERSIZEMOVE {
        a.moving.set(true);
    }
    if m == WM_EXITSIZEMOVE {
        a.moving.set(false);
        let mut config = a.state.borrow().saved.clone();
        config.collapsed = a.state.borrow().expanded.is_some();
        if !a.state.borrow().locked {
            display::snap(h, &config)?;
        }
        if display::remember(h, &mut config).is_ok() {
            a.state.borrow_mut().saved = config;
            owner.save()?;
        }
    }
    // Even hidden cards must consume and disarm their pending recovery timers.
    if ((!owner.hidden.get() && !owner.tray.get().is_some_and(|t| t.recovery.paused()))
        || m == WM_TIMER)
        && a.host.handle(m, w)?
    {
        return Ok(Some(LRESULT(0)));
    }
    // Do not act on a stale file grid while the layered window still
    // displays the last successfully presented bitmap.
    if a.frame.lost_target() && uses_file_grid(m) {
        a.frame.invalidate(None)?;
        return Ok(Some(LRESULT(0)));
    }
    let p = point(l);
    match m {
        WM_SYSCOMMAND
            if matches!(w.0 as u32 & 0xfff0, SC_MOVE | SC_SIZE)
                && (a.state.borrow().locked
                    || (a.grid().folded() && w.0 as u32 & 0xfff0 == SC_SIZE)) =>
        {
            return Ok(Some(LRESULT(0)));
        }
        WM_MOUSEACTIVATE => return Ok(Some(LRESULT(MA_NOACTIVATE as isize))),
        WM_ERASEBKGND => return Ok(Some(LRESULT(1))),
        WM_NCHITTEST => {
            let mut pos = p;
            // SAFETY: stack point in signed screen coordinates, UI-owned window.
            unsafe {
                ScreenToClient(h, &mut pos).ok()?;
            }
            return Ok(Some(LRESULT(
                a.grid().nonclient(pos, a.state.borrow().locked) as isize,
            )));
        }
        WM_GETMINMAXINFO if l.0 != 0 => {
            let dpi = a.grid().dpi;
            // SAFETY: User32 supplies writable MINMAXINFO for this synchronous callback.
            let info = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize = POINT {
                x: px(MIN.0, dpi),
                y: px(
                    if a.state.borrow().expanded.is_some() {
                        layout::FOLDED
                    } else {
                        MIN.1
                    },
                    dpi,
                ),
            };
            info.ptMaxTrackSize = POINT {
                x: px(MAX.0, dpi).min(4096),
                y: px(MAX.1, dpi).min(4096),
            };
        }
        // A locked card receives client messages even on its caption. Reuse the
        // unlocked hit test to keep file actions and title controls separate.
        WM_NCRBUTTONUP if w.0 == HTCAPTION as usize => {
            if let Some(tray) = owner.tray.get() {
                tray.card_menu(&owner, p);
            }
        }
        WM_RBUTTONUP if a.grid().nonclient(p, false) == HTCAPTION => {
            let mut screen = p;
            // SAFETY: a live UI-thread window and a writable stack point.
            unsafe { ClientToScreen(h, &mut screen).ok()? };
            if let Some(tray) = owner.tray.get() {
                tray.card_menu(&owner, screen);
            }
        }
        WM_RBUTTONUP => a.shell_action(p, false)?,
        WM_MOUSEMOVE => {
            let origin = a.origin.get();
            if w.0 & 1 != 0 && matches!(a.pressed.get(), Some(Hit::Item(_))) {
                // SAFETY: system-defined physical drag thresholds. Release our own
                // capture before entering the Shell's nested OLE message loop.
                unsafe {
                    if (p.x - origin.x).abs() >= GetSystemMetrics(SM_CXDRAG)
                        || (p.y - origin.y).abs() >= GetSystemMetrics(SM_CYDRAG)
                    {
                        a.pressed.set(None);
                        if GetCapture() == h {
                            ReleaseCapture()?
                        }
                        a.shell_action(origin, true)?;
                        return Ok(Some(LRESULT(0)));
                    }
                }
            }
            let grid = a.grid();
            if let Some(offset) = a.drag.get() {
                a.scroll_to(grid.row_at(grid.point(p).1, offset))?;
            } else {
                a.hover(grid.hit(p))?;
            }
        }
        WM_MOUSELEAVE => a.hover(None)?,
        WM_MOUSEWHEEL if !a.grid().folded() => {
            let delta = (w.0 >> 16) as i16 as i32;
            if a.state.borrow_mut().wheel(delta, &a.workers) {
                a.pressed.set(None);
                a.frame.invalidate(None)?;
            }
        }
        WM_NCLBUTTONDOWN => {
            // An inaccessible neighbouring HWND can reject a cosmetic reorder.
            // Keep the current Z-order and deliver the user's click regardless.
            let _ = a.host.reveal();
            return Ok(None);
        }
        WM_LBUTTONDOWN => {
            // An inaccessible neighbouring HWND can reject a cosmetic reorder.
            // Keep the current Z-order and deliver the user's click regardless.
            let _ = a.host.reveal();
            a.down(p)?
        }
        WM_LBUTTONUP => a.up(p)?,
        WM_LBUTTONDBLCLK => {
            if let Some(Hit::Item(i)) = a.grid().hit(p)
                && a.state.borrow_mut().open(i, &a.workers)
            {
                a.frame.invalidate(None)?;
            }
        }
        WM_CAPTURECHANGED => {
            a.pressed.set(None);
            a.drag.set(None);
        }
        WM_PAINT => {
            let dpi = a.grid().dpi;
            let was_lost = a.frame.lost_target();
            a.frame.paint(&a.graphics, dpi, |c| {
                card::draw(c, &a.graphics, &mut a.state.borrow_mut())
            })?;
            if was_lost != a.frame.lost_target() {
                a.refresh_drop();
            }
            if a.frame.lost_target() {
                a.pressed.set(None);
                a.drag.set(None);
                // SAFETY: release only capture owned by this card, without a state borrow.
                unsafe {
                    if GetCapture() == h {
                        ReleaseCapture()?;
                    }
                }
            }
        }
        WM_SIZE => {
            let previous = a.minimized.replace(w.0 == SIZE_MINIMIZED as usize);
            if a.minimized.get() {
                a.frame.reset();
            } else {
                if previous
                    && a.pending_layout.replace(false)
                    && let Some(tray) = owner.tray.get()
                {
                    tray.recovery.schedule(false);
                }
                a.change_layout(None, previous)?;
            }
        }
        WM_SHOWWINDOW => {
            if w.0 == 0 {
                a.frame.reset();
                a.pressed.set(None);
                a.drag.set(None);
            }
            return Ok(None);
        }
        WM_WINDOWPOSCHANGED => {
            // SAFETY: User32 owns this WINDOWPOS for this callback. Copy the flag
            // before default processing sends WM_SIZE back into this procedure.
            let shown =
                l.0 != 0 && unsafe { (*(l.0 as *const WINDOWPOS)).flags.contains(SWP_SHOWWINDOW) };
            // SAFETY: forward the original message with no live mutable state borrow.
            let value = unsafe { DefWindowProcW(h, m, w, l) };
            if shown {
                a.change_layout(None, true)?;
            }
            return Ok(Some(value));
        }
        WM_DPICHANGED if l.0 != 0 && w.0 as u16 != 0 => {
            let dpi = w.0 as u16 as u32;
            // SAFETY: copy the suggested rectangle before re-entering User32.
            let r = unsafe { *(l.0 as *const RECT) };
            let folded = a.state.borrow().expanded.is_some();
            a.state.borrow_mut().grid.dpi = dpi;
            // SAFETY: reposition only this popup without activation or Z-order changes.
            unsafe {
                SetWindowPos(
                    h,
                    None,
                    r.left,
                    r.top,
                    r.right.saturating_sub(r.left).clamp(1, 4096),
                    if folded {
                        px(layout::FOLDED, dpi)
                    } else {
                        r.bottom.saturating_sub(r.top).clamp(1, 4096)
                    },
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
            }
            a.change_layout(Some(dpi), true)?;
        }
        WM_DEVICECHANGE if matches!(w.0 as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) => {
            if owner.first(h) {
                a.workers.files.volumes_changed();
            }
            return Ok(None);
        }
        WM_THEMECHANGED | WM_SETTINGCHANGE => {
            if owner.settings.borrow().theme != config::Theme::System {
                return Ok(None);
            }
            let dark = system_dark();
            if a.state.borrow().dark != dark {
                a.state.borrow_mut().dark = dark;
                a.frame.invalidate(None)?;
            }
            return Ok(None);
        }
        LISTED | IMAGES | OPENED => a.result(m)?,
        STATS if a.diagnostics => return Ok(Some(a.stats(w.0, &owner))),
        SNAPSHOT if a.diagnostics => return a.frame.snapshot().map(Some),
        _ => return Ok(None),
    }
    Ok(Some(LRESULT(0)))
}
unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match std::panic::catch_unwind(|| handle(h, m, w, l)) {
        Ok(Ok(Some(value))) => value,
        Ok(Ok(None)) => {
            // SAFETY: untouched arguments of a live User32 callback.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        failure => {
            if let Ok(Err(e)) = &failure {
                // A recoverable handler error must not end a resident desktop
                // app: a denied config write or a lost target is reported and
                // the next message continues. Only an unwind leaves unknown
                // state behind and exits.
                use std::io::Write;
                let _ = writeln!(std::io::stderr(), "message {m:x}: {e:?}");
            } else if failure.is_err() {
                // SAFETY: never unwind across the ABI; exit to release resources.
                unsafe { PostQuitMessage(1) }
            }
            LRESULT(0)
        }
    }
}
fn uses_file_grid(m: u32) -> bool {
    matches!(
        m,
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP
    )
}

#[test]
fn stale_frame_blocks_file_actions_but_allows_repaint() {
    for m in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_RBUTTONUP] {
        assert!(uses_file_grid(m));
    }
    assert!(!uses_file_grid(WM_PAINT));
    assert!(!uses_file_grid(WM_CLOSE));
}

fn run(paths: Vec<PathBuf>, diagnostics: bool, portable: bool, empty: bool) -> Result<()> {
    // SAFETY: set awareness before the first HWND and before initializing Shell.
    unsafe {
        if let Err(e) = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            && e.code() != ERROR_ACCESS_DENIED.to_hresult()
            && let Err(fallback) =
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE)
            && fallback.code() != ERROR_ACCESS_DENIED.to_hresult()
        {
            return Err(fallback);
        }
    }
    let Some(_instance) = tray::instance()? else {
        return Ok(());
    };
    let _ole = transfer::Ole::start()?;
    let owner = manager::Manager::start(diagnostics)?;
    let io_error = |e: std::io::Error| Error::new(E_FAIL, e.to_string());
    if portable || (!diagnostics && paths.is_empty()) {
        let (writer, cfg, recovered) =
            storage::Storage::start(storage::location(portable).map_err(io_error)?)
                .map_err(io_error)?;
        *owner.settings.borrow_mut() = cfg.settings;
        for w in cfg.widgets {
            let path = (!w.path.as_os_str().is_empty()).then(|| w.path.clone());
            owner.create(path, Some(w))?;
        }
        *owner.storage.borrow_mut() = Some(writer);
        if recovered && !diagnostics {
            // SAFETY: static strings, synchronous recovery notice.
            unsafe {
                MessageBoxW(
                    None,
                    w!("配置缺失或损坏，已从备份或默认布局恢复。"),
                    TITLE,
                    MB_OK | MB_ICONWARNING,
                );
            }
        }
    }
    if paths.is_empty() && owner.count() == 0 && !empty {
        owner.add(None)?
    }
    for path in paths {
        owner.add(Some(path))?
    }
    // A persisted preference cannot enable startup. Read the current OS value.
    owner.settings.borrow_mut().start_with_windows =
        settings::startup(portable) == settings::Startup::On;
    let tray = tray::Tray::new(portable)?;
    owner
        .tray
        .set(tray)
        .map_err(|_| Error::from(E_UNEXPECTED))?;
    if let Some(tray) = owner.tray.get() {
        tray.register()
    }
    owner.save()?;
    let result = message_loop();
    if let Some(writer) = owner.storage.take() {
        writer.finish().map_err(io_error)?
    }
    result
}
fn main() {
    let mut portable = false;
    let mut diagnostics = false;
    let mut paths = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if arg == "--portable" {
            portable = true
        } else if arg == "--diagnostics" {
            diagnostics = true
        } else {
            paths.push(PathBuf::from(arg))
        }
    }
    // Isolated tray-only baseline. Never read or overwrite a saved layout in this mode.
    let empty = diagnostics && !portable && paths.len() == 1 && paths[0].as_os_str() == "--empty";
    if empty {
        paths.clear();
    }
    if let Err(e) = run(paths, diagnostics, portable, empty) {
        if !diagnostics {
            let msg: Vec<u16> = format!("DesktopTiles 未能运行\n{e}\0")
                .encode_utf16()
                .collect();
            // SAFETY: synchronous message box reads the local terminated string.
            unsafe {
                MessageBoxW(None, PCWSTR(msg.as_ptr()), TITLE, MB_ICONERROR | MB_OK);
            }
        }
        std::process::exit(1)
    }
}
