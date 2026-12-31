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
use crate::ui::*;
use crate::cli::*;
use eframe::egui;

pub struct App {
    pub collection: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub search: String,
    pub selected: Option<PathBuf>,
    pub req: RequestFile,
    pub saved_snapshot: String,
    pub tab: Tab,
    pub envs: Vec<String>,
    pub active_env: String,
    pub env_vars: Vec<Kv>,
    pub env_new_name: String,
    pub show_env_edit: bool,
    pub response: Option<ResponseData>,
    pub response_display: String,
    pub pretty: bool,
    pub test_results: Vec<TestResult>,
    pub sending: bool,
    pub rx: Option<Receiver<Result<ExecOutcome, String>>>,
    pub status_msg: String,
    pub git_branch: String,
    pub git_dirty: usize,
    pub git_ok: bool,
    pub commit_msg: String,
    pub history: Vec<HistoryEntry>,
    pub resp_search: String,
    pub schema_fields: Vec<String>,
    pub golden_diff: Vec<(char, String)>,
    pub golden_match: Option<bool>,
    pub show_quick: bool,
    pub quick_text: String,
    pub import_curl_open: bool,
    pub import_curl_text: String,
    pub run_results: Vec<RunResult>,
    pub run_rx: Option<Receiver<Vec<RunResult>>>,
    pub running_all: bool,
    pub show_run_results: bool,
    pub intro_rx: Option<Receiver<Result<ResponseData, String>>>,
    pub resp_tab: RespTab,
    pub avatar: String,
    pub logo_tex: Option<egui::TextureHandle>,
    pub quick_index: usize,
    pub import_fetch_rx: Option<Receiver<Result<String, String>>>,
}

impl App {
    pub(crate) fn new() -> Self {
        let mut app = App {
            collection: None,
            entries: Vec::new(),
            search: String::new(),
            selected: None,
            req: RequestFile::default(),
            saved_snapshot: String::new(),
            tab: Tab::Body,
            envs: Vec::new(),
            active_env: String::new(),
            env_vars: Vec::new(),
            env_new_name: String::new(),
            show_env_edit: false,
            response: None,
            response_display: String::new(),
            pretty: true,
            test_results: Vec::new(),
            sending: false,
            rx: None,
            status_msg: String::new(),
            git_branch: String::new(),
            git_dirty: 0,
            git_ok: false,
            commit_msg: String::new(),
            history: load_history(),
            resp_search: String::new(),
            schema_fields: Vec::new(),
            golden_diff: Vec::new(),
            golden_match: None,
            show_quick: false,
            quick_text: String::new(),
            import_curl_open: false,
            import_curl_text: String::new(),
            run_results: Vec::new(),
            run_rx: None,
            running_all: false,
            show_run_results: false,
            intro_rx: None,
            resp_tab: RespTab::Body,
            avatar: "B".into(),
            logo_tex: None,
            quick_index: 0,
            import_fetch_rx: None,
        };
        // Avatar initials from your configured Git name (rail, like the design).
        if let Ok(o) = quiet_command("git").args(["config", "user.name"]).output() {
            let name = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let initials: String = name
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .take(2)
                .filter_map(|w| w.chars().next())
                .collect::<String>()
                .to_uppercase();
            if !initials.is_empty() {
                app.avatar = initials;
            }
        }
        app.saved_snapshot = snapshot(&app.req);
        let initial = std::env::args()
            .nth(1)
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(load_config);
        if let Some(p) = initial {
            app.open_collection(p);
        }
        app
    }

    /// Minimal App carrying just a request + variables (for `execute`).
    pub(crate) fn bare(req: RequestFile, vars: BTreeMap<String, String>) -> App {
        App {
            collection: None,
            entries: Vec::new(),
            search: String::new(),
            selected: None,
            req,
            saved_snapshot: String::new(),
            tab: Tab::Body,
            envs: Vec::new(),
            active_env: String::new(),
            env_vars: vars
                .into_iter()
                .map(|(key, value)| Kv { key, value, file: false })
                .collect(),
            env_new_name: String::new(),
            show_env_edit: false,
            response: None,
            response_display: String::new(),
            pretty: true,
            test_results: Vec::new(),
            sending: false,
            rx: None,
            status_msg: String::new(),
            git_branch: String::new(),
            git_dirty: 0,
            git_ok: false,
            commit_msg: String::new(),
            history: Vec::new(),
            resp_search: String::new(),
            schema_fields: Vec::new(),
            golden_diff: Vec::new(),
            golden_match: None,
            show_quick: false,
            quick_text: String::new(),
            import_curl_open: false,
            import_curl_text: String::new(),
            run_results: Vec::new(),
            run_rx: None,
            running_all: false,
            show_run_results: false,
            intro_rx: None,
            resp_tab: RespTab::Body,
            avatar: "B".into(),
            logo_tex: None,
            quick_index: 0,
            import_fetch_rx: None,
        }
    }

    pub(crate) fn ensure_logo(&mut self, ctx: &egui::Context) {
        if self.logo_tex.is_some() {
            return;
        }
        if let Ok(img) = image::load_from_memory(include_bytes!("../assets/logo.jpg")) {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let ci = egui::ColorImage::from_rgba_unmultiplied(
                [w as usize, h as usize],
                rgba.as_raw(),
            );
            self.logo_tex = Some(ctx.load_texture(
                "brutus-logo",
                ci,
                egui::TextureOptions::LINEAR,
            ));
        }
    }

    pub(crate) fn push_history(&mut self, status: u16, ms: u128) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.history.push(HistoryEntry {
            ts,
            name: self.req.name.clone(),
            method: self.req.method.clone(),
            url: self.req.url.clone(),
            status,
            ms,
            path: self
                .selected
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
        });
        if self.history.len() > 100 {
            let drop_n = self.history.len() - 100;
            self.history.drain(0..drop_n);
        }
        save_history_file(&self.history);
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.selected.is_some() && snapshot(&self.req) != self.saved_snapshot
    }

    pub(crate) fn open_collection(&mut self, p: PathBuf) {
        self.collection = Some(p.clone());
        self.selected = None;
        self.req = RequestFile::default();
        self.saved_snapshot = snapshot(&self.req);
        self.response = None;
        self.response_display.clear();
        self.test_results.clear();
        self.scan();
        self.scan_envs();
        if let Some(first) = self.envs.first() {
            self.active_env = first.clone();
        }
        self.load_env();
        self.refresh_git();
        save_config(&p);
        self.status_msg = format!("Opened {}", p.display());
    }

    pub(crate) fn scan(&mut self) {
        self.entries.clear();
        let Some(col) = self.collection.clone() else { return };
        let mut paths = Vec::new();
        collect_json(&col, &mut paths);
        paths.sort();
        for path in paths {
            let parsed = std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<RequestFile>(&s).ok());
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("?")
                .to_string();
            let (method, name) = match &parsed {
                Some(r) => (
                    if r.method.is_empty() { "GET".into() } else { r.method.to_uppercase() },
                    if r.name.trim().is_empty() { stem.clone() } else { r.name.clone() },
                ),
                None => ("?".into(), stem),
            };
            let rel = path
                .strip_prefix(&col)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            self.entries.push(Entry { path, rel, method, name });
        }
    }

    pub(crate) fn scan_envs(&mut self) {
        self.envs.clear();
        let Some(col) = &self.collection else { return };
        let dir = col.join("environments");
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("json") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    self.envs.push(stem.to_string());
                }
            }
        }
        self.envs.sort();
    }

    pub(crate) fn load_env(&mut self) {
        self.env_vars.clear();
        if self.active_env.is_empty() {
            return;
        }
        let Some(col) = self.collection.clone() else { return };
        let p = col.join("environments").join(format!("{}.json", self.active_env));
        if let Ok(s) = std::fs::read_to_string(&p) {
            if let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(&s) {
                self.env_vars = map
                    .into_iter()
                    .map(|(key, value)| Kv { key, value, file: false })
                    .collect();
            }
        }
    }

    pub(crate) fn env_map(&self) -> BTreeMap<String, String> {
        self.env_vars
            .iter()
            .filter(|kv| !kv.key.trim().is_empty())
            .map(|kv| (kv.key.trim().to_string(), kv.value.clone()))
            .collect()
    }

    pub(crate) fn save_env(&mut self) {
        let Some(col) = self.collection.clone() else {
            self.status_msg = "Open a collection first".into();
            return;
        };
        let raw = self.env_new_name.trim().to_string();
        let name = if !raw.is_empty() { slugify(&raw) } else { self.active_env.clone() };
        if name.is_empty() {
            self.status_msg = "Give the environment a name first".into();
            return;
        }
        let dir = col.join("environments");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.status_msg = format!("Could not create environments folder: {e}");
            return;
        }
        let text = serde_json::to_string_pretty(&self.env_map()).unwrap_or_default();
        match std::fs::write(dir.join(format!("{name}.json")), format!("{text}\n")) {
            Ok(()) => {
                self.active_env = name;
                self.env_new_name.clear();
                self.scan_envs();
                self.status_msg = format!("Environment '{}' saved", self.active_env);
            }
            Err(e) => self.status_msg = format!("Could not save environment: {e}"),
        }
    }

    pub(crate) fn load_request(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<RequestFile>(&s) {
                Ok(mut r) => {
                    if r.method.is_empty() {
                        r.method = "GET".into();
                    }
                    if r.body_kind.is_empty() {
                        r.body_kind = "none".into();
                    }
                    self.req = r;
                    self.selected = Some(path);
                    self.saved_snapshot = snapshot(&self.req);
                    self.response = None;
                    self.response_display.clear();
                    self.test_results.clear();
                    self.schema_fields.clear();
                    self.golden_diff.clear();
                    self.golden_match = None;
                    self.resp_search.clear();
                    self.status_msg = "Loaded".into();
                }
                Err(e) => self.status_msg = format!("Could not parse {}: {e}", path.display()),
            },
            Err(e) => self.status_msg = format!("Could not read {}: {e}", path.display()),
        }
    }

    pub(crate) fn save_request(&mut self) {
        let Some(cur) = self.selected.clone() else {
            self.status_msg = "No request selected".into();
            return;
        };
        if self.req.name.trim().is_empty() {
            self.req.name = cur
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("untitled")
                .to_string();
        }
        let dir = cur.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
        let mut dest = dir.join(format!("{}.json", slugify(&self.req.name)));
        if dest != cur && dest.exists() {
            let mut i = 2;
            loop {
                let cand = dir.join(format!("{}-{}.json", slugify(&self.req.name), i));
                if cand == cur || !cand.exists() {
                    dest = cand;
                    break;
                }
                i += 1;
            }
        }
        let text = serde_json::to_string_pretty(&self.req).unwrap_or_default();
        match std::fs::write(&dest, format!("{text}\n")) {
            Ok(()) => {
                if dest != cur {
                    let _ = std::fs::remove_file(&cur);
                }
                self.selected = Some(dest.clone());
                self.saved_snapshot = snapshot(&self.req);
                self.scan();
                self.status_msg = format!("Saved {}", dest.display());
            }
            Err(e) => self.status_msg = format!("Could not save: {e}"),
        }
    }

    pub(crate) fn new_request(&mut self) {
        let Some(col) = self.collection.clone() else {
            self.status_msg = "Open a collection first".into();
            return;
        };
        let mut dest = col.join("untitled.json");
        let mut i = 2;
        while dest.exists() {
            dest = col.join(format!("untitled-{i}.json"));
            i += 1;
        }
        let req = RequestFile {
            name: "Untitled".into(),
            method: "GET".into(),
            url: "https://".into(),
            body_kind: "none".into(),
            tests: vec![Test { kind: "status".into(), target: String::new(), value: "200".into() }],
            ..Default::default()
        };
        let text = serde_json::to_string_pretty(&req).unwrap_or_default();
        match std::fs::write(&dest, format!("{text}\n")) {
            Ok(()) => {
                self.scan();
                self.load_request(dest);
            }
            Err(e) => self.status_msg = format!("Could not create request: {e}"),
        }
    }

    pub(crate) fn delete_request(&mut self) {
        let Some(cur) = self.selected.clone() else { return };
        match std::fs::remove_file(&cur) {
            Ok(()) => {
                self.selected = None;
                self.req = RequestFile::default();
                self.saved_snapshot = snapshot(&self.req);
                self.response = None;
                self.response_display.clear();
                self.test_results.clear();
                self.scan();
                self.status_msg = "Deleted (recoverable from Git if committed)".into();
            }
            Err(e) => self.status_msg = format!("Could not delete: {e}"),
        }
    }

    pub(crate) fn refresh_git(&mut self) {
        self.git_ok = false;
        self.git_branch.clear();
        self.git_dirty = 0;
        let Some(col) = self.collection.clone() else { return };
        if let Some(b) = git_out(&col, &["rev-parse", "--abbrev-ref", "HEAD"]) {
            self.git_ok = true;
            self.git_branch = b;
        }
        if let Some(s) = git_out(&col, &["status", "--porcelain"]) {
            self.git_dirty = s.lines().count();
        }
    }

    pub(crate) fn commit(&mut self) {
        let Some(col) = self.collection.clone() else { return };
        let ok_add = quiet_command("git")
            .arg("-C")
            .arg(&col)
            .args(["add", "-A"])
            .output();
        match ok_add {
            Ok(o) if o.status.success() => {}
            Ok(o) => {
                self.status_msg = String::from_utf8_lossy(&o.stderr).trim().to_string();
                return;
            }
            Err(e) => {
                self.status_msg = format!("Could not run git: {e}");
                return;
            }
        }
        let msg = if self.commit_msg.trim().is_empty() {
            "Update requests".to_string()
        } else {
            self.commit_msg.trim().to_string()
        };
        match quiet_command("git")
            .arg("-C")
            .arg(&col)
            .args(["commit", "-m", &msg])
            .output()
        {
            Ok(o) => {
                let mut text = String::from_utf8_lossy(&o.stdout).to_string();
                text.push_str(&String::from_utf8_lossy(&o.stderr));
                let first: Vec<&str> = text.lines().take(3).collect();
                self.status_msg = if first.is_empty() {
                    "Git commit done".into()
                } else {
                    first.join(" | ")
                };
                if o.status.success() {
                    self.commit_msg.clear();
                }
            }
            Err(e) => self.status_msg = format!("Could not run git: {e}"),
        }
        self.refresh_git();
    }

    /// Creates `<folder>/brutus/` (with `environments/dev.json`) inside an
    /// existing project folder, reusing its Git repo or running `git init`.
    pub(crate) fn init_project_in(&mut self, folder: PathBuf) {
        let brutus_dir = folder.join("brutus");
        let env_dir = brutus_dir.join("environments");
        if let Err(e) = std::fs::create_dir_all(&env_dir) {
            self.status_msg = format!("Could not create brutus folder: {e}");
            return;
        }
        let dev = env_dir.join("dev.json");
        if !dev.exists() {
            let _ = std::fs::write(&dev, "{}\n");
        }
        let git_note = if git_out(&folder, &["rev-parse", "--show-toplevel"]).is_some() {
            "using your existing Git repository".to_string()
        } else {
            match quiet_command("git").arg("-C").arg(&folder).arg("init").output() {
                Ok(o) if o.status.success() => "initialized a new Git repository here".into(),
                Ok(o) => format!(
                    "git init failed: {}",
                    String::from_utf8_lossy(&o.stderr).trim()
                ),
                Err(e) => format!("git not found ({e}); run `git init` yourself"),
            }
        };
        self.open_collection(brutus_dir);
        self.status_msg = format!("Brutus project ready in {} — {git_note}", folder.display());
    }

    pub(crate) fn build_wire(&self) -> Result<Wire, String> {
        let vars = self.env_map();
        let sub = |s: &str| substitute(s, &vars);
        let raw_url = sub(&self.req.url);
        if raw_url.trim().is_empty() {
            return Err("Enter a URL first".into());
        }
        let method = if self.req.method.is_empty() {
            "GET".into()
        } else {
            self.req.method.clone()
        };
        let params: Vec<(String, String)> = self
            .req
            .params
            .iter()
            .filter(|p| !p.key.trim().is_empty())
            .map(|p| (sub(p.key.trim()), sub(&p.value)))
            .collect();
        let url = append_params(&raw_url, &params);

        let mut headers: Vec<(String, String)> = self
            .req
            .headers
            .iter()
            .filter(|h| !h.key.trim().is_empty())
            .map(|h| (sub(h.key.trim()), sub(&h.value)))
            .collect();
        let has_header = |hs: &Vec<(String, String)>, name: &str| {
            hs.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
        };
        match self.req.auth_kind.as_str() {
            "bearer" => {
                let token = sub(&self.req.auth_token);
                if !token.is_empty() && !has_header(&headers, "Authorization") {
                    headers.push(("Authorization".into(), format!("Bearer {token}")));
                }
            }
            "basic" => {
                let creds = format!("{}:{}", sub(&self.req.auth_user), sub(&self.req.auth_pass));
                if creds != ":" && !has_header(&headers, "Authorization") {
                    headers.push(("Authorization".into(), format!("Basic {}", b64_encode(creds.as_bytes()))));
                }
            }
            "api_key" => {
                let mut name = sub(&self.req.auth_header);
                name = name.trim().to_string();
                if name.is_empty() {
                    name = "X-API-Key".into();
                }
                let value = sub(&self.req.auth_token);
                if !value.is_empty() && !has_header(&headers, &name) {
                    headers.push((name, value));
                }
            }
            _ => {}
        }

        let (body_kind, body, form, files) = match self.req.body_kind.as_str() {
            "graphql" => {
                let q = sub(&self.req.graphql_query);
                let vars_text = sub(&self.req.graphql_variables);
                let v: serde_json::Value = if vars_text.trim().is_empty() {
                    serde_json::Value::Null
                } else {
                    serde_json::from_str(&vars_text)
                        .map_err(|e| format!("GraphQL variables must be valid JSON: {e}"))?
                };
                if !has_header(&headers, "Content-Type") {
                    headers.push(("Content-Type".into(), "application/json".into()));
                }
                (
                    "raw".to_string(),
                    serde_json::json!({"query": q, "variables": v}).to_string(),
                    Vec::new(),
                    Vec::new(),
                )
            }
            "form" => (
                "form".to_string(),
                String::new(),
                self.req
                    .form
                    .iter()
                    .filter(|f| !f.key.trim().is_empty())
                    .map(|f| (sub(f.key.trim()), sub(&f.value)))
                    .collect(),
                Vec::new(),
            ),
            "multipart" => {
                let mut form = Vec::new();
                let mut files = Vec::new();
                for f in self.req.form.iter().filter(|f| !f.key.trim().is_empty()) {
                    if f.file {
                        files.push((sub(f.key.trim()), sub(&f.value)));
                    } else {
                        form.push((sub(f.key.trim()), sub(&f.value)));
                    }
                }
                ("multipart".to_string(), String::new(), form, files)
            }
            "raw" => ("raw".to_string(), sub(&self.req.body), Vec::new(), Vec::new()),
            _ => ("none".to_string(), String::new(), Vec::new(), Vec::new()),
        };

        let identity = {
            let p = sub(&self.req.client_cert);
            let p = p.trim().to_string();
            if p.is_empty() {
                None
            } else {
                Some(
                    std::fs::read(&p)
                        .map_err(|e| format!("Client certificate file {p}: {e}"))?,
                )
            }
        };

        Ok(Wire {
            method,
            url,
            headers,
            body_kind,
            body,
            form,
            files,
            proxy: sub(&self.req.proxy),
            identity,
        })
    }

    pub(crate) fn send(&mut self) {
        if self.sending {
            return;
        }
        // Validate synchronously so errors (bad GraphQL vars, unreadable
        // cert/file) surface immediately instead of after spawning.
        if let Err(e) = self.build_wire() {
            self.status_msg = e;
            return;
        }
        let req = self.req.clone();
        let mut vars = self.env_map();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(execute(&req, &mut vars));
        });
        self.rx = Some(rx);
        self.sending = true;
        self.test_results.clear();
        self.status_msg = "Sending…".into();
    }

    pub(crate) fn poll_response(&mut self) {
        let Some(rx) = self.rx.take() else { return };
        match rx.try_recv() {
            Ok(Ok(outcome)) => {
                self.test_results = outcome.tests.clone();
                let mut save_env = false;
                for (k, v, save) in &outcome.extracted {
                    match self.env_vars.iter_mut().find(|kv| &kv.key == k) {
                        Some(kv) => kv.value = v.clone(),
                        None => self.env_vars.push(Kv { key: k.clone(), value: v.clone(), file: false }),
                    }
                    if *save {
                        save_env = true;
                    }
                }
                let resp = outcome.resp;
                self.golden_match = if self.req.golden.is_empty() {
                    None
                } else {
                    Some(self.req.golden == resp.body)
                };
                self.golden_diff = if self.req.golden.is_empty() {
                    Vec::new()
                } else {
                    line_diff(&self.req.golden, &resp.body)
                };
                self.push_history(resp.status, resp.ms);
                self.response = Some(resp);
                self.refresh_response_display();
                self.sending = false;
                if save_env && !self.active_env.is_empty() {
                    self.save_env();
                }
                self.status_msg = "Done".into();
            }
            Ok(Err(e)) => {
                let resp = ResponseData {
                    status: 0,
                    headers: Vec::new(),
                    body: e.clone(),
                    bytes: e.as_bytes().to_vec(),
                    ms: 0,
                };
                self.test_results = eval_tests(&self.req.tests, &resp);
                self.push_history(0, 0);
                self.response = Some(resp);
                self.refresh_response_display();
                self.sending = false;
                self.status_msg = format!("Request failed: {e}");
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.sending = false;
                self.status_msg = "Request thread ended unexpectedly".into();
            }
        }
    }

    pub(crate) fn refresh_response_display(&mut self) {
        let Some(r) = &self.response else {
            self.response_display.clear();
            return;
        };
        self.response_display = if self.pretty {
            serde_json::from_str::<serde_json::Value>(&r.body)
                .map(|v| serde_json::to_string_pretty(&v).unwrap_or_else(|_| r.body.clone()))
                .unwrap_or_else(|_| r.body.clone())
        } else {
            r.body.clone()
        };
    }

    pub(crate) fn write_imported(&mut self, req: &RequestFile, subdir: &str) -> Option<PathBuf> {
        let col = self.collection.clone()?;
        let dir = if subdir.is_empty() {
            col.clone()
        } else {
            col.join(subdir)
        };
        std::fs::create_dir_all(&dir).ok()?;
        let mut r = req.clone();
        if r.method.is_empty() {
            r.method = "GET".into();
        }
        if r.body_kind.is_empty() {
            r.body_kind = "none".into();
        }
        if r.name.trim().is_empty() {
            r.name = "untitled".into();
        }
        let base = slugify(&r.name);
        let mut dest = dir.join(format!("{base}.json"));
        let mut i = 2;
        while dest.exists() {
            dest = dir.join(format!("{base}-{i}.json"));
            i += 1;
        }
        let text = serde_json::to_string_pretty(&r).unwrap_or_default();
        std::fs::write(&dest, format!("{text}\n")).ok()?;
        Some(dest)
    }

    pub(crate) fn import_postman(&mut self, path: PathBuf) {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                self.status_msg = format!("Could not read file: {e}");
                return;
            }
        };
        match import_postman_collection(&text) {
            Ok(list) => {
                let mut n = 0;
                for (folder, req) in &list {
                    if self.write_imported(req, folder).is_some() {
                        n += 1;
                    }
                }
                self.scan();
                self.status_msg = format!("Imported {n} request(s) from Postman collection");
            }
            Err(e) => self.status_msg = e,
        }
    }

    pub(crate) fn import_bruno(&mut self, root: PathBuf) {
        let mut files = Vec::new();
        collect_bru(&root, &mut files);
        files.sort();
        let mut n = 0;
        for p in &files {
            let Ok(text) = std::fs::read_to_string(p) else { continue };
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("request")
                .to_string();
            let req = parse_bru(&text, &stem);
            let subdir = p
                .parent()
                .and_then(|par| par.strip_prefix(&root).ok())
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if self.write_imported(&req, &subdir).is_some() {
                n += 1;
            }
        }
        let mut env_count = 0;
        if let Some(col) = self.collection.clone() {
            let env_src = root.join("environments");
            if let Ok(rd) = std::fs::read_dir(&env_src) {
                let env_dir = col.join("environments");
                let _ = std::fs::create_dir_all(&env_dir);
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) != Some("bru") {
                        continue;
                    }
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("env")
                        .to_string();
                    let dest = env_dir.join(format!("{stem}.json"));
                    if dest.exists() {
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(&p) else { continue };
                    let mut map = BTreeMap::new();
                    for hdr in ["vars {", "var {"] {
                        if let Some(block) = capture_block(&text, hdr) {
                            for kv in bru_kvs(&block) {
                                map.insert(kv.key, kv.value);
                            }
                        }
                    }
                    if !map.is_empty() {
                        if let Ok(s) = serde_json::to_string_pretty(&map) {
                            if std::fs::write(&dest, format!("{s}\n")).is_ok() {
                                env_count += 1;
                            }
                        }
                    }
                }
            }
        }
        self.scan();
        self.scan_envs();
        let suffix = if env_count > 0 {
            format!(" and {env_count} environment(s)")
        } else {
            String::new()
        };
        self.status_msg = format!("Imported {n} Bruno request(s){suffix}");
    }

    pub(crate) fn import_openapi(&mut self, path: PathBuf) {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                self.status_msg = format!("Could not read file: {e}");
                return;
            }
        };
        match openapi_to_reqs(&text) {
            Ok((list, envmap)) => {
                if let Some(map) = envmap {
                    if let Some(col) = self.collection.clone() {
                        let env_dir = col.join("environments");
                        let _ = std::fs::create_dir_all(&env_dir);
                        let dest = env_dir.join("openapi.json");
                        if !dest.exists() {
                            if let Ok(s) = serde_json::to_string_pretty(&map) {
                                let _ = std::fs::write(&dest, format!("{s}\n"));
                            }
                        }
                    }
                }
                let mut n = 0;
                for (folder, req) in &list {
                    if self.write_imported(req, folder).is_some() {
                        n += 1;
                    }
                }
                self.scan();
                self.scan_envs();
                self.status_msg = format!("Imported {n} request(s) from OpenAPI spec (environment 'openapi' may have been created)");
            }
            Err(e) => self.status_msg = e,
        }
    }

    pub(crate) fn import_curl(&mut self) {
        match parse_curl(&self.import_curl_text) {
            Ok(req) => {
                let dest = self.write_imported(&req, "");
                self.scan();
                match dest {
                    Some(d) => {
                        self.import_curl_open = false;
                        self.import_curl_text.clear();
                        self.load_request(d);
                        self.status_msg = "Imported cURL request".into();
                    }
                    None => self.status_msg = "Open a collection first".into(),
                }
            }
            Err(e) => self.status_msg = e,
        }
    }

    pub(crate) fn run_all(&mut self) {
        if self.running_all {
            return;
        }
        let Some(col) = self.collection.clone() else {
            self.status_msg = "Open a collection first".into();
            return;
        };
        if self.entries.is_empty() {
            self.status_msg = "No requests to run".into();
            return;
        }
        let targets: Vec<PathBuf> = self.entries.iter().map(|e| e.path.clone()).collect();
        let mut vars = self.env_map();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut results = Vec::new();
            for p in targets {
                let rel = p
                    .strip_prefix(&col)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                let stem = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("request")
                    .to_string();
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                match serde_json::from_str::<RequestFile>(&text) {
                    Ok(req) => {
                        let name = if req.name.trim().is_empty() {
                            stem.clone()
                        } else {
                            req.name.clone()
                        };
                        match execute(&req, &mut vars) {
                            Ok(out) => {
                                let passed = out.tests.iter().filter(|t| t.pass).count();
                                let failed = out.tests.len() - passed;
                                results.push(RunResult {
                                    name,
                                    rel,
                                    status: out.resp.status,
                                    ms: out.resp.ms,
                                    passed,
                                    failed,
                                    error: String::new(),
                                });
                            }
                            Err(e) => results.push(RunResult {
                                name,
                                rel,
                                status: 0,
                                ms: 0,
                                passed: 0,
                                failed: 0,
                                error: e,
                            }),
                        }
                    }
                    Err(e) => results.push(RunResult {
                        name: stem,
                        rel,
                        status: 0,
                        ms: 0,
                        passed: 0,
                        failed: 0,
                        error: format!("Parse error: {e}"),
                    }),
                }
            }
            let _ = tx.send(results);
        });
        self.run_rx = Some(rx);
        self.running_all = true;
        self.run_results.clear();
        self.status_msg = "Running all requests…".into();
    }

    pub(crate) fn poll_run_results(&mut self) {
        let Some(rx) = self.run_rx.take() else { return };
        match rx.try_recv() {
            Ok(results) => {
                let ok = results.iter().filter(|r| r.error.is_empty() && r.failed == 0).count();
                let tf: usize = results.iter().map(|r| r.failed).sum();
                self.status_msg = format!(
                    "Run all: {ok}/{} requests OK, {tf} test(s) failed",
                    results.len()
                );
                self.run_results = results;
                self.running_all = false;
                self.show_run_results = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.run_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.running_all = false;
                self.status_msg = "Run-all thread ended unexpectedly".into();
            }
        }
    }

    pub(crate) fn introspect(&mut self) {
        let mut req = self.req.clone();
        req.body_kind = "raw".into();
        req.body = INTRO_QUERY.into();
        req.graphql_query.clear();
        req.graphql_variables.clear();
        req.tests.clear();
        req.extractors.clear();
        let app = App::bare(req, self.env_map());
        let wire = match app.build_wire() {
            Ok(w) => w,
            Err(e) => {
                self.status_msg = e;
                return;
            }
        };
        let Wire { method, url, headers, body_kind, body, form, files, proxy, identity } = wire;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(do_send(&method, &url, headers, &body_kind, &body, form, files, &proxy, identity));
        });
        self.intro_rx = Some(rx);
        self.status_msg = "Loading GraphQL schema…".into();
    }

    pub(crate) fn poll_intro(&mut self) {
        let Some(rx) = self.intro_rx.take() else { return };
        match rx.try_recv() {
            Ok(Ok(resp)) => {
                self.schema_fields = schema_field_names(&resp.body);
                let n = self.schema_fields.len();
                self.response = Some(resp);
                self.refresh_response_display();
                self.resp_tab = RespTab::Body;
                self.status_msg = format!("Schema loaded ({n} type fields) — click a field below the query to insert it");
            }
            Ok(Err(e)) => self.status_msg = format!("Introspection failed: {e}"),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.intro_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.status_msg = "Introspection thread ended unexpectedly".into();
            }
        }
    }

    pub(crate) fn cycle_env(&mut self) {
        if self.envs.is_empty() {
            self.status_msg = "No environments in this collection".into();
            return;
        }
        let names: Vec<Option<String>> = std::iter::once(None)
            .chain(self.envs.iter().map(|e| Some(e.clone())))
            .collect();
        let cur = if self.active_env.is_empty() {
            None
        } else {
            Some(self.active_env.clone())
        };
        let pos = names.iter().position(|n| n == &cur).unwrap_or(0);
        let next = names[(pos + 1) % names.len()].clone();
        self.active_env = next.unwrap_or_default();
        self.load_env();
        self.status_msg = if self.active_env.is_empty() {
            "Environment: none".into()
        } else {
            format!("Environment: {}", self.active_env)
        };
    }

    pub(crate) fn handle_import_file(&mut self, path: PathBuf) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        match ext.as_str() {
            "yaml" | "yml" => {
                self.import_openapi(path);
                self.import_curl_open = false;
            }
            "json" => {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                self.import_curl_open = false;
                if text.contains("\"openapi\"") || text.contains("\"swagger\"") {
                    self.import_openapi(path);
                } else {
                    self.import_postman(path);
                }
            }
            _ => match std::fs::read_to_string(&path) {
                Ok(t) => {
                    self.import_curl_text = t;
                    self.status_msg = "File loaded — review the cURL below, then Import".into();
                }
                Err(e) => self.status_msg = format!("Could not read file: {e}"),
            },
        }
    }

    pub(crate) fn fetch_spec_url(&mut self, url: String) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r: Result<String, String> = (|| {
                let resp = reqwest::blocking::get(&url).map_err(|e| e.to_string())?;
                resp.text().map_err(|e| e.to_string())
            })();
            let _ = tx.send(r);
        });
        self.import_fetch_rx = Some(rx);
        self.status_msg = "Downloading spec…".into();
    }

    pub(crate) fn poll_import_fetch(&mut self) {
        let Some(rx) = self.import_fetch_rx.take() else { return };
        match rx.try_recv() {
            Ok(Ok(content)) => {
                if let Ok(req) = parse_curl(&content) {
                    match self.write_imported(&req, "") {
                        Some(d) => {
                            self.scan();
                            self.import_curl_open = false;
                            self.load_request(d);
                            self.status_msg = "Imported cURL request".into();
                        }
                        None => self.status_msg = "Open a collection first".into(),
                    }
                } else if let Ok((list, envmap)) = openapi_to_reqs(&content) {
                    if let Some(map) = envmap {
                        if let Some(col) = self.collection.clone() {
                            let env_dir = col.join("environments");
                            let _ = std::fs::create_dir_all(&env_dir);
                            let dest = env_dir.join("openapi.json");
                            if !dest.exists() {
                                if let Ok(s) = serde_json::to_string_pretty(&map) {
                                    let _ = std::fs::write(&dest, format!("{s}\n"));
                                }
                            }
                        }
                    }
                    let mut n = 0;
                    for (folder, req) in &list {
                        if self.write_imported(req, folder).is_some() {
                            n += 1;
                        }
                    }
                    self.scan();
                    self.scan_envs();
                    self.import_curl_open = false;
                    self.status_msg = format!("Imported {n} request(s) from spec URL");
                } else if let Ok(list) = import_postman_collection(&content) {
                    let mut n = 0;
                    for (folder, req) in &list {
                        if self.write_imported(req, folder).is_some() {
                            n += 1;
                        }
                    }
                    self.scan();
                    self.import_curl_open = false;
                    self.status_msg = format!("Imported {n} request(s) from Postman collection");
                } else {
                    self.status_msg =
                        "Downloaded content is not a cURL command, OpenAPI spec, or Postman collection"
                            .into();
                }
            }
            Ok(Err(e)) => self.status_msg = format!("Download failed: {e}"),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.import_fetch_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.status_msg = "Download thread ended unexpectedly".into();
            }
        }
    }

    pub(crate) fn export_postman(&mut self) {
        let Some(col) = self.collection.clone() else { return };
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export Postman collection")
            .set_file_name("brutus-postman-collection.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        let text = build_postman_collection(&col, &self.entries);
        match std::fs::write(&path, format!("{text}\n")) {
            Ok(()) => self.status_msg = format!("Exported Postman collection to {}", path.display()),
            Err(e) => self.status_msg = format!("Export failed: {e}"),
        }
    }
}

