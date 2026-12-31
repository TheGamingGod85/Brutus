#![allow(dead_code, unused_imports)]
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
pub const TEST_KINDS: [(&str, &str); 5] = [
    ("status", "Status is"),
    ("body_contains", "Body contains"),
    ("body_not_contains", "Body does not contain"),
    ("header", "Header equals"),
    ("json_path", "JSON path equals"),
];

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Kv {
    pub key: String,
    pub value: String,
    /// multipart only: treat value as a file path
    #[serde(default)]
    pub file: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Test {
    /// status | body_contains | body_not_contains | header | json_path
    pub kind: String,
    /// header name or dotted JSON path, depending on kind
    pub target: String,
    pub value: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RequestFile {
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<Kv>,
    /// none | raw | form
    #[serde(default)]
    pub body_kind: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub form: Vec<Kv>,
    #[serde(default)]
    pub tests: Vec<Test>,
    #[serde(default)]
    pub params: Vec<Kv>,
    /// none | bearer | basic | api_key
    #[serde(default)]
    pub auth_kind: String,
    #[serde(default)]
    pub auth_token: String,
    #[serde(default)]
    pub auth_user: String,
    #[serde(default)]
    pub auth_pass: String,
    #[serde(default)]
    pub auth_header: String,
    #[serde(default)]
    pub graphql_query: String,
    #[serde(default)]
    pub graphql_variables: String,
    #[serde(default)]
    pub extractors: Vec<Extractor>,
    #[serde(default)]
    pub proxy: String,
    #[serde(default)]
    pub client_cert: String,
    #[serde(default)]
    pub golden: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Extractor {
    /// json_path | header
    pub kind: String,
    pub source: String,
    pub var: String,
    #[serde(default)]
    pub save: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub ts: i64,
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub ms: u128,
    pub path: String,
}

#[derive(Clone)]
pub struct RunResult {
    pub name: String,
    pub rel: String,
    pub status: u16,
    pub ms: u128,
    pub passed: usize,
    pub failed: usize,
    pub error: String,
}

pub struct ExecOutcome {
    pub resp: ResponseData,
    pub tests: Vec<TestResult>,
    /// (variable, value, save_to_env_file)
    pub extracted: Vec<(String, String, bool)>,
}

#[derive(Clone)]
pub struct ResponseData {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub bytes: Vec<u8>,
    pub ms: u128,
}

#[derive(Clone)]
pub struct TestResult {
    pub label: String,
    pub pass: bool,
    pub actual: String,
}

pub struct Entry {
    pub path: PathBuf,
    pub rel: String,
    pub method: String,
    pub name: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Params,
    Auth,
    Headers,
    Body,
    Tests,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
pub enum RespTab {
    Body,
    Headers,
    Tests,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Config {
    pub collection: String,
}

