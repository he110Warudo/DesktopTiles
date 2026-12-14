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
    if r.right <= r.left || r.bottom <= r.top {
        return Err(E_FAIL.into());
    }
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: device name comes from the initialized MONITORINFOEXW. Only
    // a local copy of the interface path is retained, never an HMONITOR.
    let found = unsafe {
        EnumDisplayDevicesW(
            PCWSTR(info.szDevice.as_ptr()),
            0,
            &mut device,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    }
    .as_bool();
    let interface = if found && device.DeviceID[0] != 0 {
        Some(
            String::from_utf16_lossy(&device.DeviceID)
                .trim_end_matches('\0')
                .to_owned(),
        )
    } else {
        None
    };
    Ok((
        Monitor {
            interface,
            origin: Some(Position {
                x: r.left,
                y: r.top,
            }),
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
type Screen = (Monitor, Rect);

fn choose<'a>(saved: &Monitor, screens: &'a [Screen]) -> Option<&'a Screen> {
    if let Some(id) = saved.interface.as_ref() {
        return screens
            .iter()
            .find(|(m, _)| m.interface.as_ref() == Some(id));
    }
    screens
        .iter()
        .find(|(m, _)| saved.id.is_some() && saved.id == m.id)
}
fn target(w: &Widget, (screen, work): &Screen) -> Rect {
    // Keep physical coordinates exact on an unchanged display. For a moved
    // work area scale the offset, never the signed virtual desktop origin.
    let mut p = w.position;
    if let Some(old) = w.monitor.origin
        && w.monitor.dpi != 0
    {
        let offset = |pos: i32, origin: i32, start: i32| {
            let delta = (pos as f64 - origin as f64) * screen.dpi as f64 / w.monitor.dpi as f64;
            start.saturating_add(delta.round() as i32)
        };
        p.x = offset(p.x, old.x, work.x);
        p.y = offset(p.y, old.y, work.y);
    }
    Rect {
        x: p.x,
        y: p.y,
        w: px(w.size.width, screen.dpi),
        h: px(if w.collapsed { HEADER } else { w.size.height }, screen.dpi),
    }
    .fit(*work)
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
    if let Some(screen) = choose(&w.monitor, &screens) {
        Ok(target(w, screen))
    } else {
        Ok(target(w, &display(nearest)?))
    }
}
pub fn place(h: HWND, r: Rect) -> Result<()> {
    if bounds(h)? != r {
        // SAFETY: only change our own popup's geometry. WM_DPICHANGED may
        // re-enter the window procedure, so no registry borrow is held here.
        unsafe {
            SetWindowPos(
                h,
                None,
                r.x,
                r.y,
                r.w,
                r.h,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            )?
        }
    }
    Ok(())
}
fn snapped(r: Rect, work: Rect, dpi: u32, grid: bool, edges: bool) -> Rect {
    let step = px(16, dpi);
    let limit = px(10, dpi) as u32;
    let axis = |n: i32, start: i32, span: i32, length: i32| {
        let end = start + span - length;
        if edges && n.abs_diff(start) <= limit {
            return start;
        }
        if edges && n.abs_diff(end) <= limit {
            return end;
        }
        if grid && (start..=end).contains(&n) {
            return (start + ((n - start + step / 2) / step) * step).min(end);
        }
        n
    };
    Rect {
        x: axis(r.x, work.x, work.w, r.w),
        y: axis(r.y, work.y, work.h, r.h),
        ..r
    }
}
pub fn work_area(h: HWND) -> Result<Rect> {
    // SAFETY: immediate query of a borrowed monitor for a live card.
    let (_, work) = display(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) })?;
    Ok(work)
}

// Try row starts immediately below existing cards, skipping occupied spans.
// The caller prepares the entire arrangement before it moves any window.
pub fn free_slot(mut card: Rect, work: Rect, occupied: &[Rect], gap: i32) -> Option<Rect> {
    let mut rows = vec![work.y];
    for r in occupied {
        let y = r.y + r.h + gap;
        if y > work.y && y + card.h <= work.y + work.h {
            rows.push(y);
        }
    }
    rows.sort_unstable();
    rows.dedup();
    let mut spans = occupied.to_vec();
    spans.sort_unstable_by_key(|r| r.x);
    for y in rows {
        card.y = y;
        card.x = work.x;
        if y + card.h > work.y + work.h {
            break;
        }
        for r in &spans {
            if r.y >= y + card.h + gap
                || r.y + r.h + gap <= y
                || r.x + r.w <= work.x
                || r.x >= work.x + work.w
            {
                continue;
            }
            if card.x + card.w + gap <= r.x {
                break;
            }
            card.x = card.x.max(r.x + r.w + gap);
        }
        if card.x + card.w <= work.x + work.w {
            return Some(card);
        }
    }
    None
}
#[test]
fn arrange_respects_obstacles_and_full_screen() {
    let work = Rect {
        x: -1000,
        y: 80,
        w: 1000,
        h: 500,
    };
    let card = Rect {
        w: 490,
        h: 240,
        ..work
    };
    let right = free_slot(card, work, &[card], 20).unwrap();
    assert_eq!(right.x, -490);
    let next = free_slot(card, work, &[right, card], 20).unwrap();
    assert_eq!(next.y, 340);
    assert!(free_slot(card, work, &[work], 20).is_none());
}

pub fn snap(h: HWND, w: &Widget) -> Result<()> {
    if !w.snap_grid && !w.snap_edges {
        return Ok(());
    }
    let work = work_area(h)?;
    place(
        h,
        snapped(bounds(h)?, work, dpi(h), w.snap_grid, w.snap_edges),
    )
}
#[test]
fn snap_relative_to_negative_work_area() {
    let work = Rect {
        x: -1920,
        y: 40,
        w: 1920,
        h: 1040,
    };
    let r = Rect {
        x: -1892,
        y: 56,
        w: 501,
        h: 400,
    };
    assert_eq!(
        snapped(r, work, 144, true, true),
        Rect {
            x: -1896,
            y: 64,
            ..r
        }
    );
    let near = Rect {
        x: -510,
        y: 688,
        ..r
    };
    assert_eq!(
        snapped(near, work, 120, true, true),
        Rect {
            x: -501,
            y: 680,
            ..r
        }
    );
    assert_eq!(snapped(near, work, 120, false, false), near);
}
pub fn remember(h: HWND, w: &mut Widget) -> Result<()> {
    let r = bounds(h)?;
    // SAFETY: monitor handle is borrowed from the OS.
    let (mut m, _) = display(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) })?;
    m.dpi = dpi(h);
    w.monitor = m;
    w.position = Position { x: r.x, y: r.y };
    w.size.width = dip(r.w, w.monitor.dpi);
    if !w.collapsed {
        w.size.height = dip(r.h, w.monitor.dpi);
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
#[test]
fn reconnect_by_interface_after_renumber_and_scale() {
    let old = Monitor {
        id: Some("DISPLAY1".into()),
        interface: Some("panel".into()),
        dpi: 144,
        origin: Some(Position { x: -2400, y: 0 }),
    };
    let mut w = Widget {
        monitor: old,
        position: Position { x: -2250, y: 300 },
        ..Default::default()
    };
    let fallback = (
        Monitor {
            id: Some("DISPLAY1".into()),
            dpi: 96,
            ..Default::default()
        },
        Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        },
    );
    let restored = (
        Monitor {
            id: Some("DISPLAY3".into()),
            interface: Some("panel".into()),
            dpi: 120,
            ..Default::default()
        },
        Rect {
            x: 1920,
            y: -200,
            w: 1600,
            h: 900,
        },
    );
    let screens = [fallback, restored];
    assert!(choose(&w.monitor, &screens[..1]).is_none());
    let temporary = target(&w, &screens[0]);
    assert_eq!((temporary.x, temporary.y), (100, 200));
    let selected = choose(&w.monitor, &screens).unwrap();
    let next = target(&w, selected);
    assert_eq!((next.x, next.y, next.w, next.h), (2045, 50, 525, 420));
    w.collapsed = true;
    assert_eq!(target(&w, selected).h, px(HEADER, 120));
    w.position.x = i32::MAX;
    assert_eq!(target(&w, selected).x, 1920 + 1600 - 525);
}
