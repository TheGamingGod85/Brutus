#![allow(dead_code)]
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
pub const TEST_KINDS: [(&str, &str); 5] = [
    ("status", "Status is"),
    ("body_contains", "Body contains"),
    ("body_not_contains", "Body does not contain"),
    ("header", "Header equals"),
    ("json_path", "JSON path equals"),
];

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Kv {
    pub key: String,
    pub value: String,
    /// multipart only: treat value as a file path
    #[serde(default)]
    pub file: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Test {
    /// status | body_contains | body_not_contains | header | json_path
    pub kind: String,
    /// header name or dotted JSON path, depending on kind
    pub target: String,
    pub value: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RequestFile {
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<Kv>,
    /// none | raw | form
    #[serde(default)]
    pub body_kind: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub form: Vec<Kv>,
    #[serde(default)]
    pub tests: Vec<Test>,
    #[serde(default)]
    pub params: Vec<Kv>,
    /// none | bearer | basic | api_key
    #[serde(default)]
    pub auth_kind: String,
    #[serde(default)]
    pub auth_token: String,
    #[serde(default)]
    pub auth_user: String,
    #[serde(default)]
    pub auth_pass: String,
    #[serde(default)]
    pub auth_header: String,
    #[serde(default)]
    pub graphql_query: String,
    #[serde(default)]
    pub graphql_variables: String,
    #[serde(default)]
    pub extractors: Vec<Extractor>,
    #[serde(default)]
    pub proxy: String,
    #[serde(default)]
    pub client_cert: String,
    #[serde(default)]
    pub golden: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Extractor {
    /// json_path | header
    pub kind: String,
    pub source: String,
    pub var: String,
    #[serde(default)]
    pub save: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub ts: i64,
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub ms: u128,
    pub path: String,
    #[serde(default)]
    pub env: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Clone)]
pub struct RunResult {
    pub name: String,
    pub rel: String,
    pub status: u16,
    pub ms: u128,
    pub passed: usize,
    pub failed: usize,
    pub error: String,
}

pub struct ExecOutcome {
    pub resp: ResponseData,
    pub tests: Vec<TestResult>,
    /// (variable, value, save_to_env_file)
    pub extracted: Vec<(String, String, bool)>,
}

#[derive(Clone)]
pub struct ResponseData {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub bytes: Vec<u8>,
    pub ms: u128,
}

#[derive(Clone)]
pub struct TestResult {
    pub label: String,
    pub pass: bool,
    pub actual: String,
}

#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub rel: String,
    pub method: String,
    pub name: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Params,
    Auth,
    Headers,
    Body,
    Tests,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
pub enum RespTab {
    Body,
    Headers,
    Tests,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Config {
    pub collection: String,
}


pub fn snapshot(req: &RequestFile) -> String {
    serde_json::to_string(req).unwrap_or_default()
}

pub fn slugify(s: &str) -> String {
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

pub fn rand_u64() -> u64 {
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

pub fn iso_now(secs: i64) -> String {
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

pub fn dynamic_value(name: &str) -> Option<String> {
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

pub fn apply_dynamic(s: &str) -> String {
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

pub fn substitute(s: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = s.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    apply_dynamic(&out)
}

pub fn line_diff(expected: &str, actual: &str) -> Vec<(char, String)> {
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

pub fn json_lookup<'a>(v: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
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

pub fn value_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn test_label(t: &Test) -> String {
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

pub fn eval_tests(tests: &[Test], resp: &ResponseData) -> Vec<TestResult> {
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
pub struct Wire {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body_kind: String,
    pub body: String,
    pub form: Vec<(String, String)>,
    pub files: Vec<(String, String)>,
    pub proxy: String,
    pub identity: Option<Vec<u8>>,
}

pub fn percent_encode(s: &str) -> String {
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

pub fn append_params(url: &str, params: &[(String, String)]) -> String {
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

pub fn b64_encode(data: &[u8]) -> String {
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

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn to_curl(w: &Wire) -> String {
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

pub fn pem_identity(pem: &[u8]) -> Result<reqwest::Identity, String> {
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
        (Some(c), Some(k)) => reqwest::Identity::from_pem(format!("{c}\n{k}").as_bytes())
            .map_err(|e| format!("Client certificate (PEM): {e}")),
        _ => Err(
            "Client certificate file must be a PEM containing both a CERTIFICATE block and a PRIVATE KEY block (PKCS8)"
                .into(),
        ),
    }
}

pub fn do_send(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
    body_kind: &str,
    body: &str,
    form: Vec<(String, String)>,
    files: Vec<(String, String)>,
    proxy: &str,
    identity: Option<Vec<u8>>,
    settings: &Settings,
) -> Result<ResponseData, String> {
    use reqwest::blocking::Client;
    use reqwest::header::{HeaderName, HeaderValue};

    let mut builder = Client::builder()
        .timeout(Duration::from_millis(settings.timeout_ms.max(1000)))
        .redirect(if settings.follow_redirects {
            reqwest::redirect::Policy::limited(10)
        } else {
            reqwest::redirect::Policy::none()
        })
        .danger_accept_invalid_certs(!settings.verify_tls);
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


pub fn collect_json(dir: &Path, out: &mut Vec<PathBuf>) {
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

/// Command that never flashes a console window on Windows (GUI apps have
/// no console; children like git.exe would each pop one up briefly).
pub fn quiet_command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

pub fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let o = quiet_command("git")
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

/// Writable data dir override (set by Tauri from app_data_dir; Android sandbox).
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("BRUTUS_DATA_DIR").map(PathBuf::from)
}

pub fn config_path() -> PathBuf {
    if let Some(dir) = data_dir() {
        return dir.join("brutus-config.json");
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("brutus-config.json");
        }
    }
    PathBuf::from("brutus-config.json")
}

pub fn load_config() -> Option<PathBuf> {
    let s = std::fs::read_to_string(config_path()).ok()?;
    let c: Config = serde_json::from_str(&s).ok()?;
    let p = PathBuf::from(c.collection);
    p.is_dir().then_some(p)
}

pub fn save_config(collection: &Path) {
    let c = Config {
        collection: collection.to_string_lossy().to_string(),
    };
    if let Ok(s) = serde_json::to_string(&c) {
        let _ = std::fs::write(config_path(), s);
    }
}

pub fn history_path() -> PathBuf {
    if let Some(dir) = data_dir() {
        return dir.join("brutus-history.json");
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("brutus-history.json");
        }
    }
    PathBuf::from("brutus-history.json")
}

pub fn load_history() -> Vec<HistoryEntry> {
    std::fs::read_to_string(history_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_history_file(history: &[HistoryEntry]) {
    if let Ok(s) = serde_json::to_string(history) {
        let _ = std::fs::write(history_path(), s);
    }
}


pub fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

pub fn postman_test_lines(t: &Test) -> String {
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

pub fn build_postman_collection(collection: &Path, entries: &[Entry]) -> String {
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


/// Runs one request synchronously, applies extractors into `vars`
/// (so later requests can chain from earlier responses).
pub fn execute(req: &RequestFile, vars: &mut BTreeMap<String, String>, settings: &Settings) -> Result<ExecOutcome, String> {
    let wire = wire_for(req, vars)?;
    let Wire { method, url, headers, body_kind, body, form, files, proxy, identity } = wire;
    let resp = do_send(&method, &url, headers, &body_kind, &body, form, files, &proxy, identity, settings)?;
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


pub fn headers_map_json(w: &Wire) -> String {
    let mut m = serde_json::Map::new();
    for (k, v) in &w.headers {
        m.insert(k.clone(), serde_json::Value::String(v.clone()));
    }
    serde_json::to_string_pretty(&serde_json::Value::Object(m)).unwrap_or_default()
}

pub fn snippet_body(w: &Wire) -> String {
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

pub fn snippet_fetch(w: &Wire) -> String {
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

pub fn snippet_python(w: &Wire) -> String {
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

pub fn snippet_go(w: &Wire) -> String {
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

pub fn snippet_axios(w: &Wire) -> String {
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


pub fn quoted_from(s: &str) -> Option<String> {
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

pub fn quoted_after(s: &str, needle: &str) -> Option<String> {
    s.find(needle).and_then(|i| quoted_from(&s[i + needle.len()..]))
}

pub fn token_after(s: &str, needle: &str) -> Option<String> {
    let i = s.find(needle)? + needle.len();
    let rest = s[i..].trim_start();
    let tok: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
        .collect();
    (!tok.is_empty() && tok != "-").then_some(tok)
}

pub fn value_after_eql(line: &str) -> Option<String> {
    for needle in ["eql(", "equal(", "equals("] {
        if let Some(i) = line.find(needle) {
            let rest = &line[i + needle.len()..];
            return quoted_from(rest).or_else(|| token_after(line, needle));
        }
    }
    None
}

pub fn extract_tests_from_script(script: &str) -> Vec<Test> {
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


pub const INTRO_QUERY: &str = "query IntrospectionQuery { __schema { types { name fields { name } } } }";

pub fn schema_field_names(body: &str) -> Vec<String> {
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


pub fn shell_tokenize(input: &str) -> Vec<String> {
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

pub fn parse_curl(input: &str) -> Result<RequestFile, String> {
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


pub fn postman_kvs(v: &serde_json::Value) -> Vec<Kv> {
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

pub fn postman_to_req(name: &str, item: &serde_json::Value) -> RequestFile {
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

pub fn walk_postman(items: &serde_json::Value, folder: &str, out: &mut Vec<(String, RequestFile)>) {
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

pub fn import_postman_collection(text: &str) -> Result<Vec<(String, RequestFile)>, String> {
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


pub fn capture_block(text: &str, header: &str) -> Option<String> {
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

pub fn bru_kvs(block: &str) -> Vec<Kv> {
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

pub fn bru_find_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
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

pub fn parse_bru(text: &str, fallback_name: &str) -> RequestFile {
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

pub fn collect_bru(dir: &Path, out: &mut Vec<PathBuf>) {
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


pub fn schema_example(s: &serde_json::Value) -> serde_json::Value {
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

pub fn openapi_to_reqs(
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


// ---------- Tauri backend (state, wire building, commands) ----------

use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub verify_tls: bool,
    pub follow_redirects: bool,
    pub timeout_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            verify_tls: true,
            follow_redirects: true,
            timeout_ms: 30000,
        }
    }
}

fn settings_path() -> PathBuf {
    if let Some(dir) = data_dir() {
        return dir.join("brutus-settings.json");
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("brutus-settings.json");
        }
    }
    PathBuf::from("brutus-settings.json")
}

fn load_settings() -> Settings {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_settings_file(s: &Settings) {
    if let Ok(text) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(settings_path(), text);
    }
}

/// Builds a ready-to-send request from a stored request + variables.
pub fn wire_for(req: &RequestFile, vars: &BTreeMap<String, String>) -> Result<Wire, String> {
    let sub = |s: &str| substitute(s, vars);
    let raw_url = sub(&req.url);
    if raw_url.trim().is_empty() {
        return Err("Enter a URL first".into());
    }
    let method = if req.method.is_empty() {
        "GET".into()
    } else {
        req.method.clone()
    };
    let params: Vec<(String, String)> = req.params.iter()
        .filter(|p| !p.key.trim().is_empty())
        .map(|p| (sub(p.key.trim()), sub(&p.value)))
        .collect();
    let url = append_params(&raw_url, &params);
    let mut headers: Vec<(String, String)> = req.headers.iter()
        .filter(|h| !h.key.trim().is_empty())
        .map(|h| (sub(h.key.trim()), sub(&h.value)))
        .collect();
    let has_header = |hs: &Vec<(String, String)>, name: &str| {
        hs.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    };
    match req.auth_kind.as_str() {
        "bearer" => {
            let token = sub(&req.auth_token);
            if !token.is_empty() && !has_header(&headers, "Authorization") {
                headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
        }
        "basic" => {
            let creds = format!("{}:{}", sub(&req.auth_user), sub(&req.auth_pass));
            if creds != ":" && !has_header(&headers, "Authorization") {
                headers.push(("Authorization".into(), format!("Basic {}", b64_encode(creds.as_bytes()))));
            }
        }
        "api_key" => {
            let mut name = sub(&req.auth_header);
            name = name.trim().to_string();
            if name.is_empty() {
                name = "X-API-Key".into();
            }
            let value = sub(&req.auth_token);
            if !value.is_empty() && !has_header(&headers, &name) {
                headers.push((name, value));
            }
        }
        _ => {}
    }
    let (body_kind, body, form, files) = match req.body_kind.as_str() {
        "graphql" => {
            let q = sub(&req.graphql_query);
            let vars_text = sub(&req.graphql_variables);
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
            req.form.iter()
                .filter(|f| !f.key.trim().is_empty())
                .map(|f| (sub(f.key.trim()), sub(&f.value)))
                .collect(),
            Vec::new(),
        ),
        "multipart" => {
            let mut form = Vec::new();
            let mut files = Vec::new();
            for f in req.form.iter().filter(|f| !f.key.trim().is_empty()) {
                if f.file {
                    files.push((sub(f.key.trim()), sub(&f.value)));
                } else {
                    form.push((sub(f.key.trim()), sub(&f.value)));
                }
            }
            ("multipart".to_string(), String::new(), form, files)
        }
        "raw" => ("raw".to_string(), sub(&req.body), Vec::new(), Vec::new()),
        _ => ("none".to_string(), String::new(), Vec::new(), Vec::new()),
    };
    let identity = {
        let p = sub(&req.client_cert);
        let p = p.trim().to_string();
        if p.is_empty() {
            None
        } else {
            Some(std::fs::read(&p).map_err(|e| format!("Client certificate file {p}: {e}"))?)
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
        proxy: sub(&req.proxy),
        identity,
    })
}

pub struct Mock {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub calls: Arc<AtomicUsize>,
    pub stop: Arc<AtomicBool>,
    pub body: String,
}

pub struct Inner {
    pub collection: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub envs: Vec<String>,
    pub active_env: String,
    pub env_vars: BTreeMap<String, String>,
    pub globals: BTreeMap<String, String>,
    pub git_branch: String,
    pub git_dirty: usize,
    pub git_ok: bool,
    pub history: Vec<HistoryEntry>,
    pub settings: Settings,
    pub mocks: std::collections::HashMap<String, Mock>,
    pub data_dir: Option<PathBuf>,
}

pub struct AppState {
    pub inner: Mutex<Inner>,
}

fn scan_entries(col: &Path) -> Vec<Entry> {
    let mut paths = Vec::new();
    collect_json(col, &mut paths);
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let parsed = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<RequestFile>(&s).ok());
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("?").to_string();
        let (method, name) = match &parsed {
            Some(r) => (
                if r.method.is_empty() { "GET".into() } else { r.method.to_uppercase() },
                if r.name.trim().is_empty() { stem.clone() } else { r.name.clone() },
            ),
            None => ("?".into(), stem),
        };
        let rel = path.strip_prefix(col).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        out.push(Entry { path, rel, method, name });
    }
    out
}

fn scan_envs_list(col: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let dir = col.join("environments");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("json") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push(stem.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

fn load_env_map(col: &Path, name: &str) -> BTreeMap<String, String> {
    if name.is_empty() {
        return BTreeMap::new();
    }
    let p = col.join("environments").join(format!("{name}.json"));
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn refresh_git(inner: &mut Inner) {
    inner.git_ok = false;
    inner.git_branch.clear();
    inner.git_dirty = 0;
    let Some(col) = inner.collection.clone() else { return };
    if let Some(b) = git_out(&col, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        inner.git_ok = true;
        inner.git_branch = b;
    }
    if let Some(s) = git_out(&col, &["status", "--porcelain"]) {
        inner.git_dirty = s.lines().count();
    }
}

fn merged_vars(inner: &Inner) -> BTreeMap<String, String> {
    let mut m = inner.globals.clone();
    m.extend(inner.env_vars.clone());
    m
}

fn open_collection_inner(inner: &mut Inner, p: PathBuf) {
    inner.collection = Some(p.clone());
    inner.entries = scan_entries(&p);
    inner.envs = scan_envs_list(&p);
    if !inner.envs.contains(&inner.active_env) {
        inner.active_env = inner.envs.first().cloned().unwrap_or_default();
    }
    inner.globals = load_env_map(&p, "globals");
    inner.env_vars = load_env_map(&p, &inner.active_env.clone());
    refresh_git(inner);
    save_config(&p);
}

fn avatar_initials() -> String {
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
            return initials;
        }
    }
    "B".into()
}

fn snapshot_value(inner: &Inner) -> serde_json::Value {
    serde_json::json!({
        "collection": inner.collection.as_ref().map(|p| p.to_string_lossy().to_string()),
        "collectionName": inner.collection.as_ref()
            .and_then(|c| c.file_name())
            .map(|n| n.to_string_lossy().to_string()),
        "entries": inner.entries.iter().map(|e| serde_json::json!({
            "path": e.path.to_string_lossy(),
            "rel": e.rel,
            "method": e.method,
            "name": e.name,
            "modTs": std::fs::metadata(&e.path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
        })).collect::<Vec<_>>(),
        "envs": inner.envs,
        "activeEnv": inner.active_env,
        "envVars": merged_vars(inner),
        "globals": inner.globals,
        "git": {"branch": inner.git_branch, "dirty": inner.git_dirty, "ok": inner.git_ok},
        "history": serde_json::to_value(&inner.history).unwrap_or(serde_json::json!([])),
        "settings": inner.settings,
        "avatar": avatar_initials(),
    })
}

fn write_imported_inner(inner: &mut Inner, req: &RequestFile, subdir: &str) -> Option<PathBuf> {
    let col = inner.collection.clone()?;
    let dir = if subdir.is_empty() { col.clone() } else { col.join(subdir) };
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

fn import_content_inner(inner: &mut Inner, content: &str) -> Result<String, String> {
    if inner.collection.is_none() {
        return Err("Open a collection first".into());
    }
    if let Ok(req) = parse_curl(content) {
        if let Some(d) = write_imported_inner(inner, &req, "") {
            inner.entries = scan_entries(inner.collection.as_ref().unwrap());
            return Ok(format!("Imported cURL request -> {}", d.display()));
        }
        return Err("Could not write imported request".into());
    }
    if let Ok((list, envmap)) = openapi_to_reqs(content) {
        if let Some(map) = envmap {
            if let Some(col) = inner.collection.clone() {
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
            if write_imported_inner(inner, req, folder).is_some() {
                n += 1;
            }
        }
        if let Some(col) = inner.collection.clone() {
            inner.entries = scan_entries(&col);
            inner.envs = scan_envs_list(&col);
        }
        return Ok(format!("Imported {n} request(s) from OpenAPI spec"));
    }
    if let Ok(list) = import_postman_collection(content) {
        let mut n = 0;
        for (folder, req) in &list {
            if write_imported_inner(inner, req, folder).is_some() {
                n += 1;
            }
        }
        if let Some(col) = inner.collection.clone() {
            inner.entries = scan_entries(&col);
        }
        return Ok(format!("Imported {n} request(s) from Postman collection"));
    }
    Err("Content is not a cURL command, OpenAPI spec, or Postman collection".into())
}

fn push_history_inner(inner: &mut Inner, req: &RequestFile, path: &str, status: u16, ms: u128, body: &str) {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    inner.history.push(HistoryEntry {
        ts,
        name: req.name.clone(),
        method: req.method.clone(),
        url: req.url.clone(),
        status,
        ms,
        path: path.to_string(),
        env: inner.active_env.clone(),
        body: body.chars().take(200_000).collect(),
    });
    if inner.history.len() > 100 {
        let drop_n = inner.history.len() - 100;
        inner.history.drain(0..drop_n);
    }
    save_history_file(&inner.history);
}

fn apply_extracted_inner(inner: &mut Inner, extracted: &[(String, String, bool)]) {
    let mut save = false;
    for (k, v, sv) in extracted {
        inner.env_vars.insert(k.clone(), v.clone());
        if *sv {
            save = true;
        }
    }
    if save && !inner.active_env.is_empty() {
        if let Some(col) = inner.collection.clone() {
            let dir = col.join("environments");
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(s) = serde_json::to_string_pretty(&inner.env_vars) {
                let _ = std::fs::write(dir.join(format!("{}.json", inner.active_env)), format!("{s}\n"));
            }
        }
    }
}

impl AppState {
    pub fn new() -> Self {
        Self::build(None)
    }

    pub fn new_with_data_dir(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("BRUTUS_DATA_DIR", &dir);
        Self::build(Some(dir))
    }

    fn build(data_dir: Option<PathBuf>) -> Self {
        let mut inner = Inner {
            collection: None,
            entries: Vec::new(),
            envs: Vec::new(),
            active_env: String::new(),
            env_vars: BTreeMap::new(),
            globals: BTreeMap::new(),
            git_branch: String::new(),
            git_dirty: 0,
            git_ok: false,
            history: load_history(),
            settings: load_settings(),
            mocks: std::collections::HashMap::new(),
            data_dir,
        };
        let mut initial = std::env::args()
            .nth(1)
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(load_config);
        // Mobile has no folder picker: seed a writable default collection in app storage.
        if initial.is_none() && cfg!(any(mobile, target_os = "android", target_os = "ios")) {
            if let Some(dir) = &inner.data_dir {
                let brutus = dir.join("brutus");
                let env_dir = brutus.join("environments");
                if std::fs::create_dir_all(&env_dir).is_ok() {
                    let dev = env_dir.join("dev.json");
                    if !dev.exists() {
                        let _ = std::fs::write(&dev, "{}\n");
                    }
                    initial = Some(brutus);
                }
            }
        }
        if let Some(p) = initial {
            open_collection_inner(&mut inner, p);
        }
        AppState { inner: Mutex::new(inner) }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>, String> {
        self.inner.lock().map_err(|e| e.to_string())
    }
}

#[cfg(not(any(mobile, target_os = "android", target_os = "ios")))]
async fn pick_folder_blocking(title: String) -> Result<Option<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        rfd::FileDialog::new().set_title(&title).pick_folder()
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(any(mobile, target_os = "android", target_os = "ios"))]
async fn pick_folder_blocking(_title: String) -> Result<Option<PathBuf>, String> {
    Ok(None)
}

#[cfg(not(any(mobile, target_os = "android", target_os = "ios")))]
async fn pick_file_blocking(
    title: String,
    filters: Vec<(String, Vec<String>)>,
) -> Result<Option<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut d = rfd::FileDialog::new().set_title(&title);
        for (name, exts) in &filters {
            d = d.add_filter(name, exts);
        }
        d.pick_file()
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(any(mobile, target_os = "android", target_os = "ios"))]
async fn pick_file_blocking(
    _title: String,
    _filters: Vec<(String, Vec<String>)>,
) -> Result<Option<PathBuf>, String> {
    Ok(None)
}

#[tauri::command]
pub async fn init(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let inner = state.lock()?;
    Ok(snapshot_value(&inner))
}

#[tauri::command]
pub async fn open_collection(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    match pick_folder_blocking("Open collection folder".into()).await? {
        Some(p) => {
            let mut inner = state.lock()?;
            open_collection_inner(&mut inner, p);
            Ok(snapshot_value(&inner))
        }
        None => {
            let inner = state.lock()?;
            Ok(snapshot_value(&inner))
        }
    }
}

#[tauri::command]
pub async fn init_project_here(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let folder = match pick_folder_blocking(
        "Choose your PROJECT folder — Brutus creates a 'brutus' folder inside it".into(),
    )
    .await?
    {
        Some(p) => p,
        None if cfg!(any(mobile, target_os = "android", target_os = "ios")) => {
            let dir = { state.lock()?.data_dir.clone() };
            match dir {
                Some(d) => d,
                None => {
                    let inner = state.lock()?;
                    return Ok(snapshot_value(&inner));
                }
            }
        }
        None => {
            let inner = state.lock()?;
            return Ok(snapshot_value(&inner));
        }
    };
    let brutus_dir = folder.join("brutus");
    let env_dir = brutus_dir.join("environments");
    std::fs::create_dir_all(&env_dir).map_err(|e| e.to_string())?;
    let dev = env_dir.join("dev.json");
    if !dev.exists() {
        let _ = std::fs::write(&dev, "{}\n");
    }
    let git_note = if git_out(&folder, &["rev-parse", "--show-toplevel"]).is_some() {
        "using your existing Git repository".to_string()
    } else {
        match quiet_command("git").arg("-C").arg(&folder).arg("init").output() {
            Ok(o) if o.status.success() => "initialized a new Git repository here".into(),
            Ok(o) => format!("git init failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
            Err(e) => format!("git not found ({e}); run `git init` yourself"),
        }
    };
    let mut inner = state.lock()?;
    open_collection_inner(&mut inner, brutus_dir);
    let mut v = snapshot_value(&inner);
    v["message"] = serde_json::json!(format!(
        "Brutus project ready in {} — {git_note}",
        folder.display()
    ));
    Ok(v)
}

#[tauri::command]
pub async fn refresh(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    if let Some(col) = inner.collection.clone() {
        inner.entries = scan_entries(&col);
        inner.envs = scan_envs_list(&col);
    }
    refresh_git(&mut inner);
    Ok(snapshot_value(&inner))
}

#[tauri::command]
pub async fn set_env(state: tauri::State<'_, AppState>, name: String) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    inner.active_env = name;
    if let Some(col) = inner.collection.clone() {
        inner.env_vars = load_env_map(&col, &inner.active_env.clone());
    }
    Ok(serde_json::json!({"activeEnv": inner.active_env, "envVars": merged_vars(&inner)}))
}

#[tauri::command]
pub async fn save_env(
    state: tauri::State<'_, AppState>,
    name: String,
    vars: BTreeMap<String, String>,
) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    let Some(col) = inner.collection.clone() else {
        return Err("Open a collection first".into());
    };
    let env_name = slugify(&name);
    let dir = col.join("environments");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&vars).unwrap_or_default();
    std::fs::write(dir.join(format!("{env_name}.json")), format!("{text}\n"))
        .map_err(|e| e.to_string())?;
    if env_name == "globals" {
        inner.globals = vars;
    } else {
        if env_name == inner.active_env {
            inner.env_vars = vars;
        }
        inner.envs = scan_envs_list(&col);
    }
    Ok(serde_json::json!({"envs": inner.envs, "envVars": merged_vars(&inner), "globals": inner.globals}))
}

#[tauri::command]
pub async fn duplicate_env(
    state: tauri::State<'_, AppState>,
    from: String,
    to: String,
) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    let Some(col) = inner.collection.clone() else {
        return Err("Open a collection first".into());
    };
    let dest = col.join("environments").join(format!("{}.json", slugify(&to)));
    if dest.exists() {
        return Err(format!("Environment '{}' already exists", slugify(&to)));
    }
    let src = col.join("environments").join(format!("{from}.json"));
    std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
    inner.envs = scan_envs_list(&col);
    Ok(serde_json::json!({"envs": inner.envs}))
}

#[tauri::command]
pub async fn load_request(path: String) -> Result<serde_json::Value, String> {
    let s = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut r: RequestFile =
        serde_json::from_str(&s).map_err(|e| format!("Could not parse request file: {e}"))?;
    if r.method.is_empty() {
        r.method = "GET".into();
    }
    if r.body_kind.is_empty() {
        r.body_kind = "none".into();
    }
    serde_json::to_value(&r).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_request(
    state: tauri::State<'_, AppState>,
    current_path: Option<String>,
    req: RequestFile,
) -> Result<serde_json::Value, String> {
    let (dir, cur) = {
        let inner = state.lock()?;
        let cur = current_path.map(PathBuf::from);
        let dir = cur
            .as_ref()
            .and_then(|p| p.parent().map(|x| x.to_path_buf()))
            .or_else(|| inner.collection.clone())
            .unwrap_or_else(|| PathBuf::from("."));
        (dir, cur)
    };
    let mut req = req;
    if req.name.trim().is_empty() {
        req.name = cur
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("untitled")
            .to_string();
    }
    let mut dest = dir.join(format!("{}.json", slugify(&req.name)));
    if Some(&dest) != cur.as_ref() && dest.exists() {
        let mut i = 2;
        loop {
            let cand = dir.join(format!("{}-{}.json", slugify(&req.name), i));
            if Some(&cand) == cur.as_ref() || !cand.exists() {
                dest = cand;
                break;
            }
            i += 1;
        }
    }
    let text = serde_json::to_string_pretty(&req).unwrap_or_default();
    std::fs::write(&dest, format!("{text}\n")).map_err(|e| e.to_string())?;
    if Some(&dest) != cur.as_ref() {
        if let Some(old) = &cur {
            let _ = std::fs::remove_file(old);
        }
    }
    {
        let mut inner = state.lock()?;
        if let Some(col) = inner.collection.clone() {
            inner.entries = scan_entries(&col);
        }
    }
    Ok(serde_json::json!({"path": dest.to_string_lossy()}))
}

#[tauri::command]
pub async fn new_request(
    state: tauri::State<'_, AppState>,
    folder: Option<String>,
) -> Result<serde_json::Value, String> {
    let (col, dest, req) = {
        let inner = state.lock()?;
        let Some(col) = inner.collection.clone() else {
            return Err("Open a collection first".into());
        };
        let dir = match &folder {
            Some(f) if !f.is_empty() => col.join(f),
            _ => col.clone(),
        };
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut dest = dir.join("untitled.json");
        let mut i = 2;
        while dest.exists() {
            dest = dir.join(format!("untitled-{i}.json"));
            i += 1;
        }
        let req = RequestFile {
            name: "Untitled".into(),
            method: "GET".into(),
            url: "https://".into(),
            body_kind: "none".into(),
            tests: vec![Test {
                kind: "status".into(),
                target: String::new(),
                value: "200".into(),
            }],
            ..Default::default()
        };
        (col, dest, req)
    };
    let text = serde_json::to_string_pretty(&req).unwrap_or_default();
    std::fs::write(&dest, format!("{text}\n")).map_err(|e| e.to_string())?;
    {
        let mut inner = state.lock()?;
        inner.entries = scan_entries(&col);
    }
    Ok(serde_json::json!({
        "path": dest.to_string_lossy(),
        "req": serde_json::to_value(&req).unwrap_or(serde_json::json!({})),
    }))
}

#[tauri::command]
pub async fn delete_request(state: tauri::State<'_, AppState>, path: String) -> Result<serde_json::Value, String> {
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    let mut inner = state.lock()?;
    if let Some(col) = inner.collection.clone() {
        inner.entries = scan_entries(&col);
    }
    Ok(serde_json::json!({"ok": true}))
}

fn outcome_value(out: &ExecOutcome, env_vars: &BTreeMap<String, String>) -> serde_json::Value {
    serde_json::json!({
        "resp": {
            "status": out.resp.status,
            "headers": out.resp.headers,
            "body": out.resp.body,
            "bodyB64": b64_encode(&out.resp.bytes),
            "ms": out.resp.ms,
        },
        "tests": out.tests.iter().map(|t| serde_json::json!({
            "label": t.label, "pass": t.pass, "actual": t.actual
        })).collect::<Vec<_>>(),
        "extracted": out.extracted.iter().map(|(k, v, s)| serde_json::json!([k, v, s])).collect::<Vec<_>>(),
        "envVars": env_vars,
    })
}

#[tauri::command]
pub async fn send_request(
    state: tauri::State<'_, AppState>,
    req: RequestFile,
) -> Result<serde_json::Value, String> {
    let (vars0, settings) = {
        let inner = state.lock()?;
        (merged_vars(&inner), inner.settings.clone())
    };
    let req_clone = req.clone();
    let (result, _vars_after) = tauri::async_runtime::spawn_blocking(move || {
        let mut vars = vars0;
        let r = execute(&req_clone, &mut vars, &settings);
        (r, vars)
    })
    .await
    .map_err(|e| e.to_string())?;
    match result {
        Ok(out) => {
            let mut inner = state.lock()?;
            apply_extracted_inner(&mut inner, &out.extracted);
            push_history_inner(&mut inner, &req, "", out.resp.status, out.resp.ms, &out.resp.body);
            let merged = merged_vars(&inner);
            Ok(outcome_value(&out, &merged))
        }
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn run_all(
    state: tauri::State<'_, AppState>,
    folder: Option<String>,
) -> Result<serde_json::Value, String> {
    let (targets, vars0, settings) = {
        let inner = state.lock()?;
        let Some(_col) = inner.collection.clone() else {
            return Err("Open a collection first".into());
        };
        let targets: Vec<PathBuf> = inner
            .entries
            .iter()
            .filter(|e| match &folder {
                None => true,
                Some(f) if f.is_empty() => true,
                Some(f) => {
                    e.rel == *f || e.rel.starts_with(&format!("{f}/"))
                }
            })
            .map(|e| e.path.clone())
            .collect();
        (targets, merged_vars(&inner), inner.settings.clone())
    };
    let col_for_thread = {
        let inner = state.lock()?;
        inner.collection.clone().unwrap_or_default()
    };
    let (results, vars_after, extracted_all) =
        tauri::async_runtime::spawn_blocking(move || {
            let mut vars = vars0;
            let mut results: Vec<RunResult> = Vec::new();
            let mut extracted_all: Vec<(String, String, bool)> = Vec::new();
            for p in targets {
                let rel = p.strip_prefix(&col_for_thread).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("request").to_string();
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                match serde_json::from_str::<RequestFile>(&text) {
                    Ok(req) => {
                        let name = if req.name.trim().is_empty() { stem.clone() } else { req.name.clone() };
                        match execute(&req, &mut vars, &settings) {
                            Ok(out) => {
                                let passed = out.tests.iter().filter(|t| t.pass).count();
                                let failed = out.tests.len() - passed;
                                extracted_all.extend(out.extracted.iter().cloned());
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
            (results, vars, extracted_all)
        })
        .await
        .map_err(|e| e.to_string())?;
    let _ = vars_after;
    let mut tests_passed = 0usize;
    let mut tests_failed = 0usize;
    {
        let mut inner = state.lock()?;
        apply_extracted_inner(&mut inner, &extracted_all);
        for r in &results {
            tests_passed += r.passed;
            tests_failed += r.failed;
            // History entries for run-all (name/url from result row is enough for Recent).
            let req = RequestFile {
                name: r.name.clone(),
                method: String::new(),
                url: r.rel.clone(),
                ..Default::default()
            };
            push_history_inner(&mut inner, &req, "", r.status, r.ms, "");
        }
    }
    Ok(serde_json::json!({
        "results": results.iter().map(|r| serde_json::json!({
            "name": r.name, "rel": r.rel, "status": r.status, "ms": r.ms,
            "passed": r.passed, "failed": r.failed, "error": r.error,
        })).collect::<Vec<_>>(),
        "testsPassed": tests_passed,
        "testsFailed": tests_failed,
    }))
}

#[tauri::command]
pub async fn git_commit(
    state: tauri::State<'_, AppState>,
    message: String,
) -> Result<serde_json::Value, String> {
    let col = {
        let inner = state.lock()?;
        inner.collection.clone().ok_or("Open a collection first")?
    };
    let msg_out = tauri::async_runtime::spawn_blocking(move || -> String {
        let add = quiet_command("git").arg("-C").arg(&col).args(["add", "-A"]).output();
        match add {
            Ok(o) if o.status.success() => {}
            Ok(o) => return String::from_utf8_lossy(&o.stderr).trim().to_string(),
            Err(e) => return format!("Could not run git: {e}"),
        }
        let msg = if message.trim().is_empty() {
            "Update requests".to_string()
        } else {
            message.trim().to_string()
        };
        match quiet_command("git").arg("-C").arg(&col).args(["commit", "-m", &msg]).output() {
            Ok(o) => {
                let mut text = String::from_utf8_lossy(&o.stdout).to_string();
                text.push_str(&String::from_utf8_lossy(&o.stderr));
                let first: Vec<&str> = text.lines().take(3).collect();
                if first.is_empty() { "Git commit done".into() } else { first.join(" | ") }
            }
            Err(e) => format!("Could not run git: {e}"),
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    let mut inner = state.lock()?;
    refresh_git(&mut inner);
    Ok(serde_json::json!({
        "message": msg_out,
        "git": {"branch": inner.git_branch, "dirty": inner.git_dirty, "ok": inner.git_ok},
    }))
}

#[tauri::command]
pub async fn export_postman(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let (col, entries) = {
        let inner = state.lock()?;
        let Some(col) = inner.collection.clone() else {
            return Err("Open a collection first".into());
        };
        (col, inner.entries.clone())
    };
    let picked = pick_file_blocking(
        "Export Postman collection".into(),
        vec![],
    )
    .await;
    let _ = picked;
    // Save dialog (rfd save_file needs its own blocking call).
    #[cfg(not(any(mobile, target_os = "android", target_os = "ios")))]
    let path_opt = tauri::async_runtime::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("Export Postman collection")
            .set_file_name("brutus-postman-collection.json")
            .add_filter("JSON", &["json"])
            .save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    #[cfg(any(mobile, target_os = "android", target_os = "ios"))]
    let path_opt: Option<PathBuf> = Some(col.join("brutus-postman-collection.json"));
    let Some(path) = path_opt else {
        return Ok(serde_json::json!({"cancelled": true}));
    };
    let text = build_postman_collection(&col, &entries);
    std::fs::write(&path, format!("{text}\n")).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({"path": path.to_string_lossy()}))
}

#[tauri::command]
pub async fn import_pick_file(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let Some(p) = pick_file_blocking(
        "Import OpenAPI / Postman / cURL file".into(),
        vec![("Spec or cURL".into(), vec!["json".into(), "yaml".into(), "yml".into(), "txt".into(), "curl".into()])],
    )
    .await?
    else {
        return Ok(serde_json::json!({"cancelled": true}));
    };
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
    if ext == "yaml" || ext == "yml" || text.contains("\"openapi\"") || text.contains("\"swagger\"") {
        let mut inner = state.lock()?;
        let msg = import_content_inner(&mut inner, &text)?;
        let snap = snapshot_value(&inner);
        return Ok(serde_json::json!({"kind": "imported", "message": msg, "snapshot": snap}));
    }
    if ext == "json" {
        match import_postman_collection(&text) {
            Ok(list) => {
                let mut inner = state.lock()?;
                let mut n = 0;
                for (folder, req) in &list {
                    if write_imported_inner(&mut inner, req, folder).is_some() {
                        n += 1;
                    }
                }
                if let Some(col) = inner.collection.clone() {
                    inner.entries = scan_entries(&col);
                }
                let snap = snapshot_value(&inner);
                return Ok(serde_json::json!({
                    "kind": "imported",
                    "message": format!("Imported {n} request(s) from Postman collection"),
                    "snapshot": snap,
                }));
            }
            Err(_) => {
                // Fall through to content routing (OpenAPI etc.).
                let mut inner = state.lock()?;
                let msg = import_content_inner(&mut inner, &text)?;
                let snap = snapshot_value(&inner);
                return Ok(serde_json::json!({"kind": "imported", "message": msg, "snapshot": snap}));
            }
        }
    }
    Ok(serde_json::json!({"kind": "curlText", "text": text}))
}

#[tauri::command]
pub async fn import_curl_text(
    state: tauri::State<'_, AppState>,
    text: String,
) -> Result<serde_json::Value, String> {
    let req = parse_curl(&text)?;
    let mut inner = state.lock()?;
    let dest = write_imported_inner(&mut inner, &req, "")
        .ok_or("Open a collection first (or could not write the request)")?;
    if let Some(col) = inner.collection.clone() {
        inner.entries = scan_entries(&col);
    }
    Ok(serde_json::json!({
        "path": dest.to_string_lossy(),
        "req": serde_json::to_value(&req).unwrap_or(serde_json::json!({})),
    }))
}

#[tauri::command]
pub async fn import_bruno(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let Some(root) = pick_folder_blocking("Import Bruno collection folder".into()).await? else {
        return Ok(serde_json::json!({"cancelled": true}));
    };
    let mut inner = state.lock()?;
    if inner.collection.is_none() {
        return Err("Open a collection first".into());
    }
    let mut files = Vec::new();
    collect_bru(&root, &mut files);
    files.sort();
    let mut n = 0;
    for p in &files {
        let Ok(text) = std::fs::read_to_string(p) else { continue };
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("request").to_string();
        let req = parse_bru(&text, &stem);
        let subdir = p
            .parent()
            .and_then(|par| par.strip_prefix(&root).ok())
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if write_imported_inner(&mut inner, &req, &subdir).is_some() {
            n += 1;
        }
    }
    let mut env_count = 0;
    if let Some(col) = inner.collection.clone() {
        let env_src = root.join("environments");
        if let Ok(rd) = std::fs::read_dir(&env_src) {
            let env_dir = col.join("environments");
            let _ = std::fs::create_dir_all(&env_dir);
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("bru") {
                    continue;
                }
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("env").to_string();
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
        inner.entries = scan_entries(&col);
        inner.envs = scan_envs_list(&col);
    }
    let suffix = if env_count > 0 {
        format!(" and {env_count} environment(s)")
    } else {
        String::new()
    };
    let snap = snapshot_value(&inner);
    Ok(serde_json::json!({
        "kind": "imported",
        "message": format!("Imported {n} Bruno request(s){suffix}"),
        "snapshot": snap,
    }))
}

#[tauri::command]
pub async fn fetch_spec(state: tauri::State<'_, AppState>, url: String) -> Result<serde_json::Value, String> {
    let content = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let resp = reqwest::blocking::get(&url).map_err(|e| e.to_string())?;
        resp.text().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    let mut inner = state.lock()?;
    let msg = import_content_inner(&mut inner, &content)?;
    let snap = snapshot_value(&inner);
    Ok(serde_json::json!({"kind": "imported", "message": msg, "snapshot": snap}))
}

#[tauri::command]
pub async fn introspect(
    state: tauri::State<'_, AppState>,
    req: RequestFile,
) -> Result<serde_json::Value, String> {
    let (vars0, settings) = {
        let inner = state.lock()?;
        (merged_vars(&inner), inner.settings.clone())
    };
    let mut treq = req.clone();
    treq.body_kind = "raw".into();
    treq.body = INTRO_QUERY.into();
    treq.graphql_query.clear();
    treq.graphql_variables.clear();
    treq.tests.clear();
    treq.extractors.clear();
    let resp = tauri::async_runtime::spawn_blocking(move || -> Result<ResponseData, String> {
        let wire = wire_for(&treq, &vars0)?;
        let Wire { method, url, headers, body_kind, body, form, files, proxy, identity } = wire;
        do_send(&method, &url, headers, &body_kind, &body, form, files, &proxy, identity, &settings)
    })
    .await
    .map_err(|e| e.to_string())??;
    let fields = schema_field_names(&resp.body);
    Ok(serde_json::json!({
        "fields": fields,
        "resp": {"status": resp.status, "headers": resp.headers, "body": resp.body, "ms": resp.ms},
    }))
}

#[tauri::command]
pub async fn snippet(
    state: tauri::State<'_, AppState>,
    req: RequestFile,
    kind: String,
) -> Result<String, String> {
    let vars = {
        let inner = state.lock()?;
        merged_vars(&inner)
    };
    let wire = wire_for(&req, &vars)?;
    Ok(match kind.as_str() {
        "fetch" => snippet_fetch(&wire),
        "python" => snippet_python(&wire),
        "go" => snippet_go(&wire),
        "axios" => snippet_axios(&wire),
        _ => to_curl(&wire),
    })
}

#[tauri::command]
pub fn golden_diff(expected: String, actual: String) -> Vec<serde_json::Value> {
    line_diff(&expected, &actual)
        .into_iter()
        .map(|(sign, line)| serde_json::json!([sign.to_string(), line]))
        .collect()
}

#[tauri::command]
pub async fn pick_upload_file() -> Result<Option<String>, String> {
    let p = pick_file_blocking("Choose upload file".into(), vec![]).await?;
    Ok(p.map(|x| x.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn start_mock(
    state: tauri::State<'_, AppState>,
    name: String,
    body: String,
) -> Result<serde_json::Value, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let calls = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let calls_t = calls.clone();
    let stop_t = stop.clone();
    let body_t = body.clone();
    std::thread::spawn(move || {
        while !stop_t.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    calls_t.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
                    let mut buf = vec![0u8; 8192];
                    let _ = stream.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body_t.len(),
                        body_t
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => break,
            }
        }
    });
    let id = format!("mock-{port}-{name}");
    let mock = Mock {
        id: id.clone(),
        name: name.clone(),
        port,
        calls,
        stop,
        body,
    };
    let mut inner = state.lock()?;
    inner.mocks.insert(id.clone(), mock);
    Ok(serde_json::json!({
        "id": id,
        "name": name,
        "url": format!("http://127.0.0.1:{port}"),
        "calls": 0,
    }))
}

#[tauri::command]
pub async fn stop_mock(state: tauri::State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    if let Some(m) = inner.mocks.remove(&id) {
        m.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", m.port));
        Ok(serde_json::json!({"stopped": true}))
    } else {
        Ok(serde_json::json!({"stopped": false}))
    }
}

#[tauri::command]
pub async fn list_mocks(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let inner = state.lock()?;
    let list: Vec<serde_json::Value> = inner
        .mocks
        .values()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "name": m.name,
                "url": format!("http://127.0.0.1:{}", m.port),
                "calls": m.calls.load(Ordering::SeqCst),
                "body": m.body,
            })
        })
        .collect();
    Ok(serde_json::json!({"mocks": list}))
}

#[tauri::command]
pub async fn get_settings(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let inner = state.lock()?;
    Ok(serde_json::to_value(&inner.settings).unwrap_or(serde_json::json!({})))
}

#[tauri::command]
pub async fn save_settings(
    state: tauri::State<'_, AppState>,
    settings: Settings,
) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    inner.settings = settings;
    save_settings_file(&inner.settings.clone());
    Ok(serde_json::json!({"ok": true}))
}

#[tauri::command]
pub async fn delete_workspace(
    state: tauri::State<'_, AppState>,
    confirm: String,
) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    let Some(col) = inner.collection.clone() else {
        return Err("No collection open".into());
    };
    let cname = col
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if confirm != cname {
        return Err(format!("Type '{cname}' to confirm deletion"));
    }
    for m in inner.mocks.values() {
        m.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", m.port));
    }
    inner.mocks.clear();
    std::fs::remove_dir_all(&col).map_err(|e| e.to_string())?;
    inner.collection = None;
    inner.entries.clear();
    inner.envs.clear();
    inner.active_env.clear();
    inner.env_vars.clear();
    inner.globals.clear();
    inner.history.clear();
    save_history_file(&[]);
    let cfg = Config { collection: String::new() };
    if let Ok(s) = serde_json::to_string(&cfg) {
        let _ = std::fs::write(config_path(), s);
    }
    Ok(snapshot_value(&inner))
}

#[tauri::command]
pub async fn duplicate_request(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<serde_json::Value, String> {
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut req: RequestFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let base = if req.name.trim().is_empty() {
        Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("request")
            .to_string()
    } else {
        req.name.clone()
    };
    req.name = format!("{base} copy");
    let mut inner = state.lock()?;
    let dest = write_imported_inner(&mut inner, &req, "")
        .ok_or("Open a collection first (or could not write the copy)")?;
    if let Some(col) = inner.collection.clone() {
        inner.entries = scan_entries(&col);
    }
    Ok(serde_json::json!({"path": dest.to_string_lossy()}))
}

#[tauri::command]
pub async fn reveal_path(path: String) -> Result<serde_json::Value, String> {
    #[cfg(windows)]
    {
        Command::new("explorer.exe")
            .args(["/select,", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-R", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        let dir = Path::new(&path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| ".".into());
        Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(serde_json::json!({"ok": true}))
}

#[tauri::command]
pub async fn delete_env(state: tauri::State<'_, AppState>, name: String) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    let Some(col) = inner.collection.clone() else {
        return Err("Open a collection first".into());
    };
    let slug = slugify(&name);
    let p = col.join("environments").join(format!("{slug}.json"));
    if !p.exists() {
        return Err(format!("Environment '{slug}' not found"));
    }
    std::fs::remove_file(&p).map_err(|e| e.to_string())?;
    if slug == "globals" {
        inner.globals.clear();
    }
    if slug == inner.active_env {
        inner.active_env.clear();
        inner.env_vars.clear();
    }
    inner.envs = scan_envs_list(&col);
    Ok(serde_json::json!({
        "envs": inner.envs,
        "activeEnv": inner.active_env,
        "envVars": merged_vars(&inner),
    }))
}

#[tauri::command]
pub async fn get_env_vars(state: tauri::State<'_, AppState>, name: String) -> Result<serde_json::Value, String> {
    let inner = state.lock()?;
    let Some(col) = inner.collection.clone() else {
        return Err("Open a collection first".into());
    };
    Ok(serde_json::json!({"vars": load_env_map(&col, &name)}))
}

#[tauri::command]
pub fn validate_curl(text: String) -> Result<serde_json::Value, String> {
    match parse_curl(&text) {
        Ok(req) => {
            let has_bearer = req.auth_kind == "bearer"
                || req.headers.iter().any(|h| h.key.eq_ignore_ascii_case("authorization"));
            let note = if has_bearer {
                " with Bearer Auth header"
            } else if req.auth_kind == "basic" {
                " with Basic Auth"
            } else if req.auth_kind == "api_key" {
                " with API key header"
            } else {
                ""
            };
            Ok(serde_json::json!({
                "valid": true,
                "message": format!("Valid cURL — Detected {} request{} ({} header(s))", req.method, note, req.headers.len()),
            }))
        }
        Err(e) => Ok(serde_json::json!({"valid": false, "message": e})),
    }
}

/// Release tag baked in at build time by CI (falls back to "dev" locally).
pub const CURRENT_TAG: &str = match option_env!("BRUTUS_RELEASE_TAG") {
    Some(v) => v,
    None => "dev",
};

#[tauri::command]
pub async fn check_update() -> Result<serde_json::Value, String> {
    let current = CURRENT_TAG.to_string();
    let body = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        let resp = client
            .get("https://api.github.com/repos/TheGamingGod85/Brutus/releases/latest")
            .header("User-Agent", "Brutus-Updater")
            .header("Accept", "application/vnd.github+json")
            .send()
            .map_err(|e| e.to_string())?;
        resp.text().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let latest = v["tag_name"].as_str().unwrap_or("").to_string();
    let html = v["html_url"].as_str().unwrap_or("").to_string();
    let want = if cfg!(target_os = "android") {
        "android"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let mut asset_url = String::new();
    if let Some(assets) = v["assets"].as_array() {
        for a in assets {
            let name = a["name"].as_str().unwrap_or("");
            let lname = name.to_lowercase();
            let matches = if want == "android" {
                lname.contains("android") && lname.ends_with(".apk")
            } else {
                lname.contains("desktop") && lname.contains(want)
            };
            if matches {
                asset_url = a["browser_download_url"].as_str().unwrap_or("").to_string();
                break;
            }
        }
    }
    Ok(serde_json::json!({
        "current": current,
        "latest": latest,
        "htmlUrl": html,
        "assetUrl": asset_url,
        "isNew": !latest.is_empty() && latest != current,
    }))
}

#[tauri::command]
pub async fn open_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") {
        return Err("Only GitHub release URLs can be opened".into());
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn clear_history(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let mut inner = state.lock()?;
    inner.history.clear();
    save_history_file(&[]);
    Ok(serde_json::json!({"ok": true}))
}

#[tauri::command]
pub async fn history_curl(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    let vars = {
        let inner = state.lock()?;
        merged_vars(&inner)
    };
    let s = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let req: RequestFile = serde_json::from_str(&s).map_err(|e| e.to_string())?;
    let wire = wire_for(&req, &vars)?;
    Ok(to_curl(&wire))
}

// ---------- MCP server (stdio JSON-RPC, for AI agents) ----------

fn mcp_tool(
    name: &str,
    desc: &str,
    properties: serde_json::Value,
    required: Vec<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "name": name,
        "description": desc,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

fn mcp_tools() -> Vec<serde_json::Value> {
    let s = serde_json::json!({"type": "string"});
    let req_schema = serde_json::json!({
        "type": "object",
        "description": "A Brutus request object (same shape as the JSON files in a collection).",
    });
    vec![
        mcp_tool("list_requests", "List all requests in the currently open Brutus collection.", serde_json::json!({}), vec![]),
        mcp_tool("search_requests", "Search requests by name, path, method or URL text.", serde_json::json!({"query": s}), vec!["query"]),
        mcp_tool("get_request", "Load one request by absolute path, collection-relative path, or name.", serde_json::json!({"path": s}), vec!["path"]),
        mcp_tool("create_request", "Create a new request in the collection from a request object.", serde_json::json!({"req": req_schema, "folder": s}), vec!["req"]),
        mcp_tool("update_request", "Overwrite an existing request file (renames the file if the name slug changes).", serde_json::json!({"path": s, "req": req_schema}), vec!["path", "req"]),
        mcp_tool("delete_request", "Delete a request file (recoverable from Git if committed).", serde_json::json!({"path": s}), vec!["path"]),
        mcp_tool("send_request", "Send a request (by collection path, or an ad-hoc req object) and return the response plus test results. Extractors update environment variables.", serde_json::json!({"path": s, "req": req_schema}), vec![]),
        mcp_tool("run_all", "Run every request in the collection (optionally only one folder) sequentially; returns per-request status and test counts.", serde_json::json!({"folder": s}), vec![]),
        mcp_tool("list_environments", "List environment names, the active environment, its merged variables, and globals.", serde_json::json!({}), vec![]),
        mcp_tool("get_environment", "Get the variables of one environment (name) as a map. Use 'globals' for globals.", serde_json::json!({"name": s}), vec!["name"]),
        mcp_tool("set_environment", "Switch the active environment (empty string for none).", serde_json::json!({"name": s}), vec!["name"]),
        mcp_tool("set_environment_var", "Set one variable in an environment file (creates it if needed) and persist it.", serde_json::json!({"name": s, "key": s, "value": s}), vec!["name", "key", "value"]),
        mcp_tool("list_history", "Most recent sends (newest first).", serde_json::json!({"limit": {"type": "integer"}}), vec![]),
        mcp_tool("open_collection", "Open a collection folder (sets the working collection for subsequent calls).", serde_json::json!({"path": s}), vec!["path"]),
        mcp_tool("export_postman", "Export the collection to a Postman Collection v2.1 file (default: <collection>/brutus-postman-collection.json).", serde_json::json!({"path": s}), vec![]),
        mcp_tool("import_curl", "Import a cURL command as a new request.", serde_json::json!({"text": s}), vec!["text"]),
        mcp_tool("import_file", "Import a Postman collection JSON, OpenAPI/Swagger file, .bru file, or cURL text file by absolute path.", serde_json::json!({"path": s}), vec!["path"]),
        mcp_tool("import_bruno", "Import a whole Bruno collection folder.", serde_json::json!({"path": s}), vec!["path"]),
        mcp_tool("snippet", "Render a request as a code snippet: curl, fetch, python, go, or axios (variables substituted from the active environment).", serde_json::json!({"path": s, "req": req_schema, "kind": s}), vec!["kind"]),
    ]
}

fn mcp_resolve_entry(inner: &Inner, reference: &str) -> Result<Entry, String> {
    if let Ok(p) = std::fs::canonicalize(reference) {
        let _ = p;
    }
    inner
        .entries
        .iter()
        .find(|e| {
            e.path.to_string_lossy() == reference
                || e.rel == reference
                || e.name == reference
                || e.path.file_stem().and_then(|s| s.to_str()) == Some(reference)
        })
        .cloned()
        .ok_or_else(|| format!("Request not found: {reference}"))
}

fn mcp_load_req(path: &Path) -> Result<RequestFile, String> {
    let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut r: RequestFile = serde_json::from_str(&s).map_err(|e| e.to_string())?;
    if r.method.is_empty() {
        r.method = "GET".into();
    }
    if r.body_kind.is_empty() {
        r.body_kind = "none".into();
    }
    Ok(r)
}

fn mcp_save_req(
    inner: &mut Inner,
    current: Option<PathBuf>,
    req: &RequestFile,
) -> Result<PathBuf, String> {
    let dir = current
        .as_ref()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()))
        .or_else(|| inner.collection.clone())
        .ok_or("Open a collection first")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut r = req.clone();
    if r.name.trim().is_empty() {
        r.name = current
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("untitled")
            .to_string();
    }
    let mut dest = dir.join(format!("{}.json", slugify(&r.name)));
    if Some(&dest) != current.as_ref() && dest.exists() {
        let mut i = 2;
        loop {
            let cand = dir.join(format!("{}-{}.json", slugify(&r.name), i));
            if Some(&cand) == current.as_ref() || !cand.exists() {
                dest = cand;
                break;
            }
            i += 1;
        }
    }
    let text = serde_json::to_string_pretty(&r).unwrap_or_default();
    std::fs::write(&dest, format!("{text}\n")).map_err(|e| e.to_string())?;
    if Some(&dest) != current.as_ref() {
        if let Some(old) = &current {
            let _ = std::fs::remove_file(old);
        }
    }
    if let Some(col) = inner.collection.clone() {
        inner.entries = scan_entries(&col);
    }
    Ok(dest)
}

fn mcp_exec(state: &AppState, req: &RequestFile, history_path: &str) -> Result<ExecOutcome, String> {
    let (mut vars, settings) = {
        let inner = state.lock()?;
        (merged_vars(&inner), inner.settings.clone())
    };
    let out = execute(req, &mut vars, &settings)?;
    let mut inner = state.lock()?;
    apply_extracted_inner(&mut inner, &out.extracted);
    push_history_inner(&mut inner, req, history_path, out.resp.status, out.resp.ms, &out.resp.body);
    Ok(out)
}

fn mcp_call(state: &AppState, params: &serde_json::Value) -> Result<serde_json::Value, String> {
    let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(serde_json::json!({}));
    let arg_str = |k: &str| -> String {
        args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
    };
    let arg_req = |a: &serde_json::Value| -> Result<RequestFile, String> {
        let v = a.get("req").ok_or("missing 'req' object")?;
        serde_json::from_value(v.clone()).map_err(|e| e.to_string())
    };
    let result: Result<serde_json::Value, String> = (|| {
        match name {
            "list_requests" => {
                let inner = state.lock()?;
                Ok(serde_json::json!({
                    "collection": inner.collection.as_ref().map(|p| p.to_string_lossy().to_string()),
                    "requests": inner.entries.iter().map(|e| serde_json::json!({
                        "path": e.path.to_string_lossy(), "rel": e.rel, "method": e.method, "name": e.name,
                    })).collect::<Vec<_>>(),
                }))
            }
            "search_requests" => {
                let q = arg_str("query").to_lowercase();
                let inner = state.lock()?;
                let mut hits = Vec::new();
                let col = inner.collection.clone();
                drop(inner);
                let entries = {
                    let inner = state.lock()?;
                    inner.entries.clone()
                };
                for e in &entries {
                    let text = std::fs::read_to_string(&e.path).unwrap_or_default().to_lowercase();
                    if e.name.to_lowercase().contains(&q) || e.rel.to_lowercase().contains(&q) || text.contains(&q) {
                        hits.push(serde_json::json!({
                            "path": e.path.to_string_lossy(), "rel": e.rel, "method": e.method, "name": e.name,
                        }));
                    }
                }
                let _ = col;
                Ok(serde_json::json!({"results": hits}))
            }
            "get_request" => {
                let reference = arg_str("path");
                let path = {
                    let inner = state.lock()?;
                    mcp_resolve_entry(&inner, &reference)?.path
                };
                let req = mcp_load_req(&path)?;
                Ok(serde_json::json!({
                    "path": path.to_string_lossy(),
                    "req": serde_json::to_value(&req).unwrap_or(serde_json::json!({})),
                }))
            }
            "create_request" => {
                let req = arg_req(&args)?;
                let folder = arg_str("folder");
                let mut inner = state.lock()?;
                let dest = write_imported_inner(&mut inner, &req, &folder)
                    .ok_or("Open a collection first (or could not write the request)")?;
                Ok(serde_json::json!({"path": dest.to_string_lossy()}))
            }
            "update_request" => {
                let reference = arg_str("path");
                let req = arg_req(&args)?;
                let mut inner = state.lock()?;
                let entry = mcp_resolve_entry(&inner, &reference)?;
                let dest = mcp_save_req(&mut inner, Some(entry.path.clone()), &req)?;
                Ok(serde_json::json!({"path": dest.to_string_lossy()}))
            }
            "delete_request" => {
                let reference = arg_str("path");
                let path = {
                    let inner = state.lock()?;
                    mcp_resolve_entry(&inner, &reference)?.path
                };
                std::fs::remove_file(&path).map_err(|e| e.to_string())?;
                let mut inner = state.lock()?;
                if let Some(col) = inner.collection.clone() {
                    inner.entries = scan_entries(&col);
                }
                Ok(serde_json::json!({"deleted": path.to_string_lossy()}))
            }
            "send_request" => {
                let (req, hist_path) = if args.get("req").is_some() {
                    (arg_req(&args)?, String::new())
                } else {
                    let reference = arg_str("path");
                    let entry = {
                        let inner = state.lock()?;
                        mcp_resolve_entry(&inner, &reference)?
                    };
                    (mcp_load_req(&entry.path)?, entry.path.to_string_lossy().to_string())
                };
                let out = mcp_exec(state, &req, &hist_path)?;
                let merged = {
                    let inner = state.lock()?;
                    merged_vars(&inner)
                };
                Ok(outcome_value(&out, &merged))
            }
            "run_all" => {
                let folder = arg_str("folder");
                let (targets, mut vars, settings) = {
                    let inner = state.lock()?;
                    let Some(col) = inner.collection.clone() else {
                        return Err("Open a collection first".into());
                    };
                    let targets: Vec<PathBuf> = inner
                        .entries
                        .iter()
                        .filter(|e| {
                            folder.is_empty() || e.rel == folder || e.rel.starts_with(&format!("{folder}/"))
                        })
                        .map(|e| e.path.clone())
                        .collect();
                    let _ = col;
                    (targets, merged_vars(&inner), inner.settings.clone())
                };
                let mut results = Vec::new();
                let mut tp = 0usize;
                let mut tf = 0usize;
                for p in targets {
                    let req = match mcp_load_req(&p) {
                        Ok(r) => r,
                        Err(e) => {
                            results.push(serde_json::json!({"path": p.to_string_lossy(), "error": e}));
                            continue;
                        }
                    };
                    match execute(&req, &mut vars, &settings) {
                        Ok(out) => {
                            let passed = out.tests.iter().filter(|t| t.pass).count();
                            let failed = out.tests.len() - passed;
                            tp += passed;
                            tf += failed;
                            {
                                let mut inner = state.lock()?;
                                apply_extracted_inner(&mut inner, &out.extracted);
                                push_history_inner(&mut inner, &req, &p.to_string_lossy(), out.resp.status, out.resp.ms, &out.resp.body);
                            }
                            results.push(serde_json::json!({
                                "name": req.name, "path": p.to_string_lossy(),
                                "status": out.resp.status, "ms": out.resp.ms,
                                "passed": passed, "failed": failed,
                                "tests": out.tests.iter().map(|t| serde_json::json!({
                                    "label": t.label, "pass": t.pass, "actual": t.actual
                                })).collect::<Vec<_>>(),
                            }));
                        }
                        Err(e) => results.push(serde_json::json!({"path": p.to_string_lossy(), "error": e})),
                    }
                }
                Ok(serde_json::json!({"results": results, "testsPassed": tp, "testsFailed": tf}))
            }
            "list_environments" => {
                let inner = state.lock()?;
                Ok(serde_json::json!({
                    "envs": inner.envs,
                    "activeEnv": inner.active_env,
                    "envVars": merged_vars(&inner),
                    "globals": inner.globals,
                }))
            }
            "get_environment" => {
                let name = arg_str("name");
                let inner = state.lock()?;
                let Some(col) = inner.collection.clone() else {
                    return Err("Open a collection first".into());
                };
                Ok(serde_json::json!({"name": name, "vars": load_env_map(&col, &name)}))
            }
            "set_environment" => {
                let name = arg_str("name");
                let mut inner = state.lock()?;
                inner.active_env = name;
                if let Some(col) = inner.collection.clone() {
                    inner.env_vars = load_env_map(&col, &inner.active_env.clone());
                }
                Ok(serde_json::json!({"activeEnv": inner.active_env, "envVars": merged_vars(&inner)}))
            }
            "set_environment_var" => {
                let name = arg_str("name");
                let key = arg_str("key");
                let value = arg_str("value");
                let mut inner = state.lock()?;
                let Some(col) = inner.collection.clone() else {
                    return Err("Open a collection first".into());
                };
                let slug = slugify(&name);
                let mut map = load_env_map(&col, &slug);
                map.insert(key.clone(), value.clone());
                let dir = col.join("environments");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let text = serde_json::to_string_pretty(&map).unwrap_or_default();
                std::fs::write(dir.join(format!("{slug}.json")), format!("{text}\n"))
                    .map_err(|e| e.to_string())?;
                if slug == "globals" {
                    inner.globals = map;
                } else {
                    if slug == inner.active_env {
                        inner.env_vars = map;
                    }
                    inner.envs = scan_envs_list(&col);
                }
                Ok(serde_json::json!({"name": slug, "key": key, "value": value}))
            }
            "list_history" => {
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let inner = state.lock()?;
                let items: Vec<serde_json::Value> = inner
                    .history
                    .iter()
                    .rev()
                    .take(limit)
                    .map(|h| serde_json::json!({
                        "ts": h.ts, "name": h.name, "method": h.method, "url": h.url,
                        "status": h.status, "ms": h.ms, "path": h.path, "env": h.env,
                    }))
                    .collect();
                Ok(serde_json::json!({"history": items}))
            }
            "open_collection" => {
                let path = PathBuf::from(arg_str("path"));
                if !path.is_dir() {
                    return Err(format!("Not a directory: {}", path.display()));
                }
                let mut inner = state.lock()?;
                open_collection_inner(&mut inner, path);
                Ok(snapshot_value(&inner))
            }
            "export_postman" => {
                let (col, entries) = {
                    let inner = state.lock()?;
                    let Some(col) = inner.collection.clone() else {
                        return Err("Open a collection first".into());
                    };
                    (col, inner.entries.clone())
                };
                let dest = match args.get("path").and_then(|v| v.as_str()) {
                    Some(p) => PathBuf::from(p),
                    None => col.join("brutus-postman-collection.json"),
                };
                let text = build_postman_collection(&col, &entries);
                std::fs::write(&dest, format!("{text}\n")).map_err(|e| e.to_string())?;
                Ok(serde_json::json!({"path": dest.to_string_lossy()}))
            }
            "import_curl" => {
                let text = arg_str("text");
                let req = parse_curl(&text)?;
                let mut inner = state.lock()?;
                let dest = write_imported_inner(&mut inner, &req, "")
                    .ok_or("Open a collection first (or could not write the request)")?;
                Ok(serde_json::json!({
                    "path": dest.to_string_lossy(),
                    "req": serde_json::to_value(&req).unwrap_or(serde_json::json!({})),
                }))
            }
            "import_file" => {
                let path = PathBuf::from(arg_str("path"));
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                let mut inner = state.lock()?;
                if ext == "bru" {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("request").to_string();
                    let req = parse_bru(&text, &stem);
                    let dest = write_imported_inner(&mut inner, &req, "")
                        .ok_or("Open a collection first (or could not write the request)")?;
                    return Ok(serde_json::json!({"path": dest.to_string_lossy()}));
                }
                let msg = import_content_inner(&mut inner, &text)?;
                Ok(serde_json::json!({"message": msg}))
            }
            "import_bruno" => {
                let root = PathBuf::from(arg_str("path"));
                let mut inner = state.lock()?;
                if inner.collection.is_none() {
                    return Err("Open a collection first".into());
                }
                let mut files = Vec::new();
                collect_bru(&root, &mut files);
                files.sort();
                let mut n = 0;
                for p in &files {
                    let Ok(text) = std::fs::read_to_string(p) else { continue };
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("request").to_string();
                    let req = parse_bru(&text, &stem);
                    let subdir = p
                        .parent()
                        .and_then(|par| par.strip_prefix(&root).ok())
                        .map(|r| r.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    if write_imported_inner(&mut inner, &req, &subdir).is_some() {
                        n += 1;
                    }
                }
                if let Some(col) = inner.collection.clone() {
                    inner.entries = scan_entries(&col);
                    inner.envs = scan_envs_list(&col);
                }
                Ok(serde_json::json!({"imported": n}))
            }
            "snippet" => {
                let kind = arg_str("kind");
                let req = if args.get("req").is_some() {
                    arg_req(&args)?
                } else {
                    let reference = arg_str("path");
                    let entry = {
                        let inner = state.lock()?;
                        mcp_resolve_entry(&inner, &reference)?
                    };
                    mcp_load_req(&entry.path)?
                };
                let vars = {
                    let inner = state.lock()?;
                    merged_vars(&inner)
                };
                let wire = wire_for(&req, &vars)?;
                let text = match kind.as_str() {
                    "fetch" => snippet_fetch(&wire),
                    "python" => snippet_python(&wire),
                    "go" => snippet_go(&wire),
                    "axios" => snippet_axios(&wire),
                    _ => to_curl(&wire),
                };
                Ok(serde_json::json!({"snippet": text}))
            }
            _ => Err(format!("Unknown tool: {name}")),
        }
    })();
    match result {
        Ok(v) => Ok(v),
        Err(e) => Ok(serde_json::json!({
            "content": [{"type": "text", "text": e}],
            "isError": true,
        })),
    }
}

pub fn mcp_main() {
    let state = AppState::new();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<serde_json::Value>(t) else {
            continue;
        };
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("").to_string();
        let is_notif = req.get("id").is_none();
        let id = req.get("id").cloned().unwrap_or(serde_json::Value::Null);
        let params = req.get("params").cloned().unwrap_or(serde_json::json!({}));
        if is_notif {
            continue;
        }
        let result: Result<serde_json::Value, (i64, String)> = match method.as_str() {
            "initialize" => Ok(serde_json::json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "brutus", "version": "0.2.0"},
            })),
            "ping" => Ok(serde_json::json!({})),
            "tools/list" => Ok(serde_json::json!({"tools": mcp_tools()})),
            "tools/call" => mcp_call(&state, &params)
                .map_err(|e| (-32603, e)),
            _ => Err((-32601, format!("Method not found: {method}"))),
        };
        let resp = match result {
            Ok(v) => serde_json::json!({"jsonrpc": "2.0", "id": id, "result": v}),
            Err((code, message)) => serde_json::json!({
                "jsonrpc": "2.0", "id": id,
                "error": {"code": code, "message": message},
            }),
        };
        let _ = writeln!(stdout, "{resp}");
        let _ = stdout.flush();
    }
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
