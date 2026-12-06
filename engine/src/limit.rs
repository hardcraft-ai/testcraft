// SPDX-License-Identifier: Apache-2.0
//! Limits of a measured value and the verdict with its reason: `3.0 .. 3.6 V`, `>= 80 %`, `== vf-2.3.0`.

#[derive(Clone, Debug, PartialEq)]
pub enum Limit {
    /// A number within the limits (either may be missing).
    Range { min: Option<f64>, max: Option<f64> },
    /// Exactly this text, or this number.
    Equals(String),
    /// Anything but this.
    NotEquals(String),
}

#[derive(Clone, Debug)]
pub struct Verdict {
    pub ok: bool,
    /// What the value was against the limit, in words: `2.91 V below 3 V (limit 3 .. 3.6 V)`.
    pub reason: String,
}

/// A number without needless decimals.
pub fn fmt(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{n:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn num(s: &str) -> Result<f64, String> {
    s.replace(',', ".").parse::<f64>().map_err(|_| format!("\"{s}\" is not a number"))
}

/// The leading number of a measured value: `3.42`, `3.42 V`, `3,42`.
pub fn value_num(v: &str) -> Option<f64> {
    v.split_whitespace().next().and_then(|t| num(t).ok())
}

impl Limit {
    /// A limit and its unit from words: `3.0 .. 3.6 V`, `>= 80 %`, `<= 10 ms`, `== text`, `!= text`.
    pub fn parse(words: &[&str]) -> Result<(Limit, Option<String>), String> {
        let unit = |rest: &[&str]| if rest.is_empty() { None } else { Some(rest.join(" ")) };
        match words {
            [a, "..", b, rest @ ..] => {
                let (a, b) = (num(a)?, num(b)?);
                if a > b {
                    return Err(format!("the lower limit {} is above the upper {}", fmt(a), fmt(b)));
                }
                Ok((Limit::Range { min: Some(a), max: Some(b) }, unit(rest)))
            }
            [">=", a, rest @ ..] => Ok((Limit::Range { min: Some(num(a)?), max: None }, unit(rest))),
            ["<=", b, rest @ ..] => Ok((Limit::Range { min: None, max: Some(num(b)?) }, unit(rest))),
            ["==", rest @ ..] if !rest.is_empty() => Ok((Limit::Equals(rest.join(" ")), None)),
            ["!=", rest @ ..] if !rest.is_empty() => Ok((Limit::NotEquals(rest.join(" ")), None)),
            _ => Err(format!(
                "no limit in \"{}\": write MIN .. MAX [unit], >= MIN [unit], <= MAX [unit], == VALUE or != VALUE",
                words.join(" ")
            )),
        }
    }

    pub fn text(&self, unit: Option<&str>) -> String {
        let u = unit.map(|u| format!(" {u}")).unwrap_or_default();
        match self {
            Limit::Range { min: Some(a), max: Some(b) } => format!("{} .. {}{u}", fmt(*a), fmt(*b)),
            Limit::Range { min: Some(a), .. } => format!(">= {}{u}", fmt(*a)),
            Limit::Range { max: Some(b), .. } => format!("<= {}{u}", fmt(*b)),
            Limit::Range { .. } => "any".into(),
            Limit::Equals(v) => format!("== {v}"),
            Limit::NotEquals(v) => format!("!= {v}"),
        }
    }

    pub fn judge(&self, value: &str, unit: Option<&str>) -> Verdict {
        let u = unit.map(|u| format!(" {u}")).unwrap_or_default();
        let lim = self.text(unit);
        match self {
            Limit::Range { min, max } => {
                let Some(v) = value_num(value) else {
                    return Verdict { ok: false, reason: format!("\"{value}\" is not a number (limit {lim})") };
                };
                if let Some(a) = min {
                    if v < *a {
                        return Verdict { ok: false, reason: format!("{}{u} below {}{u} (limit {lim})", fmt(v), fmt(*a)) };
                    }
                }
                if let Some(b) = max {
                    if v > *b {
                        return Verdict { ok: false, reason: format!("{}{u} above {}{u} (limit {lim})", fmt(v), fmt(*b)) };
                    }
                }
                Verdict { ok: true, reason: format!("{}{u} within {lim}", fmt(v)) }
            }
            Limit::Equals(want) => {
                let same = value == want
                    || matches!((value_num(value), value_num(want)), (Some(a), Some(b)) if a == b && value.split_whitespace().count() == 1);
                if same {
                    Verdict { ok: true, reason: format!("{value} as expected") }
                } else {
                    Verdict { ok: false, reason: format!("{value}, expected {want}") }
                }
            }
            Limit::NotEquals(not) => {
                if value == not {
                    Verdict { ok: false, reason: format!("{value}, must not be {not}") }
                } else {
                    Verdict { ok: true, reason: format!("{value}, not {not}") }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let (l, u) = Limit::parse(&["3.0", "..", "3.6", "V"]).unwrap();
        assert_eq!(u.as_deref(), Some("V"));
        assert!(l.judge("3.42", u.as_deref()).ok);
        let v = l.judge("2.91 V", u.as_deref());
        assert!(!v.ok);
        assert_eq!(v.reason, "2.91 V below 3 V (limit 3 .. 3.6 V)");
        assert!(!l.judge("n/a", None).ok);
        assert!(Limit::parse(&["5", "..", "1"]).is_err());
    }

    #[test]
    fn equals() {
        let (l, _) = Limit::parse(&["==", "vf-2.3.0"]).unwrap();
        assert!(l.judge("vf-2.3.0", None).ok);
        assert!(!l.judge("vf-2.2.0", None).ok);
        let (l, _) = Limit::parse(&["==", "8"]).unwrap();
        assert!(l.judge("8.0", None).ok);
    }
}
