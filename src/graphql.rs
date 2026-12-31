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
use crate::import_curl::*;
use crate::import_postman::*;
use crate::import_bruno::*;
use crate::import_openapi::*;
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

pub const INTRO_QUERY: &str = "query IntrospectionQuery { __schema { types { name fields { name } } } }";

pub fn schema_field_names(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return out };
    let Some(types) = v
        .get("data")
        .and_then(|d| d.get("__schema"))
        .and_then(|s| s.get("types"))
        .and_then(|t| t.as_array())
    else {
        return out;
    };
    for t in types {
        let Some(tname) = t.get("name").and_then(|n| n.as_str()) else { continue };
        if tname.starts_with("__") {
            continue;
        }
        if let Some(fields) = t.get("fields").and_then(|f| f.as_array()) {
            for f in fields {
                if let Some(fname) = f.get("name").and_then(|n| n.as_str()) {
                    out.push(format!("{tname}.{fname}"));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

// ---------- cURL import ----------

