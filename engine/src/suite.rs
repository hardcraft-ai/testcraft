// SPDX-License-Identifier: Apache-2.0
//! A test suite as text: settings, setup, tests and teardown. Cells are separated by two or more spaces or a
//! tab, so a cell may hold single spaces. Format: docs/suites.md.

use crate::limit::Limit;

/// Where a suite is run. The CI stages build on each other: commit < merge < nightly < release, and a test tagged
/// for one runs in it and in every later one. production (every unit on the jig) and burn-in (a long run) stand
/// alone. `ci` is the old name of commit. A test with no stage tag runs everywhere.
pub const STAGES: [&str; 7] = ["commit", "merge", "nightly", "release", "production", "burn-in", "ci"];

/// The CI stages in their order.
pub const CI_ORDER: [&str; 4] = ["commit", "merge", "nightly", "release"];

fn ci_rank(stage: &str) -> Option<usize> {
    let s = if stage == "ci" { "commit" } else { stage };
    CI_ORDER.iter().position(|x| *x == s)
}

#[derive(Clone, Debug)]
pub struct Step {
    /// `${name}` the keyword's value is kept in.
    pub assign: Option<String>,
    pub keyword: String,
    pub args: Vec<String>,
    pub line: usize,
    /// What the step is for, in words: the comment above it or at the end of its line.
    pub note: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub tags: Vec<String>,
    /// The option (something fitted on the unit) the test needs.
    pub when: Option<String>,
    pub steps: Vec<Step>,
    pub line: usize,
    /// Why the test is there and what it tells about the board: the comments just above `test` and just under it.
    pub doc: String,
}

#[derive(Clone, Debug, Default)]
pub struct Suite {
    pub name: String,
    /// What the suite is about: the comments at the top of the file.
    pub doc: String,
    /// What the suite tests: the application on the board. A unit passed for one has not been tested for another.
    pub tests_app: String,
    pub board: Option<String>,
    /// Who designed the tests, e.g. "independent agent" or a name: not the one who wrote the firmware.
    pub designed_by: Option<String>,
    /// What the tests were designed from: requirements, datasheets, the spec; not the code under test.
    pub requirements: Vec<String>,
    /// A proof of concept: tests written quickly from the code by its developer, why in words. Its passes are
    /// kept but prove nothing about the requirements.
    pub poc: Option<String>,
    /// The suite's revision, in words: "1", "B". Kept with every run, so a unit's pass names the tests it passed.
    pub revision: Option<String>,
    pub options: Vec<(String, String)>,
    /// Inputs the run must be given (`--set NAME=VALUE`): the firmware flashed, the serial written.
    pub inputs: Vec<String>,
    /// Keyword libraries: name and the command that starts it.
    pub libraries: Vec<(String, String)>,
    pub setup: Vec<Step>,
    pub teardown: Vec<Step>,
    pub tests: Vec<Case>,
    /// The suite text's fingerprint: the same text, the same test.
    pub hash: String,
}

/// The cells of a line: split on a tab or two or more spaces.
pub fn cells(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in line.split('\t') {
        let mut cur = String::new();
        let mut spaces = 0;
        for ch in part.chars() {
            if ch == ' ' {
                spaces += 1;
                continue;
            }
            if spaces >= 2 && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            } else if spaces == 1 && !cur.is_empty() {
                cur.push(' ');
            }
            spaces = 0;
            cur.push(ch);
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// `${name}` → `name`.
pub fn var_name(cell: &str) -> Option<&str> {
    let n = cell.strip_prefix("${")?.strip_suffix('}')?;
    if name_ok(n) {
        Some(n)
    } else {
        None
    }
}

enum Block {
    None,
    Setup,
    Teardown,
    Test,
}

/// Keywords every suite has, with their least number of arguments.
pub const BUILTIN: [(&str, usize, &str); 9] = [
    ("log", 1, "log TEXT..                 a line in the log"),
    ("run", 1, "run COMMAND [ARG..]        a program; its output is the value, an exit code other than 0 fails"),
    ("check", 2, "check VALUE LIMIT [UNIT]    VALUE against MIN .. MAX, >= MIN, <= MAX, == V or != V; the test goes on"),
    ("set", 1, "set VALUE                  the value itself, for ${name} = set VALUE"),
    ("sleep", 1, "sleep SECONDS"),
    ("unit", 1, "unit ID                    the unit under test: its chip's own id, the key of its history"),
    ("record", 2, "record NAME VALUE..        a fact about the run kept with it, beside the inputs: the instrument's id, its version"),
    ("fail", 1, "fail TEXT                  fails the test here"),
    ("should-contain", 2, "should-contain TEXT PART  fails when TEXT does not contain PART"),
];

impl Suite {
    pub fn parse(text: &str) -> Result<Suite, Vec<String>> {
        let mut s = Suite { hash: crate::fnv64(text.as_bytes()), ..Default::default() };
        let mut errs = Vec::new();
        let mut block = Block::None;
        // Comments are part of the suite: a block at the top describes the suite, a block just above `test` (or
        // just under it) the test, a comment above a step or at the end of its line the step.
        let mut above: Vec<String> = vec![];
        let mut step_note: Vec<String> = vec![];
        let mut settings_seen = false;
        // How many times each test runs (`repeat N`): a test written once, run as NAME 1 .. NAME N.
        let mut repeats: Vec<usize> = vec![];
        let text_of = |l: &str| l.trim().trim_start_matches('#').trim().to_string();
        for (n, raw) in text.lines().enumerate() {
            let line = n + 1;
            let trimmed = raw.trim();
            let indented = raw.starts_with(' ') || raw.starts_with('\t');
            if trimmed.is_empty() {
                if !settings_seen && s.doc.is_empty() && !above.is_empty() {
                    s.doc = above.join("\n");
                }
                above.clear();
                step_note.clear();
                continue;
            }
            if trimmed.starts_with('#') {
                if indented {
                    match (&block, s.tests.last_mut()) {
                        (Block::Test, Some(t)) if t.steps.is_empty() && step_note.is_empty() => {
                            if !t.doc.is_empty() {
                                t.doc.push('\n');
                            }
                            t.doc.push_str(&text_of(trimmed));
                        }
                        _ => step_note.push(text_of(trimmed)),
                    }
                } else {
                    above.push(text_of(trimmed));
                }
                continue;
            }
            let all = cells(raw);
            let c: Vec<String> = all.iter().take_while(|c| !c.starts_with('#')).cloned().collect();
            let trailing: Vec<String> = all.iter().skip_while(|c| !c.starts_with('#')).cloned().collect();
            let trailing = if trailing.is_empty() { None } else { Some(text_of(&trailing.join("  "))) };
            if c.is_empty() {
                continue;
            }
            if indented {
                let mut step = match parse_step(&c, line) {
                    Ok(st) => st,
                    Err(e) => {
                        errs.push(format!("line {line}: {e}"));
                        continue;
                    }
                };
                let mut note = std::mem::take(&mut step_note);
                note.extend(trailing);
                if !note.is_empty() {
                    step.note = Some(note.join("\n"));
                }
                match block {
                    Block::Setup => s.setup.push(step),
                    Block::Teardown => s.teardown.push(step),
                    Block::Test => s.tests.last_mut().unwrap().steps.push(step),
                    Block::None => errs.push(format!("line {line}: a step outside setup, test or teardown")),
                }
                continue;
            }
            let doc_above = std::mem::take(&mut above);
            if !settings_seen && c[0] != "test" && s.doc.is_empty() && !doc_above.is_empty() {
                s.doc = doc_above.join("\n");
            }
            settings_seen = true;
            step_note.clear();
            let rest = &c[1..];
            match c[0].as_str() {
                "suite" => s.name = rest.join(" "),
                "tests" => s.tests_app = rest.first().cloned().unwrap_or_default(),
                "board" => s.board = rest.first().cloned(),
                "designed-by" => s.designed_by = Some(rest.join(" ")),
                "requirements" => s.requirements.push(rest.join(" ")),
                "poc" => s.poc = Some(rest.join(" ")),
                "revision" => s.revision = Some(rest.join(" ")),
                "option" => match rest.first() {
                    Some(id) if name_ok(id) => {
                        s.options.push((id.clone(), rest.get(1).cloned().unwrap_or_else(|| id.clone())))
                    }
                    _ => errs.push(format!("line {line}: option NAME [description]; a name of letters, digits, - _ .")),
                },
                "input" => {
                    for i in rest {
                        if name_ok(i) {
                            s.inputs.push(i.clone())
                        } else {
                            errs.push(format!("line {line}: input \"{i}\": letters, digits, - _ . only"))
                        }
                    }
                }
                "library" => match rest {
                    [name, cmd] if name_ok(name) => s.libraries.push((name.clone(), cmd.clone())),
                    _ => errs.push(format!("line {line}: library NAME  COMMAND (two cells)")),
                },
                "setup" => block = Block::Setup,
                "teardown" => block = Block::Teardown,
                "test" => {
                    let Some(name) = rest.first() else {
                        errs.push(format!("line {line}: test NAME"));
                        continue;
                    };
                    let mut doc = doc_above;
                    doc.extend(trailing.clone());
                    let mut case = Case { name: name.clone(), tags: vec![], when: None, steps: vec![], line, doc: doc.join("\n") };
                    let mut repeat = 1;
                    for cell in &rest[1..] {
                        if let Some(t) = cell.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
                            case.tags.extend(t.split_whitespace().map(String::from));
                        } else if let Some(o) = cell.strip_prefix("when ") {
                            case.when = Some(o.trim().to_string());
                        } else if let Some(n) = cell.strip_prefix("repeat ") {
                            match n.trim().parse::<usize>() {
                                Ok(n) if (1..=1000).contains(&n) => repeat = n,
                                _ => errs.push(format!("line {line}: repeat N: how many times, 1 to 1000")),
                            }
                        } else {
                            errs.push(format!("line {line}: after the test's name only [tags], \"when OPTION\" and \"repeat N\""));
                        }
                    }
                    if s.tests.iter().any(|t| t.name == case.name) {
                        errs.push(format!("line {line}: test \"{}\" twice", case.name));
                    }
                    s.tests.push(case);
                    repeats.push(repeat);
                    block = Block::Test;
                }
                other => errs.push(format!(
                    "line {line}: \"{other}\" is not a setting; suite, tests, board, designed-by, requirements, poc, revision, option, input, library, setup, test, teardown"
                )),
            }
        }
        let tests = std::mem::take(&mut s.tests);
        for (t, n) in tests.into_iter().zip(repeats) {
            if n == 1 {
                s.tests.push(t);
            } else {
                for i in 1..=n {
                    s.tests.push(Case { name: format!("{} {i}", t.name), ..t.clone() });
                }
            }
        }
        if s.tests_app.is_empty() {
            errs.push("\"tests APP\" is missing: the application the suite tests, the key of each unit's history".into());
        } else if !name_ok(&s.tests_app) {
            errs.push(format!("tests \"{}\": letters, digits, - _ . only", s.tests_app));
        }
        if s.name.is_empty() {
            s.name = s.tests_app.clone();
        }
        if s.tests.is_empty() {
            errs.push("no tests".into());
        }
        for t in &s.tests {
            if let Some(w) = &t.when {
                if !s.options.iter().any(|(id, _)| id == w) {
                    errs.push(format!("line {}: when {w}: no \"option {w}\"", t.line));
                }
            }
        }
        let all = s.setup.iter().chain(&s.teardown).chain(s.tests.iter().flat_map(|t| &t.steps));
        for st in all {
            if let Some((lib, _)) = st.keyword.split_once('.') {
                if !s.libraries.iter().any(|(n, _)| n == lib) {
                    errs.push(format!("line {}: {}: no \"library {lib}\"", st.line, st.keyword));
                }
            } else if let Some((_, min, _)) = BUILTIN.iter().find(|(k, _, _)| *k == st.keyword) {
                if st.args.len() < *min {
                    errs.push(format!("line {}: {} needs {min} argument(s)", st.line, st.keyword));
                }
                if st.keyword == "check" && st.args.len() >= 2 && !st.args[1..].iter().any(|a| a.contains("${")) {
                    let words: Vec<&str> = st.args[1..].iter().flat_map(|a| a.split_whitespace()).collect();
                    if let Err(e) = Limit::parse(&words) {
                        errs.push(format!("line {}: {e}", st.line));
                    }
                }
            } else {
                errs.push(format!(
                    "line {}: no keyword \"{}\" ({} or LIBRARY.keyword)",
                    st.line,
                    st.keyword,
                    BUILTIN.iter().map(|b| b.0).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        if errs.is_empty() {
            Ok(s)
        } else {
            Err(errs)
        }
    }

    /// Whether a test runs in a stage: untagged with stages, everywhere.
    pub fn runs_in(case: &Case, stage: &str) -> bool {
        let staged: Vec<&String> = case.tags.iter().filter(|t| STAGES.contains(&t.as_str())).collect();
        if staged.is_empty() {
            return true;
        }
        staged.iter().any(|t| match (ci_rank(t), ci_rank(stage)) {
            // A test tagged for an earlier CI stage runs in the later ones too.
            (Some(tag), Some(run)) => tag <= run,
            _ => t.as_str() == stage,
        })
    }
}

fn step_json(st: &Step) -> crate::json::Json {
    use crate::json::Json;
    let mut j = Json::obj(vec![
        ("keyword", Json::str(st.keyword.as_str())),
        ("args", Json::Arr(st.args.iter().map(|a| Json::str(a.as_str())).collect())),
        ("line", Json::Num(st.line as f64)),
    ]);
    if let Some(a) = &st.assign {
        j.set("assign", Json::str(a.as_str()));
    }
    if let Some(n) = &st.note {
        j.set("note", Json::str(n.as_str()));
    }
    if st.keyword == "check" && st.args.len() >= 2 {
        let words: Vec<&str> = st.args[1..].iter().flat_map(|a| a.split_whitespace()).collect();
        if let Ok((lim, unit)) = Limit::parse(&words) {
            let mut l = Json::obj(vec![("text", Json::str(lim.text(unit.as_deref())))]);
            if let Limit::Range { min, max } = lim {
                if let Some(a) = min {
                    l.set("min", Json::Num(a));
                }
                if let Some(b) = max {
                    l.set("max", Json::Num(b));
                }
            }
            if let Some(u) = unit {
                l.set("unit", Json::str(u));
            }
            if let Some(n) = var_name(&st.args[0]) {
                l.set("name", Json::str(n));
            }
            j.set("limit", l);
        }
    }
    j
}

impl Suite {
    /// The suite's parts as JSON, for an editor's view and for an assistant.
    pub fn to_json(&self) -> crate::json::Json {
        use crate::json::Json;
        let pair = |v: &[(String, String)], a: &str, b: &str| {
            Json::Arr(v.iter().map(|(x, y)| Json::obj(vec![(a, Json::str(x.as_str())), (b, Json::str(y.as_str()))])).collect())
        };
        Json::obj(vec![
            ("suite", Json::str(self.name.as_str())),
            ("doc", Json::str(self.doc.as_str())),
            ("designed_by", self.designed_by.as_ref().map(|d| Json::str(d.as_str())).unwrap_or(Json::Null)),
            ("requirements", Json::Arr(self.requirements.iter().map(|r| Json::str(r.as_str())).collect())),
            ("poc", self.poc.as_ref().map(|p| Json::str(p.as_str())).unwrap_or(Json::Null)),
            ("revision", self.revision.as_ref().map(|p| Json::str(p.as_str())).unwrap_or(Json::Null)),
            ("tests_app", Json::str(self.tests_app.as_str())),
            ("board", self.board.as_ref().map(|b| Json::str(b.as_str())).unwrap_or(Json::Null)),
            ("hash", Json::str(self.hash.as_str())),
            ("options", pair(&self.options, "id", "name")),
            ("inputs", Json::Arr(self.inputs.iter().map(|i| Json::str(i.as_str())).collect())),
            ("libraries", pair(&self.libraries, "name", "command")),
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
                                ("when", t.when.as_ref().map(|w| Json::str(w.as_str())).unwrap_or(Json::Null)),
                                ("line", Json::Num(t.line as f64)),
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

fn parse_step(c: &[String], line: usize) -> Result<Step, String> {
    let mut i = 0;
    let mut assign = None;
    let first = c[0].trim_end_matches('=').trim_end();
    if let Some(v) = var_name(first) {
        assign = Some(v.to_string());
        i = 1;
        if !c[0].ends_with('=') {
            if c.get(1).map(String::as_str) != Some("=") {
                return Err(format!("{} is a variable: write ${{{v}}} =  KEYWORD ..", c[0]));
            }
            i = 2;
        }
    } else if c[0].starts_with("${") {
        return Err(format!("\"{}\": a variable name of letters, digits, - _ .", c[0]));
    }
    let Some(keyword) = c.get(i) else {
        return Err("a keyword is missing after the variable".into());
    };
    Ok(Step { assign, keyword: keyword.clone(), args: c[i + 1..].to_vec(), line, note: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "suite  Sensor node\ntests  sensor-node\noption  temp  Temperature sensor fitted\ninput  firmware\nlibrary  jig  ./jig\n\nsetup\n    ${uid} =  jig.uid\n    unit  ${uid}\n\ntest  Supply  [ci production]\n    ${v} =  jig.measure  voltage TP3\n    check  ${v}  3.0 .. 3.6 V\n\ntest  Temperature  [production]  when temp\n    ${t}=  run  echo 21\n    check  ${t}  15 .. 35 °C   # room\n";

    #[test]
    fn cells_split_on_two_spaces() {
        assert_eq!(cells("    check  ${v}  3.0 .. 3.6 V"), vec!["check", "${v}", "3.0 .. 3.6 V"]);
        assert_eq!(cells("a\tb c"), vec!["a", "b c"]);
    }

    #[test]
    fn reads_a_suite() {
        let s = Suite::parse(S).unwrap();
        assert_eq!(s.tests_app, "sensor-node");
        assert_eq!(s.tests.len(), 2);
        assert_eq!(s.setup[0].assign.as_deref(), Some("uid"));
        assert_eq!(s.tests[1].steps[0].assign.as_deref(), Some("t"));
        assert_eq!(s.tests[1].when.as_deref(), Some("temp"));
        assert!(Suite::runs_in(&s.tests[0], "ci"));
        assert!(Suite::runs_in(&s.tests[0], "nightly"), "a ci (commit) test runs in every later CI stage");
        assert!(!Suite::runs_in(&s.tests[1], "ci"));
        let nightly = Case { name: "n".into(), tags: vec!["nightly".into()], when: None, steps: vec![], line: 1, doc: String::new() };
        assert!(!Suite::runs_in(&nightly, "merge"));
        assert!(Suite::runs_in(&nightly, "nightly") && Suite::runs_in(&nightly, "release"));
        assert!(!Suite::runs_in(&nightly, "production"));
    }

    #[test]
    fn comments_belong_to_what_they_describe() {
        let s = Suite::parse("# The board's power.\n# Two lines.\n\nsuite  Power\ntests  p\n\n# Why the supply matters.\ntest  Supply\n    # under the header\n    # what the jig reads\n    ${v} =  set  3.3\n    check  ${v}  3.0 .. 3.6 V   # datasheet 6.1\n").unwrap();
        assert_eq!(s.doc, "The board's power.\nTwo lines.");
        assert_eq!(s.tests[0].doc, "Why the supply matters.\nunder the header\nwhat the jig reads");
        assert_eq!(s.tests[0].steps[0].note, None);
        assert_eq!(s.tests[0].steps[1].note.as_deref(), Some("datasheet 6.1"));
    }

    #[test]
    fn repeat_runs_a_test_as_many() {
        let s = Suite::parse("suite  R\ntests  r\n\n# Why.\ntest  Cold boot  [nightly]  repeat 3\n    log  x\n").unwrap();
        assert_eq!(s.tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Cold boot 1", "Cold boot 2", "Cold boot 3"]);
        assert_eq!(s.tests[2].doc, "Why.");
        assert_eq!(s.tests[2].tags, ["nightly"]);
    }

    #[test]
    fn says_what_is_wrong() {
        let e = Suite::parse("tests  x\ntest  a  when nope\n    chek  1\n    check  ${v}  5 .. 1\n    lab.x\n").unwrap_err();
        let all = e.join("\n");
        assert!(all.contains("no \"option nope\""), "{all}");
        assert!(all.contains("no keyword \"chek\""), "{all}");
        assert!(all.contains("no \"library lab\""), "{all}");
        assert!(all.contains("above"), "{all}");
    }
}
