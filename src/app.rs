use crate::api::{Client, Credentials, KeyKind, OrgEnvVar, Resolved, Snapshot, Vault};
use crate::config::Settings;
use crate::envs::{self, Change, Op, Row};
use crate::theme::{self, Role, chip, dialog, field_label};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText};
use std::collections::{BTreeSet, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Matrix,
    Resolve,
    Shared,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Filter {
    All,
    Drift,
    Missing,
}

pub enum Dialog {
    Edit { key: String, env: usize, value: String, show: bool, new: bool },
    AddKey { key: String, value: String, envs: Vec<bool>, sensitive: bool },
    DeleteKey { key: String },
    Promote { from: usize, to: usize, keys: BTreeSet<String>, show: bool },
    Import { env: usize, path: String, text: String, prune: bool },
    Export { env: usize, path: String, shared: bool },
    NewEnv { slug: String, description: String, copy_from: Option<usize> },
    DeleteEnv { env: usize, typed: String },
}

pub enum Msg {
    Connected(Result<(Client, Vec<Vault>), String>),
    Snapshot(Snapshot),
    Org(Vec<OrgEnvVar>),
    Resolved(Resolved),
    /// a dialog's action went through
    Done(String),
    Info(String),
    Error(String),
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

pub struct Account {
    pub open: bool,
    pub key: String,
    pub error: Option<String>,
    pub busy: bool,
}

#[derive(Default)]
pub struct ResolveState {
    pub env: usize,
    pub branch: String,
    pub result: Option<Resolved>,
    pub show: bool,
}

pub struct App {
    pub settings: Settings,
    pub client: Option<Arc<Mutex<Client>>>,
    pub account: Account,
    pub tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub ctx: egui::Context,
    pub busy: usize,

    pub vaults: Vec<Vault>,
    pub snap: Option<Snapshot>,
    pub rows: Vec<Row>,
    pub org: Vec<OrgEnvVar>,

    pub tab: Tab,
    pub filter: Filter,
    pub search: String,
    pub revealed: HashSet<(String, usize)>,
    pub selected: BTreeSet<String>,
    pub dialog: Option<Dialog>,
    pub dialog_error: Option<String>,
    pub resolve: ResolveState,
    pub toast: Option<Toast>,
    sized: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        let settings = Settings::load();
        theme::apply(&cc.egui_ctx, settings.seed, settings.dark);
        let (tx, rx) = channel();
        let mut app = Self {
            settings,
            client: None,
            account: Account { open: false, key: String::new(), error: None, busy: false },
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
            busy: 0,
            vaults: vec![],
            snap: None,
            rows: vec![],
            org: vec![],
            tab: Tab::Matrix,
            filter: Filter::All,
            search: String::new(),
            revealed: HashSet::new(),
            selected: BTreeSet::new(),
            dialog: None,
            dialog_error: None,
            resolve: ResolveState::default(),
            toast: None,
            sized: false,
        };
        let env_key = std::env::var("ONECLAW_API_KEY").ok().filter(|k| !k.trim().is_empty());
        match env_key.or_else(|| (app.settings.remember && !app.settings.api_key.is_empty()).then(|| app.settings.api_key.clone())) {
            Some(k) => app.connect(k, false),
            None => app.account.open = true,
        }
        app
    }

    pub fn info(&mut self, t: impl Into<String>) {
        self.toast = Some(Toast { text: t.into(), error: false, at: Instant::now() });
    }

    pub fn error(&mut self, t: impl Into<String>) {
        self.toast = Some(Toast { text: t.into(), error: true, at: Instant::now() });
    }

    pub fn vault_name(&self) -> String {
        self.vaults.iter().find(|v| v.id == self.settings.vault).map(|v| v.name.clone()).unwrap_or_default()
    }

    pub fn connect(&mut self, key: String, from_form: bool) {
        if from_form {
            self.settings.api_key = if self.settings.remember { key.trim().to_string() } else { String::new() };
            self.settings.save();
        }
        self.account.busy = true;
        self.account.error = None;
        let creds = Credentials {
            base_url: self.settings.base_url(),
            kind: if key.trim().starts_with("ocv_") { KeyKind::Agent } else { self.settings.kind },
            api_key: key.trim().to_string(),
        };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut c = Client::new(creds);
            let r = c.login().and_then(|_| c.vaults());
            let _ = tx.send(Msg::Connected(r.map(|v| (c, v))));
            ctx.request_repaint();
        });
    }

    pub fn bg(&mut self, f: impl FnOnce(&mut Client) -> Vec<Msg> + Send + 'static) {
        let Some(c) = self.client.clone() else { return };
        self.busy += 1;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let msgs = f(&mut c.lock().unwrap());
            for m in msgs {
                let _ = tx.send(m);
            }
            let _ = tx.send(Msg::Info(String::new()));
            ctx.request_repaint();
        });
    }

    pub fn load(&mut self) {
        let vault = self.settings.vault.clone();
        if vault.is_empty() {
            return;
        }
        self.bg(move |c| {
            let mut out = vec![];
            match c.snapshot(&vault) {
                Ok(s) => out.push(Msg::Snapshot(s)),
                Err(e) => out.push(Msg::Error(format!("couldn't load the vault: {e}"))),
            }
            // org vars need an org admin key, it's fine if this one fails
            if let Ok(o) = c.org_env_vars() {
                out.push(Msg::Org(o));
            }
            out
        });
    }

    pub fn select_vault(&mut self, id: String) {
        if id == self.settings.vault && self.snap.is_some() {
            return;
        }
        self.settings.vault = id;
        self.settings.save();
        self.snap = None;
        self.rows.clear();
        self.selected.clear();
        self.revealed.clear();
        self.resolve = ResolveState::default();
        self.load();
    }

    /// run some API work, then reload the vault so the matrix shows the result
    pub fn mutate(&mut self, done: String, f: impl FnOnce(&mut Client, &str) -> Result<(), String> + Send + 'static) {
        let vault = self.settings.vault.clone();
        self.bg(move |c| {
            let mut out = vec![];
            match f(c, &vault) {
                Ok(()) => out.push(Msg::Done(done)),
                Err(e) => out.push(Msg::Error(e)),
            }
            if let Ok(s) = c.snapshot(&vault) {
                out.push(Msg::Snapshot(s));
            }
            if let Ok(o) = c.org_env_vars() {
                out.push(Msg::Org(o));
            }
            out
        });
    }

    pub fn apply_ops(&mut self, ops: Vec<Op>, done: String) {
        self.mutate(done, move |c, v| c.apply(v, &ops).map(|_| ()));
    }

    /// apply a diff to one environment (edit, promote, import all go through here)
    pub fn apply_changes(&mut self, env: &str, changes: &[Change], done: String) {
        let Some(s) = &self.snap else { return };
        let ops = envs::plan(&s.records(), env, changes);
        if ops.is_empty() {
            self.info("Nothing to change");
            return;
        }
        self.apply_ops(ops, done);
    }

    pub fn run_resolve(&mut self) {
        let Some(s) = &self.snap else { return };
        let Some(env) = s.envs.get(self.resolve.env).cloned() else { return };
        let (vault, branch) = (s.vault.clone(), self.resolve.branch.clone());
        self.bg(move |c| match c.resolve(&vault, &env, Some(&branch)) {
            Ok(r) => vec![Msg::Resolved(r)],
            Err(e) => vec![Msg::Error(format!("resolve failed: {e}"))],
        });
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Connected(Ok((client, vaults))) => {
                self.client = Some(Arc::new(Mutex::new(client)));
                self.vaults = vaults;
                if !self.vaults.iter().any(|v| v.id == self.settings.vault) {
                    self.settings.vault = self.vaults.first().map(|v| v.id.clone()).unwrap_or_default();
                }
                self.account = Account { open: false, key: String::new(), error: None, busy: false };
                self.info(format!("Connected · {} vaults", self.vaults.len()));
                self.load();
            }
            Msg::Connected(Err(e)) => {
                self.account.busy = false;
                self.account.error = Some(e);
                self.account.open = true;
            }
            Msg::Snapshot(s) => {
                if s.vault != self.settings.vault {
                    return;
                }
                self.rows = envs::matrix(&s.views());
                self.selected.retain(|k| self.rows.iter().any(|r| &r.key == k));
                if self.resolve.env >= s.envs.len() {
                    self.resolve.env = s.envs.len().saturating_sub(1);
                }
                self.snap = Some(s);
            }
            Msg::Org(o) => self.org = o,
            Msg::Resolved(r) => self.resolve.result = Some(r),
            Msg::Done(t) => {
                self.dialog = None;
                self.dialog_error = None;
                self.resolve.result = None;
                self.info(t);
            }
            Msg::Info(s) if s.is_empty() => self.busy = self.busy.saturating_sub(1),
            Msg::Info(s) => self.info(s),
            Msg::Error(e) => {
                if self.dialog.is_some() {
                    self.dialog_error = Some(e);
                } else {
                    self.error(e);
                }
            }
        }
    }

    // --- chrome ---

    fn top_bar(&mut self, ctx: &egui::Context) {
        let sc = theme::scheme(ctx);
        egui::TopBottomPanel::top("top")
            .show_separator_line(false)
            .exact_height(60.0)
            .frame(sc.panel(sc.surface_container_low).inner_margin(Margin::symmetric(16, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    theme::icon_tile(ui, &sc, "⚡", 36.0);
                    ui.label(RichText::new("Env Studio").size(19.0).color(sc.on_surface));
                    ui.label(RichText::new("for 1Claw").color(sc.on_surface_variant));
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button(RichText::new("🎨").size(16.0).color(sc.on_surface_variant), |ui| self.palette_menu(ui, ctx));
                        if self.client.is_some() {
                            let b = egui::Button::new(RichText::new("✔  1Claw connected").color(sc.on_success_container))
                                .fill(sc.success_container)
                                .corner_radius(CornerRadius::same(18))
                                .min_size(egui::vec2(0.0, 34.0));
                            if ui.add(b).clicked() {
                                self.account.open = true;
                            }
                            if ui.add(sc.text_button("⟳ Reload", sc.primary)).on_hover_text("Fetch the vault again").clicked() {
                                self.load();
                            }
                        } else if ui.add(sc.filled("🔑  Connect 1Claw").min_size(egui::vec2(0.0, 36.0))).clicked() {
                            self.account.open = true;
                        }
                        if self.busy > 0 || self.account.busy {
                            ui.add(egui::Spinner::new().color(sc.primary));
                        }
                    });
                });
            });
    }

    fn palette_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let sc = theme::scheme(ctx);
        ui.label(RichText::new("Color").small().color(sc.on_surface_variant));
        let default = Settings::default().seed;
        ui.horizontal(|ui| {
            let mut seeds: Vec<([u8; 3], &str)> = vec![(default, "Deep cyan")];
            seeds.extend(theme::SEEDS.iter().filter(|(s, _)| *s != default).cloned());
            for (seed, name) in seeds {
                let c = Color32::from_rgb(seed[0], seed[1], seed[2]);
                if theme::swatch(ui, c, seed == self.settings.seed, sc.on_surface).on_hover_text(name).clicked() {
                    self.settings.seed = seed;
                    theme::apply(ctx, self.settings.seed, self.settings.dark);
                    self.settings.save();
                }
            }
        });
        ui.horizontal(|ui| {
            for (dark, lab) in [(false, "☀ Light"), (true, "🌙 Dark")] {
                if ui.selectable_label(self.settings.dark == dark, lab).clicked() {
                    self.settings.dark = dark;
                    theme::apply(ctx, self.settings.seed, dark);
                    self.settings.save();
                }
            }
        });
    }

    fn account_dialog(&mut self, ctx: &egui::Context) {
        if !self.account.open {
            return;
        }
        let sc = theme::scheme(ctx);
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut go = None;
        let mut disconnect = false;
        dialog(ctx, "1Claw account", |ui| {
            ui.set_width(430.0);
            if self.client.is_some() {
                ui.horizontal(|ui| {
                    chip(ui, &sc, "connected", Role::Success);
                    ui.label(RichText::new(format!("{} vaults", self.vaults.len())).color(sc.on_surface_variant));
                });
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(sc.filled("Done")).clicked() {
                        close = true;
                    }
                    if ui.add(sc.text_button("Disconnect", sc.error)).clicked() {
                        disconnect = true;
                    }
                });
                return;
            }
            ui.label(RichText::new("Env Studio reads and writes your vaults' environment variables with a 1Claw API key.").color(sc.on_surface_variant));
            ui.add_space(10.0);
            field_label(ui, &sc, "API key");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.account.key)
                    .password(true)
                    .hint_text("1ck_... or ocv_...")
                    .margin(Margin::symmetric(14, 10))
                    .desired_width(f32::INFINITY),
            );
            ui.checkbox(&mut self.settings.remember, "Remember me")
                .on_hover_text("Keeps the key in the settings file (plain text, readable only by you). The CLI uses it too.");
            egui::CollapsingHeader::new(RichText::new("Advanced").color(sc.on_surface_variant)).show(ui, |ui| {
                field_label(ui, &sc, "API base URL");
                ui.add(egui::TextEdit::singleline(&mut self.settings.base_url).margin(Margin::symmetric(14, 10)).desired_width(f32::INFINITY));
            });
            if let Some(e) = &self.account.error {
                ui.add_space(6.0);
                egui::Frame::new().fill(sc.error_container).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("⚠ {e}")).color(sc.on_error_container));
                });
            }
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ok = !self.account.key.trim().is_empty() && !self.account.busy;
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(ok, sc.filled(if self.account.busy { "Connecting..." } else { "Connect" })).clicked() || enter) && ok {
                    go = Some(self.account.key.clone());
                }
                if ui.add(sc.text_button("Not now", sc.primary)).clicked() {
                    close = true;
                }
            });
        });
        if let Some(k) = go {
            self.connect(k, true);
        }
        if disconnect {
            self.client = None;
            self.vaults.clear();
            self.snap = None;
            self.rows.clear();
            self.settings.api_key.clear();
            self.settings.save();
        }
        if close {
            self.account.open = false;
            self.settings.save();
        }
    }

    fn snackbar(&mut self, ctx: &egui::Context) {
        let Some(t) = &self.toast else { return };
        if t.at.elapsed() >= Duration::from_secs(if t.error { 8 } else { 5 }) {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        let sc = theme::scheme(ctx);
        let (bg, fg) = if t.error { (sc.error_container, sc.on_error_container) } else { (sc.on_surface, sc.surface) };
        let mut dismiss = false;
        egui::Area::new(egui::Id::new("snackbar"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -20.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(16, 12)).shadow(ctx.style().visuals.popup_shadow).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&t.text).color(fg));
                        ui.add_space(12.0);
                        if ui.add(sc.text_button("Dismiss", if t.error { sc.error } else { sc.primary_container })).clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
        if dismiss {
            self.toast = None;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        if !self.sized {
            self.sized = true;
            let r = ctx.screen_rect();
            if r.width() < 800.0 || r.height() < 500.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1240.0, 780.0)));
            }
        }

        self.top_bar(ctx);
        crate::ui::show(self, ctx);
        crate::ui::dialogs(self, ctx);
        self.account_dialog(ctx);
        self.snackbar(ctx);
    }
}
