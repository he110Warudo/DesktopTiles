//! Real HWND experiments on this test thread. The mock host is never Explorer.
use super::*;
use crate::Window;
// Hidden top-level fixtures share a desktop Z-order even across test threads.
static Z_ORDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn fixture() -> Result<Window> {
    // SAFETY: Windows owns the STATIC class. Hidden independent popup, owned by this test.
    unsafe {
        Ok(Window(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            None,
            WS_POPUP,
            10,
            10,
            240,
            120,
            None,
            None,
            None,
            None,
        )?))
    }
}
fn immediately_above(h: HWND, anchor: HWND) -> bool {
    // SAFETY: read-only check on the two local handles.
    unsafe { GetWindow(anchor, GW_HWNDPREV).ok() == Some(h) }
}

#[test]
fn independent_card_survives_host_loss_and_reacquires_replacement() -> Result<()> {
    let _serial = Z_ORDER.lock().unwrap_or_else(|e| e.into_inner());
    let card = fixture()?;
    let host = DesktopHost::attach(card.0, Strategy::Anchor)?;
    let original = fixture()?;
    let _app = fixture()?;
    host.reconcile(|| Some(original.0))?;
    assert!(immediately_above(card.0, original.0));
    let stale = original.0;
    drop(original);
    host.reconcile(|| Some(stale))?;
    assert_eq!(host.retries.get(), 1);
    // SAFETY: the card is still held by this thread.
    assert!(unsafe { IsWindow(Some(card.0)) }.as_bool());
    let replacement = fixture()?;
    let _other_app = fixture()?;
    host.reconcile(|| Some(replacement.0))?;
    assert!(immediately_above(card.0, replacement.0));
    assert_eq!(host.retries.get(), 0);
    Ok(())
}

#[test]
fn missing_shell_recovery_is_bounded_and_rearmed_by_notification() -> Result<()> {
    let _serial = Z_ORDER.lock().unwrap_or_else(|e| e.into_inner());
    let card = fixture()?;
    let host = DesktopHost::attach(card.0, Strategy::Anchor)?;
    for expected in [1, 2, 3, 0] {
        host.reconcile(|| None)?;
        assert_eq!(host.retries.get(), expected);
    }
    assert!(host.handle(WM_TIMER, WPARAM(RETRY))?);
    assert_eq!(host.retries.get(), 0);
    assert!(host.handle(host.created, WPARAM(0))?);
    Ok(())
}

#[test]
fn bottom_strategy_skips_explorer_discovery() -> Result<()> {
    let _serial = Z_ORDER.lock().unwrap_or_else(|e| e.into_inner());
    let card = fixture()?;
    let host = DesktopHost::attach(card.0, Strategy::Bottom)?;
    host.reconcile(|| panic!("bottom placement queried the shell"))?;
    assert_eq!(host.retries.get(), 0);
    Ok(())
}

#[test]
fn embedded_child_is_lost_with_test_parent() -> Result<()> {
    let _serial = Z_ORDER.lock().unwrap_or_else(|e| e.into_inner());
    let parent = fixture()?;
    let temporary = fixture()?;
    // SAFETY: both parent handles belong to this test thread. The child is owned by its
    // current parent. This experiment never changes the parent of a foreign window.
    unsafe {
        let child = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            None,
            WS_CHILD,
            4,
            4,
            16,
            16,
            Some(temporary.0),
            None,
            None,
            None,
        )?;
        let previous = SetParent(child, Some(parent.0))?;
        assert_eq!(previous, temporary.0);
        drop(temporary);
        assert!(IsWindow(Some(child)).as_bool());
        drop(parent);
        assert!(!IsWindow(Some(child)).as_bool());
    }
    Ok(())
}

#[test]
fn group_keeps_one_hook_and_can_reveal_a_peer_without_crossing_an_app() -> Result<()> {
    let _serial = Z_ORDER.lock().unwrap_or_else(|e| e.into_inner());
    let anchor = fixture()?;
    let app = fixture()?;
    let a = fixture()?;
    let b = fixture()?;
    let first = DesktopHost::attach(a.0, Strategy::Anchor)?;
    let hook = HOOK.get();
    let second = DesktopHost::attach(b.0, Strategy::Anchor)?;
    assert_eq!(hook, HOOK.get());
    first.reconcile(|| Some(anchor.0))?;
    second.reconcile(|| Some(anchor.0))?;
    assert!(immediately_above(b.0, a.0));
    first.reveal()?;
    assert!(immediately_above(a.0, b.0));
    assert!(immediately_above(app.0, a.0));
    drop(first);
    assert_eq!(hook, HOOK.get());
    drop(second);
    assert!(HOOK.get().is_invalid());
    Ok(())
}
