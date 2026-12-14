use crate::{
    config::{self, *},
    desktop,
    filesystem::{self, Snapshot},
    interaction::Action,
    platform::{self, wide},
    renderer::{self, Renderer},
    shell,
    ui::{self, Tray},
    widget::Card,
};
use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};
use windows::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, RemoteDesktop::*},
        UI::{Accessibility::*, HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};

const CLASS: PCWSTR = w!("DesktopTiles.FolderPortal");
const SAVE: usize = 1;
const RESUME: usize = 2;
const RETRY: usize = 3;
const RESTACK: u32 = WM_APP + 4;
const CREATE: u32 = WM_APP + 5;
const LOWER: u32 = WM_APP + 6;
const WRITTEN: u32 = WM_APP + 7;

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: unique top-level window owned by this UI thread.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct OwnedCard {
    card: Card,
    _window: Window,
}
struct App {
    tray: Tray,
    cards: Vec<OwnedCard>,
    renderer: Renderer,
    worker: filesystem::Worker,
    rx: Receiver<Snapshot>,
    settings: Settings,
    path: PathBuf,
    portable: bool,
    dirty: bool,
    writing: Option<std::thread::JoinHandle<std::io::Result<()>>>,
    taskbar: u32,
    hidden: bool,
    controller: Window,
}
thread_local! {static STATE:RefCell<Option<App>>=const{RefCell::new(None)};}
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    STATE.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        Some(f(slot.as_mut()?))
    })
}
fn card<T>(h: HWND, f: impl FnOnce(&mut Card) -> T) -> Option<T> {
    with(|a| {
        a.cards
            .iter_mut()
            .find(|c| c.card.h == h)
            .map(|c| f(&mut c.card))
    })
    .flatten()
}
fn windows() -> Vec<HWND> {
    with(|a| a.cards.iter().map(|c| c.card.h).collect()).unwrap_or_default()
}
fn post(h: HWND, m: u32) {
    // SAFETY: numeric window message, contains no pointers.
    unsafe {
        let _ = PostMessageW(Some(h), m, WPARAM(0), LPARAM(0));
    }
}
fn timer(h: HWND, id: usize, ms: u32) {
    // SAFETY: all timers are window-local and cancelled on delivery or window destruction.
    unsafe {
        if SetTimer(Some(h), id, ms, None) == 0 {
            crate::log("SetTimer failed")
        }
    }
}
impl App {
    fn changed(&mut self) {
        self.dirty = true;
        timer(self.controller.0, SAVE, 500)
    }
    fn finish_save(&mut self) -> std::io::Result<()> {
        if let Some(task) = self.writing.take() {
            let result = task
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("保存线程异常终止")));
            if result.is_err() {
                self.dirty = true;
            }
            result?;
        }
        Ok(())
    }
    fn save(&mut self, flush: bool) -> std::io::Result<()> {
        if flush {
            self.finish_save()?;
        } else if self.writing.is_some() {
            timer(self.controller.0, SAVE, 500);
            return Ok(());
        }
        if self.dirty {
            let cfg = Config {
                version: 1,
                settings: self.settings.clone(),
                widgets: self.cards.iter().map(|c| c.card.cfg.clone()).collect(),
            };
            if flush {
                config::save(&self.path, &cfg)?;
            } else {
                let path = self.path.clone();
                let h = self.controller.0.0 as usize;
                self.writing = Some(
                    std::thread::Builder::new()
                        .name("layout-save".into())
                        .spawn(move || {
                            let result = config::save(&path, &cfg);
                            post(HWND(h as _), WRITTEN);
                            result
                        })?,
                );
            }
            self.dirty = false;
        }
        Ok(())
    }
    fn bind(&self, refresh: bool) {
        self.worker.bind(
            self.cards.iter().map(|c| c.card.cfg.path.clone()).collect(),
            refresh,
        )
    }
    fn locked(&self) -> bool {
        !self.cards.is_empty() && self.cards.iter().all(|c| c.card.cfg.locked)
    }
    fn theme(&mut self) {
        self.renderer.dark = renderer::dark(self.settings.theme);
        self.renderer.thumbs = self.settings.show_thumbnails;
        for c in &self.cards {
            c.card.redraw()
        }
    }
    fn receive(&mut self) -> Vec<(HWND, PathBuf)> {
        let mut register = vec![];
        for snapshot in self.rx.try_iter() {
            let data = Arc::new(snapshot);
            crate::log(&format!(
                "snapshot count={} live={} error={:?}",
                data.items.len(),
                data.live,
                data.error
            ));
            for owned in &mut self.cards {
                let c = &mut owned.card;
                if c.cfg.path != data.path {
                    continue;
                }
                if data.error.is_some() {
                    c.target = None
                } else if c.target.is_none() {
                    register.push((c.h, data.path.clone()));
                }
                c.data = Some(data.clone());
                c.update();
            }
        }
        register
    }
}
fn target(h: HWND, path: PathBuf) {
    if card(h, |c| {
        c.cfg.path == path
            && c.target.is_none()
            && c.data.as_ref().is_some_and(|s| s.error.is_none())
    }) != Some(true)
    {
        return;
    }
    match shell::Target::register(h, &path) {
        Ok(t) => {
            card(h, |c| c.target = Some(t));
        }
        Err(e) => crate::log(&format!("RegisterDragDrop: {e}")),
    }
}
fn new_window(title: &str, r: crate::model::Rect, layered: bool) -> Result<Window> {
    let mut ex = WS_EX_TOOLWINDOW;
    if layered {
        ex |= WS_EX_LAYERED;
    }
    // SAFETY: registered class and UTF-16 title valid through creation, no borrowed creation state.
    unsafe {
        Ok(Window(CreateWindowExW(
            ex,
            CLASS,
            PCWSTR(wide(title).as_ptr()),
            WS_POPUP,
            r.x,
            r.y,
            r.w,
            r.h,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?))
    }
}
fn add(w: Widget) -> Result<()> {
    let r = desktop::restore(&w)?;
    let window = new_window(&w.title, r, true)?;
    let h = window.0;
    desktop::shape(h, &w)?;
    let mut c = Card::new(h, w);
    let path = c.cfg.path.clone();
    let hidden = with(|a| {
        c.data = a
            .cards
            .iter()
            .find(|o| o.card.cfg.path == path)
            .and_then(|o| o.card.data.clone());
        c.update();
        a.cards.push(OwnedCard {
            card: c,
            _window: window,
        });
        a.hidden
    })
    .unwrap_or(true);
    target(h, path);
    if !hidden {
        show(h)
    }
    Ok(())
}
fn lower(h: HWND) {
    if let Some(mode) = with(|a| a.settings.desktop_mode) {
        desktop::lower(h, mode);
    }
}
fn show(h: HWND) {
    lower(h);
    // SAFETY: restore without requesting foreground or keyboard focus.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    lower(h);
}
fn restore_all() {
    for h in windows() {
        if let Some(Ok(r)) = card(h, |c| desktop::restore(&c.cfg)) {
            let _ = desktop::place(h, r);
        }
        lower(h);
    }
}
fn new_card(h: HWND) -> Result<()> {
    let path = shell::pick(h)?;
    if !filesystem::local(&path) {
        return Err(Error::new(
            E_INVALIDARG,
            "请选择可用的本地文件夹，避免网络、联接点或云占位目录",
        ));
    }
    let n = windows().len();
    add(Widget::folder(path, n))?;
    with(|a| {
        a.changed();
        a.bind(false)
    });
    show_all(false);
    Ok(())
}
fn show_all(hidden: bool) {
    with(|a| a.hidden = hidden);
    for h in windows() {
        if hidden {
            // SAFETY: this is one of our own popup windows.
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        } else {
            show(h)
        }
    }
}
fn tray_command(h: HWND) -> Result<()> {
    let Some((s, locked, portable)) = with(|a| (a.settings.clone(), a.locked(), a.portable)) else {
        return Ok(());
    };
    let id = ui::tray_menu(h, &s, locked)?;
    match id {
        1 => return new_card(h),
        2 | 3 => show_all(id == 3),
        4 => {
            with(|a| {
                for o in &mut a.cards {
                    o.card.cfg.locked = !locked;
                }
                a.changed()
            });
        }
        5..=8 => {
            with(|a| {
                match id {
                    5 => a.settings.theme = Theme::System,
                    6 => a.settings.theme = Theme::Light,
                    7 => a.settings.theme = Theme::Dark,
                    _ => a.settings.show_thumbnails = !s.show_thumbnails,
                }
                a.theme();
                a.changed()
            });
        }
        9 => {
            ui::startup(!s.start_with_windows, portable)?;
            with(|a| {
                a.settings.start_with_windows = !s.start_with_windows;
                a.changed()
            });
        }
        10 => {
            with(|a| a.bind(true));
        }
        11 => {
            // SAFETY: end only the owning UI loop, which then releases all RAII guards.
            unsafe { PostQuitMessage(0) }
        }
        _ => (),
    }
    Ok(())
}
fn card_command(h: HWND, id: usize) -> Result<()> {
    let Some(mut cfg) = card(h, |c| c.cfg.clone()) else {
        return Ok(());
    };
    match id {
        1 => return new_card(h),
        20 | 21 if !filesystem::local(&cfg.path) => {
            return Err(Error::new(E_INVALIDARG, "本地目录不可用"));
        }
        20 => return shell::open(h, &cfg.path),
        21 => return shell::paste(h, &cfg.path),
        22 => {
            with(|a| a.bind(true));
            return Ok(());
        }
        23 | 24 => cfg.view = if id == 23 { View::Grid } else { View::List },
        25 => cfg.show_extensions = !cfg.show_extensions,
        26 => cfg.show_hidden = !cfg.show_hidden,
        27 => {
            if let Some(v) = ui::prompt(h, "扩展名用逗号分隔，留空显示全部", &cfg.filter)?
            {
                cfg.filter = v
            }
        }
        30..=33 => {
            cfg.sort.field = [Field::Name, Field::Size, Field::Modified, Field::Type][id - 30]
        }
        34 => cfg.sort.ascending = !cfg.sort.ascending,
        35..=37 => cfg.appearance.icon_size = [28, 40, 64][id - 35],
        38 => {
            if let Some(v) = ui::prompt(
                h,
                "不透明度（35 至 100）",
                &format!("{:.0}", cfg.appearance.opacity * 100.),
            )? {
                let val = v
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (35..=100).contains(n))
                    .ok_or_else(|| Error::new(E_INVALIDARG, "请填写 35 至 100 的整数"))?;
                cfg.appearance.opacity = val as f32 / 100.;
            }
        }
        39 => {
            if let Some(v) = ui::prompt(
                h,
                "背景色，例如 14283D，留空跟随主题",
                &cfg.appearance
                    .color
                    .map(|n| format!("{n:06X}"))
                    .unwrap_or_default(),
            )? {
                let hex = v.trim().trim_start_matches('#');
                cfg.appearance.color = if hex.is_empty() {
                    None
                } else {
                    Some(
                        u32::from_str_radix(hex, 16)
                            .ok()
                            .filter(|_| hex.len() == 6)
                            .ok_or_else(|| Error::new(E_INVALIDARG, "请填写六位十六进制颜色"))?,
                    )
                }
            }
        }
        40 => cfg.locked = !cfg.locked,
        41 => cfg.collapsed = !cfg.collapsed,
        42 => {
            if let Some(v) = ui::prompt(h, "卡片名称", &cfg.title)? {
                cfg.title = v
            }
        }
        43 => {
            let path = shell::pick(h)?;
            if !filesystem::local(&path) {
                return Err(Error::new(E_INVALIDARG, "此目录不可用或不是普通本地目录"));
            }
            if cfg.title == folder_name(&cfg.path) {
                cfg.title = folder_name(&path)
            }
            cfg.path = path;
        }
        44 => {
            // SAFETY: modal call with static text and live owner. No filesystem operation here.
            if unsafe {
                MessageBoxW(
                    Some(h),
                    w!("移除此卡片？文件夹和所有文件都会保留。"),
                    w!("DesktopTiles"),
                    MB_YESNO | MB_DEFBUTTON2,
                )
            } == IDYES
            {
                let removed = with(|a| {
                    let i = a.cards.iter().position(|c| c.card.h == h)?;
                    let old = a.cards.remove(i);
                    a.changed();
                    a.bind(false);
                    Some(old)
                });
                drop(removed);
            }
            return Ok(());
        }
        _ => return Ok(()),
    }
    cfg.normalize();
    if matches!(id, 42 | 43) {
        // SAFETY: caption copied immediately. No outstanding borrow during synchronous WM_SETTEXT.
        unsafe {
            SetWindowTextW(h, PCWSTR(wide(&cfg.title).as_ptr()))?;
        }
    }
    let rebind = id == 43;
    let shared = with(|a| {
        a.cards
            .iter()
            .find(|o| o.card.cfg.path == cfg.path)
            .and_then(|o| o.card.data.clone())
    })
    .flatten();
    card(h, |c| {
        if rebind {
            c.target = None;
            c.selection = Default::default();
            c.data = shared;
            c.scroll = 0;
        }
        c.cfg = cfg.clone();
        c.update();
    });
    if rebind {
        target(h, cfg.path.clone());
    }
    if id == 41 {
        desktop::place(h, desktop::restore(&cfg)?)?;
    }
    if matches!(id, 38 | 41) {
        desktop::shape(h, &cfg)?;
    }
    with(|a| {
        a.changed();
        if rebind {
            a.bind(false)
        }
    });
    Ok(())
}
fn action(h: HWND, act: Action) -> Result<()> {
    let Some(cfg) = card(h, |c| c.cfg.clone()) else {
        return Ok(());
    };
    if matches!(
        act,
        Action::Open(_)
            | Action::Copy(_)
            | Action::Rename
            | Action::Delete
            | Action::Drag
            | Action::Paste
            | Action::Context
            | Action::Reveal
    ) && !filesystem::local(&cfg.path)
    {
        return Err(Error::new(E_INVALIDARG, "本地目录不可用，请刷新卡片"));
    }
    match act {
        Action::Menu => card_command(h, ui::card_menu(h, &cfg)?)?,
        Action::Open(usize::MAX) => shell::open(h, &cfg.path)?,
        Action::Open(i) => {
            if let Some(p) = card(h, |c| c.items.get(i).map(|e| c.cfg.path.join(&e.name))).flatten()
            {
                shell::open(h, &p)?;
            }
        }
        Action::Paste => shell::paste(h, &cfg.path)?,
        Action::Refresh => {
            with(|a| a.bind(true));
        }
        Action::Collapse => card_command(h, 41)?,
        Action::Reshape => desktop::shape(h, &cfg)?,
        Action::Remember => {
            if let Some(result) = card(h, |c| desktop::remember(h, &mut c.cfg)) {
                result?;
            }
            with(|a| a.changed());
        }
        _ => {
            let paths = card(h, |c| c.paths()).unwrap_or_default();
            let Some(first) = paths.first() else {
                return Ok(());
            };
            match act {
                Action::Copy(cut) => shell::clipboard(h, &paths, cut)?,
                Action::Delete => shell::recycle(h, &paths)?,
                Action::Rename if paths.len() == 1 => {
                    let expected = shell::identity(first)?;
                    if let Some(name) = ui::prompt(h, "重命名（包括扩展名）", &folder_name(first))?
                    {
                        shell::rename(h, first, &name, &expected)?
                    }
                }
                Action::Reveal => shell::reveal(&paths)?,
                Action::Context => shell::context(h, &paths, ui::cursor())?,
                Action::Drag => shell::drag(h, &paths)?,
                _ => (),
            }
        }
    }
    Ok(())
}

fn save(flush: bool) {
    if let Some(Err(e)) = with(|a| a.save(flush)) {
        platform::alert(None, &format!("无法保存布局。{e}"))
    }
}
fn controller(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Result<bool> {
    match m {
        platform::UPDATE => {
            for (h, path) in with(App::receive).unwrap_or_default() {
                target(h, path);
            }
        }
        platform::ICON => {
            with(|a| {
                let ready = a.renderer.icons.receive();
                for c in &a.cards {
                    c.card.images(&ready, a.settings.show_thumbnails)
                }
            });
        }
        WRITTEN => {
            if let Some(Err(e)) = with(App::finish_save) {
                platform::alert(None, &format!("无法保存布局。{e}"))
            }
        }
        CREATE => new_card(h)?,
        ui::TRAY => match l.0 as u32 {
            WM_RBUTTONUP | WM_CONTEXTMENU => tray_command(h)?,
            WM_LBUTTONUP => {
                if windows().is_empty() {
                    new_card(h)?
                } else {
                    show_all(false)
                }
            }
            _ => (),
        },
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
            with(|a| a.theme());
            if w.0 as u32 == SPI_SETWORKAREA.0 {
                restore_all()
            }
        }
        WM_DISPLAYCHANGE => restore_all(),
        WM_DEVICECHANGE if matches!(w.0, 0x8000 | 0x8004) => timer(h, RESUME, 500),
        WM_POWERBROADCAST if w.0 as u32 == PBT_APMRESUMEAUTOMATIC => timer(h, RESUME, 700),
        WM_WTSSESSION_CHANGE if w.0 as u32 == WTS_SESSION_UNLOCK => timer(h, RESUME, 400),
        RESTACK => {
            if with(|a| !a.hidden) == Some(true) {
                for c in windows() {
                    // SAFETY: restore only our minimized cards on foreground desktop notification.
                    if unsafe { IsIconic(c) }.as_bool() {
                        show(c)
                    } else {
                        lower(c)
                    }
                }
            }
        }
        WM_TIMER => {
            // SAFETY: cancel before doing work to make the timer one-shot.
            unsafe {
                let _ = KillTimer(Some(h), w.0);
            }
            match w.0 {
                SAVE => save(false),
                RESUME => {
                    restore_all();
                    with(|a| a.bind(true));
                }
                RETRY if with(|a| a.tray.add()) == Some(false) => crate::log("tray restore failed"),
                _ => (),
            }
        }
        WM_ENDSESSION if w.0 != 0 => save(true),
        WM_CLOSE => {
            // SAFETY: exit through normal message-loop teardown.
            unsafe { PostQuitMessage(0) }
        }
        _ if with(|a| a.taskbar == m && m != 0) == Some(true) => {
            if with(|a| a.tray.add()) == Some(false) {
                timer(h, RETRY, 2000)
            }
            restore_all()
        }
        _ => return Ok(false),
    }
    Ok(true)
}
fn handle(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Result<Option<LRESULT>> {
    if let Some(r) = shell::forward(h, m, w, l) {
        return Ok(Some(r));
    }
    if m == WM_ERASEBKGND {
        return Ok(Some(LRESULT(1)));
    }
    let Some(is_host) = with(|a| a.controller.0 == h) else {
        return Ok(None);
    };
    if is_host {
        return Ok(controller(h, m, w, l)?.then_some(LRESULT(0)));
    }
    match m {
        WM_PAINT => {
            let painted = with(|a| {
                if let Some(o) = a.cards.iter_mut().find(|o| o.card.h == h) {
                    a.renderer.paint(&mut o.card);
                    true
                } else {
                    false
                }
            });
            return Ok((painted == Some(true)).then_some(LRESULT(0)));
        }
        LOWER => lower(h),
        WM_ACTIVATE => {
            // Let DefWindowProc handle keyboard focus before lowering without reactivation.
            post(h, LOWER);
            return Ok(None);
        }
        WM_DPICHANGED if l.0 != 0 => {
            // SAFETY: suggested RECT is supplied by Windows and copied before reentering the window proc.
            let r = unsafe { *(l.0 as *const RECT) };
            desktop::place(
                h,
                crate::model::Rect {
                    x: r.left,
                    y: r.top,
                    w: r.right - r.left,
                    h: r.bottom - r.top,
                },
            )?;
            action(h, Action::Remember)?;
        }
        _ => match card(h, |c| c.input(m, w, l)) {
            Some(Action::Return(value)) => return Ok(Some(LRESULT(value))),
            None | Some(Action::None) => return Ok(None),
            Some(act) => action(h, act)?,
        },
    }
    Ok(Some(LRESULT(0)))
}
unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    std::panic::catch_unwind(|| {
        match handle(h, m, w, l) {
            Ok(Some(r)) => r,
            Ok(None) => {
                // SAFETY: forward unconsumed messages unchanged, after releasing any RefCell borrow.
                unsafe { DefWindowProcW(h, m, w, l) }
            }
            Err(e) => {
                if e.code() != ERROR_CANCELLED.to_hresult()
                    && e.code() != windows::Win32::UI::Shell::COPYENGINE_E_USER_CANCELLED
                {
                    crate::log(&format!("message {m}: {e}"));
                    if !matches!(m, WM_SIZE | WM_DPICHANGED | WM_PAINT) {
                        platform::alert(Some(h), &e.to_string())
                    }
                }
                LRESULT(0)
            }
        }
    })
    .unwrap_or_else(|_| {
        // SAFETY: terminate the damaged UI loop without allowing an unwind across WNDPROC.
        unsafe { PostQuitMessage(1) }
        LRESULT(0)
    })
}
unsafe extern "system" fn foreground(
    _: HWINEVENTHOOK,
    _: u32,
    h: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // SAFETY: out-of-context callbacks run on the registering thread. Only read the class
    // and schedule work, without changing any foreground application's window.
    let _ = std::panic::catch_unwind(|| unsafe {
        let mut buf = [0u16; 32];
        let n = GetClassNameW(h, &mut buf);
        if n > 0
            && matches!(
                String::from_utf16_lossy(&buf[..n as usize]).as_str(),
                "Progman" | "WorkerW"
            )
        {
            with(|a| post(a.controller.0, RESTACK));
        }
    });
}
struct Hooks(HWND, HWINEVENTHOOK);
impl Drop for Hooks {
    fn drop(&mut self) {
        // SAFETY: unregister before releasing controller or leaving the thread.
        unsafe {
            if !self.1.is_invalid() {
                let _ = UnhookWinEvent(self.1);
            }
            let _ = WTSUnRegisterSessionNotification(self.0);
        }
    }
}
fn message_loop() -> Result<()> {
    let mut msg = MSG::default();
    // SAFETY: GetMessage fills MSG on success. Stop on WM_QUIT or error, never dispatch stale data.
    unsafe {
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 if msg.wParam.0 != 0 => return Err(Error::new(E_FAIL, "消息循环异常终止")),
                0 => return Ok(()),
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}
pub fn run() -> std::result::Result<(), Box<dyn std::error::Error>> {
    // SAFETY: called before any HWND or OLE initialization. Older systems may only support PMv1.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .or_else(|_| SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE));
    }
    let Some(_instance) = platform::singleton()? else {
        return Ok(());
    };
    let _ole = platform::Ole::start()?;
    let portable = std::env::args_os().any(|arg| arg == "--portable");
    let path = if portable {
        std::env::current_exe()?.with_file_name("config.json")
    } else {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA 不可用")?)
            .join("DesktopTiles")
            .join("config.json")
    };
    // Both binaries can access the same v1 layout. Hold the publisher's lock
    // through recovery and final flush, including in portable mode.
    let _layout_lock = config::lock(&path)?;
    let first = !path.try_exists()?;
    let (cfg, recovered) = config::load(&path)?;
    if recovered {
        platform::alert(
            None,
            "原配置缺失或损坏。已尝试恢复上一份布局，损坏文件已保留。",
        )
    }
    // SAFETY: class name and callback are static, shared cursor is not owned.
    let taskbar = unsafe {
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread().into());
        }
        let message = RegisterWindowMessageW(w!("TaskbarCreated"));
        if message == 0 {
            return Err(Error::from_thread().into());
        }
        message
    };
    let controller = new_window("DesktopTiles", Default::default(), false)?;
    let h = controller.0;
    let (tx, rx) = mpsc::channel();
    let app = App {
        tray: Tray::new(h)?,
        cards: vec![],
        renderer: Renderer::new(h, cfg.settings.theme, cfg.settings.show_thumbnails)?,
        worker: filesystem::Worker::start(platform::Notify::new(h, platform::UPDATE, tx))?,
        rx,
        settings: cfg.settings,
        path,
        portable,
        dirty: recovered,
        writing: None,
        taskbar,
        hidden: false,
        controller,
    };
    if !app.tray.add() {
        timer(h, RETRY, 2000)
    }
    STATE.set(Some(app));
    let result = (|| -> Result<()> {
        // SAFETY: UI thread pumps the out-of-context hook and unregisters via the guard.
        let _hooks = unsafe {
            let _ = WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION);
            Hooks(
                h,
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                ),
            )
        };
        for widget in cfg.widgets {
            add(widget)?;
        }
        with(|a| a.bind(false));
        if first && windows().is_empty() {
            post(h, CREATE)
        }
        crate::log("ready");
        message_loop()
    })();
    if result.is_ok() {
        save(true)
    } else {
        let _ = with(App::finish_save);
    }
    drop(STATE.take());
    crate::log("shutdown");
    Ok(result?)
}
