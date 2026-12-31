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
use crate::script_tests::*;
use crate::graphql::*;
use crate::import_curl::*;
use crate::import_postman::*;
use crate::import_bruno::*;
use crate::import_openapi::*;
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

pub fn headers_map_json(w: &Wire) -> String {
    let mut m = serde_json::Map::new();
    for (k, v) in &w.headers {
        m.insert(k.clone(), serde_json::Value::String(v.clone()));
    }
    serde_json::to_string_pretty(&serde_json::Value::Object(m)).unwrap_or_default()
}

pub fn snippet_body(w: &Wire) -> String {
    match w.body_kind.as_str() {
        "raw" => w.body.clone(),
        "form" | "multipart" => w
            .form
            .iter()
            .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
            .collect::<Vec<_>>()
            .join("&"),
        _ => String::new(),
    }
}

pub fn snippet_fetch(w: &Wire) -> String {
    let mut s = String::new();
    if w.body_kind == "multipart" {
        s.push_str("const form = new FormData();\n");
        for (k, v) in &w.form {
            s.push_str(&format!("form.append({}, {});\n", js_str(k), js_str(v)));
        }
        for (k, p) in &w.files {
            s.push_str(&format!(
                "form.append({}, /* file: {} — attach in your app */ null);\n",
                js_str(k),
                p
            ));
        }
        s.push_str(&format!(
            "fetch({}, {{\n  method: {},\n  headers: {},\n  body: form\n}});",
            js_str(&w.url),
            js_str(&w.method),
            headers_map_json(w)
        ));
        return s;
    }
    s.push_str(&format!(
        "fetch({}, {{\n  method: {},\n  headers: {}",
        js_str(&w.url),
        js_str(&w.method),
        headers_map_json(w)
    ));
    let body = snippet_body(w);
    if !body.is_empty() {
        s.push_str(&format!(",\n  body: {}", js_str(&body)));
    }
    s.push_str("\n});");
    s
}

pub fn snippet_python(w: &Wire) -> String {
    let mut s = String::from("import requests\n\n");
    s.push_str(&format!(
        "response = requests.request(\n    {},\n    {},\n    headers={},",
        js_str(&w.method),
        js_str(&w.url),
        headers_map_json(w)
    ));
    if w.body_kind == "multipart" {
        let mut data = serde_json::Map::new();
        for (k, v) in &w.form {
            data.insert(k.clone(), serde_json::Value::String(v.clone()));
        }
        s.push_str(&format!(
            "\n    data={},",
            serde_json::to_string_pretty(&serde_json::Value::Object(data)).unwrap_or_default()
        ));
        if !w.files.is_empty() {
            s.push_str("\n    files={");
            for (k, p) in &w.files {
                s.push_str(&format!("\n        {}: open({}, \"rb\"),", js_str(k), js_str(p)));
            }
            s.push_str("\n    },");
        }
    } else {
        let body = snippet_body(w);
        if !body.is_empty() {
            s.push_str(&format!("\n    data={},", js_str(&body)));
        }
    }
    s.push_str("\n)\nprint(response.status_code)\nprint(response.text)");
    s
}

pub fn snippet_go(w: &Wire) -> String {
    let mut s = String::from("package main\n\nimport (\n    \"fmt\"\n    \"io\"\n    \"net/http\"\n");
    if !snippet_body(w).is_empty() || w.body_kind == "raw" {
        s.push_str("    \"strings\"\n");
    }
    s.push_str(")\n\nfunc main() {\n");
    let body = snippet_body(w);
    if body.is_empty() {
        s.push_str(&format!(
            "    req, err := http.NewRequest({}, {}, nil)\n",
            js_str(&w.method),
            js_str(&w.url)
        ));
    } else {
        s.push_str(&format!(
            "    req, err := http.NewRequest({}, {}, strings.NewReader({}))\n",
            js_str(&w.method),
            js_str(&w.url),
            js_str(&body)
        ));
    }
    s.push_str("    if err != nil { panic(err) }\n");
    for (k, v) in &w.headers {
        s.push_str(&format!("    req.Header.Set({}, {})\n", js_str(k), js_str(v)));
    }
    s.push_str("    resp, err := http.DefaultClient.Do(req)\n    if err != nil { panic(err) }\n    defer resp.Body.Close()\n    b, _ := io.ReadAll(resp.Body)\n    fmt.Println(resp.Status, string(b))\n}");
    s
}

pub fn snippet_axios(w: &Wire) -> String {
    let mut s = String::from("const axios = require(\"axios\");\n\naxios({\n");
    s.push_str(&format!("  method: {},\n", js_str(&w.method.to_lowercase())));
    s.push_str(&format!("  url: {},\n", js_str(&w.url)));
    s.push_str(&format!("  headers: {},\n", headers_map_json(w)));
    let body = snippet_body(w);
    if !body.is_empty() {
        let data = match serde_json::from_str::<serde_json::Value>(&body) {
            Ok(v) => v.to_string(),
            Err(_) => js_str(&body),
        };
        s.push_str(&format!("  data: {}\n", data));
    }
    s.push_str("});");
    s
}

// ---------- test-script extraction (Postman/Bruno JS -> Brutus tests) ----------

