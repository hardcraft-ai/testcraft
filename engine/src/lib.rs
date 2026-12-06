// SPDX-License-Identifier: Apache-2.0
//! TestCraft: keyword-driven tests for the boards you make, written once and run in two places: in CI while
//! the board and its firmware are developed, and on the jig when boards are made. A suite is plain text kept
//! with the firmware it tests; its keywords come from libraries in any language (a program answering JSON
//! lines). Measured values are judged against their limits with the reason in words, the run is reported
//! as report.html, log.html and junit.xml, and every run is kept in a history keyed by the unit's own chip
//! id. Part of hardcraft.ai.

pub mod history;
pub mod http;
pub mod json;
pub mod limit;
pub mod queue;
pub mod report;
pub mod robot;
pub mod run;
pub mod suite;
pub mod time;
pub mod web;
pub mod xml;

use std::path::PathBuf;

/// Where the histories are: `TESTCRAFT_HOME`, else `~/TestCraft`.
pub fn home() -> PathBuf {
    match std::env::var("TESTCRAFT_HOME") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => {
            let h = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_else(|_| ".".into());
            PathBuf::from(h).join("TestCraft")
        }
    }
}

/// The history used when none is named: `TESTCRAFT_ORG`, else `org` in `<home>/settings.json`.
pub fn default_org() -> Option<String> {
    if let Ok(o) = std::env::var("TESTCRAFT_ORG") {
        if !o.is_empty() {
            return Some(o);
        }
    }
    let t = std::fs::read_to_string(home().join("settings.json")).ok()?;
    json::Json::parse(&t).ok()?.get("org")?.as_str().filter(|o| !o.is_empty()).map(String::from)
}

/// FNV-1a, 64 bits, as 16 hex digits: names one version of a test definition.
pub fn fnv64(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}
