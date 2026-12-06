// SPDX-License-Identifier: Apache-2.0
//! The history as a web site: one folder of static files for any web server, behind the login a team
//! already has. index.html draws what is running now and the queue (now.json, written by whoever runs the
//! benches), the latest result of each suite, every run, and each unit with its verdict per application;
//! runs.json is the history without the paths of the machine it was kept on; r/<run>/ holds each run's own
//! report and log pages. Made again whenever the history grows; the pages already there are kept.

use crate::history;
use crate::json::Json;
use std::path::Path;

const PAGE: &str = include_str!("web.html");

fn s(j: &Json, k: &str) -> String {
    j.get(k).and_then(Json::as_str).unwrap_or("").to_string()
}

pub struct Made {
    pub runs: usize,
    pub pages_new: usize,
    pub units: usize,
}

pub fn write(org: &str, dir: &Path, title: &str) -> Result<Made, String> {
    let io = |e: std::io::Error, p: &Path| format!("{}: {e}", p.display());
    std::fs::create_dir_all(dir.join("r")).map_err(|e| io(e, dir))?;
    let all = history::all(org);
    let mut pages_new = 0;
    let mut runs = vec![];
    for j in &all {
        let key = history::run_key(j);
        let mut r = j.clone();
        // The pages go along; the folders they were kept in stay on the machine that kept them.
        if let Some(out) = j.get("output").and_then(Json::as_str).map(Path::new) {
            let dest = dir.join("r").join(&key);
            let mut have = dest.join("report.html").exists();
            if !have && out.join("report.html").exists() {
                std::fs::create_dir_all(&dest).map_err(|e| io(e, &dest))?;
                for f in ["report.html", "log.html"] {
                    if out.join(f).exists() {
                        std::fs::copy(out.join(f), dest.join(f)).map_err(|e| io(e, &out.join(f)))?;
                    }
                }
                pages_new += 1;
                have = true;
            }
            if have {
                r.set("page", Json::str(format!("r/{key}/")));
            }
        }
        if let Json::Obj(v) = &mut r {
            v.retain(|(k, _)| k != "output");
        }
        let src = s(j, "source");
        if let Some(name) = Path::new(&src).file_name() {
            r.set("source", Json::str(name.to_string_lossy().to_string()));
        }
        r.set("key", Json::str(key));
        runs.push(r);
    }
    // Each unit's verdict for every application it was tested as, by the same rule as `testcraft unit`.
    let mut ids: Vec<String> = all.iter().map(|j| s(j, "unit")).filter(|u| !u.is_empty()).collect();
    ids.sort();
    ids.dedup();
    let units: Vec<Json> = ids
        .iter()
        .map(|id| {
            let mine: Vec<&Json> = all.iter().filter(|j| &s(j, "unit") == id).collect();
            let mut apps: Vec<String> = mine.iter().map(|j| s(j, "tests_app")).filter(|a| !a.is_empty()).collect();
            apps.sort();
            apps.dedup();
            let verdicts: Vec<Json> = apps
                .iter()
                .map(|a| {
                    let v = history::unit_verdict(&mine, a);
                    Json::obj(vec![("app", Json::str(a.as_str())), ("verdict", Json::str(v.verdict)), ("ok", Json::Bool(v.ok))])
                })
                .collect();
            Json::obj(vec![
                ("unit", Json::str(id.as_str())),
                ("runs", Json::Num(mine.len() as f64)),
                ("last", Json::str(mine.last().map(|j| s(j, "start")).unwrap_or_default())),
                ("apps", Json::Arr(verdicts)),
            ])
        })
        .collect();
    let n_units = units.len();
    let n_runs = runs.len();
    let data = Json::obj(vec![
        ("testcraft", Json::str(env!("CARGO_PKG_VERSION"))),
        ("org", Json::str(org)),
        ("title", Json::str(title)),
        ("made", Json::str(crate::time::now_iso())),
        ("runs", Json::Arr(runs)),
        ("units", Json::Arr(units)),
    ]);
    // Written beside and then moved: a reader never gets half a file.
    let put = |name: &str, text: &str| -> Result<(), String> {
        let tmp = dir.join(format!(".{name}.new"));
        std::fs::write(&tmp, text).map_err(|e| io(e, &tmp))?;
        std::fs::rename(&tmp, dir.join(name)).map_err(|e| io(e, &dir.join(name)))
    };
    put("runs.json", &data.write())?;
    let esc = title.replace('&', "&amp;").replace('<', "&lt;");
    put("index.html", &PAGE.replace("{{TITLE}}", &esc))?;
    Ok(Made { runs: n_runs, pages_new, units: n_units })
}
