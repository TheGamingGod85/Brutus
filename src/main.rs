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

const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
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
    /// multipart only: treat value as a file path
    #[serde(default)]
    file: bool,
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
    #[serde(default)]
    extractors: Vec<Extractor>,
    #[serde(default)]
    proxy: String,
    #[serde(default)]
    client_cert: String,
    #[serde(default)]
    golden: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Extractor {
    /// json_path | header
    kind: String,
    source: String,
    var: String,
    #[serde(default)]
    save: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct HistoryEntry {
    ts: i64,
    name: String,
    method: String,
    url: String,
    status: u16,
    ms: u128,
    path: String,
}

#[derive(Clone)]
struct RunResult {
    name: String,
    rel: String,
    status: u16,
    ms: u128,
    passed: usize,
    failed: usize,
    error: String,
}

struct ExecOutcome {
    resp: ResponseData,
    tests: Vec<TestResult>,
    /// (variable, value, save_to_env_file)
    extracted: Vec<(String, String, bool)>,
}

#[derive(Clone)]
struct ResponseData {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    bytes: Vec<u8>,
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
    Auth,
    Headers,
    Body,
    Tests,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum RespTab {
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
    rx: Option<Receiver<Result<ExecOutcome, String>>>,
    status_msg: String,
    git_branch: String,
    git_dirty: usize,
    git_ok: bool,
    commit_msg: String,
    history: Vec<HistoryEntry>,
    resp_search: String,
    schema_fields: Vec<String>,
    golden_diff: Vec<(char, String)>,
    golden_match: Option<bool>,
    show_quick: bool,
    quick_text: String,
    import_curl_open: bool,
    import_curl_text: String,
    run_results: Vec<RunResult>,
    run_rx: Option<Receiver<Vec<RunResult>>>,
    running_all: bool,
    show_run_results: bool,
    intro_rx: Option<Receiver<Result<ResponseData, String>>>,
    resp_tab: RespTab,
    avatar: String,
    logo_tex: Option<egui::TextureHandle>,
    quick_index: usize,
    import_fetch_rx: Option<Receiver<Result<String, String>>>,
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

fn rand_u64() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0);
    let mut x = SEED.load(Ordering::Relaxed);
    if x == 0 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15);
        x = now ^ ((std::process::id() as u64) << 32) ^ 0x2545F4914F6CDD1D;
    }
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    SEED.store(x, Ordering::Relaxed);
    x.wrapping_mul(0x2545F4914F6CDD1D)
}

fn iso_now(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn dynamic_value(name: &str) -> Option<String> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let pick = |list: &[&str]| list[(rand_u64() % list.len() as u64) as usize].to_string();
    Some(match name {
        "$timestamp" => secs.to_string(),
        "$timestampMs" => format!("{secs}000"),
        "$isoTimestamp" => iso_now(secs),
        "$guid" | "$randomUUID" => {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&rand_u64().to_be_bytes());
            b[8..].copy_from_slice(&rand_u64().to_be_bytes());
            b[6] = (b[6] & 0x0f) | 0x40;
            b[8] = (b[8] & 0x3f) | 0x80;
            let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
            let hex = h.concat();
            format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            )
        }
        "$randomInt" => (rand_u64() % 1001).to_string(),
        "$randomEmail" => format!("user{}@example.com", rand_u64() % 100000),
        "$randomString" | "$randomAlphaNumeric" => {
            const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
            (0..12)
                .map(|_| CHARS[(rand_u64() % CHARS.len() as u64) as usize] as char)
                .collect()
        }
        "$randomBoolean" => pick(&["true", "false"]),
        "$randomFirstName" => pick(&["Alex", "Sam", "Jordan", "Priya", "Maria", "Kenji", "Fatima", "Lukas"]),
        "$randomLastName" => pick(&["Smith", "Sharma", "Garcia", "Tanaka", "Müller", "Ali", "Novak", "Brown"]),
        _ => return None,
    })
}

fn apply_dynamic(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("{{$") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        match after.find("}}") {
            Some(end) => {
                let dyn_name = format!("${}", &after[..end]);
                match dynamic_value(&dyn_name) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[start..start + 3 + end + 2]),
                }
                rest = &after[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

fn substitute(s: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = s.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    apply_dynamic(&out)
}

fn line_diff(expected: &str, actual: &str) -> Vec<(char, String)> {
    let a: Vec<&str> = expected.lines().collect();
    let b: Vec<&str> = actual.lines().collect();
    if a.len() > 1500 || b.len() > 1500 {
        let mut out: Vec<(char, String)> = a.iter().map(|l| ('-', l.to_string())).collect();
        out.extend(b.iter().map(|l| ('+', l.to_string())));
        return out;
    }
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((' ', a[i].to_string()));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push(('-', a[i].to_string()));
            i += 1;
        } else {
            out.push(('+', b[j].to_string()));
            j += 1;
        }
    }
    while i < a.len() {
        out.push(('-', a[i].to_string()));
        i += 1;
    }
    while j < b.len() {
        out.push(('+', b[j].to_string()));
        j += 1;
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
    files: Vec<(String, String)>,
    proxy: String,
    identity: Option<Vec<u8>>,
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
        "multipart" => {
            for (k, v) in &w.form {
                parts.push("-F".into());
                parts.push(shell_quote(&format!("{k}={v}")));
            }
            for (k, p) in &w.files {
                parts.push("-F".into());
                parts.push(shell_quote(&format!("{k}=@{p}")));
            }
        }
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

fn pem_identity(pem: &[u8]) -> Result<reqwest::Identity, String> {
    let text = String::from_utf8_lossy(pem).into_owned();
    let mut cert: Option<String> = None;
    let mut key: Option<String> = None;
    for chunk in text.split("-----BEGIN ") {
        let (head, rest) = match chunk.split_once("-----") {
            Some(x) => x,
            None => continue,
        };
        let Some(end) = rest.find("-----END ") else { continue };
        let block = format!("-----BEGIN {head}-----{}-----END {head}-----", &rest[..end]);
        if head.contains("CERTIFICATE") && cert.is_none() {
            cert = Some(block);
        } else if head.contains("PRIVATE KEY") && key.is_none() {
            key = Some(block);
        }
    }
    match (cert, key) {
        (Some(c), Some(k)) => reqwest::Identity::from_pkcs8_pem(c.as_bytes(), k.as_bytes())
            .map_err(|e| format!("Client certificate (PEM): {e}")),
        _ => Err(
            "Client certificate file must be a PEM containing both a CERTIFICATE block and a PRIVATE KEY block (PKCS8)"
                .into(),
        ),
    }
}

fn do_send(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
    body_kind: &str,
    body: &str,
    form: Vec<(String, String)>,
    files: Vec<(String, String)>,
    proxy: &str,
    identity: Option<Vec<u8>>,
) -> Result<ResponseData, String> {
    use reqwest::blocking::Client;
    use reqwest::header::{HeaderName, HeaderValue};

    let mut builder = Client::builder().timeout(Duration::from_secs(30));
    if !proxy.trim().is_empty() {
        builder = builder.proxy(
            reqwest::Proxy::all(proxy.trim()).map_err(|e| format!("Proxy: {e}"))?,
        );
    }
    if let Some(pem) = identity {
        builder = builder.identity(pem_identity(&pem)?);
    }
    let client = builder.build().map_err(|e| e.to_string())?;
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
        "multipart" => {
            let mut f = reqwest::blocking::multipart::Form::new();
            for (k, v) in &form {
                f = f.text(k.clone(), v.clone());
            }
            for (k, p) in &files {
                let bytes = std::fs::read(p)
                    .map_err(|e| format!("Could not read upload file {p}: {e}"))?;
                let fname = Path::new(p)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                f = f.part(
                    k.clone(),
                    reqwest::blocking::multipart::Part::bytes(bytes).file_name(fname),
                );
            }
            rb.multipart(f)
        }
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
    let bytes = resp.bytes().unwrap_or_default();
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(ResponseData {
        status,
        headers: hdrs,
        body,
        bytes: bytes.to_vec(),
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

fn history_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("brutus-history.json");
        }
    }
    PathBuf::from("brutus-history.json")
}

fn load_history() -> Vec<HistoryEntry> {
    std::fs::read_to_string(history_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_history_file(history: &[HistoryEntry]) {
    if let Ok(s) = serde_json::to_string(history) {
        let _ = std::fs::write(history_path(), s);
    }
}

/// Runs one request synchronously, applies extractors into `vars`
/// (so later requests can chain from earlier responses).
fn execute(req: &RequestFile, vars: &mut BTreeMap<String, String>) -> Result<ExecOutcome, String> {
    let app = App::bare(req.clone(), vars.clone());
    let wire = app.build_wire()?;
    let Wire { method, url, headers, body_kind, body, form, files, proxy, identity } = wire;
    let resp = do_send(&method, &url, headers, &body_kind, &body, form, files, &proxy, identity)?;
    let parsed: Option<serde_json::Value> = serde_json::from_str(&resp.body).ok();
    let mut extracted = Vec::new();
    for ex in &req.extractors {
        if ex.var.trim().is_empty() {
            continue;
        }
        let v = match ex.kind.as_str() {
            "header" => resp
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(ex.source.trim()))
                .map(|(_, v)| v.clone())
                .unwrap_or_default(),
            _ => parsed
                .as_ref()
                .and_then(|p| json_lookup(p, ex.source.trim()))
                .map(value_to_string)
                .unwrap_or_default(),
        };
        if !v.is_empty() {
            vars.insert(ex.var.trim().to_string(), v.clone());
            extracted.push((ex.var.trim().to_string(), v, ex.save));
        }
    }
    let tests = eval_tests(&req.tests, &resp);
    Ok(ExecOutcome { resp, tests, extracted })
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
            "multipart" => serde_json::json!({
                "mode": "formdata",
                "formdata": req.form.iter().filter(|f| !f.key.is_empty())
                    .map(|f| if f.file {
                        serde_json::json!({"key": f.key, "src": f.value, "type": "file"})
                    } else {
                        serde_json::json!({"key": f.key, "value": f.value, "type": "text"})
                    }).collect::<Vec<_>>()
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

// ---------- code snippets ----------

fn headers_map_json(w: &Wire) -> String {
    let mut m = serde_json::Map::new();
    for (k, v) in &w.headers {
        m.insert(k.clone(), serde_json::Value::String(v.clone()));
    }
    serde_json::to_string_pretty(&serde_json::Value::Object(m)).unwrap_or_default()
}

fn snippet_body(w: &Wire) -> String {
    match w.body_kind.as_str() {
        "raw" => w.body.clone(),
        "form" | "multipart" => w
            .form
            .iter()
            .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
            .collect::<Vec<_>>()
            .join("&"),
        _ => String::new(),
    }
}

fn snippet_fetch(w: &Wire) -> String {
    let mut s = String::new();
    if w.body_kind == "multipart" {
        s.push_str("const form = new FormData();\n");
        for (k, v) in &w.form {
            s.push_str(&format!("form.append({}, {});\n", js_str(k), js_str(v)));
        }
        for (k, p) in &w.files {
            s.push_str(&format!(
                "form.append({}, /* file: {} — attach in your app */ null);\n",
                js_str(k),
                p
            ));
        }
        s.push_str(&format!(
            "fetch({}, {{\n  method: {},\n  headers: {},\n  body: form\n}});",
            js_str(&w.url),
            js_str(&w.method),
            headers_map_json(w)
        ));
        return s;
    }
    s.push_str(&format!(
        "fetch({}, {{\n  method: {},\n  headers: {}",
        js_str(&w.url),
        js_str(&w.method),
        headers_map_json(w)
    ));
    let body = snippet_body(w);
    if !body.is_empty() {
        s.push_str(&format!(",\n  body: {}", js_str(&body)));
    }
    s.push_str("\n});");
    s
}

fn snippet_python(w: &Wire) -> String {
    let mut s = String::from("import requests\n\n");
    s.push_str(&format!(
        "response = requests.request(\n    {},\n    {},\n    headers={},",
        js_str(&w.method),
        js_str(&w.url),
        headers_map_json(w)
    ));
    if w.body_kind == "multipart" {
        let mut data = serde_json::Map::new();
        for (k, v) in &w.form {
            data.insert(k.clone(), serde_json::Value::String(v.clone()));
        }
        s.push_str(&format!(
            "\n    data={},",
            serde_json::to_string_pretty(&serde_json::Value::Object(data)).unwrap_or_default()
        ));
        if !w.files.is_empty() {
            s.push_str("\n    files={");
            for (k, p) in &w.files {
                s.push_str(&format!("\n        {}: open({}, \"rb\"),", js_str(k), js_str(p)));
            }
            s.push_str("\n    },");
        }
    } else {
        let body = snippet_body(w);
        if !body.is_empty() {
            s.push_str(&format!("\n    data={},", js_str(&body)));
        }
    }
    s.push_str("\n)\nprint(response.status_code)\nprint(response.text)");
    s
}

fn snippet_go(w: &Wire) -> String {
    let mut s = String::from("package main\n\nimport (\n    \"fmt\"\n    \"io\"\n    \"net/http\"\n");
    if !snippet_body(w).is_empty() || w.body_kind == "raw" {
        s.push_str("    \"strings\"\n");
    }
    s.push_str(")\n\nfunc main() {\n");
    let body = snippet_body(w);
    if body.is_empty() {
        s.push_str(&format!(
            "    req, err := http.NewRequest({}, {}, nil)\n",
            js_str(&w.method),
            js_str(&w.url)
        ));
    } else {
        s.push_str(&format!(
            "    req, err := http.NewRequest({}, {}, strings.NewReader({}))\n",
            js_str(&w.method),
            js_str(&w.url),
            js_str(&body)
        ));
    }
    s.push_str("    if err != nil { panic(err) }\n");
    for (k, v) in &w.headers {
        s.push_str(&format!("    req.Header.Set({}, {})\n", js_str(k), js_str(v)));
    }
    s.push_str("    resp, err := http.DefaultClient.Do(req)\n    if err != nil { panic(err) }\n    defer resp.Body.Close()\n    b, _ := io.ReadAll(resp.Body)\n    fmt.Println(resp.Status, string(b))\n}");
    s
}

fn snippet_axios(w: &Wire) -> String {
    let mut s = String::from("const axios = require(\"axios\");\n\naxios({\n");
    s.push_str(&format!("  method: {},\n", js_str(&w.method.to_lowercase())));
    s.push_str(&format!("  url: {},\n", js_str(&w.url)));
    s.push_str(&format!("  headers: {},\n", headers_map_json(w)));
    let body = snippet_body(w);
    if !body.is_empty() {
        let data = match serde_json::from_str::<serde_json::Value>(&body) {
            Ok(v) => v.to_string(),
            Err(_) => js_str(&body),
        };
        s.push_str(&format!("  data: {}\n", data));
    }
    s.push_str("});");
    s
}

// ---------- test-script extraction (Postman/Bruno JS -> Brutus tests) ----------

fn quoted_from(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let start = bytes.iter().position(|&b| b == b'\'' || b == b'"')?;
    let q = bytes[start];
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                other => out.push(other as char),
            }
            i += 2;
        } else if b == q {
            return Some(out);
        } else {
            // push full char (handles multibyte by collecting bytes then lossy at end is overkill; tests are ascii-mostly)
            out.push(b as char);
            i += 1;
        }
    }
    None
}

fn quoted_after(s: &str, needle: &str) -> Option<String> {
    s.find(needle).and_then(|i| quoted_from(&s[i + needle.len()..]))
}

fn token_after(s: &str, needle: &str) -> Option<String> {
    let i = s.find(needle)? + needle.len();
    let rest = s[i..].trim_start();
    let tok: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
        .collect();
    (!tok.is_empty() && tok != "-").then_some(tok)
}

fn value_after_eql(line: &str) -> Option<String> {
    for needle in ["eql(", "equal(", "equals("] {
        if let Some(i) = line.find(needle) {
            let rest = &line[i + needle.len()..];
            return quoted_from(rest).or_else(|| token_after(line, needle));
        }
    }
    None
}

fn extract_tests_from_script(script: &str) -> Vec<Test> {
    let mut out = Vec::new();
    for line in script.lines() {
        if let Some(n) = token_after(line, "status(") {
            out.push(Test { kind: "status".into(), target: String::new(), value: n });
        } else if line.contains("getStatus") {
            if let Some(n) = value_after_eql(line) {
                out.push(Test { kind: "status".into(), target: String::new(), value: n });
            }
        }
        if line.contains(".json()") || line.contains("getBody()") {
            let anchor = if line.contains(".json()") { ".json()" } else { "getBody()" };
            if let Some(i) = line.find(anchor) {
                let rest = &line[i + anchor.len()..];
                let path: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$' | '[' | ']'))
                    .collect();
                let path = path
                    .replace('[', ".")
                    .replace(']', "")
                    .trim_start_matches('.')
                    .trim_end_matches('.')
                    .to_string();
                if !path.is_empty() {
                    if let Some(v) = value_after_eql(line) {
                        out.push(Test { kind: "json_path".into(), target: path, value: v });
                    }
                }
            }
        }
        if line.contains("headers.get(") || line.contains(".header(") {
            let needle = if line.contains("headers.get(") { "headers.get(" } else { ".header(" };
            if let Some(name) = quoted_after(line, needle) {
                let val = value_after_eql(line).unwrap_or_default();
                out.push(Test { kind: "header".into(), target: name, value: val });
            }
        }
        for needle in ["to.include(", "to.contain(", ".include("] {
            if line.contains(needle) {
                if let Some(v) = quoted_after(line, needle) {
                    out.push(Test { kind: "body_contains".into(), target: String::new(), value: v });
                }
                break;
            }
        }
    }
    out
}

// ---------- GraphQL introspection ----------

const INTRO_QUERY: &str = "query IntrospectionQuery { __schema { types { name fields { name } } } }";

fn schema_field_names(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return out };
    let Some(types) = v
        .get("data")
        .and_then(|d| d.get("__schema"))
        .and_then(|s| s.get("types"))
        .and_then(|t| t.as_array())
    else {
        return out;
    };
    for t in types {
        let Some(tname) = t.get("name").and_then(|n| n.as_str()) else { continue };
        if tname.starts_with("__") {
            continue;
        }
        if let Some(fields) = t.get("fields").and_then(|f| f.as_array()) {
            for f in fields {
                if let Some(fname) = f.get("name").and_then(|n| n.as_str()) {
                    out.push(format!("{tname}.{fname}"));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

// ---------- cURL import ----------

fn shell_tokenize(input: &str) -> Vec<String> {
    let mut toks = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                has = true;
                while let Some(d) = chars.next() {
                    if d == '\'' {
                        break;
                    }
                    cur.push(d);
                }
            }
            '"' => {
                has = true;
                while let Some(d) = chars.next() {
                    if d == '"' {
                        break;
                    }
                    if d == '\\' {
                        match chars.next() {
                            Some('n') => cur.push('\n'),
                            Some('t') => cur.push('\t'),
                            Some(other) => cur.push(other),
                            None => {}
                        }
                    } else {
                        cur.push(d);
                    }
                }
            }
            '\\' => match chars.next() {
                Some('\n') => {}
                Some(e) => {
                    has = true;
                    cur.push(e);
                }
                None => {}
            },
            c if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                has = true;
                cur.push(c);
            }
        }
    }
    if has || !cur.is_empty() {
        toks.push(cur);
    }
    toks
}

fn parse_curl(input: &str) -> Result<RequestFile, String> {
    let toks = shell_tokenize(input);
    let start = toks
        .iter()
        .position(|t| t == "curl")
        .ok_or("No 'curl' command found in the text")?;
    let args = &toks[start + 1..];
    let mut req = RequestFile {
        method: "GET".into(),
        body_kind: "none".into(),
        ..Default::default()
    };
    let mut data_parts: Vec<String> = Vec::new();
    let mut i = 0;
    let next = |args: &[String], i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("Flag {flag} needs a value"))
    };
    while i < args.len() {
        let t = args[i].clone();
        match t.as_str() {
            "-X" | "--request" => req.method = next(args, &mut i, &t)?.to_uppercase(),
            "-H" | "--header" => {
                let h = next(args, &mut i, &t)?;
                if let Some((k, v)) = h.split_once(':') {
                    req.headers.push(Kv { key: k.trim().into(), value: v.trim().into(), file: false });
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" => {
                let d = next(args, &mut i, &t)?;
                if let Some(path) = d.strip_prefix('@') {
                    match std::fs::read_to_string(path) {
                        Ok(content) => data_parts.push(content),
                        Err(_) => data_parts.push(d.clone()),
                    }
                } else {
                    data_parts.push(d);
                }
                if req.method == "GET" {
                    req.method = "POST".into();
                }
            }
            "-F" | "--form" => {
                let f = next(args, &mut i, &t)?;
                req.body_kind = "multipart".into();
                if let Some((k, v)) = f.split_once('=') {
                    if let Some(path) = v.strip_prefix('@') {
                        let path = path.split(';').next().unwrap_or(path);
                        req.form.push(Kv { key: k.into(), value: path.into(), file: true });
                    } else {
                        req.form.push(Kv { key: k.into(), value: v.into(), file: false });
                    }
                }
                if req.method == "GET" {
                    req.method = "POST".into();
                }
            }
            "-u" | "--user" => {
                let u = next(args, &mut i, &t)?;
                req.auth_kind = "basic".into();
                match u.split_once(':') {
                    Some((user, pass)) => {
                        req.auth_user = user.into();
                        req.auth_pass = pass.into();
                    }
                    None => req.auth_user = u,
                }
            }
            "-A" | "--user-agent" => {
                let v = next(args, &mut i, &t)?;
                req.headers.push(Kv { key: "User-Agent".into(), value: v, file: false });
            }
            "-e" | "--referer" => {
                let v = next(args, &mut i, &t)?;
                req.headers.push(Kv { key: "Referer".into(), value: v, file: false });
            }
            "-b" | "--cookie" => {
                let v = next(args, &mut i, &t)?;
                req.headers.push(Kv { key: "Cookie".into(), value: v, file: false });
            }
            "--url" => req.url = next(args, &mut i, &t)?,
            "-I" | "--head" => req.method = "HEAD".into(),
            "-o" | "--output" | "--max-time" | "--connect-timeout" | "-m" | "--retry" => {
                let _ = next(args, &mut i, &t);
            }
            "--insecure" | "-k" | "-s" | "-S" | "-L" | "--compressed" | "-g" | "--location" => {}
            other if other.starts_with('-') => {}
            other => {
                if req.url.is_empty() {
                    req.url = other.to_string();
                }
            }
        }
        i += 1;
    }
    if req.url.is_empty() {
        return Err("No URL found in the cURL command".into());
    }
    if req.body_kind != "multipart" && !data_parts.is_empty() {
        req.body_kind = "raw".into();
        req.body = data_parts.join("&");
        if serde_json::from_str::<serde_json::Value>(&req.body).is_ok()
            && !req.headers.iter().any(|h| h.key.eq_ignore_ascii_case("content-type"))
        {
            req.headers.push(Kv {
                key: "Content-Type".into(),
                value: "application/json".into(),
                file: false,
            });
        }
    }
    let seg = req
        .url
        .split('#')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    req.name = if seg.is_empty() { "Imported request".into() } else { seg.to_string() };
    Ok(req)
}

// ---------- Postman import ----------

fn postman_kvs(v: &serde_json::Value) -> Vec<Kv> {
    let mut out = Vec::new();
    if let Some(arr) = v.as_array() {
        for e in arr {
            if e.get("disabled").and_then(|d| d.as_bool()) == Some(true) {
                continue;
            }
            let key = e.get("key").and_then(|k| k.as_str()).unwrap_or("");
            if key.is_empty() {
                continue;
            }
            out.push(Kv {
                key: key.into(),
                value: e.get("value").and_then(|x| x.as_str()).unwrap_or("").into(),
                file: false,
            });
        }
    }
    out
}

fn postman_to_req(name: &str, item: &serde_json::Value) -> RequestFile {
    let mut req = RequestFile {
        name: name.into(),
        method: "GET".into(),
        body_kind: "none".into(),
        ..Default::default()
    };
    let rv = &item["request"];
    if let Some(s) = rv.as_str() {
        req.url = s.into();
        return req;
    }
    req.method = rv["method"]
        .as_str()
        .unwrap_or("GET")
        .to_uppercase();
    req.headers = postman_kvs(&rv["header"]);
    // URL
    let urlv = &rv["url"];
    if let Some(s) = urlv.as_str() {
        req.url = s.into();
    } else if urlv.is_object() {
        let query = urlv.get("query").cloned().unwrap_or(serde_json::Value::Null);
        req.params = postman_kvs(&query);
        if !req.params.is_empty() {
            let proto = urlv["protocol"].as_str().unwrap_or("https");
            let host = urlv["host"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(".")
                })
                .unwrap_or_default();
            let path = urlv["path"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("/"))
                .unwrap_or_default();
            req.url = format!("{proto}://{host}/{path}");
        } else {
            req.url = urlv["raw"].as_str().unwrap_or("").into();
        }
    }
    // Body
    let body = &rv["body"];
    match body["mode"].as_str().unwrap_or("") {
        "raw" => {
            req.body_kind = "raw".into();
            req.body = body["raw"].as_str().unwrap_or("").into();
        }
        "urlencoded" => {
            req.body_kind = "form".into();
            req.form = postman_kvs(&body["urlencoded"]);
        }
        "formdata" => {
            req.body_kind = "multipart".into();
            if let Some(arr) = body["formdata"].as_array() {
                for e in arr {
                    let key = e["key"].as_str().unwrap_or("").into();
                    let is_file = e["type"].as_str() == Some("file");
                    let value = if is_file {
                        e["src"].as_str().unwrap_or("").into()
                    } else {
                        e["value"].as_str().unwrap_or("").into()
                    };
                    req.form.push(Kv { key, value, file: is_file });
                }
            }
        }
        "graphql" => {
            req.body_kind = "graphql".into();
            req.graphql_query = body["graphql"]["query"].as_str().unwrap_or("").into();
            req.graphql_variables = body["graphql"]["variables"].as_str().unwrap_or("").into();
        }
        _ => {}
    }
    // Auth
    let auth = &rv["auth"];
    match auth["type"].as_str().unwrap_or("") {
        "bearer" => {
            req.auth_kind = "bearer".into();
            if let Some(arr) = auth["bearer"].as_array() {
                for e in arr {
                    if e["key"].as_str() == Some("token") {
                        req.auth_token = e["value"].as_str().unwrap_or("").into();
                    }
                }
            }
        }
        "basic" => {
            req.auth_kind = "basic".into();
            if let Some(arr) = auth["basic"].as_array() {
                for e in arr {
                    match e["key"].as_str() {
                        Some("username") => req.auth_user = e["value"].as_str().unwrap_or("").into(),
                        Some("password") => req.auth_pass = e["value"].as_str().unwrap_or("").into(),
                        _ => {}
                    }
                }
            }
        }
        "apikey" => {
            req.auth_kind = "api_key".into();
            if let Some(arr) = auth["apikey"].as_array() {
                for e in arr {
                    match e["key"].as_str() {
                        Some("key") => req.auth_header = e["value"].as_str().unwrap_or("").into(),
                        Some("value") => req.auth_token = e["value"].as_str().unwrap_or("").into(),
                        _ => {}
                    }
                }
            }
        }
        _ => {}
    }
    // Tests from event scripts
    if let Some(events) = item["event"].as_array() {
        for ev in events {
            if ev["listen"].as_str() == Some("test") {
                let exec = &ev["script"]["exec"];
                let text = match exec {
                    serde_json::Value::Array(a) => a
                        .iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    serde_json::Value::String(s) => s.clone(),
                    _ => String::new(),
                };
                req.tests.extend(extract_tests_from_script(&text));
            }
        }
    }
    req
}

fn walk_postman(items: &serde_json::Value, folder: &str, out: &mut Vec<(String, RequestFile)>) {
    let Some(arr) = items.as_array() else { return };
    for item in arr {
        let name = item["name"].as_str().unwrap_or("").to_string();
        if let Some(children) = item.get("item") {
            if children.is_array() {
                let sub = if folder.is_empty() {
                    name
                } else if name.is_empty() {
                    folder.to_string()
                } else {
                    format!("{folder}/{name}")
                };
                walk_postman(children, &sub, out);
                continue;
            }
        }
        if item.get("request").is_some() {
            let rname = if name.is_empty() { "Imported request".into() } else { name };
            out.push((folder.to_string(), postman_to_req(&rname, item)));
        }
    }
}

fn import_postman_collection(text: &str) -> Result<Vec<(String, RequestFile)>, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("Postman file is not valid JSON: {e}"))?;
    let mut out = Vec::new();
    walk_postman(&v["item"], "", &mut out);
    if out.is_empty() {
        return Err("No requests found in that Postman collection".into());
    }
    Ok(out)
}

// ---------- Bruno import ----------

fn capture_block(text: &str, header: &str) -> Option<String> {
    let start = text.find(header)?;
    let brace = text[start..].find('{')? + start;
    let mut depth = 0i32;
    for (i, c) in text[brace..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(text[brace + 1..brace + i].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn bru_kvs(block: &str) -> Vec<Kv> {
    let mut out = Vec::new();
    for line in block.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('~') {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            out.push(Kv { key: k.trim().into(), value: v.trim().into(), file: false });
        }
    }
    out
}

fn bru_find_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix(key) {
            if let Some(v) = rest.strip_prefix(':') {
                return Some(v.trim());
            }
        }
    }
    None
}

fn parse_bru(text: &str, fallback_name: &str) -> RequestFile {
    let mut req = RequestFile {
        name: fallback_name.into(),
        method: "GET".into(),
        body_kind: "none".into(),
        ..Default::default()
    };
    if let Some(meta) = capture_block(text, "meta {") {
        for kv in bru_kvs(&meta) {
            if kv.key == "name" && !kv.value.is_empty() {
                req.name = kv.value.clone();
            }
        }
    }
    for line in text.lines() {
        let t = line.trim();
        if let Some((first, _)) = t.split_once(' ') {
            let up = first.to_uppercase();
            if METHODS.contains(&up.as_str()) && t.contains('{') {
                req.method = up;
                break;
            }
        }
    }
    if let Some(u) = bru_find_value(text, "url") {
        req.url = u.into();
    }
    if let Some(h) = capture_block(text, "headers {") {
        req.headers = bru_kvs(&h);
    }
    if let Some(p) = capture_block(text, "params:query {") {
        req.params = bru_kvs(&p);
    }
    if let Some(b) = capture_block(text, "bearer {") {
        req.auth_kind = "bearer".into();
        for kv in bru_kvs(&b) {
            if kv.key == "token" {
                req.auth_token = kv.value.clone();
            }
        }
    } else if let Some(b) = capture_block(text, "basic {") {
        req.auth_kind = "basic".into();
        for kv in bru_kvs(&b) {
            match kv.key.as_str() {
                "username" => req.auth_user = kv.value.clone(),
                "password" => req.auth_pass = kv.value.clone(),
                _ => {}
            }
        }
    } else if let Some(b) = capture_block(text, "apikey {") {
        req.auth_kind = "api_key".into();
        for kv in bru_kvs(&b) {
            match kv.key.as_str() {
                "key" => req.auth_header = kv.value.clone(),
                "value" => req.auth_token = kv.value.clone(),
                _ => {}
            }
        }
    }
    let body_decl = bru_find_value(text, "body").unwrap_or("").to_string();
    match body_decl.as_str() {
        "json" | "text" => {
            req.body_kind = "raw".into();
            let header = format!("body:{body_decl} {{");
            req.body = capture_block(text, &header).unwrap_or_default().trim().into();
        }
        "form-urlencoded" => {
            req.body_kind = "form".into();
            if let Some(b) = capture_block(text, "body:form-urlencoded {") {
                req.form = bru_kvs(&b);
            }
        }
        "multipart-form" => {
            req.body_kind = "multipart".into();
            if let Some(b) = capture_block(text, "body:multipart-form {") {
                for line in b.lines() {
                    let line = line.trim();
                    if let Some((k, v)) = line.split_once(':') {
                        let v = v.trim();
                        if let Some(path) = v.strip_prefix("@file(").and_then(|s| s.strip_suffix(')')) {
                            req.form.push(Kv { key: k.trim().into(), value: path.into(), file: true });
                        } else {
                            req.form.push(Kv { key: k.trim().into(), value: v.into(), file: false });
                        }
                    }
                }
            }
        }
        "graphql" => {
            req.body_kind = "graphql".into();
            req.graphql_query = capture_block(text, "body:graphql {")
                .unwrap_or_default()
                .trim()
                .into();
        }
        _ => {}
    }
    if let Some(t) = capture_block(text, "tests {") {
        req.tests = extract_tests_from_script(&t);
    }
    req
}

fn collect_bru(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !matches!(name, ".git" | "environments" | "target" | "node_modules") {
                collect_bru(&p, out);
            }
        } else if p.extension().and_then(|x| x.to_str()) == Some("bru") {
            out.push(p);
        }
    }
}

// ---------- OpenAPI import ----------

fn schema_example(s: &serde_json::Value) -> serde_json::Value {
    if let Some(ex) = s.get("example") {
        return ex.clone();
    }
    if let Some(ex) = s.get("default") {
        return ex.clone();
    }
    if let Some(arr) = s.get("enum").and_then(|e| e.as_array()) {
        if let Some(first) = arr.first() {
            return first.clone();
        }
    }
    match s.get("type").and_then(|t| t.as_str()).unwrap_or("") {
        "object" | "" => {
            if s.get("$ref").is_some() {
                return serde_json::json!({});
            }
            let mut m = serde_json::Map::new();
            if let Some(props) = s.get("properties").and_then(|p| p.as_object()) {
                for (k, v) in props {
                    m.insert(k.clone(), schema_example(v));
                }
            }
            serde_json::Value::Object(m)
        }
        "array" => {
            let item = s.get("items").cloned().unwrap_or(serde_json::json!({}));
            serde_json::json!([schema_example(&item)])
        }
        "integer" => serde_json::json!(0),
        "number" => serde_json::json!(0),
        "boolean" => serde_json::json!(false),
        _ => serde_json::json!(""),
    }
}

fn openapi_to_reqs(
    text: &str,
) -> Result<(Vec<(String, RequestFile)>, Option<BTreeMap<String, String>>), String> {
    let yaml: serde_yaml::Value =
        serde_yaml::from_str(text).map_err(|e| format!("Could not parse spec: {e}"))?;
    let root: serde_json::Value =
        serde_json::to_value(yaml).map_err(|e| format!("Could not parse spec: {e}"))?;
    let mut env_map: Option<BTreeMap<String, String>> = None;
    let mut base_prefix = String::new();
    if let Some(server) = root["servers"].as_array().and_then(|a| a.first()) {
        let mut url = server["url"].as_str().unwrap_or("").to_string();
        if let Some(vars) = server["variables"].as_object() {
            for (k, v) in vars {
                let def = v["default"].as_str().unwrap_or("");
                url = url.replace(&format!("{{{k}}}"), def);
            }
        }
        if !url.is_empty() {
            base_prefix = "{{baseUrl}}".into();
            let mut m = BTreeMap::new();
            m.insert("baseUrl".to_string(), url);
            env_map = Some(m);
        }
    }
    let schemes = root["components"]["securitySchemes"].clone();
    let mut out = Vec::new();
    let Some(paths) = root["paths"].as_object() else {
        return Err("No 'paths' found — is this an OpenAPI 3 spec?".into());
    };
    for (path, item) in paths {
        let Some(item_obj) = item.as_object() else { continue };
        for (method_key, op) in item_obj {
            let method = method_key.to_uppercase();
            if !METHODS.contains(&method.as_str()) {
                continue;
            }
            let segments: Vec<String> = path
                .split('{')
                .flat_map(|seg| {
                    if let Some((name, rest)) = seg.split_once('}') {
                        vec![format!("{{{{{name}}}}}"), rest.to_string()]
                    } else {
                        vec![seg.to_string()]
                    }
                })
                .collect();
            let converted_path = segments.concat();
            let mut req = RequestFile {
                name: op["operationId"]
                    .as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("{method} {path}")),
                method: method.clone(),
                url: format!("{base_prefix}{converted_path}"),
                body_kind: "none".into(),
                ..Default::default()
            };
            let mut all_params: Vec<serde_json::Value> = Vec::new();
            if let Some(p) = item_obj.get("parameters").and_then(|x| x.as_array()) {
                all_params.extend(p.iter().cloned());
            }
            if let Some(p) = op["parameters"].as_array() {
                all_params.extend(p.iter().cloned());
            }
            for p in &all_params {
                let pname = p["name"].as_str().unwrap_or("");
                if pname.is_empty() {
                    continue;
                }
                let ex = p.get("example").cloned().unwrap_or_else(|| {
                    p["schema"].get("example").cloned().unwrap_or_else(|| {
                        p["schema"]["default"].clone()
                    })
                });
                let val = match &ex {
                    serde_json::Value::Null => String::new(),
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                match p["in"].as_str().unwrap_or("") {
                    "query" => req.params.push(Kv { key: pname.into(), value: val, file: false }),
                    "header" => req.headers.push(Kv { key: pname.into(), value: val, file: false }),
                    _ => {}
                }
            }
            if let Some(content) = op["requestBody"]["content"].as_object() {
                let pick = ["application/json", "application/x-www-form-urlencoded", "multipart/form-data"]
                    .into_iter()
                    .find_map(|ct| content.get(ct).map(|v| (ct, v.clone())));
                if let Some((ct, media)) = pick.or_else(|| content.iter().next().map(|(k, v)| (k.as_str(), v.clone()))) {
                    let schema = media.get("schema").cloned().unwrap_or(serde_json::Value::Null);
                    let example = media
                        .get("example")
                        .cloned()
                        .unwrap_or_else(|| schema_example(&schema));
                    match ct {
                        "application/x-www-form-urlencoded" => {
                            req.body_kind = "form".into();
                            if let Some(props) = schema.get("properties").and_then(|x| x.as_object()) {
                                for (k, v) in props {
                                    req.form.push(Kv {
                                        key: k.clone(),
                                        value: match schema_example(v) {
                                            serde_json::Value::String(s) => s,
                                            other => other.to_string(),
                                        },
                                        file: false,
                                    });
                                }
                            }
                        }
                        "multipart/form-data" => {
                            req.body_kind = "multipart".into();
                            if let Some(props) = schema.get("properties").and_then(|x| x.as_object()) {
                                for (k, v) in props {
                                    let is_file = v["format"].as_str() == Some("binary");
                                    req.form.push(Kv { key: k.clone(), value: String::new(), file: is_file });
                                }
                            }
                        }
                        _ => {
                            req.body_kind = "raw".into();
                            req.body = serde_json::to_string_pretty(&example).unwrap_or_default();
                            if !req.headers.iter().any(|h| h.key.eq_ignore_ascii_case("content-type")) {
                                req.headers.push(Kv {
                                    key: "Content-Type".into(),
                                    value: "application/json".into(),
                                    file: false,
                                });
                            }
                        }
                    }
                }
            }
            if let Some(sec) = op["security"].as_array().and_then(|a| a.first()) {
                if let Some(scheme_id) = sec.as_object().and_then(|o| o.keys().next()) {
                    let scheme = &schemes[scheme_id];
                    match scheme["type"].as_str().unwrap_or("") {
                        "http" if scheme["scheme"].as_str() == Some("bearer") => {
                            req.auth_kind = "bearer".into();
                            req.auth_token = "{{token}}".into();
                        }
                        "http" => {
                            req.auth_kind = "basic".into();
                            req.auth_user = "{{username}}".into();
                            req.auth_pass = "{{password}}".into();
                        }
                        "apiKey" => {
                            req.auth_kind = "api_key".into();
                            req.auth_header = scheme["name"].as_str().unwrap_or("X-API-Key").into();
                            req.auth_token = "{{apiKey}}".into();
                        }
                        "oauth2" => {
                            req.auth_kind = "bearer".into();
                            req.auth_token = "{{accessToken}}".into();
                        }
                        _ => {}
                    }
                }
            }
            out.push((String::new(), req));
        }
    }
    if out.is_empty() {
        return Err("No operations found in that spec".into());
    }
    Ok((out, env_map))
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
        if let Ok(o) = Command::new("git").args(["config", "user.name"]).output() {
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
    fn bare(req: RequestFile, vars: BTreeMap<String, String>) -> App {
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

    fn ensure_logo(&mut self, ctx: &egui::Context) {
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

    fn push_history(&mut self, status: u16, ms: u128) {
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
                self.env_vars = map
                    .into_iter()
                    .map(|(key, value)| Kv { key, value, file: false })
                    .collect();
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

    fn send(&mut self) {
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

    fn poll_response(&mut self) {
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

    fn write_imported(&mut self, req: &RequestFile, subdir: &str) -> Option<PathBuf> {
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

    fn import_postman(&mut self, path: PathBuf) {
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

    fn import_bruno(&mut self, root: PathBuf) {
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

    fn import_openapi(&mut self, path: PathBuf) {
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

    fn import_curl(&mut self) {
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

    fn run_all(&mut self) {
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

    fn poll_run_results(&mut self) {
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

    fn introspect(&mut self) {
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

    fn poll_intro(&mut self) {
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

    fn cycle_env(&mut self) {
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

    fn handle_import_file(&mut self, path: PathBuf) {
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

    fn fetch_spec_url(&mut self, url: String) {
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

    fn poll_import_fetch(&mut self) {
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
fn code_editor(ui: &mut egui::Ui, text: &mut String, rows: usize, hint: &str) {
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

/// Brutus design system (from the Stitch project, "Brutus — API Studio"):
/// charcoal surfaces #121316/#0C0D10/#181A1F/#1F2128, sky primary #5CC8FF
/// on #0284C7, orange secondary #FB923C, Instrument Sans body,
/// Red Hat Text headlines, Spline Sans Mono code.
fn apply_theme(cc: &eframe::CreationContext<'_>) {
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

/// Headless runner: `brutus --run <collection> [--env NAME]`.
/// Exit 0 = all requests OK and all tests passed, 1 = failures, 2 = usage/io.
fn run_cli() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let mut collection: Option<PathBuf> = None;
    let mut env_name: Option<String> = None;
    let mut i = 2;
    while i < args.len() {
        let a = &args[i];
        if a == "--env" {
            i += 1;
            match args.get(i) {
                Some(v) => env_name = Some(v.clone()),
                None => {
                    eprintln!("--env needs a NAME");
                    return 2;
                }
            }
        } else if let Some(v) = a.strip_prefix("--env=") {
            env_name = Some(v.to_string());
        } else if collection.is_none() {
            collection = Some(PathBuf::from(a));
        }
        i += 1;
    }
    let Some(col) = collection else {
        eprintln!("Usage: brutus --run <collection> [--env NAME]");
        return 2;
    };
    if !col.is_dir() {
        eprintln!("Collection not found: {}", col.display());
        return 2;
    }
    let env_dir = col.join("environments");
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    let env_path = match &env_name {
        Some(n) => {
            let p = env_dir.join(format!("{n}.json"));
            if !p.exists() {
                eprintln!("Environment not found: {}", p.display());
                return 2;
            }
            Some(p)
        }
        None => {
            let d = env_dir.join("dev.json");
            d.exists().then_some(d)
        }
    };
    if let Some(p) = env_path {
        match std::fs::read_to_string(&p) {
            Ok(s) => {
                vars = serde_json::from_str(&s).unwrap_or_default();
            }
            Err(e) => {
                eprintln!("Could not read {}: {e}", p.display());
                return 2;
            }
        }
    }
    let mut paths = Vec::new();
    collect_json(&col, &mut paths);
    paths.sort();
    if paths.is_empty() {
        println!("No requests found in {}", col.display());
        return 0;
    }
    let total_reqs = paths.len();
    let mut ok_reqs = 0usize;
    let mut tests_pass = 0usize;
    let mut tests_fail = 0usize;
    for p in paths {
        let rel = p
            .strip_prefix(&col)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        let req: RequestFile = match serde_json::from_str(&text) {
            Ok(r) => r,
            Err(e) => {
                println!("FAIL {rel}: parse error: {e}");
                continue;
            }
        };
        let name = if req.name.trim().is_empty() { rel.clone() } else { req.name.clone() };
        match execute(&req, &mut vars) {
            Ok(out) => {
                let passed = out.tests.iter().filter(|t| t.pass).count();
                let failed = out.tests.len() - passed;
                tests_pass += passed;
                tests_fail += failed;
                let ok = failed == 0 && (!out.tests.is_empty() || out.resp.status < 400);
                if ok {
                    ok_reqs += 1;
                    println!(
                        "PASS {} [{}] ({} ms, tests {}/{})",
                        name,
                        out.resp.status,
                        out.resp.ms,
                        passed,
                        out.tests.len()
                    );
                } else {
                    println!(
                        "FAIL {} [{}] ({} ms, tests {}/{})",
                        name,
                        out.resp.status,
                        out.resp.ms,
                        passed,
                        out.tests.len()
                    );
                    for t in out.tests.iter().filter(|t| !t.pass) {
                        println!("  ✗ {} (actual: {})", t.label, t.actual);
                    }
                }
            }
            Err(e) => println!("FAIL {name}: {e}"),
        }
    }
    println!(
        "Summary: {ok_reqs}/{total_reqs} requests ok, {tests_pass} tests passed, {tests_fail} failed"
    );
    if tests_fail == 0 && ok_reqs == total_reqs {
        0
    } else {
        1
    }
}

fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--run") {
        std::process::exit(run_cli());
    }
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
            bytes: Vec::new(),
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
            files: Vec::new(),
            proxy: String::new(),
            identity: None,
        };
        let c = to_curl(&w);
        assert!(c.contains("-X POST"));
        assert!(c.contains("--data-raw"));
        assert!(c.contains("'{\"a\":1}'"));
    }

    #[test]
    fn dynamic_vars_have_right_shape() {
        let ts: i64 = apply_dynamic("{{$timestamp}}").parse().unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((now - ts).abs() < 60);
        let g = apply_dynamic("{{$guid}}");
        assert_eq!(g.len(), 36);
        assert_eq!(&g[14..15], "4");
    }

    #[test]
    fn line_diff_marks_changes() {
        let d = line_diff("a\nb\nc", "a\nx\nc");
        assert!(d.contains(&(' ', "a".to_string())));
        assert!(d.contains(&('-', "b".to_string())));
        assert!(d.contains(&('+', "x".to_string())));
    }

    #[test]
    fn schema_fields_parse() {
        let body = r#"{"data":{"__schema":{"types":[
            {"name":"Query","fields":[{"name":"hero"}]},
            {"name":"__Type","fields":[{"name":"name"}]}
        ]}}}"#;
        assert_eq!(schema_field_names(body), vec!["Query.hero".to_string()]);
    }

    #[test]
    fn curl_import_parses() {
        let r = parse_curl(
            "curl -X POST https://api.test/items -H 'Content-Type: application/json' -H 'X-Key: abc' --data-raw '{\"a\":1}'",
        )
        .unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://api.test/items");
        assert_eq!(r.headers.len(), 2);
        assert!(r.body.contains("\"a\":1"));
        assert_eq!(r.name, "items");
    }

    #[test]
    fn bru_import_parses() {
        let text = "meta {\n  name: Get thing\n}\nget {\n  url: {{baseUrl}}/things/1\n  body: none\n  auth: bearer\n}\nheaders {\n  Accept: application/json\n}\nauth {\n  bearer {\n    token: {{token}}\n  }\n}\ntests {\n  test(\"status is 200\", function() { expect(res.getStatus()).to.equal(200); });\n}\n";
        let r = parse_bru(text, "fallback");
        assert_eq!(r.name, "Get thing");
        assert_eq!(r.method, "GET");
        assert_eq!(r.url, "{{baseUrl}}/things/1");
        assert_eq!(r.auth_kind, "bearer");
        assert_eq!(r.auth_token, "{{token}}");
        assert_eq!(r.headers.len(), 1);
        assert_eq!(r.tests.len(), 1);
        assert_eq!(r.tests[0].value, "200");
    }

    #[test]
    fn postman_import_parses() {
        let text = r#"{"info":{"name":"T"},"item":[{"name":"Create","request":{
            "method":"POST",
            "url":{"raw":"https://x.test/a?b=1","protocol":"https","host":["x.test"],"path":["a"],"query":[{"key":"b","value":"1"}]},
            "header":[{"key":"Accept","value":"application/json"}],
            "body":{"mode":"raw","raw":"{\"a\":1}"}
        },"event":[{"listen":"test","script":{"exec":["pm.test('s', function(){ pm.response.to.have.status(201); });"]}}]}]}"#;
        let list = import_postman_collection(text).unwrap();
        assert_eq!(list.len(), 1);
        let r = &list[0].1;
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://x.test/a");
        assert_eq!(r.params.len(), 1);
        assert_eq!(r.tests.len(), 1);
        assert_eq!(r.tests[0].kind, "status");
        assert_eq!(r.tests[0].value, "201");
    }

    #[test]
    fn openapi_import_parses() {
        let text = r#"{"openapi":"3.0.0","info":{"title":"T","version":"1"},
            "servers":[{"url":"https://api.test"}],
            "paths":{"/users":{"get":{"operationId":"listUsers",
                "parameters":[{"name":"limit","in":"query","schema":{"type":"integer"},"example":10}]}}}}"#;
        let (list, env) = openapi_to_reqs(text).unwrap();
        assert_eq!(list.len(), 1);
        let r = &list[0].1;
        assert_eq!(r.name, "listUsers");
        assert_eq!(r.url, "{{baseUrl}}/users");
        assert_eq!(r.params.len(), 1);
        assert_eq!(r.params[0].value, "10");
        assert_eq!(env.unwrap().get("baseUrl").unwrap(), "https://api.test");
    }
}
