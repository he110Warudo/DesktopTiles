//! Independent top-level HWND. The shell handle is a hint, never an owner.
use std::cell::{Cell, RefCell};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::*,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strategy {
    Anchor,
    Bottom,
}

pub const DESKTOP_FOREGROUND: u32 = WM_APP + 1;
const RETRY: usize = 17;
const SETTLE: usize = 18;
const DELAYS: [u32; 3] = [250, 750, 2000];

thread_local! {
    // WinEvent runs on the installing thread. Never pass a pointer to Rust state.
    static WINDOWS:RefCell<Vec<HWND>>=const{RefCell::new(Vec::new())};
    static HOOK:Cell<HWINEVENTHOOK>=Cell::new(HWINEVENTHOOK::default());
    static DESKTOP_ACTIVE:Cell<bool>=const{Cell::new(false)};
}

fn shell_pid(h: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: query only, the borrowed HWND may vanish and then the result is zero.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    (pid != 0).then_some(pid)
}

fn desktop_class(h: HWND) -> bool {
    let mut buf = [0u16; 32];
    // SAFETY: GetClassNameW only fills the supplied slice.
    let n = unsafe { GetClassNameW(h, &mut buf) };
    n > 0
        && (buf[..n as usize]
            .iter()
            .copied()
            .eq("Progman".encode_utf16())
            || buf[..n as usize]
                .iter()
                .copied()
                .eq("WorkerW".encode_utf16()))
}

struct Search {
    pid: u32,
    found: Option<HWND>,
}
unsafe extern "system" fn probe(h: HWND, p: LPARAM) -> BOOL {
    // SAFETY: EnumWindows is synchronous. p points to the exclusive Search for this call.
    // Neither an HWND nor an address is retained beyond this enumeration by the callback.
    std::panic::catch_unwind(|| unsafe {
        let search = &mut *(p.0 as *mut Search);
        if desktop_class(h)
            && shell_pid(h) == Some(search.pid)
            && IsWindowVisible(h).as_bool()
            && FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok()
        {
            search.found = Some(h);
            return FALSE;
        }
        TRUE
    })
    .unwrap_or(FALSE)
}

fn desktop() -> Option<HWND> {
    // SAFETY: Explorer owns these handles. No writes or private messages to any Shell window.
    unsafe {
        let shell = GetShellWindow();
        let mut search = Search {
            pid: shell_pid(shell)?,
            found: None,
        };
        // Returning FALSE on a match intentionally terminates EnumWindows.
        let _ = EnumWindows(Some(probe), LPARAM((&raw mut search) as isize));
        search
            .found
            .or_else(|| (IsWindowVisible(shell).as_bool() && desktop_class(shell)).then_some(shell))
    }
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
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: asynchronous notification to the live probe on this UI thread, no payload.
        unsafe {
            let on_desktop = desktop_class(h)
                && shell_pid(h).is_some_and(|pid| Some(pid) == shell_pid(GetShellWindow()));
            // Re-anchor on both edges of Show Desktop. Do nothing on app-to-app switches.
            if DESKTOP_ACTIVE.replace(on_desktop) != on_desktop {
                for target in WINDOWS.with(|group| group.borrow().clone()) {
                    let _ = PostMessageW(Some(target), DESKTOP_FOREGROUND, WPARAM(0), LPARAM(0));
                }
            }
        }
    });
}

pub struct DesktopHost {
    hwnd: HWND,
    strategy: Strategy,
    created: u32,
    retries: Cell<usize>,
}

impl DesktopHost {
    pub fn attach(hwnd: HWND, strategy: Strategy) -> Result<Self> {
        // SAFETY: the window and this guard belong to the calling UI thread. Unhook before
        // the window is destroyed. No DLL is loaded into other processes.
        unsafe {
            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            if created == 0 {
                return Err(Error::from_thread());
            }
            if HOOK.get().is_invalid() {
                let events = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                if events.is_invalid() {
                    return Err(Error::from_thread());
                }
                HOOK.set(events);
                DESKTOP_ACTIVE.set(desktop_class(GetForegroundWindow()));
            }
            WINDOWS.with(|group| group.borrow_mut().push(hwnd));
            Ok(Self {
                hwnd,
                strategy,
                created,
                retries: Cell::new(0),
            })
        }
    }
    pub fn strategy(&self) -> Strategy {
        self.strategy
    }

    // The only window we reposition is our own. Never insert after a topmost window.
    fn place(&self, anchor: Option<HWND>) -> Result<bool> {
        // SAFETY: no activation, size or owner changes. A stale insert-after HWND can
        // cause SetWindowPos to fail, in which case we make one bottom placement.
        unsafe {
            let h = self.hwnd;
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER;
            if self.strategy == Strategy::Anchor
                && let Some(shell) = anchor
                && IsWindow(Some(shell)).as_bool()
                && GetWindowLongPtrW(shell, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0
            {
                // Keep a contiguous group above the shell. Already anchored siblings
                // retain their relative order across a foreground notification.
                let mut prev = GetWindow(shell, GW_HWNDPREV).ok();
                let peers = WINDOWS.with(|g| g.borrow().clone());
                for _ in 0..peers.len() {
                    let Some(p) = prev else { break };
                    if p == h {
                        return Ok(true);
                    }
                    if !peers.contains(&p) {
                        break;
                    }
                    prev = GetWindow(p, GW_HWNDPREV).ok();
                }
                // During Show Desktop, the desktop can be the first non-topmost
                // window. HWND_TOP then means just above it in the normal band.
                let after = match prev {
                    Some(p) if GetWindowLongPtrW(p, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 => {
                        Some(p)
                    }
                    _ if GetForegroundWindow() == shell => Some(HWND_TOP),
                    _ => None,
                };
                if let Some(p) = after
                    && SetWindowPos(h, Some(p), 0, 0, 0, 0, flags).is_ok()
                {
                    return Ok(true);
                }
            }
            SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, flags)?;
            Ok(self.strategy == Strategy::Bottom)
        }
    }

    fn reconcile(&self, lookup: impl FnOnce() -> Option<HWND>) -> Result<()> {
        let anchor = match self.strategy {
            Strategy::Anchor => lookup(),
            Strategy::Bottom => None,
        };
        let positioned = self.place(anchor)?;
        let pending = self.retries.get();
        // SAFETY: retry only for missing Shell or a failed anchor. A successful round
        // disarms all recovery timers. There is no periodic maintenance.
        unsafe {
            if pending != 0 {
                let _ = KillTimer(Some(self.hwnd), RETRY);
            }
            if !positioned && let Some(&delay) = DELAYS.get(pending) {
                if SetTimer(Some(self.hwnd), RETRY, delay, None) == 0 {
                    return Err(Error::from_thread());
                }
                self.retries.set(pending + 1);
            } else {
                self.retries.set(0);
            }
        }
        Ok(())
    }

    /// Raise within a contiguous group of our own cards, never across an
    /// unrelated window. A desktop click must not activate the card.
    pub fn reveal(&self) -> Result<()> {
        let peers = WINDOWS.with(|g| g.borrow().clone());
        if peers.len() < 2 {
            return Ok(());
        }
        // SAFETY: UI-owned HWND, bounded walk over sibling handles. A missing
        // or topmost predecessor is not an insertion point.
        unsafe {
            let mut first = self.hwnd;
            for _ in 0..peers.len() {
                let Ok(prev) = GetWindow(first, GW_HWNDPREV) else {
                    return Ok(());
                };
                if !peers.contains(&prev) {
                    if first != self.hwnd
                        && GetWindowLongPtrW(prev, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0
                    {
                        SetWindowPos(
                            self.hwnd,
                            Some(prev),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
                        )?;
                    }
                    break;
                }
                first = prev;
            }
        }
        Ok(())
    }

    pub fn show(&self) -> Result<()> {
        self.reconcile(desktop)?;
        // SAFETY: show our own window at its existing position, never request activation.
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
        Ok(())
    }
    pub fn handle(&self, m: u32, w: WPARAM) -> Result<bool> {
        if m == WM_TIMER && w.0 == SETTLE {
            // SAFETY: a single follow-up after a Shell transition, never periodic.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), SETTLE);
            }
            self.reconcile(desktop)?;
            return Ok(true);
        }
        if m == self.created || m == DESKTOP_FOREGROUND {
            // SAFETY: shell-managed minimize is not a user-requested hide. The probe has
            // no hide command. Restore only our own minimized window.
            if unsafe { IsIconic(self.hwnd) }.as_bool() {
                // SAFETY: SW_SHOWNOACTIVATE does not request foreground.
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
            self.reconcile(desktop)?;
            if self.strategy == Strategy::Anchor {
                // SAFETY: one window-local timer, coalesced by ID and cancelled on delivery.
                unsafe {
                    if SetTimer(Some(self.hwnd), SETTLE, 350, None) == 0 {
                        return Err(Error::from_thread());
                    }
                }
            }
            return Ok(true);
        }
        if m == WM_TIMER && w.0 == RETRY {
            if self.retries.get() != 0 {
                self.reconcile(desktop)?;
            }
            return Ok(true);
        }
        if matches!(m, WM_EXITSIZEMOVE | WM_DISPLAYCHANGE) {
            self.reconcile(desktop)?;
        }
        Ok(false)
    }
}
impl Drop for DesktopHost {
    fn drop(&mut self) {
        let last = WINDOWS.with(|group| {
            let mut group = group.borrow_mut();
            group.retain(|h| *h != self.hwnd);
            group.is_empty()
        });
        // SAFETY: one successful hook registration, owned UI thread, live HWND.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), SETTLE);
            if self.retries.get() != 0 {
                let _ = KillTimer(Some(self.hwnd), RETRY);
            }
            if last {
                DESKTOP_ACTIVE.set(false);
                let _ = UnhookWinEvent(HOOK.replace(HWINEVENTHOOK::default()));
            }
        }
    }
}
#[cfg(test)]
mod tests;
