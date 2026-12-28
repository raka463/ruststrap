use crate::cleaner::{self, CleanTarget, StateLedger, XmlVaultStatus};
use crate::config::{
    AccentMode, Config, ConfigPreset, CpuProfile, FlagValue, GpuProfile, Language, PowerPlanMode,
    ProcessPriority, ThemeMode, WindowBounds, clamp_window_bounds, MIN_WINDOW_HEIGHT,
    MIN_WINDOW_WIDTH,
};
use crate::flags::{self, Allowlist, FlagCheckResult, LogVerifyReport};
use crate::hardware::{self, HardwareInfo};
use crate::history::{self, SessionEntry, SessionHistory};
use crate::i18n::{self, Key};
use crate::mods;
use crate::network::{self, DnsPreset, HostProbeResult, NetworkDiagnostics};
use crate::optimizer;
use crate::roblox::{self, RobloxInstallation};
use crate::watcher;
use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Stroke, ThemePreference, Ui,
};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as ph;
use modern_egui::theme::{self, Palette};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const RADIUS: CornerRadius = CornerRadius::same(2);
const WINDOW_TITLE: &str = "ruststrap";
const DEFAULT_TITLE: &str = "ruststrap";
const SPACING_S: f32 = 8.0;
const SPACING_M: f32 = 12.0;
const SPACING_L: f32 = 16.0;

/// Industrial / Swiss Utility palette tokens for Dark and Light themes.
#[derive(Clone, Copy)]
struct UiPalette {
    bg: Color32,
    surface: Color32,
    surface_alt: Color32,
    border: Color32,
    border_strong: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    accent_hover: Color32,
    accent_active: Color32,
    on_accent: Color32,
    ok: Color32,
    err: Color32,
}

impl UiPalette {
    const fn dark() -> Self {
        Self {
            bg: Color32::from_rgb(0x0E, 0x0E, 0x10),
            surface: Color32::from_rgb(0x16, 0x16, 0x1A),
            surface_alt: Color32::from_rgb(0x1D, 0x1D, 0x22),
            border: Color32::from_rgb(0x24, 0x24, 0x29),
            border_strong: Color32::from_rgb(0x3A, 0x3A, 0x44),
            text: Color32::from_rgb(0xE8, 0xE8, 0xEC),
            muted: Color32::from_rgb(0x7A, 0x7A, 0x86),
            accent: Color32::from_rgb(0xD9, 0x9A, 0x26),
            accent_hover: Color32::from_rgb(0xE5, 0xAC, 0x3E),
            accent_active: Color32::from_rgb(0xBC, 0x82, 0x1B),
            on_accent: Color32::from_rgb(0x0E, 0x0E, 0x10),
            ok: Color32::from_rgb(0x4E, 0xA8, 0x72),
            err: Color32::from_rgb(0xC9, 0x52, 0x52),
        }
    }

    const fn light() -> Self {
        Self {
            bg: Color32::from_rgb(0xF4, 0xF4, 0xF2),
            surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            surface_alt: Color32::from_rgb(0xEA, 0xEA, 0xE6),
            border: Color32::from_rgb(0xD4, 0xD4, 0xCE),
            border_strong: Color32::from_rgb(0xB2, 0xB2, 0xAA),
            text: Color32::from_rgb(0x14, 0x14, 0x16),
            muted: Color32::from_rgb(0x66, 0x66, 0x6E),
            accent: Color32::from_rgb(0xB8, 0x7A, 0x14),
            accent_hover: Color32::from_rgb(0xA3, 0x6B, 0x10),
            accent_active: Color32::from_rgb(0x8E, 0x5C, 0x0C),
            on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            ok: Color32::from_rgb(0x23, 0x7A, 0x4B),
            err: Color32::from_rgb(0xB5, 0x38, 0x38),
        }
    }

    fn for_config(mode: ThemeMode, accent: AccentMode, crisp_borders: bool) -> Self {
        let mut pal = match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        };
        let (base, hover, active, on_accent) = match (mode, accent) {
            (ThemeMode::Dark, AccentMode::Cyan) => (Color32::from_rgb(0x35, 0xC6, 0xD3), Color32::from_rgb(0x5B, 0xD5, 0xE0), Color32::from_rgb(0x25, 0x9F, 0xAB), Color32::from_rgb(0x0E, 0x0E, 0x10)),
            (ThemeMode::Dark, AccentMode::Blue) => (Color32::from_rgb(0x5E, 0x9E, 0xF5), Color32::from_rgb(0x7A, 0xB0, 0xFA), Color32::from_rgb(0x3E, 0x7E, 0xD5), Color32::from_rgb(0x0E, 0x0E, 0x10)),
            (ThemeMode::Dark, AccentMode::Emerald) => (Color32::from_rgb(0x4E, 0xB9, 0x7A), Color32::from_rgb(0x69, 0xCC, 0x91), Color32::from_rgb(0x37, 0x92, 0x5D), Color32::from_rgb(0x0E, 0x0E, 0x10)),
            (ThemeMode::Dark, AccentMode::Rose) => (Color32::from_rgb(0xE1, 0x6B, 0x86), Color32::from_rgb(0xEC, 0x88, 0xA0), Color32::from_rgb(0xBA, 0x4D, 0x68), Color32::from_rgb(0x0E, 0x0E, 0x10)),
            (ThemeMode::Dark, AccentMode::Mono) => (Color32::from_rgb(0xC8, 0xC8, 0xCC), Color32::from_rgb(0xE0, 0xE0, 0xE4), Color32::from_rgb(0xA0, 0xA0, 0xA8), Color32::from_rgb(0x0E, 0x0E, 0x10)),
            (ThemeMode::Light, AccentMode::Cyan) => (Color32::from_rgb(0x00, 0x76, 0x86), Color32::from_rgb(0x00, 0x67, 0x75), Color32::from_rgb(0x00, 0x56, 0x63), Color32::WHITE),
            (ThemeMode::Light, AccentMode::Blue) => (Color32::from_rgb(0x2B, 0x67, 0xC7), Color32::from_rgb(0x23, 0x59, 0xB2), Color32::from_rgb(0x1D, 0x4A, 0x96), Color32::WHITE),
            (ThemeMode::Light, AccentMode::Emerald) => (Color32::from_rgb(0x1E, 0x76, 0x4B), Color32::from_rgb(0x19, 0x66, 0x41), Color32::from_rgb(0x14, 0x55, 0x36), Color32::WHITE),
            (ThemeMode::Light, AccentMode::Rose) => (Color32::from_rgb(0xB6, 0x3C, 0x5C), Color32::from_rgb(0x9D, 0x31, 0x4D), Color32::from_rgb(0x84, 0x27, 0x40), Color32::WHITE),
            (ThemeMode::Light, AccentMode::Mono) => (Color32::from_rgb(0x4A, 0x4A, 0x50), Color32::from_rgb(0x3A, 0x3A, 0x40), Color32::from_rgb(0x2A, 0x2A, 0x30), Color32::WHITE),
            (_, AccentMode::Amber) => (pal.accent, pal.accent_hover, pal.accent_active, pal.on_accent),
        };
        pal.accent = base;
        pal.accent_hover = hover;
        pal.accent_active = active;
        pal.on_accent = on_accent;
        if crisp_borders {
            pal.border = pal.border_strong;
        }
        pal
    }

    fn to_modern_palette(self) -> Palette {
        Palette {
            bg: self.bg,
            surface: self.surface,
            surface_alt: self.surface_alt,
            elevated: self.surface,
            border: self.border,
            border_strong: self.border_strong,
            text: self.text,
            text_strong: self.text,
            text_muted: self.muted,
            accent: self.accent,
            accent_hover: self.accent_hover,
            accent_active: self.accent_active,
            on_accent: self.on_accent,
            danger: self.err,
            danger_hover: self.err,
            danger_active: self.err,
            on_danger: Color32::WHITE,
            success: self.ok,
            warning: self.accent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Home,
    Performance,
    Network,
    Storage,
}

impl View {
    fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Home => i18n::t(lang, Key::NavHome),
            Self::Performance => i18n::t(lang, Key::NavPerformance),
            Self::Network => i18n::t(lang, Key::NavNetwork),
            Self::Storage => i18n::t(lang, Key::NavStorage),
        }
    }

    const ALL: [(Self, &'static str); 4] = [
        (Self::Home, ph::HOUSE),
        (Self::Performance, ph::GAUGE),
        (Self::Network, ph::WIFI_HIGH),
        (Self::Storage, ph::HARD_DRIVES),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusLevel {
    Neutral,
    Ok,
    Warn,
    Err,
}

/// Persistent status message; `key` entries are re-translated live on language change.
struct StatusBanner {
    key: Option<Key>,
    text: String,
    level: StatusLevel,
}

impl StatusBanner {
    fn key(key: Key, level: StatusLevel) -> Self {
        Self {
            key: Some(key),
            text: String::new(),
            level,
        }
    }

    fn text(text: impl Into<String>, level: StatusLevel) -> Self {
        Self {
            key: None,
            text: text.into(),
            level,
        }
    }

    fn render(&self, lang: Language) -> &str {
        match self.key {
            Some(key) => i18n::t(lang, key),
            None => self.text.as_str(),
        }
    }
}

/// Shared menu IDs (updated when the tray menu is rebuilt for a new language).
#[derive(Debug, Clone, Default)]
struct TrayMenuIds {
    open: String,
    play: String,
    quit: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayAction {
    Open,
    Play,
    Quit,
    None,
}

fn classify_tray_action(id: &str, ids: &TrayMenuIds) -> TrayAction {
    if id == ids.open {
        TrayAction::Open
    } else if id == ids.play {
        TrayAction::Play
    } else if id == ids.quit {
        TrayAction::Quit
    } else {
        TrayAction::None
    }
}

fn should_hide_close_to_tray(close_to_tray: bool, quit_started: bool) -> bool {
    close_to_tray && !quit_started
}

/// Signals shared between the tray/menu event handlers and the app.
#[derive(Clone)]
struct TraySignals {
    open: Arc<AtomicBool>,
    play: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    hwnd: Arc<AtomicIsize>,
    ids: Arc<Mutex<TrayMenuIds>>,
}

impl TraySignals {
    fn new(ids: TrayMenuIds) -> Self {
        Self {
            open: Arc::new(AtomicBool::new(false)),
            play: Arc::new(AtomicBool::new(false)),
            quit: Arc::new(AtomicBool::new(false)),
            hwnd: Arc::new(AtomicIsize::new(0)),
            ids: Arc::new(Mutex::new(ids)),
        }
    }
}

pub fn run_gui(config_path: PathBuf, open_minimized: bool) -> eframe::Result {
    let (cfg, _) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));
    let monitors = monitor_rects();
    let bounds = match cfg.window_bounds {
        Some(saved) => clamp_window_bounds(saved, &monitors),
        None => clamp_window_bounds(
            WindowBounds {
                x: 120.0,
                y: 80.0,
                width: 1080.0,
                height: 700.0,
            },
            &monitors,
        ),
    };
    let min_w = MIN_WINDOW_WIDTH.min(bounds.width).max(480.0);
    let min_h = MIN_WINDOW_HEIGHT.min(bounds.height).max(320.0);

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size([bounds.width, bounds.height])
            .with_min_inner_size([min_w, min_h])
            .with_position([bounds.x, bounds.y]),
        ..Default::default()
    };

    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(RuststrapApp::new(cc, config_path, open_minimized)))),
    )
}

/// Returns the virtual desktop rectangle in logical points (clamped window bounds).
#[cfg(windows)]
fn monitor_rects() -> Vec<crate::config::MonitorRect> {
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    unsafe {
        let dpi = GetDpiForSystem();
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN) as f32 / scale;
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN) as f32 / scale;
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN) as f32 / scale;
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN) as f32 / scale;
        if w > 1.0 && h > 1.0 {
            vec![(x, y, w, h)]
        } else {
            Vec::new()
        }
    }
}

#[cfg(not(windows))]
fn monitor_rects() -> Vec<crate::config::MonitorRect> {
    Vec::new()
}

#[cfg(windows)]
fn find_main_window_hwnd() -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::PCWSTR;

    let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { FindWindowW(None, PCWSTR::from_raw(title.as_ptr())).ok() }
}

#[cfg(windows)]
fn win32_show_window(raw: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut core::ffi::c_void);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
fn win32_show_window(_raw: isize) {}

#[cfg(windows)]
fn win32_hide_window(raw: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut core::ffi::c_void);
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

#[cfg(not(windows))]
fn win32_hide_window(_raw: isize) {}

/// Called from the tray/menu handler thread: wakes the (possibly hidden) window directly
/// with Win32 instead of relying on `ViewportCommand::Visible(true)` alone.
fn wake_hidden_window(signals: &TraySignals, ctx: &egui::Context) {
    win32_show_window(signals.hwnd.load(Ordering::SeqCst));
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

/// Installs the process-wide tray handlers. IMPORTANT: `set_event_handler(Some(..))` takes
/// events AWAY from `receiver()`, so these handlers must do the full dispatch themselves.
fn install_tray_handlers(ctx: &egui::Context, signals: &TraySignals) {
    let menu_signals = signals.clone();
    let menu_ctx = ctx.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let action = {
            let ids = menu_signals
                .ids
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            classify_tray_action(&event.id.0, &ids)
        };
        match action {
            TrayAction::Open => {
                menu_signals.open.store(true, Ordering::SeqCst);
                wake_hidden_window(&menu_signals, &menu_ctx);
            }
            TrayAction::Play => {
                menu_signals.play.store(true, Ordering::SeqCst);
                menu_ctx.request_repaint();
            }
            TrayAction::Quit => {
                menu_signals.quit.store(true, Ordering::SeqCst);
                wake_hidden_window(&menu_signals, &menu_ctx);
            }
            TrayAction::None => {}
        }
    })));

    let tray_signals = signals.clone();
    let tray_ctx = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let open = matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
        );
        if open {
            tray_signals.open.store(true, Ordering::SeqCst);
            wake_hidden_window(&tray_signals, &tray_ctx);
        }
    }));
}

struct RuststrapApp {
    view: View,
    config_path: PathBuf,
    backup_path: PathBuf,
    cfg: Config,
    allowlist: Allowlist,
    install: Option<RobloxInstallation>,
    install_err: Option<String>,
    uri_registered: bool,
    fps_cap_enabled: bool,
    fps_cap_value: u32,
    mod_count: usize,

    // First-run onboarding state
    onboarding_step: usize,
    onboarding_register_uri: bool,

    // Flag checker & log verifier
    test_flag_key: String,
    test_flag_val: String,
    log_verify: Option<LogVerifyReport>,

    // Launch / dry-run output
    launch_log: Vec<String>,

    // Hardware & utilities state
    hw: HardwareInfo,
    config_save_err: Option<String>,
    xml_vault: Option<XmlVaultStatus>,
    master_volume: f32,
    clean_targets: Vec<CleanTarget>,
    clean_status: Option<String>,
    import_buf: String,
    import_err: Option<String>,
    ledger_count: usize,

    // Async network diagnostics & opt-in actions
    net_diag: Option<NetworkDiagnostics>,
    net_busy: bool,
    net_rx: Option<Receiver<NetworkDiagnostics>>,
    action_busy: bool,
    action_rx: Option<Receiver<Result<String, String>>>,

    // Tray icon state
    tray_icon: Option<TrayIcon>,
    signals: TraySignals,
    window_hidden: bool,
    hwnd_resolved: bool,

    // Home / Performance live state
    roblox_running: bool,
    last_running_check: Instant,
    history: SessionHistory,
    last_history_poll: Instant,
    history_filter: String,
    watcher_status: Option<watcher::WatcherStatus>,
    app_log_bytes: u64,
    reset_confirm: bool,
    quit_started: bool,
    pending_start_hidden: bool,

    status: StatusBanner,
}

impl RuststrapApp {
    fn new(cc: &eframe::CreationContext<'_>, config_path: PathBuf, open_minimized: bool) -> Self {
        let (cfg, loaded) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));
        init_fonts_and_theme(&cc.egui_ctx, &cfg);
        // Keep local logs bounded on every start (256 KB cap for watcher.log).
        let _ = watcher::trim_watcher_log(&config_path);

        let base_dir = config_path.parent().filter(|p| !p.as_os_str().is_empty());
        let allowlist = Allowlist::load(base_dir);
        let backup_path = base_dir
            .map(|d| d.join("network_backup.json"))
            .unwrap_or_else(|| PathBuf::from("network_backup.json"));

        let (install, install_err) = match roblox::find_latest() {
            Ok(inst) => (Some(inst), None),
            Err(err) => (None, Some(err)),
        };

        let mods_dir = cfg.resolve_mods_dir(&config_path);
        let mod_count = mods::count_mod_files(&mods_dir);
        let uri_registered = roblox::is_protocol_handler_registered();
        let fps_cap_enabled = cfg.optimizer.fps_cap.is_some();
        let fps_cap_value = cfg.optimizer.fps_cap.unwrap_or(144);

        let hw = HardwareInfo::detect();
        let xml_vault = cleaner::inspect_xml_vault().ok();
        let master_volume = xml_vault
            .as_ref()
            .and_then(|v| v.master_volume)
            .unwrap_or(0.5);
        let clean_targets = cleaner::scan_clean_targets(cfg.cleaner.min_age_days);
        let ledger_count = StateLedger::load_count(&config_path);

        let (tray_icon, menu_ids) = build_tray_icon(cfg.language);
        let signals = TraySignals::new(menu_ids);
        install_tray_handlers(&cc.egui_ctx, &signals);

        let status = if loaded {
            StatusBanner::key(Key::ConfigSaved, StatusLevel::Ok)
        } else {
            StatusBanner::key(Key::UsingDefaults, StatusLevel::Neutral)
        };
        let pending_start_hidden =
            open_minimized && cfg.launch_minimized_to_tray && cfg.first_run_complete;
        let watcher_status = watcher::read_status(&config_path);
        let app_log_bytes = cleaner::app_log_bytes(&config_path);

        Self {
            view: View::Home,
            config_path,
            backup_path,
            cfg,
            allowlist,
            install,
            install_err,
            uri_registered,
            fps_cap_enabled,
            fps_cap_value,
            mod_count,
            onboarding_step: 0,
            onboarding_register_uri: uri_registered,
            test_flag_key: "DFIntCSGLevelOfDetailSwitchingDistance".to_string(),
            test_flag_val: "250".to_string(),
            log_verify: None,
            launch_log: Vec::new(),
            hw,
            config_save_err: None,
            xml_vault,
            master_volume,
            clean_targets,
            clean_status: None,
            import_buf: String::new(),
            import_err: None,
            ledger_count,
            net_diag: None,
            net_busy: false,
            net_rx: None,
            action_busy: false,
            action_rx: None,
            tray_icon,
            signals,
            window_hidden: false,
            hwnd_resolved: false,
            roblox_running: optimizer::is_roblox_running(),
            last_running_check: Instant::now(),
            history: SessionHistory::default(),
            last_history_poll: Instant::now(),
            history_filter: String::new(),
            watcher_status,
            app_log_bytes,
            reset_confirm: false,
            quit_started: false,
            pending_start_hidden,
            status,
        }
        .with_loaded_history()
    }

    fn with_loaded_history(mut self) -> Self {
        self.history = SessionHistory::load(&self.config_path);
        self
    }

    fn sync_hwnd(&mut self) {
        if self.hwnd_resolved {
            return;
        }
        #[cfg(windows)]
        if let Some(hwnd) = find_main_window_hwnd() {
            self.signals.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
            self.hwnd_resolved = true;
            return;
        }
        self.hwnd_resolved = self.signals.hwnd.load(Ordering::SeqCst) != 0;
    }

    fn set_status(&mut self, msg: impl Into<String>, level: StatusLevel) {
        self.status = StatusBanner::text(msg, level);
    }

    fn set_status_key(&mut self, key: Key, level: StatusLevel) {
        self.status = StatusBanner::key(key, level);
    }

    fn save_config(&mut self) {
        match self.cfg.save(&self.config_path) {
            Ok(()) => {
                self.config_save_err = None;
                self.set_status_key(Key::ConfigSaved, StatusLevel::Ok);
            }
            Err(e) => {
                self.config_save_err = Some(e.clone());
                self.set_status(e, StatusLevel::Err);
            }
        }
    }

    fn save_config_quiet(&mut self) {
        if let Err(e) = self.cfg.save(&self.config_path) {
            self.config_save_err = Some(e);
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        if self.cfg.theme != mode {
            self.cfg.theme = mode;
            self.apply_ui_preferences(ctx);
            self.save_config();
        }
    }

    fn apply_ui_preferences(&self, ctx: &egui::Context) {
        init_fonts_and_theme(ctx, &self.cfg);
    }

    fn set_language(&mut self, ctx: &egui::Context, lang: Language) {
        if self.cfg.language != lang {
            self.cfg.language = lang;
            update_font_fallback(ctx, lang);
            self.save_config();
            // Refresh tray icon menu labels (handlers read IDs from the shared mutex).
            let (icon, ids) = build_tray_icon(lang);
            self.tray_icon = icon;
            if let Ok(mut guard) = self.signals.ids.lock() {
                *guard = ids;
            }
        }
    }

    fn apply_preset(&mut self, preset: ConfigPreset) {
        self.cfg.apply_preset(preset);
        self.fps_cap_enabled = self.cfg.optimizer.fps_cap.is_some();
        if let Some(cap) = self.cfg.optimizer.fps_cap {
            self.fps_cap_value = cap;
        }
        self.save_config();
    }

    fn capture_window_bounds(&mut self, ctx: &egui::Context) {
        let rect = ctx.input(|i| i.viewport().outer_rect.or(i.viewport().inner_rect));
        if let Some(r) = rect
            && r.width() > 1.0
            && r.height() > 1.0
        {
            self.cfg.window_bounds = Some(WindowBounds {
                x: r.min.x,
                y: r.min.y,
                width: r.width(),
                height: r.height(),
            });
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.window_hidden = false;
        self.sync_hwnd();
        win32_show_window(self.signals.hwnd.load(Ordering::SeqCst));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.window_hidden = true;
        self.sync_hwnd();
        self.capture_window_bounds(ctx);
        self.save_config_quiet();
        win32_hide_window(self.signals.hwnd.load(Ordering::SeqCst));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn perform_quit(&mut self, ctx: &egui::Context) {
        if self.quit_started {
            return;
        }
        self.quit_started = true;
        self.signals.quit.store(true, Ordering::SeqCst);
        self.capture_window_bounds(ctx);
        // Explicitly drop the tray icon so no ghost icon lingers.
        self.tray_icon.take();
        self.save_config_quiet();
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        ctx.request_repaint();
    }

    fn poll_async(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.net_rx {
            match rx.try_recv() {
                Ok(diag) => {
                    self.net_diag = Some(diag);
                    self.net_busy = false;
                    self.net_rx = None;
                    self.set_status("network probe complete", StatusLevel::Ok);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.net_busy = false;
                    self.net_rx = None;
                    self.set_status("network probe aborted", StatusLevel::Err);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80));
                }
            }
        }

        if let Some(rx) = &self.action_rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.action_busy = false;
                    self.action_rx = None;
                    match res {
                        Ok(msg) => {
                            self.set_status(msg, StatusLevel::Ok);
                            if !self.net_busy {
                                self.start_network_test();
                            }
                        }
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.action_busy = false;
                    self.action_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80));
                }
            }
        }
    }

    fn start_network_test(&mut self) {
        if self.net_busy {
            return;
        }
        let exe_path = self.install.as_ref().map(|i| i.exe_path.clone());
        let backup_path = self.backup_path.clone();
        let (tx, rx) = mpsc::channel();
        self.net_busy = true;
        self.net_rx = Some(rx);
        self.set_status("probing roblox endpoints...", StatusLevel::Neutral);
        thread::spawn(move || {
            let diag = network::run_diagnostics(exe_path.as_deref(), &backup_path);
            let _ = tx.send(diag);
        });
    }

    fn spawn_net_action<F>(&mut self, label: &str, f: F)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        if self.action_busy {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.action_busy = true;
        self.action_rx = Some(rx);
        self.set_status(format!("{label}..."), StatusLevel::Neutral);
        thread::spawn(move || {
            let _ = tx.send(f());
        });
    }

    fn execute_launch(&mut self, dry_run: bool, args: &[String]) {
        let Some(install) = self.install.clone() else {
            self.set_status("no RobloxPlayerBeta.exe found", StatusLevel::Err);
            return;
        };

        let mut lines = Vec::new();
        lines.push(format!(
            "{} target: {}",
            if dry_run { "[dry-run]" } else { "[launch]" },
            install.exe_path.display()
        ));
        if !args.is_empty() {
            lines.push(format!("[args] {}", args.join(" ")));
        }

        match flags::apply_flags(&install.version_dir, &self.cfg.flags, &self.allowlist, dry_run) {
            Ok(rep) => {
                if let Some(p) = rep.path {
                    lines.push(format!(
                        "{} flags: {} written -> {}",
                        if dry_run { "[dry-run]" } else { "[ok]" },
                        rep.written,
                        p.file_name().unwrap_or_default().to_string_lossy()
                    ));
                } else {
                    lines.push("[skip] flags: none active".into());
                }
                for r in rep.rejected {
                    lines.push(format!("[blocked] {r}"));
                }
            }
            Err(e) => {
                lines.push(format!("[err] flags: {e}"));
                self.launch_log = lines;
                self.set_status(e, StatusLevel::Err);
                return;
            }
        }

        if self.cfg.mods.enabled {
            let mods_dir = self.cfg.resolve_mods_dir(&self.config_path);
            match mods::mirror_mods(&mods_dir, &install.version_dir, dry_run) {
                Ok(rep) => lines.push(format!(
                    "{} mods: {} copy, {} current",
                    if dry_run { "[dry-run]" } else { "[ok]" },
                    rep.copied,
                    rep.skipped
                )),
                Err(e) => lines.push(format!("[warn] mods: {e}")),
            }
        }

        let borderless_required = self.cfg.watcher.server_region_toast;
        let pre = optimizer::apply_prelaunch_optimizations(
            &install.exe_path,
            &self.cfg.optimizer,
            borderless_required,
            dry_run,
        );
        lines.extend(pre.actions);
        for w in pre.warnings {
            lines.push(format!("[warn] {w}"));
        }

        let eff_cpu = self.hw.effective_cpu(self.cfg.optimizer.cpu_profile);
        let (prev_power_guid, power_note) =
            optimizer::maybe_switch_power_plan(eff_cpu, self.cfg.optimizer.power_plan, dry_run);
        if let Some(note) = power_note {
            lines.push(format!("[ok] {note}"));
        }

        if dry_run {
            lines.push(format!(
                "[dry-run] spawn RobloxPlayerBeta.exe (priority: {})",
                self.cfg.optimizer.process_priority.as_label()
            ));
            self.launch_log = lines;
            self.set_status("dry run complete", StatusLevel::Ok);
            return;
        }

        match install.launch(args) {
            Ok(child) => {
                let pid = child.id();
                lines.push(format!("[ok] launched pid {pid}"));
                match optimizer::set_process_priority(pid, self.cfg.optimizer.process_priority) {
                    Ok(()) => lines.push(format!(
                        "[ok] priority: {}",
                        self.cfg.optimizer.process_priority.as_label()
                    )),
                    Err(e) => lines.push(format!("[warn] priority: {e}")),
                }
                if eff_cpu == CpuProfile::IntelHybrid
                    && self.cfg.optimizer.intel_pcore_affinity
                    && let Some(mask) = self.hw.pcore_affinity_mask
                {
                    match optimizer::set_process_affinity_mask(pid, mask) {
                        Ok(()) => lines.push(format!("[ok] Intel P-core affinity: 0x{mask:x}")),
                        Err(e) => lines.push(format!("[warn] affinity: {e}")),
                    }
                }
                StateLedger::record(
                    &self.config_path,
                    "launch",
                    format!("pid={pid}, cpu={}", eff_cpu.as_label()),
                );
                self.ledger_count = StateLedger::load_count(&self.config_path);
                if self.cfg.needs_watcher(prev_power_guid.is_some())
                    && let Err(e) = watcher::spawn_watcher_subprocess(pid, prev_power_guid.as_deref())
                {
                    lines.push(format!("[warn] watcher: {e}"));
                }
                self.launch_log = lines;
                self.roblox_running = optimizer::is_roblox_running();
                self.set_status(format!("launched pid {pid}"), StatusLevel::Ok);
            }
            Err(e) => {
                lines.push(format!("[err] {e}"));
                self.launch_log = lines;
                self.set_status(e, StatusLevel::Err);
            }
        }
    }

    fn apply_safe_defaults(&mut self) {
        let lang = self.cfg.language;
        let theme = self.cfg.theme;
        let first_run = self.cfg.first_run_complete;
        self.cfg.apply_preset(ConfigPreset::Default);
        self.cfg.watcher.server_region_toast = false;
        self.cfg.watcher.ipinfo_fallback = false;
        self.cfg.watcher.silent_toast = false;
        self.cfg.watcher.preferred_region.clear();
        self.cfg.close_to_tray = true;
        self.cfg.flags = crate::config::default_flags();
        self.cfg.language = lang;
        self.cfg.theme = theme;
        self.cfg.first_run_complete = first_run;
        self.cfg.enforce_borderless_guard();
        self.fps_cap_enabled = self.cfg.optimizer.fps_cap.is_some();
        self.fps_cap_value = self.cfg.optimizer.fps_cap.unwrap_or(144);
        self.save_config();
        self.set_status_key(Key::StoreResetSafeDone, StatusLevel::Ok);
    }

    fn diagnostics_text(&self) -> String {
        let cfg = &self.cfg;
        let mut s = String::new();
        s.push_str(&format!("ruststrap v{}\n", env!("CARGO_PKG_VERSION")));
        s.push_str(&format!(
            "language={:?} theme={:?} preset={:?} close_to_tray={}\n",
            cfg.language, cfg.theme, cfg.active_preset, cfg.close_to_tray
        ));
        s.push_str(&format!(
            "cpu={} ({}C/{}T, core_classes={}, detected={})\n",
            self.hw.cpu_name,
            self.hw.physical_cores,
            self.hw.logical_cores,
            self.hw.efficiency_classes,
            self.hw.detected_cpu.as_label()
        ));
        s.push_str(&format!(
            "gpu={} (detected={}, hybrid={})\n",
            self.hw.gpu_name,
            self.hw.detected_gpu.as_label(),
            self.hw.is_hybrid_gpu
        ));
        s.push_str(&format!(
            "roblox_found={} version={}\n",
            self.install.is_some(),
            self.install
                .as_ref()
                .map(|i| i.version_name())
                .unwrap_or_default()
        ));
        s.push_str(&format!(
            "server_region_toast={} borderless_enforced={} reduce_display_lag={} priority={}\n",
            cfg.watcher.server_region_toast,
            cfg.watcher.server_region_toast,
            cfg.optimizer.disable_fullscreen_optimizations,
            cfg.optimizer.process_priority.as_label()
        ));
        s.push_str(&format!(
            "fps_cap={:?} xml_framerate_cap={:?} roblox_running={}\n",
            cfg.optimizer.fps_cap,
            self.xml_vault.as_ref().and_then(|v| v.framerate_cap),
            self.roblox_running
        ));
        s.push_str(&format!(
            "flags={} uri_bound={} mods_enabled={} mod_files={} dpi_override={}\n",
            cfg.flags.len(),
            self.uri_registered,
            cfg.mods.enabled,
            self.mod_count,
            matches!(cfg.flags.get("DFFlagDisableDPIScale"), Some(FlagValue::Bool(true)))
        ));
        s.push_str("--- watcher log (last 30 lines) ---\n");
        for line in watcher::tail_watcher_log(&self.config_path, 30) {
            s.push_str(&line);
            s.push('\n');
        }
        s
    }

    fn dpi_override_enabled(&self) -> bool {
        matches!(
            self.cfg.flags.get("DFFlagDisableDPIScale"),
            Some(FlagValue::Bool(true))
        )
    }

    fn set_dpi_override(&mut self, enabled: bool) {
        if enabled {
            self.cfg
                .flags
                .insert("DFFlagDisableDPIScale".to_string(), FlagValue::Bool(true));
        } else {
            self.cfg.flags.remove("DFFlagDisableDPIScale");
        }
        self.save_config();
    }
}

impl eframe::App for RuststrapApp {
    /// Runs even while the window is hidden (whenever `request_repaint` was called), so
    /// tray/menu actions are handled without needing a visible egui pass.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.sync_hwnd();
        self.poll_async(ctx);

        if self.pending_start_hidden {
            self.pending_start_hidden = false;
            self.hide_to_tray(ctx);
        }

        if self.signals.open.swap(false, Ordering::SeqCst) {
            self.show_window(ctx);
        }
        if self.signals.play.swap(false, Ordering::SeqCst) {
            self.execute_launch(false, &[]);
        }
        if !self.quit_started && self.signals.quit.swap(false, Ordering::SeqCst) {
            self.perform_quit(ctx);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_hwnd();

        // Intercept close button ('X') when close_to_tray is enabled.
        if ctx.input(|i| i.viewport().close_requested()) {
            if should_hide_close_to_tray(self.cfg.close_to_tray, self.quit_started) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_to_tray(&ctx);
            } else {
                self.capture_window_bounds(&ctx);
                self.tray_icon.take();
            }
        }

        if self.last_running_check.elapsed() >= Duration::from_millis(900) {
            self.roblox_running = optimizer::is_roblox_running();
            self.watcher_status = watcher::read_status(&self.config_path);
            self.last_running_check = Instant::now();
        }
        if self.view == View::Network && self.last_history_poll.elapsed() >= Duration::from_millis(1500) {
            self.history = SessionHistory::load(&self.config_path);
            self.last_history_poll = Instant::now();
        }
        if self.view == View::Storage && self.last_history_poll.elapsed() >= Duration::from_millis(1500) {
            self.app_log_bytes = cleaner::app_log_bytes(&self.config_path);
            self.last_history_poll = Instant::now();
        }

        let pal = UiPalette::for_config(self.cfg.theme, self.cfg.accent, self.cfg.crisp_borders);
        let spacing_scale = match self.cfg.ui_density {
            crate::config::UiDensity::Compact => 0.82,
            crate::config::UiDensity::Standard => 1.0,
            crate::config::UiDensity::Comfortable => 1.18,
        };
        ui.spacing_mut().item_spacing *= spacing_scale;
        let lang = self.cfg.language;

        if !self.cfg.first_run_complete {
            egui::CentralPanel::default()
                .frame(Frame::new().fill(pal.bg).inner_margin(Margin::same(26)))
                .show(ui, |ui| {
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        self.ui_onboarding(ui, &ctx, &pal);
                    });
                });
            return;
        }

        // ── Left navigation rail ────────────────────────────────────────────────
        egui::Panel::left("nav_rail")
            .resizable(false)
            .exact_size(172.0)
            .frame(
                Frame::new()
                    .fill(pal.surface)
                    .inner_margin(Margin::symmetric(10, 14))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                ui.label(
                    RichText::new("RUSTSTRAP")
                        .font(FontId::proportional(14.5))
                        .strong()
                        .color(pal.text),
                );
                ui.label(
                    RichText::new(i18n::t(lang, Key::HomeTagline))
                        .font(FontId::monospace(9.5))
                        .color(pal.muted),
                );
                ui.add_space(SPACING_L);
                for (view, icon) in View::ALL {
                    let active = self.view == view;
                    let resp = nav_item(ui, &pal, active, icon, view.label(lang));
                    if resp.clicked() {
                        self.view = view;
                        if view == View::Network {
                            self.history = SessionHistory::load(&self.config_path);
                            self.last_history_poll = Instant::now();
                        } else if view == View::Storage {
                            self.xml_vault = cleaner::inspect_xml_vault().ok();
                            self.clean_targets =
                                cleaner::scan_clean_targets(self.cfg.cleaner.min_age_days);
                            self.ledger_count = StateLedger::load_count(&self.config_path);
                            self.app_log_bytes = cleaner::app_log_bytes(&self.config_path);
                        }
                    }
                    ui.add_space(2.0);
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    let mut curr_lang = self.cfg.language;
                    egui::ComboBox::from_id_salt("rail_language_select")
                        .selected_text(curr_lang.as_label())
                        .show_ui(ui, |ui| {
                            for l in Language::ALL {
                                if ui.selectable_value(&mut curr_lang, l, l.as_label()).changed() {
                                    self.set_language(&ctx, l);
                                }
                            }
                        });
                    ui.add_space(SPACING_S);
                    let (next_mode, icon, tip_key) = match self.cfg.theme {
                        ThemeMode::Dark => (ThemeMode::Light, ph::SUN, Key::ThemeLight),
                        ThemeMode::Light => (ThemeMode::Dark, ph::MOON, Key::ThemeDark),
                    };
                    let toggle = ui
                        .add(
                            Button::new(
                                RichText::new(format!("{icon}  {}", i18n::t(lang, tip_key)))
                                    .font(FontId::proportional(11.5))
                                    .color(pal.text),
                            )
                            .fill(pal.surface_alt)
                            .stroke(Stroke::new(1.0, pal.border))
                            .corner_radius(RADIUS)
                            .min_size(egui::vec2(ui.available_width(), 28.0)),
                        )
                        .on_hover_text(i18n::t(lang, tip_key));
                    toggle.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            i18n::t(lang, tip_key),
                        )
                    });
                    if toggle.clicked() {
                        self.set_theme(&ctx, next_mode);
                    }
                    ui.add_space(SPACING_S);
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .font(FontId::monospace(10.5))
                            .color(pal.muted),
                    );
                });
            });

        // ── Top bar: current view + Roblox presence ─────────────────────────────
        egui::Panel::top("top_bar")
            .frame(
                Frame::new()
                    .fill(pal.surface)
                    .inner_margin(Margin::symmetric(18, 10))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.view.label(lang))
                            .font(FontId::proportional(16.0))
                            .strong()
                            .color(pal.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ver = self
                            .install
                            .as_ref()
                            .map(|i| i.version_name())
                            .unwrap_or_else(|| i18n::t(lang, Key::RobloxMissing).to_string());
                        ui.label(
                            RichText::new(ver)
                                .font(FontId::monospace(11.0))
                                .color(pal.muted),
                        );
                        ui.add_space(SPACING_M);
                        let (running_txt, running_col) = if self.roblox_running {
                            (i18n::t(lang, Key::HomeRobloxRunning), pal.ok)
                        } else {
                            (i18n::t(lang, Key::HomeRobloxNotRunning), pal.muted)
                        };
                        status_pill(ui, &format!("{} {running_txt}", ph::CIRCLE), running_col);
                    });
                });
            });

        // ── Persistent compact status bar ──────────────────────────────────────
        egui::Panel::bottom("status_bar")
            .frame(
                Frame::new()
                    .fill(pal.surface)
                    .inner_margin(Margin::symmetric(18, 7))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                let color = match self.status.level {
                    StatusLevel::Neutral => pal.muted,
                    StatusLevel::Ok => pal.ok,
                    StatusLevel::Warn => pal.accent,
                    StatusLevel::Err => pal.err,
                };
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("● {}", self.status.render(lang)))
                            .font(FontId::monospace(11.0))
                            .color(color),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mode = if self.uri_registered {
                            i18n::t(lang, Key::UriBound)
                        } else {
                            i18n::t(lang, Key::UriUnbound)
                        };
                        ui.label(
                            RichText::new(mode)
                                .font(FontId::monospace(11.0))
                                .color(if self.uri_registered { pal.accent } else { pal.muted }),
                        );
                        ui.add_space(SPACING_M);
                        ui.label(
                            RichText::new(self.config_path.display().to_string())
                                .font(FontId::monospace(10.5))
                                .color(pal.muted),
                        );
                    });
                });
            });

        // ── Main content ────────────────────────────────────────────────────────
        egui::CentralPanel::default()
            .frame(Frame::new().fill(pal.bg).inner_margin(Margin::same(20)))
            .show(ui, |ui| {
                if let Some(save_err) = self.config_save_err.clone() {
                    panel_box_border(ui, &pal, pal.err, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  {}: {save_err}",
                                ph::WARNING,
                                i18n::t(lang, Key::ConfigSaveError)
                            ))
                            .font(FontId::monospace(11.0))
                            .color(pal.err),
                        );
                    });
                    ui.add_space(SPACING_M);
                }
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    match self.view {
                        View::Home => self.ui_home(ui, &ctx, &pal),
                        View::Performance => self.ui_performance(ui, &ctx, &pal),
                        View::Network => self.ui_network(ui, &ctx, &pal),
                        View::Storage => self.ui_storage(ui, &ctx, &pal),
                    }
                });
            });
    }
}

impl RuststrapApp {
    fn ui_onboarding(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &UiPalette) {
        let lang = self.cfg.language;
        ui.horizontal(|ui| {
            for (idx, title) in [
                (0, i18n::t(lang, Key::StepWelcome)),
                (1, i18n::t(lang, Key::StepSetup)),
                (2, i18n::t(lang, Key::StepReady)),
            ] {
                let active = self.onboarding_step == idx;
                ui.label(
                    RichText::new(title)
                        .font(FontId::monospace(11.0))
                        .color(if active { pal.accent } else { pal.muted }),
                );
                if idx < 2 {
                    ui.add_space(14.0);
                }
            }
        });
        ui.add_space(SPACING_L);

        match self.onboarding_step {
            0 => {
                section_header(ui, i18n::t(lang, Key::SecWelcome), pal);
                panel_box(ui, pal, |ui| {
                    ui.label(
                        RichText::new("ruststrap")
                            .font(FontId::proportional(18.0))
                            .strong()
                            .color(pal.text),
                    );
                    ui.add_space(6.0);
                    let ver = self
                        .install
                        .as_ref()
                        .map(|i| i.version_name())
                        .or_else(|| self.install_err.clone())
                        .unwrap_or_else(|| i18n::t(lang, Key::RobloxMissing).into());
                    kv_row(
                        ui,
                        "Roblox",
                        &ver,
                        if self.install.is_some() { pal.ok } else { pal.err },
                        pal,
                    );
                    ui.add_space(4.0);
                    kv_row(
                        ui,
                        "CPU",
                        &format!(
                            "{} [{}]",
                            self.hw.cpu_name,
                            self.hw.detected_cpu.as_label()
                        ),
                        pal.text,
                        pal,
                    );
                    kv_row(
                        ui,
                        "GPU",
                        &format!(
                            "{} [{}]",
                            self.hw.gpu_name,
                            self.hw.detected_gpu.as_label()
                        ),
                        pal.text,
                        pal,
                    );
                });

                ui.add_space(SPACING_L);
                section_header(ui, i18n::t(lang, Key::SecLanguage), pal);
                panel_box(ui, pal, |ui| {
                    let mut curr = self.cfg.language;
                    egui::ComboBox::from_id_salt("onboard_language_select")
                        .selected_text(curr.as_label())
                        .show_ui(ui, |ui| {
                            for l in Language::ALL {
                                if ui.selectable_value(&mut curr, l, l.as_label()).changed() {
                                    self.set_language(ctx, l);
                                }
                            }
                        });
                });

                ui.add_space(SPACING_L);
                section_header(ui, i18n::t(lang, Key::SecTheme), pal);
                panel_box(ui, pal, |ui| {
                    ui.horizontal(|ui| {
                        let dark_active = self.cfg.theme == ThemeMode::Dark;
                        let light_active = self.cfg.theme == ThemeMode::Light;
                        if theme_pick_button(
                            ui,
                            format!("{}  {}", ph::MOON, i18n::t(lang, Key::ThemeDark)),
                            dark_active,
                            pal,
                        )
                        .clicked()
                        {
                            self.set_theme(ctx, ThemeMode::Dark);
                        }
                        ui.add_space(8.0);
                        if theme_pick_button(
                            ui,
                            format!("{}  {}", ph::SUN, i18n::t(lang, Key::ThemeLight)),
                            light_active,
                            pal,
                        )
                        .clicked()
                        {
                            self.set_theme(ctx, ThemeMode::Light);
                        }
                    });
                });
            }
            1 => {
                section_header(ui, i18n::t(lang, Key::SecQuickSetup), pal);
                panel_box(ui, pal, |ui| {
                    ui.checkbox(
                        &mut self.cfg.optimizer.high_performance_gpu,
                        i18n::t(lang, Key::UseDedicatedGpu),
                    )
                    .on_hover_text(i18n::t(lang, Key::UseDedicatedGpuTip));
                    ui.add_space(8.0);
                    let borderless = self.cfg.watcher.server_region_toast;
                    ui.add_enabled(
                        !borderless,
                        egui::Checkbox::new(
                            &mut self.cfg.optimizer.disable_fullscreen_optimizations,
                            i18n::t(lang, Key::ReduceDisplayLag),
                        ),
                    )
                    .on_hover_text(i18n::t(lang, Key::ReduceDisplayLagTip));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(i18n::t(lang, Key::GamePriority))
                                .color(pal.muted)
                                .size(12.0),
                        );
                        egui::ComboBox::from_id_salt("onboard_priority")
                            .selected_text(self.cfg.optimizer.process_priority.as_label())
                            .show_ui(ui, |ui| {
                                for p in ProcessPriority::ALL {
                                    ui.selectable_value(
                                        &mut self.cfg.optimizer.process_priority,
                                        p,
                                        p.as_label(),
                                    );
                                }
                            });

                        ui.add_space(20.0);
                        if ui
                            .checkbox(&mut self.fps_cap_enabled, i18n::t(lang, Key::FpsLimit))
                            .changed()
                        {
                            self.cfg.optimizer.fps_cap =
                                self.fps_cap_enabled.then_some(self.fps_cap_value);
                        }
                        if self.fps_cap_enabled
                            && ui
                                .add(
                                    egui::DragValue::new(&mut self.fps_cap_value)
                                        .range(30..=1000)
                                        .speed(1),
                                )
                                .changed()
                        {
                            self.cfg.optimizer.fps_cap = Some(self.fps_cap_value);
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(i18n::t(lang, Key::CpuProfile))
                                .color(pal.muted)
                                .size(12.0),
                        );
                        egui::ComboBox::from_id_salt("onboard_cpu")
                            .selected_text(self.cfg.optimizer.cpu_profile.as_label())
                            .show_ui(ui, |ui| {
                                for c in CpuProfile::ALL {
                                    ui.selectable_value(
                                        &mut self.cfg.optimizer.cpu_profile,
                                        c,
                                        c.as_label(),
                                    );
                                }
                            });
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new(i18n::t(lang, Key::GpuProfile))
                                .color(pal.muted)
                                .size(12.0),
                        );
                        egui::ComboBox::from_id_salt("onboard_gpu")
                            .selected_text(self.cfg.optimizer.gpu_profile.as_label())
                            .show_ui(ui, |ui| {
                                for g in GpuProfile::ALL {
                                    ui.selectable_value(
                                        &mut self.cfg.optimizer.gpu_profile,
                                        g,
                                        g.as_label(),
                                    );
                                }
                            });
                    });
                    ui.add_space(8.0);
                    ui.checkbox(
                        &mut self.onboarding_register_uri,
                        i18n::t(lang, Key::RegisterUri),
                    );
                });
            }
            _ => {
                section_header(ui, i18n::t(lang, Key::SecReady), pal);
                panel_box(ui, pal, |ui| {
                    egui::Grid::new("onboard_summary")
                        .num_columns(2)
                        .spacing([28.0, 8.0])
                        .show(ui, |ui| {
                            let theme_lbl = match self.cfg.theme {
                                ThemeMode::Dark => i18n::t(lang, Key::ThemeDark),
                                ThemeMode::Light => i18n::t(lang, Key::ThemeLight),
                            };
                            kv_grid_row(ui, i18n::t(lang, Key::SecTheme), theme_lbl, pal.text, pal);
                            kv_grid_row(
                                ui,
                                i18n::t(lang, Key::DetectedGpu),
                                if self.cfg.optimizer.high_performance_gpu {
                                    "Dedicated"
                                } else {
                                    "Auto"
                                },
                                pal.text,
                                pal,
                            );
                            kv_grid_row(
                                ui,
                                i18n::t(lang, Key::GamePriority),
                                self.cfg.optimizer.process_priority.as_label(),
                                pal.text,
                                pal,
                            );
                            let fps = self
                                .cfg
                                .optimizer
                                .fps_cap
                                .map(|n| format!("{n}"))
                                .unwrap_or_else(|| "AUTO".into());
                            kv_grid_row(ui, i18n::t(lang, Key::FpsLimit), &fps, pal.text, pal);
                            kv_grid_row(
                                ui,
                                "Web Launch",
                                if self.onboarding_register_uri {
                                    "ACTIVE"
                                } else {
                                    "OFF"
                                },
                                if self.onboarding_register_uri {
                                    pal.accent
                                } else {
                                    pal.muted
                                },
                                pal,
                            );
                        });
                });
            }
        }

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if self.onboarding_step > 0
                && outline_button(
                    ui,
                    format!("{}  {}", ph::ARROW_LEFT, i18n::t(lang, Key::Back)),
                    true,
                    pal,
                )
                .clicked()
            {
                self.onboarding_step -= 1;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.onboarding_step < 2 {
                    if accent_button(
                        ui,
                        format!("{}  {}", i18n::t(lang, Key::Next), ph::ARROW_RIGHT),
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        self.onboarding_step += 1;
                    }
                } else if accent_button(
                    ui,
                    format!("{}  {}", ph::CHECK_CIRCLE, i18n::t(lang, Key::GetStarted)),
                    true,
                    pal,
                )
                .clicked()
                {
                    if self.onboarding_register_uri && !self.uri_registered {
                        match roblox::register_protocol_handler() {
                            Ok(_) => self.uri_registered = true,
                            Err(e) => self.set_status(e, StatusLevel::Err),
                        }
                    }
                    self.cfg.first_run_complete = true;
                    self.view = View::Home;
                    self.save_config();
                }
            });
        });
    }

    // ── HOME ───────────────────────────────────────────────────────────────────
    fn ui_home(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &UiPalette) {
        let lang = self.cfg.language;

        // Hero launch card
        Frame::new()
            .fill(pal.surface)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(RADIUS)
            .inner_margin(Margin::same(20))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(i18n::t(lang, Key::HomeTagline))
                                .font(FontId::proportional(19.0))
                                .strong()
                                .color(pal.text),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(i18n::t(lang, Key::HomeHeroSub))
                                .font(FontId::proportional(12.5))
                                .color(pal.muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (txt, col) = if self.roblox_running {
                            (i18n::t(lang, Key::HomeRobloxRunning), pal.ok)
                        } else {
                            (i18n::t(lang, Key::HomeRobloxNotRunning), pal.muted)
                        };
                        status_pill(ui, &format!("{} {txt}", ph::CIRCLE), col);
                    });
                });
                ui.add_space(SPACING_L);
                ui.horizontal_wrapped(|ui| {
                    let play = ui.add_enabled(
                        self.install.is_some(),
                        Button::new(
                            RichText::new(format!("{}  {}", ph::PLAY, i18n::t(lang, Key::Play)))
                                .font(FontId::proportional(15.0))
                                .strong()
                                .color(pal.on_accent),
                        )
                        .fill(pal.accent)
                        .stroke(Stroke::new(1.0, pal.accent))
                        .corner_radius(RADIUS)
                        .min_size(egui::vec2(236.0, 46.0)),
                    );
                    if play.clicked() {
                        self.execute_launch(false, &[]);
                    }
                    ui.add_space(SPACING_L);
                    let chips = [
                        (ConfigPreset::Balanced, Key::PresetBalanced, Key::PerfPresetBalancedHint),
                        (ConfigPreset::Competitive, Key::PresetCompetitive, Key::PerfPresetMaxHint),
                        (ConfigPreset::LaptopBattery, Key::PresetLaptop, Key::PerfPresetSaverHint),
                    ];
                    for (preset, key, hint) in chips {
                        let active = self.cfg.active_preset == preset;
                        let resp = chip_button(ui, i18n::t(lang, key), active, pal)
                            .on_hover_text(i18n::t(lang, hint));
                        if resp.clicked() {
                            self.apply_preset(preset);
                        }
                        ui.add_space(6.0);
                    }
                });
                if self.install.is_none() {
                    ui.add_space(SPACING_S);
                    let msg = self
                        .install_err
                        .clone()
                        .unwrap_or_else(|| i18n::t(lang, Key::RobloxMissing).to_string());
                    ui.label(
                        RichText::new(format!("{}  {msg}", ph::WARNING))
                            .font(FontId::monospace(11.0))
                            .color(pal.err),
                    );
                }
            });

        ui.add_space(SPACING_L);

        // At-a-glance telemetry strip
        section_header(ui, i18n::t(lang, Key::HomeGlance), pal);
        let borderless_on = self.cfg.watcher.server_region_toast;
        let popup_on = self.cfg.watcher.server_region_toast;
        let fps_txt = self
            .xml_vault
            .as_ref()
            .and_then(|v| v.framerate_cap)
            .or(self.cfg.optimizer.fps_cap)
            .map(|v| {
                if v >= optimizer::FPS_CAP_UNCAPPED {
                    "999".to_string()
                } else {
                    format!("{v}")
                }
            })
            .unwrap_or_else(|| "—".to_string());
        ui.horizontal_wrapped(|ui| {
            let _ = stat_tile(
                ui,
                pal,
                i18n::t(lang, Key::HomeBorderlessPill),
                if borderless_on {
                    i18n::t(lang, Key::HomeBorderlessOn)
                } else {
                    i18n::t(lang, Key::HomeBorderlessAuto)
                },
                if borderless_on { pal.ok } else { pal.muted },
            );
            let _ = stat_tile(
                ui,
                pal,
                i18n::t(lang, Key::HomeServerPopup),
                if popup_on { "ON" } else { "OFF" },
                if popup_on { pal.ok } else { pal.muted },
            );
            if self.hw.is_hybrid_gpu {
                let _ = stat_tile(
                    ui,
                    pal,
                    i18n::t(lang, Key::HomeHybridGpu),
                    &self.hw.gpu_name,
                    pal.accent,
                );
            }
            let _ = stat_tile(ui, pal, i18n::t(lang, Key::HomeFpsCap), &fps_txt, pal.text);
            // Live watcher status (Idle / Watching / Matched / Error) with last detail on hover.
            let (w_key, w_color) = match self.watcher_status.as_ref().map(|s| s.state.as_str()) {
                Some("watching") => (Key::WatchWatching, pal.ok),
                Some("matched") => (Key::WatchMatched, pal.accent),
                Some("error") => (Key::WatchError, pal.err),
                _ => (Key::WatchIdle, pal.muted),
            };
            let w_detail = self
                .watcher_status
                .as_ref()
                .map(|s| s.detail.clone())
                .unwrap_or_default();
            let w_resp = stat_tile(
                ui,
                pal,
                i18n::t(lang, Key::WatchStatusLabel),
                i18n::t(lang, w_key),
                w_color,
            );
            let _ = if w_detail.trim().is_empty() {
                w_resp.on_hover_text(i18n::t(lang, Key::WatchIdle))
            } else {
                w_resp.on_hover_text(w_detail)
            };
        });

        ui.add_space(SPACING_L);

        // Recent games quick-rejoin strip (top 3 from local session history)
        section_header(ui, i18n::t(lang, Key::HomeRecentGames), pal);
        panel_box(ui, pal, |ui| {
            let recent: Vec<SessionEntry> = self.history.recent(3).into_iter().cloned().collect();
            if recent.is_empty() {
                ui.label(
                    RichText::new(i18n::t(lang, Key::HomeNoRecent))
                        .font(FontId::monospace(11.0))
                        .color(pal.muted),
                );
            } else {
                for entry in recent {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(history::format_utc(entry.timestamp_unix))
                                .font(FontId::monospace(11.0))
                                .color(pal.muted),
                        );
                        ui.add_space(SPACING_M);
                        ui.label(
                            RichText::new(
                                entry
                                    .place_id
                                    .map(|p| p.to_string())
                                    .unwrap_or_else(|| "—".into()),
                            )
                            .font(FontId::monospace(11.5))
                            .color(pal.text),
                        );
                        ui.add_space(SPACING_M);
                        ui.label(
                            RichText::new(&entry.region)
                                .font(FontId::monospace(11.0))
                                .color(pal.text),
                        );
                        ui.add_space(SPACING_M);
                        ui.label(
                            RichText::new(&entry.ip)
                                .font(FontId::monospace(11.0))
                                .color(pal.muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(pid) = entry.place_id
                                && outline_button(
                                    ui,
                                    format!("{}  {}", ph::PLAY, i18n::t(lang, Key::HomeRejoin)),
                                    self.install.is_some(),
                                    pal,
                                )
                                .clicked()
                            {
                                self.execute_launch(false, &[SessionHistory::rejoin_url(pid)]);
                            }
                        });
                    });
                    ui.separator();
                }
            }
            ui.add_space(4.0);
            if outline_button(
                ui,
                format!("{}  {}", ph::WIFI_HIGH, i18n::t(lang, Key::NavNetwork)),
                true,
                pal,
            )
            .clicked()
            {
                self.view = View::Network;
                self.history = SessionHistory::load(&self.config_path);
                self.last_history_poll = Instant::now();
            }
        });

        // Launch log (kept collapsible so Home stays clean)
        if !self.launch_log.is_empty() {
            ui.add_space(SPACING_L);
            egui::CollapsingHeader::new(
                RichText::new(i18n::t(lang, Key::SecOutput))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            )
            .default_open(false)
            .show(ui, |ui| {
                panel_box(ui, pal, |ui| {
                    for line in &self.launch_log {
                        let c = if line.starts_with("[err]") || line.starts_with("[blocked]") {
                            pal.err
                        } else if line.starts_with("[warn]") {
                            pal.accent
                        } else if line.starts_with("[ok]") {
                            pal.ok
                        } else {
                            pal.muted
                        };
                        ui.label(RichText::new(line).font(FontId::monospace(11.0)).color(c));
                    }
                });
            });
        }
        let _ = ctx;
    }

    // ── PERFORMANCE ────────────────────────────────────────────────────────────
    fn ui_performance(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &UiPalette) {
        let lang = self.cfg.language;
        let _ = ctx;
        let mut changed = false;

        // Preset chips with plain-language hints
        section_header(ui, i18n::t(lang, Key::SecPresets), pal);
        panel_box(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                let chips = [
                    (ConfigPreset::Balanced, Key::PresetBalanced),
                    (ConfigPreset::Competitive, Key::PresetCompetitive),
                    (ConfigPreset::LaptopBattery, Key::PresetLaptop),
                ];
                for (preset, key) in chips {
                    let active = self.cfg.active_preset == preset;
                    if chip_button(ui, i18n::t(lang, key), active, pal).clicked() {
                        self.apply_preset(preset);
                    }
                    ui.add_space(6.0);
                }
            });
            ui.add_space(SPACING_S);
            ui.label(
                RichText::new(i18n::t(lang, Key::PerfPresetBalancedHint))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
            ui.label(
                RichText::new(i18n::t(lang, Key::PerfPresetMaxHint))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
            ui.label(
                RichText::new(i18n::t(lang, Key::PerfPresetSaverHint))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
        });

        // ── CPU & GPU profile ───────────────────────────────────────────────
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::PerfCpuGpu), pal);
        let eff_cpu = self.hw.effective_cpu(self.cfg.optimizer.cpu_profile);
        let eff_gpu = self.hw.effective_gpu(self.cfg.optimizer.gpu_profile);
        panel_box(ui, pal, |ui| {
            setting_row(ui, pal, i18n::t(lang, Key::DetectedCpu), None, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} ({}C/{}T)",
                        self.hw.cpu_name, self.hw.physical_cores, self.hw.logical_cores
                    ))
                    .font(FontId::monospace(11.0))
                    .color(pal.text),
                )
                .on_hover_text(format!("{}: {}", i18n::t(lang, Key::PerfCoreClasses), self.hw.efficiency_classes));
            });
            if self.hw.efficiency_classes > 1 {
                setting_row(
                    ui,
                    pal,
                    i18n::t(lang, Key::PerfCoreClasses),
                    None,
                    |ui| {
                        status_pill(ui, &self.hw.efficiency_classes.to_string(), pal.accent);
                    },
                );
            }
            setting_row(ui, pal, i18n::t(lang, Key::DetectedGpu), None, |ui| {
                ui.label(
                    RichText::new(&self.hw.gpu_name)
                        .font(FontId::monospace(11.0))
                        .color(pal.text),
                );
            });
            setting_row(ui, pal, i18n::t(lang, Key::CpuProfile), None, |ui| {
                egui::ComboBox::from_id_salt("cpu_profile_select")
                    .selected_text(self.cfg.optimizer.cpu_profile.as_label())
                    .show_ui(ui, |ui| {
                        for c in CpuProfile::ALL {
                            if ui
                                .selectable_value(
                                    &mut self.cfg.optimizer.cpu_profile,
                                    c,
                                    c.as_label(),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });
            setting_row(ui, pal, i18n::t(lang, Key::GpuProfile), None, |ui| {
                egui::ComboBox::from_id_salt("gpu_profile_select")
                    .selected_text(self.cfg.optimizer.gpu_profile.as_label())
                    .show_ui(ui, |ui| {
                        for g in GpuProfile::ALL {
                            if ui
                                .selectable_value(
                                    &mut self.cfg.optimizer.gpu_profile,
                                    g,
                                    g.as_label(),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });
            // Windows power mode
            if eff_cpu == CpuProfile::AmdDualCcdX3d {
                setting_row(ui, pal, i18n::t(lang, Key::PowerPlan), None, |ui| {
                    status_pill(ui, i18n::t(lang, Key::X3dSafeModeBadge), pal.ok);
                });
                if self.cfg.optimizer.power_plan != PowerPlanMode::Balanced {
                    self.cfg.optimizer.power_plan = PowerPlanMode::Balanced;
                    changed = true;
                }
            } else {
                setting_row(ui, pal, i18n::t(lang, Key::PowerPlan), None, |ui| {
                    egui::ComboBox::from_id_salt("power_plan_select")
                        .selected_text(self.cfg.optimizer.power_plan.as_label())
                        .show_ui(ui, |ui| {
                            for mode in PowerPlanMode::ALL {
                                if ui
                                    .selectable_value(
                                        &mut self.cfg.optimizer.power_plan,
                                        mode,
                                        mode.as_label(),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                });
            }
            setting_row(ui, pal, i18n::t(lang, Key::GamePriority), None, |ui| {
                egui::ComboBox::from_id_salt("priority_select")
                    .selected_text(self.cfg.optimizer.process_priority.as_label())
                    .show_ui(ui, |ui| {
                        for p in ProcessPriority::ALL {
                            if ui
                                .selectable_value(
                                    &mut self.cfg.optimizer.process_priority,
                                    p,
                                    p.as_label(),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });
            setting_row(
                ui,
                pal,
                i18n::t(lang, Key::UseDedicatedGpu),
                Some(i18n::t(lang, Key::UseDedicatedGpuTip)),
                |ui| {
                    changed |= ui
                        .checkbox(&mut self.cfg.optimizer.high_performance_gpu, "")
                        .changed();
                },
            );
            if eff_cpu == CpuProfile::IntelHybrid {
                setting_row(ui, pal, i18n::t(lang, Key::PreferFastCores), None, |ui| {
                    changed |= ui
                        .checkbox(&mut self.cfg.optimizer.intel_pcore_affinity, "")
                        .changed();
                });
            }
            if eff_gpu == GpuProfile::IntelDiscreteOrIgpu || self.hw.has_intel_igpu_only {
                ui.horizontal(|ui| {
                    if outline_button(ui, i18n::t(lang, Key::ApplyIntelPreset), true, pal)
                        .clicked()
                    {
                        self.cfg.flags = hardware::intel_igpu_flag_preset();
                        changed = true;
                        self.set_status("applied Intel iGPU flag preset", StatusLevel::Ok);
                    }
                    status_pill(ui, i18n::t(lang, Key::BadgeSafe), pal.ok);
                });
                ui.add_space(SPACING_S);
            }
            ui.horizontal(|ui| {
                if outline_button(
                    ui,
                    format!("{}  {}", ph::ARROW_SQUARE_OUT, i18n::t(lang, Key::OpenDriverApp)),
                    true,
                    pal,
                )
                .clicked()
                {
                    match hardware::open_driver_app(eff_gpu) {
                        Ok(msg) => self.set_status(msg, StatusLevel::Ok),
                        Err(e) => self.set_status(e, StatusLevel::Warn),
                    }
                }
            });
            ui.add_space(SPACING_S);
            for item in hardware::cpu_checklist(eff_cpu) {
                ui.label(
                    RichText::new(format!("CPU  {item}"))
                        .font(FontId::monospace(10.5))
                        .color(pal.muted),
                );
            }
            for item in hardware::gpu_checklist(eff_gpu, self.cfg.optimizer.monitor_refresh_hz) {
                ui.label(
                    RichText::new(format!("GPU  {item}"))
                        .font(FontId::monospace(10.5))
                        .color(pal.muted),
                );
            }
        });

        // ── Framerate cap tuner ────────────────────────────────────────────
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::PerfFpsTuner), pal);
        let live_cap = self.xml_vault.as_ref().and_then(|v| v.framerate_cap);
        let xml_exists = self.xml_vault.as_ref().is_some_and(|v| v.exists);
        let running = self.roblox_running;
        panel_box(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::t(lang, Key::PerfFpsInGame))
                        .font(FontId::monospace(10.5))
                        .color(pal.muted),
                );
                ui.add_space(SPACING_S);
                ui.label(
                    RichText::new(
                        live_cap
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "—".into()),
                    )
                    .font(FontId::monospace(12.0))
                    .color(pal.accent),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if running {
                        status_pill(
                            ui,
                            &format!("{} {}", ph::LOCK, i18n::t(lang, Key::PerfFpsLocked)),
                            pal.accent,
                        );
                    }
                });
            });
            ui.add_space(SPACING_S);
            ui.horizontal_wrapped(|ui| {
                for cap in optimizer::FPS_CAP_PRESETS {
                    let active = self.fps_cap_value == cap;
                    let label = if cap == optimizer::FPS_CAP_UNCAPPED {
                        i18n::t(lang, Key::PerfUncapped).to_string()
                    } else {
                        cap.to_string()
                    };
                    let resp = ui.add_enabled(
                        !running && xml_exists,
                        Button::new(
                            RichText::new(label)
                                .font(FontId::monospace(12.0))
                                .color(if active { pal.text } else { pal.muted }),
                        )
                        .fill(if active { pal.surface_alt } else { pal.bg })
                        .stroke(Stroke::new(1.0, if active { pal.accent } else { pal.border }))
                        .corner_radius(RADIUS)
                        .min_size(egui::vec2(84.0, 30.0)),
                    );
                    if resp.clicked() {
                        self.fps_cap_value = cap;
                    }
                    ui.add_space(6.0);
                }
                ui.add_space(SPACING_S);
                ui.add_enabled(
                    !running,
                    egui::DragValue::new(&mut self.fps_cap_value)
                        .range(30..=1000)
                        .speed(1),
                )
                .on_hover_text(i18n::t(lang, Key::FpsLimit));
                ui.add_space(SPACING_S);
                if accent_button(
                    ui,
                    format!("{}  {}", ph::GAUGE, i18n::t(lang, Key::PerfApplyFps)),
                    !running && xml_exists,
                    pal,
                )
                .clicked()
                {
                    let path = self.xml_vault.as_ref().map(|v| v.xml_path.clone());
                    if let Some(path) = path {
                        match optimizer::write_fps_cap(&path, self.fps_cap_value, running) {
                            Ok(_changed) => {
                                self.cfg.optimizer.fps_cap = Some(self.fps_cap_value);
                                self.fps_cap_enabled = true;
                                self.xml_vault = cleaner::inspect_xml_vault().ok();
                                self.save_config();
                                self.set_status_key(Key::PerfFpsSaved, StatusLevel::Ok);
                            }
                            Err(e) => self.set_status(e, StatusLevel::Err),
                        }
                    }
                }
            });
            ui.add_space(SPACING_S);
            if self.fps_cap_value > 240 {
                status_pill(ui, i18n::t(lang, Key::HighFpsWarning), pal.accent);
                ui.add_space(4.0);
            }
            ui.label(
                RichText::new(i18n::t(lang, Key::PerfFpsNote))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
        });

        // ── Display & Responsiveness ──────────────────────────────────────
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::PerfDisplay), pal);
        let borderless_locked = self.cfg.watcher.server_region_toast;
        panel_box(ui, pal, |ui| {
            setting_row(
                ui,
                pal,
                i18n::t(lang, Key::ReduceDisplayLag),
                Some(i18n::t(lang, Key::ReduceDisplayLagTip)),
                |ui| {
                    if borderless_locked {
                        status_pill(
                            ui,
                            &format!("{} {}", ph::LOCK, i18n::t(lang, Key::PerfBorderlessLocked)),
                            pal.accent,
                        );
                    } else {
                        changed |= ui
                            .checkbox(&mut self.cfg.optimizer.disable_fullscreen_optimizations, "")
                            .changed();
                    }
                },
            );
            if borderless_locked {
                status_pill(ui, i18n::t(lang, Key::PerfBorderlessHint), pal.accent);
                ui.add_space(SPACING_S);
            }
            let dpi_on = self.dpi_override_enabled();
            let mut dpi_new = dpi_on;
            setting_row(
                ui,
                pal,
                i18n::t(lang, Key::PerfDpiOverride),
                Some(i18n::t(lang, Key::PerfDpiNote)),
                |ui| {
                    ui.checkbox(&mut dpi_new, "");
                },
            );
            if dpi_new != dpi_on {
                self.set_dpi_override(dpi_new);
            }
            ui.label(
                RichText::new(i18n::t(lang, Key::PerfDpiNote))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
        });

        // ── Safe allowlisted engine tweaks (collapsed: raw flags are technical) ──
        ui.add_space(SPACING_L);
        egui::CollapsingHeader::new(
            RichText::new(format!(
                "{} ({})",
                i18n::t(lang, Key::SecSafeTweaks),
                self.allowlist.source.label()
            ))
            .font(FontId::monospace(10.5))
            .color(pal.muted),
        )
        .id_salt("safe_tweaks")
        .default_open(false)
        .show(ui, |ui| {
        panel_box(ui, pal, |ui| {
            ui.horizontal(|ui| {
                status_pill(ui, i18n::t(lang, Key::BadgeSafe), pal.ok);
                ui.label(
                    RichText::new(i18n::t(lang, Key::SafeTweaksDesc))
                        .font(FontId::monospace(10.5))
                        .color(pal.muted),
                );
            });
            ui.add_space(6.0);
            let keys: Vec<String> = self.allowlist.iter().map(str::to_string).collect();
            for key in keys {
                let mut enabled = self.cfg.flags.contains_key(&key);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut enabled, "").changed() {
                        if enabled {
                            let default_val = if key.starts_with("DFFlag") || key.starts_with("FFlag")
                            {
                                FlagValue::Bool(true)
                            } else if key == "FIntGrassMovementReducedMotionFactor" {
                                FlagValue::Int(0)
                            } else {
                                FlagValue::Int(250)
                            };
                            self.cfg.flags.insert(key.clone(), default_val);
                        } else {
                            self.cfg.flags.remove(&key);
                        }
                        changed = true;
                    }
                    ui.label(
                        RichText::new(&key)
                            .font(FontId::monospace(11.5))
                            .color(if enabled { pal.text } else { pal.muted }),
                    );
                    if let Some(FlagValue::Int(val)) = self.cfg.flags.get_mut(&key) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::DragValue::new(val).range(0..=10000)).changed() {
                                changed = true;
                            }
                        });
                    }
                });
            }
        });
        });

        if changed {
            self.save_config();
        }

        // ── Advanced tools (import preview, checker, log verification) ────
        ui.add_space(SPACING_L);
        egui::CollapsingHeader::new(
            RichText::new(i18n::t(lang, Key::AdvancedTools))
                .font(FontId::monospace(10.5))
                .color(pal.muted),
        )
        .id_salt("advanced_tools")
        .default_open(false)
        .show(ui, |ui| {
        section_header(ui, i18n::t(lang, Key::SecImportTweaks), pal);
        panel_box(ui, pal, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.import_buf)
                    .hint_text("{\"DFIntCSGLevelOfDetailSwitchingDistance\": 250}")
                    .font(FontId::monospace(11.0))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            if let Some(err) = &self.import_err {
                ui.label(
                    RichText::new(err)
                        .font(FontId::monospace(10.5))
                        .color(pal.err),
                );
            }
            if !self.import_buf.trim().is_empty() {
                match cleaner::parse_flags_import(&self.import_buf) {
                    Ok(parsed) => {
                        self.import_err = None;
                        let mut allowed_count = 0usize;
                        for (k, v) in &parsed {
                            let chk = flags::check_flag(k, v, &self.allowlist);
                            let old = self
                                .cfg
                                .flags
                                .get(k)
                                .map(|x| x.to_string())
                                .unwrap_or_else(|| "unset".into());
                            let c = match chk {
                                FlagCheckResult::Allowed { .. } => {
                                    allowed_count += 1;
                                    pal.ok
                                }
                                FlagCheckResult::Blocked { .. } => pal.err,
                                FlagCheckResult::Invalid { .. } => pal.accent,
                            };
                            ui.label(
                                RichText::new(format!("[{}] {k}: {old} -> {v}", chk.badge()))
                                    .font(FontId::monospace(10.5))
                                    .color(c),
                            );
                        }
                        ui.add_space(6.0);
                        if accent_button(
                            ui,
                            format!("{} ({allowed_count})", i18n::t(lang, Key::ApplyTweaks)),
                            allowed_count > 0,
                            pal,
                        )
                        .clicked()
                        {
                            for (k, v) in parsed {
                                if matches!(
                                    flags::check_flag(&k, &v, &self.allowlist),
                                    FlagCheckResult::Allowed { .. }
                                ) {
                                    self.cfg.flags.insert(k, v);
                                }
                            }
                            self.save_config();
                            self.import_buf.clear();
                        }
                    }
                    Err(e) => {
                        self.import_err = Some(e);
                    }
                }
            }
        });

        // ── Safe tweaks checker + log verification ────────────────────────
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::SecTweaksChecker), pal);
        panel_box(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.test_flag_key)
                        .hint_text("FlagName")
                        .font(FontId::monospace(11.5))
                        .desired_width(320.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.test_flag_val)
                        .hint_text("value")
                        .font(FontId::monospace(11.5))
                        .desired_width(90.0),
                );
                let result = flags::check_flag_raw(
                    &self.test_flag_key,
                    &self.test_flag_val,
                    &self.allowlist,
                );
                let badge_color = match result {
                    FlagCheckResult::Allowed { .. } => pal.ok,
                    FlagCheckResult::Blocked { .. } => pal.err,
                    FlagCheckResult::Invalid { .. } => pal.accent,
                };
                status_pill(ui, result.badge(), badge_color);
            });
            let result =
                flags::check_flag_raw(&self.test_flag_key, &self.test_flag_val, &self.allowlist);
            ui.add_space(4.0);
            ui.label(
                RichText::new(result.reason())
                    .font(FontId::monospace(11.0))
                    .color(pal.muted),
            );
        });

        ui.add_space(SPACING_L);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(i18n::t(lang, Key::SecTweaksChecker))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(
                    ui,
                    format!("{}  {}", ph::MAGNIFYING_GLASS, i18n::t(lang, Key::VerifyLastLog)),
                    true,
                    pal,
                )
                .clicked()
                {
                    match flags::verify_flags_from_latest_log(&self.cfg.flags, &self.allowlist) {
                        Ok(rep) => {
                            self.set_status(
                                format!(
                                    "log checked: {} ok, {} rejected",
                                    rep.accepted.len(),
                                    rep.rejected.len()
                                ),
                                if rep.rejected.is_empty() {
                                    StatusLevel::Ok
                                } else {
                                    StatusLevel::Warn
                                },
                            );
                            self.log_verify = Some(rep);
                        }
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
            });
        });

        if let Some(rep) = self.log_verify.clone() {
            panel_box(ui, pal, |ui| {
                let name = rep
                    .log_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                kv_row(ui, "Log", &name, pal.muted, pal);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("ACCEPTED {}", rep.accepted.len()))
                            .font(FontId::monospace(11.0))
                            .color(pal.ok),
                    );
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new(format!("REJECTED {}", rep.rejected.len()))
                            .font(FontId::monospace(11.0))
                            .color(if rep.rejected.is_empty() {
                                pal.muted
                            } else {
                                pal.err
                            }),
                    );
                });
                for (k, snippet) in &rep.rejected {
                    ui.label(
                        RichText::new(format!("{} {k}: {snippet}", ph::X_CIRCLE))
                            .font(FontId::monospace(10.5))
                            .color(pal.err),
                    );
                }
                for w in &rep.other_warnings {
                    ui.label(
                        RichText::new(format!("{} {w}", ph::WARNING))
                            .font(FontId::monospace(10.5))
                            .color(pal.accent),
                    );
                }
            });
        }
        });
    }

    // ── NETWORK ────────────────────────────────────────────────────────────────
    fn ui_network(&mut self, ui: &mut Ui, _ctx: &egui::Context, pal: &UiPalette) {
        let lang = self.cfg.language;
        let mut changed = false;

        // Server region popup + preferred region + test popup
        section_header(ui, i18n::t(lang, Key::SecServerPopup), pal);
        panel_box(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::t(lang, Key::WatchStatusLabel))
                        .font(FontId::monospace(10.5))
                        .color(pal.muted),
                );
                ui.add_space(SPACING_S);
                let st = self.watcher_status.clone();
                let _ = watcher_pill(ui, pal, lang, st.as_ref());
            });
            ui.add_space(SPACING_S);
            setting_row(
                ui,
                pal,
                i18n::t(lang, Key::ShowServerPopup),
                Some(i18n::t(lang, Key::ShowServerPopupTip)),
                |ui| {
                    let was_on = self.cfg.watcher.server_region_toast;
                    if ui
                        .checkbox(&mut self.cfg.watcher.server_region_toast, "")
                        .changed()
                    {
                        changed = true;
                        if !was_on && self.cfg.watcher.server_region_toast {
                            // Borderless guard: keep Fullscreen Optimizations ON and lock
                            // "Reduce Display Lag" off while server popups are enabled.
                            self.cfg.enforce_borderless_guard();
                            if let Some(inst) = &self.install {
                                let _ = optimizer::strip_fullscreen_optimization_override(
                                    &inst.exe_path,
                                );
                            }
                        }
                    }
                },
            );
            if self.cfg.watcher.server_region_toast {
                status_pill(ui, i18n::t(lang, Key::PerfBorderlessHint), pal.accent);
                ui.add_space(SPACING_S);
            }
            setting_row(
                ui,
                pal,
                i18n::t(lang, Key::MutePopupSound),
                None,
                |ui| {
                    changed |= ui
                        .checkbox(&mut self.cfg.watcher.silent_toast, "")
                        .changed();
                },
            );
            setting_row(ui, pal, i18n::t(lang, Key::HomeRegion), None, |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.cfg.watcher.preferred_region)
                            .hint_text("e.g. Singapore, Dallas")
                            .font(FontId::monospace(11.5))
                            .desired_width(190.0),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                for region in [
                    "Singapore", "Tokyo", "Frankfurt", "Dallas", "Ashburn", "London", "Sao Paulo",
                ] {
                    let active = self.cfg.watcher.preferred_region.eq_ignore_ascii_case(region);
                    if chip_button(ui, region, active, pal).clicked() {
                        self.cfg.watcher.preferred_region = region.to_string();
                        changed = true;
                    }
                    ui.add_space(6.0);
                }
            });
            ui.add_space(SPACING_S);
            setting_row(
                ui,
                pal,
                i18n::t(lang, Key::OnlineRegionLookup),
                None,
                |ui| {
                    changed |= ui
                        .checkbox(&mut self.cfg.watcher.ipinfo_fallback, "")
                        .changed();
                },
            );
            ui.horizontal(|ui| {
                if outline_button(
                    ui,
                    format!("{}  {}", ph::PULSE, i18n::t(lang, Key::NetTestPopup)),
                    true,
                    pal,
                )
                .clicked()
                {
                    match watcher::show_test_toast(lang, &self.cfg.watcher) {
                        Ok(backend) => {
                            watcher::append_watcher_log(
                                &self.config_path,
                                &format!("test toast dispatched via {backend}"),
                            );
                            watcher::write_status(
                                &self.config_path,
                                "matched",
                                "test server popup dispatched",
                                "",
                                backend,
                            );
                            self.watcher_status = watcher::read_status(&self.config_path);
                            self.set_status(format!("test toast shown ({backend})"), StatusLevel::Ok);
                        }
                        Err(e) => {
                            watcher::append_watcher_log(
                                &self.config_path,
                                &format!("test toast FAILED: {e}"),
                            );
                            watcher::write_status(&self.config_path, "error", &e, "", "");
                            self.watcher_status = watcher::read_status(&self.config_path);
                            self.set_status(e, StatusLevel::Err);
                        }
                    }
                }
            });
            // Windows readiness checklist (kept inside the same card to avoid extra chrome)
            ui.add_space(SPACING_S);
            ui.separator();
            ui.add_space(SPACING_S);
            ui.label(
                RichText::new(i18n::t(lang, Key::NetReadiness))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
            ui.add_space(4.0);
            checklist_row(
                ui,
                pal,
                self.cfg.watcher.server_region_toast
                    && !self.cfg.optimizer.disable_fullscreen_optimizations,
                i18n::t(lang, Key::NetCheckBorderless),
            );
            checklist_row(ui, pal, true, i18n::t(lang, Key::NetCheckToasts));
            checklist_row(ui, pal, true, i18n::t(lang, Key::NetCheckLocal));
            // Watcher log tail, tucked behind a collapsible
            egui::CollapsingHeader::new(
                RichText::new(i18n::t(lang, Key::WatchLog))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            )
            .id_salt("watcher_log_tail")
            .default_open(false)
            .show(ui, |ui| {
                let lines = watcher::tail_watcher_log(&self.config_path, 30);
                if lines.is_empty() {
                    ui.label(
                        RichText::new(i18n::t(lang, Key::None))
                            .font(FontId::monospace(10.5))
                            .color(pal.muted),
                    );
                } else {
                    for line in lines {
                        ui.label(
                            RichText::new(line)
                                .font(FontId::monospace(10.0))
                                .color(pal.muted),
                        );
                    }
                }
            });
        });

        if changed {
            self.save_config();
        }

        // Session history & quick rejoin (capped at 20 entries, local only)
        ui.add_space(SPACING_L);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(i18n::t(lang, Key::NetHistory))
                    .font(FontId::monospace(10.5))
                    .color(pal.muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(
                    ui,
                    format!("{}  {}", ph::TRASH, i18n::t(lang, Key::NetClearHistory)),
                    !self.history.entries.is_empty(),
                    pal,
                )
                .clicked()
                {
                    match SessionHistory::clear(&self.config_path) {
                        Ok(()) => {
                            self.history = SessionHistory::default();
                            self.set_status_key(Key::NetHistoryCleared, StatusLevel::Ok);
                        }
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
                ui.add_space(SPACING_S);
                if outline_button(
                    ui,
                    format!("{}  {}", ph::ARROWS_CLOCKWISE, i18n::t(lang, Key::NetRefreshHistory)),
                    true,
                    pal,
                )
                .clicked()
                {
                    self.history = SessionHistory::load(&self.config_path);
                    self.last_history_poll = Instant::now();
                }
            });
        });
        ui.add_space(6.0);

        // Search / filter bar (region, place ID, or IP)
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.history_filter)
                    .hint_text(i18n::t(lang, Key::HistoryFilterHint))
                    .font(FontId::monospace(11.0))
                    .desired_width(300.0),
            )
            .on_hover_text(i18n::t(lang, Key::HistoryFilterHint));
            if !self.history_filter.is_empty() {
                ui.add_space(6.0);
                let clear = ui
                    .add(
                        Button::new(
                            RichText::new(ph::X)
                                .font(FontId::proportional(12.0))
                                .color(pal.text),
                        )
                        .fill(pal.surface_alt)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(RADIUS)
                        .min_size(egui::vec2(28.0, 26.0)),
                    )
                    .on_hover_text(i18n::t(lang, Key::None));
                clear.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::t(lang, Key::None))
                });
                if clear.clicked() {
                    self.history_filter.clear();
                }
            }
        });
        ui.add_space(6.0);

        panel_box(ui, pal, |ui| {
            let all: Vec<SessionEntry> =
                self.history.recent(history::MAX_SESSION_ENTRIES).into_iter().cloned().collect();
            if all.is_empty() {
                ui.label(
                    RichText::new(i18n::t(lang, Key::NetHistoryEmpty))
                        .font(FontId::monospace(11.0))
                        .color(pal.muted),
                );
                return;
            }
            let entries = history::filter_sessions(&all, &self.history_filter);
            if entries.is_empty() {
                ui.label(
                    RichText::new(i18n::t(lang, Key::HistoryNoMatch))
                        .font(FontId::monospace(11.0))
                        .color(pal.muted),
                );
                return;
            }
            let widths = [140.0_f32, 92.0, 130.0, 124.0, 70.0, 150.0];
            TableBuilder::new(ui)
                .striped(true)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(widths[0]))
                .column(Column::exact(widths[1]))
                .column(Column::remainder().at_least(100.0))
                .column(Column::exact(widths[3]))
                .column(Column::exact(widths[4]))
                .column(Column::exact(widths[5]))
                .header(22.0, |mut header| {
                    for key in [
                        Key::NetColTime,
                        Key::NetColPlace,
                        Key::NetColRegion,
                        Key::NetColServer,
                        Key::NetColDuration,
                        Key::NetColActions,
                    ] {
                        header.col(|ui| {
                            ui.label(
                                RichText::new(i18n::t(lang, key))
                                    .font(FontId::monospace(10.5))
                                    .color(pal.muted),
                            );
                        });
                    }
                })
                .body(|body| {
                    body.rows(26.0, entries.len(), |mut row| {
                        let idx = row.index();
                        let entry = &entries[idx];
                        row.col(|ui| {
                            ui.label(
                                RichText::new(history::format_utc(entry.timestamp_unix))
                                    .font(FontId::monospace(11.0))
                                    .color(pal.muted),
                            );
                        });
                        row.col(|ui| {
                            ui.label(
                                RichText::new(
                                    entry
                                        .place_id
                                        .map(|p| p.to_string())
                                        .unwrap_or_else(|| "—".into()),
                                )
                                .font(FontId::monospace(11.0))
                                .color(pal.text),
                            );
                        });
                        row.col(|ui| {
                            ui.label(
                                RichText::new(&entry.region)
                                    .font(FontId::monospace(11.0))
                                    .color(pal.text),
                            );
                        });
                        row.col(|ui| {
                            ui.label(
                                RichText::new(&entry.ip)
                                    .font(FontId::monospace(11.0))
                                    .color(pal.text),
                            );
                        });
                        row.col(|ui| {
                            ui.label(
                                RichText::new(history::format_duration(entry.duration_secs))
                                    .font(FontId::monospace(11.0))
                                    .color(pal.muted),
                            );
                        });
                        row.col(|ui| {
                            ui.horizontal(|ui| {
                                let place = entry.place_id;
                                let copy_tip = i18n::t(lang, Key::NetCopyLink);
                                let copy = ui
                                    .add_enabled(
                                        place.is_some(),
                                        Button::new(
                                            RichText::new(ph::COPY)
                                                .font(FontId::proportional(12.0))
                                                .color(pal.text),
                                        )
                                        .fill(pal.surface_alt)
                                        .stroke(Stroke::new(1.0, pal.border))
                                        .corner_radius(RADIUS)
                                        .min_size(egui::vec2(28.0, 22.0)),
                                    )
                                    .on_hover_text(copy_tip)
                                    .on_disabled_hover_text(copy_tip);
                                copy.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        place.is_some(),
                                        copy_tip,
                                    )
                                });
                                if copy.clicked()
                                    && let Some(pid) = place
                                {
                                    ui.ctx().copy_text(SessionHistory::rejoin_url(pid));
                                    self.set_status_key(Key::NetLinkCopied, StatusLevel::Ok);
                                }
                                if outline_button(
                                    ui,
                                    format!("{}  {}", ph::PLAY, i18n::t(lang, Key::NetRejoin)),
                                    place.is_some() && self.install.is_some(),
                                    pal,
                                )
                                .clicked()
                                    && let Some(pid) = place
                                {
                                    self.execute_launch(false, &[SessionHistory::rejoin_url(pid)]);
                                }
                            });
                        });
                    });
                });
        });
    }

    // ── STORAGE & SETTINGS ─────────────────────────────────────────────────────
    fn ui_storage(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &UiPalette) {
        let lang = self.cfg.language;

        // Temp & cache cleaner
        section_header(ui, i18n::t(lang, Key::StoreCleaner), pal);
        panel_box(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::t(lang, Key::OlderThanDays))
                        .color(pal.muted)
                        .size(12.0),
                );
                if ui
                    .add(egui::DragValue::new(&mut self.cfg.cleaner.min_age_days).range(0..=365))
                    .changed()
                {
                    self.save_config();
                    self.clean_targets = cleaner::scan_clean_targets(self.cfg.cleaner.min_age_days);
                }
                ui.add_space(SPACING_S);
                if outline_button(ui, i18n::t(lang, Key::Rescan), true, pal).clicked() {
                    self.clean_targets = cleaner::scan_clean_targets(self.cfg.cleaner.min_age_days);
                }
                ui.add_space(SPACING_S);
                if accent_button(
                    ui,
                    format!("{}  {}", ph::BROOM, i18n::t(lang, Key::CleanFiles)),
                    !self.clean_targets.is_empty(),
                    pal,
                )
                .clicked()
                {
                    let rep = cleaner::run_cleanup(self.cfg.cleaner.min_age_days, false);
                    let msg = format!(
                        "cleaned {} file(s), {} dir(s), freed {}",
                        rep.removed_files,
                        rep.removed_dirs,
                        cleaner::format_bytes(rep.freed_bytes)
                    );
                    self.clean_status = Some(msg.clone());
                    self.clean_targets = cleaner::scan_clean_targets(self.cfg.cleaner.min_age_days);
                    StateLedger::record(&self.config_path, "clean", &msg);
                    self.ledger_count = StateLedger::load_count(&self.config_path);
                    self.set_status(msg, StatusLevel::Ok);
                }
            });
            ui.add_space(SPACING_S);
            let total_bytes: u64 = self.clean_targets.iter().map(|t| t.bytes).sum();
            for t in &self.clean_targets {
                kv_row(
                    ui,
                    &t.label,
                    &format!("{} file(s) · {}", t.files, cleaner::format_bytes(t.bytes)),
                    if t.bytes > 0 { pal.text } else { pal.muted },
                    pal,
                );
            }
            ui.add_space(4.0);
            kv_row(
                ui,
                i18n::t(lang, Key::TotalCleanable),
                &cleaner::format_bytes(total_bytes),
                pal.accent,
                pal,
            );
            if let Some(msg) = &self.clean_status {
                ui.label(
                    RichText::new(msg)
                        .font(FontId::monospace(10.5))
                        .color(pal.ok),
                );
            }
        });

        // Disk space saver: live cache + app log readout, one-click clean, folder shortcuts
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::StoreDiskSaver), pal);
        let cache_bytes: u64 = self.clean_targets.iter().map(|t| t.bytes).sum();
        panel_box(ui, pal, |ui| {
            kv_row(
                ui,
                i18n::t(lang, Key::StoreCacheSize),
                &cleaner::format_bytes(cache_bytes),
                pal.text,
                pal,
            );
            kv_row(
                ui,
                i18n::t(lang, Key::StoreLogSize),
                &cleaner::format_bytes(self.app_log_bytes),
                pal.text,
                pal,
            );
            ui.add_space(SPACING_S);
            ui.horizontal_wrapped(|ui| {
                if accent_button(
                    ui,
                    format!("{}  {}", ph::BROOM, i18n::t(lang, Key::StoreCleanCaches)),
                    !self.clean_targets.is_empty()
                        || self.app_log_bytes > cleaner::APP_LOG_KEEP_BYTES as u64,
                    pal,
                )
                .clicked()
                {
                    let (rep, log_freed) = cleaner::clean_caches_and_old_logs(
                        self.cfg.cleaner.min_age_days,
                        &self.config_path,
                    );
                    let total_freed = rep.freed_bytes + log_freed;
                    let msg = format!(
                        "cleaned {} file(s), {} dir(s), freed {}",
                        rep.removed_files,
                        rep.removed_dirs,
                        cleaner::format_bytes(total_freed)
                    );
                    self.clean_status = Some(msg.clone());
                    self.clean_targets =
                        cleaner::scan_clean_targets(self.cfg.cleaner.min_age_days);
                    self.app_log_bytes = cleaner::app_log_bytes(&self.config_path);
                    StateLedger::record(&self.config_path, "clean_caches", &msg);
                    self.ledger_count = StateLedger::load_count(&self.config_path);
                    self.set_status(msg, StatusLevel::Ok);
                }
                let logs_dir = self
                    .config_path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("."));
                if outline_button(
                    ui,
                    format!("{}  {}", ph::FOLDER_OPEN, i18n::t(lang, Key::StoreOpenLogs)),
                    true,
                    pal,
                )
                .clicked()
                {
                    match roblox::open_folder(&logs_dir) {
                        Ok(()) => self.set_status("opened logs folder", StatusLevel::Ok),
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
                if outline_button(
                    ui,
                    format!("{}  {}", ph::FOLDER_OPEN, i18n::t(lang, Key::StoreOpenRoblox)),
                    true,
                    pal,
                )
                .clicked()
                {
                    match roblox::roblox_root_dir() {
                        Ok(root) => match roblox::open_folder(&root) {
                            Ok(()) => self.set_status("opened Roblox folder", StatusLevel::Ok),
                            Err(e) => self.set_status(e, StatusLevel::Err),
                        },
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
            });
        });

        // XML vault backup / restore
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::StoreVault), pal);
        let vault = self.xml_vault.clone();
        panel_box(ui, pal, |ui| {
            if let Some(v) = &vault {
                kv_row(
                    ui,
                    i18n::t(lang, Key::SettingsStatus),
                    if v.exists {
                        i18n::t(lang, Key::Present)
                    } else {
                        i18n::t(lang, Key::Missing)
                    },
                    if v.exists { pal.ok } else { pal.err },
                    pal,
                );
                kv_row(
                    ui,
                    i18n::t(lang, Key::BackupStatus),
                    if v.backup_exists {
                        i18n::t(lang, Key::Saved)
                    } else {
                        i18n::t(lang, Key::None)
                    },
                    if v.backup_exists { pal.ok } else { pal.muted },
                    pal,
                );
                if v.reset_detected {
                    ui.add_space(4.0);
                    status_pill(ui, i18n::t(lang, Key::ResetDetected), pal.err);
                }
                ui.add_space(SPACING_S);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(i18n::t(lang, Key::GameVolume))
                            .color(pal.muted)
                            .size(12.0),
                    );
                    ui.add(egui::Slider::new(&mut self.master_volume, 0.0..=1.0).fixed_decimals(2));
                    if outline_button(ui, i18n::t(lang, Key::SaveVolume), v.exists, pal).clicked() {
                        match cleaner::set_master_volume(self.master_volume) {
                            Ok(true) => {
                                self.xml_vault = cleaner::inspect_xml_vault().ok();
                                self.set_status("MasterVolume updated", StatusLevel::Ok);
                            }
                            Ok(false) => {
                                self.set_status("MasterVolume unchanged", StatusLevel::Neutral)
                            }
                            Err(e) => self.set_status(e, StatusLevel::Err),
                        }
                    }
                });
                ui.add_space(SPACING_S);
                ui.horizontal(|ui| {
                    if outline_button(ui, i18n::t(lang, Key::BackupNow), v.exists, pal).clicked() {
                        match cleaner::backup_xml_vault() {
                            Ok(_) => {
                                self.xml_vault = cleaner::inspect_xml_vault().ok();
                                self.set_status("XML vault backed up", StatusLevel::Ok);
                            }
                            Err(e) => self.set_status(e, StatusLevel::Err),
                        }
                    }
                    ui.add_space(SPACING_S);
                    if accent_button(
                        ui,
                        i18n::t(lang, Key::RestoreBackup),
                        v.backup_exists,
                        pal,
                    )
                    .clicked()
                    {
                        match cleaner::restore_xml_vault() {
                            Ok(()) => {
                                self.xml_vault = cleaner::inspect_xml_vault().ok();
                                self.master_volume = self
                                    .xml_vault
                                    .as_ref()
                                    .and_then(|x| x.master_volume)
                                    .unwrap_or(self.master_volume);
                                self.set_status("restored XML from .bak", StatusLevel::Ok);
                            }
                            Err(e) => self.set_status(e, StatusLevel::Err),
                        }
                    }
                });
                ui.add_space(SPACING_S);
                egui::CollapsingHeader::new(
                    RichText::new(i18n::t(lang, Key::StoreFileDetails))
                        .font(FontId::monospace(10.5))
                        .color(pal.muted),
                )
                .id_salt("xml_vault_details")
                .default_open(false)
                .show(ui, |ui| {
                    kv_row(ui, "XML", &v.xml_path.display().to_string(), pal.muted, pal);
                    kv_row(ui, "BAK", &v.backup_path.display().to_string(), pal.muted, pal);
                    kv_row(
                        ui,
                        "FramerateCap",
                        &v.framerate_cap
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "—".into()),
                        pal.text,
                        pal,
                    );
                });
            } else {
                ui.label(
                    RichText::new("Roblox directory unavailable")
                        .font(FontId::monospace(11.0))
                        .color(pal.muted),
                );
            }
        });

        // Custom assets (mods)
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::SecCustomAssets), pal);
        let mods_dir = self.cfg.resolve_mods_dir(&self.config_path);
        panel_box(ui, pal, |ui| {
            if ui
                .checkbox(&mut self.cfg.mods.enabled, i18n::t(lang, Key::UseCustomAssets))
                .changed()
            {
                self.save_config();
            }
            ui.add_space(SPACING_S);
            egui::Grid::new("mods_meta")
                .num_columns(2)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    kv_grid_row(
                        ui,
                        i18n::t(lang, Key::FilesCount),
                        &self.mod_count.to_string(),
                        pal.text,
                        pal,
                    );
                    kv_grid_row(
                        ui,
                        i18n::t(lang, Key::ModsFolder),
                        &mods_dir.display().to_string(),
                        pal.muted,
                        pal,
                    );
                    let target = self
                        .install
                        .as_ref()
                        .map(|i| i.version_name())
                        .unwrap_or_else(|| i18n::t(lang, Key::Missing).into());
                    kv_grid_row(ui, i18n::t(lang, Key::SecTarget), &target, pal.muted, pal);
                });
            ui.add_space(SPACING_S);
            ui.horizontal_wrapped(|ui| {
                if accent_button(
                    ui,
                    format!("{}  {}", ph::FOLDER_OPEN, i18n::t(lang, Key::OpenModsFolder)),
                    true,
                    pal,
                )
                .clicked()
                {
                    match roblox::open_folder(&mods_dir) {
                        Ok(()) => self.set_status("opened mods folder", StatusLevel::Ok),
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
                ui.add_space(SPACING_S);
                if outline_button(
                    ui,
                    format!("{}  {}", ph::ARROWS_CLOCKWISE, i18n::t(lang, Key::SyncNow)),
                    self.install.is_some(),
                    pal,
                )
                .clicked()
                    && let Some(inst) = &self.install
                {
                    match mods::mirror_mods(&mods_dir, &inst.version_dir, false) {
                        Ok(rep) => {
                            self.mod_count = mods::count_mod_files(&mods_dir);
                            self.set_status(
                                format!("synced: {} copied, {} current", rep.copied, rep.skipped),
                                StatusLevel::Ok,
                            );
                        }
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
                ui.add_space(SPACING_S);
                if outline_button(ui, i18n::t(lang, Key::Refresh), true, pal).clicked() {
                    self.mod_count = mods::count_mod_files(&mods_dir);
                    self.set_status(format!("{} mod file(s)", self.mod_count), StatusLevel::Neutral);
                }
            });
        });

        // App preferences
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::StorePrefs), pal);
        panel_box(ui, pal, |ui| {
            setting_row(ui, pal, i18n::t(lang, Key::SecLanguage), None, |ui| {
                let mut curr_lang = self.cfg.language;
                egui::ComboBox::from_id_salt("prefs_language_select")
                    .selected_text(curr_lang.as_label())
                    .show_ui(ui, |ui| {
                        for l in Language::ALL {
                            if ui.selectable_value(&mut curr_lang, l, l.as_label()).changed() {
                                self.set_language(ctx, l);
                            }
                        }
                    });
            });
            setting_row(ui, pal, i18n::t(lang, Key::SecTheme), None, |ui| {
                ui.horizontal(|ui| {
                    if theme_pick_button(
                        ui,
                        format!("{}  {}", ph::MOON, i18n::t(lang, Key::ThemeDark)),
                        self.cfg.theme == ThemeMode::Dark,
                        pal,
                    )
                    .clicked()
                    {
                        self.set_theme(ctx, ThemeMode::Dark);
                    }
                    if theme_pick_button(
                        ui,
                        format!("{}  {}", ph::SUN, i18n::t(lang, Key::ThemeLight)),
                        self.cfg.theme == ThemeMode::Light,
                        pal,
                    )
                    .clicked()
                    {
                        self.set_theme(ctx, ThemeMode::Light);
                    }
                });
            });
            setting_row(ui, pal, i18n::t(lang, Key::UiAccent), None, |ui| {
                let mut accent = self.cfg.accent;
                egui::ComboBox::from_id_salt("prefs_accent_select")
                    .selected_text(accent.as_label())
                    .show_ui(ui, |ui| {
                        for value in AccentMode::ALL {
                            ui.selectable_value(&mut accent, value, value.as_label());
                        }
                    });
                if accent != self.cfg.accent {
                    self.cfg.accent = accent;
                    self.apply_ui_preferences(ctx);
                    self.save_config();
                }
            });
            setting_row(ui, pal, i18n::t(lang, Key::UiDensity), None, |ui| {
                let mut density = self.cfg.ui_density;
                egui::ComboBox::from_id_salt("prefs_density_select")
                    .selected_text(density.as_label())
                    .show_ui(ui, |ui| {
                        for value in crate::config::UiDensity::ALL {
                            ui.selectable_value(&mut density, value, value.as_label());
                        }
                    });
                if density != self.cfg.ui_density {
                    self.cfg.ui_density = density;
                    self.save_config();
                }
            });
            setting_row(ui, pal, i18n::t(lang, Key::UiScale), None, |ui| {
                let mut scale = self.cfg.clamped_ui_scale();
                if ui.add(egui::Slider::new(&mut scale, 0.9..=1.25).step_by(0.05).suffix("x")).changed() {
                    self.cfg.ui_scale = scale;
                    self.apply_ui_preferences(ctx);
                    self.save_config();
                }
            });
            setting_row(ui, pal, i18n::t(lang, Key::UiCrispBorders), None, |ui| {
                if ui.checkbox(&mut self.cfg.crisp_borders, "").changed() {
                    self.apply_ui_preferences(ctx);
                    self.save_config();
                }
            });
            setting_row(ui, pal, i18n::t(lang, Key::CloseToTray), None, |ui| {
                if ui.checkbox(&mut self.cfg.close_to_tray, "").changed() {
                    self.save_config();
                }
            });
            setting_row(ui, pal, i18n::t(lang, Key::StoreStartMinimized), None, |ui| {
                if ui
                    .checkbox(&mut self.cfg.launch_minimized_to_tray, "")
                    .changed()
                {
                    self.save_config();
                }
            });
            ui.add_space(SPACING_S);
            ui.horizontal_wrapped(|ui| {
                let reset_label = if self.reset_confirm {
                    i18n::t(lang, Key::StoreResetSafeConfirm)
                } else {
                    i18n::t(lang, Key::StoreResetSafe)
                };
                if outline_button(ui, reset_label, true, pal)
                    .on_hover_text(i18n::t(lang, Key::StoreResetSafeTip))
                    .clicked()
                {
                    if self.reset_confirm {
                        self.reset_confirm = false;
                        self.apply_safe_defaults();
                        self.xml_vault = cleaner::inspect_xml_vault().ok();
                    } else {
                        self.reset_confirm = true;
                    }
                }
                if self.reset_confirm {
                    ui.add_space(SPACING_S);
                    if outline_button(ui, i18n::t(lang, Key::Back), true, pal).clicked() {
                        self.reset_confirm = false;
                    }
                }
                ui.add_space(SPACING_S);
                if outline_button(
                    ui,
                    format!("{}  {}", ph::CLIPBOARD_TEXT, i18n::t(lang, Key::StoreCopyDiag)),
                    true,
                    pal,
                )
                .clicked()
                {
                    let text = self.diagnostics_text();
                    ctx.copy_text(text);
                    self.set_status_key(Key::StoreDiagCopied, StatusLevel::Ok);
                }
            });
        });

        // Safety & recovery
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::SecSafetyRecovery), pal);
        panel_box(ui, pal, |ui| {
            kv_row(
                ui,
                i18n::t(lang, Key::ActivityLog),
                &format!(
                    "{} ({} entries)",
                    StateLedger::path_for(&self.config_path).display(),
                    self.ledger_count
                ),
                pal.muted,
                pal,
            );
            ui.add_space(SPACING_S);
            ui.horizontal_wrapped(|ui| {
                if accent_button(
                    ui,
                    format!("{}  {}", ph::SHIELD_CHECK, i18n::t(lang, Key::ResetToDefaultRoblox)),
                    true,
                    pal,
                )
                .on_hover_text(i18n::t(lang, Key::ResetToDefaultRobloxTip))
                .clicked()
                {
                    match cleaner::apply_tos_safe_mode(&mut self.cfg, &self.config_path) {
                        Ok(notes) => {
                            self.uri_registered = roblox::is_protocol_handler_registered();
                            self.mod_count =
                                mods::count_mod_files(&self.cfg.resolve_mods_dir(&self.config_path));
                            self.ledger_count = StateLedger::load_count(&self.config_path);
                            self.set_status(notes.join(" | "), StatusLevel::Ok);
                        }
                        Err(e) => {
                            self.config_save_err = Some(e.clone());
                            self.set_status(e, StatusLevel::Err);
                        }
                    }
                }
                ui.add_space(SPACING_S);
                if outline_button(
                    ui,
                    format!("{}  {}", ph::SKULL, i18n::t(lang, Key::KillRoblox)),
                    true,
                    pal,
                )
                .clicked()
                {
                    match cleaner::kill_lingering_roblox() {
                        Ok(msg) => self.set_status(msg, StatusLevel::Ok),
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
                ui.add_space(SPACING_S);
                if outline_button(ui, i18n::t(lang, Key::ResetIntro), true, pal).clicked() {
                    self.cfg.first_run_complete = false;
                    self.onboarding_step = 0;
                    self.onboarding_register_uri = self.uri_registered;
                    self.save_config();
                }
            });
        });

        // Network diagnostics (kept here so the Network view stays focused)
        ui.add_space(SPACING_L);
        section_header(ui, i18n::t(lang, Key::SecConnectionTest), pal);
        ui.horizontal(|ui| {
            let label = if self.net_busy {
                format!("{}  {}", ph::ARROWS_CLOCKWISE, i18n::t(lang, Key::Testing))
            } else {
                format!("{}  {}", ph::PULSE, i18n::t(lang, Key::RunPingTest))
            };
            if accent_button(ui, label, !self.net_busy, pal).clicked() {
                self.start_network_test();
            }
            ui.add_space(SPACING_S);
            if outline_button(
                ui,
                format!("{}  {}", ph::ARROWS_CLOCKWISE, i18n::t(lang, Key::FlushDns)),
                !self.action_busy,
                pal,
            )
            .clicked()
            {
                self.spawn_net_action("flushing dns", network::flush_dns);
            }
        });
        ui.add_space(SPACING_S);
        let diag = self.net_diag.clone();
        if let Some(diag) = diag {
            panel_box(ui, pal, |ui| {
                probe_row(ui, &diag.www_roblox, pal);
                ui.add_space(6.0);
                probe_row(ui, &diag.assetgame, pal);
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                egui::Grid::new("net_meta")
                    .num_columns(2)
                    .spacing([24.0, 6.0])
                    .show(ui, |ui| {
                        let adapter_txt = diag
                            .adapter
                            .as_ref()
                            .map(|a| format!("{} ({})", a.name, a.link_speed))
                            .unwrap_or_else(|| i18n::t(lang, Key::NotFound).into());
                        kv_grid_row(ui, i18n::t(lang, Key::Adapter), &adapter_txt, pal.text, pal);
                        let tcp_color = if diag.tcp.autotuning_disabled {
                            pal.accent
                        } else {
                            pal.ok
                        };
                        kv_grid_row(
                            ui,
                            i18n::t(lang, Key::NetworkSpeed),
                            &diag.tcp.autotuning_level,
                            tcp_color,
                            pal,
                        );
                        kv_grid_row(ui, "RSS", &diag.tcp.rss_state, pal.text, pal);
                        let fw_txt = match diag.firewall_allowed {
                            Some(true) => "ALLOW RULE",
                            Some(false) => "NO RULE",
                            None => "N/A",
                        };
                        let fw_color = match diag.firewall_allowed {
                            Some(true) => pal.ok,
                            Some(false) | None => pal.muted,
                        };
                        kv_grid_row(ui, "Firewall Out", fw_txt, fw_color, pal);
                    });
            });
            if diag.tcp.autotuning_disabled {
                ui.add_space(SPACING_S);
                panel_box_border(ui, pal, pal.accent, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}  TCP auto-tuning is disabled", ph::WARNING))
                                .font(FontId::monospace(11.5))
                                .color(pal.accent),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if outline_button(ui, "Restore Normal", !self.action_busy, pal)
                                .clicked()
                            {
                                self.spawn_net_action(
                                    "restoring tcp auto-tuning",
                                    network::restore_tcp_autotuning,
                                );
                            }
                        });
                    });
                });
            }
            ui.add_space(SPACING_S);
            ui.horizontal_wrapped(|ui| {
                if let Some(adapter) = &diag.adapter {
                    let adapter_name = adapter.name.clone();
                    let backup_path = self.backup_path.clone();
                    if outline_button(ui, i18n::t(lang, Key::CloudflareDns), !self.action_busy, pal)
                        .clicked()
                    {
                        let a = adapter_name.clone();
                        let bp = backup_path.clone();
                        self.spawn_net_action("setting cloudflare dns", move || {
                            network::set_dns_preset(&a, DnsPreset::Cloudflare, &bp)
                        });
                    }
                    if outline_button(ui, i18n::t(lang, Key::GoogleDns), !self.action_busy, pal)
                        .clicked()
                    {
                        let a = adapter_name.clone();
                        let bp = backup_path.clone();
                        self.spawn_net_action("setting google dns", move || {
                            network::set_dns_preset(&a, DnsPreset::Google, &bp)
                        });
                    }
                    if outline_button(
                        ui,
                        format!(
                            "{}  {}",
                            ph::ARROW_COUNTER_CLOCKWISE,
                            i18n::t(lang, Key::ResetDns)
                        ),
                        !self.action_busy,
                        pal,
                    )
                    .on_hover_text(if diag.has_dns_backup {
                        i18n::t(lang, Key::ResetDns)
                    } else {
                        i18n::t(lang, Key::None)
                    })
                    .clicked()
                    {
                        let a = adapter_name.clone();
                        let bp = backup_path.clone();
                        self.spawn_net_action("reverting dns", move || {
                            network::revert_dns(&a, &bp)
                        });
                    }
                }
                let has_exe = self.install.is_some();
                if outline_button(
                    ui,
                    format!("{}  {}", ph::SHIELD_CHECK, i18n::t(lang, Key::AllowInFirewall)),
                    !self.action_busy && has_exe,
                    pal,
                )
                .clicked()
                    && let Some(inst) = &self.install
                {
                    let exe = inst.exe_path.clone();
                    self.spawn_net_action("adding firewall rule", move || {
                        network::add_firewall_allow_rule(&exe)
                    });
                }
                if outline_button(
                    ui,
                    format!("{}  {}", ph::X, i18n::t(lang, Key::RemoveFirewallRule)),
                    !self.action_busy,
                    pal,
                )
                .clicked()
                {
                    self.spawn_net_action(
                        "removing firewall rule",
                        network::remove_firewall_allow_rule,
                    );
                }
            });
        } else {
            panel_box(ui, pal, |ui| {
                ui.label(
                    RichText::new(i18n::t(lang, Key::NoPingData))
                        .font(FontId::monospace(11.5))
                        .color(pal.muted),
                );
            });
        }
    }
}

fn build_fonts(lang: Language) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

    // Runtime system-font fallback for Simplified Chinese (zero bundled font bloat).
    // Default egui fonts already include Latin + Cyrillic glyphs.
    if lang == Language::Zh {
        let candidates = [
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\simsun.ttc",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts.font_data.insert(
                    "win_cjk_fallback".to_owned(),
                    egui::FontData::from_owned(bytes).into(),
                );
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .push("win_cjk_fallback".to_owned());
                fonts
                    .families
                    .entry(egui::FontFamily::Monospace)
                    .or_default()
                    .push("win_cjk_fallback".to_owned());
                break;
            }
        }
    }

    fonts
}

fn update_font_fallback(ctx: &egui::Context, lang: Language) {
    ctx.set_fonts(build_fonts(lang));
}

fn init_fonts_and_theme(ctx: &egui::Context, cfg: &Config) {
    ctx.set_fonts(build_fonts(cfg.language));
    ctx.set_pixels_per_point(cfg.clamped_ui_scale());

    let dark_pal = UiPalette::for_config(ThemeMode::Dark, cfg.accent, cfg.crisp_borders);
    let light_pal = UiPalette::for_config(ThemeMode::Light, cfg.accent, cfg.crisp_borders);
    theme::apply_with(ctx, dark_pal.to_modern_palette(), light_pal.to_modern_palette());

    apply_swiss_geometry(
        ctx,
        egui::Theme::Dark,
        &dark_pal,
        Color32::from_rgb(0x0A, 0x0A, 0x0C),
        Color32::from_rgb(0x3A, 0x2D, 0x12),
    );
    apply_swiss_geometry(
        ctx,
        egui::Theme::Light,
        &light_pal,
        Color32::from_rgb(0xE8, 0xE8, 0xE4),
        Color32::from_rgb(0xF0, 0xDF, 0xBE),
    );
    apply_theme_preference(ctx, cfg.theme);
}

fn apply_theme_preference(ctx: &egui::Context, mode: ThemeMode) {
    match mode {
        ThemeMode::Dark => ctx.set_theme(ThemePreference::Dark),
        ThemeMode::Light => ctx.set_theme(ThemePreference::Light),
    }
}

fn apply_swiss_geometry(
    ctx: &egui::Context,
    theme: egui::Theme,
    pal: &UiPalette,
    extreme_bg: Color32,
    selection_bg: Color32,
) {
    ctx.style_mut_of(theme, |s| {
        s.visuals.window_corner_radius = RADIUS;
        s.visuals.menu_corner_radius = RADIUS;
        s.visuals.window_shadow = egui::Shadow::NONE;
        s.visuals.popup_shadow = egui::Shadow::NONE;
        s.visuals.panel_fill = pal.bg;
        s.visuals.extreme_bg_color = extreme_bg;
        s.visuals.selection.bg_fill = selection_bg;
        s.visuals.selection.stroke = Stroke::new(1.0, pal.accent);

        let w = &mut s.visuals.widgets;
        w.noninteractive.corner_radius = RADIUS;
        w.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
        w.inactive.corner_radius = RADIUS;
        w.inactive.bg_stroke = Stroke::new(1.0, pal.border);
        w.hovered.corner_radius = RADIUS;
        w.hovered.bg_stroke = Stroke::new(1.0, pal.border_strong);
        w.active.corner_radius = RADIUS;
        w.active.bg_stroke = Stroke::new(1.0, pal.accent);
        w.open.corner_radius = RADIUS;
    });
}

fn section_header(ui: &mut Ui, title: &str, pal: &UiPalette) {
    ui.label(
        RichText::new(title)
            .font(FontId::monospace(10.5))
            .color(pal.muted),
    );
    ui.add_space(6.0);
}

fn panel_box(ui: &mut Ui, pal: &UiPalette, add_contents: impl FnOnce(&mut Ui)) {
    panel_box_border(ui, pal, pal.border, add_contents);
}

fn panel_box_border(
    ui: &mut Ui,
    pal: &UiPalette,
    border: Color32,
    add_contents: impl FnOnce(&mut Ui),
) {
    Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

fn accent_button(
    ui: &mut Ui,
    text: impl Into<String>,
    enabled: bool,
    pal: &UiPalette,
) -> egui::Response {
    let fg = if enabled { pal.on_accent } else { pal.muted };
    let bg = if enabled { pal.accent } else { pal.surface_alt };
    ui.add_enabled(
        enabled,
        Button::new(
            RichText::new(text.into())
                .font(FontId::proportional(12.5))
                .strong()
                .color(fg),
        )
        .fill(bg)
        .stroke(Stroke::new(1.0, if enabled { pal.accent } else { pal.border }))
        .corner_radius(RADIUS)
        .min_size(egui::vec2(0.0, 32.0)),
    )
}

fn outline_button(
    ui: &mut Ui,
    text: impl Into<String>,
    enabled: bool,
    pal: &UiPalette,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        Button::new(
            RichText::new(text.into())
                .font(FontId::proportional(12.0))
                .color(if enabled { pal.text } else { pal.muted }),
        )
        .fill(pal.surface_alt)
        .stroke(Stroke::new(1.0, pal.border_strong))
        .corner_radius(RADIUS)
        .min_size(egui::vec2(0.0, 30.0)),
    )
}

fn chip_button(
    ui: &mut Ui,
    text: impl Into<String>,
    active: bool,
    pal: &UiPalette,
) -> egui::Response {
    ui.add(
        Button::new(
            RichText::new(text.into())
                .font(FontId::proportional(12.0))
                .color(if active { pal.text } else { pal.muted }),
        )
        .fill(if active { pal.surface_alt } else { pal.surface })
        .stroke(Stroke::new(1.0, if active { pal.accent } else { pal.border }))
        .corner_radius(RADIUS)
        .min_size(egui::vec2(84.0, 30.0)),
    )
}

fn theme_pick_button(
    ui: &mut Ui,
    text: impl Into<String>,
    active: bool,
    pal: &UiPalette,
) -> egui::Response {
    ui.add(
        Button::new(
            RichText::new(text.into())
                .font(FontId::proportional(12.0))
                .color(if active { pal.text } else { pal.muted }),
        )
        .fill(if active { pal.surface_alt } else { pal.bg })
        .stroke(Stroke::new(1.0, if active { pal.accent } else { pal.border }))
        .corner_radius(RADIUS)
        .min_size(egui::vec2(96.0, 32.0)),
    )
}

fn status_pill(ui: &mut Ui, label: &str, color: Color32) {
    let _ = status_pill_resp(ui, label, color);
}

fn status_pill_resp(ui: &mut Ui, label: &str, color: Color32) -> egui::Response {
    Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, color))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .font(FontId::monospace(10.5))
                    .strong()
                    .color(color),
            );
        })
        .response
}

/// Live Watcher Status pill (Idle / Watching / Matched / Error). Hovering shows the exact
/// last watcher detail/error so a popup that did not fire can be diagnosed in-app.
fn watcher_pill(
    ui: &mut Ui,
    pal: &UiPalette,
    lang: Language,
    status: Option<&watcher::WatcherStatus>,
) -> egui::Response {
    let (key, color) = match status.map(|s| s.state.as_str()) {
        Some("watching") => (Key::WatchWatching, pal.ok),
        Some("matched") => (Key::WatchMatched, pal.accent),
        Some("error") => (Key::WatchError, pal.err),
        _ => (Key::WatchIdle, pal.muted),
    };
    let resp = status_pill_resp(
        ui,
        &format!("{} {}", ph::CIRCLE, i18n::t(lang, key)),
        color,
    );
    match status {
        Some(s) if !s.detail.trim().is_empty() => resp.on_hover_text(s.detail.clone()),
        _ => resp.on_hover_text(i18n::t(lang, Key::WatchIdle)),
    }
}

fn stat_tile(
    ui: &mut Ui,
    pal: &UiPalette,
    label: &str,
    value: &str,
    value_color: Color32,
) -> egui::Response {
    Frame::new()
        .fill(pal.surface_alt)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_min_width(142.0);
            ui.label(
                RichText::new(label)
                    .font(FontId::monospace(9.5))
                    .color(pal.muted),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(value)
                    .font(FontId::proportional(13.0))
                    .strong()
                    .color(value_color),
            );
        })
        .response
}

fn setting_row(
    ui: &mut Ui,
    pal: &UiPalette,
    label: &str,
    hint: Option<&str>,
    add_control: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(label)
                    .font(FontId::proportional(12.5))
                    .color(pal.text),
            );
            if let Some(h) = hint {
                ui.label(
                    RichText::new(h)
                        .font(FontId::proportional(11.0))
                        .color(pal.muted),
                );
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            add_control(ui);
        });
    });
    ui.add_space(SPACING_S);
}

fn checklist_row(ui: &mut Ui, pal: &UiPalette, ok: bool, label: &str) {
    ui.horizontal(|ui| {
        let (icon, color) = if ok {
            (ph::CHECK_CIRCLE, pal.ok)
        } else {
            (ph::CIRCLE, pal.accent)
        };
        ui.label(RichText::new(icon).font(FontId::proportional(13.0)).color(color));
        ui.label(
            RichText::new(label)
                .font(FontId::proportional(12.0))
                .color(pal.text),
        );
    });
    ui.add_space(4.0);
}

fn nav_item(ui: &mut Ui, pal: &UiPalette, active: bool, icon: &str, label: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 34.0), egui::Sense::click());
    let bg = if active {
        pal.surface_alt
    } else if resp.hovered() {
        pal.surface_alt.gamma_multiply(0.6)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, RADIUS, bg);
    if active {
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
        ui.painter().rect_filled(bar, CornerRadius::ZERO, pal.accent);
    }
    ui.painter().text(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        icon,
        FontId::proportional(15.0),
        if active { pal.accent } else { pal.muted },
    );
    ui.painter().text(
        egui::pos2(rect.left() + 40.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        if active { pal.text } else { pal.muted },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    resp
}

fn kv_row(ui: &mut Ui, key: &str, val: &str, val_color: Color32, pal: &UiPalette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(key)
                .font(FontId::monospace(11.0))
                .color(pal.muted),
        );
        ui.add_space(10.0);
        ui.label(
            RichText::new(val)
                .font(FontId::monospace(11.0))
                .color(val_color),
        );
    });
}

fn kv_grid_row(ui: &mut Ui, key: &str, val: &str, val_color: Color32, pal: &UiPalette) {
    ui.label(
        RichText::new(key)
            .font(FontId::monospace(11.0))
            .color(pal.muted),
    );
    ui.label(
        RichText::new(val)
            .font(FontId::monospace(11.0))
            .color(val_color),
    );
    ui.end_row();
}

fn probe_row(ui: &mut Ui, p: &HostProbeResult, pal: &UiPalette) {
    let fmt_ms = |v: Option<f64>| v.map(|n| format!("{n:.1}ms")).unwrap_or_else(|| "—".into());
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&p.target)
                .font(FontId::monospace(11.5))
                .color(pal.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let fail_c = if p.failures > 0 { pal.err } else { pal.ok };
            ui.label(
                RichText::new(format!("fail {}/{}", p.failures, p.total_samples))
                    .font(FontId::monospace(11.0))
                    .color(fail_c),
            );
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("jit {}", fmt_ms(p.jitter_ms)))
                    .font(FontId::monospace(11.0))
                    .color(pal.muted),
            );
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!(
                    "min/avg/max {}/{}/{}",
                    fmt_ms(p.min_ms),
                    fmt_ms(p.avg_ms),
                    fmt_ms(p.max_ms)
                ))
                .font(FontId::monospace(11.0))
                .color(pal.text),
            );
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("dns {}", fmt_ms(p.dns_ms)))
                    .font(FontId::monospace(11.0))
                    .color(pal.muted),
            );
        });
    });
}

fn build_tray_icon(lang: Language) -> (Option<TrayIcon>, TrayMenuIds) {
    let menu = Menu::new();
    let item_open = MenuItem::new(i18n::t(lang, Key::TrayOpen), true, None);
    let item_play = MenuItem::new(i18n::t(lang, Key::Play), true, None);
    let item_quit = MenuItem::new(i18n::t(lang, Key::TrayQuit), true, None);

    let ids = TrayMenuIds {
        open: item_open.id().0.clone(),
        play: item_play.id().0.clone(),
        quit: item_quit.id().0.clone(),
    };

    let _ = menu.append_items(&[&item_open, &item_play, &item_quit]);

    let tray = generate_tray_rgba_icon().and_then(|icon| {
        TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(DEFAULT_TITLE)
            .with_icon(icon)
            .build()
            .ok()
    });

    (tray, ids)
}

/// Generates a crisp 32x32 RGBA tray icon (#0E0E10 matte background with #D99A26 amber mark).
fn generate_tray_rgba_icon() -> Option<Icon> {
    const W: usize = 32;
    const H: usize = 32;
    let mut rgba = vec![0u8; W * H * 4];

    let bg = [0x0Eu8, 0x0E, 0x10, 0xFF];
    let border = [0x2Au8, 0x2A, 0x30, 0xFF];
    let amber = [0xD9u8, 0x9A, 0x26, 0xFF];

    for y in 0..H {
        for x in 0..W {
            let idx = (y * W + x) * 4;
            let is_border = x == 0 || y == 0 || x == W - 1 || y == H - 1;
            // Geometric "R" / chevron mark in center
            let in_stem = (9..=13).contains(&x) && (7..=24).contains(&y);
            let in_top_bar = (9..=21).contains(&x) && (7..=11).contains(&y);
            let in_mid_bar = (9..=20).contains(&x) && (14..=17).contains(&y);
            let in_right_top = (18..=22).contains(&x) && (8..=16).contains(&y);
            let in_leg =
                x >= 15 && x <= 22 && y >= 17 && y <= 24 && (x as isize - y as isize).abs() <= 2;

            let px = if in_stem || in_top_bar || in_mid_bar || in_right_top || in_leg {
                amber
            } else if is_border {
                border
            } else {
                bg
            };
            rgba[idx..idx + 4].copy_from_slice(&px);
        }
    }

    Icon::from_rgba(rgba, W as u32, H as u32).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_menu_ids_dispatch_open_play_quit() {
        let ids = TrayMenuIds {
            open: "open-id".into(),
            play: "play-id".into(),
            quit: "quit-id".into(),
        };
        assert_eq!(classify_tray_action("open-id", &ids), TrayAction::Open);
        assert_eq!(classify_tray_action("play-id", &ids), TrayAction::Play);
        assert_eq!(classify_tray_action("quit-id", &ids), TrayAction::Quit);
        assert_eq!(classify_tray_action("unknown-id", &ids), TrayAction::None);
        assert_eq!(classify_tray_action("", &ids), TrayAction::None);
        // Empty IDs (e.g. not yet rebuilt) never match a real event.
        let empty = TrayMenuIds::default();
        assert_eq!(classify_tray_action("x", &empty), TrayAction::None);
    }

    #[test]
    fn status_banner_translates_keys_live() {
        let banner = StatusBanner::key(Key::ConfigSaved, StatusLevel::Ok);
        assert_eq!(banner.render(Language::En), "settings saved");
        let banner = StatusBanner::text("custom", StatusLevel::Ok);
        assert_eq!(banner.render(Language::En), "custom");
    }

    #[test]
    fn started_quit_never_hides_to_tray_on_close_request() {
        assert!(!should_hide_close_to_tray(true, true));
        assert!(should_hide_close_to_tray(true, false));
    }
}
