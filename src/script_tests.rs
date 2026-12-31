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
use crate::graphql::*;
use crate::import_curl::*;
use crate::import_postman::*;
use crate::import_bruno::*;
use crate::import_openapi::*;
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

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

