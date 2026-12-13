use crate::{
    config::{Monitor, Position, Widget},
    layout::{FOLDED as HEADER, px},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    fn fit(self, work: Self) -> Self {
        let w = self.w.min(work.w).min(4096);
        let h = self.h.min(work.h).min(4096);
        Self {
            x: self.x.clamp(work.x, work.x + work.w - w),
            y: self.y.clamp(work.y, work.y + work.h - h),
            w,
            h,
        }
    }
    pub fn native(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}
fn dip(n: i32, dpi: u32) -> i32 {
    ((n as i64 * 96 + dpi as i64 / 2) / dpi as i64) as i32
}
pub fn dpi(h: HWND) -> u32 {
    // SAFETY: query only, handle belongs to the UI thread.
    unsafe { GetDpiForWindow(h).max(96) }
}
pub fn bounds(h: HWND) -> Result<Rect> {
    let mut r = RECT::default();
    // SAFETY: writable stack output, no ownership transfer.
    unsafe {
        GetWindowRect(h, &mut r)?;
    }
    Ok(Rect {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    })
}
fn display(m: HMONITOR) -> Result<(Monitor, Rect)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of_val(&info) as u32;
    let mut x = 96;
    let mut y = 96;
    // SAFETY: MONITORINFOEXW extends MONITORINFO at offset zero. OS only borrows the buffer.
    unsafe {
        GetMonitorInfoW(m, &mut info.monitorInfo).ok()?;
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    let r = info.monitorInfo.rcWork;
    let name = String::from_utf16_lossy(&info.szDevice);
    Ok((
        Monitor {
            id: Some(name.trim_end_matches('\0').into()),
            dpi: x.max(96),
        },
        Rect {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        },
    ))
}
unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: synchronous EnumDisplayMonitors, data points to the exclusive local vector for this call.
    std::panic::catch_unwind(|| {
        if let Ok(d) = display(m) {
            unsafe { (*(data.0 as *mut Vec<(Monitor, Rect)>)).push(d) }
        }
        TRUE
    })
    .unwrap_or(FALSE)
}
pub fn restore(w: &Widget) -> Result<Rect> {
    let mut screens: Vec<(Monitor, Rect)> = Vec::new();
    let p = POINT {
        x: w.position.x,
        y: w.position.y,
    };
    // SAFETY: callback does not store its argument and cannot unwind across the ABI.
    let nearest = unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM((&raw mut screens) as isize),
        );
        MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
    };
    let (m, r) = match screens.into_iter().find(|(m, _)| m.id == w.monitor.id) {
        Some(info) => info,
        None => display(nearest)?,
    };
    Ok(Rect {
        x: p.x,
        y: p.y,
        w: px(w.size.width, m.dpi),
        h: px(if w.collapsed { HEADER } else { w.size.height }, m.dpi),
    }
    .fit(r))
}
pub fn remember(h: HWND, w: &mut Widget) -> Result<()> {
    let r = bounds(h)?;
    // SAFETY: monitor handle is borrowed from the OS.
    let (m, _) = display(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) })?;
    w.monitor = m;
    w.position = Position { x: r.x, y: r.y };
    w.size.width = dip(r.w, dpi(h));
    if !w.collapsed {
        w.size.height = dip(r.h, dpi(h));
    }
    w.normalize();
    Ok(())
}

#[test]
fn negative_origin_and_removed_display() {
    let area = Rect {
        x: -1920,
        y: 10,
        w: 1920,
        h: 1000,
    };
    let r = Rect {
        x: i32::MAX,
        y: -99999,
        w: 500,
        h: 600,
    }
    .fit(area);
    assert_eq!((r.x, r.y), (-500, 10));
    assert_eq!(
        Rect {
            w: 5000,
            h: 5000,
            ..r
        }
        .fit(area),
        area
    );
    assert_eq!(dip(px(472, 144), 144), 472);
}
