// SPDX-License-Identifier: Apache-2.0
//! Running a suite: keywords one by one, values into variables, checks judged against their limits, every
//! step with its time and reason. A failed check marks the test failed but the test goes on, so every
//! value is measured and kept; any other failure ends the test. Teardown always runs.

use crate::json::Json;
use crate::limit::Limit;
use crate::suite::{Case, Step, Suite};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Pass,
    Fail,
    Skip,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Skip => "SKIP",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Check {
    /// The variable the value came from (`vdd` for `${vdd}`), the measurement's name.
    pub name: Option<String>,
    pub value: String,
    pub limit: String,
    pub unit: Option<String>,
    pub ok: bool,
}

#[derive(Clone, Debug)]
pub struct StepResult {
    pub keyword: String,
    pub args: Vec<String>,
    pub assign: Option<String>,
    pub status: Status,
    pub message: String,
    pub value: Option<String>,
    pub check: Option<Check>,
    /// Lines the keyword logged.
    pub log: Vec<String>,
    pub line: usize,
    pub start: String,
    pub ms: u64,
    /// Steps inside this one (a keyword made of keywords, a loop's rounds).
    pub children: Vec<StepResult>,
    /// The suite's words on what the step is for.
    pub note: Option<String>,
}

impl StepResult {
    /// This step and every step inside it, depth first.
    pub fn walk(&self) -> Vec<&StepResult> {
        let mut v = vec![self];
        for c in &self.children {
            v.extend(c.walk());
        }
        v
    }
}

#[derive(Clone, Debug)]
pub struct CaseResult {
    pub name: String,
    pub tags: Vec<String>,
    pub status: Status,
    pub message: String,
    pub steps: Vec<StepResult>,
    pub start: String,
    pub ms: u64,
    /// The test's line in its suite (0 when not known).
    pub line: usize,
    /// The suite's words on why the test is there.
    pub doc: String,
}

#[derive(Clone, Debug)]
pub struct RunResult {
    pub suite: String,
    /// The suite's words on what it is about.
    pub doc: String,
    pub designed_by: Option<String>,
    pub requirements: Vec<String>,
    /// Set for a proof-of-concept suite: its words on why.
    pub poc: Option<String>,
    pub revision: Option<String>,
    pub tests_app: String,
    pub board: Option<String>,
    pub hash: String,
    pub source: String,
    pub stage: String,
    pub station: Option<String>,
    pub unit: Option<String>,
    pub inputs: Vec<(String, String)>,
    pub options: Vec<String>,
    pub setup: Vec<StepResult>,
    pub tests: Vec<CaseResult>,
    pub teardown: Vec<StepResult>,
    pub status: Status,
    pub message: String,
    pub start: String,
    pub ms: u64,
}

pub struct Settings {
    pub stage: String,
    pub station: Option<String>,
    pub unit: Option<String>,
    pub inputs: Vec<(String, String)>,
    pub options: Vec<String>,
    /// Only tests whose name contains one of these (none = all).
    pub only: Vec<String>,
    /// The folder the suite is in: library commands and `run` start there.
    pub dir: std::path::PathBuf,
    /// Print each test's verdict as it ends.
    pub progress: bool,
    /// Every step and test as a JSON line on stderr as it ends (`{"event": "step" | "start" | "test", ..}`),
    /// for a view that lights up while the run goes on.
    pub events: bool,
}

struct Library {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

struct Runner<'a> {
    suite: &'a Suite,
    set: &'a Settings,
    vars: HashMap<String, String>,
    libs: HashMap<String, Library>,
    unit: Option<String>,
    /// Facts about the run learned while it runs (`record`): kept beside the inputs.
    recorded: Vec<(String, String)>,
    /// Where the steps now running belong: "setup", "teardown" or the test's name.
    current: String,
}

fn event(kind: &str, mut j: Json) -> String {
    if let Json::Obj(v) = &mut j {
        v.insert(0, ("event".to_string(), Json::str(kind)));
    }
    j.write()
}

fn shell(cmd: &str) -> Command {
    // "testcraft ..." (a Python library through `testcraft py`) is this very program, wherever it was started
    // from: a CI host may run a downloaded copy that is not on PATH.
    let own;
    let cmd = match (cmd.strip_prefix("testcraft "), std::env::current_exe()) {
        (Some(rest), Ok(exe)) if !cfg!(windows) => {
            own = format!("'{}' {rest}", exe.display().to_string().replace('\'', "'\\''"));
            own.as_str()
        }
        _ => cmd,
    };
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(cmd);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    }
}

impl<'a> Runner<'a> {
    fn subst(&self, s: &str) -> Result<String, String> {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("${") {
            out.push_str(&rest[..i]);
            let Some(j) = rest[i..].find('}') else {
                out.push_str(&rest[i..]);
                return Ok(out);
            };
            let name = &rest[i + 2..i + j];
            out.push_str(&self.lookup(name)?);
            rest = &rest[i + j + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// `${name}`, or a part of a JSON value by its path: `${reply.vdd}`, `${frames.0.data}`.
    fn lookup(&self, name: &str) -> Result<String, String> {
        if let Some(v) = self.vars.get(name) {
            return Ok(v.clone());
        }
        let mut parts = name.split('.');
        let first = parts.next().unwrap_or("");
        let Some(v) = self.vars.get(first) else {
            return Err(format!("no variable ${{{first}}}"));
        };
        let mut j = Json::parse(v).map_err(|_| format!("${{{name}}}: ${{{first}}} is not JSON: {v}"))?;
        let mut at = first.to_string();
        for p in parts {
            let next = match &j {
                Json::Arr(a) => p.parse::<usize>().ok().and_then(|i| a.get(i)).cloned(),
                Json::Obj(_) => j.get(p).cloned(),
                _ => None,
            };
            j = next.ok_or_else(|| {
                let has: Vec<String> = match &j {
                    Json::Obj(o) => o.iter().map(|(k, _)| k.clone()).collect(),
                    Json::Arr(a) => vec![format!("0..{}", a.len().saturating_sub(1))],
                    _ => vec![],
                };
                format!("${{{name}}}: no {p} in ${{{at}}}{}", if has.is_empty() { String::new() } else { format!(" (it has {})", has.join(", ")) })
            })?;
            at = format!("{at}.{p}");
        }
        Ok(match j {
            Json::Str(s) => s,
            other => other.write(),
        })
    }

    fn library(&mut self, name: &str) -> Result<&mut Library, String> {
        if !self.libs.contains_key(name) {
            let cmd = &self.suite.libraries.iter().find(|(n, _)| n == name).ok_or(format!("no library {name}"))?.1;
            let mut child = shell(cmd)
                .current_dir(&self.set.dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .map_err(|e| format!("library {name} ({cmd}) did not start: {e}"))?;
            let stdin = child.stdin.take().unwrap();
            let stdout = BufReader::new(child.stdout.take().unwrap());
            self.libs.insert(name.to_string(), Library { child, stdin, stdout });
        }
        Ok(self.libs.get_mut(name).unwrap())
    }

    /// One call to a library: a JSON line out, a JSON line back.
    fn call(&mut self, lib: &str, kw: &str, args: &[String], log: &mut Vec<String>) -> Result<Option<String>, String> {
        let unit = self.unit.clone();
        let stage = self.set.stage.clone();
        let l = self.library(lib)?;
        let mut req = Json::obj(vec![
            ("keyword", Json::str(kw)),
            ("args", Json::Arr(args.iter().map(|a| Json::str(a.as_str())).collect())),
            ("stage", Json::str(stage)),
        ]);
        if let Some(u) = unit {
            req.set("unit", Json::str(u));
        }
        writeln!(l.stdin, "{}", req.write()).and_then(|_| l.stdin.flush()).map_err(|e| format!("library {lib}: {e}"))?;
        let mut line = String::new();
        let n = l.stdout.read_line(&mut line).map_err(|e| format!("library {lib}: {e}"))?;
        if n == 0 {
            return Err(format!("library {lib} ended without an answer to {kw}"));
        }
        let ans = Json::parse(line.trim()).map_err(|e| format!("library {lib} answered other than JSON ({e}): {}", line.trim()))?;
        for x in ans.get("log").map(Json::as_arr).unwrap_or(&[]) {
            if let Some(s) = x.as_str() {
                log.push(s.to_string());
            }
        }
        if let Some(e) = ans.get("error").and_then(Json::as_str) {
            return Err(e.to_string());
        }
        Ok(match ans.get("value") {
            None | Some(Json::Null) => None,
            Some(Json::Str(s)) => Some(s.clone()),
            Some(v) => Some(v.write()),
        })
    }

    /// One step. Err = the test ends here; Ok with a failed check = the test fails and goes on.
    fn step(&mut self, st: &Step) -> StepResult {
        let start = crate::time::now_iso();
        let t0 = Instant::now();
        let mut r = StepResult {
            keyword: st.keyword.clone(),
            args: st.args.clone(),
            assign: st.assign.clone(),
            status: Status::Pass,
            message: String::new(),
            value: None,
            check: None,
            log: vec![],
            line: st.line,
            start,
            ms: 0,
            children: vec![],
            note: st.note.clone(),
        };
        let out = (|| -> Result<Option<String>, String> {
            let args: Vec<String> = st.args.iter().map(|a| self.subst(a)).collect::<Result<_, _>>()?;
            r.args = args.clone();
            match st.keyword.as_str() {
                "log" => {
                    r.log.push(args.join(" "));
                    Ok(None)
                }
                "set" => Ok(Some(args.join(" "))),
                "sleep" => {
                    let s: f64 = args[0].replace(',', ".").parse().map_err(|_| format!("sleep {}: not seconds", args[0]))?;
                    std::thread::sleep(std::time::Duration::from_secs_f64(s.max(0.0)));
                    Ok(None)
                }
                "unit" => {
                    self.unit = Some(args[0].clone());
                    self.vars.insert("unit".into(), args[0].clone());
                    Ok(None)
                }
                "record" => {
                    let v = args[1..].join(" ");
                    self.recorded.retain(|(k, _)| k != &args[0]);
                    self.recorded.push((args[0].clone(), v.clone()));
                    self.vars.insert(args[0].clone(), v);
                    Ok(None)
                }
                "fail" => Err(args.join(" ")),
                "should-contain" => {
                    if args[0].contains(&args[1]) {
                        Ok(None)
                    } else {
                        Err(format!("\"{}\" does not contain \"{}\"", args[0], args[1]))
                    }
                }
                "run" => {
                    let cmd = args.join(" ");
                    let o = shell(&cmd).current_dir(&self.set.dir).output().map_err(|e| format!("{cmd}: {e}"))?;
                    let text = String::from_utf8_lossy(&o.stdout).trim_end().to_string();
                    let err = String::from_utf8_lossy(&o.stderr).trim_end().to_string();
                    r.log.extend(err.lines().map(String::from));
                    if !o.status.success() {
                        let code = o.status.code().map(|c| c.to_string()).unwrap_or("a signal".into());
                        let last = err.lines().last().or(text.lines().last()).unwrap_or("");
                        return Err(format!("{cmd}: ended with {code}{}", if last.is_empty() { String::new() } else { format!(": {last}") }));
                    }
                    Ok(Some(text))
                }
                "check" => {
                    let words: Vec<&str> = args[1..].iter().flat_map(|a| a.split_whitespace()).collect();
                    let (lim, unit) = Limit::parse(&words)?;
                    let v = lim.judge(&args[0], unit.as_deref());
                    r.check = Some(Check { name: crate::suite::var_name(&st.args[0]).map(String::from), value: args[0].clone(), limit: lim.text(unit.as_deref()), unit, ok: v.ok });
                    r.message = v.reason;
                    if !v.ok {
                        r.status = Status::Fail;
                    }
                    Ok(None)
                }
                kw => match kw.split_once('.') {
                    Some((lib, name)) => {
                        let mut log = vec![];
                        let res = self.call(lib, name, &args, &mut log);
                        r.log.extend(log);
                        res
                    }
                    None => Err(format!("no keyword {kw}")),
                },
            }
        })();
        match out {
            Ok(v) => {
                if let (Some(name), Some(val)) = (&st.assign, &v) {
                    self.vars.insert(name.clone(), val.clone());
                } else if let Some(name) = &st.assign {
                    self.vars.insert(name.clone(), String::new());
                }
                r.value = v;
            }
            Err(e) => {
                r.status = Status::Fail;
                r.message = e;
            }
        }
        r.ms = t0.elapsed().as_millis() as u64;
        r
    }

    /// Steps until one fails other than by a check; the failure that ends it, and whether any check failed.
    fn steps(&mut self, steps: &[Step]) -> (Vec<StepResult>, Option<String>, Vec<String>) {
        let mut out = vec![];
        let mut failed_checks = vec![];
        for st in steps {
            if self.set.events {
                eprintln!("{}", event("begin", Json::obj(vec![("in", Json::str(self.current.as_str())), ("line", Json::Num(st.line as f64))])));
            }
            let r = self.step(st);
            if self.set.events {
                let mut j = step_json(&r);
                j.set("in", Json::str(self.current.as_str()));
                eprintln!("{}", event("step", j));
            }
            let stop = r.status == Status::Fail && r.check.is_none();
            if r.status == Status::Fail && r.check.is_some() {
                failed_checks.push(format!("{}: {}", st.args[0].trim_start_matches("${").trim_end_matches('}'), r.message));
            }
            let msg = r.message.clone();
            out.push(r);
            if stop {
                return (out, Some(msg), failed_checks);
            }
        }
        (out, None, failed_checks)
    }

    fn case(&mut self, c: &Case, setup_failed: Option<&str>) -> CaseResult {
        let start = crate::time::now_iso();
        let t0 = Instant::now();
        let mut r = CaseResult {
            name: c.name.clone(),
            tags: c.tags.clone(),
            status: Status::Pass,
            message: String::new(),
            steps: vec![],
            start,
            ms: 0,
            line: c.line,
            doc: c.doc.clone(),
        };
        if let Some(e) = setup_failed {
            r.status = Status::Fail;
            r.message = format!("setup failed: {e}");
        } else if let Some(w) = c.when.as_ref().filter(|w| !self.set.options.contains(w)) {
            r.status = Status::Skip;
            r.message = format!("option {w} not fitted");
        } else if !Suite::runs_in(c, &self.set.stage) {
            r.status = Status::Skip;
            r.message = format!("not run in stage {}", self.set.stage);
        } else {
            let (steps, stop, checks) = self.steps(&c.steps);
            r.steps = steps;
            let mut why: Vec<String> = checks;
            if let Some(e) = stop {
                why.push(e);
            }
            if !why.is_empty() {
                r.status = Status::Fail;
                r.message = why.join("; ");
            }
        }
        r.ms = t0.elapsed().as_millis() as u64;
        r
    }
}

pub fn run(suite: &Suite, source: &str, set: &Settings) -> Result<RunResult, String> {
    for i in &suite.inputs {
        if !set.inputs.iter().any(|(k, _)| k == i) {
            return Err(format!("input {i} is needed: --set {i}=VALUE"));
        }
    }
    for o in &set.options {
        if !suite.options.iter().any(|(id, _)| id == o) {
            return Err(format!("--option {o}: the suite has no option {o} ({})",
                suite.options.iter().map(|o| o.0.as_str()).collect::<Vec<_>>().join(", ")));
        }
    }
    let mut vars: HashMap<String, String> = set.inputs.iter().cloned().collect();
    vars.insert("stage".into(), set.stage.clone());
    if let Some(s) = &set.station {
        vars.insert("station".into(), s.clone());
    }
    if let Some(u) = &set.unit {
        vars.insert("unit".into(), u.clone());
    }
    let mut rn = Runner { suite, set, vars, libs: HashMap::new(), unit: set.unit.clone(), recorded: vec![], current: "setup".into() };
    let start = crate::time::now_iso();
    let t0 = Instant::now();
    let (setup, setup_stop, setup_checks) = rn.steps(&suite.setup);
    let setup_failed = setup_stop.or_else(|| setup_checks.first().cloned());
    let mut tests = vec![];
    for c in &suite.tests {
        if !set.only.is_empty() && !set.only.iter().any(|o| c.name.to_lowercase().contains(&o.to_lowercase())) {
            continue;
        }
        rn.current = c.name.clone();
        if set.events {
            eprintln!("{}", event("start", Json::obj(vec![("test", Json::str(c.name.as_str())), ("line", Json::Num(c.line as f64))])));
        }
        let r = rn.case(c, setup_failed.as_deref());
        if set.events {
            eprintln!(
                "{}",
                event(
                    "test",
                    Json::obj(vec![
                        ("test", Json::str(r.name.as_str())),
                        ("line", Json::Num(r.line as f64)),
                        ("status", Json::str(r.status.word())),
                        ("message", Json::str(r.message.as_str())),
                        ("ms", Json::Num(r.ms as f64)),
                    ])
                )
            );
        }
        if set.progress {
            eprintln!("{:<60} | {} |{}", r.name, r.status.word(), if r.message.is_empty() { String::new() } else { format!(" {}", r.message) });
        }
        tests.push(r);
    }
    rn.current = "teardown".into();
    let (teardown, td_stop, td_checks) = rn.steps(&suite.teardown);
    for (_, mut l) in rn.libs.drain() {
        drop(l.stdin);
        let _ = l.child.wait();
    }
    let failed = tests.iter().filter(|t| t.status == Status::Fail).count();
    let td_failed = td_stop.or_else(|| td_checks.first().cloned());
    let status = if failed > 0 || td_failed.is_some() || tests.is_empty() { Status::Fail } else { Status::Pass };
    let message = match (&setup_failed, &td_failed) {
        (Some(e), _) => format!("setup failed: {e}"),
        (_, Some(e)) => format!("teardown failed: {e}"),
        _ if tests.is_empty() => "no tests were run".into(),
        _ => String::new(),
    };
    Ok(RunResult {
        suite: suite.name.clone(),
        doc: suite.doc.clone(),
        designed_by: suite.designed_by.clone(),
        requirements: suite.requirements.clone(),
        poc: suite.poc.clone(),
        revision: suite.revision.clone(),
        tests_app: suite.tests_app.clone(),
        board: suite.board.clone(),
        hash: suite.hash.clone(),
        source: source.to_string(),
        stage: set.stage.clone(),
        station: set.station.clone(),
        unit: rn.unit.clone(),
        inputs: {
            let mut i: Vec<(String, String)> = set.inputs.iter().filter(|(k, _)| !rn.recorded.iter().any(|(r, _)| r == k)).cloned().collect();
            i.extend(rn.recorded.iter().cloned());
            i
        },
        options: set.options.clone(),
        setup,
        tests,
        teardown,
        status,
        message,
        start,
        ms: t0.elapsed().as_millis() as u64,
    })
}

fn step_json(s: &StepResult) -> Json {
    let mut j = Json::obj(vec![
        ("keyword", Json::str(s.keyword.as_str())),
        ("args", Json::Arr(s.args.iter().map(|a| Json::str(a.as_str())).collect())),
        ("status", Json::str(s.status.word())),
        ("line", Json::Num(s.line as f64)),
        ("start", Json::str(s.start.as_str())),
        ("ms", Json::Num(s.ms as f64)),
    ]);
    if let Some(a) = &s.assign {
        j.set("assign", Json::str(a.as_str()));
    }
    if let Some(n) = &s.note {
        j.set("note", Json::str(n.as_str()));
    }
    if let Some(v) = &s.value {
        j.set("value", Json::str(v.as_str()));
    }
    if !s.message.is_empty() {
        j.set("message", Json::str(s.message.as_str()));
    }
    if let Some(c) = &s.check {
        let mut cj = Json::obj(vec![
            ("value", Json::str(c.value.as_str())),
            ("limit", Json::str(c.limit.as_str())),
            ("ok", Json::Bool(c.ok)),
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
        j.set("check", cj);
    }
    if !s.log.is_empty() {
        j.set("log", Json::Arr(s.log.iter().map(|l| Json::str(l.as_str())).collect()));
    }
    if !s.children.is_empty() {
        j.set("steps", Json::Arr(s.children.iter().map(step_json).collect()));
    }
    j
}

impl RunResult {
    pub fn counts(&self) -> (usize, usize, usize) {
        let n = |s| self.tests.iter().filter(|t| t.status == s).count();
        (n(Status::Pass), n(Status::Fail), n(Status::Skip))
    }

    pub fn to_json(&self) -> Json {
        let opt = |o: &Option<String>| o.as_ref().map(|s| Json::str(s.as_str())).unwrap_or(Json::Null);
        let (p, f, s) = self.counts();
        Json::obj(vec![
            ("testcraft", Json::str(env!("CARGO_PKG_VERSION"))),
            ("suite", Json::str(self.suite.as_str())),
            ("doc", Json::str(self.doc.as_str())),
            ("designed_by", opt(&self.designed_by)),
            ("requirements", Json::Arr(self.requirements.iter().map(|r| Json::str(r.as_str())).collect())),
            ("poc", opt(&self.poc)),
            ("revision", opt(&self.revision)),
            ("tests_app", Json::str(self.tests_app.as_str())),
            ("board", opt(&self.board)),
            ("suite_hash", Json::str(self.hash.as_str())),
            ("source", Json::str(self.source.as_str())),
            ("stage", Json::str(self.stage.as_str())),
            ("station", opt(&self.station)),
            ("unit", opt(&self.unit)),
            ("inputs", Json::Obj(self.inputs.iter().map(|(k, v)| (k.clone(), Json::str(v.as_str()))).collect())),
            ("options", Json::Arr(self.options.iter().map(|o| Json::str(o.as_str())).collect())),
            ("status", Json::str(self.status.word())),
            ("message", Json::str(self.message.as_str())),
            ("start", Json::str(self.start.as_str())),
            ("ms", Json::Num(self.ms as f64)),
            ("counts", Json::obj(vec![("pass", Json::Num(p as f64)), ("fail", Json::Num(f as f64)), ("skip", Json::Num(s as f64))])),
            ("setup", Json::Arr(self.setup.iter().map(step_json).collect())),
            (
                "tests",
                Json::Arr(
                    self.tests
                        .iter()
                        .map(|t| {
                            Json::obj(vec![
                                ("name", Json::str(t.name.as_str())),
                                ("doc", Json::str(t.doc.as_str())),
                                ("tags", Json::Arr(t.tags.iter().map(|x| Json::str(x.as_str())).collect())),
                                ("line", Json::Num(t.line as f64)),
                                ("status", Json::str(t.status.word())),
                                ("message", Json::str(t.message.as_str())),
                                ("start", Json::str(t.start.as_str())),
                                ("ms", Json::Num(t.ms as f64)),
                                ("steps", Json::Arr(t.steps.iter().map(step_json).collect())),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("teardown", Json::Arr(self.teardown.iter().map(step_json).collect())),
        ])
    }
}
