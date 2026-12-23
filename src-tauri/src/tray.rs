//! System tray icon, context menu, popover positioning, and window helpers.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::image::Image;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Position, Rect, WebviewWindow,
};

pub const TRAY_ID: &str = "agent-hub-tray";

const MENU_SHOW_MAIN: &str = "show_main";
const MENU_REFRESH: &str = "refresh";
const MENU_QUIT: &str = "quit";

const POPOVER_FALLBACK_WIDTH: f64 = 380.0;
const POPOVER_FALLBACK_HEIGHT: f64 = 520.0;
const POPOVER_MARGIN_LOGICAL: f64 = 8.0;
const FOCUS_HIDE_DEBOUNCE_MS: u64 = 250;

static LAST_FOCUS_HIDE_MS: AtomicU64 = AtomicU64::new(0);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Record that the tray popover was just hidden due to focus loss so an immediate
/// left-click on the tray icon does not bounce it right back open on macOS.
pub fn mark_tray_hidden_by_blur() {
    LAST_FOCUS_HIDE_MS.store(now_epoch_ms(), Ordering::SeqCst);
}

/// Build and register the system tray icon, right-click menu, and left-click popover toggle.
pub fn init_tray(app: &AppHandle) -> tauri::Result<()> {
    let icon = Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?;

    let show_main_item = MenuItemBuilder::with_id(MENU_SHOW_MAIN, "打开主看板").build(app)?;
    let refresh_item = MenuItemBuilder::with_id(MENU_REFRESH, "立即刷新").build(app)?;
    let quit_item = MenuItemBuilder::with_id(MENU_QUIT, "退出 Agent Hub").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&show_main_item)
        .item(&refresh_item)
        .separator()
        .item(&quit_item)
        .build()?;

    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Agent Hub · Idle")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_SHOW_MAIN => {
                let _ = show_main_window(app);
            }
            MENU_REFRESH => {
                crate::trigger_refresh(app.clone());
            }
            MENU_QUIT => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                toggle_tray_popover(tray.app_handle(), rect);
            }
        });

    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(icon);

    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(icon);

    builder.build(app)?;
    Ok(())
}

/// Update tray icon tooltip (and macOS menu bar title badge) with live running count.
pub fn update_tray_badge(app: &AppHandle, running_count: u32) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    let tooltip = if running_count > 0 {
        format!("Agent Hub · {running_count} active")
    } else {
        "Agent Hub · Idle".to_string()
    };
    let _ = tray.set_tooltip(Some(&tooltip));

    #[cfg(target_os = "macos")]
    {
        let title = if running_count > 0 {
            format!(" ⚡{running_count}")
        } else {
            String::new()
        };
        let _ = tray.set_title(Some(&title));
    }
}

/// Hide the tray popover and bring the main dashboard window to front.
pub fn show_main_window(app: &AppHandle) -> Result<(), String> {
    if let Some(tray_win) = app.get_webview_window("tray") {
        let _ = tray_win.hide();
    }
    if let Some(main_win) = app.get_webview_window("main") {
        main_win.show().map_err(|e| e.to_string())?;
        let _ = main_win.unminimize();
        main_win.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Toggle the `tray` popover window, positioning it cleanly near the clicked tray icon rect.
fn toggle_tray_popover(app: &AppHandle, rect: Rect) {
    let Some(tray_win) = app.get_webview_window("tray") else {
        return;
    };

    if tray_win.is_visible().unwrap_or(false) {
        let _ = tray_win.hide();
        return;
    }

    // If the popover just auto-hid because clicking the menu bar icon stole focus,
    // treat this click as closing the popover rather than immediately re-opening it.
    let last_blur = LAST_FOCUS_HIDE_MS.load(Ordering::SeqCst);
    if now_epoch_ms().saturating_sub(last_blur) < FOCUS_HIDE_DEBOUNCE_MS {
        LAST_FOCUS_HIDE_MS.store(0, Ordering::SeqCst);
        return;
    }

    position_popover_near_tray(&tray_win, rect);
    let _ = tray_win.show();
    let _ = tray_win.set_focus();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MonitorBounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// Pure positioning helper for the tray popover window.
///
/// - When the tray icon rect is degenerate (`0,0,0,0`, common on Linux Wayland/AppIndicator),
///   places the popover at the top-right (within `margin`) of the monitor instead of `(0, 0)`.
/// - Otherwise centers horizontally below the icon (or above when the icon sits in the lower half
///   of the monitor, such as bottom panels) and clamps within monitor bounds.
fn compute_popover_position(
    icon_pos: PhysicalPosition<i32>,
    icon_size: PhysicalSize<u32>,
    win_size: PhysicalSize<u32>,
    monitor: Option<MonitorBounds>,
    margin: i32,
) -> PhysicalPosition<i32> {
    let win_w = win_size.width as i32;
    let win_h = win_size.height as i32;
    let is_degenerate =
        icon_size.width == 0 && icon_size.height == 0 && icon_pos.x == 0 && icon_pos.y == 0;

    if is_degenerate {
        return match monitor {
            Some(mon) => {
                let mon_left = mon.x;
                let mon_top = mon.y;
                let mon_right = mon_left + mon.width as i32;
                let mon_bottom = mon_top + mon.height as i32;

                let min_x = mon_left + margin;
                let max_x = (mon_right - win_w - margin).max(min_x);
                let min_y = mon_top + margin;
                let max_y = (mon_bottom - win_h - margin).max(min_y);

                let x = (mon_right - win_w - margin).clamp(min_x, max_x);
                let y = (mon_top + margin).clamp(min_y, max_y);
                PhysicalPosition::new(x, y)
            }
            None => PhysicalPosition::new(margin, margin),
        };
    }

    let mut x = icon_pos.x + (icon_size.width as i32 / 2) - (win_w / 2);
    let mut y = icon_pos.y + icon_size.height as i32 + margin;

    if let Some(mon) = monitor {
        let mon_left = mon.x;
        let mon_top = mon.y;
        let mon_right = mon_left + mon.width as i32;
        let mon_bottom = mon_top + mon.height as i32;

        // On panels positioned at the bottom of the screen, place popover above the icon.
        let mon_mid_y = mon_top + (mon.height as i32 / 2);
        if icon_pos.y > mon_mid_y {
            y = icon_pos.y - win_h - margin;
        }

        let min_x = mon_left + margin;
        let max_x = (mon_right - win_w - margin).max(min_x);
        x = x.clamp(min_x, max_x);

        let min_y = mon_top + margin;
        let max_y = (mon_bottom - win_h - margin).max(min_y);
        y = y.clamp(min_y, max_y);
    }

    PhysicalPosition::new(x, y)
}

/// Position the tray popover centered below (or above on bottom panels) the tray icon,
/// clamped within the containing monitor bounds.
fn position_popover_near_tray(tray_win: &WebviewWindow, rect: Rect) {
    let default_scale = tray_win.scale_factor().unwrap_or(1.0);
    let approx_pos = rect.position.to_physical::<i32>(default_scale);
    let approx_size = rect.size.to_physical::<u32>(default_scale);
    let is_approx_degenerate =
        approx_pos.x == 0 && approx_pos.y == 0 && approx_size.width == 0 && approx_size.height == 0;

    // Find the monitor containing the tray icon (skipping hit-test for degenerate 0,0,0,0 rects
    // common on Wayland/AppIndicator), falling back to current/primary monitor.
    let monitor = if is_approx_degenerate {
        tray_win
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| tray_win.primary_monitor().ok().flatten())
    } else {
        tray_win
            .available_monitors()
            .ok()
            .and_then(|monitors| {
                monitors.into_iter().find(|m| {
                    let m_pos = m.position();
                    let m_size = m.size();
                    approx_pos.x >= m_pos.x
                        && approx_pos.x <= m_pos.x + m_size.width as i32
                        && approx_pos.y >= m_pos.y
                        && approx_pos.y <= m_pos.y + m_size.height as i32
                })
            })
            .or_else(|| tray_win.current_monitor().ok().flatten())
            .or_else(|| tray_win.primary_monitor().ok().flatten())
    };

    let scale = monitor
        .as_ref()
        .map(|m| m.scale_factor())
        .unwrap_or(default_scale);

    let icon_pos = rect.position.to_physical::<i32>(scale);
    let icon_size = rect.size.to_physical::<u32>(scale);

    let win_size = tray_win
        .outer_size()
        .ok()
        .filter(|s| s.width > 0 && s.height > 0)
        .unwrap_or_else(|| {
            LogicalSize::new(POPOVER_FALLBACK_WIDTH, POPOVER_FALLBACK_HEIGHT).to_physical(scale)
        });

    let margin = (POPOVER_MARGIN_LOGICAL * scale).round() as i32;
    let bounds = monitor.as_ref().map(|m| {
        let pos = m.position();
        let size = m.size();
        MonitorBounds {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        }
    });

    let target = compute_popover_position(icon_pos, icon_size, win_size, bounds, margin);
    let _ = tray_win.set_position(Position::Physical(target));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hd_monitor() -> MonitorBounds {
        MonitorBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn positions_below_top_bar_icon_centered() {
        let pos = compute_popover_position(
            PhysicalPosition::new(1000, 0),
            PhysicalSize::new(24, 24),
            PhysicalSize::new(380, 520),
            Some(hd_monitor()),
            8,
        );
        // Center of icon = 1012; popover left = 1012 - 190 = 822; y = 24 + 8 = 32.
        assert_eq!(pos, PhysicalPosition::new(822, 32));
    }

    #[test]
    fn positions_above_bottom_panel_icon() {
        let pos = compute_popover_position(
            PhysicalPosition::new(1500, 1040),
            PhysicalSize::new(28, 36),
            PhysicalSize::new(380, 520),
            Some(hd_monitor()),
            8,
        );
        // Center of icon = 1514; x = 1514 - 190 = 1324; y = 1040 - 520 - 8 = 512.
        assert_eq!(pos, PhysicalPosition::new(1324, 512));
    }

    #[test]
    fn falls_back_to_top_right_for_degenerate_zero_rect() {
        let pos = compute_popover_position(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(0, 0),
            PhysicalSize::new(380, 520),
            Some(hd_monitor()),
            16,
        );
        // Top-right within margin: x = 1920 - 380 - 16 = 1524; y = 0 + 16 = 16.
        assert_eq!(pos, PhysicalPosition::new(1524, 16));

        // Secondary monitor with non-zero origin.
        let secondary = MonitorBounds {
            x: 1920,
            y: 100,
            width: 1280,
            height: 720,
        };
        let pos_secondary = compute_popover_position(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(0, 0),
            PhysicalSize::new(380, 520),
            Some(secondary),
            12,
        );
        assert_eq!(pos_secondary, PhysicalPosition::new(2808, 112));
    }

    #[test]
    fn falls_back_safely_for_degenerate_zero_rect_without_monitor() {
        let pos = compute_popover_position(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(0, 0),
            PhysicalSize::new(380, 520),
            None,
            8,
        );
        assert_eq!(pos, PhysicalPosition::new(8, 8));
    }

    #[test]
    fn clamps_popover_to_monitor_bounds() {
        // Right edge overflow on top bar.
        let right = compute_popover_position(
            PhysicalPosition::new(1900, 0),
            PhysicalSize::new(24, 24),
            PhysicalSize::new(380, 520),
            Some(hd_monitor()),
            8,
        );
        assert_eq!(right, PhysicalPosition::new(1532, 32));

        // Left edge overflow on top bar.
        let left = compute_popover_position(
            PhysicalPosition::new(4, 0),
            PhysicalSize::new(24, 24),
            PhysicalSize::new(380, 520),
            Some(hd_monitor()),
            8,
        );
        assert_eq!(left, PhysicalPosition::new(8, 32));

        // Tiny monitor smaller than popover clamps to (mon_left + margin, mon_top + margin).
        let tiny = MonitorBounds {
            x: 50,
            y: 60,
            width: 300,
            height: 400,
        };
        let clamped_tiny = compute_popover_position(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(0, 0),
            PhysicalSize::new(380, 520),
            Some(tiny),
            8,
        );
        assert_eq!(clamped_tiny, PhysicalPosition::new(58, 68));
    }
}
