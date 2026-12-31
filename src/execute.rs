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

/// Runs one request synchronously, applies extractors into `vars`
/// (so later requests can chain from earlier responses).
pub fn execute(req: &RequestFile, vars: &mut BTreeMap<String, String>) -> Result<ExecOutcome, String> {
    let app = App::bare(req.clone(), vars.clone());
    let wire = app.build_wire()?;
    let Wire { method, url, headers, body_kind, body, form, files, proxy, identity } = wire;
    let resp = do_send(&method, &url, headers, &body_kind, &body, form, files, &proxy, identity)?;
    let parsed: Option<serde_json::Value> = serde_json::from_str(&resp.body).ok();
    let mut extracted = Vec::new();
    for ex in &req.extractors {
        if ex.var.trim().is_empty() {
            continue;
        }
        let v = match ex.kind.as_str() {
            "header" => resp
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(ex.source.trim()))
                .map(|(_, v)| v.clone())
                .unwrap_or_default(),
            _ => parsed
                .as_ref()
                .and_then(|p| json_lookup(p, ex.source.trim()))
                .map(value_to_string)
                .unwrap_or_default(),
        };
        if !v.is_empty() {
            vars.insert(ex.var.trim().to_string(), v.clone());
            extracted.push((ex.var.trim().to_string(), v, ex.save));
        }
    }
    let tests = eval_tests(&req.tests, &resp);
    Ok(ExecOutcome { resp, tests, extracted })
}

// ---------- Postman export ----------

