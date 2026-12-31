#![allow(dead_code, unused_imports)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use crate::model::*;
use crate::vars::*;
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
use crate::cli::*;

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
        (Some(c), Some(k)) => reqwest::Identity::from_pkcs8_pem(c.as_bytes(), k.as_bytes())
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

