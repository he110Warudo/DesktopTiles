use crate::{
    desktop,
    model::{HEADER, dip, px},
    widget::Card,
};
use windows::Win32::{
    Foundation::*,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
pub const TIP: usize = 6;
pub enum Action {
    None,
    Return(isize),
    Menu,
    Open(usize),
    Context,
    Drag,
    Copy(bool),
    Paste,
    Delete,
    Rename,
    Reveal,
    Refresh,
    Collapse,
    Reshape,
    Remember,
}
fn key(k: VIRTUAL_KEY) -> bool {
    // SAFETY: query key state associated with this thread's message queue.
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
fn xy(l: LPARAM, d: u32) -> (i32, i32) {
    (dip(l.0 as i16 as i32, d), dip((l.0 >> 16) as i16 as i32, d))
}
fn hit(c: &Card, l: LPARAM) -> u32 {
    let Ok(r) = desktop::bounds(c.h) else {
        return HTCLIENT;
    };
    let d = desktop::dpi(c.h);
    let x = dip(l.0 as i16 as i32 - r.x, d);
    let y = dip((l.0 >> 16) as i16 as i32 - r.y, d);
    let (width, height) = (dip(r.w, d), dip(r.h, d));
    if !c.cfg.locked {
        if !c.cfg.collapsed {
            match (x < 6, x >= width - 6, y < 6, y >= height - 6) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, _, _, _) => return HTLEFT,
                (_, true, _, _) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (_, _, _, true) => return HTBOTTOM,
                _ => (),
            }
        }
        if y < HEADER && x >= 40 && x < width - 80 {
            return HTCAPTION;
        }
    }
    HTCLIENT
}
impl Card {
    fn keydown(&mut self, k: VIRTUAL_KEY) -> Action {
        if self.cfg.collapsed {
            return match k {
                VK_RETURN | VK_SPACE => Action::Collapse,
                VK_APPS => Action::Menu,
                VK_F5 => Action::Refresh,
                _ => Action::None,
            };
        }
        let ctrl = key(VK_CONTROL);
        let shift = key(VK_SHIFT);
        let l = self.layout();
        let n = self.items.len();
        if ctrl {
            match k {
                VK_A => {
                    self.selection.names = self.items.iter().map(|e| e.name.clone()).collect();
                    self.redraw();
                    return Action::Return(0);
                }
                VK_C => return Action::Copy(false),
                VK_X => return Action::Copy(true),
                VK_V => return Action::Paste,
                VK_O => return Action::Reveal,
                _ => (),
            }
        }
        let i = self.selection.focus.unwrap_or(0);
        let cols = l.columns as usize;
        let page = cols * ((l.height - HEADER) / l.row).max(1) as usize;
        let j = match k {
            VK_F2 => return Action::Rename,
            VK_DELETE => return Action::Delete,
            VK_F5 => return Action::Refresh,
            VK_RETURN if self.selection.focus.is_none() => return Action::None,
            VK_RETURN => return Action::Open(i),
            VK_APPS => return Action::Context,
            VK_ESCAPE => {
                self.selection = Default::default();
                self.redraw();
                return Action::Return(0);
            }
            VK_HOME => 0,
            VK_END => n.saturating_sub(1),
            VK_LEFT => i.saturating_sub(1),
            VK_RIGHT => i + 1,
            VK_UP => i.saturating_sub(cols),
            VK_DOWN => i + cols,
            VK_PRIOR => i.saturating_sub(page),
            VK_NEXT => i + page,
            VK_SPACE => i,
            _ => return Action::None,
        };
        let j = if self.selection.focus.is_none() && k != VK_END {
            0
        } else {
            j.min(n.saturating_sub(1))
        };
        if n > 0 && !self.cfg.collapsed {
            if ctrl && !shift && k != VK_SPACE {
                self.selection.focus = Some(j)
            } else {
                self.selection.choose(&self.items, j, ctrl, shift);
            }
            self.scroll = l.reveal(j);
            self.set_hover(None);
            self.redraw();
        }
        Action::Return(0)
    }
    pub fn input(&mut self, m: u32, w: WPARAM, l: LPARAM) -> Action {
        let h = self.h;
        let d = desktop::dpi(h);
        let (x, y) = xy(l, d);
        match m {
            WM_NCHITTEST => return Action::Return(hit(self, l) as isize),
            WM_GETMINMAXINFO if l.0 != 0 => {
                // SAFETY: Windows supplies a writable MINMAXINFO for this message only.
                unsafe {
                    (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                        x: px(252, d),
                        y: px(if self.cfg.collapsed { HEADER } else { 160 }, d),
                    };
                }
            }
            WM_NCLBUTTONDBLCLK if w.0 == HTCAPTION as usize => return Action::Collapse,
            WM_RBUTTONUP | WM_NCRBUTTONUP => {
                if m == WM_RBUTTONUP
                    && let Some(i) = self.layout().hit(x, y)
                {
                    if !self.selection.names.contains(&self.items[i].name) {
                        self.selection.choose(&self.items, i, false, false);
                        self.redraw();
                    }
                    return Action::Context;
                }
                return Action::Menu;
            }
            WM_LBUTTONDBLCLK => {
                if y < HEADER {
                    return Action::Collapse;
                }
                if let Some(i) = self.layout().hit(x, y) {
                    return Action::Open(i);
                }
            }
            WM_LBUTTONDOWN => {
                self.set_hover(None);
                let layout = self.layout();
                if y < HEADER {
                    if x >= layout.width - 44 {
                        return Action::Menu;
                    }
                    if x >= layout.width - 80 {
                        return Action::Collapse;
                    }
                    if x < 40 {
                        return Action::Open(usize::MAX);
                    }
                    return Action::Return(0);
                }
                let ctrl = key(VK_CONTROL);
                let shift = key(VK_SHIFT);
                if let Some(i) = layout.hit(x, y) {
                    let defer =
                        !ctrl && !shift && self.selection.names.contains(&self.items[i].name);
                    if !defer {
                        self.selection.choose(&self.items, i, ctrl, shift)
                    }
                    self.down = Some((x, y, i, defer));
                    // SAFETY: capture belongs to this window until button up, drag, or capture loss.
                    unsafe {
                        SetCapture(h);
                    }
                } else if !ctrl {
                    self.selection = Default::default()
                }
                self.redraw()
            }
            WM_LBUTTONUP => {
                if let Some((_, _, i, defer)) = self.down.take()
                    && defer
                {
                    self.selection.choose(&self.items, i, false, false);
                    self.redraw();
                }
                release(h);
            }
            WM_CAPTURECHANGED => self.down = None,
            WM_MOUSEMOVE => {
                if let Some((sx, sy, _, _)) = self.down
                    && ((sx - x).abs() > 4 || (sy - y).abs() > 4)
                {
                    self.down = None;
                    release(h);
                    return Action::Drag;
                }
                let hover = self.layout().hit(x, y);
                if self.hover != hover {
                    self.set_hover(hover);
                    // SAFETY: one-shot leave registration and hover delay. Cancelled on item change.
                    unsafe {
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            ..Default::default()
                        };
                        let _ = TrackMouseEvent(&mut track);
                        let _ = KillTimer(Some(h), TIP);
                        if hover.is_some() {
                            SetTimer(Some(h), TIP, 650, None);
                        }
                    }
                }
            }
            WM_TIMER if w.0 == TIP => {
                // SAFETY: only cancel this card's timer.
                unsafe {
                    let _ = KillTimer(Some(h), TIP);
                }
                if let Some(e) = self.hover.and_then(|i| self.items.get(i)) {
                    self.tip = crate::ui::Tooltip::show(h, &e.label).ok();
                }
            }
            WM_MOUSELEAVE => self.set_hover(None),
            WM_MOUSEWHEEL => {
                let layout = self.layout();
                let dz = (w.0 >> 16) as i16 as i32;
                self.scroll = (layout.scroll - dz * layout.row / 120).clamp(0, layout.max_scroll);
                self.set_hover(None);
                self.redraw()
            }
            WM_KEYDOWN => return self.keydown(VIRTUAL_KEY(w.0 as u16)),
            WM_SHOWWINDOW if w.0 == 0 => {
                self.set_hover(None);
                return Action::None;
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                self.set_hover(None);
                self.focused = m == WM_SETFOCUS;
                self.redraw();
            }
            WM_SIZE if w.0 as u32 != SIZE_MINIMIZED => {
                self.scroll = self.layout().scroll;
                self.redraw();
                return Action::Reshape;
            }
            WM_EXITSIZEMOVE => return Action::Remember,
            WM_CLOSE => return Action::Return(0),
            _ => return Action::None,
        }
        Action::Return(0)
    }
}
fn release(h: HWND) {
    // SAFETY: never release capture owned by another window.
    unsafe {
        if GetCapture() == h {
            let _ = ReleaseCapture();
        }
    }
}
