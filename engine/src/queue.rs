// SPDX-License-Identifier: Apache-2.0
//! The benches' queue: one run at a time on each bench, in the order asked, whoever asks.
//!
//! A bench is what a run holds whole (the board, its instruments, its fixed resources). Work comes two ways:
//! a kind of run named in the queue's settings (`<org>/queue.json`), run by the bench's agent, once or as a
//! series (N rounds or until stopped, with a pause between); or a hold, where a program that runs its own
//! tests (a CI job, a person at the bench) waits its turn, runs, and lets go. Either way the bench is
//! never used by two at once, and everyone sees who has it, who waits, and what was run.
//!
//! The server keeps its state in `<org>/queue-state.json`. Web pages reach it through a web server that does
//! the login and passes the user's name; agents and holds give the queue's token.
//!
//! Resources (a probe, a serial port, a meter) are named in the settings. One fixed to a bench belongs to
//! it: the queue holds it for the bench all the time, so nothing outside the queue takes it, and a run on
//! the bench has it. A shared one (no bench) is held for one run at a time, the run that needs it. The
//! queue does not know how a resource is held: each names a command that holds it for as long as it runs
//! (a lab's own reservation system, a lock file) and prints a line starting `held` once it has it. The
//! queue stops the command (its process group) to let go, and starts it again if it ends by itself.

use crate::http::{self, Request, Response};
use crate::json::Json;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A run or a hold that has not been heard from for this long has let go of its bench.
const LOST_S: f64 = 90.0;
const KEEP_FINISHED: usize = 300;

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}
fn iso(t: f64) -> String {
    crate::time::iso(UNIX_EPOCH + Duration::from_secs_f64(t.max(0.0)))
}
fn st(j: &Json, k: &str) -> String {
    j.get(k).and_then(Json::as_str).unwrap_or("").to_string()
}
fn strs(j: &Json, k: &str) -> Vec<String> {
    j.get(k).map(Json::as_arr).unwrap_or(&[]).iter().filter_map(|x| x.as_str().map(String::from)).collect()
}
fn opt(o: &Option<String>) -> Json {
    o.as_ref().map(|s| Json::str(s.as_str())).unwrap_or(Json::Null)
}

#[derive(Clone)]
pub struct Bench {
    pub name: String,
    pub title: String,
    pub fixed: Vec<String>,
}

#[derive(Clone)]
pub struct Kind {
    pub id: String,
    pub bench: String,
    pub title: String,
    pub doc: String,
    /// The agent that runs it: the name its `testcraft agent --name` gives.
    pub agent: String,
    /// A git repository the run starts from, checked out at the ref asked (else `default_ref`).
    pub repo: Option<String>,
    pub default_ref: Option<String>,
    /// Run with `sh -c` in the checkout: TC_JOB, TC_ROUND, TC_ROUNDS, TC_REF, TC_STAGE, TC_OUT, TC_BENCH are set.
    pub command: String,
    pub stages: Vec<String>,
    /// The resources it must have before it starts (named in the settings).
    pub needs: Vec<String>,
}

#[derive(Clone)]
pub struct Resource {
    pub name: String,
    pub what: String,
    /// The bench it belongs to; none = shared, held for the run that needs it.
    pub bench: Option<String>,
    /// The command that holds it while it runs (`sh -c`); none = nothing to hold, it is only named.
    pub hold: Option<String>,
    /// Given to a run that has it, beside TC_RES_<NAME> (what it is).
    pub env: Vec<(String, String)>,
}

impl Resource {
    fn var(&self) -> String {
        format!("TC_RES_{}", self.name.to_ascii_uppercase().replace(|c: char| !c.is_ascii_alphanumeric(), "_"))
    }
}

pub struct Config {
    pub benches: Vec<Bench>,
    pub kinds: Vec<Kind>,
    pub resources: Vec<Resource>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let j = Json::parse(&t).map_err(|e| format!("{}: {e}", path.display()))?;
        let benches: Vec<Bench> = j
            .get("benches")
            .map(Json::as_arr)
            .unwrap_or(&[])
            .iter()
            .map(|b| Bench { name: st(b, "name"), title: b.get("title").and_then(Json::as_str).unwrap_or(&st(b, "name")).to_string(), fixed: strs(b, "fixed") })
            .collect();
        let mut resources: Vec<Resource> = vec![];
        for r in j.get("resources").map(Json::as_arr).unwrap_or(&[]) {
            let res = Resource {
                name: st(r, "name"),
                what: st(r, "what"),
                bench: r.get("bench").and_then(Json::as_str).filter(|b| !b.is_empty()).map(String::from),
                hold: r.get("hold").and_then(Json::as_str).filter(|b| !b.trim().is_empty()).map(String::from),
                env: match r.get("env") {
                    Some(Json::Obj(kv)) => kv.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect(),
                    _ => vec![],
                },
            };
            if res.name.is_empty() || resources.iter().any(|x| x.name == res.name) {
                return Err(format!("{}: a resource needs a name of its own ({:?})", path.display(), res.name));
            }
            if let Some(b) = &res.bench {
                if !benches.iter().any(|x| &x.name == b) {
                    return Err(format!("{}: resource {} is for bench {b:?}, not among the benches", path.display(), res.name));
                }
            }
            resources.push(res);
        }
        let mut kinds = vec![];
        for k in j.get("kinds").map(Json::as_arr).unwrap_or(&[]) {
            let kind = Kind {
                id: st(k, "id"),
                bench: st(k, "bench"),
                title: st(k, "title"),
                doc: st(k, "doc"),
                agent: st(k, "agent"),
                repo: k.get("repo").and_then(Json::as_str).map(String::from),
                default_ref: k.get("ref").and_then(Json::as_str).map(String::from),
                command: st(k, "command"),
                stages: strs(k, "stages"),
                needs: strs(k, "needs"),
            };
            if kind.id.is_empty() || kind.command.is_empty() || kind.agent.is_empty() {
                return Err(format!("{}: kind {:?} needs id, agent and command", path.display(), kind.id));
            }
            if !benches.iter().any(|b| b.name == kind.bench) {
                return Err(format!("{}: kind {} is for bench {:?}, not among the benches", path.display(), kind.id, kind.bench));
            }
            kinds.push(kind);
        }
        if benches.is_empty() {
            return Err(format!("{}: no benches", path.display()));
        }
        let cfg = Config { benches, kinds, resources };
        for k in &cfg.kinds {
            cfg.check_needs(&k.bench, &k.needs).map_err(|e| format!("{}: kind {}: {e}", path.display(), k.id))?;
        }
        Ok(cfg)
    }

    /// A run on `bench` can have these: each is the bench's own or shared.
    pub fn check_needs(&self, bench: &str, needs: &[String]) -> Result<(), String> {
        for n in needs {
            match self.resources.iter().find(|r| &r.name == n) {
                None => return Err(format!("no resource {n:?}")),
                Some(r) if r.bench.as_deref().is_some_and(|b| b != bench) => {
                    return Err(format!("{n} belongs to bench {}, not {bench}", r.bench.as_deref().unwrap_or("")))
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// What a run on `bench` that needs `needs` is given: the bench's resources and the shared ones it needs.
    fn env_for(&self, bench: &str, needs: &[String]) -> Json {
        let mut kv = vec![];
        for r in self.resources.iter().filter(|r| r.bench.as_deref() == Some(bench) || needs.contains(&r.name)) {
            kv.push((r.var(), Json::str(if r.what.is_empty() { r.name.as_str() } else { r.what.as_str() })));
            for (k, v) in &r.env {
                kv.push((k.clone(), Json::str(v.as_str())));
            }
        }
        Json::Obj(kv)
    }
}

#[derive(Clone)]
struct Round {
    n: u64,
    status: String,
    code: i64,
    ended: f64,
}

#[derive(Clone)]
struct Job {
    id: u64,
    kind: Option<String>,
    bench: String,
    what: String,
    who: String,
    note: String,
    added: f64,
    gitref: Option<String>,
    stage: Option<String>,
    /// 0: until stopped.
    rounds: u64,
    interval: u64,
    stop_on_fail: bool,
    done: u64,
    failed: u64,
    /// waiting, running, done, cancelled, lost
    state: String,
    by: Option<String>,
    round_started: Option<f64>,
    not_before: f64,
    beat: f64,
    polled: f64,
    log: Vec<String>,
    cancel: bool,
    ended: Option<f64>,
    results: Vec<Round>,
    /// The resources it must have before it starts.
    needs: Vec<String>,
}

impl Job {
    fn to_json(&self, cfg: &Config) -> Json {
        let kt = self.kind.as_ref().and_then(|k| cfg.kinds.iter().find(|x| &x.id == k)).map(|k| k.title.clone());
        let tf = |t: Option<f64>| t.map(|t| Json::str(iso(t))).unwrap_or(Json::Null);
        Json::obj(vec![
            ("id", Json::Num(self.id as f64)),
            ("kind", opt(&self.kind)),
            ("kind_title", opt(&kt)),
            ("bench", Json::str(self.bench.as_str())),
            ("what", Json::str(self.what.as_str())),
            ("who", Json::str(self.who.as_str())),
            ("note", Json::str(self.note.as_str())),
            ("added", Json::str(iso(self.added))),
            ("ref", opt(&self.gitref)),
            ("stage", opt(&self.stage)),
            ("rounds", Json::Num(self.rounds as f64)),
            ("interval_s", Json::Num(self.interval as f64)),
            ("stop_on_fail", Json::Bool(self.stop_on_fail)),
            ("done", Json::Num(self.done as f64)),
            ("failed", Json::Num(self.failed as f64)),
            ("state", Json::str(self.state.as_str())),
            ("by", opt(&self.by)),
            ("round_started", tf(self.round_started)),
            ("not_before", Json::str(iso(self.not_before))),
            ("beat", Json::str(iso(self.beat))),
            ("polled", Json::str(iso(self.polled))),
            ("log", Json::Arr(self.log.iter().map(|l| Json::str(l.as_str())).collect())),
            ("cancel", Json::Bool(self.cancel)),
            ("ended", tf(self.ended)),
            ("needs", Json::Arr(self.needs.iter().map(|n| Json::str(n.as_str())).collect())),
            (
                "results",
                Json::Arr(
                    self.results
                        .iter()
                        .map(|r| {
                            Json::obj(vec![
                                ("round", Json::Num(r.n as f64)),
                                ("status", Json::str(r.status.as_str())),
                                ("code", Json::Num(r.code as f64)),
                                ("ended", Json::str(iso(r.ended))),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }

    fn from_json(j: &Json) -> Option<Job> {
        let t = |k: &str| -> Option<f64> { j.get(k).and_then(Json::as_str).and_then(parse_iso) };
        let n = |k: &str| j.get(k).and_then(Json::as_f64).unwrap_or(0.0) as u64;
        let o = |k: &str| j.get(k).and_then(Json::as_str).map(String::from);
        Some(Job {
            id: j.get("id")?.as_f64()? as u64,
            kind: o("kind"),
            bench: st(j, "bench"),
            what: st(j, "what"),
            who: st(j, "who"),
            note: st(j, "note"),
            added: t("added").unwrap_or(0.0),
            gitref: o("ref"),
            stage: o("stage"),
            rounds: n("rounds"),
            interval: n("interval_s"),
            stop_on_fail: j.get("stop_on_fail").and_then(Json::as_bool).unwrap_or(false),
            done: n("done"),
            failed: n("failed"),
            state: st(j, "state"),
            by: o("by"),
            round_started: t("round_started"),
            not_before: t("not_before").unwrap_or(0.0),
            beat: t("beat").unwrap_or(0.0),
            polled: t("polled").unwrap_or(0.0),
            log: strs(j, "log"),
            cancel: j.get("cancel").and_then(Json::as_bool).unwrap_or(false),
            ended: t("ended"),
            results: j
                .get("results")
                .map(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .map(|r| Round {
                    n: r.get("round").and_then(Json::as_f64).unwrap_or(0.0) as u64,
                    status: st(r, "status"),
                    code: r.get("code").and_then(Json::as_f64).unwrap_or(0.0) as i64,
                    ended: r.get("ended").and_then(Json::as_str).and_then(parse_iso).unwrap_or(0.0),
                })
                .collect(),
            needs: strs(j, "needs"),
        })
    }

    fn finished(&self) -> bool {
        !matches!(self.state.as_str(), "waiting" | "running")
    }
}

/// `2026-12-06T14:05:09Z` as seconds since 1970 (the form `iso` writes).
fn parse_iso(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, l: usize| s.get(a..a + l)?.parse::<i64>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (hh, mm, ss) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    // Days from the civil date (the inverse of time::iso).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86400 + hh * 3600 + mm * 60 + ss) as f64)
}

/// Who a resource is held for.
#[derive(Clone, PartialEq, Debug)]
enum Owner {
    Bench(String),
    Job(u64),
}

/// A resource as the queue has it now.
#[derive(Clone, Default)]
struct Held {
    owner: Option<Owner>,
    held: bool,
    /// Which start of the hold command this is, so a late line from an old one is not taken for the new.
    run: u64,
    /// The holding command's last line (or why it is not held).
    line: String,
    since: f64,
}

struct State {
    cfg: Config,
    jobs: Vec<Job>,
    next_id: u64,
    path: PathBuf,
    /// By resource name, for those with a hold command.
    res: std::collections::HashMap<String, Held>,
}

impl State {
    fn save(&self) {
        let j = Json::obj(vec![
            ("next_id", Json::Num(self.next_id as f64)),
            ("jobs", Json::Arr(self.jobs.iter().map(|x| x.to_json(&self.cfg)).collect())),
        ]);
        let tmp = self.path.with_extension("json.new");
        if std::fs::write(&tmp, j.write()).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    fn kind(&self, id: &str) -> Option<&Kind> {
        self.cfg.kinds.iter().find(|k| k.id == id)
    }

    /// Lets go of what has not been heard from, and forgets the oldest finished work.
    fn sweep(&mut self) -> bool {
        let t = now();
        let mut changed = false;
        for j in self.jobs.iter_mut() {
            if j.state == "running" && t - j.beat > LOST_S {
                j.log.push(format!("-- not heard from for {LOST_S} s: the bench is let go"));
                j.state = "lost".into();
                j.ended = Some(t);
                changed = true;
            } else if j.state == "waiting" && j.kind.is_none() && t - j.polled > LOST_S {
                j.state = "lost".into();
                j.ended = Some(t);
                changed = true;
            }
        }
        let finished = self.jobs.iter().filter(|j| j.finished()).count();
        if finished > KEEP_FINISHED {
            let mut drop = finished - KEEP_FINISHED;
            self.jobs.retain(|j| {
                if drop > 0 && j.finished() {
                    drop -= 1;
                    false
                } else {
                    true
                }
            });
            changed = true;
        }
        changed
    }

    /// The job next in line on a bench, whether or not its resources are held yet: none while the bench is held.
    fn next_in_line(&self, bench: &str) -> Option<usize> {
        if self.jobs.iter().any(|j| j.bench == bench && j.state == "running") {
            return None;
        }
        let t = now();
        self.jobs.iter().position(|j| j.bench == bench && j.state == "waiting" && j.not_before <= t)
    }

    /// The job whose turn it is on a bench: next in line, once what it needs is held for it.
    fn head(&self, bench: &str) -> Option<usize> {
        let i = self.next_in_line(bench)?;
        let j = &self.jobs[i];
        self.missing(j).is_none().then_some(i)
    }

    /// The first of what a job needs not yet held for it: its bench's own resources and the shared ones it
    /// names (a resource without a hold command is always there).
    fn missing(&self, j: &Job) -> Option<String> {
        self.cfg
            .resources
            .iter()
            .filter(|r| r.hold.is_some() && (r.bench.as_deref() == Some(j.bench.as_str()) || j.needs.contains(&r.name)))
            .find(|r| {
                let want = match &r.bench {
                    Some(b) => Owner::Bench(b.clone()),
                    None => Owner::Job(j.id),
                };
                self.res.get(&r.name).is_none_or(|h| !h.held || h.owner.as_ref() != Some(&want))
            })
            .map(|r| r.name.clone())
    }

    /// Who each resource with a hold command should be held for now: a bench's own, for the bench; a shared
    /// one, for the running job that needs it, else for the first job next in line on a bench that needs it.
    fn wanted(&self) -> Vec<(String, Option<Owner>)> {
        let mut out = vec![];
        let next: Vec<usize> = self.cfg.benches.iter().filter_map(|b| self.next_in_line(&b.name)).collect();
        for r in self.cfg.resources.iter().filter(|r| r.hold.is_some()) {
            let owner = match &r.bench {
                Some(b) => Some(Owner::Bench(b.clone())),
                None => self
                    .jobs
                    .iter()
                    .find(|j| j.state == "running" && j.needs.contains(&r.name))
                    .or_else(|| self.jobs.iter().enumerate().find(|(i, j)| next.contains(i) && j.needs.contains(&r.name)).map(|(_, j)| j))
                    .map(|j| Owner::Job(j.id)),
            };
            out.push((r.name.clone(), owner));
        }
        out
    }

    fn start(&mut self, i: usize, by: &str) {
        let t = now();
        let j = &mut self.jobs[i];
        j.state = "running".into();
        j.by = Some(by.to_string());
        j.round_started = Some(t);
        j.beat = t;
        j.log.clear();
        let (bench, needs) = (j.bench.clone(), j.needs.clone());
        let has: Vec<String> = self
            .cfg
            .resources
            .iter()
            .filter(|r| r.bench.as_deref() == Some(bench.as_str()) || needs.contains(&r.name))
            .map(|r| if r.what.is_empty() { r.name.clone() } else { format!("{} ({})", r.name, r.what) })
            .collect();
        if !has.is_empty() {
            self.jobs[i].log.push(format!("-- has {}", has.join(", ")));
        }
    }

    fn finish_round(&mut self, i: usize, status: &str, code: i64) {
        let t = now();
        let j = &mut self.jobs[i];
        let n = j.done + 1;
        j.results.push(Round { n, status: status.to_string(), code, ended: t });
        if j.results.len() > 500 {
            j.results.remove(0);
        }
        j.done = n;
        if status != "PASS" {
            j.failed += 1;
        }
        let more = j.kind.is_some() && (j.rounds == 0 || j.done < j.rounds) && !(j.stop_on_fail && status != "PASS");
        if j.cancel {
            j.state = "cancelled".into();
            j.ended = Some(t);
        } else if more {
            j.state = "waiting".into();
            j.not_before = t + j.interval as f64;
        } else {
            j.state = "done".into();
            j.ended = Some(t);
        }
        j.round_started = None;
    }

    fn snapshot(&self, org: &str) -> Json {
        let benches: Vec<Json> = self
            .cfg
            .benches
            .iter()
            .map(|b| {
                let run = self.jobs.iter().find(|j| j.bench == b.name && j.state == "running");
                let waiting = self.jobs.iter().filter(|j| j.bench == b.name && j.state == "waiting").count();
                Json::obj(vec![
                    ("name", Json::str(b.name.as_str())),
                    ("title", Json::str(b.title.as_str())),
                    ("fixed", Json::Arr(b.fixed.iter().map(|f| Json::str(f.as_str())).collect())),
                    ("state", Json::str(if run.is_some() { "busy" } else { "free" })),
                    ("job", run.map(|j| j.to_json(&self.cfg)).unwrap_or(Json::Null)),
                    ("waiting", Json::Num(waiting as f64)),
                ])
            })
            .collect();
        let kinds: Vec<Json> = self
            .cfg
            .kinds
            .iter()
            .map(|k| {
                Json::obj(vec![
                    ("id", Json::str(k.id.as_str())),
                    ("bench", Json::str(k.bench.as_str())),
                    ("title", Json::str(k.title.as_str())),
                    ("doc", Json::str(k.doc.as_str())),
                    ("agent", Json::str(k.agent.as_str())),
                    ("repo", Json::Bool(k.repo.is_some())),
                    ("ref", opt(&k.default_ref)),
                    ("stages", Json::Arr(k.stages.iter().map(|s| Json::str(s.as_str())).collect())),
                    ("needs", Json::Arr(k.needs.iter().map(|s| Json::str(s.as_str())).collect())),
                ])
            })
            .collect();
        let resources: Vec<Json> = self
            .cfg
            .resources
            .iter()
            .map(|r| {
                let h = self.res.get(&r.name).cloned().unwrap_or_default();
                let owner = match &h.owner {
                    Some(Owner::Bench(b)) => Json::str(format!("bench {b}")),
                    Some(Owner::Job(id)) => Json::str(format!("#{id}")),
                    None => Json::Null,
                };
                Json::obj(vec![
                    ("name", Json::str(r.name.as_str())),
                    ("what", Json::str(r.what.as_str())),
                    ("bench", opt(&r.bench)),
                    ("hold", Json::Bool(r.hold.is_some())),
                    ("held", Json::Bool(r.hold.is_none() || h.held)),
                    ("owner", owner),
                    ("line", Json::str(h.line.as_str())),
                    ("since", if h.since > 0.0 { Json::str(iso(h.since)) } else { Json::Null }),
                ])
            })
            .collect();
        let open: Vec<Json> = self
            .jobs
            .iter()
            .filter(|j| !j.finished())
            .map(|j| {
                let mut x = j.to_json(&self.cfg);
                if j.state == "waiting" {
                    if let Some(m) = self.missing(j) {
                        x.set("waits_for", Json::str(m));
                    }
                }
                x
            })
            .collect();
        let mut done: Vec<&Job> = self.jobs.iter().filter(|j| j.finished()).collect();
        done.sort_by(|a, b| b.ended.unwrap_or(0.0).total_cmp(&a.ended.unwrap_or(0.0)));
        Json::obj(vec![
            ("testcraft", Json::str(env!("CARGO_PKG_VERSION"))),
            ("org", Json::str(org)),
            ("updated", Json::str(iso(now()))),
            ("benches", Json::Arr(benches)),
            ("kinds", Json::Arr(kinds)),
            ("resources", Json::Arr(resources)),
            ("jobs", Json::Arr(open)),
            ("recent", Json::Arr(done.iter().take(40).map(|j| j.to_json(&self.cfg)).collect())),
        ])
    }
}

pub struct Server {
    st: Mutex<State>,
    cv: Condvar,
    token: String,
    web_from: Vec<IpAddr>,
    org: String,
    /// A folder of pages served beside the API (`testcraft web`'s), for a queue without a web server in front.
    site: Option<PathBuf>,
}

fn bad(code: u16, m: &str) -> Response {
    Response::json(code, Json::obj(vec![("error", Json::str(m))]).write())
}

impl Server {
    pub fn new(org: &str, cfg: Config, token: String, web_from: Vec<IpAddr>) -> Server {
        let path = crate::history::dir(org).join("queue-state.json");
        let mut jobs = vec![];
        let mut next_id = 1;
        if let Ok(j) = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Json::parse(&t)) {
            next_id = j.get("next_id").and_then(Json::as_f64).unwrap_or(1.0) as u64;
            jobs = j.get("jobs").map(Json::as_arr).unwrap_or(&[]).iter().filter_map(Job::from_json).collect();
        }
        // After a restart a running job is heard from again or let go; waiting ones keep their place.
        let t = now();
        for j in jobs.iter_mut() {
            j.polled = j.polled.max(t);
            if j.state == "running" {
                j.beat = j.beat.max(t);
            }
        }
        Server { st: Mutex::new(State { cfg, jobs, next_id, path, res: Default::default() }), cv: Condvar::new(), token, web_from, org: org.to_string(), site: None }
    }

    /// Who asks: a person through the web server's login, or a program with the queue's token.
    fn who(&self, r: &Request) -> Option<String> {
        let tok = r.header("authorization").and_then(|a| a.strip_prefix("Bearer ")).map(str::trim);
        if !self.token.is_empty() && tok == Some(self.token.as_str()) {
            return Some(r.header("x-testcraft-who").unwrap_or("token").to_string());
        }
        if self.web_from.contains(&r.peer.ip()) {
            // A page from another site cannot send JSON without asking first: a form posted from elsewhere is not heard.
            if r.method == "POST" && !r.header("content-type").unwrap_or("").starts_with("application/json") {
                return None;
            }
            return r.header("x-authentik-username").or(r.header("x-remote-user")).filter(|u| !u.is_empty()).map(String::from);
        }
        None
    }

    fn may_read(&self, r: &Request) -> bool {
        self.who(r).is_some() || self.web_from.contains(&r.peer.ip()) || r.peer.ip().is_loopback()
    }

    fn changed(&self, s: &State) {
        s.save();
        self.cv.notify_all();
    }

    pub fn handle(&self, r: Request) -> Response {
        let parts: Vec<&str> = r.path.trim_matches('/').split('/').collect();
        let body = Json::parse(&String::from_utf8_lossy(&r.body)).unwrap_or(Json::obj(vec![]));
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", ["api", "state"]) | ("GET", ["now.json"]) => {
                if !self.may_read(&r) {
                    return bad(403, "not from here");
                }
                let s = self.st.lock().unwrap();
                Response::json(200, s.snapshot(&self.org).write())
            }
            ("POST", ["api", "jobs"]) => {
                let Some(who) = self.who(&r) else { return bad(401, "who are you? (the login, or the queue's token)") };
                self.add(&body, &who)
            }
            ("POST", ["api", "hold"]) => {
                let Some(who) = self.who(&r) else { return bad(401, "the queue's token is needed") };
                let mut s = self.st.lock().unwrap();
                let bench = st(&body, "bench");
                if !s.cfg.benches.iter().any(|b| b.name == bench) {
                    return bad(400, &format!("no bench {bench:?}"));
                }
                let needs = strs(&body, "needs");
                if let Err(e) = s.cfg.check_needs(&bench, &needs) {
                    return bad(400, &e);
                }
                let id = s.next_id;
                s.next_id += 1;
                let t = now();
                let what = st(&body, "what");
                s.jobs.push(Job {
                    id,
                    kind: None,
                    bench,
                    what: if what.is_empty() { "a held run".into() } else { what },
                    who,
                    note: st(&body, "note"),
                    added: t,
                    gitref: body.get("ref").and_then(Json::as_str).map(String::from),
                    stage: None,
                    rounds: 1,
                    interval: 0,
                    stop_on_fail: false,
                    done: 0,
                    failed: 0,
                    state: "waiting".into(),
                    by: None,
                    round_started: None,
                    not_before: 0.0,
                    beat: t,
                    polled: t,
                    log: vec![],
                    cancel: false,
                    ended: None,
                    results: vec![],
                    needs,
                });
                let j = s.jobs.last().unwrap().to_json(&s.cfg);
                self.changed(&s);
                Response::json(200, j.write())
            }
            ("GET", ["api", "jobs", id]) => {
                if self.who(&r).is_none() && !self.may_read(&r) {
                    return bad(403, "not from here");
                }
                let Ok(id) = id.parse::<u64>() else { return bad(400, "job id") };
                let wait = r.param("wait").and_then(|w| w.parse::<f64>().ok()).unwrap_or(0.0).min(50.0);
                self.poll_hold(id, wait, self.who(&r).is_some())
            }
            ("POST", ["api", "jobs", id, what]) => {
                let Some(who) = self.who(&r) else { return bad(401, "who are you?") };
                let Ok(id) = id.parse::<u64>() else { return bad(400, "job id") };
                let mut s = self.st.lock().unwrap();
                let Some(i) = s.jobs.iter().position(|j| j.id == id) else { return bad(404, "no such job") };
                match *what {
                    "cancel" => {
                        let j = &mut s.jobs[i];
                        j.cancel = true;
                        j.log.push(format!("-- stopped by {who}"));
                        if j.state == "waiting" {
                            j.state = "cancelled".into();
                            j.ended = Some(now());
                        }
                    }
                    "beat" => {
                        let j = &mut s.jobs[i];
                        if j.state != "running" {
                            return bad(409, &format!("job {id} is {}", j.state));
                        }
                        j.beat = now();
                        let lines = strs(&body, "log");
                        if !lines.is_empty() {
                            j.log = lines.into_iter().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
                        }
                        let c = j.cancel;
                        drop(s);
                        return Response::json(200, Json::obj(vec![("cancel", Json::Bool(c))]).write());
                    }
                    "done" => {
                        if s.jobs[i].state != "running" {
                            return bad(409, &format!("job {id} is {}", s.jobs[i].state));
                        }
                        let status = match st(&body, "status").as_str() {
                            "PASS" => "PASS",
                            _ => "FAIL",
                        };
                        let code = body.get("code").and_then(Json::as_f64).unwrap_or(0.0) as i64;
                        s.finish_round(i, status, code);
                    }
                    _ => return bad(404, "no such action"),
                }
                let j = s.jobs[i].to_json(&s.cfg);
                self.changed(&s);
                Response::json(200, j.write())
            }
            ("POST", ["api", "agent", "next"]) => {
                if self.token.is_empty() || self.who(&r).is_none() {
                    return bad(401, "the queue's token is needed");
                }
                let agent = st(&body, "agent");
                let wait = body.get("wait").and_then(Json::as_f64).unwrap_or(25.0).clamp(0.0, 50.0);
                self.next_for_agent(&agent, wait)
            }
            ("GET", _) if self.site.is_some() && parts.first() != Some(&"api") => self.file(&r, &parts),
            _ => bad(404, "no such thing"),
        }
    }

    fn file(&self, r: &Request, parts: &[&str]) -> Response {
        if !self.may_read(r) {
            return bad(403, "not from here");
        }
        if parts.iter().any(|p| p.starts_with('.') || p.contains('\\')) {
            return bad(404, "no such page");
        }
        let mut p = self.site.clone().unwrap();
        for x in parts.iter().filter(|x| !x.is_empty()) {
            p.push(x);
        }
        if p.is_dir() {
            p.push("index.html");
        }
        let ctype = match p.extension().and_then(|e| e.to_str()) {
            Some("html") => "text/html; charset=utf-8",
            Some("json") => "application/json",
            Some("css") => "text/css",
            Some("js") => "text/javascript",
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            _ => "application/octet-stream",
        };
        match std::fs::read(&p) {
            Ok(body) => Response { status: 200, ctype, body },
            Err(_) => bad(404, "no such page"),
        }
    }

    fn add(&self, b: &Json, who: &str) -> Response {
        let mut s = self.st.lock().unwrap();
        let kid = st(b, "kind");
        let Some(k) = s.kind(&kid).cloned() else { return bad(400, &format!("no kind of run {kid:?}")) };
        let stage = b.get("stage").and_then(Json::as_str).filter(|x| !x.is_empty()).map(String::from);
        if let Some(sg) = &stage {
            if !k.stages.is_empty() && !k.stages.contains(sg) {
                return bad(400, &format!("{}: stage one of {}", k.id, k.stages.join(", ")));
            }
        }
        let gitref = b.get("ref").and_then(Json::as_str).map(str::trim).filter(|x| !x.is_empty()).map(String::from).or(k.default_ref.clone());
        if let Some(g) = &gitref {
            // A ref goes to git as one word: no options, no shell.
            if g.starts_with('-') || !g.chars().all(|c| c.is_ascii_alphanumeric() || "._/-+".contains(c)) {
                return bad(400, &format!("{g:?} is not a branch, tag or commit"));
            }
        }
        let rounds = b.get("rounds").and_then(Json::as_f64).unwrap_or(1.0).max(0.0) as u64;
        let interval = b.get("interval_s").and_then(Json::as_f64).unwrap_or(0.0).max(0.0) as u64;
        let id = s.next_id;
        s.next_id += 1;
        let t = now();
        s.jobs.push(Job {
            id,
            kind: Some(k.id.clone()),
            bench: k.bench.clone(),
            what: k.title.clone(),
            who: who.to_string(),
            note: st(b, "note").chars().take(300).collect(),
            added: t,
            gitref,
            stage,
            rounds,
            interval,
            stop_on_fail: b.get("stop_on_fail").and_then(Json::as_bool).unwrap_or(false),
            done: 0,
            failed: 0,
            state: "waiting".into(),
            by: None,
            round_started: None,
            not_before: 0.0,
            beat: t,
            polled: t,
            log: vec![],
            cancel: false,
            ended: None,
            results: vec![],
            needs: k.needs.clone(),
        });
        let j = s.jobs.last().unwrap().to_json(&s.cfg);
        self.changed(&s);
        Response::json(200, j.write())
    }

    /// A held run asks whether its turn has come; it waits here until it has, or `wait` seconds.
    fn poll_hold(&self, id: u64, wait: f64, mine: bool) -> Response {
        let end = now() + wait;
        let mut s = self.st.lock().unwrap();
        loop {
            let Some(i) = s.jobs.iter().position(|j| j.id == id) else { return bad(404, "no such job") };
            if mine {
                s.jobs[i].polled = now();
            }
            if mine && s.jobs[i].kind.is_none() && s.jobs[i].state == "waiting" && s.head(&s.jobs[i].bench.clone()) == Some(i) {
                s.start(i, "hold");
                self.changed(&s);
            }
            let left = end - now();
            if s.jobs[i].state != "waiting" || left <= 0.0 {
                let mut j = s.jobs[i].to_json(&s.cfg);
                let ahead = s.jobs[..i].iter().filter(|x| x.bench == s.jobs[i].bench && !x.finished()).count();
                j.set("ahead", Json::Num(ahead as f64));
                if s.jobs[i].state == "waiting" {
                    if let Some(m) = s.missing(&s.jobs[i]) {
                        j.set("waits_for", Json::str(m));
                    }
                }
                j.set("env", s.cfg.env_for(&s.jobs[i].bench, &s.jobs[i].needs));
                return Response::json(200, j.write());
            }
            s = self.cv.wait_timeout(s, Duration::from_secs_f64(left.min(5.0))).unwrap().0;
        }
    }

    fn next_for_agent(&self, agent: &str, wait: f64) -> Response {
        let end = now() + wait;
        let mut s = self.st.lock().unwrap();
        loop {
            let benches: Vec<String> = s.cfg.benches.iter().map(|b| b.name.clone()).collect();
            for b in benches {
                let Some(i) = s.head(&b) else { continue };
                let Some(k) = s.jobs[i].kind.clone().and_then(|k| s.kind(&k).cloned()) else { continue };
                if k.agent != agent {
                    continue;
                }
                s.start(i, agent);
                let mut j = s.jobs[i].to_json(&s.cfg);
                j.set("command", Json::str(k.command.as_str()));
                j.set("repo", opt(&k.repo));
                j.set("round", Json::Num((s.jobs[i].done + 1) as f64));
                j.set("env", s.cfg.env_for(&b, &s.jobs[i].needs));
                self.changed(&s);
                return Response::json(200, j.write());
            }
            let left = end - now();
            if left <= 0.0 {
                return Response { status: 204, ctype: "text/plain", body: vec![] };
            }
            s = self.cv.wait_timeout(s, Duration::from_secs_f64(left.min(5.0))).unwrap().0;
        }
    }

    pub fn tick(&self) {
        let mut s = self.st.lock().unwrap();
        if s.sweep() {
            self.changed(&s);
        } else {
            // A series' pause may have ended: wake the agents to look again.
            self.cv.notify_all();
        }
    }
}

/// A hold command the queue runs.
struct Holding {
    owner: Owner,
    child: std::process::Child,
    /// Kept open: a hold command may end when it closes (the queue has gone).
    _stdin: Option<std::process::ChildStdin>,
}

/// Stops a hold command and waits for it (killed if it does not end in 10 s).
fn let_go(mut c: std::process::Child) -> String {
    stop(&c);
    for _ in 0..100 {
        if let Ok(Some(s)) = c.try_wait() {
            return format!("exit {}", s.code().map(|c| c.to_string()).unwrap_or("by signal".into()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill").arg("-KILL").arg(format!("-{}", c.id())).status();
    }
    let _ = c.kill();
    let _ = c.wait();
    "killed".into()
}

impl Server {
    fn note(&self, s: &mut State, owner: &Owner, line: String) {
        if let Owner::Job(id) = owner {
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == *id) {
                j.log.push(line);
            }
        }
    }

    /// Keeps each resource held for whom it should be, for as long as the queue runs.
    fn keep_resources(self: &Arc<Self>) {
        let mut holding: std::collections::HashMap<String, Holding> = Default::default();
        let mut not_before: std::collections::HashMap<String, f64> = Default::default();
        let mut runs: u64 = 0;
        loop {
            let (wanted, cmds) = {
                let s = self.st.lock().unwrap();
                (s.wanted(), s.cfg.resources.iter().filter_map(|r| r.hold.clone().map(|h| (r.name.clone(), (h, r.bench.clone())))).collect::<std::collections::HashMap<_, _>>())
            };
            for (name, owner) in wanted {
                // Ended by itself: not held; started again after a while if still wanted.
                if let Some(h) = holding.get_mut(&name) {
                    if let Ok(Some(e)) = h.child.try_wait() {
                        let h = holding.remove(&name).unwrap();
                        let mut s = self.st.lock().unwrap();
                        let r = s.res.entry(name.clone()).or_default();
                        let line = format!("the hold ended (exit {}): {}", e.code().map(|c| c.to_string()).unwrap_or("by signal".into()), r.line);
                        r.held = false;
                        r.line = line.clone();
                        self.note(&mut s, &h.owner, format!("-- {name}: {line}"));
                        not_before.insert(name.clone(), now() + 15.0);
                        self.changed(&s);
                    }
                }
                if holding.get(&name).is_some_and(|h| Some(&h.owner) != owner.as_ref()) {
                    let h = holding.remove(&name).unwrap();
                    let how = let_go(h.child);
                    let mut s = self.st.lock().unwrap();
                    let r = s.res.entry(name.clone()).or_default();
                    *r = Held { line: format!("let go ({how})"), since: now(), ..Default::default() };
                    self.note(&mut s, &h.owner, format!("-- {name} let go"));
                    self.changed(&s);
                }
                let Some(owner) = owner else { continue };
                if holding.contains_key(&name) || not_before.get(&name).is_some_and(|t| *t > now()) {
                    continue;
                }
                let Some((cmd, bench)) = cmds.get(&name) else { continue };
                runs += 1;
                let run = runs;
                let (job, bench) = {
                    let s = self.st.lock().unwrap();
                    match &owner {
                        Owner::Bench(b) => (None, b.clone()),
                        Owner::Job(id) => (s.jobs.iter().find(|j| j.id == *id).cloned(), bench.clone().unwrap_or_default()),
                    }
                };
                let bench = job.as_ref().map(|j| j.bench.clone()).unwrap_or(bench);
                let mut c = std::process::Command::new("sh");
                c.arg("-c")
                    .arg(cmd)
                    .env("TC_RES_NAME", &name)
                    .env("TC_BENCH", &bench)
                    .env("TC_RES_FOR", match &job {
                        Some(j) => format!("#{} {} ({})", j.id, j.what, j.who),
                        None => format!("bench {bench}"),
                    })
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
                if let Some(j) = &job {
                    c.env("TC_JOB", j.id.to_string());
                }
                group(&mut c);
                let mut s = self.st.lock().unwrap();
                match c.spawn() {
                    Ok(mut child) => {
                        for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
                            let me = self.clone();
                            let name = name.clone();
                            std::thread::spawn(move || {
                                use std::io::BufRead;
                                for l in std::io::BufReader::new(pipe).lines().map_while(Result::ok) {
                                    let l = l.trim().to_string();
                                    if l.is_empty() {
                                        continue;
                                    }
                                    let mut s = me.st.lock().unwrap();
                                    let Some(r) = s.res.get_mut(&name) else { continue };
                                    if r.run != run {
                                        break;
                                    }
                                    r.line = l.chars().take(300).collect();
                                    if l.starts_with("held") && !r.held {
                                        r.held = true;
                                        r.since = now();
                                        let o = r.owner.clone();
                                        if let Some(o) = o {
                                            me.note(&mut s, &o, format!("-- {name} held: {l}"));
                                        }
                                        me.changed(&s);
                                    }
                                }
                            });
                        }
                        s.res.insert(name.clone(), Held { owner: Some(owner.clone()), held: false, run, line: "holding…".into(), since: now() });
                        holding.insert(name.clone(), Holding { owner, _stdin: child.stdin.take(), child });
                    }
                    Err(e) => {
                        s.res.insert(name.clone(), Held { owner: Some(owner), line: format!("sh: {e}"), since: now(), ..Default::default() });
                        not_before.insert(name.clone(), now() + 15.0);
                    }
                }
                self.changed(&s);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

pub fn serve(org: &str, listen: &str, token: String, web_from: Vec<IpAddr>, site: Option<PathBuf>) -> Result<(), String> {
    let cfg_path = crate::history::dir(org).join("queue.json");
    let cfg = Config::load(&cfg_path)?;
    let n = (cfg.benches.len(), cfg.kinds.len());
    let mut s = Server::new(org, cfg, token, web_from);
    s.site = site;
    let srv = Arc::new(s);
    let t = srv.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(5));
        t.tick();
    });
    let k = srv.clone();
    std::thread::spawn(move || k.keep_resources());
    println!("testcraft queue: {} bench(es), {} kind(s) of run, on http://{listen}", n.0, n.1);
    let h = srv.clone();
    http::serve(listen, move |r| h.handle(r))
}

// ---- the programs that use the queue ----

pub struct Client {
    pub server: String,
    pub token: String,
    pub who: String,
}

impl Client {
    pub fn call(&self, method: &str, path: &str, body: Option<&Json>, timeout_s: u64) -> Result<(u16, Json), String> {
        let b = body.map(|b| b.write()).unwrap_or_default();
        let h = vec![("Authorization", format!("Bearer {}", self.token)), ("X-TestCraft-Who", self.who.clone())];
        let (code, text) = http::request(method, &format!("{}{path}", self.server.trim_end_matches('/')), &h, b.as_bytes(), Duration::from_secs(timeout_s))?;
        let j = if text.trim().is_empty() { Json::Null } else { Json::parse(&text).unwrap_or(Json::str(text)) };
        if code >= 400 {
            return Err(format!("{}: {}", self.server, j.get("error").and_then(Json::as_str).unwrap_or(&format!("HTTP {code}"))));
        }
        Ok((code, j))
    }
}

#[cfg(unix)]
fn group(c: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    c.process_group(0);
}
#[cfg(not(unix))]
fn group(_: &mut std::process::Command) {}

/// Stops a run with everything it started (a shell, its tests, their helpers).
fn stop(child: &std::process::Child) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill").arg("-TERM").arg(format!("-{}", child.id())).status();
    }
    #[cfg(not(unix))]
    {
        let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).status();
    }
}

/// Waits for the bench, runs `cmd` holding it, and lets go: the command's exit code.
pub fn hold(c: &Client, bench: &str, what: &str, gitref: Option<&str>, needs: &[String], cmd: &[String]) -> Result<i32, String> {
    let mut req = Json::obj(vec![
        ("bench", Json::str(bench)),
        ("what", Json::str(what)),
        ("who", Json::str(c.who.as_str())),
        ("needs", Json::Arr(needs.iter().map(|n| Json::str(n.as_str())).collect())),
    ]);
    if let Some(g) = gitref {
        req.set("ref", Json::str(g));
    }
    let (_, j) = c.call("POST", "/api/hold", Some(&req), 20)?;
    let id = j.get("id").and_then(Json::as_f64).ok_or("the queue gave no job id")? as u64;
    eprintln!("testcraft hold: #{id} on {bench}, waiting for the bench");
    let mut last_ahead = -1.0;
    let mut last_wait = String::new();
    let env;
    loop {
        let (_, j) = match c.call("GET", &format!("/api/jobs/{id}?wait=25"), None, 40) {
            Ok(x) => x,
            Err(e) => {
                eprintln!("testcraft hold: {e}; asking again");
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
        };
        match j.get("state").and_then(Json::as_str).unwrap_or("") {
            "running" => {
                env = j.get("env").cloned().unwrap_or(Json::obj(vec![]));
                break;
            }
            "waiting" => {
                let a = j.get("ahead").and_then(Json::as_f64).unwrap_or(0.0);
                if a != last_ahead {
                    eprintln!("testcraft hold: #{id}: {a} ahead");
                    last_ahead = a;
                }
                let w = st(&j, "waits_for");
                if a == 0.0 && !w.is_empty() && w != last_wait {
                    eprintln!("testcraft hold: #{id}: waiting for {w}");
                    last_wait = w;
                }
            }
            s => return Err(format!("#{id} is {s} before it got the bench")),
        }
    }
    eprintln!("testcraft hold: #{id} has {bench}: {}", cmd.join(" "));
    let mut command = std::process::Command::new(&cmd[0]);
    command.args(&cmd[1..]).env("TC_JOB", id.to_string()).env("TC_BENCH", bench);
    set_env(&mut command, &env);
    group(&mut command);
    let mut child = command.spawn().map_err(|e| format!("{}: {e}", cmd[0]))?;
    let code = beat_until_done(c, id, &mut child, None)?;
    let status = if code == 0 { "PASS" } else { "FAIL" };
    let _ = c.call("POST", &format!("/api/jobs/{id}/done"), Some(&Json::obj(vec![("status", Json::str(status)), ("code", Json::Num(code as f64))])), 20);
    eprintln!("testcraft hold: #{id} let go of {bench} ({status}, exit {code})");
    Ok(code)
}

/// The resources' variables the queue gives a run.
fn set_env(c: &mut std::process::Command, env: &Json) {
    if let Json::Obj(kv) = env {
        for (k, v) in kv {
            if let Some(v) = v.as_str() {
                c.env(k, v);
            }
        }
    }
}

/// Tells the queue the run is alive every 10 s (with its last lines), stops it when asked; its exit code.
fn beat_until_done(c: &Client, id: u64, child: &mut std::process::Child, tail: Option<Arc<Mutex<Vec<String>>>>) -> Result<i32, String> {
    let mut last = std::time::Instant::now() - Duration::from_secs(60);
    let mut stopped = false;
    loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(s.code().unwrap_or(if stopped { 130 } else { 1 }));
        }
        if last.elapsed() >= Duration::from_secs(10) {
            last = std::time::Instant::now();
            let log = tail.as_ref().map(|t| t.lock().unwrap().iter().rev().take(40).rev().map(|l| Json::str(l.as_str())).collect()).unwrap_or_default();
            match c.call("POST", &format!("/api/jobs/{id}/beat"), Some(&Json::obj(vec![("log", Json::Arr(log))])), 15) {
                Ok((_, j)) if j.get("cancel").and_then(Json::as_bool) == Some(true) && !stopped => {
                    eprintln!("testcraft: #{id} stopped from the queue");
                    stop(child);
                    stopped = true;
                }
                // The queue has let go of the run (not heard from, or stopped while it was away): it ends here too.
                Err(e) if (e.contains("is lost") || e.contains("is cancelled")) && !stopped => {
                    stop(child);
                    stopped = true;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn sh(dir: &Path, args: &[&str]) -> Result<String, String> {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().map_err(|e| format!("git: {e}"))?;
    if !o.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// The checkout a kind of run starts from, at the ref asked: cloned once, then fetched; ignored files
/// (a Python environment, downloaded tools) are kept between runs.
fn checkout(dir: &Path, repo: &str, gitref: &str) -> Result<String, String> {
    if !dir.join(".git").exists() {
        std::fs::create_dir_all(dir.parent().unwrap_or(dir)).map_err(|e| e.to_string())?;
        let o = std::process::Command::new("git").arg("clone").arg("--quiet").arg(repo).arg(dir).output().map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!("git clone {repo}: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
    }
    sh(dir, &["fetch", "--quiet", "--tags", "--force", "--prune", "origin"])?;
    let target = if sh(dir, &["rev-parse", "--verify", "--quiet", &format!("origin/{gitref}^{{commit}}")]).is_ok() { format!("origin/{gitref}") } else { gitref.to_string() };
    sh(dir, &["checkout", "--quiet", "--force", "--detach", &target])?;
    sh(dir, &["clean", "--quiet", "-fd"])?;
    sh(dir, &["describe", "--tags", "--always"])
}

fn outputs(dir: &Path, depth: u32, into: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && depth > 0 {
            outputs(&p, depth - 1, into);
        } else if p.file_name().is_some_and(|n| n == "output.json") {
            into.push(p);
        }
    }
}

/// Runs the kinds of run given to this agent, one at a time, for as long as it is left running.
pub fn agent(c: &Client, name: &str, work: &Path, org: Option<&str>) -> Result<(), String> {
    eprintln!("testcraft agent {name}: asking {} for work (in {})", c.server, work.display());
    loop {
        let (code, job) = match c.call("POST", "/api/agent/next", Some(&Json::obj(vec![("agent", Json::str(name)), ("wait", Json::Num(25.0))])), 40) {
            Ok(x) => x,
            Err(e) => {
                eprintln!("testcraft agent: {e}");
                std::thread::sleep(Duration::from_secs(10));
                continue;
            }
        };
        if code == 204 {
            continue;
        }
        let id = job.get("id").and_then(Json::as_f64).unwrap_or(0.0) as u64;
        let round = job.get("round").and_then(Json::as_f64).unwrap_or(1.0) as u64;
        let rounds = job.get("rounds").and_then(Json::as_f64).unwrap_or(1.0) as u64;
        let (code, status) = match run_job(c, name, work, org, &job, id, round, rounds) {
            Ok(code) => (code, if code == 0 { "PASS" } else { "FAIL" }),
            Err(e) => {
                eprintln!("testcraft agent: #{id}: {e}");
                let _ = c.call("POST", &format!("/api/jobs/{id}/beat"), Some(&Json::obj(vec![("log", Json::Arr(vec![Json::str(format!("-- {e}"))]))])), 15);
                (255, "FAIL")
            }
        };
        let _ = c.call("POST", &format!("/api/jobs/{id}/done"), Some(&Json::obj(vec![("status", Json::str(status)), ("code", Json::Num(code as f64))])), 20);
        eprintln!("testcraft agent: #{id} round {round}: {status} (exit {code})");
    }
}

#[allow(clippy::too_many_arguments)]
fn run_job(c: &Client, name: &str, work: &Path, org: Option<&str>, job: &Json, id: u64, round: u64, rounds: u64) -> Result<i32, String> {
    let bench = st(job, "bench");
    let kind = st(job, "kind");
    let gitref = st(job, "ref");
    let base = work.join(&bench);
    let out = base.join("out").join(format!("{id}-{round}"));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let tail = Arc::new(Mutex::new(Vec::<String>::new()));
    let say = |l: String| {
        eprintln!("#{id} {l}");
        let mut t = tail.lock().unwrap();
        t.push(l);
        let n = t.len();
        if n > 400 {
            t.drain(..n - 400);
        }
    };
    let dir = match job.get("repo").and_then(Json::as_str) {
        Some(repo) => {
            let d = base.join(format!("{kind}-checkout"));
            say(format!("-- {kind} round {round}{}: checking out {gitref}", if rounds == 0 { " (until stopped)".to_string() } else { format!(" of {rounds}") }));
            let v = checkout(&d, repo, if gitref.is_empty() { "HEAD" } else { &gitref })?;
            say(format!("-- at {v}"));
            d
        }
        None => base.clone(),
    };
    if let Some(Json::Obj(kv)) = job.get("env") {
        let has: Vec<String> = kv.iter().filter(|(k, _)| k.starts_with("TC_RES_")).filter_map(|(_, v)| v.as_str().map(String::from)).collect();
        if !has.is_empty() {
            say(format!("-- has {}", has.join(", ")));
        }
    }
    let mut command = std::process::Command::new("sh");
    command
        .arg("-c")
        .arg(st(job, "command"))
        .current_dir(&dir)
        .env("TC_JOB", id.to_string())
        .env("TC_ROUND", round.to_string())
        .env("TC_ROUNDS", rounds.to_string())
        .env("TC_REF", &gitref)
        .env("TC_STAGE", st(job, "stage"))
        .env("TC_OUT", &out)
        .env("TC_BENCH", &bench)
        .env("TC_AGENT", name)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    set_env(&mut command, job.get("env").unwrap_or(&Json::Null));
    group(&mut command);
    let mut child = command.spawn().map_err(|e| format!("sh: {e}"))?;
    let mut readers = vec![];
    let logf = Arc::new(Mutex::new(std::fs::File::create(out.join("run.log")).map_err(|e| e.to_string())?));
    for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
        let t = tail.clone();
        let f = logf.clone();
        readers.push(std::thread::spawn(move || {
            use std::io::{BufRead, Write};
            for l in std::io::BufReader::new(pipe).lines().map_while(Result::ok) {
                let _ = writeln!(f.lock().unwrap(), "{l}");
                let mut t = t.lock().unwrap();
                t.push(l);
                let n = t.len();
                if n > 400 {
                    t.drain(..n - 400);
                }
            }
        }));
    }
    let code = beat_until_done(c, id, &mut child, Some(tail.clone()))?;
    for r in readers {
        let _ = r.join();
    }
    // What the run measured goes to the history, with the queue's job named.
    let mut found = vec![];
    outputs(&out, 4, &mut found);
    for f in found {
        if let Ok(mut j) = std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|t| Json::parse(&t)) {
            let mut inputs = j.get("inputs").cloned().unwrap_or(Json::obj(vec![]));
            inputs.set("queue_job", Json::str(format!("#{id} {kind} round {round}{}", if rounds > 0 { format!("/{rounds}") } else { String::new() })));
            inputs.set("queued_by", Json::str(st(job, "who")));
            // What it takes to run it again from the history: the kind and the ref (the stage is in the run).
            inputs.set("queue_kind", Json::str(kind.as_str()));
            if !gitref.is_empty() {
                inputs.set("ref", Json::str(gitref.as_str()));
            }
            j.set("inputs", inputs);
            let _ = std::fs::write(&f, j.pretty());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut add = std::process::Command::new(exe);
        add.arg("add").arg(f.parent().unwrap_or(&out));
        if let Some(o) = org {
            add.arg("--org").arg(o);
        }
        match add.output() {
            Ok(o) => say(format!("-- {}", String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim())),
            Err(e) => say(format!("-- testcraft add: {e}")),
        }
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_round_trip() {
        for t in [0.0, 1_796_567_042.0, 951_782_400.0] {
            assert_eq!(parse_iso(&iso(t)), Some(t), "{}", iso(t));
        }
    }

    fn cfg() -> Config {
        Config {
            benches: vec![Bench { name: "b".into(), title: "B".into(), fixed: vec![] }, Bench { name: "c".into(), title: "C".into(), fixed: vec![] }],
            resources: vec![
                Resource { name: "probe".into(), what: "the probe".into(), bench: Some("b".into()), hold: Some("true".into()), env: vec![("SN".into(), "1".into())] },
                Resource { name: "meter".into(), what: "a meter".into(), bench: None, hold: Some("true".into()), env: vec![] },
            ],
            kinds: vec![Kind {
                id: "k".into(),
                bench: "b".into(),
                title: "K".into(),
                doc: String::new(),
                agent: "a".into(),
                repo: None,
                default_ref: None,
                command: "true".into(),
                stages: vec![],
                needs: vec![],
            }],
        }
    }

    fn job(id: u64, bench: &str, needs: &[&str]) -> Job {
        let j = format!(r#"{{"id":{id},"bench":"{bench}","state":"waiting","needs":[{}]}}"#, needs.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(","));
        Job::from_json(&Json::parse(&j).unwrap()).unwrap()
    }

    #[test]
    fn a_run_waits_for_what_it_needs() {
        let mut s = State { cfg: cfg(), jobs: vec![job(1, "b", &["probe", "meter"]), job(2, "c", &["meter"])], next_id: 3, path: std::env::temp_dir().join("tcq-unused.json"), res: Default::default() };
        assert!(s.cfg.check_needs("c", &["probe".into()]).is_err(), "another bench's resource");
        assert!(s.cfg.check_needs("c", &["meter".into()]).is_ok());
        // The bench's own is held for the bench; the shared one for the first job in line that needs it.
        let w = s.wanted();
        assert_eq!(w, vec![("probe".into(), Some(Owner::Bench("b".into()))), ("meter".into(), Some(Owner::Job(1)))]);
        assert_eq!(s.head("b"), None, "nothing held yet");
        assert_eq!(s.missing(&s.jobs[0]).as_deref(), Some("probe"));
        s.res.insert("probe".into(), Held { owner: Some(Owner::Bench("b".into())), held: true, ..Default::default() });
        s.res.insert("meter".into(), Held { owner: Some(Owner::Job(1)), held: true, ..Default::default() });
        assert_eq!(s.head("b"), Some(0));
        assert_eq!(s.head("c"), None, "the meter is held for #1");
        s.start(0, "a");
        assert_eq!(s.wanted()[1].1, Some(Owner::Job(1)), "kept while #1 runs");
        s.finish_round(0, "PASS", 0);
        assert_eq!(s.wanted()[1].1, Some(Owner::Job(2)), "then #2's turn");
        let env = s.cfg.env_for("b", &["meter".into()]);
        assert_eq!(env.get("TC_RES_PROBE").and_then(Json::as_str), Some("the probe"));
        assert_eq!(env.get("SN").and_then(Json::as_str), Some("1"));
        assert_eq!(env.get("TC_RES_METER").and_then(Json::as_str), Some("a meter"));
        assert!(s.cfg.env_for("c", &[]).get("TC_RES_PROBE").is_none());
    }

    #[test]
    fn one_at_a_time_and_a_series_keeps_its_place() {
        let dir = std::env::temp_dir().join(format!("tcq-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = State { cfg: cfg(), jobs: vec![], next_id: 1, path: dir.join("s.json"), res: Default::default() };
        let srv = Server { st: Mutex::new(State { cfg: cfg(), jobs: vec![], next_id: 1, path: dir.join("s.json"), res: Default::default() }), cv: Condvar::new(), token: "t".into(), web_from: vec![], org: "x".into(), site: None };
        let r = srv.add(&Json::parse(r#"{"kind":"k","rounds":2}"#).unwrap(), "ari");
        assert_eq!(r.status, 200);
        srv.add(&Json::parse(r#"{"kind":"k"}"#).unwrap(), "arik");
        std::mem::swap(&mut s, &mut srv.st.lock().unwrap());
        assert_eq!(s.head("b"), None, "the bench's probe is not held yet");
        s.res.insert("probe".into(), Held { owner: Some(Owner::Bench("b".into())), held: true, ..Default::default() });
        assert_eq!(s.head("b"), Some(0));
        s.start(0, "a");
        assert_eq!(s.head("b"), None, "a held bench has no next");
        s.finish_round(0, "PASS", 0);
        assert_eq!(s.jobs[0].state, "waiting");
        assert_eq!(s.head("b"), Some(0), "the series' second round comes before the next job");
        s.start(0, "a");
        s.finish_round(0, "FAIL", 1);
        assert_eq!((s.jobs[0].state.as_str(), s.jobs[0].failed), ("done", 1));
        assert_eq!(s.head("b"), Some(1));
        let _ = std::fs::remove_dir_all(dir);
    }
}
