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
use crate::import_postman::*;
use crate::import_bruno::*;
use crate::import_openapi::*;
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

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

