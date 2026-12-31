#![allow(dead_code, unused_imports)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use crate::model::*;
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
use crate::import_openapi::*;
use crate::app::*;
use crate::ui::*;
use crate::cli::*;

pub fn snapshot(req: &RequestFile) -> String {
    serde_json::to_string(req).unwrap_or_default()
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "untitled".to_string()
    } else {
        out
    }
}

pub fn rand_u64() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0);
    let mut x = SEED.load(Ordering::Relaxed);
    if x == 0 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15);
        x = now ^ ((std::process::id() as u64) << 32) ^ 0x2545F4914F6CDD1D;
    }
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    SEED.store(x, Ordering::Relaxed);
    x.wrapping_mul(0x2545F4914F6CDD1D)
}

pub fn iso_now(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

pub fn dynamic_value(name: &str) -> Option<String> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let pick = |list: &[&str]| list[(rand_u64() % list.len() as u64) as usize].to_string();
    Some(match name {
        "$timestamp" => secs.to_string(),
        "$timestampMs" => format!("{secs}000"),
        "$isoTimestamp" => iso_now(secs),
        "$guid" | "$randomUUID" => {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&rand_u64().to_be_bytes());
            b[8..].copy_from_slice(&rand_u64().to_be_bytes());
            b[6] = (b[6] & 0x0f) | 0x40;
            b[8] = (b[8] & 0x3f) | 0x80;
            let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
            let hex = h.concat();
            format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            )
        }
        "$randomInt" => (rand_u64() % 1001).to_string(),
        "$randomEmail" => format!("user{}@example.com", rand_u64() % 100000),
        "$randomString" | "$randomAlphaNumeric" => {
            const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
            (0..12)
                .map(|_| CHARS[(rand_u64() % CHARS.len() as u64) as usize] as char)
                .collect()
        }
        "$randomBoolean" => pick(&["true", "false"]),
        "$randomFirstName" => pick(&["Alex", "Sam", "Jordan", "Priya", "Maria", "Kenji", "Fatima", "Lukas"]),
        "$randomLastName" => pick(&["Smith", "Sharma", "Garcia", "Tanaka", "Müller", "Ali", "Novak", "Brown"]),
        _ => return None,
    })
}

pub fn apply_dynamic(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("{{$") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        match after.find("}}") {
            Some(end) => {
                let dyn_name = format!("${}", &after[..end]);
                match dynamic_value(&dyn_name) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[start..start + 3 + end + 2]),
                }
                rest = &after[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn substitute(s: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = s.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    apply_dynamic(&out)
}

pub fn line_diff(expected: &str, actual: &str) -> Vec<(char, String)> {
    let a: Vec<&str> = expected.lines().collect();
    let b: Vec<&str> = actual.lines().collect();
    if a.len() > 1500 || b.len() > 1500 {
        let mut out: Vec<(char, String)> = a.iter().map(|l| ('-', l.to_string())).collect();
        out.extend(b.iter().map(|l| ('+', l.to_string())));
        return out;
    }
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((' ', a[i].to_string()));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push(('-', a[i].to_string()));
            i += 1;
        } else {
            out.push(('+', b[j].to_string()));
            j += 1;
        }
    }
    while i < a.len() {
        out.push(('-', a[i].to_string()));
        i += 1;
    }
    while j < b.len() {
        out.push(('+', b[j].to_string()));
        j += 1;
    }
    out
}

pub fn json_lookup<'a>(v: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut cur = v;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        cur = match cur {
            serde_json::Value::Object(m) => m.get(part)?,
            serde_json::Value::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

pub fn value_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn test_label(t: &Test) -> String {
    let kind = TEST_KINDS
        .iter()
        .find(|(k, _)| *k == t.kind)
        .map(|(_, l)| *l)
        .unwrap_or("Test");
    if t.target.is_empty() {
        format!("{kind} {:?}", t.value)
    } else {
        format!("{kind} {} = {:?}", t.target, t.value)
    }
}

pub fn eval_tests(tests: &[Test], resp: &ResponseData) -> Vec<TestResult> {
    let parsed: Option<serde_json::Value> = serde_json::from_str(&resp.body).ok();
    tests
        .iter()
        .map(|t| {
            let (pass, actual) = match t.kind.as_str() {
                "status" => {
                    let a = resp.status.to_string();
                    (a == t.value.trim(), a)
                }
                "body_contains" => {
                    let f = resp.body.contains(&t.value);
                    (f, if f { "found".into() } else { "not found".into() })
                }
                "body_not_contains" => {
                    let f = !resp.body.contains(&t.value);
                    (f, if f { "absent (ok)".into() } else { "found (bad)".into() })
                }
                "header" => {
                    let a = resp
                        .headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&t.target))
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    (a.trim() == t.value.trim(), a)
                }
                "json_path" => {
                    let a = parsed
                        .as_ref()
                        .and_then(|p| json_lookup(p, &t.target))
                        .map(value_to_string)
                        .unwrap_or_default();
                    (a.trim() == t.value.trim(), a)
                }
                _ => (false, String::new()),
            };
            TestResult {
                label: test_label(t),
                pass,
                actual,
            }
        })
        .collect()
}

