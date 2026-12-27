use crate::config::{Config, FlagValue, ProcessPriority};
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

// Industrial / Swiss Utility palette tokens (matte, 1px hairline, single muted amber accent).
const BG: Color32 = Color32::from_rgb(0x0E, 0x0E, 0x10);
const SURFACE: Color32 = Color32::from_rgb(0x13, 0x13, 0x16);
const SURFACE_ALT: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1F);
const BORDER: Color32 = Color32::from_rgb(0x24, 0x24, 0x29);
const BORDER_STRONG: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x44);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE8, 0xE8, 0xEC);
const TEXT_MUTED: Color32 = Color32::from_rgb(0x7A, 0x7A, 0x86);
const ACCENT: Color32 = Color32::from_rgb(0xD9, 0x9A, 0x26);
const ACCENT_HOVER: Color32 = Color32::from_rgb(0xE5, 0xAC, 0x3E);
const ACCENT_ACTIVE: Color32 = Color32::from_rgb(0xBC, 0x82, 0x1B);
const STATUS_OK: Color32 = Color32::from_rgb(0x4E, 0xA8, 0x72);
const STATUS_ERR: Color32 = Color32::from_rgb(0xC9, 0x52, 0x52);

const RADIUS: CornerRadius = CornerRadius::same(2);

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
        setup_theme(&cc.egui_ctx);

        let (cfg, loaded) = Config::load(&config_path).unwrap_or_else(|_| (Config::default(), false));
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

        // Header bar
        egui::Panel::top("header")
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(18, 12))
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("RUSTSTRAP")
                            .font(FontId::proportional(14.5))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    let dot_color = if self.install.is_some() {
                        STATUS_OK
                    } else {
                        STATUS_ERR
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
                            .color(TEXT_MUTED),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .font(FontId::monospace(11.0))
                                .color(TEXT_MUTED),
                        );
                    });
                });
            });

        // Navigation tab strip
        egui::Panel::top("tabs")
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(18, 0))
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                ui.horizontal(|ui| {
                    for (tab, icon, label) in Tab::ALL {
                        let active = self.tab == tab;
                        let fg = if active { TEXT_PRIMARY } else { TEXT_MUTED };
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
                                Stroke::new(2.0, ACCENT),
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

        // Footer status line
        egui::Panel::bottom("footer")
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(18, 7))
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ui, |ui| {
                let color = match self.status_level {
                    StatusLevel::Neutral => TEXT_MUTED,
                    StatusLevel::Ok => STATUS_OK,
                    StatusLevel::Warn => ACCENT,
                    StatusLevel::Err => STATUS_ERR,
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
                                    ACCENT
                                } else {
                                    TEXT_MUTED
                                }),
                        );
                    });
                });
            });

        // Main content area
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::same(22)))
            .show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                    Tab::Launch => self.ui_launch(ui),
                    Tab::ClientFlags => self.ui_client_flags(ui),
                    Tab::Network => self.ui_network(ui),
                    Tab::Mods => self.ui_mods(ui),
                });
            });
    }
}

impl RuststrapApp {
    fn ui_launch(&mut self, ui: &mut Ui) {
        section_header(ui, "TARGET");
        panel_box(ui, |ui| {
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
                    TEXT_PRIMARY
                } else {
                    STATUS_ERR
                },
            );
        });

        ui.add_space(16.0);
        section_header(ui, "ACTIVE PROFILE");
        panel_box(ui, |ui| {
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
                    );
                    ui.end_row();

                    mini_kv(
                        ui,
                        "PRIORITY",
                        self.cfg.optimizer.process_priority.as_label(),
                        self.cfg.optimizer.process_priority != ProcessPriority::Normal,
                    );
                    let fps = self
                        .cfg
                        .optimizer
                        .fps_cap
                        .map(|n| format!("{n}"))
                        .unwrap_or_else(|| "AUTO".into());
                    mini_kv(ui, "FPS CAP", &fps, self.cfg.optimizer.fps_cap.is_some());
                    ui.end_row();

                    let flag_cnt = self.cfg.flags.len().to_string();
                    mini_kv(ui, "FLAGS", &flag_cnt, !self.cfg.flags.is_empty());
                    let mods_txt = if self.cfg.mods.enabled {
                        format!("{} FILES", self.mod_count)
                    } else {
                        "OFF".into()
                    };
                    mini_kv(ui, "MODS", &mods_txt, self.cfg.mods.enabled);
                    ui.end_row();
                });
        });

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if accent_button(ui, format!("{}  Play", ph::PLAY), self.install.is_some()).clicked() {
                self.execute_launch(false);
            }
            ui.add_space(8.0);
            if outline_button(ui, format!("{}  Dry Run", ph::TERMINAL), true).clicked() {
                self.execute_launch(true);
            }
            ui.add_space(8.0);
            let uri_label = if self.uri_registered {
                format!("{}  Unregister URI", ph::LINK_BREAK)
            } else {
                format!("{}  Register URI", ph::LINK)
            };
            if outline_button(ui, uri_label, true).clicked() {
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
        });

        if !self.launch_log.is_empty() {
            ui.add_space(18.0);
            section_header(ui, "OUTPUT");
            panel_box(ui, |ui| {
                for line in &self.launch_log {
                    let c = if line.starts_with("[err]") || line.starts_with("[blocked]") {
                        STATUS_ERR
                    } else if line.starts_with("[warn]") {
                        ACCENT
                    } else if line.starts_with("[ok]") {
                        STATUS_OK
                    } else {
                        TEXT_MUTED
                    };
                    ui.label(RichText::new(line).font(FontId::monospace(11.0)).color(c));
                }
            });
        }
    }

    fn ui_client_flags(&mut self, ui: &mut Ui) {
        let mut changed = false;

        section_header(ui, "CLIENT TWEAKS");
        panel_box(ui, |ui| {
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
                ui.label(RichText::new("Priority").color(TEXT_MUTED).size(12.0));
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
        );
        panel_box(ui, |ui| {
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
                            .color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED }),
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
        section_header(ui, "FLAG CHECKER");
        panel_box(ui, |ui| {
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
                    FlagCheckResult::Allowed { .. } => STATUS_OK,
                    FlagCheckResult::Blocked { .. } => STATUS_ERR,
                    FlagCheckResult::Invalid { .. } => ACCENT,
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
                    .color(TEXT_MUTED),
            );
        });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            section_header(ui, "LOG VERIFICATION");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(ui, format!("{}  Verify Log", ph::MAGNIFYING_GLASS), true)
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
            panel_box(ui, |ui| {
                let name = rep
                    .log_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                kv_row(ui, "Log", &name, TEXT_MUTED);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("ACCEPTED {}", rep.accepted.len()))
                            .font(FontId::monospace(11.0))
                            .color(STATUS_OK),
                    );
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new(format!("REJECTED {}", rep.rejected.len()))
                            .font(FontId::monospace(11.0))
                            .color(if rep.rejected.is_empty() {
                                TEXT_MUTED
                            } else {
                                STATUS_ERR
                            }),
                    );
                });
                for (k, snippet) in &rep.rejected {
                    ui.label(
                        RichText::new(format!("{} {k}: {snippet}", ph::X_CIRCLE))
                            .font(FontId::monospace(10.5))
                            .color(STATUS_ERR),
                    );
                }
                for w in &rep.other_warnings {
                    ui.label(
                        RichText::new(format!("{} {w}", ph::WARNING))
                            .font(FontId::monospace(10.5))
                            .color(ACCENT),
                    );
                }
            });
        }
    }

    fn ui_network(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let label = if self.net_busy {
                format!("{}  Probing...", ph::ARROWS_CLOCKWISE)
            } else {
                format!("{}  Run Test", ph::PULSE)
            };
            if accent_button(ui, label, !self.net_busy).clicked() {
                self.start_network_test();
            }
            ui.add_space(8.0);
            if outline_button(
                ui,
                format!("{}  Flush DNS", ph::ARROWS_CLOCKWISE),
                !self.action_busy,
            )
            .clicked()
            {
                self.spawn_net_action("flushing dns", network::flush_dns);
            }
        });

        ui.add_space(16.0);
        section_header(ui, "DIAGNOSTICS");
        if let Some(diag) = &self.net_diag.clone() {
            panel_box(ui, |ui| {
                probe_row(ui, &diag.www_roblox);
                ui.add_space(6.0);
                probe_row(ui, &diag.assetgame);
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
                        kv_grid_row(ui, "Adapter", &adapter_txt, TEXT_PRIMARY);

                        let tcp_color = if diag.tcp.autotuning_disabled {
                            ACCENT
                        } else {
                            STATUS_OK
                        };
                        kv_grid_row(ui, "TCP Auto-Tuning", &diag.tcp.autotuning_level, tcp_color);
                        kv_grid_row(ui, "RSS", &diag.tcp.rss_state, TEXT_PRIMARY);

                        let fw_txt = match diag.firewall_allowed {
                            Some(true) => "ALLOW RULE",
                            Some(false) => "NO RULE",
                            None => "N/A",
                        };
                        let fw_color = match diag.firewall_allowed {
                            Some(true) => STATUS_OK,
                            Some(false) => TEXT_MUTED,
                            None => TEXT_MUTED,
                        };
                        kv_grid_row(ui, "Firewall Out", fw_txt, fw_color);
                    });
            });

            if diag.tcp.autotuning_disabled {
                ui.add_space(10.0);
                panel_box_border(ui, ACCENT, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}  TCP auto-tuning is disabled", ph::WARNING))
                                .font(FontId::monospace(11.5))
                                .color(ACCENT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if outline_button(ui, "Restore Normal", !self.action_busy).clicked() {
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
            section_header(ui, "SAFE OPTIMIZE (UAC)");
            panel_box(ui, |ui| {
                if let Some(adapter) = &diag.adapter {
                    let adapter_name = adapter.name.clone();
                    let backup_path = self.backup_path.clone();
                    ui.horizontal(|ui| {
                        if outline_button(ui, "Cloudflare DNS", !self.action_busy).clicked() {
                            let a = adapter_name.clone();
                            let bp = backup_path.clone();
                            self.spawn_net_action("setting cloudflare dns", move || {
                                network::set_dns_preset(&a, DnsPreset::Cloudflare, &bp)
                            });
                        }
                        if outline_button(ui, "Google DNS", !self.action_busy).clicked() {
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
                        if outline_button(ui, revert_label, !self.action_busy).clicked() {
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
            panel_box(ui, |ui| {
                ui.label(
                    RichText::new("no probe data yet")
                        .font(FontId::monospace(11.5))
                        .color(TEXT_MUTED),
                );
            });
        }
    }

    fn ui_mods(&mut self, ui: &mut Ui) {
        let mods_dir = self.cfg.resolve_mods_dir(&self.config_path);

        section_header(ui, "MOD MIRROR");
        panel_box(ui, |ui| {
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
                    kv_grid_row(ui, "Files", &self.mod_count.to_string(), TEXT_PRIMARY);
                    kv_grid_row(ui, "Source", &mods_dir.display().to_string(), TEXT_MUTED);
                    let target = self
                        .install
                        .as_ref()
                        .map(|i| i.version_name())
                        .unwrap_or_else(|| "missing".into());
                    kv_grid_row(ui, "Target", &target, TEXT_MUTED);
                });
        });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if accent_button(
                ui,
                format!("{}  Open Mods Folder", ph::FOLDER_OPEN),
                true,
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
            if outline_button(ui, "Refresh", true).clicked() {
                self.mod_count = mods::count_mod_files(&mods_dir);
                self.set_status(format!("{} mod file(s)", self.mod_count), StatusLevel::Neutral);
            }
        });
    }
}

fn setup_theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);

    let dark = Palette {
        bg: BG,
        surface: SURFACE,
        surface_alt: SURFACE_ALT,
        elevated: SURFACE_ALT,
        border: BORDER,
        border_strong: BORDER_STRONG,
        text: TEXT_PRIMARY,
        text_strong: Color32::from_rgb(0xF5, 0xF5, 0xF7),
        text_muted: TEXT_MUTED,
        accent: ACCENT,
        accent_hover: ACCENT_HOVER,
        accent_active: ACCENT_ACTIVE,
        on_accent: BG,
        danger: STATUS_ERR,
        danger_hover: Color32::from_rgb(0xDC, 0x62, 0x62),
        danger_active: Color32::from_rgb(0xAE, 0x42, 0x42),
        on_danger: TEXT_PRIMARY,
        success: STATUS_OK,
        warning: ACCENT,
    };

    theme::apply_with(ctx, dark, Palette::light());
    ctx.set_theme(ThemePreference::Dark);

    // Enforce sharp 0-2px Industrial / Swiss Utility geometry and zero drop shadows.
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.visuals.window_corner_radius = RADIUS;
        s.visuals.menu_corner_radius = RADIUS;
        s.visuals.window_shadow = egui::Shadow::NONE;
        s.visuals.popup_shadow = egui::Shadow::NONE;
        s.visuals.panel_fill = BG;
        s.visuals.extreme_bg_color = Color32::from_rgb(0x0A, 0x0A, 0x0C);
        s.visuals.selection.bg_fill = Color32::from_rgb(0x3A, 0x2D, 0x12);
        s.visuals.selection.stroke = Stroke::new(1.0, ACCENT);

        let w = &mut s.visuals.widgets;
        w.noninteractive.corner_radius = RADIUS;
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        w.inactive.corner_radius = RADIUS;
        w.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        w.hovered.corner_radius = RADIUS;
        w.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
        w.active.corner_radius = RADIUS;
        w.active.bg_stroke = Stroke::new(1.0, ACCENT);
        w.open.corner_radius = RADIUS;
    });
}

fn section_header(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .font(FontId::monospace(10.5))
            .color(TEXT_MUTED),
    );
    ui.add_space(6.0);
}

fn panel_box(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    panel_box_border(ui, BORDER, add_contents);
}

fn panel_box_border(ui: &mut Ui, border: Color32, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

fn accent_button(ui: &mut Ui, text: impl Into<String>, enabled: bool) -> egui::Response {
    let fg = if enabled { BG } else { TEXT_MUTED };
    let bg = if enabled { ACCENT } else { SURFACE_ALT };
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(text.into()).font(FontId::proportional(12.5)).strong().color(fg))
            .fill(bg)
            .stroke(Stroke::new(1.0, if enabled { ACCENT } else { BORDER }))
            .corner_radius(RADIUS)
            .min_size(egui::vec2(0.0, 32.0)),
    )
}

fn outline_button(ui: &mut Ui, text: impl Into<String>, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        Button::new(
            RichText::new(text.into())
                .font(FontId::proportional(12.0))
                .color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED }),
        )
        .fill(SURFACE_ALT)
        .stroke(Stroke::new(1.0, BORDER_STRONG))
        .corner_radius(RADIUS)
        .min_size(egui::vec2(0.0, 30.0)),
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

fn kv_row(ui: &mut Ui, key: &str, val: &str, val_color: Color32) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(key)
                .font(FontId::monospace(11.0))
                .color(TEXT_MUTED),
        );
        ui.add_space(10.0);
        ui.label(
            RichText::new(val)
                .font(FontId::monospace(11.0))
                .color(val_color),
        );
    });
}

fn kv_grid_row(ui: &mut Ui, key: &str, val: &str, val_color: Color32) {
    ui.label(
        RichText::new(key)
            .font(FontId::monospace(11.0))
            .color(TEXT_MUTED),
    );
    ui.label(
        RichText::new(val)
            .font(FontId::monospace(11.0))
            .color(val_color),
    );
    ui.end_row();
}

fn mini_kv(ui: &mut Ui, key: &str, val: &str, active: bool) {
    ui.label(
        RichText::new(key)
            .font(FontId::monospace(10.5))
            .color(TEXT_MUTED),
    );
    ui.label(
        RichText::new(val)
            .font(FontId::monospace(11.5))
            .color(if active { ACCENT } else { TEXT_PRIMARY }),
    );
}

fn probe_row(ui: &mut Ui, p: &HostProbeResult) {
    let fmt_ms = |v: Option<f64>| v.map(|n| format!("{n:.1}ms")).unwrap_or_else(|| "—".into());
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&p.target)
                .font(FontId::monospace(11.5))
                .color(TEXT_PRIMARY),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let fail_c = if p.failures > 0 { STATUS_ERR } else { STATUS_OK };
            ui.label(
                RichText::new(format!("fail {}/{}", p.failures, p.total_samples))
                    .font(FontId::monospace(11.0))
                    .color(fail_c),
            );
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("jit {}", fmt_ms(p.jitter_ms)))
                    .font(FontId::monospace(11.0))
                    .color(TEXT_MUTED),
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
                .color(TEXT_PRIMARY),
            );
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("dns {}", fmt_ms(p.dns_ms)))
                    .font(FontId::monospace(11.0))
                    .color(TEXT_MUTED),
            );
        });
    });
}
