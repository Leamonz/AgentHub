pub mod actions;
pub mod config;
pub mod models;
pub mod providers;
pub mod tray;

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tokio::sync::{Notify, RwLock};

use crate::config::StoredConfig;
use crate::models::{AppSettings, DashboardSnapshot, UpdateSettingsPayload};

pub const EVENT_SNAPSHOT_UPDATED: &str = "snapshot-updated";

/// Shared application state managed by Tauri across IPC commands and background tasks.
pub struct AppState {
    pub config: RwLock<StoredConfig>,
    pub last_snapshot: RwLock<Option<DashboardSnapshot>>,
    pub refresh_notify: Arc<Notify>,
}

impl AppState {
    fn new(initial_config: StoredConfig) -> Self {
        Self {
            config: RwLock::new(initial_config),
            last_snapshot: RwLock::new(None),
            refresh_notify: Arc::new(Notify::new()),
        }
    }
}

/// Collect a fresh dashboard snapshot, update cache & tray badge, and optionally emit
/// `"snapshot-updated"` to all windows.
///
/// When `force_refresh` is `false`, CLI-backed quota providers reuse their 120s TTL cache
/// while local SQLite and process state are still refreshed immediately.
pub async fn collect_and_sync_snapshot(
    app: &AppHandle,
    emit_event: bool,
    force_refresh: bool,
) -> DashboardSnapshot {
    let provider_cfg = {
        let state = app.state::<AppState>();
        let cfg = state.config.read().await;
        cfg.to_provider_config()
    };

    let snapshot = providers::collect_snapshot(&provider_cfg, force_refresh).await;

    {
        let state = app.state::<AppState>();
        let mut cache = state.last_snapshot.write().await;
        *cache = Some(snapshot.clone());
    }

    tray::update_tray_badge(app, snapshot.running_count);

    if emit_event {
        let _ = app.emit(EVENT_SNAPSHOT_UPDATED, &snapshot);
    }

    snapshot
}

/// Spawn an immediate asynchronous force-refresh (bypassing CLI quota TTL cache)
/// and broadcast `"snapshot-updated"` to all windows.
pub fn trigger_refresh(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let _ = collect_and_sync_snapshot(&app, true, true).await;
    });
}

/// Spawn the background Tokio polling loop that refreshes agent snapshots on the configured
/// interval, updates the tray badge, and broadcasts `"snapshot-updated"` to all windows.
fn spawn_background_refresh_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let notify = {
            let state = app.state::<AppState>();
            Arc::clone(&state.refresh_notify)
        };

        // Perform an initial sync shortly after startup so tray badge and windows are warm.
        let _ = collect_and_sync_snapshot(&app, true, false).await;

        loop {
            let interval_secs = {
                let state = app.state::<AppState>();
                let cfg = state.config.read().await;
                cfg.refresh_interval_secs.clamp(
                    config::MIN_REFRESH_INTERVAL_SECS,
                    config::MAX_REFRESH_INTERVAL_SECS,
                )
            };

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(interval_secs)) => {
                    // Periodic poll: fast SQLite/process updates, reuse 120s CLI quota TTL cache.
                    let _ = collect_and_sync_snapshot(&app, true, false).await;
                }
                _ = notify.notified() => {
                    // Settings changed (interval, API key, or paths): force-refresh promptly with new config.
                    let _ = collect_and_sync_snapshot(&app, true, true).await;
                }
            }
        }
    });
}

#[tauri::command]
async fn get_dashboard_snapshot(
    app: AppHandle,
    force_refresh: Option<bool>,
) -> Result<DashboardSnapshot, String> {
    let snapshot = collect_and_sync_snapshot(&app, true, force_refresh.unwrap_or(false)).await;
    Ok(snapshot)
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let cfg = state.config.read().await;
    Ok(cfg.to_app_settings())
}

#[tauri::command]
async fn update_settings(
    state: State<'_, AppState>,
    payload: UpdateSettingsPayload,
) -> Result<AppSettings, String> {
    let mut next = {
        let cfg = state.config.read().await;
        cfg.clone()
    };

    next.apply_update(payload);
    config::save_config(&next)?;

    let app_settings = next.to_app_settings();
    {
        let mut cfg = state.config.write().await;
        *cfg = next;
    }

    // Wake the background loop so updated credentials/paths/interval take effect immediately.
    state.refresh_notify.notify_one();

    Ok(app_settings)
}

#[tauri::command]
fn open_directory(path: String) -> Result<(), String> {
    actions::open_directory(&path)
}

#[tauri::command]
fn open_terminal(path: String) -> Result<(), String> {
    actions::open_terminal(&path)
}

#[tauri::command]
fn open_agent_app(agent_id: String) -> Result<(), String> {
    actions::open_agent_app(&agent_id)
}

#[tauri::command]
fn stop_session(app: AppHandle, pid: u32) -> Result<(), String> {
    actions::stop_session(pid)?;

    // Schedule a quick refresh so stopped session state reflects cleanly across windows.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let _ = collect_and_sync_snapshot(&app, true, false).await;
    });

    Ok(())
}

#[tauri::command]
fn show_main_window(app: AppHandle) -> Result<(), String> {
    tray::show_main_window(&app)
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let initial_config = config::load_config().unwrap_or_else(|err| {
        eprintln!("[agent-hub] failed to load config, falling back to defaults: {err}");
        StoredConfig::default()
    });

    tauri::Builder::default()
        .manage(AppState::new(initial_config))
        .setup(|app| {
            tray::init_tray(app.handle())?;
            spawn_background_refresh_loop(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| match (window.label(), event) {
            ("main", WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
            }
            ("tray", WindowEvent::Focused(false)) => {
                tray::mark_tray_hidden_by_blur();
                let _ = window.hide();
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard_snapshot,
            get_settings,
            update_settings,
            open_directory,
            open_terminal,
            open_agent_app,
            stop_session,
            show_main_window,
            quit_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Agent Hub");
}
