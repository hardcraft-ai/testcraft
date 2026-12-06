// SPDX-License-Identifier: Apache-2.0
//! Taking in a Robot Framework run: its output.xml becomes a TestCraft result, so a run made with Robot
//! Framework goes into the unit's history and gets the TestCraft pages. Written from the format's public
//! description and from reading the files it writes; no code of Robot Framework is used.
//!
//! Robot Framework is a trademark of the Robot Framework Foundation; TestCraft is not affiliated with it.

use crate::run::{CaseResult, RunResult, Status, StepResult};
use crate::xml::Node;

pub struct Import {
    pub tests_app: Option<String>,
    pub stage: String,
    pub station: Option<String>,
    pub unit: Option<String>,
    /// A variable whose logged value is the unit's id (`${uid} = 0x…` in a keyword's messages).
    pub unit_var: Option<String>,
    pub inputs: Vec<(String, String)>,
    /// Who designed the tests and from what, as a TestCraft suite says it (`designed-by`, `requirements`).
    pub designed_by: Option<String>,
    pub requirements: Vec<String>,
}

fn status(n: &Node) -> (Status, String, String, u64) {
    let Some(s) = n.child("status") else {
        return (Status::Skip, String::new(), String::new(), 0);
    };
    let st = match s.attr("status").unwrap_or("") {
        "PASS" => Status::Pass,
        "FAIL" => Status::Fail,
        _ => Status::Skip, // SKIP, NOT RUN
    };
    // Newer files: start + elapsed seconds; older: starttime and endtime as "20261204 17:01:48.369".
    let (start, ms) = if let Some(start) = s.attr("start") {
        let el: f64 = s.attr("elapsed").and_then(|e| e.parse().ok()).unwrap_or(0.0);
        (start.to_string(), (el * 1000.0).round() as u64)
    } else {
        let old = |k: &str| s.attr(k).filter(|t| t.len() >= 17 && *t != "N/A");
        match (old("starttime"), old("endtime")) {
            (Some(a), Some(b)) => {
                let secs = |t: &str| -> f64 {
                    let h: f64 = t[9..11].parse().unwrap_or(0.0);
                    let m: f64 = t[12..14].parse().unwrap_or(0.0);
                    let s: f64 = t[15..].parse().unwrap_or(0.0);
                    h * 3600.0 + m * 60.0 + s
                };
                let mut d = secs(b) - secs(a);
                if d < 0.0 {
                    d += 86400.0;
                }
                let iso = format!("{}-{}-{}T{}", &a[0..4], &a[4..6], &a[6..8], &a[9..]);
                (iso, (d * 1000.0).round() as u64)
            }
            _ => (String::new(), 0),
        }
    };
    (st, s.text.trim().to_string(), start, ms)
}

const STRUCTURE: [&str; 13] =
    ["kw", "for", "iter", "if", "branch", "while", "try", "group", "return", "break", "continue", "error", "variable"];

fn step(n: &Node, unit_var: Option<&str>, unit: &mut Option<String>) -> StepResult {
    let (st, msg, start, ms) = status(n);
    let texts = |name: &str| n.all(name).map(|a| a.text.clone()).collect::<Vec<_>>();
    let (keyword, args) = match n.name.as_str() {
        "kw" => {
            let name = n.attr("name").unwrap_or("").to_string();
            let owner = n.attr("owner").or(n.attr("library"));
            let kw = match (owner, n.attr("type")) {
                (_, Some(t)) if t == "SETUP" || t == "TEARDOWN" => format!("{} ({})", name, t.to_lowercase()),
                (Some(o), _) if !o.is_empty() => format!("{o}.{name}"),
                _ => name,
            };
            (kw, texts("arg"))
        }
        "for" => {
            let mut a = texts("var");
            a.push(n.attr("flavor").unwrap_or("IN").to_string());
            a.extend(texts("value"));
            ("FOR".to_string(), a)
        }
        "iter" => (
            "ITERATION".to_string(),
            n.all("var").map(|v| format!("{} = {}", v.attr("name").unwrap_or(""), v.text)).collect(),
        ),
        "branch" => (n.attr("type").unwrap_or("BRANCH").to_string(), n.attr("condition").map(|c| vec![c.to_string()]).unwrap_or_default()),
        other => (other.to_uppercase(), texts("value")),
    };
    let mut log = vec![];
    for m in n.all("msg") {
        let t = m.text.trim_end().to_string();
        if let (Some(v), None) = (unit_var, unit.as_ref()) {
            if let Some(rest) = t.strip_prefix(&format!("${{{v}}} = ")) {
                *unit = Some(rest.trim().to_string());
            }
        }
        match m.attr("level") {
            Some("INFO") | None => log.push(t),
            Some(l) => log.push(format!("{l}: {t}")),
        }
    }
    let children: Vec<StepResult> =
        n.children.iter().filter(|c| STRUCTURE.contains(&c.name.as_str())).map(|c| step(c, unit_var, unit)).collect();
    let vars = if n.name == "kw" { texts("var") } else { vec![] };
    StepResult {
        keyword,
        args,
        assign: if vars.is_empty() { None } else { Some(vars.join(", ").trim_start_matches("${").trim_end_matches('}').to_string()) },
        status: st,
        message: msg,
        value: None,
        check: None,
        log,
        line: n.attr("line").and_then(|l| l.parse().ok()).unwrap_or(0),
        start,
        ms,
        children,
        note: n.child("doc").map(|d| d.text.clone()).filter(|d| !d.is_empty()),
    }
}

fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            o.push(c.to_ascii_lowercase());
        } else if !o.ends_with('-') && !o.is_empty() {
            o.push('-');
        }
    }
    o.trim_end_matches('-').to_string()
}

struct Walk<'a> {
    opt: &'a Import,
    unit: Option<String>,
    setup: Vec<StepResult>,
    teardown: Vec<StepResult>,
    tests: Vec<CaseResult>,
}

impl Walk<'_> {
    fn suite(&mut self, s: &Node, prefix: &str, top: bool) {
        let name = s.attr("name").unwrap_or("");
        let here = if top { String::new() } else { format!("{prefix}{name}.") };
        let uv = self.opt.unit_var.as_deref();
        for c in &s.children {
            match c.name.as_str() {
                "kw" => {
                    let mut st = step(c, uv, &mut self.unit);
                    if !top {
                        st.keyword = format!("{name}: {}", st.keyword);
                    }
                    if c.attr("type") == Some("TEARDOWN") {
                        self.teardown.push(st);
                    } else {
                        self.setup.push(st);
                    }
                }
                "test" => {
                    let (status, message, start, ms) = status(c);
                    let steps = c.children.iter().filter(|k| STRUCTURE.contains(&k.name.as_str())).map(|k| step(k, uv, &mut self.unit)).collect();
                    self.tests.push(CaseResult {
                        name: format!("{here}{}", c.attr("name").unwrap_or("")),
                        tags: c.all("tag").map(|t| t.text.clone()).collect(),
                        status,
                        message,
                        steps,
                        start,
                        ms,
                        line: c.attr("line").and_then(|l| l.parse().ok()).unwrap_or(0),
                        doc: c.child("doc").map(|d| d.text.clone()).unwrap_or_default(),
                    });
                }
                "suite" => self.suite(c, &here, false),
                _ => {}
            }
        }
    }
}

/// A Robot Framework output.xml as a TestCraft result.
pub fn import(text: &str, path: &str, opt: &Import) -> Result<RunResult, String> {
    let root = crate::xml::parse(text).map_err(|e| format!("{path}: {e}"))?;
    if root.name != "robot" {
        return Err(format!("{path}: not a Robot Framework output file (<{}>)", root.name));
    }
    let top = root.child("suite").ok_or(format!("{path}: no suite"))?;
    let mut w = Walk { opt, unit: opt.unit.clone(), setup: vec![], teardown: vec![], tests: vec![] };
    w.suite(top, "", true);
    let (st, msg, start, ms) = status(top);
    let source = top.attr("source").unwrap_or(path).to_string();
    // The suite's own text names the test, as for a TestCraft suite; without it, the names of its tests.
    let hash = match std::fs::read(&source) {
        Ok(b) if std::path::Path::new(&source).is_file() => crate::fnv64(&b),
        _ => crate::fnv64(w.tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join("\n").as_bytes()),
    };
    let name = top.attr("name").unwrap_or("").to_string();
    let failed_setup = w.setup.iter().find(|s| s.status == Status::Fail).map(|s| s.message.clone());
    let message = if !msg.is_empty() {
        msg
    } else if let Some(m) = failed_setup {
        format!("setup failed: {m}")
    } else {
        String::new()
    };
    Ok(RunResult {
        suite: name.clone(),
        doc: top.child("doc").map(|d| d.text.clone()).unwrap_or_default(),
        designed_by: opt.designed_by.clone(),
        requirements: opt.requirements.clone(),
        poc: None,
        revision: None,
        tests_app: opt.tests_app.clone().unwrap_or_else(|| slug(&name)),
        board: None,
        hash,
        source,
        stage: opt.stage.clone(),
        station: opt.station.clone(),
        unit: w.unit,
        inputs: opt.inputs.clone(),
        options: vec![],
        setup: w.setup,
        tests: w.tests,
        teardown: w.teardown,
        status: st,
        message,
        start,
        ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<robot generator="Robot 7" schemaversion="5">
<suite id="s1" name="Board Health" source="/nowhere/health.robot">
<kw name="Connect" owner="common" type="SETUP">
<kw name="Read Id" owner="board"><msg time="t" level="INFO">${uid} = 0x2C00AB</msg><var>${uid}</var>
<status status="PASS" start="2026-12-04T17:01:48.10" elapsed="0.02"/></kw>
<status status="PASS" start="2026-12-04T17:01:48.10" elapsed="0.03"/></kw>
<test id="s1-t1" name="Supply In Range" line="12">
<kw name="Should Be True" owner="BuiltIn"><arg>3.0 &lt; ${v} &lt; 3.6</arg>
<status status="FAIL" start="2026-12-04T17:01:49" elapsed="0.001">'3.0 &lt; 2.9 &lt; 3.6' should be true.</status></kw>
<tag>hil</tag>
<status status="FAIL" start="2026-12-04T17:01:49" elapsed="0.5">'3.0 &lt; 2.9 &lt; 3.6' should be true.</status>
</test>
<test id="s1-t2" name="Later" line="20"><tag>later</tag><status status="SKIP" start="2026-12-04T17:01:50" elapsed="0"/></test>
<status status="FAIL" start="2026-12-04T17:01:48" elapsed="2.5"/>
</suite>
</robot>"#;

    #[test]
    fn takes_a_robot_run() {
        let opt = Import { tests_app: None, stage: "ci".into(), station: None, unit: None, unit_var: Some("uid".into()), inputs: vec![], designed_by: None, requirements: vec![] };
        let r = import(OUT, "output.xml", &opt).unwrap();
        assert_eq!(r.tests_app, "board-health");
        assert_eq!(r.unit.as_deref(), Some("0x2C00AB"));
        assert_eq!(r.counts(), (0, 1, 1));
        assert_eq!(r.tests[0].tags, vec!["hil"]);
        assert!(r.tests[0].message.contains("2.9"));
        assert_eq!(r.setup[0].children[0].keyword, "board.Read Id");
        assert_eq!(r.ms, 2500);
    }
}
