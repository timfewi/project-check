//! Run verdicts, serialized size accounting and agent-facing projections.
use crate::{Error, MAX_REPORT_BYTES, Result, manifest::Check};
use serde_json::{Value, json};
use std::io::{self, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Text,
    Json,
    Summary,
}

#[derive(Default, serde::Serialize)]
struct Counts {
    passed: usize,
    failed: usize,
    blocked: usize,
    #[serde(rename = "not applicable")]
    skipped: usize,
}

impl Counts {
    fn from_results(results: &[Value]) -> Self {
        let mut counts = Self::default();
        for result in results {
            match result["status"].as_str() {
                Some("failed") => counts.failed += 1,
                Some("passed") => counts.passed += 1,
                Some("not applicable") => counts.skipped += 1,
                _ => counts.blocked += 1,
            }
        }
        counts
    }

    fn verdict(&self) -> &'static str {
        if self.failed > 0 || self.passed + self.blocked == 0 {
            "failed"
        } else if self.blocked > 0 {
            "blocked"
        } else {
            "passed"
        }
    }
}

pub fn aggregate(results: &[Value]) -> &'static str {
    Counts::from_results(results).verdict()
}

// Count the actual JSON encoding, including escapes, without allocating a
// second copy of the captured output.
#[derive(Default)]
struct ByteCount(usize);
impl Write for ByteCount {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encoded_len(value: &Value) -> Result<usize> {
    let mut count = ByteCount::default();
    serde_json::to_writer(&mut count, value)?;
    Ok(count.0)
}

pub(crate) fn write_json(report: &Value) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    serde_json::to_writer(&mut out, report)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

/// Charge the full encoded size before discarding verbose fields, so a
/// summary cannot turn a report overflow into a pass.
pub(crate) struct RunReport {
    retained: usize,
    reserved: usize,
    capacities: std::vec::IntoIter<usize>,
    excerpt_budget: Option<usize>,
    results: Vec<Value>,
}

impl RunReport {
    pub fn new(checks: &[Check], output: Output) -> Result<Self> {
        // Baseline always runs first. Reserve space for every subsequent
        // check identity, even when earlier checks exhaust the budget.
        let mut capacities = Vec::with_capacity(checks.len() + 1);
        capacities.push(0);
        for check in checks {
            capacities.push(compact_capacity(&check.name)?);
        }
        Ok(Self {
            retained: 0,
            reserved: capacities.iter().sum(),
            capacities: capacities.into_iter(),
            excerpt_budget: (output == Output::Summary).then_some(TOTAL_EXCERPT_BYTES),
            results: Vec::with_capacity(checks.len() + 1),
        })
    }

    pub fn push(&mut self, result: Value) -> Result<&Value> {
        self.reserved -= self.capacities.next().expect("reserved check");
        let mut result = retain_result(result, &mut self.retained, self.reserved)?;
        if let Some(remaining) = &mut self.excerpt_budget {
            summarize_check(&mut result, remaining);
        }
        self.results.push(result);
        Ok(self.results.last().expect("just pushed"))
    }

    pub fn finish(self, profile: &str, environment: Option<Value>) -> Value {
        let counts = Counts::from_results(&self.results);
        let mut report = json!({"version":1,"profile":profile,"status":counts.verdict()});
        if counts.passed + counts.failed + counts.blocked == 0 {
            report["reason"] = json!("no_applicable_checks");
        }
        report["checks"] = Value::Array(self.results);
        if let Some(environment) = environment {
            report["environment"] = environment;
        }
        if let Some(mut remaining) = self.excerpt_budget {
            report["mode"] = json!("summary");
            report["counts"] = json!(counts);
            if let Some(environment) = report.get_mut("environment") {
                excerpt(environment, &mut remaining);
            }
        }
        report
    }
}

pub(crate) fn blocked(error: &Error, output: Output) -> Value {
    let mut report =
        json!({"version":1,"status":"blocked","diagnostics":error.to_string(),"checks":[]});
    if output == Output::Summary {
        report["mode"] = json!("summary");
        report["counts"] = json!(Counts::default());
        let mut remaining = EXCERPT_BYTES;
        excerpt(&mut report, &mut remaining);
    }
    report
}

fn compact_record(name: &Value, returncode: &Value) -> Value {
    json!({"name":name,"status":"failed","reason":"report_limit","diagnostics":"aggregate report limit exceeded (32 MiB); diagnostics omitted; checks continue","output_truncated":true,"returncode":returncode})
}

fn compact_capacity(name: &str) -> Result<usize> {
    // Any real return code/null serializes within this worst-case signed integer.
    Ok(encoded_len(&compact_record(&json!(name), &json!(i64::MIN)))? + 1)
}

fn retain_result(mut result: Value, retained: &mut usize, reserved: usize) -> Result<Value> {
    let room = (MAX_REPORT_BYTES - 1024)
        .saturating_sub(*retained)
        .saturating_sub(reserved);
    let mut size = encoded_len(&result)? + 1;
    if size > room {
        result = compact_record(&result["name"], &result["returncode"]);
        size = encoded_len(&result)? + 1;
    }
    if size > room {
        return Err(Error::new(
            "aggregate report cannot retain check identities within 32 MiB",
        ));
    }
    *retained += size;
    Ok(result)
}

const EXCERPT_BYTES: usize = 4096;
const TOTAL_EXCERPT_BYTES: usize = 16384;

// Cut only on UTF-8 boundaries. The beginning often identifies the offending
// file, while the end carries the tool's conclusion and runner diagnostics.
fn excerpt(record: &mut Value, remaining: &mut usize) {
    let Some(text) = record.get("diagnostics").and_then(Value::as_str) else {
        return;
    };
    let limit = (*remaining).min(EXCERPT_BYTES);
    if text.len() <= limit {
        *remaining -= text.len();
        return;
    }
    const GAP: &str = "\n…\n";
    let size = text.len();
    let preview = if limit < GAP.len() {
        String::new()
    } else {
        let half = (limit - GAP.len()) / 2;
        let mut end = half;
        let mut start = size - half;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        while !text.is_char_boundary(start) {
            start += 1;
        }
        format!("{}{GAP}{}", &text[..end], &text[start..])
    };
    *remaining -= preview.len();
    record["diagnostics"] = Value::String(preview);
    record["diagnostic_bytes"] = json!(size);
    record["excerpt_truncated"] = json!(true);
}

fn summarize_check(check: &mut Value, remaining: &mut usize) {
    let status = check["status"].as_str().expect("check verdict");
    let include = matches!(status, "failed" | "blocked") && check["reason"] != "environment";
    let fields = check.as_object_mut().expect("check record");
    for (key, count) in [
        ("findings", "finding_count"),
        ("advisory_findings", "advisory_count"),
        ("parser_errors", "parser_error_count"),
    ] {
        if let Some(Value::Array(entries)) = fields.shift_remove(key) {
            fields.insert(count.into(), json!(entries.len()));
        }
    }
    fields.shift_remove("rules_package");
    fields.shift_remove("expected_warnings");
    if include {
        excerpt(check, remaining);
    } else {
        fields.shift_remove("diagnostics");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_coverage_is_a_run_failure_even_without_a_failing_check() {
        let mut report = RunReport::new(&[], Output::Summary).unwrap();
        report
            .push(json!({"name":"baseline","status":"not applicable","scanned_files":0}))
            .unwrap();
        let report = report.finish("baseline", None);
        assert_eq!(report["status"], "failed");
        assert_eq!(report["reason"], "no_applicable_checks");
        assert_eq!(report["counts"]["not applicable"], 1);
    }

    #[test]
    fn oversized_compact_record_cannot_exceed_aggregate_budget() {
        let mut retained = MAX_REPORT_BYTES - 100_000;
        let record =
            json!({"name":"a".repeat(128_000),"status":"passed","diagnostics":"","returncode":0});
        let result = retain_result(record, &mut retained, 0);
        assert!(result.is_err() || retained <= MAX_REPORT_BYTES);
    }

    #[test]
    fn compact_capacity_reserves_long_valid_check_identity() {
        let name = "a".repeat(128_000);
        let reserved = compact_capacity(&name).unwrap();
        let mut retained = MAX_REPORT_BYTES - reserved - 2048;
        let first = retain_result(json!({"name":"earlier","status":"passed","diagnostics":"x".repeat(4096),"returncode":0}), &mut retained, reserved).unwrap();
        assert_eq!(first["status"], "failed");
        let last = retain_result(
            json!({"name":name,"status":"passed","diagnostics":"x".repeat(4096),"returncode":0}),
            &mut retained,
            0,
        )
        .unwrap();
        assert_eq!(last["name"], name);
        assert_eq!(last["status"], "failed");
        assert!(retained < MAX_REPORT_BYTES);
    }

    #[test]
    fn excerpts_share_one_utf8_budget_and_preserve_verdicts_after_exhaustion() {
        let mut remaining = TOTAL_EXCERPT_BYTES;
        let mut total = 0;
        for i in 0..10 {
            let mut record = json!({"name":format!("check-{i}"),"status":"failed","reason":"timeout","diagnostics":"🦀".repeat(4000)});
            summarize_check(&mut record, &mut remaining);
            let text = record["diagnostics"].as_str().unwrap();
            assert!(text.len() <= EXCERPT_BYTES);
            assert_eq!(record["excerpt_truncated"], true);
            assert_eq!(record["reason"], "timeout");
            assert_eq!(record["status"], "failed");
            total += text.len();
        }
        assert!(total <= TOTAL_EXCERPT_BYTES);
        assert!(remaining < 5);
    }

    #[test]
    fn escaped_bytes_are_charged_before_summary_omits_success_logs() {
        let record = json!({"name":"baseline","status":"passed","diagnostics":"\0".repeat(1000)});
        assert_eq!(
            encoded_len(&record).unwrap(),
            serde_json::to_vec(&record).unwrap().len()
        );
        for output in [Output::Json, Output::Summary] {
            let mut report = RunReport::new(&[], output).unwrap();
            report.retained = MAX_REPORT_BYTES - 4096;
            report.push(record.clone()).unwrap();
            let report = report.finish("baseline", None);
            assert_eq!(report["status"], "failed");
            assert_eq!(report["checks"][0]["reason"], "report_limit");
            assert_eq!(report["checks"][0]["output_truncated"], true);
        }
    }
}
