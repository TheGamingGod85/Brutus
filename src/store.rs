#![allow(dead_code, unused_imports)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use crate::model::*;
use crate::vars::*;
use crate::http::*;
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
use crate::ui::*;
use crate::cli::*;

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

