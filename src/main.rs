// Brutus: a small, fast, native API client.
// Storage: one plain JSON file per request inside a collection folder
// (plus `environments/*.json`), so collections diff cleanly in Git.

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const METHODS: [&str; 6] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"];
const TEST_KINDS: [(&str, &str); 5] = [
    ("status", "Status is"),
    ("body_contains", "Body contains"),
    ("body_not_contains", "Body does not contain"),
    ("header", "Header equals"),
    ("json_path", "JSON path equals"),
];

#[derive(Clone, Default, Serialize, Deserialize)]
struct Kv {
    key: String,
    value: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Test {
    /// status | body_contains | body_not_contains | header | json_path
    kind: String,
    /// header name or dotted JSON path, depending on kind
    target: String,
    value: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct RequestFile {
    name: String,
    method: String,
    url: String,
    #[serde(default)]
    headers: Vec<Kv>,
    /// none | raw | form
    #[serde(default)]
    body_kind: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    form: Vec<Kv>,
    #[serde(default)]
    tests: Vec<Test>,
    #[serde(default)]
    params: Vec<Kv>,
    /// none | bearer | basic | api_key
    #[serde(default)]
    auth_kind: String,
    #[serde(default)]
    auth_token: String,
    #[serde(default)]
    auth_user: String,
    #[serde(default)]
    auth_pass: String,
    #[serde(default)]
    auth_header: String,
    #[serde(default)]
    graphql_query: String,
    #[serde(default)]
    graphql_variables: String,
}

#[derive(Clone)]
struct ResponseData {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    ms: u128,
}

#[derive(Clone)]
struct TestResult {
    label: String,
    pass: bool,
    actual: String,
}

struct Entry {
    path: PathBuf,
    rel: String,
    method: String,
    name: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Params,
    Body,
    Headers,
    Tests,
}

#[derive(Serialize, Deserialize, Default)]
struct Config {
    collection: String,
}

struct App {
    collection: Option<PathBuf>,
    entries: Vec<Entry>,
    search: String,
    selected: Option<PathBuf>,
    req: RequestFile,
    saved_snapshot: String,
    tab: Tab,
    envs: Vec<String>,
    active_env: String,
    env_vars: Vec<Kv>,
    env_new_name: String,
    show_env_edit: bool,
    response: Option<ResponseData>,
    response_display: String,
    pretty: bool,
    test_results: Vec<TestResult>,
    sending: bool,
    rx: Option<Receiver<Result<ResponseData, String>>>,
    status_msg: String,
    git_branch: String,
    git_dirty: usize,
    git_ok: bool,
    commit_msg: String,
}

fn snapshot(req: &RequestFile) -> String {
    serde_json::to_string(req).unwrap_or_default()
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "untitled".to_string()
    } else {
        out
    }
}

fn substitute(s: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = s.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

fn json_lookup<'a>(v: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut cur = v;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        cur = match cur {
            serde_json::Value::Object(m) => m.get(part)?,
            serde_json::Value::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn value_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn test_label(t: &Test) -> String {
    let kind = TEST_KINDS
        .iter()
        .find(|(k, _)| *k == t.kind)
        .map(|(_, l)| *l)
        .unwrap_or("Test");
    if t.target.is_empty() {
        format!("{kind} {:?}", t.value)
    } else {
        format!("{kind} {} = {:?}", t.target, t.value)
    }
}

fn eval_tests(tests: &[Test], resp: &ResponseData) -> Vec<TestResult> {
    let parsed: Option<serde_json::Value> = serde_json::from_str(&resp.body).ok();
    tests
        .iter()
        .map(|t| {
            let (pass, actual) = match t.kind.as_str() {
                "status" => {
                    let a = resp.status.to_string();
                    (a == t.value.trim(), a)
                }
                "body_contains" => {
                    let f = resp.body.contains(&t.value);
                    (f, if f { "found".into() } else { "not found".into() })
                }
                "body_not_contains" => {
                    let f = !resp.body.contains(&t.value);
                    (f, if f { "absent (ok)".into() } else { "found (bad)".into() })
                }
                "header" => {
                    let a = resp
                        .headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&t.target))
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    (a.trim() == t.value.trim(), a)
                }
                "json_path" => {
                    let a = parsed
                        .as_ref()
                        .and_then(|p| json_lookup(p, &t.target))
                        .map(value_to_string)
                        .unwrap_or_default();
                    (a.trim() == t.value.trim(), a)
                }
                _ => (false, String::new()),
            };
            TestResult {
                label: test_label(t),
                pass,
                actual,
            }
        })
        .collect()
}

/// A fully substituted request, ready to send or export as cURL.
struct Wire {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body_kind: String,
    body: String,
    form: Vec<(String, String)>,
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn append_params(url: &str, params: &[(String, String)]) -> String {
    if params.is_empty() {
        return url.to_string();
    }
    let (base, frag) = match url.find('#') {
        Some(i) => (&url[..i], Some(&url[i..])),
        None => (url, None),
    };
    let sep = if base.contains('?') {
        if base.ends_with('?') || base.ends_with('&') { "" } else { "&" }
    } else {
        "?"
    };
    let qs = params
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{base}{sep}{qs}{}", frag.unwrap_or(""))
}

fn b64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk.len();
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        out.push(T[(b[0] >> 2) as usize] as char);
        out.push(T[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if n > 1 { T[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char } else { '=' });
        out.push(if n > 2 { T[(b[2] & 63) as usize] as char } else { '=' });
    }
    out
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn to_curl(w: &Wire) -> String {
    let mut parts = vec!["curl".to_string(), format!("-X {}", w.method), shell_quote(&w.url)];
    for (k, v) in &w.headers {
        parts.push("-H".into());
        parts.push(shell_quote(&format!("{k}: {v}")));
    }
    match w.body_kind.as_str() {
        "raw" if !w.body.is_empty() => {
            parts.push("--data-raw".into());
            parts.push(shell_quote(&w.body));
        }
        "form" => {
            for (k, v) in &w.form {
                parts.push("--data-urlencode".into());
                parts.push(shell_quote(&format!("{k}={v}")));
            }
        }
        _ => {}
    }
    parts.join(" \\\n  ")
}

// ---------- HTTP ----------

fn do_send(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
    body_kind: &str,
    body: &str,
    form: Vec<(String, String)>,
) -> Result<ResponseData, String> {
    use reqwest::blocking::Client;
    use reqwest::header::{HeaderName, HeaderValue};

    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let m: reqwest::Method = method
        .parse()
        .map_err(|_| format!("Unknown HTTP method: {method}"))?;
    let mut rb = client.request(m, url);
    for (k, v) in &headers {
        // Skip malformed rows instead of panicking inside reqwest.
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            rb = rb.header(name, value);
        }
    }
    rb = match body_kind {
        "raw" => rb.body(body.to_string()),
        "form" => rb.form(&form),
        _ => rb,
    };
    let start = Instant::now();
    let resp = rb.send().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let hdrs: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let body = resp.text().unwrap_or_default();
    Ok(ResponseData {
        status,
        headers: hdrs,
        body,
        ms: start.elapsed().as_millis(),
    })
}

// ---------- files / git ----------

fn collect_json(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !matches!(name, ".git" | "environments" | "target" | "node_modules") {
                collect_json(&p, out);
            }
        } else if p.extension().and_then(|x| x.to_str()) == Some("json") {
            out.push(p);
        }
    }
}

fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if o.status.success() {
        Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        None
    }
}

fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("brutus-config.json");
        }
    }
    PathBuf::from("brutus-config.json")
}

fn load_config() -> Option<PathBuf> {
    let s = std::fs::read_to_string(config_path()).ok()?;
    let c: Config = serde_json::from_str(&s).ok()?;
    let p = PathBuf::from(c.collection);
    p.is_dir().then_some(p)
}

fn save_config(collection: &Path) {
    let c = Config {
        collection: collection.to_string_lossy().to_string(),
    };
    if let Ok(s) = serde_json::to_string(&c) {
        let _ = std::fs::write(config_path(), s);
    }
}

// ---------- Postman export ----------

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

fn postman_test_lines(t: &Test) -> String {
    match t.kind.as_str() {
        "status" => format!(
            "pm.test('status is {}', function () {{ pm.response.to.have.status({}); }});",
            t.value, t.value
        ),
        "body_contains" => format!(
            "pm.test('body contains', function () {{ pm.expect(pm.response.text()).to.include({}); }});",
            js_str(&t.value)
        ),
        "body_not_contains" => format!(
            "pm.test('body does not contain', function () {{ pm.expect(pm.response.text()).to.not.include({}); }});",
            js_str(&t.value)
        ),
        "header" => format!(
            "var h = pm.response.headers.get({}); pm.test('header {}', function () {{ pm.expect(h).to.eql({}); }});",
            js_str(&t.target),
            t.target,
            js_str(&t.value)
        ),
        "json_path" => {
            let expr = t
                .target
                .split('.')
                .filter(|p| !p.is_empty())
                .map(|p| {
                    if p.chars().all(|c| c.is_ascii_digit()) {
                        format!("[{p}]")
                    } else {
                        format!(".{p}")
                    }
                })
                .collect::<String>();
            format!(
                "pm.test('json {}', function () {{ pm.expect(pm.response.json(){}).to.eql({}); }});",
                t.target,
                expr,
                js_str(&t.value)
            )
        }
        _ => String::new(),
    }
}

fn build_postman_collection(collection: &Path, entries: &[Entry]) -> String {
    let cname = collection
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Brutus Collection")
        .to_string();
    let mut items = Vec::new();
    for e in entries {
        let Ok(text) = std::fs::read_to_string(&e.path) else { continue };
        let Ok(req) = serde_json::from_str::<RequestFile>(&text) else { continue };
        let name = if req.name.trim().is_empty() { e.name.clone() } else { req.name.clone() };
        let dir = Path::new(&e.rel)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let display = if dir.is_empty() || dir == "." {
            name
        } else {
            format!("{dir} / {name}")
        };
        let header: Vec<_> = req
            .headers
            .iter()
            .filter(|h| !h.key.is_empty())
            .map(|h| serde_json::json!({"key": h.key, "value": h.value}))
            .collect();
        let body = match req.body_kind.as_str() {
            "form" => serde_json::json!({
                "mode": "urlencoded",
                "urlencoded": req.form.iter().filter(|f| !f.key.is_empty())
                    .map(|f| serde_json::json!({"key": f.key, "value": f.value})).collect::<Vec<_>>()
            }),
            "graphql" => serde_json::json!({
                "mode": "graphql",
                "graphql": {"query": req.graphql_query, "variables": req.graphql_variables}
            }),
            "raw" => serde_json::json!({"mode": "raw", "raw": req.body}),
            _ => serde_json::json!({"mode": "raw", "raw": ""}),
        };
        let param_pairs: Vec<(String, String)> = req
            .params
            .iter()
            .filter(|p| !p.key.is_empty())
            .map(|p| (p.key.clone(), p.value.clone()))
            .collect();
        let full_url = append_params(&req.url, &param_pairs);
        let mut item = serde_json::json!({
            "name": display,
            "request": {
                "method": if req.method.is_empty() { "GET" } else { &req.method },
                "header": header,
                "body": body,
                "url": {"raw": full_url}
            }
        });
        if !req.auth_kind.is_empty() && req.auth_kind != "none" {
            item["request"]["auth"] = match req.auth_kind.as_str() {
                "bearer" => serde_json::json!({
                    "type": "bearer",
                    "bearer": [{"key": "token", "value": req.auth_token}]
                }),
                "basic" => serde_json::json!({
                    "type": "basic",
                    "basic": [
                        {"key": "username", "value": req.auth_user},
                        {"key": "password", "value": req.auth_pass}
                    ]
                }),
                "api_key" => serde_json::json!({
                    "type": "apikey",
                    "apikey": [
                        {"key": "key", "value": if req.auth_header.trim().is_empty() { "X-API-Key" } else { req.auth_header.trim() }},
                        {"key": "value", "value": req.auth_token},
                        {"key": "in", "value": "header"}
                    ]
                }),
                _ => serde_json::json!({"type": "noauth"}),
            };
        }
        let lines: Vec<String> = req.tests.iter().map(postman_test_lines).filter(|l| !l.is_empty()).collect();
        if !lines.is_empty() {
            item["event"] = serde_json::json!([{
                "listen": "test",
                "script": {"type": "text/javascript", "exec": lines}
            }]);
        }
        items.push(item);
    }
    let col = serde_json::json!({
        "info": {
            "name": cname,
            "_postman_id": "00000000-0000-0000-0000-000000000001",
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
        },
        "item": items
    });
    serde_json::to_string_pretty(&col).unwrap_or_default()
}

// ---------- app logic ----------

impl App {
    fn new() -> Self {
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
        };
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

    fn is_dirty(&self) -> bool {
        self.selected.is_some() && snapshot(&self.req) != self.saved_snapshot
    }

    fn open_collection(&mut self, p: PathBuf) {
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

    fn scan(&mut self) {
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

    fn scan_envs(&mut self) {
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

    fn load_env(&mut self) {
        self.env_vars.clear();
        if self.active_env.is_empty() {
            return;
        }
        let Some(col) = self.collection.clone() else { return };
        let p = col.join("environments").join(format!("{}.json", self.active_env));
        if let Ok(s) = std::fs::read_to_string(&p) {
            if let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(&s) {
                self.env_vars = map.into_iter().map(|(key, value)| Kv { key, value }).collect();
            }
        }
    }

    fn env_map(&self) -> BTreeMap<String, String> {
        self.env_vars
            .iter()
            .filter(|kv| !kv.key.trim().is_empty())
            .map(|kv| (kv.key.trim().to_string(), kv.value.clone()))
            .collect()
    }

    fn save_env(&mut self) {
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

    fn load_request(&mut self, path: PathBuf) {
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
                    self.status_msg = "Loaded".into();
                }
                Err(e) => self.status_msg = format!("Could not parse {}: {e}", path.display()),
            },
            Err(e) => self.status_msg = format!("Could not read {}: {e}", path.display()),
        }
    }

    fn save_request(&mut self) {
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

    fn new_request(&mut self) {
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

    fn delete_request(&mut self) {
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

    fn refresh_git(&mut self) {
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

    fn commit(&mut self) {
        let Some(col) = self.collection.clone() else { return };
        let ok_add = Command::new("git")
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
        match Command::new("git")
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
    fn init_project_in(&mut self, folder: PathBuf) {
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
            match Command::new("git").arg("-C").arg(&folder).arg("init").output() {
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

    fn build_wire(&self) -> Result<Wire, String> {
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

        let (body_kind, body, form) = match self.req.body_kind.as_str() {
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
            ),
            "raw" => ("raw".to_string(), sub(&self.req.body), Vec::new()),
            _ => ("none".to_string(), String::new(), Vec::new()),
        };

        Ok(Wire {
            method,
            url,
            headers,
            body_kind,
            body,
            form,
        })
    }

    fn send(&mut self) {
        if self.sending {
            return;
        }
        let wire = match self.build_wire() {
            Ok(w) => w,
            Err(e) => {
                self.status_msg = e;
                return;
            }
        };
        let Wire { method, url, headers, body_kind, body, form } = wire;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(do_send(&method, &url, headers, &body_kind, &body, form));
        });
        self.rx = Some(rx);
        self.sending = true;
        self.test_results.clear();
        self.status_msg = "Sending…".into();
    }

    fn poll_response(&mut self) {
        let Some(rx) = self.rx.take() else { return };
        match rx.try_recv() {
            Ok(Ok(resp)) => {
                self.test_results = eval_tests(&self.req.tests, &resp);
                self.response = Some(resp);
                self.refresh_response_display();
                self.sending = false;
                self.status_msg = "Done".into();
            }
            Ok(Err(e)) => {
                let resp = ResponseData {
                    status: 0,
                    headers: Vec::new(),
                    body: e.clone(),
                    ms: 0,
                };
                self.test_results = eval_tests(&self.req.tests, &resp);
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

    fn refresh_response_display(&mut self) {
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

    fn export_postman(&mut self) {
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

fn method_color(m: &str) -> egui::Color32 {
    match m {
        "GET" => egui::Color32::from_rgb(90, 200, 120),
        "POST" => egui::Color32::from_rgb(90, 160, 255),
        "PUT" | "PATCH" => egui::Color32::from_rgb(240, 190, 80),
        "DELETE" => egui::Color32::from_rgb(240, 100, 100),
        _ => egui::Color32::GRAY,
    }
}

fn kv_editor(ui: &mut egui::Ui, rows: &mut Vec<Kv>, kh: &str, vh: &str) {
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

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_response();
        if self.sending {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
        if ui.ctx().input(|i| i.modifiers.command && i.key_pressed(egui::Key::S)) {
            self.save_request();
        }

        egui::Panel::top("topbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Brutus").strong().size(18.0));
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
                match &self.collection {
                    Some(c) => {
                        ui.label(c.display().to_string());
                        if ui.button("Export to Postman…").clicked() {
                            self.export_postman();
                        }
                    }
                    None => {
                        ui.label("no collection open");
                    }
                }
            });
        });

        let mut clicked: Option<PathBuf> = None;
        let mut env_change: Option<String> = None;
        egui::Panel::left("sidebar").default_size(300.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("New request").clicked() {
                    self.new_request();
                }
                if ui.button("↻ Refresh").clicked() {
                    self.scan();
                    self.scan_envs();
                    self.refresh_git();
                }
            });
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search requests…")
                    .desired_width(f32::INFINITY),
            );
            ui.separator();
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                let q = self.search.trim().to_lowercase();
                for e in &self.entries {
                    if !q.is_empty()
                        && !e.rel.to_lowercase().contains(&q)
                        && !e.name.to_lowercase().contains(&q)
                    {
                        continue;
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
                    if e.rel.contains('/') {
                        ui.label(egui::RichText::new(&e.rel).weak());
                    }
                }
                if self.entries.is_empty() {
                    ui.label("No requests yet. Open a collection, then press “New request”.");
                }
            });

            ui.separator();
            ui.label(
                egui::RichText::new("Environment")
                    .strong()
                    .size(13.0)
                    .color(egui::Color32::from_rgb(158, 158, 168)),
            );
            let env_label = if self.active_env.is_empty() {
                "None".to_string()
            } else {
                self.active_env.clone()
            };
            egui::ComboBox::from_id_salt("envcombo")
                .selected_text(env_label)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(self.active_env.is_empty(), "None").clicked() {
                        env_change = Some(String::new());
                    }
                    for name in &self.envs {
                        if ui
                            .selectable_label(&self.active_env == name, name.as_str())
                            .clicked()
                        {
                            env_change = Some(name.clone());
                        }
                    }
                });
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

            ui.separator();
            ui.label(
                egui::RichText::new("Git")
                    .strong()
                    .size(13.0)
                    .color(egui::Color32::from_rgb(158, 158, 168)),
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

        egui::Panel::bottom("statusbar").show(ui, |ui| {
            if !self.status_msg.is_empty() {
                ui.label(&self.status_msg);
            }
        });

        egui::CentralPanel::default().show(ui, |ui| {
            if self.selected.is_none() {
                ui.add_space(28.0);
                ui.label(egui::RichText::new("Welcome to Brutus").strong().size(24.0));
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("A fast, native API client — no Electron.")
                        .color(egui::Color32::from_rgb(158, 158, 168)),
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
                egui::ComboBox::from_id_salt("method")
                    .selected_text(mlabel)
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
                    egui::RichText::new("▶ Send")
                        .strong()
                        .color(egui::Color32::WHITE),
                )
                .fill(egui::Color32::from_rgb(10, 108, 255));
                if ui.add_enabled(!self.sending, send_button).clicked() {
                    do_send = true;
                }
                if ui.button("Save").clicked() {
                    do_save = true;
                }
                if ui.button("Copy cURL").clicked() {
                    do_curl = true;
                }
                if ui.button("Delete").clicked() {
                    do_delete = true;
                }
                if self.is_dirty() {
                    ui.label(egui::RichText::new("● unsaved").color(egui::Color32::from_rgb(240, 190, 80)));
                }
            });

            ui.horizontal(|ui| {
                let pl = format!("Params ({})", self.req.params.iter().filter(|p| !p.key.is_empty()).count());
                if ui.selectable_label(self.tab == Tab::Params, pl).clicked() {
                    self.tab = Tab::Params;
                }
                if ui.selectable_label(self.tab == Tab::Body, "Body").clicked() {
                    self.tab = Tab::Body;
                }
                let hl = format!("Headers ({})", self.req.headers.iter().filter(|h| !h.key.is_empty()).count());
                if ui.selectable_label(self.tab == Tab::Headers, hl).clicked() {
                    self.tab = Tab::Headers;
                }
                let tl = format!("Tests ({})", self.req.tests.len());
                if ui.selectable_label(self.tab == Tab::Tests, tl).clicked() {
                    self.tab = Tab::Tests;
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
                                ui.selectable_value(&mut self.req.body_kind, "graphql".to_string(), "GraphQL");
                            });
                        if self.req.body_kind == "raw" && ui.button("Format JSON").clicked() {
                            do_format = true;
                        }
                    });
                    match self.req.body_kind.as_str() {
                        "raw" => {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.req.body)
                                    .font(egui::FontId::monospace(13.0))
                                    .hint_text("Request body…")
                                    .desired_rows(11)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.label("Tip: add a Content-Type header in the Headers tab.");
                        }
                        "form" => {
                            kv_editor(ui, &mut self.req.form, "field", "value");
                            if ui.button("+ field").clicked() {
                                self.req.form.push(Kv::default());
                            }
                        }
                        "graphql" => {
                            ui.label("Query:");
                            ui.add(
                                egui::TextEdit::multiline(&mut self.req.graphql_query)
                                    .font(egui::FontId::monospace(13.0))
                                    .hint_text("query { … }")
                                    .desired_rows(8)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.label("Variables (JSON):");
                            ui.add(
                                egui::TextEdit::multiline(&mut self.req.graphql_variables)
                                    .font(egui::FontId::monospace(13.0))
                                    .hint_text("{ \"id\": \"1\" }")
                                    .desired_rows(4)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.label("Sent as {\"query\": …, \"variables\": …} with Content-Type: application/json.");
                        }
                        _ => {
                            ui.label("No body will be sent.");
                        }
                    }
                }
                Tab::Headers => {
                    ui.label(
                        egui::RichText::new("Auth")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(158, 158, 168)),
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
                    ui.separator();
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
                        ui.label("Last run:");
                        for r in &self.test_results {
                            ui.horizontal(|ui| {
                                if r.pass {
                                    ui.label(egui::RichText::new("PASS").color(egui::Color32::from_rgb(90, 200, 120)).strong());
                                } else {
                                    ui.label(egui::RichText::new("FAIL").color(egui::Color32::from_rgb(240, 100, 100)).strong());
                                }
                                ui.label(&r.label);
                                ui.label(egui::RichText::new(&r.actual).weak());
                            });
                        }
                    }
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
            if do_curl {
                match self.build_wire() {
                    Ok(w) => {
                        ui.ctx().copy_text(to_curl(&w));
                        self.status_msg = "cURL copied to clipboard".into();
                    }
                    Err(e) => self.status_msg = e,
                }
            }

            if self.sending {
                ui.label("Sending…");
            }
            let resp_opt = self.response.clone();
            if let Some(resp) = &resp_opt {
                ui.separator();
                let color = if resp.status == 0 {
                    egui::Color32::from_rgb(240, 100, 100)
                } else if resp.status < 300 {
                    egui::Color32::from_rgb(90, 200, 120)
                } else if resp.status < 400 {
                    egui::Color32::from_rgb(90, 160, 255)
                } else {
                    egui::Color32::from_rgb(240, 170, 80)
                };
                let mut pretty_changed = false;
                let mut copy_body = false;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("HTTP {}", resp.status))
                            .color(color)
                            .strong(),
                    );
                    ui.label(format!("{} ms", resp.ms));
                    ui.label(format!("{} bytes", resp.body.len()));
                    if ui.checkbox(&mut self.pretty, "Pretty JSON").changed() {
                        pretty_changed = true;
                    }
                    if ui.button("Copy body").clicked() {
                        copy_body = true;
                    }
                });
                if pretty_changed {
                    self.refresh_response_display();
                }
                if copy_body {
                    ui.ctx().copy_text(self.response_display.clone());
                }
                egui::CollapsingHeader::new("Response headers").show(ui, |ui| {
                    for (k, v) in &resp.headers {
                        ui.label(egui::RichText::new(format!("{k}: {v}")).monospace());
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut self.response_display)
                        .font(egui::FontId::monospace(12.0))
                        .desired_rows(12)
                        .desired_width(f32::INFINITY)
                        .interactive(false),
                );
            }
        });
    }
}

/// Restrained dark theme: near-black surfaces, one system-blue accent,
/// soft corners, roomy spacing. No glass, no gradients, no noise.
fn apply_theme(cc: &eframe::CreationContext<'_>) {
    let ctx = &cc.egui_ctx;
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.indent = 14.0;

        let v = &mut s.visuals;
        v.panel_fill = egui::Color32::from_rgb(16, 16, 18);
        v.window_fill = egui::Color32::from_rgb(24, 24, 27);
        v.extreme_bg_color = egui::Color32::from_rgb(22, 22, 25);
        v.text_edit_bg_color = Some(egui::Color32::from_rgb(22, 22, 25));
        v.faint_bg_color = egui::Color32::from_rgb(28, 28, 31);
        v.weak_text_color = Some(egui::Color32::from_rgb(158, 158, 168));
        v.hyperlink_color = egui::Color32::from_rgb(80, 160, 255);
        v.window_corner_radius = egui::CornerRadius::same(10);
        v.menu_corner_radius = egui::CornerRadius::same(10);

        let grey = |n: u8| egui::Color32::from_gray(n);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::same(7);
            w.fg_stroke = egui::Stroke::new(1.0, grey(232));
        }
        v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(36, 36, 41);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(36, 36, 41);
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(52, 52, 58));
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(46, 46, 53);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(46, 46, 53);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(64, 64, 72));
        v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(56, 56, 64);
        v.widgets.active.bg_fill = egui::Color32::from_rgb(56, 56, 64);
        v.widgets.open.weak_bg_fill = egui::Color32::from_rgb(46, 46, 53);
        v.widgets.open.bg_fill = egui::Color32::from_rgb(46, 46, 53);
        v.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0, egui::Color32::from_rgb(44, 44, 49));
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, grey(232));

        v.selection.bg_fill = egui::Color32::from_rgba_premultiplied(10, 108, 255, 200);
        v.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgba_premultiplied(255, 255, 255, 220));
    });
}

fn main() -> eframe::Result {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Brutus",
        native_options,
        Box::new(|cc| {
            apply_theme(cc);
            Ok(Box::new(App::new()))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_variables() {
        let mut m = BTreeMap::new();
        m.insert("baseUrl".into(), "https://x.test".into());
        assert_eq!(substitute("{{baseUrl}}/users", &m), "https://x.test/users");
    }

    #[test]
    fn slugs_names() {
        assert_eq!(slugify("Get User 42!"), "get-user-42");
        assert_eq!(slugify(""), "untitled");
    }

    #[test]
    fn evaluates_tests() {
        let resp = ResponseData {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: r#"{"user":{"id":7}}"#.into(),
            ms: 1,
        };
        let tests = vec![
            Test { kind: "status".into(), target: "".into(), value: "200".into() },
            Test { kind: "json_path".into(), target: "user.id".into(), value: "7".into() },
            Test { kind: "body_contains".into(), target: "".into(), value: "nope".into() },
        ];
        let r = eval_tests(&tests, &resp);
        assert!(r[0].pass && r[1].pass && !r[2].pass);
    }

    #[test]
    fn appends_and_encodes_params() {
        assert_eq!(
            append_params("https://x.test/a?z=1#frag", &[("q".into(), "a b".into())]),
            "https://x.test/a?z=1&q=a%20b#frag"
        );
        assert_eq!(
            append_params("https://x.test/a", &[("q".into(), "1".into())]),
            "https://x.test/a?q=1"
        );
    }

    #[test]
    fn encodes_basic_auth() {
        assert_eq!(b64_encode(b"user:pass"), "dXNlcjpwYXNz");
    }

    #[test]
    fn builds_curl() {
        let w = Wire {
            method: "POST".into(),
            url: "https://x.test/a".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body_kind: "raw".into(),
            body: "{\"a\":1}".into(),
            form: Vec::new(),
        };
        let c = to_curl(&w);
        assert!(c.contains("-X POST"));
        assert!(c.contains("--data-raw"));
        assert!(c.contains("'{\"a\":1}'"));
    }
}
