use crate::api::Snapshot;
use crate::app::{App, Dialog, Filter, Tab};
use crate::config;
use crate::envs::{self, Change, Op, Row, Vars};
use crate::theme::{self, Role, Scheme, chip, dialog, field_label, segmented};
use eframe::egui::{self, Color32, CornerRadius, FontId, Margin, RichText, Stroke};

const KEY_W: f32 = 225.0;
const ROW_H: f32 = 42.0;

/// one fixed color per environment, like lines on a metro map
pub fn env_color(slug: &str, idx: usize) -> Color32 {
    match slug {
        "development" | "dev" => Color32::from_rgb(0x2E, 0x9E, 0x4F),
        "preview" => Color32::from_rgb(0x8E, 0x5B, 0xD0),
        "staging" => Color32::from_rgb(0xF0, 0x8A, 0x24),
        "production" | "prod" => Color32::from_rgb(0xE0, 0x41, 0x3A),
        _ => [Color32::from_rgb(0x1E, 0x88, 0xE5), Color32::from_rgb(0x00, 0x89, 0x7B), Color32::from_rgb(0xD8, 0x1B, 0x60), Color32::from_rgb(0x8D, 0x6E, 0x63)][idx % 4],
    }
}

fn group_color(sc: &Scheme, g: usize) -> Color32 {
    [sc.primary, sc.tertiary, Color32::from_rgb(0xC2, 0x6A, 0x00), Color32::from_rgb(0x6D, 0x4C, 0x41)][g % 4]
}

fn pane(sc: &Scheme) -> egui::Frame {
    egui::Frame::new().fill(sc.surface_container_low).inner_margin(Margin { left: 0, right: 12, top: 0, bottom: 12 })
}

fn right_row(ui: &mut egui::Ui, h: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), egui::Layout::right_to_left(egui::Align::Center), add);
}

/// fixed size, left aligned cell (allocate_ui_with_layout alone shrinks to its content)
fn fixed<R>(ui: &mut egui::Ui, w: f32, h: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(egui::vec2(w, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(egui::vec2(w, h));
        add(ui)
    })
    .inner
}

fn mono(t: impl Into<String>) -> RichText {
    RichText::new(t).monospace()
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let sc = theme::scheme(ctx);
    drawer(app, ctx, &sc);
    egui::CentralPanel::default().frame(pane(&sc)).show(ctx, |ui| {
        egui::Frame::new().fill(sc.surface).corner_radius(CornerRadius::same(24)).inner_margin(Margin::same(22)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let Some(snap) = app.snap.clone() else {
                empty(app, ui, &sc);
                return;
            };
            header(app, ui, &sc, &snap);
            match app.tab {
                Tab::Matrix => matrix(app, ui, &sc, &snap),
                Tab::Resolve => resolve(app, ui, &sc, &snap),
                Tab::Shared => shared(app, ui, &sc, &snap),
            }
        });
    });
}

fn empty(app: &mut App, ui: &mut egui::Ui, sc: &Scheme) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("⚡").size(46.0).color(sc.primary));
        if app.client.is_none() {
            ui.label(RichText::new("Connect a 1Claw key to see your vaults' environments side by side.").size(16.0).color(sc.on_surface_variant));
            ui.add_space(8.0);
            if ui.add(sc.filled("🔑  Connect 1Claw")).clicked() {
                app.account.open = true;
            }
        } else if app.vaults.is_empty() {
            ui.label(RichText::new("No vaults yet.").size(16.0).color(sc.on_surface_variant));
        } else {
            ui.label(RichText::new("Loading the vault...").size(16.0).color(sc.on_surface_variant));
        }
    });
}

// ---------- left drawer ----------

fn drawer(app: &mut App, ctx: &egui::Context, sc: &Scheme) {
    egui::SidePanel::left("nav")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(250.0)
        .frame(sc.panel(sc.surface_container_low).inner_margin(Margin::symmetric(12, 12)))
        .show(ctx, |ui| {
            ui.label(RichText::new(format!("VAULTS · {}", app.vaults.len())).small().strong().color(sc.on_surface_variant));
            ui.add_space(2.0);
            let mut pick = None;
            for v in &app.vaults {
                if theme::nav_item(ui, sc, &format!("🔒  {}", v.name), v.id == app.settings.vault, 40.0).clicked() {
                    pick = Some(v.id.clone());
                }
            }
            if let Some(id) = pick {
                app.select_vault(id);
            }
            let Some(snap) = app.snap.clone() else { return };
            ui.add_space(14.0);
            ui.label(RichText::new(format!("ENVIRONMENTS · {}", snap.envs.len())).small().strong().color(sc.on_surface_variant));
            ui.add_space(4.0);
            let views = snap.views();
            for (i, e) in snap.envs.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
                let p = ui.painter();
                if resp.hovered() {
                    p.rect_filled(rect, CornerRadius::same(12), theme::mix(sc.surface_container_low, sc.on_surface, 0.06));
                }
                let col = env_color(e, i);
                // a short piece of "line" with a station dot
                let y = rect.center().y;
                p.line_segment([egui::pos2(rect.left() + 8.0, y), egui::pos2(rect.left() + 34.0, y)], Stroke::new(6.0f32, col));
                p.circle_filled(egui::pos2(rect.left() + 21.0, y), 6.5, sc.surface);
                p.circle_stroke(egui::pos2(rect.left() + 21.0, y), 6.5, Stroke::new(3.0f32, col));
                p.text(egui::pos2(rect.left() + 46.0, y - 9.0), egui::Align2::LEFT_CENTER, e, FontId::proportional(14.5), sc.on_surface);
                let custom = !snap.builtin(e);
                let sub = format!("{} vars{}", views[i].len(), if custom { " · custom" } else { "" });
                p.text(egui::pos2(rect.left() + 46.0, y + 9.0), egui::Align2::LEFT_CENTER, sub, FontId::proportional(11.5), sc.on_surface_variant);
                if custom {
                    let b = egui::Rect::from_center_size(egui::pos2(rect.right() - 20.0, y), egui::vec2(30.0, 30.0));
                    let r = ui.put(b, egui::Button::new(RichText::new("🗑").color(sc.on_surface_variant)).frame(false)).on_hover_text("Delete this environment");
                    if r.clicked() {
                        app.dialog = Some(Dialog::DeleteEnv { env: i, typed: String::new() });
                    }
                }
                if let Some(d) = snap.meta(e).and_then(|m| m.description.clone()) {
                    resp.on_hover_text(d);
                }
            }
            ui.add_space(6.0);
            if ui.add(sc.tonal("+  New environment").min_size(egui::vec2(ui.available_width(), 38.0))).clicked() {
                app.dialog = Some(Dialog::NewEnv { slug: String::new(), description: String::new(), copy_from: None });
            }
        });
}

// ---------- header + tabs ----------

fn header(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, snap: &Snapshot) {
    let drift = app.rows.iter().filter(|r| r.groups > 1).count();
    let missing = app.rows.iter().filter(|r| r.missing > 0).count();
    let shared = app.rows.iter().filter(|r| r.shared).count();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(app.vault_name()).size(24.0).strong().color(sc.on_surface));
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} keys across {} environments", app.rows.len(), snap.envs.len())).color(sc.on_surface_variant));
                if drift > 0 {
                    chip(ui, sc, &format!("≠ {drift} differ"), Role::Tertiary);
                }
                if missing > 0 {
                    chip(ui, sc, &format!("⚠ {missing} missing somewhere"), Role::Error);
                }
                if shared > 0 {
                    chip(ui, sc, &format!("🔗 {shared} shared"), Role::Primary);
                }
            });
        });
        // right aligned by hand, a right_to_left layout would flip the tab order
        ui.add_space((ui.available_width() - 330.0).max(0.0));
        segmented(ui, sc, &mut app.tab, &[(Tab::Matrix, "Matrix"), (Tab::Resolve, "Resolve"), (Tab::Shared, "Shared vars")]);
    });
    ui.add_space(12.0);
}

// ---------- matrix ----------

enum Act {
    Toggle(String, usize),
    Edit(String, usize),
    Remove(String, usize),
    Copy(String),
    DeleteKey(String),
}

fn matrix(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, snap: &Snapshot) {
    ui.horizontal(|ui| {
        ui.add_sized(egui::vec2(220.0, 38.0), egui::TextEdit::singleline(&mut app.search).hint_text("🔍  Filter keys").margin(Margin::symmetric(14, 9)));
        segmented(ui, sc, &mut app.filter, &[(Filter::All, "All"), (Filter::Drift, "Drift"), (Filter::Missing, "Missing")]);
        right_row(ui, 40.0, |ui| {
            if ui.add(sc.tonal("💾 Export")).on_hover_text("Write an environment to a .env file").clicked() {
                app.dialog = Some(Dialog::Export { env: 0, path: String::new(), shared: true });
            }
            if ui.add(sc.tonal("📥 Import")).on_hover_text("Load a .env file into an environment").clicked() {
                app.dialog = Some(Dialog::Import { env: 0, path: String::new(), text: String::new(), prune: false });
            }
            let n = app.selected.len();
            let label = if n > 0 { format!("🚀 Promote {n}") } else { "🚀 Promote".into() };
            if ui.add(sc.filled(&label)).on_hover_text("Copy values from one environment to another").clicked() {
                open_promote(app, snap);
            }
            if ui.add(sc.tonal("+ Key")).clicked() {
                let sensitive = false;
                app.dialog = Some(Dialog::AddKey { key: String::new(), value: String::new(), envs: vec![true; snap.envs.len()], sensitive });
            }
        });
    });
    ui.add_space(4.0);
    legend(ui, sc);
    ui.add_space(6.0);

    let n = snap.envs.len().max(1);
    let col_w = ((ui.available_width() - KEY_W - 30.0 - 8.0 * n as f32) / n as f32).clamp(140.0, 320.0);
    let q = app.search.trim().to_uppercase();
    let rows: Vec<&Row> = app
        .rows
        .iter()
        .filter(|r| q.is_empty() || r.key.contains(&q))
        .filter(|r| match app.filter {
            Filter::All => true,
            Filter::Drift => r.drift(),
            Filter::Missing => r.missing > 0,
        })
        .collect();

    // header: one colored line per environment
    let mut all_sel = !rows.is_empty() && rows.iter().all(|r| app.selected.contains(&r.key));
    let mut toggle_all = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        fixed(ui, 22.0, 44.0, |ui| {
            if ui.checkbox(&mut all_sel, "").on_hover_text("Select all shown").changed() {
                toggle_all = true;
            }
        });
        fixed(ui, KEY_W, 44.0, |ui| {
            ui.label(RichText::new("KEY").small().strong().color(sc.on_surface_variant));
        });
        for (i, e) in snap.envs.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(col_w, 44.0), egui::Sense::hover());
            let p = ui.painter();
            let col = env_color(e, i);
            p.rect_filled(egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 4.0), egui::vec2(col_w, 7.0)), CornerRadius::same(4), col);
            p.text(rect.left_bottom() + egui::vec2(2.0, -6.0), egui::Align2::LEFT_BOTTOM, e, FontId::proportional(15.0), sc.on_surface);
        }
    });
    if toggle_all {
        for r in &rows {
            if all_sel {
                app.selected.insert(r.key.clone());
            } else {
                app.selected.remove(&r.key);
            }
        }
    }

    let mut acts = vec![];
    let mut sel_toggle = vec![];
    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 26.0).show(ui, |ui| {
        if rows.is_empty() {
            ui.add_space(20.0);
            ui.label(RichText::new(if app.rows.is_empty() { "No variables yet. Add a key or import a .env file." } else { "Nothing matches the filter." }).color(sc.on_surface_variant));
        }
        for r in &rows {
            let selected = app.selected.contains(&r.key);
            let top = ui.cursor().min;
            let full = egui::Rect::from_min_size(top - egui::vec2(4.0, 2.0), egui::vec2(ui.available_width() + 4.0, ROW_H + 4.0));
            if selected {
                ui.painter().rect_filled(full, CornerRadius::same(12), theme::mix(sc.surface, sc.secondary_container, 0.7));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                fixed(ui, 22.0, ROW_H, |ui| {
                    let mut s = selected;
                    if ui.checkbox(&mut s, "").changed() {
                        sel_toggle.push(r.key.clone());
                    }
                });
                fixed(ui, KEY_W, ROW_H, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let k = ui.add(egui::Label::new(mono(&r.key).color(sc.on_surface).size(13.5)).truncate().sense(egui::Sense::click()));
                    k.context_menu(|ui| {
                        if ui.button("🗑 Delete key everywhere").clicked() {
                            acts.push(Act::DeleteKey(r.key.clone()));
                            ui.close_menu();
                        }
                    });
                    let sens = snap.vars.iter().any(|v| v.key == r.key && v.sensitive);
                    if sens {
                        ui.label(RichText::new("🔒").small().color(sc.on_surface_variant)).on_hover_text("sensitive: hidden in list responses");
                    }
                    if r.shared {
                        chip(ui, sc, "shared", Role::Primary);
                    }
                });
                for (i, c) in r.cells.iter().enumerate() {
                    let revealed = app.revealed.contains(&(r.key.clone(), i));
                    let resp = cell(ui, sc, col_w, r, c.as_ref(), revealed);
                    let env = &snap.envs[i];
                    if resp.double_clicked() {
                        acts.push(Act::Edit(r.key.clone(), i));
                    } else if resp.clicked() {
                        if c.is_some() {
                            acts.push(Act::Toggle(r.key.clone(), i));
                        } else {
                            acts.push(Act::Edit(r.key.clone(), i));
                        }
                    }
                    resp.context_menu(|ui| {
                        if ui.button(if c.is_some() { "✏ Edit value" } else { "+ Add value here" }).clicked() {
                            acts.push(Act::Edit(r.key.clone(), i));
                            ui.close_menu();
                        }
                        if let Some(c) = c {
                            if ui.button(if revealed { "🙈 Hide" } else { "👁 Reveal" }).clicked() {
                                acts.push(Act::Toggle(r.key.clone(), i));
                                ui.close_menu();
                            }
                            if let Some(v) = &c.entry.value {
                                if ui.button("📋 Copy value").clicked() {
                                    acts.push(Act::Copy(v.clone()));
                                    ui.close_menu();
                                }
                            }
                            if !c.entry.shared && ui.button(format!("🗑 Remove from {env}")).clicked() {
                                acts.push(Act::Remove(r.key.clone(), i));
                                ui.close_menu();
                            }
                        }
                    });
                }
            });
        }
    });
    let hidden = snap.branch_overrides();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "Click a value to reveal it, double-click to edit, right-click for more.{}",
                if hidden > 0 { format!("  {hidden} git branch override(s) not shown, see Resolve.") } else { String::new() }
            ))
            .small()
            .color(sc.on_surface_variant),
        );
    });

    for k in sel_toggle {
        if !app.selected.remove(&k) {
            app.selected.insert(k);
        }
    }
    for a in acts {
        match a {
            Act::Toggle(k, i) => {
                if !app.revealed.remove(&(k.clone(), i)) {
                    app.revealed.insert((k, i));
                }
            }
            Act::Edit(key, env) => {
                let row = app.rows.iter().find(|r| r.key == key);
                let present = row.and_then(|r| r.cells[env].as_ref());
                let value = present.and_then(|c| c.entry.value.clone()).unwrap_or_default();
                app.dialog_error = None;
                app.dialog = Some(Dialog::Edit { key, env, value, show: false, new: present.is_none() });
            }
            Act::Remove(key, env) => {
                let e = snap.envs[env].clone();
                let ch = [Change::Remove { key: key.clone(), old: String::new() }];
                app.apply_changes(&e, &ch, format!("Removed {key} from {e}"));
            }
            Act::Copy(v) => {
                ui.ctx().copy_text(v);
                app.info("Copied. Careful where you paste it.");
            }
            Act::DeleteKey(k) => app.dialog = Some(Dialog::DeleteKey { key: k }),
        }
    }
}

fn legend(ui: &mut egui::Ui, sc: &Scheme) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let dot = |ui: &mut egui::Ui, c: Color32, t: &str| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 8.0, c);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, t, FontId::proportional(10.5), Color32::WHITE);
        };
        dot(ui, sc.success, "=");
        ui.label(RichText::new("same everywhere").small().color(sc.on_surface_variant));
        ui.add_space(8.0);
        dot(ui, group_color(sc, 0), "A");
        dot(ui, group_color(sc, 1), "B");
        ui.label(RichText::new("same letter = same value").small().color(sc.on_surface_variant));
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(26.0, 16.0), egui::Sense::hover());
        dashed(ui.painter(), r, sc.error);
        ui.label(RichText::new("missing").small().color(sc.on_surface_variant));
        ui.add_space(8.0);
        chip(ui, sc, "shared", Role::Primary);
        ui.label(RichText::new("org var linked to this vault").small().color(sc.on_surface_variant));
    });
}

fn dashed(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.5f32, c), 5.0, 4.0));
}

fn cell(ui: &mut egui::Ui, sc: &Scheme, w: f32, row: &Row, c: Option<&envs::Cell>, revealed: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H - 4.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let hover = resp.hovered();
    let Some(c) = c else {
        dashed(p, rect.shrink(2.0), if hover { sc.error } else { sc.error.gamma_multiply(0.6) });
        let t = if hover { "+ add value" } else { "missing" };
        p.text(rect.center(), egui::Align2::CENTER_CENTER, t, FontId::proportional(12.5), sc.error);
        return resp;
    };
    let mut fill = if c.entry.shared { theme::mix(sc.surface_container_high, sc.primary_container, 0.45) } else { sc.surface_container_high };
    if hover {
        fill = theme::mix(fill, sc.on_surface, 0.06);
    }
    p.rect_filled(rect, CornerRadius::same(10), fill);
    let dc = egui::pos2(rect.left() + 16.0, rect.center().y);
    match c.group {
        Some(_) if row.groups == 1 => {
            p.circle_filled(dc, 9.0, sc.success);
            p.text(dc, egui::Align2::CENTER_CENTER, "=", FontId::proportional(12.0), Color32::WHITE);
        }
        Some(g) => {
            p.circle_filled(dc, 9.0, group_color(sc, g));
            p.text(dc, egui::Align2::CENTER_CENTER, ((b'A' + (g as u8 % 26)) as char).to_string(), FontId::proportional(11.0), Color32::WHITE);
        }
        None => {
            p.circle_stroke(dc, 8.0, Stroke::new(1.5f32, sc.outline));
        }
    }
    let text = match (&c.entry.value, revealed) {
        (None, _) => "🔒 can't read".to_string(),
        (Some(v), true) if v.is_empty() => "(empty)".into(),
        (Some(v), true) => v.replace('\n', "⏎"),
        (Some(_), false) => "••••••••".into(),
    };
    let fg = if revealed { sc.on_surface } else { sc.on_surface_variant };
    let tag_w = if c.entry.shared { 46.0 } else { 0.0 };
    let clip = egui::Rect::from_min_max(egui::pos2(rect.left() + 30.0, rect.top()), egui::pos2(rect.right() - 6.0 - tag_w, rect.bottom()));
    let g = p.layout_no_wrap(text, FontId::monospace(13.0), fg);
    p.with_clip_rect(clip).galley(egui::pos2(clip.left(), rect.center().y - g.size().y / 2.0), g, fg);
    if c.entry.shared {
        p.text(egui::pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, "shared", FontId::proportional(11.0), sc.primary);
    }
    resp
}

fn open_promote(app: &mut App, snap: &Snapshot) {
    let n = snap.envs.len();
    if n < 2 {
        app.error("Need at least two environments to promote between");
        return;
    }
    // staging -> production when both exist, otherwise the last two
    let to = snap.index("production").unwrap_or(n - 1);
    let from = snap.index("staging").filter(|f| *f != to).unwrap_or(if to == 0 { 1 } else { to - 1 });
    let keys = if app.selected.is_empty() {
        promote_changes(snap, from, to, None).iter().map(|c| c.key().to_string()).collect()
    } else {
        app.selected.clone()
    };
    app.dialog_error = None;
    app.dialog = Some(Dialog::Promote { from, to, keys, show: false });
}

/// source side counts only the vault's own values, shared org vars aren't copied
fn promote_changes(snap: &Snapshot, from: usize, to: usize, keys: Option<&[String]>) -> Vec<Change> {
    let src: Vars = snap.view(&snap.envs[from]).into_iter().filter(|(_, e)| !e.shared).filter_map(|(k, e)| e.value.map(|v| (k, v))).collect();
    let dst = envs::values(&snap.view(&snap.envs[to]));
    let all: Vec<String> = src.keys().cloned().collect();
    envs::promote(&src, &dst, keys.unwrap_or(&all))
}

// ---------- resolve ----------

fn resolve(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, snap: &Snapshot) {
    ui.label(RichText::new("What a process actually gets for an environment: org shared vars, then the vault's own, then git branch overrides on top.").color(sc.on_surface_variant));
    ui.add_space(8.0);
    let mut go = app.resolve.result.is_none() && app.busy == 0;
    ui.horizontal(|ui| {
        let before = app.resolve.env;
        egui::ComboBox::from_id_salt("res_env").width(170.0).selected_text(snap.envs.get(app.resolve.env).cloned().unwrap_or_default()).show_ui(ui, |ui| {
            for (i, e) in snap.envs.iter().enumerate() {
                ui.selectable_value(&mut app.resolve.env, i, RichText::new(e).color(env_color(e, i)));
            }
        });
        if before != app.resolve.env {
            go = true;
        }
        let r = ui.add_sized(egui::vec2(220.0, 36.0), egui::TextEdit::singleline(&mut app.resolve.branch).hint_text("git branch (optional)").margin(Margin::symmetric(12, 8)));
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            go = true;
        }
        if ui.add(sc.filled("▶ Resolve")).clicked() {
            go = true;
        }
        ui.checkbox(&mut app.resolve.show, "show values");
    });
    if go {
        app.run_resolve();
    }
    ui.add_space(8.0);
    let Some(res) = app.resolve.result.clone() else { return };
    let env = res.environment.clone();
    ui.horizontal(|ui| {
        let by = |s: &str| res.sources.values().filter(|x| x.as_str() == s).count();
        ui.label(RichText::new(format!("{} vars for {env}", res.vars.len())).strong().color(sc.on_surface));
        chip(ui, sc, &format!("{} vault", by("vault")), Role::Neutral);
        chip(ui, sc, &format!("{} shared", by("shared")), Role::Primary);
        if by("branch_override") > 0 {
            chip(ui, sc, &format!("{} branch override", by("branch_override")), Role::Tertiary);
        }
    });
    ui.add_space(6.0);
    let h = (ui.available_height() - 120.0).max(120.0);
    egui::Frame::new().fill(sc.surface_container).corner_radius(CornerRadius::same(16)).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        egui::ScrollArea::vertical().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
            for (k, v) in &res.vars {
                let src = res.sources.get(k).map(String::as_str).unwrap_or("vault");
                ui.horizontal(|ui| {
                    fixed(ui, KEY_W, 28.0, |ui| {
                        ui.add(egui::Label::new(mono(k).color(sc.on_surface)).truncate());
                    });
                    fixed(ui, ui.available_width() - 130.0, 28.0, |ui| {
                        let shown = if app.resolve.show { v.replace('\n', "⏎") } else { "••••••••".into() };
                        ui.add(egui::Label::new(mono(shown).color(sc.on_surface_variant)).truncate());
                    });
                    let role = match src {
                        "shared" => Role::Primary,
                        "branch_override" => Role::Tertiary,
                        _ => Role::Neutral,
                    };
                    chip(ui, sc, &src.replace('_', " "), role);
                });
            }
        });
    });
    ui.add_space(8.0);
    field_label(ui, sc, "USE IT WITHOUT A .ENV FILE");
    let vault = app.vault_name();
    let b = if app.resolve.branch.trim().is_empty() { String::new() } else { format!(" --branch {}", app.resolve.branch.trim()) };
    let snippet = format!("env-studio run {vault} {env}{b} -- npm start\nenv-studio diff {vault} staging production --keys   # exit 1 on drift, for CI");
    ui.add(egui::TextEdit::multiline(&mut snippet.as_str()).font(egui::TextStyle::Monospace).desired_rows(2).desired_width(f32::INFINITY));
}

// ---------- org shared vars ----------

fn shared(app: &mut App, ui: &mut egui::Ui, sc: &Scheme, snap: &Snapshot) {
    let vault = snap.vault.clone();
    let name = app.vault_name();
    ui.label(RichText::new(format!("Org-wide variables. Link one to {name} and every environment it covers gets it, unless the vault sets its own value.")).color(sc.on_surface_variant));
    ui.add_space(8.0);
    if app.org.is_empty() {
        ui.label(RichText::new("No org shared variables, or this key can't read them.").color(sc.on_surface_variant));
        return;
    }
    let mut todo: Option<(String, String, bool)> = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for o in &app.org {
            let linked = o.linked_vaults.contains(&vault);
            let fill = if linked { theme::mix(sc.surface_container, sc.primary_container, 0.35) } else { sc.surface_container };
            egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(16)).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(mono(&o.key).size(14.5).strong().color(sc.on_surface));
                            if o.sensitive {
                                ui.label(RichText::new("🔒").small().color(sc.on_surface_variant));
                            }
                            if linked {
                                chip(ui, sc, &format!("linked to {name}"), Role::Primary);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (i, e) in snap.envs.iter().enumerate() {
                                if o.environments.contains(e) {
                                    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                                    ui.painter().circle_filled(r.center(), 5.0, env_color(e, i));
                                    ui.label(RichText::new(e).small().color(sc.on_surface_variant));
                                    ui.add_space(6.0);
                                }
                            }
                            let others = o.linked_vaults.iter().filter(|v| **v != vault).count();
                            ui.label(RichText::new(format!("· used by {others} other vault{}", if others == 1 { "" } else { "s" })).small().color(sc.on_surface_variant));
                        });
                        if let Some(c) = o.comment.as_deref().filter(|c| !c.is_empty()) {
                            ui.label(RichText::new(c).small().italics().color(sc.on_surface_variant));
                        }
                    });
                    right_row(ui, 44.0, |ui| {
                        if linked {
                            if ui.add(sc.tonal("Unlink")).clicked() {
                                todo = Some((o.id.clone(), o.key.clone(), false));
                            }
                        } else if ui.add(sc.filled("🔗 Link")).clicked() {
                            todo = Some((o.id.clone(), o.key.clone(), true));
                        }
                        // vault overrides win over shared, worth pointing out
                        let overridden: Vec<&str> = snap
                            .envs
                            .iter()
                            .filter(|e| o.environments.contains(e) && snap.record(&o.key, e).is_some())
                            .map(String::as_str)
                            .collect();
                        if linked && !overridden.is_empty() {
                            ui.label(RichText::new(format!("vault overrides it in {}", overridden.join(", "))).small().color(sc.tertiary));
                        }
                    });
                });
            });
            ui.add_space(6.0);
        }
    });
    if let Some((id, key, link)) = todo {
        let msg = if link { format!("Linked {key} to {name}") } else { format!("Unlinked {key} from {name}") };
        app.mutate(msg, move |c, v| if link { c.link(&id, v) } else { c.unlink(&id, v) });
    }
}

// ---------- dialogs ----------

fn buttons(ui: &mut egui::Ui, sc: &Scheme, ok_label: &str, ok_enabled: bool, danger: bool) -> (bool, bool) {
    let (mut ok, mut cancel) = (false, false);
    ui.add_space(10.0);
    right_row(ui, 40.0, |ui| {
        let b = if danger { sc.danger(ok_label).min_size(egui::vec2(0.0, 40.0)) } else { sc.filled(ok_label) };
        if ui.add_enabled(ok_enabled, b).clicked() {
            ok = true;
        }
        if ui.add(sc.text_button("Cancel", sc.primary)).clicked() {
            cancel = true;
        }
    });
    (ok, cancel)
}

fn error_box(ui: &mut egui::Ui, sc: &Scheme, e: &str) {
    egui::Frame::new().fill(sc.error_container).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(format!("⚠ {e}")).color(sc.on_error_container));
    });
}

fn note(ui: &mut egui::Ui, sc: &Scheme, t: &str, warn: bool) {
    let (bg, fg) = if warn { (sc.tertiary_container, sc.on_tertiary_container) } else { (sc.surface_container_highest, sc.on_surface_variant) };
    egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t).color(fg));
    });
}

fn env_combo(ui: &mut egui::Ui, id: &str, envs: &[String], v: &mut usize) {
    egui::ComboBox::from_id_salt(id).width(160.0).selected_text(RichText::new(envs.get(*v).cloned().unwrap_or_default()).color(env_color(envs.get(*v).map(String::as_str).unwrap_or(""), *v))).show_ui(ui, |ui| {
        for (i, e) in envs.iter().enumerate() {
            ui.selectable_value(v, i, RichText::new(e).color(env_color(e, i)));
        }
    });
}

fn show_val(v: &str, show: bool) -> String {
    if show {
        let one = v.replace('\n', "⏎");
        if one.chars().count() > 38 { format!("{}…", one.chars().take(37).collect::<String>()) } else { one }
    } else {
        "••••••".into()
    }
}

/// the list of +/~/- lines every "are you sure" dialog shows
fn diff_list(ui: &mut egui::Ui, sc: &Scheme, changes: &[Change], show: bool, mut pick: Option<&mut std::collections::BTreeSet<String>>) {
    egui::Frame::new().fill(sc.surface_container).corner_radius(CornerRadius::same(14)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            if changes.is_empty() {
                ui.label(RichText::new("No differences, nothing to do.").color(sc.on_surface_variant));
            }
            for c in changes {
                ui.horizontal(|ui| {
                    if let Some(p) = pick.as_deref_mut() {
                        let mut on = p.contains(c.key());
                        if ui.checkbox(&mut on, "").changed() {
                            if on {
                                p.insert(c.key().to_string());
                            } else {
                                p.remove(c.key());
                            }
                        }
                    }
                    let (role, word) = match c {
                        Change::Add { .. } => (Role::Success, "add"),
                        Change::Update { .. } => (Role::Tertiary, "change"),
                        Change::Remove { .. } => (Role::Error, "delete"),
                    };
                    fixed(ui, 64.0, 26.0, |ui| chip(ui, sc, word, role));
                    fixed(ui, 210.0, 26.0, |ui| {
                        ui.add(egui::Label::new(mono(c.key()).color(sc.on_surface)).truncate());
                    });
                    let detail = match c {
                        Change::Add { new, .. } => show_val(new, show),
                        Change::Update { old, new, .. } => format!("{}  →  {}", show_val(old, show), show_val(new, show)),
                        Change::Remove { old, .. } => format!("{} (was)", show_val(old, show)),
                    };
                    ui.add(egui::Label::new(mono(detail).size(12.5).color(sc.on_surface_variant)).truncate());
                });
            }
        });
    });
}

pub fn dialogs(app: &mut App, ctx: &egui::Context) {
    let Some(mut d) = app.dialog.take() else { return };
    let Some(snap) = app.snap.clone() else { return };
    let sc = theme::scheme(ctx);
    let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let busy = app.busy > 0;
    let err = app.dialog_error.clone();
    let vault = app.vault_name();
    // closures that need &mut App run after the dialog is drawn
    let mut then: Option<Box<dyn FnOnce(&mut App)>> = None;

    match &mut d {
        Dialog::Edit { key, env, value, show, new } => {
            let e = snap.envs[*env].clone();
            let title = if *new { "Add value" } else { "Edit value" };
            dialog(ctx, title, |ui| {
                ui.set_width(520.0);
                ui.horizontal(|ui| {
                    ui.label(mono(key.as_str()).size(15.0).strong().color(sc.on_surface));
                    ui.label(RichText::new("in").color(sc.on_surface_variant));
                    ui.label(RichText::new(&e).strong().color(env_color(&e, *env)));
                });
                ui.add_space(6.0);
                let rec = snap.record(key, &e);
                let shared_only = rec.is_none() && snap.view(&e).get(key.as_str()).is_some_and(|x| x.shared);
                if let Some(r) = rec.filter(|r| r.environments.len() > 1) {
                    let others: Vec<&str> = r.environments.iter().filter(|x| **x != e).map(String::as_str).collect();
                    note(ui, &sc, &format!("This value is one record shared with {}. Saving splits {e} into its own record, the others keep the old value.", others.join(", ")), false);
                }
                if shared_only {
                    note(ui, &sc, &format!("This comes from an org shared variable. Saving creates a vault value that overrides it in {e}."), true);
                }
                ui.horizontal(|ui| {
                    field_label(ui, &sc, "Value");
                    right_row(ui, 20.0, |ui| {
                        ui.checkbox(show, RichText::new("show").small());
                    });
                });
                ui.add(egui::TextEdit::multiline(value).password(!*show).font(egui::TextStyle::Monospace).desired_rows(3).desired_width(f32::INFINITY));
                if let Some(e) = &err {
                    error_box(ui, &sc, e);
                }
                ui.add_space(10.0);
                right_row(ui, 40.0, |ui| {
                    if ui.add_enabled(!busy, sc.filled("Save")).clicked() {
                        let old = snap.view(&e).get(key.as_str()).and_then(|x| x.value.clone());
                        let ch = match old {
                            Some(o) if !shared_only && o == *value => None,
                            Some(o) => Some(Change::Update { key: key.clone(), old: o, new: value.clone() }),
                            None => Some(Change::Add { key: key.clone(), new: value.clone() }),
                        };
                        match ch {
                            None => close = true,
                            Some(ch) => {
                                let (e2, k2) = (e.clone(), key.clone());
                                then = Some(Box::new(move |app: &mut App| app.apply_changes(&e2, &[ch], format!("Saved {k2} in {e2}"))));
                            }
                        }
                    }
                    if ui.add(sc.text_button("Cancel", sc.primary)).clicked() {
                        close = true;
                    }
                    if rec.is_some() {
                        if ui.add_enabled(!busy, sc.text_button(&format!("🗑 Remove from {e}"), sc.error)).clicked() {
                            let (e2, k2) = (e.clone(), key.clone());
                            then = Some(Box::new(move |app: &mut App| {
                                app.apply_changes(&e2, &[Change::Remove { key: k2.clone(), old: String::new() }], format!("Removed {k2} from {e2}"))
                            }));
                        }
                    }
                });
            });
        }
        Dialog::AddKey { key, value, envs: on, sensitive } => {
            dialog(ctx, "New key", |ui| {
                ui.set_width(520.0);
                field_label(ui, &sc, "Key");
                let r = ui.add(egui::TextEdit::singleline(key).font(egui::TextStyle::Monospace).hint_text("PAYMENTS_WEBHOOK_URL").margin(Margin::symmetric(14, 10)).desired_width(f32::INFINITY));
                if r.changed() {
                    *key = key.to_uppercase().replace(['-', ' ', '.'], "_");
                    *sensitive = envs::looks_secret(key);
                }
                ui.add_space(6.0);
                field_label(ui, &sc, "Value");
                ui.add(egui::TextEdit::multiline(value).font(egui::TextStyle::Monospace).desired_rows(2).desired_width(f32::INFINITY));
                ui.add_space(6.0);
                field_label(ui, &sc, "Environments (one shared value, edit per environment later)");
                ui.horizontal_wrapped(|ui| {
                    for (i, e) in snap.envs.iter().enumerate() {
                        ui.checkbox(&mut on[i], RichText::new(e).color(env_color(e, i)));
                    }
                });
                ui.checkbox(sensitive, "Sensitive (hidden in list responses)");
                let exists = snap.vars.iter().any(|v| v.key == *key);
                let ok = envs::valid_key(key) && !exists && on.iter().any(|x| *x) && !busy;
                if exists {
                    note(ui, &sc, "That key already exists, edit its cells in the matrix instead.", true);
                } else if !key.is_empty() && !envs::valid_key(key) {
                    note(ui, &sc, "Keys are A-Z, 0-9 and _.", true);
                }
                if let Some(e) = &err {
                    error_box(ui, &sc, e);
                }
                let (go, cancel) = buttons(ui, &sc, "Add key", ok, false);
                close |= cancel;
                if go {
                    let op = Op::Create {
                        key: key.clone(),
                        value: value.clone(),
                        envs: snap.envs.iter().zip(on.iter()).filter(|(_, x)| **x).map(|(e, _)| e.clone()).collect(),
                        sensitive: *sensitive,
                    };
                    let k = key.clone();
                    then = Some(Box::new(move |app: &mut App| app.apply_ops(vec![op], format!("Added {k}"))));
                }
            });
        }
        Dialog::DeleteKey { key } => {
            let recs: Vec<_> = snap.vars.iter().filter(|v| v.key == *key && v.git_branch.as_deref().is_none_or(str::is_empty)).collect();
            dialog(ctx, "Delete key", |ui| {
                ui.set_width(460.0);
                let envs_list: Vec<String> = recs.iter().flat_map(|r| r.environments.clone()).collect();
                ui.label(RichText::new(format!("Delete {key} from {} in {vault}? This can't be undone.", if envs_list.is_empty() { "nowhere".into() } else { envs_list.join(", ") })).color(sc.on_surface));
                if snap.views().iter().any(|v| v.get(key.as_str()).is_some_and(|e| e.shared)) {
                    note(ui, &sc, "The org shared variable with this name stays linked, unlink it under Shared vars.", false);
                }
                if let Some(e) = &err {
                    error_box(ui, &sc, e);
                }
                let (go, cancel) = buttons(ui, &sc, "Delete", !recs.is_empty() && !busy, true);
                close |= cancel;
                if go {
                    let ops: Vec<Op> = recs.iter().filter_map(|r| r.environments.first().map(|e| Op::Delete { key: key.clone(), env: e.clone() })).collect();
                    let k = key.clone();
                    then = Some(Box::new(move |app: &mut App| {
                        app.selected.remove(&k);
                        app.apply_ops(ops, format!("Deleted {k}"))
                    }));
                }
            });
        }
        Dialog::Promote { from, to, keys, show } => {
            dialog(ctx, "Promote values", |ui| {
                ui.set_width(640.0);
                ui.horizontal(|ui| {
                    field_label(ui, &sc, "Copy from");
                    env_combo(ui, "pfrom", &snap.envs, from);
                    field_label(ui, &sc, "to");
                    env_combo(ui, "pto", &snap.envs, to);
                    right_row(ui, 30.0, |ui| {
                        ui.checkbox(show, "show values");
                    });
                });
                ui.add_space(6.0);
                if from == to {
                    note(ui, &sc, "Pick two different environments.", true);
                } else {
                    let candidates = promote_changes(&snap, *from, *to, None);
                    let chosen: Vec<String> = keys.iter().cloned().collect();
                    let picked = promote_changes(&snap, *from, *to, Some(&chosen));
                    let same = snap.view(&snap.envs[*from]).iter().filter(|(_, e)| !e.shared).count().saturating_sub(candidates.len());
                    ui.label(
                        RichText::new(format!(
                            "{} of {} differences picked · {same} keys already match{}",
                            picked.len(),
                            candidates.len(),
                            if keys.is_empty() { "" } else { "" }
                        ))
                        .color(sc.on_surface_variant),
                    );
                    diff_list(ui, &sc, &candidates, *show, Some(keys));
                    let target = snap.envs[*to].clone();
                    if target == "production" && !picked.is_empty() {
                        note(ui, &sc, "⚠ This writes to production. Running processes pick it up on their next resolve.", true);
                    }
                    if let Some(e) = &err {
                        error_box(ui, &sc, e);
                    }
                    let label = format!("🚀 Apply {} to {target}", picked.len());
                    let (go, cancel) = buttons(ui, &sc, &label, !picked.is_empty() && !busy, false);
                    close |= cancel;
                    if go {
                        let n = picked.len();
                        then = Some(Box::new(move |app: &mut App| {
                            app.selected.clear();
                            app.apply_changes(&target, &picked, format!("Promoted {n} value{} to {target}", if n == 1 { "" } else { "s" }))
                        }));
                    }
                    return;
                }
                let (_, cancel) = buttons(ui, &sc, "Apply", false, false);
                close |= cancel;
            });
        }
        Dialog::Import { env, path, text, prune } => {
            dialog(ctx, "Import a .env file", |ui| {
                ui.set_width(640.0);
                ui.horizontal(|ui| {
                    field_label(ui, &sc, "Into");
                    env_combo(ui, "ienv", &snap.envs, env);
                    ui.add_sized(egui::vec2(300.0, 36.0), egui::TextEdit::singleline(path).hint_text("path to .env, e.g. ~/shop/.env.staging").margin(Margin::symmetric(12, 8)));
                    if ui.add(sc.tonal("Load")).clicked() {
                        match std::fs::read_to_string(config::expand(path)) {
                            Ok(t) => *text = t,
                            Err(e) => app.dialog_error = Some(format!("{path}: {e}")),
                        }
                    }
                });
                field_label(ui, &sc, "...or paste it");
                egui::ScrollArea::vertical().id_salt("paste").max_height(130.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(text).font(egui::TextStyle::Monospace).desired_rows(5).desired_width(f32::INFINITY).hint_text("KEY=value"));
                });
                let parsed = envs::parse_dotenv(text);
                for (line, e) in parsed.errors.iter().take(3) {
                    ui.label(RichText::new(format!("line {line}: {e} (skipped)")).small().color(sc.error));
                }
                ui.checkbox(prune, "Also delete keys that aren't in the file");
                let e = snap.envs[*env].clone();
                let changes = envs::import_view(&snap.view(&e), &parsed.vars, *prune);
                if !text.trim().is_empty() {
                    ui.label(RichText::new(format!("{} keys in the file · {} changes to {e}", parsed.vars.len(), changes.len())).color(sc.on_surface_variant));
                    diff_list(ui, &sc, &changes, false, None);
                }
                if let Some(er) = &app.dialog_error.clone().or(err.clone()) {
                    error_box(ui, &sc, er);
                }
                let (go, cancel) = buttons(ui, &sc, &format!("📥 Apply {} to {e}", changes.len()), !changes.is_empty() && !busy, false);
                close |= cancel;
                if go {
                    let n = changes.len();
                    then = Some(Box::new(move |app: &mut App| app.apply_changes(&e, &changes, format!("Imported {n} change{} into {e}", if n == 1 { "" } else { "s" }))));
                }
            });
        }
        Dialog::Export { env, path, shared } => {
            dialog(ctx, "Export as .env", |ui| {
                ui.set_width(540.0);
                let before = *env;
                ui.horizontal(|ui| {
                    field_label(ui, &sc, "Environment");
                    env_combo(ui, "xenv", &snap.envs, env);
                });
                let e = snap.envs[*env].clone();
                if path.is_empty() || before != *env {
                    *path = format!("~/{vault}.{e}.env");
                }
                field_label(ui, &sc, "File");
                ui.add(egui::TextEdit::singleline(path).font(egui::TextStyle::Monospace).margin(Margin::symmetric(12, 8)).desired_width(f32::INFINITY));
                ui.checkbox(shared, "Include org shared vars (what a process would get)");
                let view = snap.view(&e);
                let vars: Vars = view.iter().filter(|(_, x)| *shared || !x.shared).filter_map(|(k, x)| x.value.clone().map(|v| (k.clone(), v))).collect();
                let unknown = view.values().filter(|x| x.value.is_none()).count();
                ui.add_space(4.0);
                note(ui, &sc, &format!("⚠ This writes {} values, secrets included, as plain text to disk. The file is created readable only by you (0600). Keep it out of git and delete it when you're done, or use `env-studio run` so nothing touches the disk.", vars.len()), true);
                if unknown > 0 {
                    ui.label(RichText::new(format!("{unknown} sensitive value(s) couldn't be read and are left out")).small().color(sc.error));
                }
                if config::expand(path).exists() {
                    ui.label(RichText::new("That file exists and will be overwritten.").small().color(sc.error));
                }
                if let Some(er) = &err {
                    error_box(ui, &sc, er);
                }
                let (go, cancel) = buttons(ui, &sc, "💾 Write file", !path.trim().is_empty() && !vars.is_empty(), false);
                close |= cancel;
                if go {
                    let text = envs::render_dotenv(&vars, &format!("{vault} / {e} from 1Claw ({}), written by env-studio", chrono::Local::now().format("%Y-%m-%d %H:%M")));
                    match config::write_private(&config::expand(path), &text) {
                        Ok(()) => {
                            let msg = format!("Wrote {} vars to {}", vars.len(), path.trim());
                            then = Some(Box::new(move |app: &mut App| {
                                app.dialog = None;
                                app.info(msg)
                            }));
                            close = true;
                        }
                        Err(er) => app.dialog_error = Some(format!("{path}: {er}")),
                    }
                }
            });
        }
        Dialog::NewEnv { slug, description, copy_from } => {
            dialog(ctx, "New environment", |ui| {
                ui.set_width(460.0);
                field_label(ui, &sc, "Name (slug)");
                ui.add(egui::TextEdit::singleline(slug).hint_text("staging, qa, demo-eu").margin(Margin::symmetric(14, 10)).desired_width(f32::INFINITY));
                field_label(ui, &sc, "Description (optional)");
                ui.add(egui::TextEdit::singleline(description).margin(Margin::symmetric(14, 10)).desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    field_label(ui, &sc, "Start with a copy of");
                    egui::ComboBox::from_id_salt("copy").selected_text(copy_from.map(|i| snap.envs[i].clone()).unwrap_or_else(|| "nothing (empty)".into())).show_ui(ui, |ui| {
                        ui.selectable_value(copy_from, None, "nothing (empty)");
                        for (i, e) in snap.envs.iter().enumerate() {
                            ui.selectable_value(copy_from, Some(i), e);
                        }
                    });
                });
                let s = slug.trim().to_string();
                let exists = snap.envs.contains(&s);
                if !s.is_empty() && !envs::valid_slug(&s) {
                    note(ui, &sc, "Lowercase letters, digits and -, 2 to 30 characters.", true);
                } else if exists {
                    note(ui, &sc, "That environment already exists.", true);
                }
                if let Some(er) = &err {
                    error_box(ui, &sc, er);
                }
                let (go, cancel) = buttons(ui, &sc, "Create", envs::valid_slug(&s) && !exists && !busy, false);
                close |= cancel;
                if go {
                    let (d, cf) = (description.clone(), copy_from.map(|i| snap.envs[i].clone()));
                    then = Some(Box::new(move |app: &mut App| {
                        let msg = format!("Created {s}");
                        app.mutate(msg, move |c, v| c.create_environment(v, &s, &d, cf.as_deref()).map(|_| ()))
                    }));
                }
            });
        }
        Dialog::DeleteEnv { env, typed } => {
            let e = snap.envs[*env].clone();
            dialog(ctx, "Delete environment", |ui| {
                ui.set_width(460.0);
                let own = snap.vars.iter().filter(|v| v.environments.len() == 1 && v.environments[0] == e).count();
                ui.label(RichText::new(format!("Delete {e} from {vault}? {own} value(s) exist only there and will be gone. Other environments aren't touched.")).color(sc.on_surface));
                ui.add_space(6.0);
                field_label(ui, &sc, &format!("Type {e} to confirm"));
                ui.add(egui::TextEdit::singleline(typed).margin(Margin::symmetric(14, 10)).desired_width(f32::INFINITY));
                if let Some(er) = &err {
                    error_box(ui, &sc, er);
                }
                let (go, cancel) = buttons(ui, &sc, "Delete", typed.trim() == e && !busy, true);
                close |= cancel;
                if go {
                    then = Some(Box::new(move |app: &mut App| {
                        let msg = format!("Deleted {e}");
                        app.mutate(msg, move |c, v| c.delete_environment(v, &e))
                    }));
                }
            });
        }
    }

    if close {
        app.dialog_error = None;
    } else {
        app.dialog = Some(d);
    }
    if let Some(f) = then {
        f(app);
    }
}
