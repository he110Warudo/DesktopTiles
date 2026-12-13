#![windows_subsystem = "windows"]

mod card;
mod layout;
use desktop_host::{
    DesktopHost, Strategy, Window, message_loop,
    renderer::{Graphics, Surface},
};
use layout::{Hit, MIN, Theme, View, pixels};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::Registry::*,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

const CLASS: PCWSTR = w!("DesktopTiles.Phase1");
const TITLE: PCWSTR = w!("DesktopTiles · 原生渲染验证");
const MAX_EXTENT: i32 = 4096;
const STATS: u32 = WM_APP + 10;
const LOSE_TARGET: u32 = WM_APP + 11;
const TEST_DPI: u32 = WM_APP + 12;
const SNAPSHOT: u32 = WM_APP + 13;

thread_local! {
    static APP:OnceCell<Weak<App>>=const{OnceCell::new()};
}
struct App {
    hwnd: HWND,
    host: DesktopHost,
    view: Cell<View>,
    pressed: Cell<Option<Hit>>,
    surface: RefCell<Surface>,
    graphics: Graphics,
    diagnostics: bool,
    pending: Cell<Option<RECT>>,
    minimized: Cell<bool>,
    invalidations: Cell<u64>,
    paints: Cell<u64>,
}

fn system_dark() -> bool {
    let mut light = 1u32;
    let mut bytes = 4;
    // SAFETY: read a single user DWORD into matching local storage. Any failure
    // leaves the light theme as the fallback without writing to user settings.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut bytes),
        )
    };
    result == ERROR_SUCCESS && light == 0
}
struct Paint(HWND, PAINTSTRUCT);
impl Drop for Paint {
    fn drop(&mut self) {
        // SAFETY: each successful BeginPaint on the UI thread ends exactly once.
        unsafe {
            let _ = EndPaint(self.0, &self.1);
        }
    }
}
fn point(l: LPARAM) -> POINT {
    POINT {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}
impl App {
    fn visible(&self) -> bool {
        // SAFETY: UI thread borrowing its own window, no handle retained.
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
    }
    fn invalidate(&self, area: Option<RECT>) -> Result<()> {
        if !self.visible() {
            return Ok(());
        }
        // Occluded layered windows may have an empty PAINTSTRUCT even after
        // explicit invalidation. Merge our own damage independently of clipping.
        let v = self.view.get();
        let mut dirty = area.unwrap_or(RECT {
            left: 0,
            top: 0,
            right: v.width,
            bottom: v.height,
        });
        if let Some(old) = self.pending.get() {
            dirty.left = old.left.min(dirty.left);
            dirty.top = old.top.min(dirty.top);
            dirty.right = old.right.max(dirty.right);
            dirty.bottom = old.bottom.max(dirty.bottom);
            if old == dirty {
                return Ok(());
            }
        }
        self.pending.set(Some(dirty));
        // SAFETY: User32 copies the optional client rectangle during this call.
        unsafe {
            InvalidateRect(
                Some(self.hwnd),
                area.as_ref().map(std::ptr::from_ref),
                false,
            )
            .ok()?;
        }
        self.invalidations.set(self.invalidations.get() + 1);
        Ok(())
    }
    fn resize(&self, force: bool) -> Result<()> {
        if !self.visible() {
            return Ok(());
        }
        let mut r = RECT::default();
        // SAFETY: valid client rectangle output for the current HWND.
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        let mut v = self.view.get();
        if r.right > 0 && r.bottom > 0 && (force || (v.width, v.height) != (r.right, r.bottom)) {
            v.width = r.right;
            v.height = r.bottom;
            self.view.set(v);
            self.invalidate(None)?;
        }
        Ok(())
    }
    fn paint(&self) -> Result<()> {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: WM_PAINT on the owner thread. The guard validates even skipped frames.
        if unsafe { BeginPaint(self.hwnd, &mut ps) }.is_invalid() {
            return Err(Error::from(E_FAIL));
        }
        let _guard = Paint(self.hwnd, ps);
        self.paints.set(self.paints.get() + 1);
        if !self.visible() {
            return Ok(());
        }
        let v = self.view.get();
        let mut dirty = self.pending.take().unwrap_or(ps.rcPaint);
        dirty.right = dirty.right.min(v.width);
        dirty.bottom = dirty.bottom.min(v.height);
        if dirty.right <= dirty.left || dirty.bottom <= dirty.top {
            return Ok(());
        }
        let Ok(mut surface) = self.surface.try_borrow_mut() else {
            return self.invalidate(Some(dirty));
        };
        surface.paint(
            &self.graphics,
            self.hwnd,
            SIZE {
                cx: v.width,
                cy: v.height,
            },
            v.dpi,
            dirty,
            |c| card::draw(c, &self.graphics, v),
        )
    }
    fn hover(&self, next: Option<Hit>) -> Result<()> {
        let mut v = self.view.get();
        if v.hover == next {
            return Ok(());
        }
        if v.hover.is_none() && next.is_some() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: User32 copies the registration, no reference to the stack is kept.
            unsafe {
                TrackMouseEvent(&mut track)?;
            }
        }
        let old = v.hover;
        v.hover = next;
        self.view.set(v);
        for hit in [old, next].into_iter().flatten() {
            self.invalidate(Some(v.damage(hit)))?
        }
        Ok(())
    }
    fn click(&self, hit: Hit) -> Result<()> {
        let mut v = self.view.get();
        match hit {
            Hit::Body => v.selected = !v.selected,
            Hit::Mode(mode) if v.theme == mode => return Ok(()),
            Hit::Mode(mode) => v.theme = mode,
            Hit::Close => {
                // SAFETY: unwind the UI loop before releasing the owned HWND.
                unsafe { PostQuitMessage(0) }
                return Ok(());
            }
        }
        self.view.set(v);
        self.invalidate(None)
    }
    fn dpi_change(&self, dpi: u32, bounds: RECT) -> Result<()> {
        if dpi == 0 {
            return Ok(());
        }
        let mut v = self.view.get();
        v.dpi = dpi;
        v.hover = None;
        self.view.set(v);
        // SAFETY: copied the OS-recommended rectangle before this reentrant call.
        // No RefCell borrow is held. The window remains at its existing Z position.
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                bounds.left,
                bounds.top,
                bounds
                    .right
                    .saturating_sub(bounds.left)
                    .clamp(1, MAX_EXTENT),
                bounds
                    .bottom
                    .saturating_sub(bounds.top)
                    .clamp(1, MAX_EXTENT),
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
        self.resize(true)
    }
    fn diagnostics(&self, msg: u32, selector: usize) -> Result<LRESULT> {
        let v = self.view.get();
        match msg {
            STATS => {
                let Ok(s) = self.surface.try_borrow() else {
                    return Ok(LRESULT(-1));
                };
                let n = match selector {
                    0 => s.frames,
                    1 => s.draws,
                    2 => self.invalidations.get(),
                    3 => self.paints.get(),
                    4 => s.partials,
                    5 => s.creations,
                    6 => s.recoveries,
                    7 => v.dpi as u64,
                    8 => v.selected as u64,
                    9 => v.dark() as u64,
                    10 => v.hover.is_some() as u64,
                    _ => return Ok(LRESULT(-1)),
                };
                return Ok(LRESULT(n as isize));
            }
            LOSE_TARGET => {
                if let Ok(mut s) = self.surface.try_borrow_mut() {
                    s.simulate_loss()
                } else {
                    return Ok(LRESULT(0));
                }
                self.invalidate(None)?;
            }
            SNAPSHOT => {
                use std::io::Write;
                let Ok(s) = self.surface.try_borrow() else {
                    return Ok(LRESULT(0));
                };
                let bytes = s.pixels()?;
                let mut stream = std::io::stdout().lock();
                if stream
                    .write_all(bytes)
                    .and_then(|_| stream.flush())
                    .is_err()
                {
                    return Ok(LRESULT(0));
                }
                return Ok(LRESULT(bytes.len() as isize));
            }
            TEST_DPI if (96..=240).contains(&selector) => {
                let mut r = RECT::default();
                let dpi = selector as u32;
                // SAFETY: local synthetic WM_DPICHANGED is synchronous. Construct a
                // private RECT, never consume a pointer sent by the diagnostics driver.
                unsafe {
                    GetWindowRect(self.hwnd, &mut r)?;
                    r.right = r.left + pixels(v.dip(v.width).round() as i32, dpi);
                    r.bottom = r.top + pixels(v.dip(v.height).round() as i32, dpi);
                    SendMessageW(
                        self.hwnd,
                        WM_DPICHANGED,
                        Some(WPARAM(selector | (selector << 16))),
                        Some(LPARAM((&raw const r) as isize)),
                    );
                }
            }
            _ => return Ok(LRESULT(0)),
        }
        Ok(LRESULT(1))
    }
}

fn handle(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Result<Option<LRESULT>> {
    if matches!(m, WM_CLOSE | WM_DESTROY | WM_NCRBUTTONUP | WM_RBUTTONUP) {
        // SAFETY: leave cleanup to the window owner on this same thread.
        unsafe { PostQuitMessage(0) }
        return Ok(Some(LRESULT(0)));
    }
    let Some(app) = APP.with(|slot| slot.get().and_then(Weak::upgrade)) else {
        return Ok(None);
    };
    if app.host.handle(m, w)? {
        return Ok(Some(LRESULT(0)));
    }
    let v = app.view.get();
    let p = point(l);
    match m {
        WM_MOUSEACTIVATE => return Ok(Some(LRESULT(MA_NOACTIVATE as isize))),
        WM_ERASEBKGND => return Ok(Some(LRESULT(1))),
        WM_NCHITTEST => {
            let mut pos = p;
            // SAFETY: convert a signed screen point into this popup's client space.
            unsafe {
                ScreenToClient(h, &mut pos).ok()?;
            }
            return Ok(Some(LRESULT(v.nonclient(pos.x, pos.y) as isize)));
        }
        WM_GETMINMAXINFO if l.0 != 0 => {
            // SAFETY: User32 gives the receiver writable MINMAXINFO storage for
            // this synchronous message only. Keep the DIB under 4096 x 4096 pixels.
            let info = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize = POINT {
                x: pixels(MIN.0, v.dpi),
                y: pixels(MIN.1, v.dpi),
            };
            info.ptMaxTrackSize = POINT {
                x: MAX_EXTENT,
                y: MAX_EXTENT,
            };
        }
        WM_MOUSEMOVE => app.hover(v.hit(p.x, p.y))?,
        WM_MOUSELEAVE => app.hover(None)?,
        WM_LBUTTONDOWN => {
            app.pressed.set(v.hit(p.x, p.y));
            // SAFETY: capture on our own window for a click only. WM_CAPTURECHANGED
            // or button up releases the state if a gesture leaves the card.
            unsafe {
                SetCapture(h);
            }
        }
        WM_LBUTTONUP => {
            let pressed = app.pressed.take();
            // SAFETY: release only if capture is still ours. This can dispatch synchronously.
            unsafe {
                if GetCapture() == h {
                    ReleaseCapture()?
                }
            }
            if let Some(hit) = pressed
                && Some(hit) == v.hit(p.x, p.y)
            {
                app.click(hit)?
            }
        }
        WM_CAPTURECHANGED => app.pressed.set(None),
        WM_PAINT => app.paint()?,
        WM_SIZE => {
            let was_minimized = app.minimized.replace(w.0 == SIZE_MINIMIZED as usize);
            if app.minimized.get() {
                app.pending.set(None);
            } else {
                app.resize(was_minimized)?;
            }
        }
        WM_SHOWWINDOW => {
            if w.0 == 0 {
                app.pending.set(None);
                app.pressed.set(None);
            }
            return Ok(None);
        }
        WM_WINDOWPOSCHANGED => {
            // SAFETY: default processing emits WM_SIZE and WM_MOVE. Recheck the
            // client after visibility changes, including ShowWindow on a hidden card.
            let result = unsafe { DefWindowProcW(h, m, w, l) };
            // SAFETY: read only the User32-owned WINDOWPOS while this call is live.
            if l.0 != 0 && unsafe { (*(l.0 as *const WINDOWPOS)).flags.contains(SWP_SHOWWINDOW) } {
                app.resize(true)?;
            }
            return Ok(Some(result));
        }
        WM_DPICHANGED if l.0 != 0 => {
            // SAFETY: copy User32's suggested RECT before calling any window API.
            let bounds = unsafe { *(l.0 as *const RECT) };
            app.dpi_change(w.0 as u16 as u32, bounds)?;
        }
        WM_THEMECHANGED | WM_SETTINGCHANGE => {
            let next = View {
                system_dark: system_dark(),
                ..v
            };
            app.view.set(next);
            if v.theme == Theme::System && next.dark() != v.dark() {
                app.invalidate(None)?
            }
            return Ok(None);
        }
        STATS | LOSE_TARGET | TEST_DPI | SNAPSHOT if app.diagnostics => {
            return app.diagnostics(m, w.0).map(Some);
        }
        _ => return Ok(None),
    }
    Ok(Some(LRESULT(0)))
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match std::panic::catch_unwind(|| handle(h, m, w, l)) {
        Ok(Ok(Some(value))) => value,
        Ok(Ok(None)) => {
            // SAFETY: forward the original message unchanged for default handling.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        _ => {
            // SAFETY: no panic crosses the ABI. The message pump releases native
            // resources and returns an error instead of entering a repaint loop.
            unsafe { PostQuitMessage(1) }
            LRESULT(0)
        }
    }
}
fn run(diagnostics: bool) -> Result<()> {
    // SAFETY: establish process awareness before creating any HWND. The registered
    // class, procedure and title are static. The UI thread owns the window.
    let window = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .or_else(|_| SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE))?;
        let view = View::new(GetDpiForSystem().max(96), false);
        let left = ((GetSystemMetrics(SM_CXSCREEN) - view.width) / 2).max(0);
        let top = GetSystemMetrics(SM_CYSCREEN) / 3;
        Window::create(
            CLASS,
            TITLE,
            Some(procedure),
            RECT {
                left,
                top,
                right: left + view.width,
                bottom: top + view.height,
            },
            WS_EX_LAYERED,
        )?
    };
    let hwnd = window.handle();
    // SAFETY: the new window is alive and remains owned until after app teardown.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        return Err(Error::from(E_FAIL));
    }
    let app = Rc::new(App {
        hwnd,
        host: DesktopHost::attach(hwnd, Strategy::Anchor)?,
        view: Cell::new(View::new(dpi, system_dark())),
        pressed: Cell::new(None),
        graphics: Graphics::new()?,
        surface: RefCell::default(),
        diagnostics,
        pending: Cell::new(None),
        minimized: Cell::new(false),
        invalidations: Cell::new(0),
        paints: Cell::new(0),
    });
    APP.with(|slot| slot.set(Rc::downgrade(&app)))
        .map_err(|_| Error::from(E_UNEXPECTED))?;
    app.host.show()?;
    app.resize(true)?;
    message_loop()
}
fn main() {
    let diagnostics = std::env::args_os().skip(1).any(|x| x == "--diagnostics");
    if let Err(e) = run(diagnostics) {
        if !diagnostics {
            let message: Vec<_> = format!("DesktopTiles 渲染验证失败\n{e}\0")
                .encode_utf16()
                .collect();
            // SAFETY: the synchronous call borrows a valid terminated UTF-16 message.
            unsafe {
                MessageBoxW(None, PCWSTR(message.as_ptr()), TITLE, MB_OK | MB_ICONERROR);
            }
        }
        std::process::exit(1);
    }
}
