//! Window ownership stays on the message-pump thread. Never hold a registry
//! borrow over creation, destruction, modal UI or another call into User32.
use super::*;
use std::collections::HashMap;

pub struct Manager {
    cards: RefCell<HashMap<usize, Rc<App>>>,
    graphics: Rc<Graphics>,
    pool: jobs::Pool,
    diagnostics: bool,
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
    pub fn add(&self, path: Option<PathBuf>) -> Result<()> {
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
                placement(work, &occupied, GetDpiForSystem().max(96)),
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
        let state = State::new(frame.size()?, dpi, system_dark());
        let app = Rc::new(App {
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
