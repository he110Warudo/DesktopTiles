//! The hidden controller is a top-level recipient of TaskbarCreated. It is
//! independent of the card that happens to be created first.
use super::*;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows::Win32::{System::Threading::CreateMutexW, UI::Shell::*};

const CALLBACK: u32 = WM_APP + 38;
const TEST: u32 = WM_APP + 39;
const RETRY: usize = 70;
const CLASS: PCWSTR = w!("DesktopTiles.Controller");
const KEY_SELECT: u32 = NIN_SELECT | 1;
pub fn instance() -> Result<Option<OwnedHandle>> {
    // SAFETY: CreateMutex gives this process an owned reference even if the
    // session-local object already exists. No lock ownership is requested.
    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\DesktopTiles.FolderPortal"))?;
        let duplicate = GetLastError() == ERROR_ALREADY_EXISTS;
        let guard = OwnedHandle::from_raw_handle(handle.0);
        if duplicate {
            if let Ok(h) = FindWindowW(CLASS, TITLE) {
                let _ = PostMessageW(Some(h), WM_APP + 40, WPARAM(0), LPARAM(0));
            }
            return Ok(None);
        }
        Ok(Some(guard))
    }
}
struct Icon(HICON);
impl Icon {
    fn new() -> Result<Self> {
        let mut pixels = [0u32; 256];
        let mut mask = [255u8; 32];
        for y in 1..15 {
            for x in 1..15 {
                if (7..9).contains(&x) || (7..9).contains(&y) {
                    continue;
                }
                let n = y * 16 + x;
                pixels[n] = if x < 7 && y >= 9 {
                    0xff75e4cf
                } else {
                    0xff329cfa
                };
                mask[n / 8] &= !(0x80 >> (x % 8));
            }
        }
        // SAFETY: 16x16 DWORD pixels and 16 WORD mask rows are copied by User32.
        unsafe {
            Ok(Self(CreateIcon(
                None,
                16,
                16,
                1,
                32,
                mask.as_ptr(),
                pixels.as_ptr().cast(),
            )?))
        }
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: owned non-shared icon, already removed from the tray.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}
pub struct Tray {
    data: NOTIFYICONDATAW,
    _icon: Icon,
    pub recovery: recovery::Recovery,
    _window: Window,
    created: u32,
    retries: Cell<usize>,
    registrations: Cell<usize>,
    available: Cell<bool>,
    version4: Cell<bool>,
    portable: bool,
}
impl Tray {
    pub fn new(portable: bool) -> Result<Self> {
        // SAFETY: permanent proc, static strings and UI-owned hidden popup.
        let (window, created) = unsafe {
            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            if created == 0 {
                return Err(Error::from_thread());
            }
            (
                Window::create(
                    CLASS,
                    TITLE,
                    Some(procedure),
                    RECT::default(),
                    WINDOW_EX_STYLE::default(),
                    WNDCLASS_STYLES::default(),
                )?,
                created,
            )
        };
        let icon = Icon::new()?;
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window.handle(),
            uID: 1,
            uCallbackMessage: CALLBACK,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            hIcon: icon.0,
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let text = shell::wide("DesktopTiles · 文件夹卡片");
        data.szTip[..text.len()].copy_from_slice(&text);
        Ok(Self {
            data,
            _icon: icon,
            recovery: recovery::Recovery::new(window.handle()),
            _window: window,
            created,
            portable,
            retries: Cell::new(0),
            registrations: Cell::new(0),
            available: Cell::new(false),
            version4: Cell::new(false),
        })
    }
    pub fn hwnd(&self) -> HWND {
        self.data.hWnd
    }
    pub fn register(&self) {
        let h = self.hwnd();
        // SAFETY: Shell copies the structure. The controller and icon outlive
        // registration. Retry only a failed add, with a bounded backoff.
        unsafe {
            let _ = KillTimer(Some(h), RETRY);
            self.available.set(false);
            if Shell_NotifyIconW(NIM_ADD, &self.data).as_bool()
                || Shell_NotifyIconW(NIM_MODIFY, &self.data).as_bool()
            {
                self.available.set(true);
                self.version4
                    .set(Shell_NotifyIconW(NIM_SETVERSION, &self.data).as_bool());
                self.registrations.set(self.registrations.get() + 1);
                self.retries.set(0);
            } else if let Some(delay) = [250, 750, 2000, 5000].get(self.retries.get()) {
                self.retries.set(self.retries.get() + 1);
                if SetTimer(Some(h), RETRY, *delay, None) == 0 {
                    self.retries.set(0)
                }
            } else {
                self.retries.set(0)
            }
        }
    }
    fn menu(&self, owner: &manager::Manager, pos: POINT) -> Result<usize> {
        let popup = transfer::Popup::new()?;
        let locked = owner.all_locked();
        for (id, text) in [
            (1, "新建卡片"),
            (2, "显示全部卡片"),
            (3, "隐藏全部卡片"),
            (
                4,
                if locked {
                    "解锁全部卡片"
                } else {
                    "锁定全部卡片"
                },
            ),
            (0, ""),
            (7, "自动排列未锁定卡片(&A)"),
            (5, "设置…"),
            (0, ""),
            (6, "保存并退出"),
        ] {
            // A title-bar menu remains usable if Explorer rejects registration.
            // Don't offer to hide the last visible route back into the app.
            if id == 3 && !self.available.get() {
                continue;
            }
            popup.add(id, text, false)?;
        }
        Ok(popup.show(self.hwnd(), pos))
    }
    fn dispatch(&self, owner: &manager::Manager, id: usize) -> Result<()> {
        match id {
            1 => {
                owner.show_all(true)?;
                owner.add(None)?;
            }
            2 | 3 => {
                owner.show_all(id == 2)?;
                return Ok(());
            }
            4 => owner.lock_all(!owner.all_locked())?,
            7 => {
                if !owner.arrange()? && !owner.diagnostics {
                    // SAFETY: static message on our controller, no application borrow held.
                    unsafe {
                        MessageBoxW(
                            Some(self.hwnd()),
                            w!("未更改布局。请先恢复最小化卡片，或留出更多屏幕空间。"),
                            TITLE,
                            MB_OK | MB_ICONINFORMATION,
                        );
                    }
                }
            }
            5 => {
                let theme = owner.settings.borrow().theme;
                let Some((theme, start)) =
                    settings::show(self.hwnd(), theme, self.portable, owner.diagnostics)?
                else {
                    return Ok(());
                };
                {
                    let mut cfg = owner.settings.borrow_mut();
                    cfg.theme = theme;
                    cfg.start_with_windows = start;
                }
                owner.apply_theme(theme)?;
            }
            6 => {
                owner.save()?;
                // SAFETY: exit the UI message loop, then flush and drop its resources.
                unsafe { PostQuitMessage(0) }
                return Ok(());
            }
            _ => return Ok(()),
        }
        owner.save()
    }
    pub fn handle(
        &self,
        owner: &manager::Manager,
        m: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> Option<LRESULT> {
        let h = self.hwnd();
        let zero = Some(LRESULT(0));
        if let Some(result) = self.recovery.handle(owner, m, w) {
            return Some(result);
        }
        if m == self.created {
            self.recovery.schedule(false)
        }
        if m == self.created || (m == WM_TIMER && w.0 == RETRY) {
            if m == self.created {
                self.retries.set(0)
            } else if self.retries.get() == 0 {
                return zero;
            }
            self.register();
            return zero;
        }
        let mut pos = point(LPARAM(w.0 as isize));
        let action = match m {
            CALLBACK => {
                let event = l.0 as u16 as u32;
                if self.version4.get() {
                    if (l.0 >> 16) as u16 != 1 {
                        return zero;
                    }
                } else {
                    // SAFETY: User32 fills a local screen point for legacy callbacks.
                    if w.0 != 1 || unsafe { GetCursorPos(&mut pos) }.is_err() {
                        return zero;
                    }
                }
                match event {
                    WM_CONTEXTMENU | WM_RBUTTONUP => 0,
                    NIN_SELECT | KEY_SELECT | WM_LBUTTONUP => 2,
                    _ => return zero,
                }
            }
            WM_CLOSE => 6,
            msg if msg == WM_APP + 40 => {
                if !self.available.get() && self.retries.get() == 0 {
                    self.register();
                }
                2
            }
            TEST if owner.diagnostics => match w.0 {
                10 => return Some(LRESULT(self.registrations.get() as isize)),
                11 => {
                    // SAFETY: actual removal of only this diagnostic icon. The
                    // harness subsequently sends TaskbarCreated to this HWND.
                    return Some(LRESULT(
                        unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data) }.as_bool() as isize,
                    ));
                }
                12 => {
                    let id = NOTIFYICONIDENTIFIER {
                        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                        hWnd: h,
                        uID: 1,
                        ..Default::default()
                    };
                    // SAFETY: Shell only reads the stack identifier.
                    return Some(LRESULT(
                        unsafe { Shell_NotifyIconGetRect(&id) }.is_ok() as isize
                    ));
                }
                1..=7 => w.0,
                _ => return zero,
            },
            _ => return None,
        };
        self.invoke(owner, action, pos);
        zero
    }
    pub fn card_menu(&self, owner: &manager::Manager, pos: POINT) {
        self.invoke(owner, 0, pos);
    }
    fn invoke(&self, owner: &manager::Manager, action: usize, pos: POINT) {
        if owner.modal.replace(true) {
            return;
        }
        let result = if action == 0 {
            self.menu(owner, pos)
        } else {
            Ok(action)
        }
        .and_then(|id| self.dispatch(owner, id));
        if result.is_err() {
            // SAFETY: only static strings and the owned hidden window are used.
            unsafe {
                MessageBoxW(
                    Some(self.hwnd()),
                    w!("操作未完成。请检查配置目录和登录启动项权限。"),
                    TITLE,
                    MB_OK | MB_ICONWARNING,
                );
            }
        }
        owner.modal.set(false);
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: remove our own registration before fields destroy the icon and HWND.
        unsafe {
            let _ = KillTimer(Some(self.hwnd()), RETRY);
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}
