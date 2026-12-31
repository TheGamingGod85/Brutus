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
