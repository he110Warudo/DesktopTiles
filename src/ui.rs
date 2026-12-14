use crate::{config::*, platform::wide, shell::Popup};
use windows::{
    Win32::{
        Foundation::*,
        System::Registry::*,
        UI::{Controls::EM_SETSEL, Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const TRAY: u32 = WM_APP + 3;
pub struct Tray(NOTIFYICONDATAW);
impl Tray {
    pub fn new(h: HWND) -> Result<Self> {
        // SAFETY: stock shared icon remains owned by Windows.
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as _,
            hWnd: h,
            uID: 1,
            uCallbackMessage: TRAY,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            hIcon: unsafe { LoadIconW(None, IDI_APPLICATION)? },
            ..Default::default()
        };
        let label = wide("DesktopTiles · 文件夹卡片");
        n.szTip[..label.len()].copy_from_slice(&label);
        Ok(Self(n))
    }
    pub fn add(&self) -> bool {
        // SAFETY: Shell copies the notification data. Callback HWND lives until tray removal.
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &self.0).as_bool()
                || Shell_NotifyIconW(NIM_MODIFY, &self.0).as_bool()
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: remove only our own (HWND, uID) pair.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.0);
        }
    }
}
pub fn startup(enable: bool, portable: bool) -> Result<()> {
    let run = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = w!("DesktopTiles");
    // SAFETY: only called on an explicit menu command. REG_SZ length includes the terminator.
    unsafe {
        if enable {
            let exe = std::env::current_exe().map_err(|_| Error::from(E_FAIL))?;
            let cmd = wide(format!(
                "\"{}\"{}",
                exe.display(),
                if portable { " --portable" } else { "" }
            ));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                run,
                name,
                REG_SZ.0,
                Some(cmd.as_ptr().cast()),
                (cmd.len() * 2) as u32,
            )
            .ok()
        } else {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, run, name);
            if r == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                r.ok()
            }
        }
    }
}
pub fn cursor() -> POINT {
    let mut p = POINT::default();
    // SAFETY: writable local output.
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
pub fn tray_menu(h: HWND, s: &Settings, locked: bool) -> Result<usize> {
    let m = Popup::new()?;
    for (id, label, state) in [
        (1, "新建文件夹卡片…", false),
        (2, "显示全部卡片", false),
        (3, "隐藏全部卡片", false),
        (4, "锁定全部位置", locked),
        (0, "", false),
        (5, "跟随系统主题", s.theme == Theme::System),
        (6, "浅色主题", s.theme == Theme::Light),
        (7, "深色主题", s.theme == Theme::Dark),
        (8, "显示本地图片缩略图", s.show_thumbnails),
        (9, "登录时启动", s.start_with_windows),
        (0, "", false),
        (10, "刷新所有目录", false),
        (11, "退出 DesktopTiles", false),
    ] {
        m.add(id, label, state)?;
    }
    Ok(m.show(h, cursor()))
}
fn sub(parent: &Popup, label: &str, items: &[(usize, &str, bool)]) -> Result<()> {
    let menu = Popup::new()?;
    for &(id, title, state) in items {
        menu.add(id, title, state)?;
    }
    // SAFETY: after a successful append the parent menu owns and destroys the child.
    unsafe {
        AppendMenuW(
            parent.0,
            MF_POPUP,
            menu.0.0 as usize,
            PCWSTR(wide(label).as_ptr()),
        )?;
    }
    std::mem::forget(menu);
    Ok(())
}
pub fn card_menu(h: HWND, w: &Widget) -> Result<usize> {
    let m = Popup::new()?;
    m.add(20, "打开文件夹", false)?;
    m.add(21, "粘贴\tCtrl+V", false)?;
    m.add(22, "刷新\tF5", false)?;
    m.add(0, "", false)?;
    sub(
        &m,
        "视图",
        &[
            (23, "图标网格", w.view == View::Grid),
            (24, "详细列表", w.view == View::List),
            (0, "", false),
            (25, "显示扩展名", w.show_extensions),
            (26, "显示隐藏项", w.show_hidden),
            (27, "按扩展名筛选…", !w.filter.is_empty()),
        ],
    )?;
    sub(
        &m,
        "排序",
        &[
            (30, "名称", w.sort.field == Field::Name),
            (31, "大小", w.sort.field == Field::Size),
            (32, "修改时间", w.sort.field == Field::Modified),
            (33, "类型", w.sort.field == Field::Type),
            (0, "", false),
            (34, "降序", !w.sort.ascending),
        ],
    )?;
    sub(
        &m,
        "外观",
        &[
            (35, "小图标", w.appearance.icon_size == 28),
            (36, "中图标", w.appearance.icon_size == 40),
            (37, "大图标", w.appearance.icon_size == 64),
            (0, "", false),
            (38, "不透明度（35–100%）…", false),
            (39, "背景色（RGB 十六进制）…", w.appearance.color.is_some()),
        ],
    )?;
    m.add(40, "锁定位置和大小", w.locked)?;
    m.add(41, if w.collapsed { "展开" } else { "折叠" }, false)?;
    m.add(0, "", false)?;
    m.add(42, "修改卡片名称…", false)?;
    m.add(43, "更换文件夹…", false)?;
    m.add(44, "移除卡片（保留文件）", false)?;
    m.add(1, "新建文件夹卡片…", false)?;
    Ok(m.show(h, cursor()))
}

// Generate a standard, DWORD-aligned in-memory dialog template, so IME, tab order,
// default buttons, accessibility and Esc are handled by the OS.
fn template(title: &str) -> Vec<u32> {
    fn dword(v: &mut Vec<u16>, n: u32) {
        v.extend([n as u16, (n >> 16) as u16])
    }
    let mut words = vec![];
    dword(
        &mut words,
        (WS_POPUP | WS_CAPTION | WS_SYSMENU).0 | (DS_CENTER | DS_SETFONT) as u32,
    );
    dword(&mut words, 0);
    words.extend([3, 0, 0, 242, 64, 0, 0]);
    words.extend(wide(title));
    words.push(10);
    words.extend(wide("Segoe UI"));
    for (id, class, x, y, width, height, style, label) in [
        (
            100,
            0x81,
            10,
            10,
            222,
            15,
            ES_AUTOHSCROLL as u32 | WS_BORDER.0,
            "",
        ),
        (1, 0x80, 124, 36, 51, 18, BS_DEFPUSHBUTTON as u32, "确定"),
        (2, 0x80, 181, 36, 51, 18, 0, "取消"),
    ] {
        if words.len() % 2 != 0 {
            words.push(0)
        }
        dword(&mut words, (WS_VISIBLE | WS_CHILD | WS_TABSTOP).0 | style);
        dword(&mut words, 0);
        words.extend([x, y, width, height, id, 0xffff, class]);
        words.extend(wide(label));
        words.push(0);
    }
    if words.len() % 2 != 0 {
        words.push(0)
    }
    words
        .chunks_exact(2)
        .map(|p| p[0] as u32 | ((p[1] as u32) << 16))
        .collect()
}
thread_local! {
    static INITIAL: std::cell::Cell<Vec<u16>> = const { std::cell::Cell::new(Vec::new()) };
    static ANSWER: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, _: LPARAM) -> isize {
    // SAFETY: modal dialog on this UI thread. User32 copies the initial
    // text synchronously. Never interpret a message parameter as a Rust pointer.
    std::panic::catch_unwind(|| unsafe {
        match msg {
            WM_INITDIALOG => {
                let initial = INITIAL.take();
                if initial.is_empty() {
                    return 0;
                }
                if SetDlgItemTextW(h, 100, PCWSTR(initial.as_ptr())).is_err() {
                    let _ = EndDialog(h, -1);
                    return 0;
                }
                SendDlgItemMessageW(h, 100, EM_SETSEL, WPARAM(0), LPARAM(-1));
                1
            }
            WM_COMMAND if matches!(w.0 & 0xffff, 1 | 2) => {
                if w.0 & 0xffff == 1 {
                    let mut buf = [0; 1024];
                    let len = GetDlgItemTextW(h, 100, &mut buf);
                    ANSWER.set(Some(String::from_utf16_lossy(&buf[..len as usize])));
                }
                let _ = EndDialog(h, 1);
                1
            }
            _ => 0,
        }
    })
    .unwrap_or(0)
}
pub fn prompt(h: HWND, title: &str, value: &str) -> Result<Option<String>> {
    let t = template(title);
    // Save outer state across nested modal loops.
    let initial = INITIAL.replace(wide(value));
    let previous = ANSWER.take();
    // SAFETY: DWORD-aligned template lives until the modal call returns.
    let r = unsafe {
        DialogBoxIndirectParamW(None, t.as_ptr().cast(), Some(h), Some(dialog), LPARAM(0))
    };
    let answer = ANSWER.replace(previous);
    INITIAL.set(initial);
    if r == -1 {
        Err(Error::from_thread())
    } else {
        Ok(answer)
    }
}
pub struct Tooltip {
    h: HWND,
    // Comctl32 can retain the address for the life of the tool.
    _text: Vec<u16>,
}
impl Tooltip {
    pub fn show(owner: HWND, text: &str) -> Result<Self> {
        use windows::Win32::UI::Controls::*;
        let mut text = wide(text);
        let pt = cursor();
        // SAFETY: registration and messages are synchronous, with a unique, owned tooltip HWND.
        // Text remains at a fixed allocation until the window has been destroyed.
        unsafe {
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_WIN95_CLASSES,
            })
            .ok()?;
            let h = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            )?;
            let tool = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_TRACK | TTF_TRANSPARENT,
                hwnd: owner,
                uId: 1,
                lpszText: PWSTR(text.as_mut_ptr()),
                ..Default::default()
            };
            let owned = Self { h, _text: text };
            let info = LPARAM((&raw const tool) as isize);
            if SendMessageW(h, TTM_ADDTOOLW, None, Some(info)).0 == 0 {
                return Err(E_FAIL.into());
            }
            SendMessageW(h, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(520)));
            let xy = pt.x as u16 as usize | (((pt.y + 18) as u16 as usize) << 16);
            SendMessageW(h, TTM_TRACKPOSITION, None, Some(LPARAM(xy as isize)));
            SendMessageW(h, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(info));
            Ok(owned)
        }
    }
}
impl Drop for Tooltip {
    fn drop(&mut self) {
        // SAFETY: owned tool window is destroyed before its owner and its backing string.
        unsafe {
            let _ = DestroyWindow(self.h);
        }
    }
}
