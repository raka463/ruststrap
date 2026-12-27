use crate::config::{Config, FlagValue, ProcessPriority, ThemeMode};
use crate::flags::{self, Allowlist, FlagCheckResult, LogVerifyReport};
use crate::mods;
use crate::network::{self, DnsPreset, HostProbeResult, NetworkDiagnostics};
use crate::optimizer;
use crate::roblox::{self, RobloxInstallation};
use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Stroke, ThemePreference, Ui,
};
use egui_phosphor::regular as ph;
use modern_egui::theme::{self, Palette};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

const RADIUS: CornerRadius = CornerRadius::same(2);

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
            surface: Color32::from_rgb(0x15, 0x15, 0x18),
            surface_alt: Color32::from_rgb(0x1B, 0x1B, 0x20),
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

    const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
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
enum Tab {
    Launch,
    ClientFlags,
    Network,
    Mods,
}

impl Tab {
    const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Launch, ph::PLAY, "Launch"),
        (Self::ClientFlags, ph::SLIDERS_HORIZONTAL, "Client & Flags"),
        (Self::Network, ph::WIFI_HIGH, "Network"),
        (Self::Mods, ph::PACKAGE, "Mods"),
    ];
}

enum StatusLevel {
    Neutral,
    Ok,
    Warn,
    Err,
}

pub fn run_gui(config_path: PathBuf) -> eframe::Result {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("ruststrap")
            .with_inner_size([690.0, 500.0])
            .with_min_inner_size([600.0, 440.0]),
        ..Default::default()
    };

    eframe::run_native(
        "ruststrap",
        options,
        Box::new(move |cc| Ok(Box::new(RuststrapApp::new(cc, config_path)))),
    )
}

struct RuststrapApp {
    tab: Tab,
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

    // Async network diagnostics & opt-in actions
    net_diag: Option<NetworkDiagnostics>,
    net_busy: bool,
    net_rx: Option<Receiver<NetworkDiagnostics>>,
    action_busy: bool,
    action_rx: Option<Receiver<Result<String, String>>>,

    status: String,
    status_level: StatusLevel,
}

impl RuststrapApp {
    fn new(cc: &eframe::CreationContext<'_>, config_path: PathBuf) -> Self {
        let (cfg, loaded) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));
        init_fonts_and_theme(&cc.egui_ctx, cfg.theme);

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

        let status = if loaded {
            format!("loaded {}", config_path.display())
        } else {
            "using defaults".to_string()
        };

        Self {
            tab: Tab::Launch,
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
            net_diag: None,
            net_busy: false,
            net_rx: None,
            action_busy: false,
            action_rx: None,
            status,
            status_level: StatusLevel::Neutral,
        }
    }

    fn set_status(&mut self, msg: impl Into<String>, level: StatusLevel) {
        self.status = msg.into();
        self.status_level = level;
    }

    fn save_config(&mut self) {
        match self.cfg.save(&self.config_path) {
            Ok(()) => self.set_status("config saved", StatusLevel::Ok),
            Err(e) => self.set_status(e, StatusLevel::Err),
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        if self.cfg.theme != mode {
            self.cfg.theme = mode;
            apply_theme_preference(ctx, mode);
            self.save_config();
        }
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
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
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
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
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

    fn execute_launch(&mut self, dry_run: bool) {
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

        let pre = optimizer::apply_prelaunch_optimizations(
            &install.exe_path,
            &self.cfg.optimizer,
            dry_run,
        );
        lines.extend(pre.actions);
        for w in pre.warnings {
            lines.push(format!("[warn] {w}"));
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

        match install.launch(&[]) {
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
                self.launch_log = lines;
                self.set_status(format!("launched pid {pid}"), StatusLevel::Ok);
            }
            Err(e) => {
                lines.push(format!("[err] {e}"));
                self.launch_log = lines;
                self.set_status(e, StatusLevel::Err);
            }
        }
    }
}

impl eframe::App for RuststrapApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_async(&ctx);
        let pal = UiPalette::for_mode(self.cfg.theme);

        // Header bar
        egui::Panel::top("header")
            .frame(
                Frame::new()
                    .fill(pal.surface)
                    .inner_margin(Margin::symmetric(18, 10))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("RUSTSTRAP")
                            .font(FontId::proportional(14.5))
                            .strong()
                            .color(pal.text),
                    );
                    ui.add_space(6.0);
                    let dot_color = if self.install.is_some() {
                        pal.ok
                    } else {
                        pal.err
                    };
                    let ver_label = self
                        .install
                        .as_ref()
                        .map(|i| i.version_name())
                        .unwrap_or_else(|| "missing".into());
                    ui.label(RichText::new("●").size(8.0).color(dot_color));
                    ui.label(
                        RichText::new(ver_label)
                            .font(FontId::monospace(11.5))
                            .color(pal.muted),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (next_mode, icon) = match self.cfg.theme {
                            ThemeMode::Dark => (ThemeMode::Light, ph::SUN),
                            ThemeMode::Light => (ThemeMode::Dark, ph::MOON),
                        };
                        let toggle_resp = ui.add(
                            Button::new(
                                RichText::new(icon)
                                    .font(FontId::proportional(14.0))
                                    .color(pal.text),
                            )
                            .fill(pal.surface_alt)
                            .stroke(Stroke::new(1.0, pal.border))
                            .corner_radius(RADIUS)
                            .min_size(egui::vec2(28.0, 24.0)),
                        );
                        if toggle_resp.clicked() {
                            self.set_theme(&ctx, next_mode);
                        }

                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .font(FontId::monospace(11.0))
                                .color(pal.muted),
                        );
                    });
                });
            });

        // Navigation tab strip (hidden during first-run onboarding)
        if self.cfg.first_run_complete {
            egui::Panel::top("tabs")
                .frame(
                    Frame::new()
                        .fill(pal.bg)
                        .inner_margin(Margin::symmetric(18, 0))
                        .stroke(Stroke::new(1.0, pal.border)),
                )
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    ui.horizontal(|ui| {
                        for (tab, icon, label) in Tab::ALL {
                            let active = self.tab == tab;
                            let fg = if active { pal.text } else { pal.muted };
                            let text = RichText::new(format!("{icon}  {label}"))
                                .font(FontId::proportional(12.5))
                                .color(fg);
                            let resp = ui.add(
                                Button::new(text)
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::ZERO)
                                    .min_size(egui::vec2(0.0, 36.0)),
                            );
                            if active {
                                let r = resp.rect;
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(r.left(), r.bottom() - 1.0),
                                        egui::pos2(r.right(), r.bottom() - 1.0),
                                    ],
                                    Stroke::new(2.0, pal.accent),
                                );
                            }
                            if resp.clicked() {
                                self.tab = tab;
                                if tab == Tab::Mods {
                                    let d = self.cfg.resolve_mods_dir(&self.config_path);
                                    self.mod_count = mods::count_mod_files(&d);
                                }
                            }
                        }
                    });
                });
        }

        // Footer status line
        egui::Panel::bottom("footer")
            .frame(
                Frame::new()
                    .fill(pal.surface)
                    .inner_margin(Margin::symmetric(18, 7))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ui, |ui| {
                let color = match self.status_level {
                    StatusLevel::Neutral => pal.muted,
                    StatusLevel::Ok => pal.ok,
                    StatusLevel::Warn => pal.accent,
                    StatusLevel::Err => pal.err,
                };
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.status.as_str())
                            .font(FontId::monospace(11.0))
                            .color(color),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mode = if self.uri_registered {
                            "URI: BOUND"
                        } else {
                            "URI: UNBOUND"
                        };
                        ui.label(
                            RichText::new(mode)
                                .font(FontId::monospace(11.0))
                                .color(if self.uri_registered {
                                    pal.accent
                                } else {
                                    pal.muted
                                }),
                        );
                    });
                });
            });

        // Main content area
        egui::CentralPanel::default()
            .frame(Frame::new().fill(pal.bg).inner_margin(Margin::same(22)))
            .show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if !self.cfg.first_run_complete {
                        self.ui_onboarding(ui, &ctx, &pal);
                    } else {
                        match self.tab {
                            Tab::Launch => self.ui_launch(ui, &pal),
                            Tab::ClientFlags => self.ui_client_flags(ui, &pal),
                            Tab::Network => self.ui_network(ui, &pal),
                            Tab::Mods => self.ui_mods(ui, &pal),
                        }
                    }
                });
            });
    }
}

impl RuststrapApp {
    fn ui_onboarding(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &UiPalette) {
        ui.horizontal(|ui| {
            for (idx, title) in [(0, "01 WELCOME"), (1, "02 SETUP"), (2, "03 READY")] {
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
        ui.add_space(16.0);

        match self.onboarding_step {
            0 => {
                section_header(ui, "WELCOME", pal);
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
                        .unwrap_or_else(|| "not found".into());
                    kv_row(
                        ui,
                        "Roblox",
                        &ver,
                        if self.install.is_some() { pal.ok } else { pal.err },
                        pal,
                    );
                });

                ui.add_space(16.0);
                section_header(ui, "THEME", pal);
                panel_box(ui, pal, |ui| {
                    ui.horizontal(|ui| {
                        let dark_active = self.cfg.theme == ThemeMode::Dark;
                        let light_active = self.cfg.theme == ThemeMode::Light;
                        if theme_pick_button(ui, format!("{}  Dark", ph::MOON), dark_active, pal)
                            .clicked()
                        {
                            self.set_theme(ctx, ThemeMode::Dark);
                        }
                        ui.add_space(8.0);
                        if theme_pick_button(ui, format!("{}  Light", ph::SUN), light_active, pal)
                            .clicked()
                        {
                            self.set_theme(ctx, ThemeMode::Light);
                        }
                    });
                });
            }
            1 => {
                section_header(ui, "QUICK SETUP", pal);
                panel_box(ui, pal, |ui| {
                    ui.checkbox(
                        &mut self.cfg.optimizer.high_performance_gpu,
                        "Force dGPU (GpuPreference=2)",
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Priority").color(pal.muted).size(12.0));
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
                        if ui.checkbox(&mut self.fps_cap_enabled, "FPS Cap").changed() {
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
                    ui.checkbox(
                        &mut self.onboarding_register_uri,
                        "Register roblox-player: URI handler",
                    );
                });
            }
            _ => {
                section_header(ui, "READY", pal);
                panel_box(ui, pal, |ui| {
                    egui::Grid::new("onboard_summary")
                        .num_columns(2)
                        .spacing([28.0, 8.0])
                        .show(ui, |ui| {
                            let theme_lbl = match self.cfg.theme {
                                ThemeMode::Dark => "DARK",
                                ThemeMode::Light => "LIGHT",
                            };
                            kv_grid_row(ui, "Theme", theme_lbl, pal.text, pal);
                            kv_grid_row(
                                ui,
                                "GPU",
                                if self.cfg.optimizer.high_performance_gpu {
                                    "dGPU"
                                } else {
                                    "AUTO"
                                },
                                pal.text,
                                pal,
                            );
                            kv_grid_row(
                                ui,
                                "Priority",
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
                            kv_grid_row(ui, "FPS Cap", &fps, pal.text, pal);
                            kv_grid_row(
                                ui,
                                "URI Handler",
                                if self.onboarding_register_uri {
                                    "REGISTER"
                                } else {
                                    "SKIP"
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
                && outline_button(ui, format!("{}  Back", ph::ARROW_LEFT), true, pal).clicked()
            {
                self.onboarding_step -= 1;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.onboarding_step < 2 {
                    if accent_button(ui, format!("Next  {}", ph::ARROW_RIGHT), true, pal).clicked()
                    {
                        self.onboarding_step += 1;
                    }
                } else if accent_button(
                    ui,
                    format!("{}  Get Started", ph::CHECK_CIRCLE),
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
                    self.tab = Tab::Launch;
                    self.save_config();
                }
            });
        });
    }

    fn ui_launch(&mut self, ui: &mut Ui, pal: &UiPalette) {
        section_header(ui, "TARGET", pal);
        panel_box(ui, pal, |ui| {
            let ver = self
                .install
                .as_ref()
                .map(|i| i.exe_path.display().to_string())
                .or_else(|| self.install_err.clone())
                .unwrap_or_else(|| "not found".into());
            kv_row(
                ui,
                "Executable",
                &ver,
                if self.install.is_some() {
                    pal.text
                } else {
                    pal.err
                },
                pal,
            );
        });

        ui.add_space(16.0);
        section_header(ui, "ACTIVE PROFILE", pal);
        panel_box(ui, pal, |ui| {
            egui::Grid::new("launch_summary")
                .num_columns(4)
                .spacing([28.0, 8.0])
                .show(ui, |ui| {
                    mini_kv(
                        ui,
                        "GPU",
                        if self.cfg.optimizer.high_performance_gpu {
                            "dGPU"
                        } else {
                            "AUTO"
                        },
                        self.cfg.optimizer.high_performance_gpu,
                        pal,
                    );
                    mini_kv(
                        ui,
                        "FSO",
                        if self.cfg.optimizer.disable_fullscreen_optimizations {
                            "OFF"
                        } else {
                            "DEFAULT"
                        },
                        self.cfg.optimizer.disable_fullscreen_optimizations,
                        pal,
                    );
                    ui.end_row();

                    mini_kv(
                        ui,
                        "PRIORITY",
                        self.cfg.optimizer.process_priority.as_label(),
                        self.cfg.optimizer.process_priority != ProcessPriority::Normal,
                        pal,
                    );
                    let fps = self
                        .cfg
                        .optimizer
                        .fps_cap
                        .map(|n| format!("{n}"))
                        .unwrap_or_else(|| "AUTO".into());
                    mini_kv(ui, "FPS CAP", &fps, self.cfg.optimizer.fps_cap.is_some(), pal);
                    ui.end_row();

                    let flag_cnt = self.cfg.flags.len().to_string();
                    mini_kv(ui, "FLAGS", &flag_cnt, !self.cfg.flags.is_empty(), pal);
                    let mods_txt = if self.cfg.mods.enabled {
                        format!("{} FILES", self.mod_count)
                    } else {
                        "OFF".into()
                    };
                    mini_kv(ui, "MODS", &mods_txt, self.cfg.mods.enabled, pal);
                    ui.end_row();
                });
        });

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if accent_button(ui, format!("{}  Play", ph::PLAY), self.install.is_some(), pal)
                .clicked()
            {
                self.execute_launch(false);
            }
            ui.add_space(8.0);
            if outline_button(ui, format!("{}  Dry Run", ph::TERMINAL), true, pal).clicked() {
                self.execute_launch(true);
            }
            ui.add_space(8.0);
            let uri_label = if self.uri_registered {
                format!("{}  Unregister URI", ph::LINK_BREAK)
            } else {
                format!("{}  Register URI", ph::LINK)
            };
            if outline_button(ui, uri_label, true, pal).clicked() {
                if self.uri_registered {
                    match roblox::unregister_protocol_handler() {
                        Ok(()) => {
                            self.uri_registered = false;
                            self.set_status("roblox-player: unregistered", StatusLevel::Ok);
                        }
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                } else {
                    match roblox::register_protocol_handler() {
                        Ok(_) => {
                            self.uri_registered = true;
                            self.set_status("roblox-player: registered", StatusLevel::Ok);
                        }
                        Err(e) => self.set_status(e, StatusLevel::Err),
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(ui, "Reset Intro", true, pal).clicked() {
                    self.cfg.first_run_complete = false;
                    self.onboarding_step = 0;
                    self.onboarding_register_uri = self.uri_registered;
                    self.save_config();
                }
            });
        });

        if !self.launch_log.is_empty() {
            ui.add_space(18.0);
            section_header(ui, "OUTPUT", pal);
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
        }
    }

    fn ui_client_flags(&mut self, ui: &mut Ui, pal: &UiPalette) {
        let mut changed = false;

        section_header(ui, "CLIENT TWEAKS", pal);
        panel_box(ui, pal, |ui| {
            ui.horizontal(|ui| {
                changed |= ui
                    .checkbox(&mut self.cfg.optimizer.high_performance_gpu, "Force dGPU")
                    .changed();
                ui.add_space(20.0);
                changed |= ui
                    .checkbox(
                        &mut self.cfg.optimizer.disable_fullscreen_optimizations,
                        "Disable FSO",
                    )
                    .changed();
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Priority").color(pal.muted).size(12.0));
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

                ui.add_space(20.0);
                if ui.checkbox(&mut self.fps_cap_enabled, "FPS Cap").changed() {
                    self.cfg.optimizer.fps_cap = self.fps_cap_enabled.then_some(self.fps_cap_value);
                    changed = true;
                }
                if self.fps_cap_enabled {
                    let resp = ui.add(
                        egui::DragValue::new(&mut self.fps_cap_value)
                            .range(30..=1000)
                            .speed(1),
                    );
                    if resp.changed() {
                        self.cfg.optimizer.fps_cap = Some(self.fps_cap_value);
                        changed = true;
                    }
                }
            });
        });

        ui.add_space(16.0);
        section_header(
            ui,
            &format!("ALLOWLIST ({})", self.allowlist.source.label()),
            pal,
        );
        panel_box(ui, pal, |ui| {
            let keys: Vec<String> = self.allowlist.iter().map(str::to_string).collect();
            for key in keys {
                let mut enabled = self.cfg.flags.contains_key(&key);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut enabled, "").changed() {
                        if enabled {
                            let default_val = if key == "FIntGrassMovementReducedMotionFactor" {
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

        if changed {
            self.save_config();
        }

        ui.add_space(16.0);
        section_header(ui, "FLAG CHECKER", pal);
        panel_box(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.test_flag_key)
                        .hint_text("FlagName")
                        .font(FontId::monospace(11.5))
                        .desired_width(340.0),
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
                status_badge(ui, result.badge(), badge_color);
            });
            let result = flags::check_flag_raw(
                &self.test_flag_key,
                &self.test_flag_val,
                &self.allowlist,
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(result.reason())
                    .font(FontId::monospace(11.0))
                    .color(pal.muted),
            );
        });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            section_header(ui, "LOG VERIFICATION", pal);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(
                    ui,
                    format!("{}  Verify Log", ph::MAGNIFYING_GLASS),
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

        if let Some(rep) = &self.log_verify {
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
    }

    fn ui_network(&mut self, ui: &mut Ui, pal: &UiPalette) {
        ui.horizontal(|ui| {
            let label = if self.net_busy {
                format!("{}  Probing...", ph::ARROWS_CLOCKWISE)
            } else {
                format!("{}  Run Test", ph::PULSE)
            };
            if accent_button(ui, label, !self.net_busy, pal).clicked() {
                self.start_network_test();
            }
            ui.add_space(8.0);
            if outline_button(
                ui,
                format!("{}  Flush DNS", ph::ARROWS_CLOCKWISE),
                !self.action_busy,
                pal,
            )
            .clicked()
            {
                self.spawn_net_action("flushing dns", network::flush_dns);
            }
        });

        ui.add_space(16.0);
        section_header(ui, "DIAGNOSTICS", pal);
        if let Some(diag) = &self.net_diag.clone() {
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
                            .unwrap_or_else(|| "unknown".into());
                        kv_grid_row(ui, "Adapter", &adapter_txt, pal.text, pal);

                        let tcp_color = if diag.tcp.autotuning_disabled {
                            pal.accent
                        } else {
                            pal.ok
                        };
                        kv_grid_row(
                            ui,
                            "TCP Auto-Tuning",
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
                ui.add_space(10.0);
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

            ui.add_space(16.0);
            section_header(ui, "SAFE OPTIMIZE (UAC)", pal);
            panel_box(ui, pal, |ui| {
                if let Some(adapter) = &diag.adapter {
                    let adapter_name = adapter.name.clone();
                    let backup_path = self.backup_path.clone();
                    ui.horizontal(|ui| {
                        if outline_button(ui, "Cloudflare DNS", !self.action_busy, pal).clicked() {
                            let a = adapter_name.clone();
                            let bp = backup_path.clone();
                            self.spawn_net_action("setting cloudflare dns", move || {
                                network::set_dns_preset(&a, DnsPreset::Cloudflare, &bp)
                            });
                        }
                        if outline_button(ui, "Google DNS", !self.action_busy, pal).clicked() {
                            let a = adapter_name.clone();
                            let bp = backup_path.clone();
                            self.spawn_net_action("setting google dns", move || {
                                network::set_dns_preset(&a, DnsPreset::Google, &bp)
                            });
                        }
                        let revert_label = if diag.has_dns_backup {
                            format!("{}  Revert DNS", ph::ARROW_COUNTER_CLOCKWISE)
                        } else {
                            format!("{}  DNS -> DHCP", ph::ARROW_COUNTER_CLOCKWISE)
                        };
                        if outline_button(ui, revert_label, !self.action_busy, pal).clicked() {
                            let a = adapter_name.clone();
                            let bp = backup_path.clone();
                            self.spawn_net_action("reverting dns", move || {
                                network::revert_dns(&a, &bp)
                            });
                        }
                    });
                    ui.add_space(8.0);
                }

                ui.horizontal(|ui| {
                    let has_exe = self.install.is_some();
                    if outline_button(
                        ui,
                        format!("{}  FW Allow", ph::SHIELD_CHECK),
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
                        format!("{}  FW Remove", ph::X),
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
            });
        } else {
            panel_box(ui, pal, |ui| {
                ui.label(
                    RichText::new("no probe data yet")
                        .font(FontId::monospace(11.5))
                        .color(pal.muted),
                );
            });
        }
    }

    fn ui_mods(&mut self, ui: &mut Ui, pal: &UiPalette) {
        let mods_dir = self.cfg.resolve_mods_dir(&self.config_path);

        section_header(ui, "MOD MIRROR", pal);
        panel_box(ui, pal, |ui| {
            if ui
                .checkbox(&mut self.cfg.mods.enabled, "Sync Mods on Launch")
                .changed()
            {
                self.save_config();
            }
            ui.add_space(8.0);
            egui::Grid::new("mods_meta")
                .num_columns(2)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    kv_grid_row(ui, "Files", &self.mod_count.to_string(), pal.text, pal);
                    kv_grid_row(
                        ui,
                        "Source",
                        &mods_dir.display().to_string(),
                        pal.muted,
                        pal,
                    );
                    let target = self
                        .install
                        .as_ref()
                        .map(|i| i.version_name())
                        .unwrap_or_else(|| "missing".into());
                    kv_grid_row(ui, "Target", &target, pal.muted, pal);
                });
        });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if accent_button(
                ui,
                format!("{}  Open Mods Folder", ph::FOLDER_OPEN),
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
            ui.add_space(8.0);
            if outline_button(
                ui,
                format!("{}  Sync Now", ph::ARROWS_CLOCKWISE),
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
            ui.add_space(8.0);
            if outline_button(ui, "Refresh", true, pal).clicked() {
                self.mod_count = mods::count_mod_files(&mods_dir);
                self.set_status(format!("{} mod file(s)", self.mod_count), StatusLevel::Neutral);
            }
        });
    }
}

fn init_fonts_and_theme(ctx: &egui::Context, mode: ThemeMode) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);

    let dark_pal = UiPalette::dark();
    let light_pal = UiPalette::light();
    theme::apply_with(ctx, dark_pal.to_modern_palette(), light_pal.to_modern_palette());

    apply_swiss_geometry(ctx, egui::Theme::Dark, &dark_pal, Color32::from_rgb(0x0A, 0x0A, 0x0C), Color32::from_rgb(0x3A, 0x2D, 0x12));
    apply_swiss_geometry(ctx, egui::Theme::Light, &light_pal, Color32::from_rgb(0xE8, 0xE8, 0xE4), Color32::from_rgb(0xF0, 0xDF, 0xBE));
    apply_theme_preference(ctx, mode);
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

fn status_badge(ui: &mut Ui, label: &str, color: Color32) {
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
        });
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

fn mini_kv(ui: &mut Ui, key: &str, val: &str, active: bool, pal: &UiPalette) {
    ui.label(
        RichText::new(key)
            .font(FontId::monospace(10.5))
            .color(pal.muted),
    );
    ui.label(
        RichText::new(val)
            .font(FontId::monospace(11.5))
            .color(if active { pal.accent } else { pal.text }),
    );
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
