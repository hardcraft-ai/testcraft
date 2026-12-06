// SPDX-License-Identifier: Apache-2.0
//! Every run of an organisation, kept for good: `<home>/<org>/runs/<yyyy-mm>.jsonl`, one line a run, with
//! each test's verdict and every check's value. A unit is known by its chip's own id, so a board found in a
//! drawer is known by what it did before; and a unit passed for one application has not been tested for
//! another.

use crate::json::Json;
use crate::run::RunResult;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn dir(org: &str) -> PathBuf {
    crate::home().join(org)
}

pub fn init(org: &str) -> Result<PathBuf, String> {
    let d = dir(org);
    std::fs::create_dir_all(d.join("runs")).map_err(|e| format!("{}: {e}", d.display()))?;
    let settings = crate::home().join("settings.json");
    if !settings.exists() {
        let j = Json::obj(vec![("org", Json::str(org))]);
        std::fs::write(&settings, j.pretty()).map_err(|e| format!("{}: {e}", settings.display()))?;
    }
    Ok(d)
}

pub fn orgs() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(crate::home())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join("runs").is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// The line kept for a run: what is needed to judge a unit later, and where the full output is.
pub fn record(r: &RunResult, out: Option<&Path>) -> Json {
    let mut j = r.to_json();
    // The full steps stay in the run's own output; the history keeps each test's verdict and the checks.
    let tests: Vec<Json> = r
        .tests
        .iter()
        .map(|t| {
            let checks: Vec<Json> = t
                .steps
                .iter()
                .flat_map(|s| s.walk())
                .filter_map(|s| {
                    let c = s.check.as_ref()?;
                    let mut cj = Json::obj(vec![
                        ("value", Json::str(c.value.as_str())),
                        ("limit", Json::str(c.limit.as_str())),
                        ("ok", Json::Bool(c.ok)),
                        ("line", Json::Num(s.line as f64)),
                    ]);
                    if let Some(n) = &c.name {
                        cj.set("name", Json::str(n.as_str()));
                    }
                    if let Some(n) = crate::limit::value_num(&c.value) {
                        cj.set("number", Json::Num(n));
                    }
                    if let Some(u) = &c.unit {
                        cj.set("unit", Json::str(u.as_str()));
                    }
                    Some(cj)
                })
                .collect();
            Json::obj(vec![
                ("name", Json::str(t.name.as_str())),
                ("status", Json::str(t.status.word())),
                ("message", Json::str(t.message.as_str())),
                ("checks", Json::Arr(checks)),
            ])
        })
        .collect();
    j.set("tests", Json::Arr(tests));
    if let Json::Obj(v) = &mut j {
        v.retain(|(k, _)| k != "setup" && k != "teardown" && k != "doc");
    }
    if let Some(o) = out {
        j.set("output", Json::str(o.display().to_string()));
    }
    j
}

pub fn append(org: &str, line: &Json) -> Result<PathBuf, String> {
    let start = line.get("start").and_then(Json::as_str).unwrap_or("0000-00");
    let f = dir(org).join("runs").join(format!("{}.jsonl", &start[..7.min(start.len())]));
    if !dir(org).join("runs").is_dir() {
        return Err(format!("no history {org}: testcraft init {org}"));
    }
    let mut fh = std::fs::OpenOptions::new().create(true).append(true).open(&f).map_err(|e| format!("{}: {e}", f.display()))?;
    writeln!(fh, "{}", line.write()).map_err(|e| format!("{}: {e}", f.display()))?;
    Ok(f)
}

/// Every run kept, by when it started, oldest first.
pub fn all(org: &str) -> Vec<Json> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir(org).join("runs"))
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect())
        .unwrap_or_default();
    files.sort();
    let mut out = vec![];
    for f in files {
        for l in std::fs::read_to_string(&f).unwrap_or_default().lines() {
            if let Ok(j) = Json::parse(l) {
                out.push(j);
            }
        }
    }
    // By when the run started, not when it was written: runs taken in later (an import) find their place.
    out.sort_by(|a, b| {
        let k = |j: &Json| j.get("start").and_then(Json::as_str).unwrap_or("").to_string();
        k(a).cmp(&k(b))
    });
    out
}

pub struct UnitVerdict {
    /// The verdict for the application asked: the latest run of it, production first.
    pub verdict: String,
    pub ok: bool,
}

/// Where a unit stands for an application: passed or failed by its latest run of that application's suite
/// (production and burn-in count before CI), failures before it named, and other applications it was tested
/// with said not to count. Proof-of-concept runs count only while there is nothing else, and never as a pass.
pub fn unit_verdict(runs: &[&Json], app: &str) -> UnitVerdict {
    let s = |j: &Json, k: &str| j.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let is_poc = |j: &Json| j.get("poc").and_then(Json::as_str).is_some();
    let mut mine: Vec<&&Json> = runs.iter().filter(|j| s(j, "tests_app") == app).collect();
    if mine.iter().all(|j| is_poc(j)) && !mine.is_empty() {
        mine.sort_by_key(|j| s(j, "start"));
        let last = mine.last().unwrap();
        return UnitVerdict {
            verdict: format!(
                "only proof-of-concept tests for {app}: {} at {} (written from the code, not a verified result)",
                if s(last, "status") == "PASS" { "passed" } else { "failed" },
                s(last, "start")
            ),
            ok: false,
        };
    }
    mine.retain(|j| !is_poc(j));
    mine.sort_by_key(|j| s(j, "start"));
    let others: Vec<String> = {
        let mut v: Vec<String> = runs.iter().map(|j| s(j, "tests_app")).filter(|a| a != app).collect();
        v.sort();
        v.dedup();
        v
    };
    if mine.is_empty() {
        let also = if others.is_empty() { String::new() } else { format!(" (tested only as {})", others.join(", ")) };
        return UnitVerdict { verdict: format!("untested for {app}{also}"), ok: false };
    }
    let prod: Vec<&&&Json> = mine.iter().filter(|j| s(j, "stage") != "ci").collect();
    let last = prod.last().map(|j| ***j).unwrap_or(**mine.last().unwrap());
    let failed_before = mine.iter().filter(|j| s(j, "status") == "FAIL").count();
    let ok = s(last, "status") == "PASS";
    let mut v = format!(
        "{} for {app}{}: {} at {}{}",
        if ok { "passed" } else { "failed" },
        last.get("revision").and_then(Json::as_str).map(|r| format!(" (tests revision {r})")).unwrap_or_default(),
        s(last, "stage"),
        s(last, "start"),
        last.get("station").and_then(Json::as_str).map(|st| format!(", station {st}")).unwrap_or_default()
    );
    if !ok {
        let mut why: Vec<String> = last
            .get("tests")
            .map(Json::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter(|t| s(t, "status") == "FAIL")
            .map(|t| format!("{}: {}", s(t, "name"), s(t, "message")))
            .collect();
        if why.is_empty() && !s(last, "message").is_empty() {
            why.push(s(last, "message"));
        }
        if !why.is_empty() {
            v += &format!(" ({})", why.join("; "));
        }
    }
    if ok && failed_before > 0 {
        v += &format!("; failed {failed_before} time(s) before");
    }
    UnitVerdict { verdict: v, ok }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(app: &str, stage: &str, status: &str, t: &str) -> Json {
        Json::obj(vec![
            ("tests_app", Json::str(app)),
            ("stage", Json::str(stage)),
            ("status", Json::str(status)),
            ("start", Json::str(t)),
        ])
    }

    #[test]
    fn proof_of_concept_is_no_pass() {
        let mut p = run("gate", "commit", "PASS", "2026-12-01T10:00:00Z");
        p.set("poc", Json::str("first try"));
        let v = unit_verdict(&[&p], "gate");
        assert!(!v.ok && v.verdict.contains("proof-of-concept"), "{}", v.verdict);
        let b = run("gate", "production", "PASS", "2026-12-02T10:00:00Z");
        assert!(unit_verdict(&[&p, &b], "gate").ok);
    }

    #[test]
    fn verdict_belongs_to_its_application() {
        let a = run("gate", "production", "FAIL", "2026-12-01T10:00:00Z");
        let b = run("gate", "production", "PASS", "2026-12-02T10:00:00Z");
        let c = run("node", "production", "PASS", "2026-12-03T10:00:00Z");
        let v = unit_verdict(&[&b, &a, &c], "gate");
        assert!(v.ok);
        assert!(v.verdict.contains("failed 1 time"), "{}", v.verdict);
        let v = unit_verdict(&[&c], "gate");
        assert!(!v.ok);
        assert_eq!(v.verdict, "untested for gate (tested only as node)");
    }
}
