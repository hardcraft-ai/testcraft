// SPDX-License-Identifier: Apache-2.0
//! A test suite as text: settings, setup, tests and teardown. Cells are separated by two or more spaces or a
//! tab, so a cell may hold single spaces. Format: docs/suites.md.

use crate::limit::Limit;

/// Where a suite is run. A test tagged with one or more of these runs only there; untagged, everywhere.
pub const STAGES: [&str; 3] = ["ci", "production", "burn-in"];

#[derive(Clone, Debug)]
pub struct Step {
    /// `${name}` the keyword's value is kept in.
    pub assign: Option<String>,
    pub keyword: String,
    pub args: Vec<String>,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub tags: Vec<String>,
    /// The option (something fitted on the unit) the test needs.
    pub when: Option<String>,
    pub steps: Vec<Step>,
    pub line: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Suite {
    pub name: String,
    /// What the suite tests: the application on the board. A unit passed for one has not been tested for another.
    pub tests_app: String,
    pub board: Option<String>,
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
pub const BUILTIN: [(&str, usize, &str); 8] = [
    ("log", 1, "log TEXT..                 a line in the log"),
    ("run", 1, "run COMMAND [ARG..]        a program; its output is the value, an exit code other than 0 fails"),
    ("check", 2, "check VALUE LIMIT [UNIT]    VALUE against MIN .. MAX, >= MIN, <= MAX, == V or != V; the test goes on"),
    ("set", 1, "set VALUE                  the value itself, for ${name} = set VALUE"),
    ("sleep", 1, "sleep SECONDS"),
    ("unit", 1, "unit ID                    the unit under test: its chip's own id, the key of its history"),
    ("fail", 1, "fail TEXT                  fails the test here"),
    ("should-contain", 2, "should-contain TEXT PART  fails when TEXT does not contain PART"),
];

impl Suite {
    pub fn parse(text: &str) -> Result<Suite, Vec<String>> {
        let mut s = Suite { hash: crate::fnv64(text.as_bytes()), ..Default::default() };
        let mut errs = Vec::new();
        let mut block = Block::None;
        for (n, raw) in text.lines().enumerate() {
            let line = n + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indented = raw.starts_with(' ') || raw.starts_with('\t');
            let c: Vec<String> = cells(raw).into_iter().take_while(|c| !c.starts_with('#')).collect();
            if c.is_empty() {
                continue;
            }
            if indented {
                let step = match parse_step(&c, line) {
                    Ok(st) => st,
                    Err(e) => {
                        errs.push(format!("line {line}: {e}"));
                        continue;
                    }
                };
                match block {
                    Block::Setup => s.setup.push(step),
                    Block::Teardown => s.teardown.push(step),
                    Block::Test => s.tests.last_mut().unwrap().steps.push(step),
                    Block::None => errs.push(format!("line {line}: a step outside setup, test or teardown")),
                }
                continue;
            }
            let rest = &c[1..];
            match c[0].as_str() {
                "suite" => s.name = rest.join(" "),
                "tests" => s.tests_app = rest.first().cloned().unwrap_or_default(),
                "board" => s.board = rest.first().cloned(),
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
                    let mut case = Case { name: name.clone(), tags: vec![], when: None, steps: vec![], line };
                    for cell in &rest[1..] {
                        if let Some(t) = cell.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
                            case.tags.extend(t.split_whitespace().map(String::from));
                        } else if let Some(o) = cell.strip_prefix("when ") {
                            case.when = Some(o.trim().to_string());
                        } else {
                            errs.push(format!("line {line}: after the test's name only [tags] and \"when OPTION\""));
                        }
                    }
                    if s.tests.iter().any(|t| t.name == case.name) {
                        errs.push(format!("line {line}: test \"{}\" twice", case.name));
                    }
                    s.tests.push(case);
                    block = Block::Test;
                }
                other => errs.push(format!(
                    "line {line}: \"{other}\" is not a setting; suite, tests, board, option, input, library, setup, test, teardown"
                )),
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
        staged.is_empty() || staged.iter().any(|t| *t == stage)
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
    Ok(Step { assign, keyword: keyword.clone(), args: c[i + 1..].to_vec(), line })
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
        assert!(!Suite::runs_in(&s.tests[1], "ci"));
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
