use crate::{
    config::{Monitor, Position, Widget},
    model::{HEADER, Rect, dip, px},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};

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
pub fn place(h: HWND, r: Rect) -> Result<()> {
    // SAFETY: only move our own popup, do not activate it or change Z order.
    unsafe { SetWindowPos(h, None, r.x, r.y, r.w, r.h, SWP_NOACTIVATE | SWP_NOZORDER) }
}
pub fn shape(h: HWND, w: &Widget) -> Result<()> {
    let r = bounds(h)?;
    let radius = px(w.appearance.corner_radius * 2, dpi(h));
    // SAFETY: on success SetWindowRgn takes ownership. On failure we release the region.
    unsafe {
        SetLayeredWindowAttributes(
            h,
            COLORREF(0),
            (w.appearance.opacity * 255.).round() as u8,
            LWA_ALPHA,
        )?;
        let region = CreateRoundRectRgn(0, 0, r.w + 1, r.h + 1, radius, radius);
        if region.is_invalid() {
            return Err(Error::from_thread());
        }
        if SetWindowRgn(h, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
            return Err(E_FAIL.into());
        }
    }
    Ok(())
}
// A Shell class name is a hint only. Never adopt, subclass or send private messages to Explorer.
unsafe extern "system" fn probe(h: HWND, data: LPARAM) -> BOOL {
    // SAFETY: EnumWindows is synchronous. The result pointer remains live during enumeration.
    std::panic::catch_unwind(|| unsafe {
        let mut class = [0u16; 32];
        let n = GetClassNameW(h, &mut class);
        if n > 0
            && matches!(
                String::from_utf16_lossy(&class[..n as usize]).as_str(),
                "WorkerW" | "Progman"
            )
            && IsWindowVisible(h).as_bool()
            && FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok()
        {
            *(data.0 as *mut HWND) = h;
            return FALSE;
        }
        TRUE
    })
    .unwrap_or(FALSE)
}
pub fn lower(h: HWND, mode: crate::config::DesktopMode) {
    // SAFETY: insert only our window behind the window preceding the desktop. If detection
    // fails, prefer the bottom. Never use another application's topmost band.
    unsafe {
        let mut desktop = HWND::default();
        if mode == crate::config::DesktopMode::Auto {
            desktop = GetShellWindow();
            let _ = EnumWindows(Some(probe), LPARAM((&raw mut desktop) as isize));
        }
        let after = if desktop.is_invalid() {
            HWND_BOTTOM
        } else {
            GetWindow(desktop, GW_HWNDPREV).unwrap_or(HWND_BOTTOM)
        };
        if after == h {
            return;
        }
        let after = if after != HWND_BOTTOM
            && GetWindowLongPtrW(after, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
        {
            HWND_BOTTOM
        } else {
            after
        };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if SetWindowPos(h, Some(after), 0, 0, 0, 0, flags).is_err() {
            let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
        }
    }
}
