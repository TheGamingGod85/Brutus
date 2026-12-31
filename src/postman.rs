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

