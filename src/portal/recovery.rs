//! The hidden controller receives system broadcasts once for the entire group.
//! No periodic monitor polling. Each burst has a single pending recovery.
use super::*;
use windows::Win32::System::RemoteDesktop::*;
const SETTLE: usize = 71;

pub struct Recovery {
    h: HWND,
    pub registered: bool,
    locked: Cell<bool>,
    sleeping: Cell<bool>,
    armed: Cell<bool>,
    refresh: Cell<bool>,
    pub count: Cell<u64>,
}
impl Recovery {
    pub fn new(h: HWND) -> Self {
        // SAFETY: handle belongs to the hidden controller on this thread.
        // Keep the application usable even when Terminal Services isn't ready.
        let registered =
            unsafe { WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION) }.is_ok();
        Self {
            h,
            registered,
            locked: Cell::new(false),
            sleeping: Cell::new(false),
            armed: Cell::new(false),
            refresh: Cell::new(false),
            count: Cell::new(0),
        }
    }
    pub fn paused(&self) -> bool {
        self.locked.get() || self.sleeping.get()
    }
    fn cancel(&self) {
        if self.armed.replace(false) {
            // SAFETY: use only the controller's distinct recovery timer ID.
            unsafe {
                let _ = KillTimer(Some(self.h), SETTLE);
            }
        }
    }
    pub fn schedule(&self, refresh: bool) {
        self.refresh.set(self.refresh.get() || refresh);
        if self.paused() {
            return;
        }
        // SAFETY: a repeated ID resets the delay. On delivery it is disarmed
        // before any window operations can re-enter the message dispatcher.
        let timer = unsafe { SetTimer(Some(self.h), SETTLE, 400, None) };
        if timer != 0 {
            self.armed.set(true)
        }
    }
    pub fn handle(&self, owner: &manager::Manager, m: u32, w: WPARAM) -> Option<LRESULT> {
        match (m, w.0 as u32) {
            (WM_TIMER, n) if n == SETTLE as u32 => {
                if self.armed.get() {
                    self.cancel();
                    if !self.paused() {
                        self.count.set(self.count.get() + 1);
                        owner.recover(self.refresh.replace(false));
                    }
                }
                return Some(LRESULT(0));
            }
            (WM_DISPLAYCHANGE, _) => self.schedule(false),
            (WM_SETTINGCHANGE, n) if n == SPI_SETWORKAREA.0 => self.schedule(false),
            (WM_DEVICECHANGE, DBT_DEVNODES_CHANGED) => self.schedule(false),
            (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => {
                self.locked.set(true);
                self.cancel()
            }
            (
                WM_WTSSESSION_CHANGE,
                WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT,
            ) => {
                self.locked.set(false);
                self.schedule(true)
            }
            (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
                self.sleeping.set(true);
                self.cancel()
            }
            (
                WM_POWERBROADCAST,
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL,
            ) => {
                self.sleeping.set(false);
                self.schedule(true)
            }
            _ => return None,
        }
        if m == WM_POWERBROADCAST {
            Some(LRESULT(1))
        } else {
            None
        }
    }
}
impl Drop for Recovery {
    fn drop(&mut self) {
        self.cancel();
        if self.registered {
            // SAFETY: exactly one successful registration, controller still alive.
            unsafe {
                let _ = WTSUnRegisterSessionNotification(self.h);
            }
        }
    }
}
