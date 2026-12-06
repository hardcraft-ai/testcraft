// SPDX-License-Identifier: Apache-2.0
//! What a run leaves behind: output.json (everything), report.html (the verdict at a glance, statistics by
//! tag), log.html (every step with its arguments, value, check and time) and junit.xml for CI servers.
//! The pages are single files with the run inside: they open from disk, from a CI artefact or a web server.

use crate::run::{RunResult, Status};
use std::path::Path;

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn junit(r: &RunResult) -> String {
    let (_, f, s) = r.counts();
    let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    o += &format!(
        "<testsuite name=\"{}\" tests=\"{}\" failures=\"{f}\" skipped=\"{s}\" errors=\"0\" time=\"{:.3}\" timestamp=\"{}\">\n",
        xml(&r.suite),
        r.tests.len(),
        r.ms as f64 / 1000.0,
        xml(r.start.trim_end_matches('Z'))
    );
    o += "  <properties>\n";
    let mut props = vec![("tests_app", r.tests_app.clone()), ("stage", r.stage.clone()), ("suite_hash", r.hash.clone())];
    if let Some(u) = &r.unit {
        props.push(("unit", u.clone()));
    }
    for (k, v) in &r.inputs {
        props.push((k.as_str(), v.clone()));
    }
    for (k, v) in props {
        o += &format!("    <property name=\"{}\" value=\"{}\"/>\n", xml(k), xml(&v));
    }
    o += "  </properties>\n";
    for t in &r.tests {
        o += &format!("  <testcase classname=\"{}\" name=\"{}\" time=\"{:.3}\"", xml(&r.tests_app), xml(&t.name), t.ms as f64 / 1000.0);
        match t.status {
            Status::Pass => o += "/>\n",
            Status::Skip => o += &format!(">\n    <skipped message=\"{}\"/>\n  </testcase>\n", xml(&t.message)),
            Status::Fail => {
                let detail: Vec<String> = t
                    .steps
                    .iter()
                    .flat_map(|s| s.walk())
                    .filter(|s| s.status == Status::Fail && s.children.iter().all(|c| c.status != Status::Fail))
                    .map(|s| format!("line {}: {} {}: {}", s.line, s.keyword, s.args.join("  "), s.message))
                    .collect();
                o += &format!(
                    ">\n    <failure message=\"{}\">{}</failure>\n  </testcase>\n",
                    xml(&t.message),
                    xml(&detail.join("\n"))
                );
            }
        }
    }
    o += "</testsuite>\n";
    o
}

const PAGE: &str = include_str!("page.html");

/// report.html or log.html: the same page, opened at the summary or at the steps.
pub fn page(r: &RunResult, kind: &str) -> String {
    let data = r.to_json().write().replace("</", "<\\/");
    let title = format!("{} {}", r.suite, if kind == "log" { "Log" } else { "Report" });
    PAGE.replace("{{TITLE}}", &xml(&title)).replace("{{KIND}}", kind).replace("{{DATA}}", &data)
}

pub fn write_all(r: &RunResult, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let w = |name: &str, text: String| std::fs::write(dir.join(name), text).map_err(|e| format!("{name}: {e}"));
    w("output.json", r.to_json().pretty())?;
    w("junit.xml", junit(r))?;
    w("report.html", page(r, "report"))?;
    w("log.html", page(r, "log"))?;
    Ok(())
}
