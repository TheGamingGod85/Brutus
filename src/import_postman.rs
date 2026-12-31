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
use crate::import_bruno::*;
use crate::import_openapi::*;
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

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

