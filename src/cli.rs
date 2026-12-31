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
use crate::ui::*;

/// Headless runner: `brutus --run <collection> [--env NAME]`.
/// Exit 0 = all requests OK and all tests passed, 1 = failures, 2 = usage/io.
pub fn run_cli() -> i32 {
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

