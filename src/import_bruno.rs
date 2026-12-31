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
use crate::import_openapi::*;
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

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

