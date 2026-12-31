mod agent_hooks;
#[cfg(test)]
mod regression_tests;
pub mod worktrees;
mod review_git;
pub mod builtin_skills;
pub mod commands;
pub mod mcp_bridge;
mod native_plugin_tools;
pub mod models;
pub mod plugins;
use plugins::{plugin_agent_install, plugin_agent_uninstall, plugin_configure, plugin_invoke, plugin_list};
#[cfg(target_os = "windows")]
mod single_instance;
#[cfg(target_os = "windows")]
pub mod win_frame;
pub mod window_state;

use commands::{
    attachments::{herdr_stage_attachment, herdr_read_attachment, herdr_read_local_image, herdr_save_attachment, herdr_put_attachment},
    herdr::{
        herdr_agent_catalog, herdr_agent_create, herdr_agent_delete, herdr_agent_list,
        herdr_list_agents, herdr_set_agent_enabled, herdr_add_custom_agent, herdr_remove_custom_agent,
        herdr_agent_rename, herdr_agent_send, herdr_agent_slash_commands, herdr_agent_mentions, herdr_create_project, herdr_ensure_temp_chat_dir,
        herdr_agent_history_delete,
        herdr_agent_fork,
        herdr_activity_scan, herdr_continue_agent_session, herdr_get_agent_session, herdr_get_chat_transcript, herdr_get_conversation,
        herdr_get_transcript, herdr_interrupt, herdr_kill, herdr_list_agent_sessions, herdr_list_terminals,
        herdr_message_pages,
        herdr_open_agent_native, herdr_open_native, herdr_run_agent, herdr_rpc,
        herdr_send_prompt, herdr_status, herdr_subscribe_stream, herdr_unsubscribe_stream,
        hub_pick_folder,
    },
    approvals::{herdr_approval_resolve, herdr_approvals_pending},
    hub_copy_text, hub_load_config, hub_save_config,
    stella::galaxia::{
        galaxia_confirm_dispersion, galaxia_reject_dispersion, galaxia_set_dispersion_mode,
        hive_message, hive_start,
    },
    stella::{
        stella_add_memory, stella_ask_brain, stella_interrupt_brain, stella_cancel_plan, stella_clear_chat,
        stella_clear_memories, stella_delete_memory, stella_delete_schedule, stella_dispatch_plan, stella_load_state, stella_read_docs,
        stella_run_schedule_now, stella_set_brain, stella_toggle_memory_pin, stella_toggle_schedule,
        stella_update_profile, stella_upsert_schedule, stella_write_doc, galaxia_add_member,
        galaxia_clear_room, galaxia_create_room, galaxia_delete_room, galaxia_post_message,
        galaxia_proactive_ping, galaxia_remove_member, galaxia_set_goal, galaxia_set_member_model,
        galaxia_set_member_reasoning, galaxia_set_project_dir, galaxia_toggle_relay,
        galaxia_update_member,
    },
};
use models::{AppState, HubConfig, WindowStatePayload};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static RESIZE_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WindowEvent,
};
use tokio::sync::RwLock;

fn migrate_legacy_plugin_ids(cfg: &mut HubConfig) {
    const RENAMES: &[(&str, &str)] = &[
        ("rolllog-dreaming", "mirage"),
        ("composer-predictions", "spark"),
        ("intelligent-ui", "iris"),
        ("swarm-hive", "galaxia"),
    ];
    for (old_id, new_id) in RENAMES {
        if cfg.plugins.enabled_plugins.remove(*old_id) {
            cfg.plugins.enabled_plugins.insert((*new_id).to_string());
        }
        if cfg.plugins.disabled_plugins.remove(*old_id) {
            cfg.plugins.disabled_plugins.insert((*new_id).to_string());
        }
    }
}

fn migrate_agent_packages(
    cfg: &mut HubConfig,
    sessions: &[commands::herdr::AgentChatSession],
    stella: &models::StellaState,
) {
    // Previous versions bundled every adapter. Preserve real use and settings,
    // not untouched defaults, and never redownload an existing local bridge.
    let referenced = sessions.iter().map(|s| s.agent.as_str())
        .chain(stella.swarm_rooms.iter().flat_map(|r| r.members.iter().map(|m| m.agent_type.as_str())))
        .chain(stella.schedules.iter().filter(|s| s.kind == "agent").map(|s| s.target.as_str()))
        .chain(stella.missions.iter().flat_map(|m| m.steps.iter()
            .filter(|s| s.kind == "agent").map(|s| s.target.as_str())))
        .chain((stella.brain_terminal_id.is_some() || stella.brain_agent != "antigravity")
            .then_some(stella.brain_agent.as_str()))
        .filter_map(plugins::agents::canonical_key)
        .collect::<std::collections::BTreeSet<_>>();
    for spec in plugins::agents::ALL_SPECS.iter().filter(|s| !s.is_in_process()) {
        let configured = cfg.plugins.agents.get(spec.agent_key)
            .is_some_and(|c| c != &plugins::agents::AgentPluginConfig::default());
        let selected = cfg.plugins.enabled_plugins.contains(spec.plugin_id)
            || cfg.plugins.disabled_plugins.contains(spec.plugin_id)
            || cfg.agent_disabled.iter().any(|d| plugins::agents::canonical_key(d) == Some(spec.agent_key));
        let connected = cfg.custom_agents.iter().any(|a| a.registry_plugin() == Some(spec.plugin_id));
        if configured || selected || referenced.contains(spec.agent_key) || connected {
            cfg.plugins.installed_agent_packages.insert(spec.plugin_id.into(),
                plugins::agents::AgentPackage::managed(spec));
            if cfg.agent_disabled.iter().any(|d| plugins::agents::canonical_key(d) == Some(spec.agent_key)) {
                cfg.plugins.set_agent_plugin_enabled(spec.agent_key, false);
            }
        }
    }
}

fn load_persisted_config(
    path: &PathBuf,
    sessions: &[commands::herdr::AgentChatSession],
    stella: &models::StellaState,
) -> HubConfig {
    if let Ok(content) = std::fs::read_to_string(path) {
        if let Ok(mut cfg) = serde_json::from_str::<HubConfig>(&content) {
            migrate_legacy_plugin_ids(&mut cfg);
            if serde_json::from_str::<serde_json::Value>(&content).ok()
                .is_some_and(|v| v.get("installed_agent_packages").is_none())
            {
                migrate_agent_packages(&mut cfg, sessions, stella);
            }
            return cfg;
        }
    }
    let mut cfg = HubConfig::default();
    migrate_agent_packages(&mut cfg, sessions, stella);
    cfg
}

use std::sync::atomic::AtomicU8;

// 0 = acrylic, 1 = acrylic-light, 2 = acrylic-strong, 3 = mica, 4 = off
static CURRENT_VIBRANCY_MODE: AtomicU8 = AtomicU8::new(0);
// High bit set when initialized: (mode << 1) | dark
static APPLIED_VIBRANCY_STATE: AtomicU8 = AtomicU8::new(0);
static CURRENT_DARK_MODE: AtomicBool = AtomicBool::new(false);
// Matches the embedded default bundle icon (light) until the frontend reports
// the effective icon preference on boot or change.
static CURRENT_ICON_DARK: AtomicBool = AtomicBool::new(false);

const APP_ICON_DARK_PNG: &[u8] = include_bytes!("../icons/icon.png");
const APP_ICON_LIGHT_PNG: &[u8] = include_bytes!("../icons/icon-light.png");

fn apply_app_icon(app: &AppHandle, dark: bool) {
    let bytes = if dark {
        APP_ICON_DARK_PNG
    } else {
        APP_ICON_LIGHT_PNG
    };
    let Ok(icon) = tauri::image::Image::from_bytes(bytes) else {
        return;
    };
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_icon(icon.clone());
    }
    if let Some(tray) = app.tray_by_id("hub-tray") {
        let _ = tray.set_icon(Some(icon));
    }
}

fn parse_vibrancy_mode(mode: &str) -> u8 {
    match mode.trim().to_ascii_lowercase().as_str() {
        "acrylic-light" | "light" => 1,
        "acrylic-strong" | "strong" => 2,
        "mica" => 3,
        "off" | "none" | "solid" => 4,
        _ => 0,
    }
}

fn current_theme_dark(_app: &AppHandle) -> bool {
    CURRENT_DARK_MODE.load(Ordering::Acquire)
}

fn reapply_window_vibrancy(app: &AppHandle) {
    let app_handle = app.clone();
    let dark = current_theme_dark(app);
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("main") {
            let _ = apply_window_theme_vibrancy(&window, dark, true);
        }
    });
}

fn toggle_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let visible = window.is_visible().unwrap_or(false);
        if visible {
            let _ = window.hide();
            let _ = app.emit("hub-window-visibility", false);
        } else {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
            let _ = apply_window_theme_vibrancy(&window, current_theme_dark(app), true);
            let _ = app.emit("hub-window-visibility", true);
        }
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = apply_window_theme_vibrancy(&window, current_theme_dark(app), true);
        let _ = app.emit("hub-window-visibility", true);
    }
}

fn apply_window_theme_vibrancy(window: &tauri::WebviewWindow, dark: bool, force: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        let mode = CURRENT_VIBRANCY_MODE.load(Ordering::Acquire);
        let desired_state = 0x80 | ((mode & 0x0f) << 1) | u8::from(dark);
        let prev_state = APPLIED_VIBRANCY_STATE.load(Ordering::Acquire);
        if !force && prev_state == desired_state {
            return mode != 4;
        }
        let prev_mode = if (prev_state & 0x80) != 0 {
            Some((prev_state >> 1) & 0x0f)
        } else {
            None
        };
        win_frame::set_immersive_dark_mode(window, dark);
        if mode == 4 {
            if prev_mode.is_none_or(|m| m <= 2) {
                let _ = window_vibrancy::clear_acrylic(window);
            }
            if prev_mode.is_none_or(|m| m == 3) {
                let _ = window_vibrancy::clear_mica(window);
            }
            win_frame::set_glass_frame(window, false);
            APPLIED_VIBRANCY_STATE.store(desired_state, Ordering::Release);
            return false;
        }
        win_frame::set_glass_frame(window, true);
        if mode == 3 {
            if prev_mode.is_some_and(|m| m <= 2) {
                let _ = window_vibrancy::clear_acrylic(window);
            }
            if window_vibrancy::apply_mica(window, Some(dark)).is_ok() {
                APPLIED_VIBRANCY_STATE.store(desired_state, Ordering::Release);
                return true;
            }
        }
        let tint = match (mode, dark) {
            (1, true) => Some((14, 18, 26, 178)),
            (1, false) => Some((246, 249, 255, 96)),
            (2, true) => Some((12, 16, 24, 234)),
            (2, false) => Some((246, 249, 255, 208)),
            (_, true) => Some((14, 18, 26, 212)),
            (_, false) => Some((246, 249, 255, 148)),
        };
        if prev_mode == Some(3) {
            let _ = window_vibrancy::clear_mica(window);
        }
        if window_vibrancy::apply_acrylic(window, tint).is_ok() {
            APPLIED_VIBRANCY_STATE.store(desired_state, Ordering::Release);
            return true;
        }
        if window_vibrancy::apply_mica(window, Some(dark)).is_ok() {
            APPLIED_VIBRANCY_STATE.store(desired_state, Ordering::Release);
            return true;
        }
        // Fall back to Acrylic on Windows 10 (where Mica is unavailable) so transparent
        // windows keep a valid backdrop instead of turning black.
        let tint = if dark {
            Some((18, 22, 32, 215))
        } else {
            Some((246, 248, 252, 220))
        };
        let ok = window_vibrancy::apply_acrylic(window, tint).is_ok();
        APPLIED_VIBRANCY_STATE.store(desired_state, Ordering::Release);
        ok
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, dark, force);
        false
    }
}

#[tauri::command]
fn hub_focus_window(app: AppHandle) {
    show_main_window(&app);
}

#[derive(Clone, serde::Serialize)]
struct AppInfoPayload {
    name: &'static str,
    version: &'static str,
    os: &'static str,
    arch: &'static str,
    debug: bool,
}

#[tauri::command]
fn hub_get_app_info() -> AppInfoPayload {
    AppInfoPayload {
        name: "Astrism",
        version: env!("ASTRISM_BUILD_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        debug: cfg!(debug_assertions),
    }
}

#[tauri::command]
fn hub_get_window_state(window: tauri::WebviewWindow) -> WindowStatePayload {
    WindowStatePayload {
        maximized: window.is_maximized().unwrap_or(false),
        focused: window.is_focused().unwrap_or(true),
    }
}

#[tauri::command]
fn hub_set_theme(
    app: AppHandle,
    dark: bool,
    vibrancy: Option<String>,
    icon_dark: Option<bool>,
) {
    CURRENT_DARK_MODE.store(dark, Ordering::Release);
    if let Some(v) = vibrancy {
        CURRENT_VIBRANCY_MODE.store(parse_vibrancy_mode(&v), Ordering::Release);
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = apply_window_theme_vibrancy(&window, dark, false);
    }
    let next_icon_dark = icon_dark.unwrap_or(dark);
    if CURRENT_ICON_DARK.swap(next_icon_dark, Ordering::AcqRel) != next_icon_dark {
        apply_app_icon(&app, next_icon_dark);
    }
}

pub fn run_acp_sidecar() -> Option<bool> {
    commands::herdr::acp_transport::run_sidecar()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "windows")]
    let Some(instance) = single_instance::claim().expect("无法初始化单实例事件") else {
        return;
    };
    let http = plugins::http_client();

    tauri::Builder::default()
        // srcdoc inherits the desktop's script-src 'self'. Give only the
        // sandboxed Boost document its own policy, never the application.
        .register_uri_scheme_protocol("iris-boost", |_, _| {
            tauri::http::Response::builder()
                .header("Content-Type", "text/html; charset=utf-8")
                .header("Content-Security-Policy", "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; base-uri 'none'; form-action 'none'")
                .body(include_bytes!("iris_frame.html").to_vec())
                .unwrap()
        })
        .register_uri_scheme_protocol("astrism-plugin", |app, request| {
            plugins::packages::serve_asset(app.app_handle(), request.uri().path())
        })
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(move |app| {
            commands::agent_engine::set_app_handle(app.handle().clone());
            let config_dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let config_path = config_dir.join("config.json");
            let window_state_path = config_dir.join("window-state.json");
            let stella_state_path = config_dir.join("nexus_state.json");
            let mirage_state_path = plugins::mirage::resolve_mirage_path(&config_path);
            let agent_sessions_path = config_dir.join("agent_sessions.json");
            let herdr_dir = config_dir.join("herdr");
            let subagent_ext_path = herdr_dir.join("herdr-subagent.ts");
            let _ = std::fs::create_dir_all(&herdr_dir);
            let _ = commands::herdr::ensure_subagent_extension(&subagent_ext_path);
            let initial_nexus = commands::stella::load_persisted_stella_state(&stella_state_path);
            let initial_sessions = commands::herdr::load_agent_sessions(&agent_sessions_path);
            let initial_cfg = load_persisted_config(&config_path, &initial_sessions, &initial_nexus);
            commands::transcripts::update_custom_transcript_roots(&initial_cfg);
            let initial_mirage = plugins::mirage::load_persisted_state(
                &mirage_state_path,
                &initial_nexus.memories,
            );
            let saved_win = window_state::load(&window_state_path);
            let initial_max = saved_win.is_some_and(|s| s.maximized);
            let initial_dark = initial_cfg.theme == "dark";
            CURRENT_DARK_MODE.store(initial_dark, Ordering::Release);

            app.manage(agent_hooks::Hooks::new(config_dir.join("agent-hooks.json")));
            app.manage(commands::project_terminal::Terminals::default());
            let mcp = match tauri::async_runtime::block_on(
                mcp_bridge::McpBridge::start_for_app(app.handle().clone()),
            ) {
                Ok(bridge) => Some(bridge),
                Err(err) => {
                    eprintln!("启动本地 MCP Bridge 失败：{err}");
                    None
                }
            };
            let builtin_plugins_cfg = initial_cfg.plugins.clone();
            let menu = plugins::menu(app.handle(), &initial_cfg.plugins)?;
            app.manage(AppState {
                http,
                config: RwLock::new(initial_cfg),
                plugin_events: Default::default(),
                config_path,
                window_state_path,
                last_maximized: AtomicBool::new(initial_max),
                herdr: commands::herdr::HerdClient::default(),
                agent_sessions_path: agent_sessions_path.clone(),
                agent_sessions: RwLock::new(initial_sessions),
                subagent_ext_path: subagent_ext_path.clone(),
                stella_state_path,
                stella_state: RwLock::new(initial_nexus),
                mirage_state_path,
                mirage_state: RwLock::new(initial_mirage),
                mcp,
            });

            if let Some(window) = app.get_webview_window("main") {
                let monitor = window.current_monitor().ok().flatten();
                let _ = window_state::place(&window, monitor.as_ref(), saved_win);
                #[cfg(target_os = "windows")]
                {
                    let _ = win_frame::install(&window, false);
                }
                let vib_ok = apply_window_theme_vibrancy(&window, initial_dark, true);
                #[cfg(target_os = "windows")]
                if !vib_ok {
                    let _ = win_frame::install(&window, true);
                }
                #[cfg(target_os = "windows")]
                {
                    let vib_app = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        for delay_ms in [180u64, 550u64] {
                            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                            reapply_window_vibrancy(&vib_app);
                        }
                    });
                }
            }

            let mut tray_builder = TrayIconBuilder::with_id("hub-tray")
                .menu(&menu)
                .tooltip(concat!("Astrism v", env!("ASTRISM_BUILD_VERSION")))
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "quit" if !commands::project_editor::allow_quit() => show_main_window(app),
                    "quit" => {
                        commands::hypernova::wake::stop_wake_loop();
                        let quit_app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let state = quit_app.state::<AppState>();
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_secs(3),
                                commands::herdr::acp_transport::shutdown_all_relays(&state),
                            )
                            .await;
                            quit_app.state::<commands::project_terminal::Terminals>().shutdown().await;
                            quit_app.exit(0);
                        });
                    }
                    action => plugins::menu_action(app, action),
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            tray_builder.build(app)?;
            #[cfg(target_os = "windows")]
            single_instance::listen(instance, app.handle().clone())?;

            plugins::start(app.handle());
            tauri::async_runtime::spawn(async move {
                builtin_skills::sync_builtin_skills(&builtin_plugins_cfg).await;
            });
            commands::stella::spawn_stella_scheduler_loop(app.handle().clone());
            commands::hypernova::wake::wake_loop(app.handle().clone());
            tauri::async_runtime::spawn(commands::herdr::activity_notify_loop(
                app.handle().clone(),
            ));
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                app_handle
                    .state::<AppState>()
                    .herdr
                    .ensure_events_loop(app_handle.clone())
                    .await;
            });
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(focused) => {
                let maximized = window.is_maximized().unwrap_or(false);
                let _ = window.app_handle().emit(
                    "hub-window-state",
                    WindowStatePayload {
                        maximized,
                        focused: *focused,
                    },
                );
                #[cfg(target_os = "windows")]
                if *focused {
                    if let Some(wv) = window.app_handle().get_webview_window(window.label()) {
                        win_frame::ensure_owner_focus(&wv);
                    }
                }
            }
            WindowEvent::Resized(_) => {
                if !window.is_minimized().unwrap_or(false) {
                    let maximized = window.is_maximized().unwrap_or(false);
                    let focused = window.is_focused().unwrap_or(true);
                    let app = window.app_handle().clone();
                    let label = window.label().to_string();
                    let state = app.state::<AppState>();
                    state.last_maximized.store(maximized, Ordering::Release);
                    let _ = app.emit(
                        "hub-window-state",
                        WindowStatePayload { maximized, focused },
                    );
                    let seq = RESIZE_SAVE_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        if RESIZE_SAVE_SEQ.load(Ordering::Acquire) != seq {
                            return;
                        }
                        if let Some(wv) = app.get_webview_window(&label) {
                            if !wv.is_minimized().unwrap_or(false) {
                                let state = app.state::<AppState>();
                                let is_max = state.last_maximized.load(Ordering::Acquire);
                                if let Ok(saved) = window_state::capture(&wv, is_max) {
                                    let _ = window_state::save(&state.window_state_path, saved);
                                }
                            }
                        }
                    });
                }
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let state = window.app_handle().state::<AppState>();
                let last_max = state.last_maximized.load(Ordering::Acquire);
                if let Some(wv) = window.app_handle().get_webview_window(window.label()) {
                    if let Ok(saved) = window_state::capture(&wv, last_max) {
                        let _ = window_state::save(&state.window_state_path, saved);
                    }
                }
                let _ = window.hide();
                let _ = window.app_handle().emit("hub-window-visibility", false);
            }
            _ => {}
        })
        .invoke_handler({let handler: fn(tauri::ipc::Invoke<tauri::Wry>)->bool = tauri::generate_handler![
            hub_load_config,
            hub_save_config,
            herdr_approvals_pending,
            herdr_approval_resolve,
            hub_copy_text,
            commands::agent_engine::agent_engine_list_traces,
            commands::agent_engine::agent_engine_clear_traces,
            mcp_bridge::hub_mcp_info,
            agent_hooks::hub_agent_hooks,
            worktrees::hub_worktrees,
            worktrees::hub_review,
            hub_focus_window,
            hub_get_window_state,
            hub_get_app_info,
            commands::updater::hub_check_update,
            commands::updater::hub_download_and_install_update,
            commands::updater::hub_open_release_url,
            commands::project_files::project_files_pick,
            commands::project_extensions::project_extension_profile,
            commands::project_extensions::project_extension_data,
            commands::project_files::project_files_list,
            commands::project_files::project_files_preview,
            commands::project_editor::project_files_save,
            commands::project_editor::project_editor_dirty,
            commands::aureole_agent::lsp::project_lsp_discover,
            commands::aureole_agent::lsp::project_lsp_query,
            commands::project_files::project_files_revoke,
            commands::file_preview::local_file_preview,
            commands::file_preview::local_file_chunk,
            commands::file_preview::local_pdf_page,
            commands::file_preview::attachment_document_preview,
            commands::file_preview::local_file_action,
            commands::project_arch::iris_scan_project_arch,
            commands::project_arch::features::iris_feature_catalog,
            hub_set_theme,
            plugins::gateway::model_gateway,
            plugin_list,
            plugin_agent_install,
            plugin_agent_uninstall,
            plugin_configure,
            plugin_invoke,
            plugins::packages::plugin_package_list,
            plugins::packages::plugin_package_install,
            plugins::packages::plugin_package_fetch,
            plugins::packages::plugin_package_remove,
            plugins::packages::plugin_package_set_enabled,
            herdr_agent_list,
            herdr_list_agents,
            herdr_set_agent_enabled,
            commands::herdr::agent_adapter_guide,
            commands::herdr::agent_adapter_candidates,
            commands::herdr::acp_registry_list,
            commands::herdr::acp_registry_install,
            commands::herdr::acp_registry_auth,
            commands::herdr::agent_adapter_pick,
            commands::herdr::agent_adapter_generate,
            herdr_add_custom_agent,
            herdr_remove_custom_agent,
            herdr_agent_create,
            herdr_agent_delete,
            herdr_agent_rename,
            herdr_agent_send,
            commands::hypernova::hypernova_get,
            commands::hypernova::hypernova_configure,
            commands::hypernova::hypernova_approve,
            commands::hypernova::hypernova_cancel,
            commands::hypernova::hypernova_wake,
            commands::hypernova::hypernova_list_groups,
            commands::hypernova::hypernova_upsert_group,
            commands::hypernova::hypernova_delete_group,
            commands::hypernova::hypernova_report,
            commands::aureole_state::aureole_get_state,
            commands::aureole_state::aureole_set_goal,
            commands::aureole_state::aureole_set_mode,
            commands::aureole_state::aureole_add_note,
            commands::side_chat::aureole_side_chat,
            commands::webdev::browser_panel,
            commands::project_terminal::project_terminal_commands,
            commands::project_terminal::project_terminal_open,
            commands::project_terminal::project_terminal_action,
            commands::aureole_agent::user_input::aureole_user_input_pending,
            commands::aureole_agent::user_input::aureole_user_input_resolve,
            herdr_stage_attachment,
            herdr_read_attachment,
            herdr_read_local_image,
            herdr_save_attachment,
            herdr_put_attachment,
            herdr_agent_catalog,
            herdr_agent_slash_commands,
            herdr_agent_mentions,
            herdr_open_agent_native,
            herdr_status,
            herdr_list_terminals,
            herdr_get_conversation,
            herdr_get_transcript,
            herdr_get_agent_session,
            herdr_agent_history_delete,
            herdr_agent_fork,
            herdr_get_chat_transcript,
            mcp_bridge::herdr_list_ui_widgets,
            herdr_continue_agent_session,
            herdr_activity_scan,
            herdr_list_agent_sessions,
            herdr_message_pages,
            herdr_rpc,
            herdr_send_prompt,
            herdr_run_agent,
            commands::run_control::herdr_running_turns,
            commands::run_control::herdr_cancel_turn,
            commands::run_control::herdr_steer_turn,
            herdr_interrupt,
            herdr_kill,
            herdr_subscribe_stream,
            herdr_unsubscribe_stream,
            herdr_open_native,
            herdr_create_project,
            herdr_ensure_temp_chat_dir,
            hub_pick_folder,
            stella_load_state,
            stella_set_brain,
            stella_clear_chat,
            stella_ask_brain, stella_interrupt_brain,
            stella_dispatch_plan,
            stella_cancel_plan,
            stella_add_memory,
            stella_clear_memories,
            stella_delete_memory,
            stella_toggle_memory_pin,
            stella_upsert_schedule,
            stella_delete_schedule,
            stella_toggle_schedule,
            stella_run_schedule_now,
            stella_update_profile,
            stella_read_docs,
            stella_write_doc,
            hive_start,
            hive_message,
            galaxia_set_dispersion_mode,
            galaxia_confirm_dispersion,
            galaxia_reject_dispersion,
            galaxia_create_room,
            galaxia_delete_room,
            galaxia_add_member,
            galaxia_update_member,
            galaxia_remove_member,
            galaxia_set_member_model,
            galaxia_set_member_reasoning,
            galaxia_set_project_dir,
            galaxia_set_goal,
            galaxia_toggle_relay,
            galaxia_clear_room,
            galaxia_post_message,
            galaxia_proactive_ping
        ]; move |invoke: tauri::ipc::Invoke<tauri::Wry>| {
            if invoke.message.webview().label() == "astrism-dev-browser" {invoke.resolver.reject("开发浏览器不能调用应用命令");true}
            else {handler(invoke)}
        }})
        .run(tauri::generate_context!())
        .expect("error while running Astrism");
}

/// Aureole Core is versioned independently from the Astrism desktop package.
pub const AUREOLE_CORE_VERSION: &str = "0.0.1";

/// Run the independent Aureole terminal frontend.
pub fn run_aureole_tui() -> Result<(), String> { commands::aureole_agent::tui::run() }

pub fn run_aureole_worker() -> Result<(), String> { commands::aureole_agent::worker::run() }
