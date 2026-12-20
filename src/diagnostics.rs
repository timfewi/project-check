use crate::manifest::{Check, WarningPolicy};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::LazyLock;

static WARNING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)\b(?:[A-Za-z]+Warning|warning)(?:\s*\[|:)|\b[1-9]\d* warnings?\b")
        .expect("constant warning regex")
});
static ANSI_STYLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;:]*m").expect("constant ANSI style regex"));
static NIX_NOTICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"\Awarning: (?:Git tree '[^\r\n]+' is dirty",
    r"|ignoring untrusted substituter '[^\r\n]+', you are not a trusted user\.",
    r"|ignoring the client-specified setting '[^\r\n]+', because it is a restricted setting and you are not a trusted user",
    r"|[^\r\n]+; retrying in \d+ ms \(attempt \d+/\d+\))\z"
)).expect("constant Nix notice regex")
});
static ENVIRONMENT_FAILURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"no matching package named|failed to download|can't find crate for|",
        r"required command not found|TOOLCHAIN_(?:STALE|NOT_REGISTERED)|",
        r"Could not find platform independent libraries"
    ))
    .expect("constant environment regex")
});

// The host refused a new thread or process (cgroup pids.max, ulimit -u): the
// check never reached a verdict about the code.
static RESOURCE_EXHAUSTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"failed to create new OS thread|fork: (?:retry: )?Resource temporarily unavailable|",
        r"Resource temporarily unavailable \(os error 11\)|can't start new thread|",
        r"pthread_create failed: Resource temporarily unavailable"
    ))
    .expect("constant resource regex")
});
pub const RESOURCE_HINT: &str = "The host refused a new thread or process (task limit reached, errno EAGAIN). This is an environment blocker, not a code failure: retry when fewer processes run, or raise the task limit of the agent slice.";

pub fn is_warning(text: &str) -> bool {
    if text.contains('\x1b') {
        return WARNING.is_match(&ANSI_STYLE.replace_all(text, ""));
    }
    WARNING.is_match(text)
}
pub fn is_environment_failure(text: &str) -> bool {
    ENVIRONMENT_FAILURE.is_match(text)
}
pub fn is_resource_exhausted(text: &str) -> bool {
    RESOURCE_EXHAUSTED.is_match(text)
}

// Python splitlines recognizes more separators than Rust str::lines. Exact
// warning declarations retain that behavior, including Unicode separators.
pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split([
        '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
        '\u{2029}',
    ])
}

pub fn apply(check: &Check, output: &str, toolchain_hint: &str, result: &mut Value) {
    // Only declared exceptions require per-line state (at most 32 entries).
    let mut expected: BTreeMap<_, _> = check
        .expected_warnings
        .iter()
        .map(|entry| (entry.message.as_str(), 0_usize))
        .collect();
    let mut total = 0;
    let mut unexpected = false;
    for line in lines(output) {
        if is_warning(line) && !NIX_NOTICE.is_match(line) {
            total += 1;
            if let Some(count) = expected.get_mut(line) {
                *count += 1;
            } else {
                unexpected = true;
            }
        }
    }
    if total > 0 {
        result["warning_count"] = json!(total);
    }
    let mut extra = String::new();
    if !expected.is_empty() {
        let mut entries = Vec::with_capacity(expected.len());
        for entry in &check.expected_warnings {
            let count = expected[entry.message.as_str()];
            extra.push_str(&format!(
                "\nExpected diagnostic ({count}/{} occurrences): {}\n",
                entry.max_count, entry.reason
            ));
            if count > entry.max_count {
                unexpected = true;
                extra.push_str("Expected diagnostic occurrence limit exceeded.\n");
            }
            entries.push(json!({"message":entry.message,"reason":entry.reason,"max_count":entry.max_count,"count":count}));
        }
        result["expected_warnings"] = Value::Array(entries);
    }
    let returncode = result["returncode"].as_i64();
    if result["output_truncated"] == true || result["timed_out"] == true {
        result["status"] = json!("failed");
    } else if matches!(returncode, Some(126 | 127)) {
        result["reason"] = json!("command_unavailable");
        result["status"] = json!("blocked");
        extra.push_str(&format!(
            "\nCommand unavailable (exit {}).\n{toolchain_hint}\n",
            returncode.unwrap_or(127),
        ));
    } else if result["status"] == "failed" && is_resource_exhausted(output) {
        result["reason"] = json!("resource_exhausted");
        result["status"] = json!("blocked");
        result["resource_exhausted"] = json!(true);
        extra.push_str(&format!("\n{RESOURCE_HINT}\n"));
    } else if result["status"] == "failed" && is_environment_failure(output) {
        result["reason"] = json!("toolchain");
        result["status"] = json!("blocked");
    } else if result["status"] == "passed" {
        if check.warnings == WarningPolicy::Report {
            if total > 0 {
                extra.push_str(&format!(
                    "\n{} warning lines reported; this check declares warnings: report.\n",
                    total
                ));
            }
        } else if unexpected {
            result["reason"] = json!("warning_policy");
            result["status"] = json!("failed");
            extra.push_str("\nWarnings make this required check unsuccessful. Fix them, declare an exact expected_warnings entry, or set \"warnings\": \"report\" when the tool enforces its own warning policy.\n");
        }
    }
    if result["status"] == "failed"
        && let Some(code) = returncode.filter(|code| *code != 0)
    {
        if result.get("reason").is_none() {
            result["reason"] = json!("exit_status");
        }
        extra.push_str(&format!("\nCommand exited with status {code}.\n"));
    }
    if let Value::String(existing) = &mut result["diagnostics"] {
        existing.push_str(&extra);
    }
}
