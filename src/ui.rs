#![allow(dead_code, unused_imports)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use crate::model::*;
use crate::vars::*;
use crate::http::*;
use crate::store::*;
use crate::postman::*;
use crate::execute::*;
use crate::snippets::*;
use crate::script_tests::*;
use crate::graphql::*;
use crate::import_curl::*;
use crate::import_postman::*;
use crate::import_bruno::*;
use crate::import_openapi::*;
use crate::app::*;
use crate::cli::*;
use eframe::egui;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_response();
        self.poll_run_results();
        self.poll_intro();
        self.poll_import_fetch();
        self.ensure_logo(ui.ctx());
        if self.sending || self.running_all || self.intro_rx.is_some() || self.import_fetch_rx.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
        if ui.ctx().input(|i| i.modifiers.command && i.key_pressed(egui::Key::S)) {
            self.save_request();
        }
        if ui.ctx().input(|i| i.modifiers.command && i.key_pressed(egui::Key::K)) {
            self.show_quick = !self.show_quick;
            if self.show_quick {
                self.quick_text.clear();
                self.quick_index = 0;
            }
        }
        if ui.ctx().input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::R)) {
            self.run_all();
        }
        if ui.ctx().input(|i| i.modifiers.command && i.key_pressed(egui::Key::I)) {
            self.import_curl_open = true;
        }
        if ui.ctx().input(|i| i.modifiers.command && i.key_pressed(egui::Key::E)) {
            self.cycle_env();
        }
        if self.show_quick && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_quick = false;
        }

        egui::Panel::top("topbar")
            .frame(
                egui::Frame::default()
                    .fill(egui::Color32::from_rgb(0x12, 0x13, 0x16))
                    .inner_margin(10.0),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    match &self.logo_tex {
                        Some(tex) => {
                            ui.add(
                                egui::Image::from_texture(tex)
                                    .max_height(24.0)
                                    .corner_radius(6.0),
                            );
                        }
                        None => {
                            ui.label(
                                egui::RichText::new("⚡")
                                    .size(16.0)
                                    .color(egui::Color32::from_rgb(92, 200, 255)),
                            );
                        }
                    }
                    ui.label(egui::RichText::new("Brutus").strong().size(15.0));
                    ui.label(egui::RichText::new("/").weak());
                    match &self.collection {
                        Some(c) => {
                            let fname = c
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("Collection")
                                .to_string();
                            let r = ui.label(egui::RichText::new(fname).strong().size(15.0));
                            r.on_hover_text(c.display().to_string());
                            ui.label(egui::RichText::new("⌄").weak());
                        }
                        None => {
                            ui.label(egui::RichText::new("No collection").weak());
                        }
                    }
                    if ui.button("Open collection…").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .set_title("Open collection folder")
                            .pick_folder()
                        {
                            self.open_collection(p);
                        }
                    }
                    if ui.button("New Brutus project…").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .set_title("Choose your PROJECT folder — Brutus creates a 'brutus' folder inside it")
                            .pick_folder()
                        {
                            self.init_project_in(p);
                        }
                    }
                    ui.menu_button("Import ▾", |ui| {
                        if ui.button("Postman collection…").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .set_title("Import Postman collection")
                                .add_filter("JSON", &["json"])
                                .pick_file()
                            {
                                self.import_postman(p);
                            }
                        }
                        if ui.button("Bruno collection folder…").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .set_title("Import Bruno collection folder")
                                .pick_folder()
                            {
                                self.import_bruno(p);
                            }
                        }
                        if ui.button("OpenAPI spec…").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .set_title("Import OpenAPI spec")
                                .add_filter("Spec", &["json", "yaml", "yml"])
                                .pick_file()
                            {
                                self.import_openapi(p);
                            }
                        }
                        if ui.button("cURL command…").clicked() {
                            self.import_curl_open = true;
                        }
                    });
                    if self.collection.is_some() && ui.button("Export to Postman…").clicked() {
                        self.export_postman();
                    }
                });
            });

        // Icon rail (Relay design): logo, main nav, env picker + ⌘K + avatar at the bottom.
        let mut env_change_rail: Option<String> = None;
        let mut rail_home = false;
        egui::Panel::left("rail")
            .default_size(64.0)
            .resizable(false)
            .frame(
                egui::Frame::default()
                    .fill(egui::Color32::from_rgb(0x0C, 0x0D, 0x10))
                    .inner_margin(8.0),
            )
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    match &self.logo_tex {
                        Some(tex) => {
                            ui.add(
                                egui::Image::from_texture(tex)
                                    .max_height(34.0)
                                    .corner_radius(8.0),
                            );
                        }
                        None => {
                            ui.label(
                                egui::RichText::new("⚡")
                                    .size(20.0)
                                    .color(egui::Color32::from_rgb(92, 200, 255)),
                            );
                        }
                    }
                    ui.label(egui::RichText::new("Brutus").strong().size(12.0));
                    ui.add_space(16.0);
                    if ui
                        .selectable_label(false, egui::RichText::new("⌂").size(17.0))
                        .on_hover_text("Home")
                        .clicked()
                    {
                        rail_home = true;
                    }
                    if ui
                        .selectable_label(
                            self.selected.is_some(),
                            egui::RichText::new("⇄").size(17.0),
                        )
                        .on_hover_text("Requests")
                        .clicked()
                    {
                        // already in Requests view
                    }
                    if ui
                        .selectable_label(false, egui::RichText::new("▶").size(17.0))
                        .on_hover_text("Runner — run all requests")
                        .clicked()
                    {
                        self.run_all();
                    }
                    if ui
                        .selectable_label(
                            self.show_env_edit,
                            egui::RichText::new("⚙").size(17.0),
                        )
                        .on_hover_text("Environments")
                        .clicked()
                    {
                        self.show_env_edit = !self.show_env_edit;
                    }
                });
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    let avatar_btn = egui::Button::new(
                        egui::RichText::new(&self.avatar)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(0x02, 0x84, 0xC7));
                    if ui.add(avatar_btn).clicked() {
                        self.status_msg =
                            "Local workspace — no account or licence needed".into();
                    }
                    ui.add_space(8.0);
                    if ui.button("⌘K").clicked() {
                        self.show_quick = !self.show_quick;
                        if self.show_quick {
                            self.quick_text.clear();
                            self.quick_index = 0;
                        }
                    }
                    ui.add_space(8.0);
                    let env_short = if self.active_env.is_empty() {
                        "No env".to_string()
                    } else {
                        self.active_env.clone()
                    };
                    let resp = ui.menu_button(env_short, |ui| {
                        if ui
                            .selectable_label(self.active_env.is_empty(), "No environment")
                            .clicked()
                        {
                            env_change_rail = Some(String::new());
                        }
                        for name in &self.envs {
                            if ui
                                .selectable_label(&self.active_env == name, name.as_str())
                                .clicked()
                            {
                                env_change_rail = Some(name.clone());
                            }
                        }
                    });
                    resp.response.on_hover_text("Environment");
                });
            });
        if let Some(name) = env_change_rail {
            self.active_env = name;
            self.load_env();
        }
        if rail_home {
            if self.is_dirty() {
                self.status_msg =
                    "Unsaved changes — press Save before leaving this request".into();
            } else {
                self.selected = None;
            }
        }

        let mut clicked: Option<PathBuf> = None;
        let env_change: Option<String> = None;
        egui::Panel::left("sidebar")
            .default_size(268.0)
            .frame(
                egui::Frame::default()
                    .fill(egui::Color32::from_rgb(0x18, 0x1A, 0x1F))
                    .inner_margin(10.0),
            )
            .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Filter endpoints")
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Collections").strong());
                ui.label(egui::RichText::new(self.entries.len().to_string()).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("+").on_hover_text("New request").clicked() {
                        self.new_request();
                    }
                    if ui.button("↻").on_hover_text("Refresh").clicked() {
                        self.scan();
                        self.scan_envs();
                        self.refresh_git();
                    }
                });
            });
            ui.separator();
            let list_h = (ui.available_height() * 0.42).max(140.0);
            egui::ScrollArea::vertical().max_height(list_h).show(ui, |ui| {
                let q = self.search.trim().to_lowercase();
                let mut last_parent = String::new();
                for e in &self.entries {
                    if !q.is_empty()
                        && !e.rel.to_lowercase().contains(&q)
                        && !e.name.to_lowercase().contains(&q)
                    {
                        continue;
                    }
                    let parent = Path::new(&e.rel)
                        .parent()
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    if !parent.is_empty() && parent != last_parent {
                        ui.label(
                            egui::RichText::new(format!("▸ {parent}"))
                                .strong()
                                .size(12.0)
                                .color(egui::Color32::from_rgb(156, 163, 175)),
                        );
                        last_parent = parent.clone();
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(&e.method)
                                .color(method_color(&e.method))
                                .monospace()
                                .strong(),
                        );
                        if ui
                            .selectable_label(self.selected.as_ref() == Some(&e.path), &e.name)
                            .clicked()
                        {
                            clicked = Some(e.path.clone());
                        }
                    });
                }
                if self.entries.is_empty() {
                    ui.label("No requests yet. Open a collection, then press “New request”.");
                }
            });

            let run_label = if self.running_all { "Running all…" } else { "▶ Run all requests" };
            if ui
                .add_enabled(!self.running_all, egui::Button::new(run_label))
                .clicked()
            {
                self.run_all();
            }

            ui.separator();
            ui.label(
                egui::RichText::new("Environment")
                    .strong()
                    .size(13.0)
                    .color(egui::Color32::from_rgb(156, 163, 175)),
            );
            ui.label(egui::RichText::new("Switch environments in the left rail (bottom).").weak().size(12.0));
            if ui
                .button(if self.show_env_edit {
                    "Hide variables"
                } else {
                    "Edit variables…"
                })
                .clicked()
            {
                self.show_env_edit = !self.show_env_edit;
            }
            if self.show_env_edit {
                kv_editor(ui, &mut self.env_vars, "key", "value");
                if ui.button("+ variable").clicked() {
                    self.env_vars.push(Kv::default());
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.env_new_name)
                            .hint_text("new env name")
                            .desired_width(110.0),
                    );
                    if ui.button("Save env").clicked() {
                        self.save_env();
                    }
                });
                ui.label("Use {{name}} in URL, headers and body.");
            }

            let hist_path = egui::CollapsingHeader::new(format!("Recent ({})", self.history.len()))
                .default_open(true)
                .show(ui, |ui| {
                    let mut chosen: Option<PathBuf> = None;
                    if self.history.is_empty() {
                        ui.label(egui::RichText::new("No sends yet").weak());
                    }
                    if !self.history.is_empty() && ui.button("Clear history").clicked() {
                        self.history.clear();
                        save_history_file(&[]);
                    }
                    for h in self.history.iter().rev().take(30) {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&h.method)
                                    .color(method_color(&h.method))
                                    .monospace()
                                    .strong()
                                    .size(12.0),
                            );
                            let label = format!("{} → {}", h.name, if h.status == 0 { "error".to_string() } else { h.status.to_string() });
                            if ui.selectable_label(false, label).clicked() && !h.path.is_empty() {
                                chosen = Some(PathBuf::from(&h.path));
                            }
                        });
                    }
                    chosen
                })
                .body_returned
                .flatten();
            if let Some(p) = hist_path {
                clicked = Some(p);
            }

            ui.separator();
            ui.label(
                egui::RichText::new("Git")
                    .strong()
                    .size(13.0)
                    .color(egui::Color32::from_rgb(156, 163, 175)),
            );
            if self.git_ok {
                ui.label(format!(
                    "branch {} · {} changed file(s)",
                    self.git_branch, self.git_dirty
                ));
                ui.add(
                    egui::TextEdit::singleline(&mut self.commit_msg)
                        .hint_text("commit message")
                        .desired_width(f32::INFINITY),
                );
                if ui.button("Commit all changes").clicked() {
                    self.commit();
                }
            } else {
                ui.label("Not a Git repository (or git not found).");
                ui.label("Files are plain — run `git init` here any time.");
            }
        });
        if let Some(name) = env_change {
            self.active_env = name;
            self.load_env();
        }
        if let Some(path) = clicked {
            if self.is_dirty() && self.selected.as_ref() != Some(&path) {
                self.status_msg = "Unsaved changes — press Save before switching requests".into();
            } else {
                self.load_request(path);
            }
        }

        // Command palette (Ctrl+K) — layout follows the Stitch screen.
        if self.show_quick {
            let mut quick_pick: Option<PathBuf> = None;
            let mut action_pick: Option<u8> = None;
            egui::Window::new("Command Palette")
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, -80.0))
                .open(&mut self.show_quick)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.set_width(520.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_text)
                            .hint_text("Search requests and actions…")
                            .desired_width(f32::INFINITY),
                    );
                    resp.request_focus();
                    if resp.changed() {
                        self.quick_index = 0;
                    }
                    let q = self.quick_text.trim().to_lowercase();
                    let coll_name = self
                        .collection
                        .as_ref()
                        .and_then(|c| c.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let filtered: Vec<&Entry> = self
                        .entries
                        .iter()
                        .filter(|e| {
                            q.is_empty()
                                || e.rel.to_lowercase().contains(&q)
                                || e.name.to_lowercase().contains(&q)
                        })
                        .collect();
                    let total = filtered.len() + 3;
                    if total > 0 && self.quick_index >= total {
                        self.quick_index = total - 1;
                    }
                    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                        ui.label(egui::RichText::new("REQUESTS").weak().size(11.0).strong());
                        for (idx, e) in filtered.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&e.method)
                                        .color(method_color(&e.method))
                                        .monospace()
                                        .strong()
                                        .size(12.0),
                                );
                                if ui
                                    .selectable_label(self.quick_index == idx, &e.name)
                                    .clicked()
                                {
                                    quick_pick = Some(e.path.clone());
                                }
                                let sub = if e.rel.contains('/') {
                                    format!("{} · {}", e.rel, coll_name)
                                } else {
                                    coll_name.clone()
                                };
                                ui.label(egui::RichText::new(sub).weak().size(12.0));
                                if self.quick_index == idx {
                                    ui.label(egui::RichText::new("↵ Open").weak().size(11.0));
                                }
                            });
                        }
                        if filtered.is_empty() {
                            ui.label(egui::RichText::new("No matching requests").weak());
                        }
                        ui.separator();
                        ui.label(egui::RichText::new("ACTIONS").weak().size(11.0).strong());
                        let env_now = if self.active_env.is_empty() {
                            "None".to_string()
                        } else {
                            self.active_env.clone()
                        };
                        let actions: [(String, &str); 3] = [
                            ("▶ Run all requests".to_string(), "⌘⇧R"),
                            ("⇪ Import OpenAPI 3.1 or cURL".to_string(), "⌘I"),
                            (format!("⚙ Switch Environment ({env_now})"), "⌘E"),
                        ];
                        for (aidx, (label, shortcut)) in actions.iter().enumerate() {
                            let gi = filtered.len() + aidx;
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(self.quick_index == gi, label.as_str())
                                    .clicked()
                                {
                                    action_pick = Some(aidx as u8);
                                }
                                ui.label(egui::RichText::new(*shortcut).weak().size(11.0));
                            });
                        }
                    });
                    if ui.ctx().input(|i| i.key_pressed(egui::Key::ArrowDown)) && total > 0 {
                        self.quick_index = (self.quick_index + 1) % total;
                    }
                    if ui.ctx().input(|i| i.key_pressed(egui::Key::ArrowUp)) && total > 0 {
                        self.quick_index = (self.quick_index + total - 1) % total;
                    }
                    if ui.ctx().input(|i| i.key_pressed(egui::Key::Enter)) {
                        if self.quick_index < filtered.len() {
                            quick_pick = Some(filtered[self.quick_index].path.clone());
                        } else if total > 0 {
                            action_pick =
                                Some((self.quick_index - filtered.len()) as u8);
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("↑↓ Navigate   ↵ Select   ESC Close")
                                .weak()
                                .size(11.0),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!("{total} results"))
                                    .weak()
                                    .size(11.0),
                            );
                        });
                    });
                });
            if let Some(p) = quick_pick {
                self.show_quick = false;
                if self.is_dirty() && self.selected.as_ref() != Some(&p) {
                    self.status_msg = "Unsaved changes — press Save before switching requests".into();
                } else {
                    self.load_request(p);
                }
            }
            if let Some(a) = action_pick {
                self.show_quick = false;
                match a {
                    0 => self.run_all(),
                    1 => self.import_curl_open = true,
                    _ => self.cycle_env(),
                }
            }
        }

        // Import window (Stitch "Import OpenAPI & cURL" screen).
        if self.import_curl_open {
            let mut do_import = false;
            let mut do_cancel = false;
            let mut do_browse = false;
            let coll_name = self
                .collection
                .as_ref()
                .and_then(|c| c.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "collection".to_string());
            let win_title = format!("Import into {coll_name}");
            egui::Window::new(win_title)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut self.import_curl_open)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.set_width(600.0);
                    ui.label(
                        egui::RichText::new("Supports OpenAPI 3.1, Swagger 2.0, Postman Collection v2.1, Bruno collections, or raw cURL.")
                            .weak()
                            .size(12.0),
                    );
                    egui::Frame::default()
                        .fill(egui::Color32::from_rgb(0x1F, 0x21, 0x28))
                        .stroke(egui::Stroke::new(
                            1.0,
                            egui::Color32::from_rgb(0x2E, 0x32, 0x3D),
                        ))
                        .inner_margin(18.0)
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.label(egui::RichText::new("⇪").size(22.0));
                                ui.label(
                                    egui::RichText::new("Drop OpenAPI YAML / JSON file here")
                                        .strong(),
                                );
                                ui.label(
                                    egui::RichText::new("or click to browse local files (up to 25 MB)")
                                        .weak()
                                        .size(12.0),
                                );
                                if ui.button("Browse files…").clicked() {
                                    do_browse = true;
                                }
                            });
                        });
                    ui.label(egui::RichText::new("Or paste cURL / Spec URL").strong().size(13.0));
                    code_editor(
                        ui,
                        &mut self.import_curl_text,
                        6,
                        "curl -X POST https://api.acmepayments.com/v2/refunds -H \"Authorization: Bearer $API_KEY\"",
                    );
                    let text_trim = self.import_curl_text.trim().to_string();
                    let is_url = (text_trim.starts_with("http://")
                        || text_trim.starts_with("https://"))
                        && !text_trim.starts_with("curl ");
                    if text_trim.is_empty() {
                        ui.label(
                            egui::RichText::new("Paste a cURL command or a spec URL above.")
                                .weak()
                                .size(12.0),
                        );
                    } else if is_url {
                        ui.label(
                            egui::RichText::new("Spec URL — press Import to download and parse it.")
                                .color(egui::Color32::from_rgb(92, 200, 255))
                                .size(12.0),
                        );
                    } else {
                        match parse_curl(&text_trim) {
                            Ok(req) => {
                                let has_bearer = req.auth_kind == "bearer"
                                    || req.headers.iter().any(|h| {
                                        h.key.eq_ignore_ascii_case("authorization")
                                    });
                                let note = if has_bearer {
                                    " with Bearer Auth header"
                                } else if req.auth_kind == "basic" {
                                    " with Basic Auth"
                                } else if req.auth_kind == "api_key" {
                                    " with API key header"
                                } else {
                                    ""
                                };
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Valid cURL — Detected {} request{} ({} header(s))",
                                        req.method,
                                        note,
                                        req.headers.len()
                                    ))
                                    .color(egui::Color32::from_rgb(52, 211, 153))
                                    .size(12.0),
                                );
                            }
                            Err(e) => {
                                ui.label(
                                    egui::RichText::new(e)
                                        .color(egui::Color32::from_rgb(251, 146, 60))
                                        .size(12.0),
                                );
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Into:").weak().size(12.0));
                        egui::Frame::default()
                            .fill(egui::Color32::from_rgb(0x2A, 0x2D, 0x36))
                            .inner_margin(4.0)
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(&coll_name).size(12.0));
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let import_btn = egui::Button::new(
                                egui::RichText::new("Import Request")
                                    .strong()
                                    .color(egui::Color32::from_rgb(0x00, 0x34, 0x4C)),
                            )
                            .fill(egui::Color32::from_rgb(0x5C, 0xC8, 0xFF));
                            if ui.add(import_btn).clicked() {
                                do_import = true;
                            }
                            if ui.button("Cancel").clicked() {
                                do_cancel = true;
                            }
                        });
                    });
                });
            if do_browse {
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Import OpenAPI / Postman / cURL file")
                    .add_filter("Spec or cURL", &["json", "yaml", "yml", "txt", "curl"])
                    .pick_file()
                {
                    self.handle_import_file(p);
                }
            }
            if do_import {
                let t = self.import_curl_text.trim().to_string();
                if (t.starts_with("http://") || t.starts_with("https://")) && !t.starts_with("curl ") {
                    self.fetch_spec_url(t);
                } else {
                    self.import_curl();
                }
            }
            if do_cancel {
                self.import_curl_open = false;
            }
        }

        // Run-all results window
        if self.show_run_results {
            egui::Window::new("Run all results")
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut self.show_run_results)
                .show(ui.ctx(), |ui| {
                    ui.set_width(560.0);
                    if self.run_results.is_empty() {
                        ui.label("No results yet.");
                    }
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for r in &self.run_results {
                            let ok = r.error.is_empty() && r.failed == 0;
                            ui.horizontal(|ui| {
                                if ok {
                                    ui.label(egui::RichText::new("PASS").strong().color(egui::Color32::from_rgb(52, 211, 153)));
                                } else {
                                    ui.label(egui::RichText::new("FAIL").strong().color(egui::Color32::from_rgb(255, 180, 171)));
                                }
                                ui.label(&r.name);
                                ui.label(egui::RichText::new(&r.rel).weak().size(12.0));
                                ui.label(format!("[{}]", r.status));
                                ui.label(format!("tests {}/{}", r.passed, r.passed + r.failed));
                                ui.label(format!("{} ms", r.ms));
                            });
                            if !r.error.is_empty() {
                                ui.label(egui::RichText::new(&r.error).color(egui::Color32::from_rgb(255, 180, 171)).size(12.0));
                            }
                        }
                    });
                });
        }

        egui::Panel::bottom("statusbar").show(ui, |ui| {
            if !self.status_msg.is_empty() {
                ui.label(egui::RichText::new(&self.status_msg).size(12.0));
            }
        });

        // Response panel (Postman-style, pinned below the editor, resizable).
        egui::Panel::bottom("response")
            .default_size(300.0)
            .resizable(true)
            .frame(
                egui::Frame::default()
                    .fill(egui::Color32::from_rgb(0x0C, 0x0D, 0x10))
                    .inner_margin(8.0),
            )
            .show(ui, |ui| {
                let resp_opt = self.response.clone();
                ui.horizontal(|ui| {
                    if ui.selectable_label(self.resp_tab == RespTab::Body, "Body").clicked() {
                        self.resp_tab = RespTab::Body;
                    }
                    let hl = format!(
                        "Headers ({})",
                        resp_opt.as_ref().map(|r| r.headers.len()).unwrap_or(0)
                    );
                    if ui.selectable_label(self.resp_tab == RespTab::Headers, hl).clicked() {
                        self.resp_tab = RespTab::Headers;
                    }
                    let counted = self.test_results.iter().filter(|t| t.pass).count();
                    let tl = if self.test_results.is_empty() {
                        "Test Results".to_string()
                    } else {
                        format!("Test Results ({}/{})", counted, self.test_results.len())
                    };
                    if ui.selectable_label(self.resp_tab == RespTab::Tests, tl).clicked() {
                        self.resp_tab = RespTab::Tests;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match &resp_opt {
                            Some(resp) => {
                                let color = if resp.status == 0 {
                                    egui::Color32::from_rgb(255, 180, 171)
                                } else if resp.status < 300 {
                                    egui::Color32::from_rgb(52, 211, 153)
                                } else if resp.status < 400 {
                                    egui::Color32::from_rgb(130, 213, 202)
                                } else if resp.status < 500 {
                                    egui::Color32::from_rgb(251, 191, 36)
                                } else {
                                    egui::Color32::from_rgb(255, 180, 171)
                                };
                                ui.label(
                                    egui::RichText::new(format!("HTTP {}", resp.status))
                                        .strong()
                                        .color(color),
                                );
                                ui.label(format!("{} ms", resp.ms));
                                ui.label(format!("{} bytes", resp.bytes.len()));
                            }
                            None => {
                                ui.label(egui::RichText::new("No response yet").weak());
                            }
                        }
                    });
                });
                ui.separator();
                let Some(resp) = &resp_opt else {
                    ui.label(
                        egui::RichText::new("Press Send — the response, headers and test results appear here.")
                            .weak(),
                    );
                    return;
                };
                match self.resp_tab {
                    RespTab::Body => {
                        let mut pretty_now: Option<bool> = None;
                        let mut do_copy = false;
                        let mut do_save = false;
                        ui.horizontal(|ui| {
                            if ui.selectable_label(self.pretty, "Pretty").clicked() {
                                pretty_now = Some(true);
                            }
                            if ui.selectable_label(!self.pretty, "Raw").clicked() {
                                pretty_now = Some(false);
                            }
                            ui.add(
                                egui::TextEdit::singleline(&mut self.resp_search)
                                    .hint_text("Search response…")
                                    .desired_width(200.0),
                            );
                            if ui.button("Copy body").clicked() {
                                do_copy = true;
                            }
                            if ui.button("Save response…").clicked() {
                                do_save = true;
                            }
                        });
                        if let Some(p) = pretty_now {
                            self.pretty = p;
                            self.refresh_response_display();
                        }
                        if do_copy {
                            ui.ctx().copy_text(self.response_display.clone());
                        }
                        if do_save {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_title("Save response body")
                                .set_file_name("response.txt")
                                .save_file()
                            {
                                match std::fs::write(&path, &resp.bytes) {
                                    Ok(()) => self.status_msg = format!("Response saved to {}", path.display()),
                                    Err(e) => self.status_msg = format!("Save failed: {e}"),
                                }
                            }
                        }
                        let q = self.resp_search.trim().to_lowercase();
                        if !q.is_empty() {
                            let hits: Vec<(usize, &str)> = resp
                                .body
                                .lines()
                                .enumerate()
                                .filter(|(_, l)| l.to_lowercase().contains(&q))
                                .collect();
                            ui.label(format!("{} matching line(s)", hits.len()));
                            egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                                for (n, l) in hits {
                                    ui.label(
                                        egui::RichText::new(format!("{}: {}", n + 1, l))
                                            .monospace()
                                            .size(12.0),
                                    );
                                }
                            });
                        }
                        if self.golden_match == Some(false) {
                            ui.label(
                                egui::RichText::new("Golden mismatch — see Test Results for the diff.")
                                    .color(egui::Color32::from_rgb(255, 180, 171))
                                    .strong(),
                            );
                        }
                        let lang = if serde_json::from_str::<serde_json::Value>(&resp.body).is_ok() {
                            "JSON"
                        } else {
                            ""
                        };
                        let theme = egui_extras::syntax_highlighting::CodeTheme::dark(12.5);
                        egui::Frame::default()
                            .fill(egui::Color32::from_rgb(0x0C, 0x0D, 0x10))
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                egui::ScrollArea::both().max_height(260.0).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                                            for i in 1..=resp.body.lines().count().min(500) {
                                                ui.label(
                                                    egui::RichText::new(i.to_string())
                                                        .monospace()
                                                        .size(12.5)
                                                        .color(egui::Color32::from_rgb(0x6B, 0x72, 0x80)),
                                                );
                                            }
                                        });
                                        ui.separator();
                                        egui_extras::syntax_highlighting::code_view_ui(
                                            ui,
                                            &theme,
                                            &self.response_display,
                                            lang,
                                        );
                                    });
                                });
                            });
                    }
                    RespTab::Headers => {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (k, v) in &resp.headers {
                                ui.label(egui::RichText::new(format!("{k}: {v}")).monospace().size(12.5));
                            }
                            if resp.headers.is_empty() {
                                ui.label(egui::RichText::new("No headers").weak());
                            }
                        });
                    }
                    RespTab::Tests => {
                        if self.test_results.is_empty() {
                            ui.label(egui::RichText::new("No test results — add tests in the Tests tab.").weak());
                        }
                        for r in &self.test_results {
                            ui.horizontal(|ui| {
                                if r.pass {
                                    ui.label(egui::RichText::new("PASS").strong().color(egui::Color32::from_rgb(52, 211, 153)));
                                } else {
                                    ui.label(egui::RichText::new("FAIL").strong().color(egui::Color32::from_rgb(255, 180, 171)));
                                }
                                ui.label(&r.label);
                                ui.label(egui::RichText::new(&r.actual).weak());
                            });
                        }
                        if !self.req.golden.is_empty() {
                            ui.separator();
                            match self.golden_match {
                                Some(true) => {
                                    ui.label(
                                        egui::RichText::new("Matches golden response ✓")
                                            .strong()
                                            .color(egui::Color32::from_rgb(52, 211, 153)),
                                    );
                                }
                                Some(false) => {
                                    ui.label(
                                        egui::RichText::new("Golden diff (− expected · + actual):")
                                            .strong()
                                            .color(egui::Color32::from_rgb(255, 180, 171)),
                                    );
                                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                        for (sign, line) in self.golden_diff.iter().filter(|(s, _)| *s != ' ').take(200) {
                                            let (sign_txt, color) = if *sign == '+' {
                                                ("+", egui::Color32::from_rgb(52, 211, 153))
                                            } else {
                                                ("−", egui::Color32::from_rgb(255, 180, 171))
                                            };
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(sign_txt).strong().color(color).monospace());
                                                ui.label(egui::RichText::new(line).monospace().size(12.0));
                                            });
                                        }
                                    });
                                }
                                None => {}
                            }
                        }
                    }
                }
            });

        egui::CentralPanel::default().show(ui, |ui| {
            if self.selected.is_none() {
                ui.add_space(28.0);
                ui.label(
                    egui::RichText::new("Welcome to Brutus")
                        .strong()
                        .font(egui::FontId::new(
                            26.0,
                            egui::FontFamily::Name("Red Hat Text".into()),
                        )),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("A fast, native API client — no Electron.")
                        .color(egui::Color32::from_rgb(156, 163, 175)),
                );
                ui.add_space(18.0);
                ui.label("1.  Press “Open collection…” and pick a folder — try the bundled sample-collection.");
                ui.label("2.  Pick a request on the left, then press Send.");
                ui.label("Existing project? Press “New Brutus project…” (top), choose the project folder, and Brutus creates a brutus/ folder inside it — inside its Git repo if it has one.");
                ui.label("Requests are plain JSON files: put the folder in Git and everything is versioned, tests included.");
                return;
            }

            let mut do_send = false;
            let mut do_curl = false;
            let mut do_save = false;
            let mut do_delete = false;
            let mut do_format = false;
            let mut do_snippet: Option<&'static str> = None;
            let mut do_intro = false;
            // Request tab strip (single open request, Postman-style).
            ui.horizontal(|ui| {
                let tab_name = if self.req.name.trim().is_empty() {
                    "Untitled".to_string()
                } else {
                    self.req.name.clone()
                };
                let _ = ui.selectable_label(true, tab_name);
                if self.is_dirty() {
                    ui.label(egui::RichText::new("●").color(egui::Color32::from_rgb(251, 191, 36)));
                }
                ui.label(
                    egui::RichText::new("Ctrl+K switch request · Ctrl+S save")
                        .weak()
                        .size(12.0),
                );
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.req.name)
                        .hint_text("Name")
                        .desired_width(190.0),
                );
                let mlabel = if self.req.method.is_empty() {
                    "GET".to_string()
                } else {
                    self.req.method.clone()
                };
                let mcolor = method_color(&mlabel);
                egui::ComboBox::from_id_salt("method")
                    .selected_text(egui::RichText::new(mlabel).strong().color(mcolor))
                    .show_ui(ui, |ui| {
                        for m in METHODS {
                            ui.selectable_value(&mut self.req.method, m.to_string(), m);
                        }
                    });
                let w = (ui.available_width() * 0.5).max(180.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.req.url)
                        .hint_text("https://{{baseUrl}}/path")
                        .desired_width(w),
                );
                let send_button = egui::Button::new(
                    egui::RichText::new("Send Request")
                        .strong()
                        .color(egui::Color32::from_rgb(0x00, 0x34, 0x4C)),
                )
                .fill(egui::Color32::from_rgb(0x5C, 0xC8, 0xFF));
                if ui.add_enabled(!self.sending, send_button).clicked() {
                    do_send = true;
                }
                if ui.button("Save").clicked() {
                    do_save = true;
                }
                if ui.button("Delete").clicked() {
                    do_delete = true;
                }
                if self.is_dirty() {
                    ui.label(egui::RichText::new("● unsaved").color(egui::Color32::from_rgb(240, 190, 80)));
                }
            });

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Copy as:").weak().size(12.0));
                for (label, kind) in [
                    ("cURL", "curl"),
                    ("fetch", "fetch"),
                    ("Python", "python"),
                    ("Go", "go"),
                    ("Axios", "axios"),
                ] {
                    if ui.button(label).clicked() {
                        do_snippet = Some(kind);
                        if kind == "curl" {
                            do_curl = true;
                        }
                    }
                }
                let _ = do_curl;
            });

            ui.horizontal(|ui| {
                let pl = format!("Params ({})", self.req.params.iter().filter(|p| !p.key.is_empty()).count());
                if ui.selectable_label(self.tab == Tab::Params, pl).clicked() {
                    self.tab = Tab::Params;
                }
                let hl = format!("Headers ({})", self.req.headers.iter().filter(|h| !h.key.is_empty()).count());
                if ui.selectable_label(self.tab == Tab::Headers, hl).clicked() {
                    self.tab = Tab::Headers;
                }
                if ui.selectable_label(self.tab == Tab::Body, "Body").clicked() {
                    self.tab = Tab::Body;
                }
                if ui.selectable_label(self.tab == Tab::Auth, "Auth").clicked() {
                    self.tab = Tab::Auth;
                }
                let tl = format!("Tests ({})", self.req.tests.len());
                if ui.selectable_label(self.tab == Tab::Tests, tl).clicked() {
                    self.tab = Tab::Tests;
                }
                if ui.selectable_label(self.tab == Tab::Settings, "Settings").clicked() {
                    self.tab = Tab::Settings;
                }
            });
            ui.separator();

            match self.tab {
                Tab::Params => {
                    kv_editor(ui, &mut self.req.params, "param", "value");
                    if ui.button("+ param").clicked() {
                        self.req.params.push(Kv::default());
                    }
                    ui.label("Appended to the URL (and URL-encoded) when sent.");
                }
                Tab::Body => {
                    let blabel = match self.req.body_kind.as_str() {
                        "raw" => "Raw text / JSON",
                        "form" => "Form (urlencoded)",
                        "multipart" => "Multipart (form-data)",
                        "graphql" => "GraphQL",
                        _ => "None",
                    };
                    ui.horizontal(|ui| {
                        ui.label("Body:");
                        egui::ComboBox::from_id_salt("bodykind")
                            .selected_text(blabel)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.req.body_kind, "none".to_string(), "None");
                                ui.selectable_value(&mut self.req.body_kind, "raw".to_string(), "Raw text / JSON");
                                ui.selectable_value(&mut self.req.body_kind, "form".to_string(), "Form (urlencoded)");
                                ui.selectable_value(&mut self.req.body_kind, "multipart".to_string(), "Multipart (form-data)");
                                ui.selectable_value(&mut self.req.body_kind, "graphql".to_string(), "GraphQL");
                            });
                        if self.req.body_kind == "raw" && ui.button("Format JSON").clicked() {
                            do_format = true;
                        }
                    });
                    match self.req.body_kind.as_str() {
                        "raw" => {
                            code_editor(ui, &mut self.req.body, 11, "Request body…");
                            ui.label("Tip: add a Content-Type header in the Headers tab.");
                        }
                        "form" => {
                            kv_editor(ui, &mut self.req.form, "field", "value");
                            if ui.button("+ field").clicked() {
                                self.req.form.push(Kv::default());
                            }
                        }
                        "multipart" => {
                            let mut remove_mp: Option<usize> = None;
                            for (i, row) in self.req.form.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut row.key)
                                            .hint_text("field")
                                            .desired_width(130.0),
                                    );
                                    if row.file {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut row.value)
                                                .hint_text("file path")
                                                .desired_width(300.0),
                                        );
                                        if ui.button("Pick…").clicked() {
                                            if let Some(p) = rfd::FileDialog::new()
                                                .set_title("Choose upload file")
                                                .pick_file()
                                            {
                                                row.value = p.display().to_string();
                                            }
                                        }
                                    } else {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut row.value)
                                                .hint_text("value")
                                                .desired_width(300.0),
                                        );
                                    }
                                    let tlabel = if row.file { "file" } else { "text" };
                                    if ui.button(tlabel).clicked() {
                                        row.file = !row.file;
                                    }
                                    if ui.button("✕").clicked() {
                                        remove_mp = Some(i);
                                    }
                                });
                            }
                            if let Some(i) = remove_mp {
                                self.req.form.remove(i);
                            }
                            if ui.button("+ field").clicked() {
                                self.req.form.push(Kv::default());
                            }
                        }
                        "graphql" => {
                            ui.label("Query:");
                            code_editor(ui, &mut self.req.graphql_query, 8, "query { … }");
                            ui.label("Variables (JSON):");
                            code_editor(ui, &mut self.req.graphql_variables, 4, "{ \"id\": \"1\" }");
                            ui.label("Sent as {\"query\": …, \"variables\": …} with Content-Type: application/json.");
                            ui.horizontal(|ui| {
                                if ui.button("Fetch schema (introspection)").clicked() {
                                    do_intro = true;
                                }
                                if !self.schema_fields.is_empty() {
                                    ui.label(format!(
                                        "{} fields loaded — click a field to insert it into the query",
                                        self.schema_fields.len()
                                    ));
                                }
                            });
                            if !self.schema_fields.is_empty() {
                                egui::CollapsingHeader::new("Schema fields")
                                    .default_open(true)
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                                            for f in self.schema_fields.iter().take(300) {
                                                if ui.selectable_label(false, f.as_str()).clicked() {
                                                    let last = f.rsplit('.').next().unwrap_or(f).to_string();
                                                    if !self.req.graphql_query.trim().is_empty()
                                                        && !self.req.graphql_query.ends_with(|c: char| c.is_whitespace())
                                                    {
                                                        self.req.graphql_query.push('\n');
                                                    }
                                                    self.req.graphql_query.push_str(&last);
                                                    self.req.graphql_query.push('\n');
                                                }
                                            }
                                        });
                                    });
                            }
                        }
                        _ => {
                            ui.label("No body will be sent.");
                        }
                    }
                }
                Tab::Auth => {
                    ui.label(
                        egui::RichText::new("Type")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(156, 163, 175)),
                    );
                    let alabel = match self.req.auth_kind.as_str() {
                        "bearer" => "Bearer token",
                        "basic" => "Basic auth",
                        "api_key" => "API key header",
                        _ => "None",
                    };
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("authkind")
                            .selected_text(alabel)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.req.auth_kind, "none".to_string(), "None");
                                ui.selectable_value(&mut self.req.auth_kind, "bearer".to_string(), "Bearer token");
                                ui.selectable_value(&mut self.req.auth_kind, "basic".to_string(), "Basic auth");
                                ui.selectable_value(&mut self.req.auth_kind, "api_key".to_string(), "API key header");
                            });
                        match self.req.auth_kind.as_str() {
                            "bearer" => {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.req.auth_token)
                                        .hint_text("token — {{token}} works")
                                        .desired_width(300.0),
                                );
                            }
                            "basic" => {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.req.auth_user)
                                        .hint_text("username")
                                        .desired_width(150.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.req.auth_pass)
                                        .hint_text("password")
                                        .desired_width(150.0),
                                );
                            }
                            "api_key" => {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.req.auth_header)
                                        .hint_text("X-API-Key")
                                        .desired_width(140.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.req.auth_token)
                                        .hint_text("value — {{key}} works")
                                        .desired_width(220.0),
                                );
                            }
                            _ => {}
                        }
                    });
                    ui.label(
                        egui::RichText::new("A manual Authorization header in the Headers tab takes precedence over this. {{variables}} work in every field.")
                            .weak()
                            .size(12.0),
                    );
                }
                Tab::Headers => {
                    kv_editor(ui, &mut self.req.headers, "Header-Name", "value");
                    if ui.button("+ header").clicked() {
                        self.req.headers.push(Kv::default());
                    }
                }
                Tab::Tests => {
                    let mut remove: Option<usize> = None;
                    for (i, t) in self.req.tests.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let label = TEST_KINDS
                                .iter()
                                .find(|(k, _)| *k == t.kind)
                                .map(|(_, l)| *l)
                                .unwrap_or("Test");
                            egui::ComboBox::from_id_salt(format!("testkind{i}"))
                                .selected_text(label)
                                .show_ui(ui, |ui| {
                                    for (k, l) in TEST_KINDS {
                                        ui.selectable_value(&mut t.kind, k.to_string(), l);
                                    }
                                });
                            let hint = match t.kind.as_str() {
                                "header" => "header name",
                                "json_path" => "path e.g. user.id",
                                _ => "—",
                            };
                            ui.add(
                                egui::TextEdit::singleline(&mut t.target)
                                    .hint_text(hint)
                                    .desired_width(150.0),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut t.value)
                                    .hint_text("expected")
                                    .desired_width(180.0),
                            );
                            if ui.button("✕").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        self.req.tests.remove(i);
                    }
                    if ui.button("+ test").clicked() {
                        self.req.tests.push(Test {
                            kind: "status".into(),
                            target: String::new(),
                            value: "200".into(),
                        });
                    }
                    if !self.test_results.is_empty() {
                        ui.separator();
                        ui.label("Last run (full results in the response panel below):");
                        for r in &self.test_results {
                            ui.horizontal(|ui| {
                                if r.pass {
                                    ui.label(egui::RichText::new("PASS").color(egui::Color32::from_rgb(52, 211, 153)).strong());
                                } else {
                                    ui.label(egui::RichText::new("FAIL").color(egui::Color32::from_rgb(255, 180, 171)).strong());
                                }
                                ui.label(&r.label);
                                ui.label(egui::RichText::new(&r.actual).weak());
                            });
                        }
                    }

                    ui.separator();
                    ui.label(
                        egui::RichText::new("Extractors — save response values into variables")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(156, 163, 175)),
                    );
                    let mut remove_ex: Option<usize> = None;
                    for (i, ex) in self.req.extractors.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let elabel = if ex.kind == "header" { "Header" } else { "JSON path" };
                            egui::ComboBox::from_id_salt(format!("exkind{i}"))
                                .selected_text(elabel)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut ex.kind, "json_path".to_string(), "JSON path");
                                    ui.selectable_value(&mut ex.kind, "header".to_string(), "Header");
                                });
                            ui.add(
                                egui::TextEdit::singleline(&mut ex.source)
                                    .hint_text("path e.g. data.token / header name")
                                    .desired_width(190.0),
                            );
                            ui.label("→");
                            ui.add(
                                egui::TextEdit::singleline(&mut ex.var)
                                    .hint_text("variable")
                                    .desired_width(130.0),
                            );
                            ui.checkbox(&mut ex.save, "save to env file");
                            if ui.button("✕").clicked() {
                                remove_ex = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove_ex {
                        self.req.extractors.remove(i);
                    }
                    if ui.button("+ extractor").clicked() {
                        self.req.extractors.push(Extractor {
                            kind: "json_path".into(),
                            source: String::new(),
                            var: String::new(),
                            save: false,
                        });
                    }
                    ui.label(
                        egui::RichText::new("Runs after every send (also in Run all / CLI, so requests can chain). Example: JSON path data.token → variable token, then use {{token}}.")
                            .weak()
                            .size(12.0),
                    );

                    ui.separator();
                    ui.label(
                        egui::RichText::new("Golden response")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(156, 163, 175)),
                    );
                    if self.req.golden.is_empty() {
                        ui.label(egui::RichText::new("No golden captured yet.").weak());
                    } else {
                        ui.label(format!("Golden captured ({} bytes)", self.req.golden.len()));
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(self.response.is_some(), egui::Button::new("Capture current response as golden"))
                            .clicked()
                        {
                            if let Some(r) = &self.response {
                                self.req.golden = r.body.clone();
                                self.golden_match = Some(true);
                                self.golden_diff.clear();
                            }
                        }
                        if ui.button("Clear golden").clicked() {
                            self.req.golden.clear();
                            self.golden_match = None;
                            self.golden_diff.clear();
                        }
                    });
                    code_editor(ui, &mut self.req.golden, 5, "Expected response body (paste, or capture above)…");
                    match self.golden_match {
                        Some(true) => {
                            ui.label(
                                egui::RichText::new("Last response matches golden ✓")
                                    .strong()
                                    .color(egui::Color32::from_rgb(52, 211, 153)),
                            );
                        }
                        Some(false) => {
                            ui.label(
                                egui::RichText::new("Last response differs from golden — diff in the response panel (Test Results).")
                                    .strong()
                                    .color(egui::Color32::from_rgb(255, 180, 171)),
                            );
                        }
                        None => {}
                    }
                }
                Tab::Settings => {
                    ui.label(
                        egui::RichText::new("Proxy")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(156, 163, 175)),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.req.proxy)
                            .hint_text("http://host:port or {{proxy}} — empty = direct")
                            .desired_width(380.0),
                    );
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Client certificate (mTLS)")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(156, 163, 175)),
                    );
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.req.client_cert)
                                .hint_text("path to combined .pem (certificate + PKCS8 key)")
                                .desired_width(380.0),
                        );
                        if ui.button("Pick…").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .set_title("Choose client certificate (.pem)")
                                .add_filter("PEM", &["pem", "key", "crt", "cer"])
                                .pick_file()
                            {
                                self.req.client_cert = p.display().to_string();
                            }
                        }
                    });
                    ui.label(
                        egui::RichText::new("Leave empty for system defaults. The server must request client authentication.")
                            .weak()
                            .size(12.0),
                    );
                }
            }

            if do_format {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&self.req.body) {
                    if let Ok(s) = serde_json::to_string_pretty(&v) {
                        self.req.body = s;
                    }
                }
            }
            if do_save {
                self.save_request();
            }
            if do_delete {
                self.delete_request();
            }
            if do_send {
                self.send();
            }
            if do_curl || do_snippet.is_some() {
                match self.build_wire() {
                    Ok(w) => {
                        let text = match do_snippet {
                            Some("fetch") => snippet_fetch(&w),
                            Some("python") => snippet_python(&w),
                            Some("go") => snippet_go(&w),
                            Some("axios") => snippet_axios(&w),
                            _ => to_curl(&w),
                        };
                        ui.ctx().copy_text(text);
                        self.status_msg = "Snippet copied to clipboard".into();
                    }
                    Err(e) => self.status_msg = e,
                }
            }
            if do_intro {
                self.introspect();
            }

            if self.sending {
                ui.label("Sending… (response appears in the panel below)");
            }
        });
    }
}

pub fn method_color(m: &str) -> egui::Color32 {
    // Brutus design tokens: success / primary sky / secondary orange / tertiary / error.
    match m {
        "GET" => egui::Color32::from_rgb(52, 211, 153),
        "POST" => egui::Color32::from_rgb(92, 200, 255),
        "PUT" => egui::Color32::from_rgb(251, 146, 60),
        "PATCH" => egui::Color32::from_rgb(148, 163, 184),
        "DELETE" => egui::Color32::from_rgb(255, 180, 171),
        _ => egui::Color32::from_rgb(148, 163, 184),
    }
}

/// Editable code area with a line-number gutter (Relay style).
/// Gutter stays aligned while everything fits in `rows`; very long files
/// scroll inside the text box and the gutter stops tracking past that.
pub fn code_editor(ui: &mut egui::Ui, text: &mut String, rows: usize, hint: &str) {
    let lines = text.lines().count().max(1);
    let shown = rows.max(3);
    egui::Frame::default()
        .fill(egui::Color32::from_rgb(0x0C, 0x0D, 0x10))
        .inner_margin(8.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(shown as f32 * 20.0 + 16.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                            for i in 1..=lines.min(400) {
                                ui.label(
                                    egui::RichText::new(i.to_string())
                                        .monospace()
                                        .size(12.5)
                                        .color(egui::Color32::from_rgb(0x6B, 0x72, 0x80)),
                                );
                            }
                        });
                        ui.separator();
                        ui.add(
                            egui::TextEdit::multiline(text)
                                .font(egui::FontId::monospace(12.5))
                                .hint_text(hint)
                                .desired_rows(shown.min(40))
                                .desired_width(f32::INFINITY),
                        );
                    });
                });
        });
}

pub fn kv_editor(ui: &mut egui::Ui, rows: &mut Vec<Kv>, kh: &str, vh: &str) {
    let kw = (ui.available_width() * 0.35).max(90.0);
    let vw = (ui.available_width() * 0.5).max(120.0);
    let mut remove: Option<usize> = None;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut row.key).hint_text(kh).desired_width(kw));
            ui.add(egui::TextEdit::singleline(&mut row.value).hint_text(vh).desired_width(vw));
            if ui.button("✕").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        rows.remove(i);
    }
}

/// Brutus design system (from the Stitch project, "Brutus — API Studio"):
/// charcoal surfaces #121316/#0C0D10/#181A1F/#1F2128, sky primary #5CC8FF
/// on #0284C7, orange secondary #FB923C, Instrument Sans body,
/// Red Hat Text headlines, Spline Sans Mono code.
pub fn apply_theme(cc: &eframe::CreationContext<'_>) {
    let ctx = &cc.egui_ctx;
    ctx.set_theme(egui::ThemePreference::Dark);

    // Embedded design fonts (OFL, see assets/fonts/OFL.txt).
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "instrument".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/InstrumentSans.ttf"
        ))),
    );
    fonts.font_data.insert(
        "redhat".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/RedHatText.ttf"
        ))),
    );
    fonts.font_data.insert(
        "spline".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/SplineSansMono.ttf"
        ))),
    );
    if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        f.insert(0, "instrument".into());
    }
    if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        f.insert(0, "spline".into());
    }
    fonts.families.insert(
        egui::FontFamily::Name("Red Hat Text".into()),
        vec!["redhat".into(), "instrument".into()],
    );
    fonts.families.insert(
        egui::FontFamily::Name("Instrument Sans".into()),
        vec!["instrument".into()],
    );
    ctx.set_fonts(fonts);

    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.indent = 12.0;
        let inst = egui::FontFamily::Name("Instrument Sans".into());
        let redhat = egui::FontFamily::Name("Red Hat Text".into());
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::new(20.0, redhat.clone()));
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::new(14.0, inst.clone()));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::new(14.0, inst.clone()));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::new(12.0, inst.clone()));
        s.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(13.0));

        let v = &mut s.visuals;
        v.panel_fill = egui::Color32::from_rgb(0x12, 0x13, 0x16);
        v.window_fill = egui::Color32::from_rgb(0x1F, 0x21, 0x28);
        v.extreme_bg_color = egui::Color32::from_rgb(0x0C, 0x0D, 0x10);
        v.text_edit_bg_color = Some(egui::Color32::from_rgb(0x0C, 0x0D, 0x10));
        v.faint_bg_color = egui::Color32::from_rgb(0x18, 0x1A, 0x1F);
        v.weak_text_color = Some(egui::Color32::from_rgb(0x9C, 0xA3, 0xAF));
        v.hyperlink_color = egui::Color32::from_rgb(0x5C, 0xC8, 0xFF);
        v.window_corner_radius = egui::CornerRadius::same(12);
        v.menu_corner_radius = egui::CornerRadius::same(8);

        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::same(6);
            w.fg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(0xE5, 0xE7, 0xEB));
        }
        v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(0x2A, 0x2D, 0x36);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(0x35, 0x38, 0x42);
        v.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0x2E, 0x32, 0x3D));
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(0x35, 0x38, 0x42);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(0x35, 0x38, 0x42);
        v.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0x6B, 0x72, 0x80));
        v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(0x35, 0x38, 0x42);
        v.widgets.active.bg_fill = egui::Color32::from_rgb(0x35, 0x38, 0x42);
        v.widgets.open.weak_bg_fill = egui::Color32::from_rgb(0x35, 0x38, 0x42);
        v.widgets.open.bg_fill = egui::Color32::from_rgb(0x35, 0x38, 0x42);
        v.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0x2E, 0x32, 0x3D));
        v.widgets.noninteractive.fg_stroke =
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0xE5, 0xE7, 0xEB));

        v.selection.bg_fill = egui::Color32::from_rgba_premultiplied(0x02, 0x84, 0xC7, 120);
        v.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(0x5C, 0xC8, 0xFF));
    });
}

