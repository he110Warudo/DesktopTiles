//! Per-window invalidation and paint transaction for the layered desktop UI.
use crate::renderer::{Canvas, Graphics, Surface};
use std::cell::{Cell, RefCell};
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, System::Registry::*, UI::WindowsAndMessaging::*},
    core::*,
};

pub struct Frame {
    hwnd: HWND,
    pub surface: RefCell<Surface>,
    pending: Cell<Option<RECT>>,
    lost: Cell<bool>,
    pub invalidations: Cell<u64>,
    pub paints: Cell<u64>,
}
pub fn system_dark() -> bool {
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
pub fn point(l: LPARAM) -> POINT {
    POINT {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}

impl Frame {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            surface: RefCell::default(),
            pending: Cell::new(None),
            lost: Cell::new(false),
            invalidations: Cell::new(0),
            paints: Cell::new(0),
        }
    }
    pub fn reset(&self) {
        self.pending.set(None);
        if let Ok(mut surface) = self.surface.try_borrow_mut() {
            surface.release_canvas();
        }
    }
    pub fn size(&self) -> Result<SIZE> {
        let mut r = RECT::default();
        // SAFETY: the UI owns this window. The client rectangle is copied into local storage.
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        Ok(SIZE {
            cx: r.right,
            cy: r.bottom,
        })
    }
    pub fn visible(&self) -> bool {
        // SAFETY: UI thread borrowing its own window, no handle retained.
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
    }
    pub fn invalidate(&self, area: Option<RECT>) -> Result<()> {
        if !self.visible() {
            return Ok(());
        }
        // Occluded layered windows may have an empty PAINTSTRUCT even after
        // explicit invalidation. Merge our own damage independently of clipping.
        let mut dirty = if let Some(r) = area {
            r
        } else {
            let size = self.size()?;
            RECT {
                left: 0,
                top: 0,
                right: size.cx,
                bottom: size.cy,
            }
        };
        if let Some(old) = self.pending.get() {
            dirty.left = old.left.min(dirty.left);
            dirty.top = old.top.min(dirty.top);
            dirty.right = old.right.max(dirty.right);
            dirty.bottom = old.bottom.max(dirty.bottom);
            if old == dirty {
                return Ok(());
            }
        }

        // SAFETY: User32 copies the optional client rectangle during this call.
        unsafe {
            InvalidateRect(
                Some(self.hwnd),
                area.as_ref().map(std::ptr::from_ref),
                false,
            )
            .ok()?;
        }
        self.pending.set(Some(dirty));
        self.invalidations.set(self.invalidations.get() + 1);
        Ok(())
    }

    pub fn paint(&self, graphics: &Graphics, dpi: u32, scene: impl Fn(&Canvas)) -> Result<()> {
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
        let size = self.size()?;
        let mut dirty = self.pending.take().unwrap_or(ps.rcPaint);
        dirty.right = dirty.right.min(size.cx);
        dirty.bottom = dirty.bottom.min(size.cy);
        if dirty.right <= dirty.left || dirty.bottom <= dirty.top {
            return Ok(());
        }
        let Ok(mut surface) = self.surface.try_borrow_mut() else {
            return self.invalidate(Some(dirty));
        };
        let result = surface.paint(graphics, self.hwnd, size, dpi, dirty, scene);
        drop(surface);
        drop(_guard);
        self.finish_draw(result, || self.invalidate(None))
    }

    pub fn lost_target(&self) -> bool {
        self.lost.get()
    }

    fn finish_draw(&self, result: Result<()>, retry: impl FnOnce() -> Result<()>) -> Result<()> {
        match result {
            Ok(()) => {
                self.lost.set(false);
                Ok(())
            }
            Err(e) => {
                // A failed present (e.g. transient size mismatch) also leaves stale pixels.
                // Discard partial updates and retry once. Further retries need external damage.
                self.surface.borrow_mut().release_canvas();
                if !self.lost.replace(true) {
                    use std::io::Write;
                    let _ = writeln!(std::io::stderr(), "DesktopTiles paint: {:?}", e.code());
                    retry()?;
                }
                Ok(())
            }
        }
    }

    /// Only call when the user has explicitly requested diagnostic output.
    pub fn snapshot(&self) -> Result<LRESULT> {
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
        Ok(LRESULT(bytes.len() as isize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_loss_is_local_and_retries_once_per_outage() -> Result<()> {
        let frame = Frame::new(HWND::default());
        let peer = Frame::new(HWND::default());
        let retries = Cell::new(0);
        let fail = || {
            frame.finish_draw(Err(D2DERR_RECREATE_TARGET.into()), || {
                retries.set(retries.get() + 1);
                Ok(())
            })
        };
        for _ in 0..10 {
            fail()?;
        }
        assert!(frame.lost_target());
        assert!(!peer.lost_target());
        assert_eq!(retries.get(), 1);
        frame.finish_draw(Ok(()), || panic!())?;
        assert!(!frame.lost_target());
        fail()?;
        assert_eq!(retries.get(), 2);
        frame.finish_draw(Err(E_FAIL.into()), || panic!())?;
        frame.finish_draw(Ok(()), || panic!())?;
        frame.finish_draw(Err(E_FAIL.into()), || {
            retries.set(retries.get() + 1);
            Ok(())
        })?;
        assert_eq!(retries.get(), 3);
        assert!(frame.lost_target());
        Ok(())
    }
}
