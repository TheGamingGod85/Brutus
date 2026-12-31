import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BACKEND = os.path.join(ROOT, "desktop/src-tauri/tauri_backend.rs")
OUT = os.path.join(ROOT, "desktop/src-tauri/src/engine.rs")

backend = open(BACKEND, encoding="utf-8").read()

# Engine modules concatenated into the single-file Tauri engine module.
# (app.rs / ui.rs / cli.rs / main.rs are egui-app-only and excluded.)
MODULES = [
    "model", "vars", "http", "store", "postman", "execute", "snippets",
    "script_tests", "graphql", "import_curl", "import_postman",
    "import_bruno", "import_openapi",
]


def strip_header(lines):
    i = 0
    while i < len(lines) and (
        lines[i].strip() == ""
        or lines[i].startswith("#![allow")
        or lines[i].startswith("use ")
    ):
        i += 1
    return "".join(lines[i:])


def read_module(name):
    path = os.path.join(ROOT, "src", f"{name}.rs")
    return strip_header(open(path, encoding="utf-8").read().splitlines(True))


header = """#![allow(dead_code)]
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

"""

parts = [read_module(m) for m in MODULES]
tests_body = strip_header(
    open(os.path.join(ROOT, "src/tests.rs"), encoding="utf-8").read().splitlines(True)
)
tests = "#[cfg(test)]\nmod tests {\nuse super::*;\n" + tests_body + "\n}\n"

out = header + "\n".join(parts) + "\n" + backend + "\n" + tests

repls = [
    (
        "pub struct Entry {",
        "#[derive(Clone)]\npub struct Entry {",
    ),
    (
        "pub fn execute(req: &RequestFile, vars: &mut BTreeMap<String, String>) -> Result<ExecOutcome, String> {\n    let app = App::bare(req.clone(), vars.clone());\n    let wire = app.build_wire()?;",
        "pub fn execute(req: &RequestFile, vars: &mut BTreeMap<String, String>, settings: &Settings) -> Result<ExecOutcome, String> {\n    let wire = wire_for(req, vars)?;",
    ),
    (
        "let resp = do_send(&method, &url, headers, &body_kind, &body, form, files, &proxy, identity)?;",
        "let resp = do_send(&method, &url, headers, &body_kind, &body, form, files, &proxy, identity, settings)?;",
    ),
    (
        "    identity: Option<Vec<u8>>,\n) -> Result<ResponseData, String> {",
        "    identity: Option<Vec<u8>>,\n    settings: &Settings,\n) -> Result<ResponseData, String> {",
    ),
    (
        "    let mut builder = Client::builder().timeout(Duration::from_secs(30));",
        "    let mut builder = Client::builder()\n        .timeout(Duration::from_millis(settings.timeout_ms.max(1000)))\n        .redirect(if settings.follow_redirects {\n            reqwest::redirect::Policy::limited(10)\n        } else {\n            reqwest::redirect::Policy::none()\n        })\n        .danger_accept_invalid_certs(!settings.verify_tls);",
    ),
    (
        "    pub ms: u128,\n    pub path: String,\n}",
        "    pub ms: u128,\n    pub path: String,\n    #[serde(default)]\n    pub env: String,\n}",
    ),
    (
        "    pub env: String,\n}",
        "    pub env: String,\n    #[serde(default)]\n    pub body: String,\n}",
    ),
]
for old, new in repls:
    if old not in out:
        print("MISSING REPLACEMENT:", old[:90])
    out = out.replace(old, new, 1)

os.makedirs(os.path.dirname(OUT), exist_ok=True)
open(OUT, "w", encoding="utf-8").write(out)
print("wrote", OUT, len(out), "bytes, lines:", out.count("\n"))
