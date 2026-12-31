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
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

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

