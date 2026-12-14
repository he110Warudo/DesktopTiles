//! Read the actual Run entry. JSON alone is never authorization to write it.
use crate::{config::Theme, shell::wide, title};
use windows::{
    Win32::{
        Foundation::*,
        System::Registry::*,
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::*,
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("DesktopTiles");
fn command(portable: bool) -> Result<Vec<u16>> {
    let path = std::env::current_exe().map_err(|_| Error::from(E_FAIL))?;
    let mut value = std::ffi::OsString::from("\"");
    value.push(path);
    value.push(if portable { "\" --portable" } else { "\"" });
    Ok(wide(value))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Startup {
    Off,
    On,
    Unavailable,
}
fn read(key: PCWSTR, cmd: &[u16]) -> Startup {
    let mut buf = [0u16; 512];
    let mut bytes = size_of_val(&buf) as u32;
    // SAFETY: the key is a terminated static name or a live test string.
    // Read only REG_SZ into a fixed-size buffer. Never claim foreign values.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    match result {
        ERROR_FILE_NOT_FOUND if cmd.len() <= 261 => Startup::Off,
        ERROR_SUCCESS if buf.get(..bytes as usize / 2) == Some(cmd) => Startup::On,
        _ => Startup::Unavailable,
    }
}
fn change(key: PCWSTR, cmd: &[u16], enable: bool) -> Result<()> {
    let current = read(key, cmd);
    if current == Startup::Unavailable {
        return Err(E_ACCESSDENIED.into());
    }
    if (current == Startup::On) == enable {
        return Ok(());
    }
    // SAFETY: only invoked by a confirmed changed checkbox or the isolated test.
    // The command includes a trailing NUL and quotes around the exact exe path.
    unsafe {
        if enable {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                NAME,
                REG_SZ.0,
                Some(cmd.as_ptr().cast()),
                size_of_val(cmd) as u32,
            )
            .ok()?
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME).ok()?
        }
    }
    Ok(())
}
pub fn startup(portable: bool) -> Startup {
    command(portable).map_or(Startup::Unavailable, |cmd| read(RUN, &cmd))
}

unsafe extern "system" fn dialog(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> isize {
    // SAFETY: only scalar values cross the callback. User32 owns the dialog
    // controls. All control access is synchronous on the dialog's STA.
    std::panic::catch_unwind(|| unsafe {
        match m {
            WM_INITDIALOG => {
                if CheckRadioButton(h, 10, 12, 10 + (l.0 as i32 & 3)).is_err()
                    || (l.0 & 4 != 0 && CheckDlgButton(h, 20, BST_CHECKED).is_err())
                {
                    let _ = EndDialog(h, -1);
                    return 0;
                }
                1
            }
            WM_COMMAND if w.0 as u16 == 1 => {
                let theme = (10..=12)
                    .find(|id| IsDlgButtonChecked(h, *id) == 1)
                    .unwrap_or(10)
                    - 10;
                let startup = IsDlgButtonChecked(h, 20) == 1;
                let _ = EndDialog(h, 8 | theme as isize | if startup { 4 } else { 0 });
                1
            }
            WM_CLOSE | WM_COMMAND if m == WM_CLOSE || w.0 as u16 == 2 => {
                let _ = EndDialog(h, 2);
                1
            }
            _ => 0,
        }
    })
    .unwrap_or(0)
}

pub fn show(
    owner: HWND,
    theme: Theme,
    portable: bool,
    diagnostics: bool,
) -> Result<Option<(Theme, bool)>> {
    let status = if diagnostics {
        Startup::Unavailable
    } else {
        startup(portable)
    };
    let radio = BS_AUTORADIOBUTTON as u32;
    let tab = WS_TABSTOP.0;
    let disabled = status == Startup::Unavailable;
    let data = title::build(
        "DesktopTiles 设置",
        242,
        130,
        &[
            (0x82, 101, 12, 10, 218, 14, 0, "卡片主题"),
            (
                0x80,
                10,
                12,
                28,
                85,
                14,
                WS_GROUP.0 | radio | tab,
                "跟随系统",
            ),
            (0x80, 11, 101, 28, 57, 14, radio, "浅色"),
            (0x80, 12, 164, 28, 57, 14, radio, "深色"),
            (
                0x80,
                20,
                12,
                55,
                218,
                15,
                WS_GROUP.0
                    | tab
                    | BS_AUTOCHECKBOX as u32
                    | if disabled { WS_DISABLED.0 } else { 0 },
                "登录 Windows 时启动 DesktopTiles",
            ),
            (
                0x82,
                102,
                12,
                73,
                220,
                14,
                0,
                if disabled {
                    "诊断模式或启动项不可用，未启用修改"
                } else if portable {
                    "登录时将使用当前便携版路径"
                } else {
                    "仅对当前 Windows 用户生效"
                },
            ),
            (
                0x80,
                1,
                118,
                101,
                53,
                18,
                tab | BS_DEFPUSHBUTTON as u32,
                "保存",
            ),
            (0x80, 2, 177, 101, 53, 18, tab, "取消"),
        ],
    );
    let flags = match theme {
        Theme::System => 0,
        Theme::Light => 1,
        Theme::Dark => 2,
    } | if status == Startup::On { 4 } else { 0 };
    // SAFETY: aligned dialog storage, static callback and live owner on this thread.
    let result = unsafe {
        DialogBoxIndirectParamW(
            None,
            data.as_ptr().cast(),
            Some(owner),
            Some(dialog),
            LPARAM(flags),
        )
    };
    if result == 2 {
        return Ok(None);
    }
    if !(8..=14).contains(&result) {
        return Err(E_FAIL.into());
    }
    let theme = match result & 3 {
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => Theme::System,
    };
    let enabled = result & 4 != 0 && !disabled;
    if !disabled && enabled != (status == Startup::On) {
        change(RUN, &command(portable)?, enabled)?;
    }
    Ok(Some((theme, enabled)))
}

#[test]
fn isolated_run_value_roundtrip() -> Result<()> {
    let path = wide(format!(
        "Software\\DesktopTilesTest-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let key = PCWSTR(path.as_ptr());
    let cmd = command(true)?;
    assert!(String::from_utf16_lossy(&cmd).ends_with("\" --portable\0"));
    assert!(read(key, &cmd) == Startup::Off);
    change(key, &cmd, true)
        .map_err(|e| Error::new(e.code(), format!("写入独立测试键失败，{e}")))?;
    assert!(read(key, &cmd) == Startup::On);
    assert!(change(key, &command(false)?, false).is_err());
    change(key, &cmd, false)
        .map_err(|e| Error::new(e.code(), format!("删除独立测试值失败，{e}")))?;
    assert!(read(key, &cmd) == Startup::Off);
    // SAFETY: unique, now empty, non-Run test key. No user startup entry is touched.
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, key).ok()? }
    Ok(())
}
