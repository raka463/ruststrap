slint::include_modules!();

mod icons;
mod theme;
mod tray;
mod view_model;

use ruststrap::cleaner;
use ruststrap::config::{
    AccentMode, ConfigPreset, FlagValue, Language, ProcessPriority, ThemeMode, UiDensity,
    WindowBounds,
};
use ruststrap::flags::{self, FlagCheckResult};
use ruststrap::font_swap;
use ruststrap::history::SessionHistory;
use ruststrap::i18n::Key;
use ruststrap::launch::{self, PlayerLaunchRequest};
use ruststrap::mods;
use ruststrap::network::{self, DnsPreset};
use ruststrap::optimizer;
use ruststrap::profiles::{self, Profile};
use ruststrap::roblox;
use ruststrap::shortcuts::{self, ShortcutLocation, ShortcutSpec};
use ruststrap::startup;
use ruststrap::watcher;
use slint::winit_030::WinitWindowAccessor;
use slint::{CloseRequestResponse, ComponentHandle, LogicalPosition, LogicalSize, Timer, TimerMode, Weak};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tray::TrayAction;
use tray::{CloseAction, TrayMenuIds};
use view_model::{profile_choices, refresh_ui, selected_profile, AppState, StatusLevel, View};

pub type SharedState = Arc<Mutex<AppState>>;

struct Runtime {
    state: SharedState,
    menu_ids: Arc<Mutex<TrayMenuIds>>,
    tray: Option<tray_icon::TrayIcon>,
    timer: Timer,
    visible: bool,
    quit_started: bool,
}

thread_local! {
    static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

fn with_runtime<T>(f: impl FnOnce(&mut Runtime) -> T) -> Option<T> {
    RUNTIME.with(|slot| slot.borrow_mut().as_mut().map(f))
}

impl Runtime {
    fn rebuild_tray(&mut self, lang: Language) {
        let (tray, ids) = tray::build_tray_icon(lang);
        self.tray = tray;
        if let Ok(mut guard) = self.menu_ids.lock() {
            *guard = ids;
        }
    }

    fn start_status_timer(&self, weak: Weak<AppWindow>, shared: SharedState) {
        let state = shared;
        self.timer.start(TimerMode::Repeated, Duration::from_millis(1000), move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let Ok(mut st) = state.lock() else {
                return;
            };
            if !st.visible || st.quit_started {
                return;
            }
            if st.last_running_check.elapsed() < Duration::from_millis(900) {
                return;
            }
            st.last_running_check = Instant::now();
            let running = optimizer::is_roblox_running();
            let status = watcher::read_status(&st.config_path);
            if running != st.roblox_running || status != st.watcher_status {
                st.roblox_running = running;
                st.watcher_status = status;
                refresh_ui(&ui, &mut st);
            }
        });
    }

    fn show_window(&mut self, ui: &AppWindow) {
        if self.quit_started {
            return;
        }
        self.visible = true;
        {
            if let Ok(mut st) = self.state.lock() {
                st.visible = true;
            }
        }
        let _ = ui.show();
        if let Ok(st) = self.state.lock() {
            restore_window_bounds(ui, st.cfg.window_bounds);
        }
        ui.window().with_winit_window(|window| {
            window.set_minimized(false);
            window.focus_window();
        });
        if let Ok(mut st) = self.state.lock() {
            refresh_ui(ui, &mut st);
        }
        self.start_status_timer(ui.as_weak(), self.state.clone());
    }

    fn hide_to_tray(&mut self, ui: &AppWindow) {
        if self.quit_started {
            return;
        }
        self.visible = false;
        self.timer.stop();
        capture_window_bounds(ui, &self.state);
        let running;
        if let Ok(mut st) = self.state.lock() {
            st.visible = false;
            running = st.roblox_running;
            st.save_config_quiet();
            theme::apply_theme(ui, &st.cfg, false, running);
        }
        let _ = ui.hide();
    }

    fn perform_quit(&mut self, ui: &AppWindow) {
        if self.quit_started {
            return;
        }
        self.quit_started = true;
        self.visible = false;
        self.timer.stop();
        capture_window_bounds(ui, &self.state);
        // Drop the tray icon before exiting so Windows removes it immediately.
        self.tray.take();
        if let Ok(mut st) = self.state.lock() {
            st.visible = false;
            st.quit_started = true;
            st.save_config_quiet();
            theme::apply_theme(ui, &st.cfg, false, false);
        }
        let _ = ui.hide();
        let _ = slint::quit_event_loop();
    }
}

pub fn run_gui(config_path: PathBuf, open_minimized: bool) -> Result<(), slint::PlatformError> {
    let state = Arc::new(Mutex::new(AppState::new(config_path)));
    let ui = AppWindow::new()?;
    let _ = icons::apply_window_icon(&ui);
    let weak = ui.as_weak();

    let (lang, start_hidden, bounds) = {
        let st = state.lock().unwrap();
        (
            st.cfg.language,
            open_minimized && st.cfg.launch_minimized_to_tray && st.cfg.first_run_complete,
            st.cfg.window_bounds,
        )
    };
    let visible = !start_hidden;
    {
        if let Ok(mut st) = state.lock() {
            st.visible = visible;
        }
    }
    restore_window_bounds(&ui, bounds);

    let (tray_icon, ids) = tray::build_tray_icon(lang);
    let menu_ids = Arc::new(Mutex::new(ids));
    tray::install_tray_handlers(weak.clone(), state.clone(), menu_ids.clone());

    let timer = Timer::default();
    RUNTIME.with(|slot| {
        *slot.borrow_mut() = Some(Runtime {
            state: state.clone(),
            menu_ids,
            tray: tray_icon,
            timer,
            visible,
            quit_started: false,
        });
    });

    wire_callbacks(&ui, weak.clone(), state.clone());
    register_close_requested(&ui, weak.clone());

    if visible {
        let _ = ui.show();
        restore_window_bounds(&ui, bounds);
        if let Ok(mut st) = state.lock() {
            refresh_ui(&ui, &mut st);
        }
        with_runtime(|rt| rt.start_status_timer(weak.clone(), state.clone()));
    } else if let Ok(mut st) = state.lock() {
        st.visible = false;
        refresh_ui(&ui, &mut st);
    }

    let result = slint::run_event_loop_until_quit();
    RUNTIME.with(|slot| {
        if let Some(mut runtime) = slot.borrow_mut().take() {
            runtime.timer.stop();
            runtime.tray.take();
        }
    });
    drop(ui);
    result
}

fn register_close_requested(ui: &AppWindow, weak: Weak<AppWindow>) {
    ui.window().on_close_requested(move || {
        let Some(ui) = weak.upgrade() else {
            return CloseRequestResponse::HideWindow;
        };
        handle_close_requested(&ui);
        CloseRequestResponse::HideWindow
    });
}

fn handle_close_requested(ui: &AppWindow) {
    let (close_to_tray, quit_started) = with_runtime(|rt| {
        let close_to_tray = rt
            .state
            .lock()
            .map(|st| st.cfg.close_to_tray && !st.quit_started)
            .unwrap_or(false);
        (close_to_tray, rt.quit_started)
    })
    .unwrap_or((false, true));
    match tray::close_request_action(close_to_tray, quit_started) {
        CloseAction::HideToTray => {
            with_runtime(|rt| rt.hide_to_tray(ui));
        }
        CloseAction::Quit => {
            with_runtime(|rt| rt.perform_quit(ui));
        }
    }
}

fn restore_window_bounds(ui: &AppWindow, bounds: Option<WindowBounds>) {
    let Some(b) = bounds else {
        return;
    };
    if b.width < 860.0 || b.height < 560.0 {
        return;
    }
    ui.window().set_size(LogicalSize::new(b.width, b.height));
    ui.window().set_position(LogicalPosition::new(b.x, b.y));
}

fn capture_window_bounds(ui: &AppWindow, shared: &SharedState) {
    let window = ui.window();
    let scale = window.scale_factor();
    if scale <= 0.0 {
        return;
    }
    let size = window.size();
    let pos = window.position();
    let width = size.width as f32 / scale;
    let height = size.height as f32 / scale;
    if width < 1.0 || height < 1.0 {
        return;
    }
    if let Ok(mut st) = shared.lock() {
        st.cfg.window_bounds = Some(WindowBounds {
            x: pos.x as f32 / scale,
            y: pos.y as f32 / scale,
            width,
            height,
        });
    }
}

pub(crate) fn handle_tray_action(ui: &AppWindow, action: TrayAction) {
    match action {
        TrayAction::Open => {
            with_runtime(|rt| rt.show_window(ui));
        }
        TrayAction::Play => {
            let shared = with_runtime(|rt| rt.state.clone());
            if let Some(shared) = shared {
                launch_player(ui, &shared, false);
            }
        }
        TrayAction::Quit => {
            with_runtime(|rt| rt.perform_quit(ui));
        }
        TrayAction::None => {}
    }
}

fn wire_callbacks(ui: &AppWindow, weak: Weak<AppWindow>, shared: SharedState) {
    let w = weak.clone();
    let s = shared.clone();
    ui.on_ui_event(move |kind, id, value| {
        let Some(ui) = w.upgrade() else {
            return;
        };
        handle_ui_event(&ui, &s, &kind, &id, &value);
    });

    let w = weak.clone();
    let s = shared.clone();
    ui.on_launch_requested(move |dry_run| {
        let Some(ui) = w.upgrade() else {
            return;
        };
        launch_player(&ui, &s, dry_run);
    });

    let w = weak;
    let s = shared;
    ui.on_filter_edited(move |text| {
        let Some(ui) = w.upgrade() else {
            return;
        };
        let Ok(mut st) = s.lock() else {
            return;
        };
        st.history_filter = text.to_string();
        view_model::refresh_history_rows_only(&ui, &mut st);
    });
}

fn launch_player(ui: &AppWindow, shared: &SharedState, dry_run: bool) {
    let Ok(mut st) = shared.lock() else {
        return;
    };
    let Some(install) = st.install.clone() else {
        st.set_status("no RobloxPlayerBeta.exe found", StatusLevel::Err);
        refresh_ui(ui, &mut st);
        return;
    };
    let report = launch::run_player(PlayerLaunchRequest {
        cfg: &st.cfg,
        config_path: &st.config_path,
        allowlist: &st.allowlist,
        install: &install,
        hardware: &st.hw,
        args: &[],
        dry_run,
    });
    match report {
        Ok(report) => {
            st.launch_log = report.lines;
            if let Some(pid) = report.pid {
                st.ledger_count = cleaner::StateLedger::load_count(&st.config_path);
                st.roblox_running = optimizer::is_roblox_running();
                st.set_status(format!("launched pid {pid}"), StatusLevel::Ok);
            } else if dry_run {
                st.set_status("dry run complete", StatusLevel::Ok);
            }
        }
        Err(e) => st.set_status(e, StatusLevel::Err),
    }
    refresh_ui(ui, &mut st);
}

fn split_action_id(id: &str) -> Option<(&str, &str)> {
    id.split_once('|')
}

fn handle_ui_event(ui: &AppWindow, shared: &SharedState, kind: &str, id: &str, value: &str) {
    match kind {
        "nav" => {
            if let Ok(mut st) = shared.lock() {
                if let Some(view) = View::from_id(id) {
                    st.current_view = view;
                    if view == View::Network {
                        st.history = SessionHistory::load(&st.config_path);
                        st.refresh_history_filter();
                    } else if view == View::Storage {
                        st.xml_vault = cleaner::inspect_xml_vault().ok();
                        st.clean_targets = cleaner::scan_clean_targets(st.cfg.cleaner.min_age_days);
                        st.ledger_count = cleaner::StateLedger::load_count(&st.config_path);
                    }
                }
                refresh_ui(ui, &mut st);
            }
        }
        "launch" => {
            if let Ok(mut st) = shared.lock() {
                st.launch_log = vec![format!(
                    "[launch] target: {}",
                    st.install
                        .as_ref()
                        .map(|i| i.exe_path.display().to_string())
                        .unwrap_or_else(|| "Roblox not found".into())
                )];
                refresh_ui(ui, &mut st);
            }
        }
        "flag" => handle_flag_event(ui, shared, id, value),
        "history" => handle_history_event(ui, shared, id, value),
        "onboarding" => handle_onboarding_event(ui, shared, id),
        "onboarding-row" | "row" | "perf-row" | "network-row" | "storage-row" | "settings-row" => {
            handle_row_event(ui, shared, kind, id, value);
        }
        _ => {}
    }
}

fn handle_onboarding_event(ui: &AppWindow, shared: &SharedState, action: &str) {
    let Ok(mut st) = shared.lock() else {
        return;
    };
    match action {
        "back" => st.onboarding_step = st.onboarding_step.saturating_sub(1),
        "next" => st.onboarding_step = (st.onboarding_step + 1).min(2),
        "finish" => {
            if st.onboarding_register_uri && !st.uri_registered {
                match roblox::register_protocol_handler() {
                    Ok(_) => st.uri_registered = true,
                    Err(e) => st.set_status(e, StatusLevel::Err),
                }
            }
            st.cfg.first_run_complete = true;
            st.current_view = View::Home;
            st.save_config();
        }
        _ => {}
    }
    refresh_ui(ui, &mut st);
}

fn handle_history_event(ui: &AppWindow, shared: &SharedState, id: &str, action: &str) {
    let place_id = {
        let Ok(st) = shared.lock() else {
            return;
        };
        if let Some(pid) = id.strip_prefix("place:") {
            pid.parse::<u64>().ok()
        } else if let Some(idx) = id.strip_prefix("idx:") {
            idx.parse::<usize>()
                .ok()
                .and_then(|i| st.displayed_history.get(i))
                .and_then(|e| e.place_id)
        } else {
            None
        }
    };
    let Some(place_id) = place_id else {
        return;
    };
    match action {
        "copy" => {
            view_model::clipboard_text(&SessionHistory::rejoin_url(place_id));
            if let Ok(mut st) = shared.lock() {
                st.set_status_key(Key::NetLinkCopied, StatusLevel::Ok);
                refresh_ui(ui, &mut st);
            }
        }
        "rejoin" => {
            let args = [SessionHistory::rejoin_url(place_id)];
            {
                let Ok(mut st) = shared.lock() else {
                    return;
                };
                let Some(install) = st.install.clone() else {
                    st.set_status("no RobloxPlayerBeta.exe found", StatusLevel::Err);
                    refresh_ui(ui, &mut st);
                    return;
                };
                let report = launch::run_player(PlayerLaunchRequest {
                    cfg: &st.cfg,
                    config_path: &st.config_path,
                    allowlist: &st.allowlist,
                    install: &install,
                    hardware: &st.hw,
                    args: &args,
                    dry_run: false,
                });
                match report {
                    Ok(report) => {
                        st.launch_log = report.lines;
                        if let Some(pid) = report.pid {
                            st.ledger_count = cleaner::StateLedger::load_count(&st.config_path);
                            st.roblox_running = optimizer::is_roblox_running();
                            st.set_status(format!("launched pid {pid}"), StatusLevel::Ok);
                        }
                    }
                    Err(e) => st.set_status(e, StatusLevel::Err),
                }
                refresh_ui(ui, &mut st);
            }
        }
        _ => {}
    }
}

fn handle_flag_event(ui: &AppWindow, shared: &SharedState, id: &str, value: &str) {
    let Some((action, key)) = split_action_id(id) else {
        return;
    };
    let Ok(mut st) = shared.lock() else {
        return;
    };
    let before_flags = st.cfg.flags.clone();
    match action {
        "toggle" => {
            if st.cfg.flags.remove(key).is_some() {
                st.flag_drafts.remove(key);
            } else {
                let default = if key.starts_with("DFFlag") || key.starts_with("FFlag") {
                    FlagValue::Bool(true)
                } else if key == "FIntGrassMovementReducedMotionFactor" {
                    FlagValue::Int(0)
                } else {
                    FlagValue::Int(250)
                };
                st.cfg.flags.insert(key.to_string(), default);
            }
            record_flag_history(&mut st, &before_flags, "toggle flag");
            st.save_config();
            refresh_ui(ui, &mut st);
        }
        "text" => {
            st.flag_drafts.insert(key.to_string(), value.to_string());
        }
        "apply-text" => {
            let raw = if value.is_empty() {
                st.flag_drafts.get(key).cloned().unwrap_or_default()
            } else {
                value.to_string()
            };
            match flags::check_flag_raw(key, &raw, &st.allowlist) {
                FlagCheckResult::Allowed { .. } => {
                    let parsed = if key.starts_with("DFFlag") || key.starts_with("FFlag") {
                        FlagValue::Bool(raw.eq_ignore_ascii_case("true"))
                    } else if let Ok(n) = raw.parse::<i64>() {
                        FlagValue::Int(n)
                    } else {
                        FlagValue::String(raw.clone())
                    };
                    st.cfg.flags.insert(key.to_string(), parsed);
                    st.flag_drafts.remove(key);
                    record_flag_history(&mut st, &before_flags, "set flag value");
                    st.save_config();
                }
                FlagCheckResult::Blocked { reason } | FlagCheckResult::Invalid { reason } => {
                    st.set_status(reason, StatusLevel::Err);
                }
            }
            refresh_ui(ui, &mut st);
        }
        _ => {}
    }
}

fn handle_row_event(ui: &AppWindow, shared: &SharedState, _context: &str, id: &str, value: &str) {
    let Some((verb, id)) = split_action_id(id) else {
        return;
    };

    // Worker-backed actions must not hold the state lock while the worker runs.
    match id {
        "run_ping" => {
            start_network_probe(ui, shared, ui.as_weak());
            return;
        }
        "flush_dns" => {
            start_net_action(ui, shared, ui.as_weak(), "flushing dns", network::flush_dns);
            return;
        }
        "restore_tcp_autotuning" => {
            start_net_action(
                ui,
                shared,
                ui.as_weak(),
                "restoring tcp auto-tuning",
                network::restore_tcp_autotuning,
            );
            return;
        }
        "dns_cloudflare" | "dns_google" => {
            let (adapter, backup, preset, label) = {
                let Ok(st) = shared.lock() else {
                    return;
                };
                let Some(adapter) = st.net_diag.as_ref().and_then(|d| d.adapter.as_ref()).map(|a| a.name.clone()) else {
                    return;
                };
                let preset = if id == "dns_cloudflare" { DnsPreset::Cloudflare } else { DnsPreset::Google };
                let label = if id == "dns_cloudflare" { "setting cloudflare dns" } else { "setting google dns" };
                (adapter, st.backup_path.clone(), preset, label)
            };
            start_net_action(ui, shared, ui.as_weak(), label, move || {
                network::set_dns_preset(&adapter, preset, &backup)
            });
            return;
        }
        "dns_revert" => {
            let (adapter, backup) = {
                let Ok(st) = shared.lock() else {
                    return;
                };
                let Some(adapter) = st.net_diag.as_ref().and_then(|d| d.adapter.as_ref()).map(|a| a.name.clone()) else {
                    return;
                };
                (adapter, st.backup_path.clone())
            };
            start_net_action(ui, shared, ui.as_weak(), "reverting dns", move || {
                network::revert_dns(&adapter, &backup)
            });
            return;
        }
        "firewall_allow" => {
            let exe = shared.lock().ok().and_then(|st| st.install.as_ref().map(|i| i.exe_path.clone()));
            let Some(exe) = exe else {
                return;
            };
            start_net_action(ui, shared, ui.as_weak(), "adding firewall rule", move || {
                network::add_firewall_allow_rule(&exe)
            });
            return;
        }
        "firewall_remove" => {
            start_net_action(
                ui,
                shared,
                ui.as_weak(),
                "removing firewall rule",
                network::remove_firewall_allow_rule,
            );
            return;
        }
        _ => {}
    }

    let Ok(mut st) = shared.lock() else {
        return;
    };
    let mut changed = false;
    let mut save = false;
    let mut rebuild_tray = false;

    if verb == "click" && id == "preferred_region" {
        st.save_config();
        refresh_ui(ui, &mut st);
        return;
    }

    match verb {
        "text" => {
            match id {
                "preferred_region" => st.cfg.watcher.preferred_region = value.to_string(),
                "flag_import" => st.import_buf = value.to_string(),
                "flag_check_key" => st.test_flag_key = value.to_string(),
                "flag_check_value" => st.test_flag_val = value.to_string(),
                "shortcut_name" => st.shortcut_name = value.to_string(),
                "shortcut_place_id" => st.shortcut_place_id = value.to_string(),
                "profile_name" => st.profile_name = value.to_string(),
                "profile_import" => st.profile_import = value.to_string(),
                _ => {}
            }
            return;
        }
        "apply-text" => {
            match id {
                "shortcut_name" => {
                    st.shortcut_name = value.to_string();
                    refresh_ui(ui, &mut st);
                }
                "shortcut_place_id" => {
                    st.shortcut_place_id = value.to_string();
                    refresh_ui(ui, &mut st);
                }
                "profile_name" => {
                    st.profile_name = value.to_string();
                    refresh_ui(ui, &mut st);
                }
                "profile_import" => {
                    st.profile_import = value.to_string();
                    refresh_ui(ui, &mut st);
                }
                "preferred_region" => {
                    st.cfg.watcher.preferred_region = value.to_string();
                    st.save_config();
                    refresh_ui(ui, &mut st);
                }
                "flag_check_key" => {
                    st.test_flag_key = value.to_string();
                    refresh_ui(ui, &mut st);
                }
                "flag_check_value" => {
                    st.test_flag_val = value.to_string();
                    refresh_ui(ui, &mut st);
                }
                _ => {}
            }
            return;
        }
        _ => {}
    }

    match verb {
        "toggle" => match id {
            "high_performance_gpu" => {
                st.cfg.optimizer.high_performance_gpu = !st.cfg.optimizer.high_performance_gpu;
                changed = true;
                save = true;
            }
            "disable_fso" => {
                if !st.cfg.watcher.server_region_toast {
                    st.cfg.optimizer.disable_fullscreen_optimizations =
                        !st.cfg.optimizer.disable_fullscreen_optimizations;
                    changed = true;
                    save = true;
                }
            }
            "intel_pcore_affinity" => {
                st.cfg.optimizer.intel_pcore_affinity = !st.cfg.optimizer.intel_pcore_affinity;
                changed = true;
                save = true;
            }
            "fps_cap_enabled" => {
                st.fps_cap_enabled = !st.fps_cap_enabled;
                if st.fps_cap_enabled {
                    st.cfg.optimizer.fps_cap = Some(st.fps_cap_value);
                } else {
                    st.cfg.optimizer.fps_cap = None;
                }
                changed = true;
                save = true;
            }
            "dpi_override" => {
                let on = matches!(st.cfg.flags.get("DFFlagDisableDPIScale"), Some(FlagValue::Bool(true)));
                if on {
                    st.cfg.flags.remove("DFFlagDisableDPIScale");
                } else {
                    st.cfg.flags.insert("DFFlagDisableDPIScale".into(), FlagValue::Bool(true));
                }
                changed = true;
                save = true;
            }
            "onboarding_register_uri" => st.onboarding_register_uri = !st.onboarding_register_uri,
            "server_region_toast" => {
                let was_on = st.cfg.watcher.server_region_toast;
                st.cfg.watcher.server_region_toast = !was_on;
                if !was_on && st.cfg.watcher.server_region_toast {
                    st.cfg.enforce_borderless_guard();
                    if let Some(inst) = &st.install {
                        let _ = optimizer::strip_fullscreen_optimization_override(&inst.exe_path);
                    }
                }
                changed = true;
                save = true;
            }
            "silent_toast" => {
                st.cfg.watcher.silent_toast = !st.cfg.watcher.silent_toast;
                changed = true;
                save = true;
            }
            "ipinfo_fallback" => {
                st.cfg.watcher.ipinfo_fallback = !st.cfg.watcher.ipinfo_fallback;
                changed = true;
                save = true;
            }
            "mods_enabled" => {
                st.cfg.mods.enabled = !st.cfg.mods.enabled;
                changed = true;
                save = true;
            }
            "crisp_borders" => {
                st.cfg.crisp_borders = !st.cfg.crisp_borders;
                changed = true;
                save = true;
            }
            "reduce_animations" => {
                st.cfg.reduce_animations = !st.cfg.reduce_animations;
                changed = true;
                save = true;
            }
            "close_to_tray" => {
                st.cfg.close_to_tray = !st.cfg.close_to_tray;
                changed = true;
                save = true;
            }
            "launch_minimized" => {
                st.cfg.launch_minimized_to_tray = !st.cfg.launch_minimized_to_tray;
                changed = true;
                save = true;
            }
            "start_with_windows" => {
                let target = !st.startup_enabled;
                match startup::set_enabled(target) {
                    Ok(()) => {
                        st.startup_enabled = startup::is_enabled().unwrap_or(target);
                        let enabled = st.startup_enabled;
                        st.set_status(
                            if enabled {
                                "Start with Windows enabled"
                            } else {
                                "Start with Windows disabled"
                            },
                            StatusLevel::Ok,
                        );
                    }
                    Err(e) => st.set_status(e, StatusLevel::Err),
                }
                changed = true;
            }
            "shortcut_start_menu" => {
                st.shortcut_start_menu = !st.shortcut_start_menu;
                changed = true;
            }
            "font_swap" => {
                st.cfg.font_swap.enabled = !st.cfg.font_swap.enabled;
                if st.cfg.font_swap.enabled && st.cfg.font_swap.pack.is_none() {
                    let dir = st
                        .config_path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(|d| d.join("fonts"))
                        .unwrap_or_else(|| PathBuf::from("fonts"));
                    if let Ok(packs) = font_swap::list_font_packs(&dir) {
                        st.cfg.font_swap.pack = packs.first().map(|p| p.id.clone());
                    }
                }
                changed = true;
                save = true;
            }
            "xml_fullscreen" => {
                let current = st.xml_draft.fullscreen.unwrap_or(true);
                st.xml_draft.fullscreen = Some(!current);
                changed = true;
            }
            _ => {
                if let Some(mod_id) = id.strip_prefix("mod_toggle:") {
                    if !st.cfg.mods.disabled.remove(mod_id) {
                        st.cfg.mods.disabled.insert(mod_id.to_string());
                    }
                    changed = true;
                    save = true;
                }
            }
        },
        "click" | "inc" | "dec" => {
            match id {
                "theme" => {
                    let next = match st.cfg.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Amoled,
                        ThemeMode::Amoled => ThemeMode::Dark,
                    };
                    st.cfg.theme = next;
                    changed = true;
                    save = true;
                }
                "accent" => {
                    let all = AccentMode::ALL;
                    let idx = all.iter().position(|a| *a == st.cfg.accent).unwrap_or(0);
                    st.cfg.accent = all[(idx + 1) % all.len()];
                    changed = true;
                    save = true;
                }
                "ui_density" => {
                    let all = UiDensity::ALL;
                    let idx = all.iter().position(|a| *a == st.cfg.ui_density).unwrap_or(0);
                    st.cfg.ui_density = all[(idx + 1) % all.len()];
                    changed = true;
                    save = true;
                }
                "language" => {
                    let all = Language::ALL;
                    let idx = all.iter().position(|a| *a == st.cfg.language).unwrap_or(0);
                    st.cfg.language = all[(idx + 1) % all.len()];
                    changed = true;
                    save = true;
                    rebuild_tray = true;
                }
                "cpu_profile" => {
                    let all = ruststrap::config::CpuProfile::ALL;
                    let idx = all.iter().position(|a| *a == st.cfg.optimizer.cpu_profile).unwrap_or(0);
                    st.cfg.optimizer.cpu_profile = all[(idx + 1) % all.len()];
                    changed = true;
                    save = true;
                }
                "gpu_profile" => {
                    let all = ruststrap::config::GpuProfile::ALL;
                    let idx = all.iter().position(|a| *a == st.cfg.optimizer.gpu_profile).unwrap_or(0);
                    st.cfg.optimizer.gpu_profile = all[(idx + 1) % all.len()];
                    changed = true;
                    save = true;
                }
                "process_priority" => {
                    let all = ProcessPriority::ALL;
                    let idx = all.iter().position(|a| *a == st.cfg.optimizer.process_priority).unwrap_or(0);
                    st.cfg.optimizer.process_priority = all[(idx + 1) % all.len()];
                    changed = true;
                    save = true;
                }
                "power_plan" => {
                    let all = ruststrap::config::PowerPlanMode::ALL;
                    let idx = all.iter().position(|a| *a == st.cfg.optimizer.power_plan).unwrap_or(0);
                    st.cfg.optimizer.power_plan = all[(idx + 1) % all.len()];
                    changed = true;
                    save = true;
                }
                "font_pack" => {
                    let dir = st
                        .config_path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(|d| d.join("fonts"))
                        .unwrap_or_else(|| PathBuf::from("fonts"));
                    if let Ok(packs) = font_swap::list_font_packs(&dir) {
                        if !packs.is_empty() {
                            let current = st.cfg.font_swap.pack.clone().unwrap_or_default();
                            let idx = packs
                                .iter()
                                .position(|p| p.id == current)
                                .map(|i| (i + 1) % packs.len())
                                .unwrap_or(0);
                            st.cfg.font_swap.pack = Some(packs[idx].id.clone());
                            changed = true;
                            save = true;
                        }
                    }
                }
                "font_revert" => {
                    if let Some(inst) = st.install.clone() {
                        let base_dir = st
                            .config_path
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .map(|p| p.to_path_buf())
                            .unwrap_or_else(|| PathBuf::from("."));
                        match font_swap::revert_font_pack(&inst.version_dir, &base_dir.join("font_backup"), false) {
                            Ok(rep) => st.set_status(format!("font pack reverted: {} file(s)", rep.reverted), StatusLevel::Ok),
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    } else {
                        st.set_status("no RobloxPlayerBeta.exe found", StatusLevel::Err);
                    }
                    changed = true;
                }
                "fps_value" => {
                    let delta: i64 = if verb == "inc" { 30 } else { -30 };
                    let next = (i64::from(st.fps_cap_value) + delta).clamp(30, 1000) as u32;
                    st.fps_cap_value = next;
                    if st.fps_cap_enabled {
                        st.cfg.optimizer.fps_cap = Some(next);
                        save = true;
                    }
                    changed = true;
                }
                "min_age_days" => {
                    let delta: i64 = if verb == "inc" { 1 } else { -1 };
                    let next = (i64::from(st.cfg.cleaner.min_age_days) + delta).clamp(0, 365) as u32;
                    st.cfg.cleaner.min_age_days = next;
                    st.clean_targets = cleaner::scan_clean_targets(next);
                    changed = true;
                    save = true;
                }
                "vault_volume" => {
                    let delta: f32 = if verb == "inc" { 0.05 } else { -0.05 };
                    let next = (st.xml_draft.master_volume.unwrap_or(st.master_volume) + delta).clamp(0.0, 1.0);
                    st.master_volume = next;
                    st.xml_draft.master_volume = Some(next);
                    changed = true;
                }
                "xml_framerate_cap" => {
                    let delta: i64 = if verb == "inc" { 10 } else { -10 };
                    let current = st.xml_draft.framerate_cap.unwrap_or(120) as i64;
                    st.xml_draft.framerate_cap = Some((current + delta).clamp(30, 999) as u32);
                    changed = true;
                }
                "xml_graphics_quality" => {
                    let delta: i64 = if verb == "inc" { 1 } else { -1 };
                    let current = st.xml_draft.graphics_quality_level.unwrap_or(10) as i64;
                    st.xml_draft.graphics_quality_level = Some((current + delta).clamp(0, 21) as u32);
                    changed = true;
                }
                "ui_scale" => {
                    let delta: f32 = if verb == "inc" { 0.05 } else { -0.05 };
                    st.cfg.ui_scale = (st.cfg.clamped_ui_scale() + delta).clamp(0.9, 1.25);
                    changed = true;
                    save = true;
                }
                "preset_balanced" => apply_preset(&mut st, ConfigPreset::Balanced, &mut changed, &mut save),
                "preset_competitive" => apply_preset(&mut st, ConfigPreset::Competitive, &mut changed, &mut save),
                "preset_laptop" => apply_preset(&mut st, ConfigPreset::LaptopBattery, &mut changed, &mut save),
                "preset_default" => apply_preset(&mut st, ConfigPreset::Default, &mut changed, &mut save),
                "profile_select" => {
                    let choices = profile_choices(&st);
                    if !choices.is_empty() {
                        let idx = choices
                            .iter()
                            .position(|p| p.name.eq_ignore_ascii_case(st.profile_selected.trim()))
                            .map(|i| (i + 1) % choices.len())
                            .unwrap_or(0);
                        st.profile_selected = choices[idx].name.clone();
                    }
                    changed = true;
                }
                "profile_apply" => {
                    let choices = profile_choices(&st);
                    if let Some(profile) = selected_profile(&st, &choices).cloned() {
                        let before = st.cfg.flags.clone();
                        st.cfg.apply_profile(&profile);
                        record_flag_history(&mut st, &before, "apply profile");
                        st.profile_selected = profile.name.clone();
                        st.fps_cap_enabled = st.cfg.optimizer.fps_cap.is_some();
                        if let Some(cap) = st.cfg.optimizer.fps_cap {
                            st.fps_cap_value = cap;
                        }
                        st.set_status(format!("applied profile {}", profile.name), StatusLevel::Ok);
                    }
                    changed = true;
                    save = true;
                }
                "profile_clone" => {
                    let choices = profile_choices(&st);
                    if let Some(profile) = selected_profile(&st, &choices).cloned() {
                        let name = if st.profile_name.trim().is_empty() {
                            format!("{} Copy", profile.name)
                        } else {
                            st.profile_name.trim().to_string()
                        };
                        let mut copy = profile.clone();
                        copy.name = name;
                        match profiles::validate_profile(&copy, &st.allowlist) {
                            Ok(()) => {
                                st.profile_store.upsert(copy);
                                match st.profile_store.save(&st.config_path) {
                                    Ok(()) => {
                                        st.profile_selected = st.profile_store.custom.last().map(|p| p.name.clone()).unwrap_or_default();
                                        st.set_status("profile cloned", StatusLevel::Ok);
                                    }
                                    Err(e) => st.set_status(e, StatusLevel::Err),
                                }
                            }
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    }
                    changed = true;
                }
                "profile_save" => {
                    let name = st.profile_name.trim().to_string();
                    if name.is_empty() {
                        st.set_status("enter a profile name first", StatusLevel::Warn);
                    } else {
                        let profile = Profile {
                            schema_version: profiles::PROFILE_SCHEMA_VERSION,
                            name: name.clone(),
                            flags: st.cfg.flags.clone(),
                            optimizer: st.cfg.optimizer.clone(),
                        };
                        match profiles::validate_profile(&profile, &st.allowlist) {
                            Ok(()) => {
                                st.profile_store.upsert(profile);
                                match st.profile_store.save(&st.config_path) {
                                    Ok(()) => {
                                        st.profile_selected = name;
                                        st.set_status("profile saved", StatusLevel::Ok);
                                    }
                                    Err(e) => st.set_status(e, StatusLevel::Err),
                                }
                            }
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    }
                    changed = true;
                }
                "profile_delete" => {
                    let name = st.profile_selected.clone();
                    if st.profile_store.remove(&name) {
                        match st.profile_store.save(&st.config_path) {
                            Ok(()) => {
                                st.profile_selected.clear();
                                st.set_status("custom profile deleted", StatusLevel::Ok);
                            }
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    } else {
                        st.set_status("built-in profiles cannot be deleted", StatusLevel::Warn);
                    }
                    changed = true;
                }
                "profile_export" => {
                    let choices = profile_choices(&st);
                    if let Some(profile) = selected_profile(&st, &choices).cloned() {
                        match profiles::export_profile_json(&profile, &st.allowlist) {
                            Ok(json) => {
                                view_model::clipboard_text(&json);
                                st.set_status("profile JSON copied", StatusLevel::Ok);
                            }
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    }
                    changed = true;
                }
                "profile_import_apply" => {
                    match profiles::import_profile_json(&st.profile_import, &st.allowlist) {
                        Ok(profile) => {
                            st.profile_store.upsert(profile.clone());
                            match st.profile_store.save(&st.config_path) {
                                Ok(()) => {
                                    st.profile_import.clear();
                                    st.profile_selected = profile.name.clone();
                                    st.set_status(format!("imported profile {}", profile.name), StatusLevel::Ok);
                                }
                                Err(e) => st.set_status(e, StatusLevel::Err),
                            }
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "apply_intel_preset" => {
                    let before = st.cfg.flags.clone();
                    st.cfg.flags = ruststrap::hardware::intel_igpu_flag_preset();
                    record_flag_history(&mut st, &before, "apply Intel iGPU preset");
                    st.set_status("applied Intel iGPU flag preset", StatusLevel::Ok);
                    changed = true;
                    save = true;
                }
                "open_driver_app" => {
                    let eff = st.hw.effective_gpu(st.cfg.optimizer.gpu_profile);
                    match ruststrap::hardware::open_driver_app(eff) {
                        Ok(msg) => st.set_status(msg, StatusLevel::Ok),
                        Err(e) => st.set_status(e, StatusLevel::Warn),
                    }
                    changed = true;
                }
                "apply_fps" => {
                    let path = st.xml_vault.as_ref().map(|v| v.xml_path.clone());
                    if let Some(path) = path {
                        match optimizer::write_fps_cap(&path, st.fps_cap_value, st.roblox_running) {
                            Ok(_) => {
                                st.cfg.optimizer.fps_cap = Some(st.fps_cap_value);
                                st.fps_cap_enabled = true;
                                st.xml_vault = cleaner::inspect_xml_vault().ok();
                                st.set_status_key(Key::PerfFpsSaved, StatusLevel::Ok);
                                changed = true;
                                save = true;
                            }
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    }
                }
                "flag_import" => {
                    if st.import_buf.trim().is_empty() {
                        st.set_status("paste a JSON object of flags first", StatusLevel::Warn);
                    } else {
                        let before = st.cfg.flags.clone();
                        match flags::import_flags_json(&st.import_buf, &st.allowlist) {
                            Ok(parsed) => {
                                let applied = parsed.len();
                                for (k, v) in parsed {
                                    st.cfg.flags.insert(k, v);
                                }
                                st.import_err = None;
                                st.import_buf.clear();
                                record_flag_history(&mut st, &before, "import flags JSON");
                                st.set_status(format!("imported {applied} flag(s)"), StatusLevel::Ok);
                                save = true;
                            }
                            Err(e) => {
                                st.import_err = Some(e.clone());
                                st.set_status(e, StatusLevel::Err);
                            }
                        }
                    }
                    changed = true;
                }
                "flags_rollback" => {
                    let history = flags::load_history(&st.config_path);
                    if let Some(index) = history.snapshots.len().checked_sub(1) {
                        match flags::rollback_flags(&st.config_path, index, &st.allowlist) {
                            Ok(snapshot) => {
                                let before = st.cfg.flags.clone();
                                st.cfg.flags = snapshot;
                                record_flag_history(&mut st, &before, "rollback flags");
                                st.set_status("flags rolled back", StatusLevel::Ok);
                                save = true;
                            }
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    }
                    changed = true;
                }
                "flags_export" => {
                    match flags::export_flags_json(&st.cfg.flags, &st.allowlist) {
                        Ok(json) => {
                            view_model::clipboard_text(&json);
                            st.set_status("flags JSON copied", StatusLevel::Ok);
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "flag_check_key" | "flag_check_value" => {
                    changed = true;
                }
                "shortcut_name" | "shortcut_place_id" => {
                    changed = true;
                }
                "shortcuts" => {
                    let name = st.shortcut_name.clone();
                    let place_id = if st.shortcut_place_id.trim().is_empty() {
                        None
                    } else {
                        match st.shortcut_place_id.trim().parse::<u64>() {
                            Ok(id) if id > 0 => Some(id),
                            _ => {
                                st.set_status("place ID must be a positive integer", StatusLevel::Err);
                                refresh_ui(ui, &mut st);
                                return;
                            }
                        }
                    };
                    let location = if st.shortcut_start_menu {
                        ShortcutLocation::StartMenu
                    } else {
                        ShortcutLocation::Desktop
                    };
                    let spec = ShortcutSpec { name, location, place_id };
                    let manifest = match st.config_path.parent() {
                        Some(dir) if !dir.as_os_str().is_empty() => dir.join("shortcuts.json"),
                        _ => PathBuf::from("shortcuts.json"),
                    };
                    match std::env::current_exe()
                        .map_err(|e| format!("failed to locate current exe: {e}"))
                        .and_then(|exe| shortcuts::create_shortcut(&spec, &exe, &manifest))
                    {
                        Ok(path) => st.set_status(format!("shortcut created: {}", path.display()), StatusLevel::Ok),
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "shortcuts_remove" => {
                    let manifest = match st.config_path.parent() {
                        Some(dir) if !dir.as_os_str().is_empty() => dir.join("shortcuts.json"),
                        _ => PathBuf::from("shortcuts.json"),
                    };
                    match shortcuts::remove_generated(&manifest) {
                        Ok(n) => st.set_status(format!("removed {n} generated shortcut(s)"), StatusLevel::Ok),
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "flag_verify" => {
                    match flags::verify_flags_from_latest_log(&st.cfg.flags, &st.allowlist) {
                        Ok(rep) => {
                            st.set_status(
                                format!(
                                    "log checked: {} ok, {} rejected",
                                    rep.accepted.len(),
                                    rep.rejected.len()
                                ),
                                if rep.rejected.is_empty() { StatusLevel::Ok } else { StatusLevel::Warn },
                            );
                            st.log_verify = Some(rep);
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "test_toast" => {
                    match watcher::show_test_toast(st.cfg.language, &st.cfg.watcher) {
                        Ok(backend) => {
                            watcher::append_watcher_log(
                                &st.config_path,
                                &format!("test toast dispatched via {backend}"),
                            );
                            watcher::write_status(&st.config_path, "matched", "test server popup dispatched", "", backend);
                            st.set_status(format!("test toast shown ({backend})"), StatusLevel::Ok);
                        }
                        Err(e) => {
                            watcher::append_watcher_log(&st.config_path, &format!("test toast FAILED: {e}"));
                            watcher::write_status(&st.config_path, "error", &e, "", "");
                            st.set_status(e, StatusLevel::Err);
                        }
                    }
                    st.watcher_status = watcher::read_status(&st.config_path);
                    changed = true;
                }
                "reset_safe" => {
                    if st.reset_confirm {
                        st.reset_confirm = false;
                        let lang = st.cfg.language;
                        let theme = st.cfg.theme;
                        let first_run = st.cfg.first_run_complete;
                        st.cfg.apply_preset(ConfigPreset::Default);
                        st.cfg.watcher.server_region_toast = false;
                        st.cfg.watcher.ipinfo_fallback = false;
                        st.cfg.watcher.silent_toast = false;
                        st.cfg.watcher.preferred_region.clear();
                        st.cfg.close_to_tray = true;
                        st.cfg.flags = ruststrap::config::default_flags();
                        st.cfg.language = lang;
                        st.cfg.theme = theme;
                        st.cfg.first_run_complete = first_run;
                        st.cfg.enforce_borderless_guard();
                        st.fps_cap_enabled = st.cfg.optimizer.fps_cap.is_some();
                        st.fps_cap_value = st.cfg.optimizer.fps_cap.unwrap_or(144);
                        st.set_status_key(Key::StoreResetSafeDone, StatusLevel::Ok);
                        changed = true;
                        save = true;
                    } else {
                        st.reset_confirm = true;
                        changed = true;
                    }
                }
                "copy_diag" => {
                    let text = view_model::diagnostics_text(&st);
                    view_model::clipboard_text(&text);
                    st.set_status_key(Key::StoreDiagCopied, StatusLevel::Ok);
                    changed = true;
                }
                "tos_safe_mode" => {
                    let config_path = st.config_path.clone();
                    match cleaner::apply_tos_safe_mode(&mut st.cfg, &config_path) {
                        Ok(notes) => {
                            st.uri_registered = roblox::is_protocol_handler_registered();
                            st.mod_count = mods::count_mod_files(&st.cfg.resolve_mods_dir(&st.config_path));
                            st.ledger_count = cleaner::StateLedger::load_count(&st.config_path);
                            st.set_status(notes.join(" | "), StatusLevel::Ok);
                            changed = true;
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                }
                "kill_roblox" => {
                    match cleaner::kill_lingering_roblox() {
                        Ok(msg) => st.set_status(msg, StatusLevel::Ok),
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "reset_onboarding" => {
                    st.cfg.first_run_complete = false;
                    st.onboarding_step = 0;
                    st.onboarding_register_uri = st.uri_registered;
                    save = true;
                    changed = true;
                }
                "history_clear" => {
                    match SessionHistory::clear(&st.config_path) {
                        Ok(()) => {
                            st.history = SessionHistory::default();
                            st.displayed_history.clear();
                            st.set_status_key(Key::NetHistoryCleared, StatusLevel::Ok);
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "history_refresh" => {
                    st.history = SessionHistory::load(&st.config_path);
                    st.refresh_history_filter();
                    changed = true;
                }
                "rescan_clean" => {
                    st.clean_targets = cleaner::scan_clean_targets(st.cfg.cleaner.min_age_days);
                    changed = true;
                }
                "clean_dry_run" => {
                    let rep = cleaner::run_cleanup(st.cfg.cleaner.min_age_days, true);
                    st.set_status(
                        format!(
                            "dry run: {} file(s), {} dir(s), {} eligible",
                            rep.removed_files,
                            rep.removed_dirs,
                            cleaner::format_bytes(rep.freed_bytes)
                        ),
                        StatusLevel::Neutral,
                    );
                    changed = true;
                }
                "clean_files" => {
                    let rep = cleaner::run_cleanup(st.cfg.cleaner.min_age_days, false);
                    let msg = format!(
                        "cleaned {} file(s), {} dir(s), freed {}",
                        rep.removed_files,
                        rep.removed_dirs,
                        cleaner::format_bytes(rep.freed_bytes)
                    );
                    st.clean_status = Some(msg.clone());
                    st.clean_targets = cleaner::scan_clean_targets(st.cfg.cleaner.min_age_days);
                    cleaner::StateLedger::record(&st.config_path, "clean", &msg);
                    st.ledger_count = cleaner::StateLedger::load_count(&st.config_path);
                    st.set_status(msg, StatusLevel::Ok);
                    changed = true;
                }
                "clean_caches" => {
                    let (rep, log_freed) = cleaner::clean_caches_and_old_logs(
                        st.cfg.cleaner.min_age_days,
                        &st.config_path,
                    );
                    let total_freed = rep.freed_bytes + log_freed;
                    let msg = format!(
                        "cleaned {} file(s), {} dir(s), freed {}",
                        rep.removed_files,
                        rep.removed_dirs,
                        cleaner::format_bytes(total_freed)
                    );
                    st.clean_status = Some(msg.clone());
                    st.clean_targets = cleaner::scan_clean_targets(st.cfg.cleaner.min_age_days);
                    cleaner::StateLedger::record(&st.config_path, "clean_caches", &msg);
                    st.ledger_count = cleaner::StateLedger::load_count(&st.config_path);
                    st.set_status(msg, StatusLevel::Ok);
                    changed = true;
                }
                "open_logs" => {
                    let dir = st
                        .config_path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(|p| p.to_path_buf())
                        .unwrap_or_else(|| PathBuf::from("."));
                    match roblox::open_folder(&dir) {
                        Ok(()) => st.set_status("opened logs folder", StatusLevel::Ok),
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "open_roblox" => {
                    match roblox::roblox_root_dir().and_then(|root| roblox::open_folder(&root)) {
                        Ok(()) => st.set_status("opened Roblox folder", StatusLevel::Ok),
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "xml_apply" => {
                    match cleaner::apply_xml_settings(&st.xml_draft, false) {
                        Ok(changes) => {
                            st.xml_vault = cleaner::inspect_xml_vault().ok();
                            st.xml_draft = cleaner::read_settings_xml().unwrap_or(st.xml_draft.clone());
                            st.set_status(
                                format!("XML updated: {} field(s)", changes.len()),
                                StatusLevel::Ok,
                            );
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "vault_save_volume" => {
                    match cleaner::set_master_volume(st.master_volume) {
                        Ok(true) => {
                            st.xml_vault = cleaner::inspect_xml_vault().ok();
                            st.set_status("MasterVolume updated", StatusLevel::Ok);
                        }
                        Ok(false) => st.set_status("MasterVolume unchanged", StatusLevel::Neutral),
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "vault_backup" => {
                    match cleaner::backup_xml_vault() {
                        Ok(_) => {
                            st.xml_vault = cleaner::inspect_xml_vault().ok();
                            st.set_status("XML vault backed up", StatusLevel::Ok);
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "vault_restore" => {
                    match cleaner::restore_xml_vault() {
                        Ok(()) => {
                            st.xml_vault = cleaner::inspect_xml_vault().ok();
                            st.master_volume = st
                                .xml_vault
                                .as_ref()
                                .and_then(|x| x.master_volume)
                                .unwrap_or(st.master_volume);
                            st.xml_draft = cleaner::read_settings_xml().unwrap_or(st.xml_draft.clone());
                            st.set_status("restored XML from .bak", StatusLevel::Ok);
                        }
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "open_mods_folder" => {
                    let mods_dir = st.cfg.resolve_mods_dir(&st.config_path);
                    match roblox::open_folder(&mods_dir) {
                        Ok(()) => st.set_status("opened mods folder", StatusLevel::Ok),
                        Err(e) => st.set_status(e, StatusLevel::Err),
                    }
                    changed = true;
                }
                "sync_mods" => {
                    if let Some(inst) = st.install.clone() {
                        let mods_dir = st.cfg.resolve_mods_dir(&st.config_path);
                        let base_dir = st
                            .config_path
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .map(|p| p.to_path_buf())
                            .unwrap_or_else(|| PathBuf::from("."));
                        match mods::sync_mods(
                            &mods_dir,
                            &st.cfg.mods.disabled,
                            &std::collections::BTreeSet::new(),
                            &inst.version_dir,
                            &base_dir.join("mod_state.json"),
                            &base_dir.join("mod_backups"),
                            false,
                        ) {
                            Ok(rep) if !rep.conflicts.is_empty() => {
                                st.set_status(
                                    format!("{} mod conflict(s): sync blocked", rep.conflicts.len()),
                                    StatusLevel::Err,
                                );
                            }
                            Ok(rep) => {
                                st.mod_count = mods::count_mod_files(&mods_dir);
                                let mut msg = format!(
                                    "mods synced: {} copied, {} current, {} restored, {} removed",
                                    rep.copied, rep.unchanged, rep.restored, rep.removed
                                );
                                for w in &rep.warnings {
                                    msg.push_str(" | ");
                                    msg.push_str(w);
                                }
                                st.set_status(
                                    msg,
                                    if rep.warnings.is_empty() { StatusLevel::Ok } else { StatusLevel::Warn },
                                );
                            }
                            Err(e) => st.set_status(e, StatusLevel::Err),
                        }
                    }
                    changed = true;
                }
                "refresh_mods" => {
                    let mods_dir = st.cfg.resolve_mods_dir(&st.config_path);
                    let count = mods::count_mod_files(&mods_dir);
                    st.mod_count = count;
                    st.set_status(format!("{count} mod file(s)"), StatusLevel::Neutral);
                    changed = true;
                }
                _ => {}
            }
        }
        _ => {}
    }

    if rebuild_tray {
        let lang = st.cfg.language;
        with_runtime(|rt| rt.rebuild_tray(lang));
    }
    if save {
        st.save_config();
    }
    if changed || save {
        refresh_ui(ui, &mut st);
    }
}

fn record_flag_history(st: &mut AppState, before: &BTreeMap<String, FlagValue>, note: &str) {
    if let Ok(history) = flags::record_flag_change(&st.config_path, before, &st.cfg.flags, note) {
        st.flag_history = history;
    }
}

fn apply_preset(
    st: &mut AppState,
    preset: ConfigPreset,
    changed: &mut bool,
    save: &mut bool,
) {
    let before = st.cfg.flags.clone();
    st.cfg.apply_preset(preset);
    st.cfg.active_profile = Some(profiles::builtin_for_preset(preset).name);
    record_flag_history(st, &before, "apply preset");
    st.fps_cap_enabled = st.cfg.optimizer.fps_cap.is_some();
    if let Some(cap) = st.cfg.optimizer.fps_cap {
        st.fps_cap_value = cap;
    }
    *changed = true;
    *save = true;
}

fn start_network_probe(ui: &AppWindow, shared: &SharedState, weak: Weak<AppWindow>) {
    let (exe, backup) = {
        let Ok(mut st) = shared.lock() else {
            return;
        };
        if st.net_busy {
            return;
        }
        st.net_busy = true;
        st.set_status("probing roblox endpoints...", StatusLevel::Neutral);
        refresh_ui(ui, &mut st);
        (
            st.install.as_ref().map(|i| i.exe_path.clone()),
            st.backup_path.clone(),
        )
    };
    let state = shared.clone();
    thread::spawn(move || {
        let diag = network::run_diagnostics(exe.as_deref(), &backup);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Ok(mut st) = state.lock() {
                st.net_diag = Some(diag);
                st.net_busy = false;
                st.set_status("network probe complete", StatusLevel::Ok);
                refresh_ui(&ui, &mut st);
            }
        });
    });
}

fn start_net_action<F>(ui: &AppWindow, shared: &SharedState, weak: Weak<AppWindow>, label: &str, f: F)
where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    {
        let Ok(mut st) = shared.lock() else {
            return;
        };
        if st.action_busy {
            return;
        }
        st.action_busy = true;
        st.set_status(format!("{label}..."), StatusLevel::Neutral);
        refresh_ui(ui, &mut st);
    }
    let state = shared.clone();
    thread::spawn(move || {
        let result = f();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Ok(mut st) = state.lock() {
                st.action_busy = false;
                match result {
                    Ok(msg) => st.set_status(msg, StatusLevel::Ok),
                    Err(e) => st.set_status(e, StatusLevel::Err),
                }
                refresh_ui(&ui, &mut st);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_action_id_rejects_missing_pipe() {
        assert_eq!(split_action_id("toggle|theme"), Some(("toggle", "theme")));
        assert_eq!(split_action_id("unknown"), None);
    }

    #[test]
    fn unknown_view_ids_are_rejected() {
        assert!(View::from_id("nope").is_none());
        assert_eq!(View::from_id("settings"), Some(View::Settings));
    }
}
