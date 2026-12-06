// SPDX-License-Identifier: Apache-2.0
//! The testcraft command.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use testcraft::json::Json;
use testcraft::run::{self, Settings, Status};
use testcraft::suite::{Suite, BUILTIN, STAGES};
use testcraft::{history, report};

const USAGE: &str = "testcraft: keyword-driven tests for the boards you make, the same suite in CI and on the jig

Running a suite
  testcraft run SUITE.tc [--json] [--stage commit|merge|nightly|release|production|burn-in] [--set NAME=VALUE].. [--option NAME]..
                [--unit ID] [--station NAME] [--test WORD].. [--out DIR] [--org ORG] [--no-history]
      Runs the suite and writes DIR/report.html, log.html, junit.xml and output.json (DIR: results/<suite>-<time>
      beside the suite). --stage picks the tests tagged for it (default commit). CI stages build on each other:
      a test tagged commit runs at merge, nightly and release too; untagged tests run everywhere; ci = commit;
      --set gives the suite's inputs; --option says what is fitted on this unit; --test runs only tests whose
      name has WORD. The run goes to the organisation's history when there is one (testcraft init).
      Exit code: the number of failed tests (at most 250), 251 when the suite cannot be run.
      --json: the verdict, the failures with their lines and the paths of the pages as JSON on stdout.
      --events: each step and test as a JSON line on stderr as it ends, for a view that follows the run.
  testcraft check SUITE.tc.. [--json] [--strict]
      read the suites and say what is wrong (file:line: what), nothing is run; hints at what would make them easier
      to trust. --strict: what production and release runs require (no poc, designer, requirements, descriptions).
  testcraft import OUTPUT.xml.. [--tests APP] [--stage S] [--unit ID | --unit-var NAME] [--station NAME]
                [--set NAME=VALUE].. [--designed-by WHO] [--requirements WHAT].. [--out DIR] [--org ORG] [--no-history]
      Robot Framework runs into the history and the TestCraft pages (report.html, log.html beside each
      output.xml, or in DIR); output.xml.gz is read through gzip. --unit-var: the variable whose logged value is the unit's id.
  testcraft show SUITE.tc [--json]       the suite's tests, steps and limits (what an editor's view is drawn from)
  testcraft keywords [SUITE.tc]          the built-in keywords, and the suite's libraries
  testcraft py [--python PATH] MODULE[:CLASS] [ARG..]
      a Python module, or an object of its class made with ARGs, as a keyword library: in a suite,
      library  dut  testcraft py --python .venv/bin/python board:Board http://bench:8095
      Keywords by their Python names; `describe` lists them. Python: --python, TESTCRAFT_PYTHON or python3.

History (one per organisation in ~/TestCraft/<org>, TESTCRAFT_HOME to move it)
  testcraft init ORG                     a new history
  testcraft orgs                         the histories there are
  testcraft runs [--unit ID] [--tests APP] [--failed] [--last N] [--json]
  testcraft unit ID [--tests APP] [--json]
      a unit's runs and, with --tests, whether it has passed for that application: a unit passed for one
      application has not been tested for another
  testcraft add OUTPUT.json|DIR.. [--org ORG]
      runs made where the history is not (a CI runner, a jig without the network) into it: each run's
      output.json, or the folder it is in; its pages are copied into the history. A run already in is told and left.
  testcraft web DIR [--title TEXT] [--org ORG]
      the history as a static web site in DIR, for any web server behind your own login: what runs now and
      the queue (DIR/now.json when something writes it), where each suite stands, every run with its report
      and log, each unit with its verdict and its measured values run after run. Run it again when the history grows.
  Every history command takes --org ORG when there are several (else TESTCRAFT_ORG).

The benches' queue (one run at a time on each bench, whoever asks; benches and kinds of run in <org>/queue.json)
  testcraft queue serve [--listen ADDR] [--web-from IP].. [--site DIR] [--org ORG]
      the queue's server (default 127.0.0.1:3095). People reach it through a web server that does the login and
      passes their name (X-Authentik-Username) from a --web-from address; programs give the queue's token.
      --site: serves the pages `testcraft web DIR` made beside the API, for a queue with no web server in front.
  testcraft hold --bench NAME [--needs RES,..] [--what TEXT] [--ref REF] -- COMMAND..
      waits for the bench in the queue, runs COMMAND holding it, and lets go: COMMAND's exit code. For CI jobs
      and runs by hand, so they never meet another run on the bench. --needs: shared resources it must have too.
      COMMAND gets TC_JOB, TC_BENCH and each resource's TC_RES_<NAME> and its variables.
  Resources (queue.json \"resources\"): a probe, a port, a meter, by name; fixed to a bench (held for it all the
      time, so nothing outside the queue takes it) or shared (held for the run that needs it; kinds say \"needs\").
      Each names a command that holds it while it runs and prints a line starting `held`; docs/queue.md.
  testcraft agent --name NAME [--work DIR] [--org ORG]
      runs the kinds of run given to NAME in queue.json, as they come: once or as a series, each from a
      checkout at the ref asked, what they measure into the history. DIR: ~/TestCraft/agent.
  The queue's address: --server URL or TESTCRAFT_QUEUE (http://host:port); its token: --token-file FILE or
  TESTCRAFT_QUEUE_TOKEN (the server's own: <org>/queue-token, made on the first start).

  testcraft version
  testcraft help COMMAND, testcraft COMMAND --help    one command's part of this
";

struct Args {
    pos: Vec<String>,
    opts: HashMap<String, Vec<String>>,
    /// What follows `--`: a command to run.
    rest: Vec<String>,
}

const FLAGS: [&str; 7] = ["--no-history", "--failed", "--json", "--quiet", "--help", "--events", "--strict"];

/// One command's part of the help: its lines and the lines indented under them.
fn help_of(cmd: &str) -> Result<i32, String> {
    let mut out = String::new();
    let mut on = false;
    for l in USAGE.lines() {
        if let Some(rest) = l.strip_prefix("  testcraft ") {
            on = rest.split_whitespace().next() == Some(cmd);
        } else if !l.starts_with("      ") && !l.starts_with("                ") {
            on = false;
        }
        if on {
            out += l;
            out.push('\n');
        }
    }
    if out.is_empty() {
        return Err(format!("no command {cmd}; testcraft help"));
    }
    print!("{out}");
    Ok(0)
}

fn parse_args(raw: &[String]) -> Result<Args, String> {
    let mut a = Args { pos: vec![], opts: HashMap::new(), rest: vec![] };
    let mut i = 0;
    while i < raw.len() {
        let x = &raw[i];
        if x == "--" {
            a.rest = raw[i + 1..].to_vec();
            break;
        }
        if let Some(k) = x.strip_prefix("--") {
            if FLAGS.contains(&x.as_str()) {
                a.opts.entry(k.to_string()).or_default().push(String::new());
            } else {
                let v = raw.get(i + 1).ok_or(format!("{x} needs a value"))?;
                a.opts.entry(k.to_string()).or_default().push(v.clone());
                i += 1;
            }
        } else {
            a.pos.push(x.clone());
        }
        i += 1;
    }
    Ok(a)
}

impl Args {
    fn one(&self, k: &str) -> Option<&str> {
        self.opts.get(k).and_then(|v| v.last()).map(String::as_str)
    }
    fn all(&self, k: &str) -> Vec<String> {
        self.opts.get(k).cloned().unwrap_or_default()
    }
    fn flag(&self, k: &str) -> bool {
        self.opts.contains_key(k)
    }
    fn org(&self) -> Result<String, String> {
        if let Some(o) = self.one("org") {
            return Ok(o.to_string());
        }
        if let Some(o) = testcraft::default_org() {
            return Ok(o);
        }
        match history::orgs().as_slice() {
            [one] => Ok(one.clone()),
            [] => Err("no history yet: testcraft init ORG".into()),
            many => Err(format!("several histories ({}): --org ORG", many.join(", "))),
        }
    }
}

fn read_suite(path: &str) -> Result<(Suite, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    Suite::parse(&text).map(|s| (s, text)).map_err(|errs| {
        let mut m = format!("{path}:");
        for e in errs {
            m += &format!("\n  {e}");
        }
        m
    })
}

fn stamp() -> String {
    testcraft::time::now_iso().replace([':', '-'], "").replace('T', "-").trim_end_matches('Z').to_string()
}

fn cmd_run(a: &Args) -> Result<i32, String> {
    let path = a.pos.get(1).ok_or("testcraft run SUITE.tc")?;
    let (suite, _) = read_suite(path)?;
    let stage = a.one("stage").unwrap_or("commit").to_string();
    if !STAGES.contains(&stage.as_str()) {
        return Err(format!("--stage {stage}: one of {}", STAGES.join(", ")));
    }
    // What is sold is tested by a finished suite: designed from the requirements, every test and limit explained.
    if stage == "production" || stage == "release" {
        let p = strict(&suite);
        if !p.is_empty() {
            let lines: Vec<String> = p.iter().map(|(l, m)| if *l > 0 { format!("  line {l}: {m}") } else { format!("  {m}") }).collect();
            return Err(format!("{path}: not ready for {stage}:\n{}", lines.join("\n")));
        }
    }
    let mut inputs = vec![];
    for kv in a.all("set") {
        let (k, v) = kv.split_once('=').ok_or(format!("--set {kv}: NAME=VALUE"))?;
        inputs.push((k.to_string(), v.to_string()));
    }
    let dir = Path::new(path).parent().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).unwrap_or(PathBuf::from("."));
    let set = Settings {
        stage,
        station: a.one("station").map(String::from),
        unit: a.one("unit").map(String::from),
        inputs,
        options: a.all("option"),
        only: a.all("test"),
        dir: dir.clone(),
        progress: !a.flag("quiet") && !a.flag("json") && !a.flag("events"),
        events: a.flag("events"),
    };
    let org = if a.flag("no-history") { None } else { a.org().ok() };
    // The suite by its full path, so an editor finds it whoever ran it and from where.
    let full_src = std::fs::canonicalize(path).map(|p| p.display().to_string()).unwrap_or(path.clone());
    let result = run::run(&suite, &full_src, &set)?;
    let out = match a.one("out") {
        Some(o) => PathBuf::from(o),
        None => dir.join("results").join(format!("{}-{}", suite.tests_app, stamp())),
    };
    report::write_all(&result, &out)?;
    let (p, f, s) = result.counts();
    let json = a.flag("json");
    if json {
        let full = std::fs::canonicalize(&out).unwrap_or(out.clone());
        let failed: Vec<Json> = result
            .tests
            .iter()
            .filter(|t| t.status == Status::Fail)
            .map(|t| Json::obj(vec![("name", Json::str(t.name.as_str())), ("line", Json::Num(t.line as f64)), ("message", Json::str(t.message.as_str()))]))
            .collect();
        println!(
            "{}",
            Json::obj(vec![
                ("status", Json::str(result.status.word())),
                ("passed", Json::Num(p as f64)),
                ("failed", Json::Num(f as f64)),
                ("skipped", Json::Num(s as f64)),
                ("message", Json::str(result.message.as_str())),
                ("failures", Json::Arr(failed)),
                ("unit", result.unit.as_ref().map(|u| Json::str(u.as_str())).unwrap_or(Json::Null)),
                ("output", Json::str(full.join("output.json").display().to_string())),
                ("report", Json::str(full.join("report.html").display().to_string())),
                ("log", Json::str(full.join("log.html").display().to_string())),
            ])
            .pretty()
        );
    } else {
        println!("{}: {} ({p} passed, {f} failed, {s} skipped){}", suite.name, result.status.word(),
            if result.message.is_empty() { String::new() } else { format!(": {}", result.message) });
        println!("Report: {}", out.join("report.html").display());
        println!("Log:    {}", out.join("log.html").display());
    }
    match (&org, &result.unit) {
        (Some(org), _) => {
            let full = std::fs::canonicalize(&out).unwrap_or(out.clone());
            let f = history::append(org, &history::record(&result, Some(&full)))?;
            if !json {
                println!("History: {}", f.display());
            }
            if result.unit.is_none() && !json {
                println!("  (no unit id: the run is kept but belongs to no unit; give one with `unit ID` or --unit)");
            }
        }
        (None, Some(_)) if !a.flag("no-history") && !json => println!("History: none kept (testcraft init ORG to keep every run)"),
        _ => {}
    }
    let failed = f + if result.status == Status::Fail && f == 0 { 1 } else { 0 };
    Ok(failed.min(250) as i32)
}

/// A file's text; a `.gz` file through the system's gzip.
fn read_text(p: &str) -> Result<String, String> {
    if p.ends_with(".gz") {
        let o = std::process::Command::new("gzip").arg("-dc").arg(p).output().map_err(|e| format!("{p}: gzip: {e}"))?;
        if !o.status.success() {
            return Err(format!("{p}: gzip: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        return String::from_utf8(o.stdout).map_err(|_| format!("{p}: not UTF-8"));
    }
    std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))
}

fn cmd_import(a: &Args) -> Result<i32, String> {
    if a.pos.len() < 2 {
        return Err("testcraft import OUTPUT.xml..".into());
    }
    let stage = a.one("stage").unwrap_or("commit").to_string();
    if !STAGES.contains(&stage.as_str()) {
        return Err(format!("--stage {stage}: one of {}", STAGES.join(", ")));
    }
    let mut inputs = vec![];
    for kv in a.all("set") {
        let (k, v) = kv.split_once('=').ok_or(format!("--set {kv}: NAME=VALUE"))?;
        inputs.push((k.to_string(), v.to_string()));
    }
    let opt = testcraft::robot::Import {
        tests_app: a.one("tests").map(String::from),
        stage,
        station: a.one("station").map(String::from),
        unit: a.one("unit").map(String::from),
        unit_var: a.one("unit-var").map(String::from),
        inputs,
        designed_by: a.one("designed-by").map(String::from),
        requirements: a.all("requirements"),
    };
    let org = if a.flag("no-history") { None } else { a.org().ok() };
    let several = a.pos.len() > 2;
    let mut failed = 0;
    let mut skipped = 0;
    for p in &a.pos[1..] {
        // One unreadable file (one still being written, one cut short) is told and skipped, the rest go in.
        let r = match read_text(p).and_then(|t| testcraft::robot::import(&t, p, &opt)) {
            Ok(r) => r,
            Err(e) if several => {
                eprintln!("testcraft: skipped {e}");
                skipped += 1;
                continue;
            }
            Err(e) => return Err(e),
        };
        let out = match a.one("out") {
            Some(o) if several => PathBuf::from(o).join(Path::new(p).parent().and_then(|d| d.file_name()).unwrap_or_default()),
            Some(o) => PathBuf::from(o),
            None => Path::new(p).parent().map(|d| d.join("testcraft")).unwrap_or(PathBuf::from("testcraft")),
        };
        report::write_all(&r, &out)?;
        let (ps, f, s) = r.counts();
        println!("{p}: {} {} ({ps} passed, {f} failed, {s} skipped){} -> {}", r.suite, r.status.word(),
            r.unit.as_ref().map(|u| format!(", unit {u}")).unwrap_or_default(), out.join("report.html").display());
        if r.status == Status::Fail {
            failed += 1;
        }
        if let Some(org) = &org {
            let full = std::fs::canonicalize(&out).unwrap_or(out.clone());
            history::append(org, &history::record(&r, Some(&full)))?;
        }
    }
    if let Some(org) = &org {
        println!("History: {org} ({} run(s) added)", a.pos.len() - 1 - skipped);
    }
    if skipped > 0 {
        println!("{skipped} file(s) skipped");
    }
    Ok(failed.min(250))
}

fn cmd_check(a: &Args) -> Result<i32, String> {
    if a.pos.len() < 2 {
        return Err("testcraft check SUITE.tc..".into());
    }
    let json = a.flag("json");
    let mut bad = 0;
    let mut problems = vec![];
    for p in &a.pos[1..] {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
        match Suite::parse(&text) {
            Ok(s) if !json => {
                let st = a.flag("strict");
                let found = if st { strict(&s) } else { hints(&s) };
                if st && !found.is_empty() {
                    bad += 1;
                    println!("{p}: not ready for production or release");
                } else {
                    println!("{p}: {} tests for {}{}, ok", s.tests.len(), s.tests_app, s.revision.as_ref().map(|r| format!(", revision {r}")).unwrap_or_default());
                }
                for h in found {
                    println!("{p}:{}: {}{}", if h.0 > 0 { h.0.to_string() } else { "-".into() }, if st { "" } else { "hint: " }, h.1);
                }
            }
            Ok(s) => {
                if a.flag("strict") {
                    let found = strict(&s);
                    if !found.is_empty() {
                        bad += 1;
                    }
                    for (line, msg) in found {
                        problems.push(Json::obj(vec![
                            ("file", Json::str(p.as_str())),
                            ("line", Json::Num(line as f64)),
                            ("message", Json::str(msg)),
                        ]));
                    }
                }
            }
            Err(errs) => {
                bad += 1;
                for e in errs {
                    // "line N: message" carries its line; the others belong to the whole suite.
                    let (line, msg) = match e.strip_prefix("line ").and_then(|r| r.split_once(": ")) {
                        Some((n, m)) if n.parse::<usize>().is_ok() => (n.parse().unwrap(), m.to_string()),
                        _ => (0usize, e.clone()),
                    };
                    if json {
                        problems.push(Json::obj(vec![
                            ("file", Json::str(p.as_str())),
                            ("line", Json::Num(line as f64)),
                            ("message", Json::str(msg)),
                        ]));
                    } else {
                        println!("{p}:{}: {msg}", if line > 0 { line.to_string() } else { "-".into() });
                    }
                }
            }
        }
    }
    if json {
        println!("{}", Json::Arr(problems).pretty());
    }
    Ok(bad)
}

/// What stops a suite from testing products (production and release): a proof of concept, or anything `hints` finds.
fn strict(s: &Suite) -> Vec<(usize, String)> {
    if s.poc.is_some() {
        return vec![(0, "a proof of concept (poc) tests no products: make the first production revision, its tests designed by an outsider from the requirements".into())];
    }
    hints(s)
}

/// What would make the suite easier to trust and read; not mistakes.
fn hints(s: &Suite) -> Vec<(usize, String)> {
    let mut h = vec![];
    if s.doc.is_empty() {
        h.push((1, "no description: say at the top, in a comment, what the suite tests and why".into()));
    }
    if s.poc.is_some() {
        // A proof of concept is written from the code on purpose: no designer to name, no requirements yet.
        return h.into_iter().take(1).collect();
    }
    if s.designed_by.is_none() {
        h.push((0, "who designed the tests is not recorded (designed-by): best someone other than the firmware's author".into()));
    }
    if s.requirements.is_empty() {
        h.push((0, "what the tests were designed from is not recorded (requirements): a datasheet, the spec".into()));
    }
    for t in &s.tests {
        if t.doc.is_empty() {
            h.push((t.line, format!("\"{}\" has no description: why is it there, what does a failure tell?", t.name)));
        }
        for st in t.steps.iter().filter(|st| st.keyword == "check" && st.note.is_none()) {
            h.push((st.line, "the limit's source is not given: a comment saying where it comes from".into()));
        }
    }
    h
}

const BRIDGE: &str = include_str!("bridge.py");

fn cmd_py(a: &Args) -> Result<i32, String> {
    let spec = a.pos.get(1).ok_or("testcraft py MODULE[:CLASS] [ARG..]")?;
    let py = a
        .one("python")
        .map(String::from)
        .or_else(|| std::env::var("TESTCRAFT_PYTHON").ok().filter(|p| !p.is_empty()))
        .unwrap_or_else(|| if cfg!(windows) { "python".into() } else { "python3".into() });
    let st = std::process::Command::new(&py)
        .arg("-c")
        .arg(BRIDGE)
        .arg(spec)
        .args(&a.pos[2..])
        .status()
        .map_err(|e| format!("{py}: {e}"))?;
    Ok(st.code().unwrap_or(251))
}

fn cmd_keywords(a: &Args) -> Result<i32, String> {
    println!("Built-in keywords:");
    for (_, _, h) in BUILTIN {
        println!("  {h}");
    }
    if let Some(p) = a.pos.get(1) {
        let (s, _) = read_suite(p)?;
        if !s.libraries.is_empty() {
            println!("\nLibraries of {p} (LIBRARY.keyword ARG..; a program answering one JSON line per call):");
            for (n, c) in &s.libraries {
                println!("  {n:<12} {c}");
            }
        }
    }
    Ok(0)
}

fn s(j: &Json, k: &str) -> String {
    j.get(k).and_then(Json::as_str).unwrap_or("").to_string()
}

fn cmd_runs(a: &Args) -> Result<i32, String> {
    let org = a.org()?;
    let all = history::all(&org);
    let mut v: Vec<&Json> = all
        .iter()
        .filter(|j| a.one("unit").is_none_or(|u| s(j, "unit") == u))
        .filter(|j| a.one("tests").is_none_or(|t| s(j, "tests_app") == t))
        .filter(|j| !a.flag("failed") || s(j, "status") == "FAIL")
        .collect();
    let last: usize = a.one("last").and_then(|n| n.parse().ok()).unwrap_or(30);
    if v.len() > last {
        v.drain(..v.len() - last);
    }
    if a.flag("json") {
        println!("{}", Json::Arr(v.into_iter().cloned().collect()).pretty());
        return Ok(0);
    }
    for j in v {
        let c = j.get("counts");
        let n = |k| c.and_then(|c| c.get(k)).and_then(Json::as_f64).unwrap_or(0.0) as u64;
        println!(
            "{}  {:<4}  {:<16} {:<10} {:<26} {}/{}/{}  {}",
            s(j, "start"),
            s(j, "status"),
            s(j, "tests_app"),
            s(j, "stage"),
            j.get("unit").and_then(Json::as_str).unwrap_or("-"),
            n("pass"),
            n("fail"),
            n("skip"),
            s(j, "message").lines().next().unwrap_or("")
        );
    }
    Ok(0)
}

fn cmd_unit(a: &Args) -> Result<i32, String> {
    let id = a.pos.get(1).ok_or("testcraft unit ID")?;
    let org = a.org()?;
    let all = history::all(&org);
    let mine: Vec<&Json> = all.iter().filter(|j| &s(j, "unit") == id).collect();
    let verdict = a.one("tests").map(|app| history::unit_verdict(&mine, app));
    if a.flag("json") {
        let mut j = Json::obj(vec![("unit", Json::str(id.as_str())), ("runs", Json::Arr(mine.iter().map(|j| (*j).clone()).collect()))]);
        if let Some(v) = &verdict {
            j.set("verdict", Json::str(v.verdict.as_str()));
            j.set("ok", Json::Bool(v.ok));
        }
        println!("{}", j.pretty());
        return Ok(verdict.map(|v| if v.ok { 0 } else { 1 }).unwrap_or(0));
    }
    if mine.is_empty() {
        println!("{id}: no runs in {org}");
    }
    for j in &mine {
        println!("{}  {:<4}  {:<16} {:<10} {}", s(j, "start"), s(j, "status"), s(j, "tests_app"), s(j, "stage"), s(j, "message"));
        for t in j.get("tests").map(Json::as_arr).unwrap_or(&[]) {
            if s(t, "status") == "FAIL" {
                println!("      FAIL {}: {}", s(t, "name"), s(t, "message"));
            }
        }
    }
    if let Some(v) = &verdict {
        println!("\n{id}: {}", v.verdict);
        return Ok(if v.ok { 0 } else { 1 });
    }
    Ok(0)
}

fn cmd_add(a: &Args) -> Result<i32, String> {
    if a.pos.len() < 2 {
        return Err("testcraft add OUTPUT.json|DIR..".into());
    }
    let org = a.org()?;
    let mut have: std::collections::HashSet<String> = history::all(&org).iter().map(history::run_key).collect();
    let (mut added, mut there) = (0, 0);
    for p in &a.pos[1..] {
        let path = Path::new(p);
        let file = if path.is_dir() { path.join("output.json") } else { path.to_path_buf() };
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let j = Json::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if j.get("suite").and_then(Json::as_str).is_none() || j.get("start").and_then(Json::as_str).is_none() {
            return Err(format!("{}: not a TestCraft run's output.json", file.display()));
        }
        let key = history::run_key(&j);
        if !have.insert(key.clone()) {
            println!("{}: {} {} already in {org}", file.display(), s(&j, "suite"), s(&j, "start"));
            there += 1;
            continue;
        }
        // The pages go with the run into the history: the runner's folder is gone with its next job.
        let stamp: String = s(&j, "start").chars().filter(|c| c.is_ascii_digit()).take(14).collect();
        let dest = history::dir(&org).join("pages").join(format!("{stamp}-{}", &key[..8]));
        std::fs::create_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let from = file.parent().unwrap_or(Path::new("."));
        for f in ["output.json", "report.html", "log.html", "junit.xml"] {
            if from.join(f).exists() {
                std::fs::copy(from.join(f), dest.join(f)).map_err(|e| format!("{}: {e}", from.join(f).display()))?;
            }
        }
        history::append(&org, &history::record_json(j.clone(), Some(&dest)))?;
        println!("{}: {} {} {} -> {org}", file.display(), s(&j, "suite"), s(&j, "status"), s(&j, "start"));
        added += 1;
    }
    println!("History: {org} ({added} run(s) added{})", if there > 0 { format!(", {there} already there") } else { String::new() });
    Ok(0)
}

fn queue_client(a: &Args) -> Result<testcraft::queue::Client, String> {
    let server = a.one("server").map(String::from).or(std::env::var("TESTCRAFT_QUEUE").ok()).ok_or("no queue: --server URL or TESTCRAFT_QUEUE")?;
    let token = match a.one("token-file") {
        Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?.trim().to_string(),
        None => std::env::var("TESTCRAFT_QUEUE_TOKEN").map_err(|_| "no token: --token-file FILE or TESTCRAFT_QUEUE_TOKEN".to_string())?,
    };
    let host = std::process::Command::new("hostname").arg("-s").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let user = std::env::var("USER").or(std::env::var("USERNAME")).unwrap_or_default();
    let who = a.one("who").map(String::from).unwrap_or(format!("{user}@{host}"));
    Ok(testcraft::queue::Client { server, token, who })
}

fn cmd_queue(a: &Args) -> Result<i32, String> {
    match a.pos.get(1).map(String::as_str) {
        Some("serve") => {
            let org = a.org()?;
            let tf = history::dir(&org).join("queue-token");
            if !tf.exists() {
                let mut b = [0u8; 24];
                std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).map_err(|e| format!("/dev/urandom: {e}"))?;
                let t: String = b.iter().map(|x| format!("{x:02x}")).collect();
                std::fs::write(&tf, t + "\n").map_err(|e| format!("{}: {e}", tf.display()))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tf, std::fs::Permissions::from_mode(0o600));
                }
                println!("the queue's token: {}", tf.display());
            }
            let token = std::fs::read_to_string(&tf).map_err(|e| format!("{}: {e}", tf.display()))?.trim().to_string();
            let mut web = vec![];
            for w in a.all("web-from") {
                web.push(w.parse().map_err(|_| format!("--web-from {w}: an IP address"))?);
            }
            testcraft::queue::serve(&org, a.one("listen").unwrap_or("127.0.0.1:3095"), token, web, a.one("site").map(PathBuf::from))?;
            Ok(0)
        }
        _ => Err("testcraft queue serve".into()),
    }
}

fn cmd_hold(a: &Args) -> Result<i32, String> {
    let bench = a.one("bench").ok_or("testcraft hold --bench NAME -- COMMAND..")?;
    if a.rest.is_empty() {
        return Err("testcraft hold --bench NAME -- COMMAND..: no command".into());
    }
    let c = queue_client(a)?;
    let what = a.one("what").map(String::from).unwrap_or(a.rest.join(" "));
    let needs: Vec<String> = a.one("needs").unwrap_or("").split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect();
    testcraft::queue::hold(&c, bench, &what, a.one("ref"), &needs, &a.rest)
}

fn cmd_agent(a: &Args) -> Result<i32, String> {
    let name = a.one("name").ok_or("testcraft agent --name NAME")?;
    let c = queue_client(a)?;
    let work = a.one("work").map(PathBuf::from).unwrap_or(testcraft::home().join("agent"));
    let org = a.one("org").map(String::from).or(testcraft::default_org());
    testcraft::queue::agent(&c, name, &work, org.as_deref())?;
    Ok(0)
}

fn cmd_web(a: &Args) -> Result<i32, String> {
    let dir = a.pos.get(1).ok_or("testcraft web DIR")?;
    let org = a.org()?;
    let title = a.one("title").map(String::from).unwrap_or(format!("TestCraft · {org}"));
    let m = testcraft::web::write(&org, Path::new(dir), &title)?;
    println!("{dir}: {} runs, {} units, {} new run page(s)", m.runs, m.units, m.pages_new);
    Ok(0)
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let a = match parse_args(&raw) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("testcraft: {e}");
            std::process::exit(251);
        }
    };
    let res = match a.pos.first().map(String::as_str) {
        Some(cmd) if a.flag("help") => help_of(cmd),
        Some("run") => cmd_run(&a),
        Some("check") => cmd_check(&a),
        Some("import") => cmd_import(&a),
        Some("keywords") => cmd_keywords(&a),
        Some("show") => {
            let p = a.pos.get(1).ok_or("testcraft show SUITE.tc".to_string());
            p.and_then(|p| read_suite(p)).map(|(s, _)| {
                if a.flag("json") {
                    println!("{}", s.to_json().pretty());
                } else {
                    println!("{} (tests {}){}", s.name, s.tests_app, s.board.as_ref().map(|b| format!(" on {b}")).unwrap_or_default());
                    for t in &s.tests {
                        println!("  {:>4}  {}{}", t.line, t.name, if t.tags.is_empty() { String::new() } else { format!("  [{}]", t.tags.join(" ")) });
                        for st in t.steps.iter().filter(|st| st.keyword == "check") {
                            println!("          {} {}", st.args[0], st.args[1..].join(" "));
                        }
                    }
                }
                0
            })
        }
        Some("py") => cmd_py(&a),
        Some("runs") => cmd_runs(&a),
        Some("add") => cmd_add(&a),
        Some("queue") => cmd_queue(&a),
        Some("hold") => cmd_hold(&a),
        Some("agent") => cmd_agent(&a),
        Some("web") => cmd_web(&a),
        Some("unit") => cmd_unit(&a),
        Some("init") => a.pos.get(1).ok_or("testcraft init ORG".to_string()).and_then(|o| {
            let d = history::init(o)?;
            println!("{o}: {}", d.display());
            Ok(0)
        }),
        Some("orgs") => {
            for o in history::orgs() {
                println!("{o}");
            }
            Ok(0)
        }
        Some("version") | Some("--version") => {
            println!("testcraft {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        Some("help") if a.pos.len() > 1 => help_of(&a.pos[1]),
        None | Some("help") | Some("--help") | Some("-h") => {
            print!("{USAGE}");
            Ok(0)
        }
        Some(x) => Err(format!("no command {x}; testcraft help")),
    };
    match res {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("testcraft: {e}");
            std::process::exit(251);
        }
    }
}
