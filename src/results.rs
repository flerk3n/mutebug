//! What was found, and the words for it. The terminal, the report and the JSON all use these.

use crate::mutate::Mutant;
use crate::run::Outcome;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A sentence in which some parts are code
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Bit {
    Text(String),
    Code { code: String },
}
pub type Phrase = Vec<Bit>;

/// For places without colours or formatting
pub fn plain_text(phrase: &[Bit]) -> String {
    let show = |b: &Bit| match b {
        Bit::Text(t) => t.clone(),
        Bit::Code { code } => format!("`{code}`"),
    };
    phrase.iter().map(show).collect()
}

fn text(s: impl Into<String>) -> Bit {
    Bit::Text(s.into())
}
fn code(s: &str) -> Bit {
    Bit::Code { code: s.into() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    WeakCheck,
    MissingCase,
    NotNoticed,
    NotTested,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::WeakCheck => "Weak check",
            Group::MissingCase => "Missing case",
            Group::NotNoticed => "Not noticed",
            Group::NotTested => "Not tested",
        }
    }
}

#[derive(Serialize)]
pub struct Finding {
    #[serde(flatten)]
    pub mutant: Mutant,
    /// "caught", "missed" or "not run"
    pub result: &'static str,
    pub caught_by: Option<String>,
    /// How many tests run this code
    pub tests: usize,
    /// How many of them certainly got a different value because of the break
    pub affected: usize,
    /// Some of those tests, or of all that run this code if none was affected
    pub examples: Vec<String>,
    /// Why it matters; nothing for breaks that were caught
    pub group: Option<Group>,
    /// What was done to the code
    pub change: Phrase,
    /// What the tests made of it
    pub outcome: String,
    /// What a test could do to notice this break
    pub idea: Phrase,
}

#[derive(Serialize)]
pub struct Results {
    pub project: String,
    /// What was looked at, such as "changes since main"
    pub scope: String,
    pub base: String,
    pub seconds: f64,
    pub tests: usize,
    pub separate_runs: usize,
    pub notes: Vec<String>,
    pub findings: Vec<Finding>,
}

pub fn many(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

impl Finding {
    pub fn new(m: Mutant, outcomes: &[Outcome]) -> Finding {
        let by = outcomes.iter().find_map(|o| o.killed.get(&m.id)).cloned();
        let ran = outcomes.iter().any(|o| o.files.contains_key(&m.id));
        let names = |of: &dyn Fn(&Outcome) -> Option<&BTreeSet<String>>| -> Vec<String> {
            outcomes.iter().filter_map(of).flatten().cloned().collect()
        };
        let maybe = names(&|o| o.felt.get(&m.id));
        // A difference that the rest of a condition may have hidden is nobody's fault
        let certain = if m.hidden {
            vec![]
        } else if m.always {
            maybe.clone()
        } else {
            names(&|o| o.differed.get(&m.id))
        };
        let all = names(&|o| o.tests.get(&m.id));
        let (tests, affected) = (all.len(), certain.len());
        let examples = if affected == 0 { all } else { certain };
        let examples = examples.into_iter().take(5).collect();
        let result = match (&by, ran) {
            (Some(_), _) => "caught",
            (None, true) => "missed",
            (None, false) => "not run",
        };
        let group = match result {
            "caught" => None,
            "not run" => Some(Group::NotTested),
            _ if affected > 0 => Some(Group::WeakCheck),
            _ if m.checked && tests > 0 && maybe.is_empty() => Some(Group::MissingCase),
            _ => Some(Group::NotNoticed),
        };
        let outcome = match group {
            None => "A test noticed.".into(),
            Some(Group::NotTested) => "No test runs this code, so nothing could notice.".into(),
            Some(Group::WeakCheck) if affected == 1 => {
                "1 test got a different result here and still passed.".into()
            }
            Some(Group::WeakCheck) => {
                format!("{affected} tests got a different result here, and none of them noticed.")
            }
            Some(Group::MissingCase) if tests == 1 => {
                "1 test runs this code, but it doesn't try a case where that matters.".into()
            }
            Some(Group::MissingCase) => {
                format!("{tests} tests run this code, but none tries a case where that matters.")
            }
            Some(Group::NotNoticed) => match tests {
                0 => "Every test still passed.".into(),
                1 => "The 1 test that runs this code still passed.".into(),
                2 => "Both tests that run this code still passed.".into(),
                n => format!("All {n} tests that run this code still passed."),
            },
        };
        let change = change(&m);
        // Where tests already reach the case that matters, another case wouldn't help
        let idea = match group {
            Some(Group::WeakCheck) if affected == 1 => {
                vec![text(
                    "Check more of the result in the test that already gets a different one.",
                )]
            }
            Some(Group::WeakCheck) => {
                vec![text(
                    "Check more of the result in one of the tests that already get a different one.",
                )]
            }
            _ => idea(&m),
        };
        Finding {
            mutant: m,
            result,
            caught_by: by,
            tests,
            affected,
            examples,
            group,
            change,
            outcome,
            idea,
        }
    }
}

fn change(m: &Mutant) -> Phrase {
    match m.kind {
        "removed call" => vec![text("Removed "), code(&m.before)],
        "condition" | "part" => {
            let always = format!(" always {}", m.after.to_lowercase());
            vec![text("Made "), code(&m.before), text(always)]
        }
        "pattern" => vec![text("Changed the pattern to "), code(&m.after)],
        _ => vec![
            text("Changed "),
            code(&m.before),
            text(" to "),
            code(&m.after),
        ],
    }
}

fn idea(m: &Mutant) -> Phrase {
    // Shortened code reads badly inside a sentence
    let it = || {
        if m.before.ends_with("...") {
            text("this")
        } else {
            code(&m.before)
        }
    };
    let around = |a: &str, b: &str| vec![text(a), it(), text(b)];
    match m.kind {
        "comparison" if matches!(m.before.as_str(), "<" | "<=" | ">" | ">=") => {
            around("Try a case where both sides of ", " are equal.")
        }
        "comparison" => around("Try one case where ", " holds and one where it doesn't."),
        "logic" => around("Try a case where only one side of ", " is true."),
        "part" => {
            let other = m.after.to_lowercase() == "false";
            around("Try a case where only ", &format!(" is {other}."))
        }
        "condition" => {
            let other = m.after.to_lowercase() == "false";
            around(
                "Try a case where ",
                &format!(" is {other}, and check the result."),
            )
        }
        "negation" => around("Try ", " both ways, and check that the results differ."),
        "return value" => vec![text("Check the value that is returned here.")],
        "removed call" => around("Check what ", " is supposed to change."),
        "true/false" => around("Check something that depends on this ", "."),
        "pattern" => vec![text(
            "Try text that only just matches this pattern, and text that only just doesn't.",
        )],
        _ => vec![text("Check the exact result this leads to.")],
    }
}

impl Results {
    pub fn unnoticed(&self) -> usize {
        self.findings.iter().filter(|f| f.group.is_some()).count()
    }

    /// Files that no test runs at all, which says more than each of their lines would
    pub fn untested(&self) -> Vec<&str> {
        let mut files: BTreeMap<&str, bool> = BTreeMap::new();
        for f in &self.findings {
            *files.entry(&f.mutant.file).or_insert(true) &= f.group == Some(Group::NotTested);
        }
        files.retain(|_, untested| *untested);
        files.into_keys().collect()
    }

    /// Says which files no test runs, if there are any
    pub fn untested_line(&self) -> Option<String> {
        match self.untested()[..] {
            [] => None,
            [_] => Some("No test runs this file at all:".into()),
            ref files => Some(format!("No test runs these {} files at all:", files.len())),
        }
    }

    /// Counts only files that some test runs, so that untested ones don't drown the rest
    pub fn headline(&self) -> String {
        let untested = self.untested();
        let tested = |f: &&Finding| !untested.contains(&f.mutant.file.as_str());
        let all = self.findings.iter().filter(tested).count();
        let missed = self.findings.iter().filter(tested);
        match (missed.filter(|f| f.group.is_some()).count(), all) {
            (_, 0) if !untested.is_empty() => "No test runs this code".into(),
            (_, 0) => "Nothing to check".into(),
            (0, 1) => "Your tests noticed the 1 break".into(),
            (0, all) => format!("Your tests noticed all {all} breaks"),
            (some, all) => format!("{some} of {} went unnoticed", many(all, "break")),
        }
    }

    /// The findings worth showing first, without the files that no test runs
    pub fn worst(&self) -> Vec<&Finding> {
        let untested = self.untested();
        let mut lines = self.lines();
        lines.retain(|f| !untested.contains(&f.mutant.file.as_str()));
        lines
    }

    pub fn about(&self) -> String {
        if self.findings.is_empty() {
            return format!("{}, {}.", self.project, self.scope);
        }
        let (tests, secs) = (many(self.tests, "test"), self.seconds);
        format!(
            "{}, {}. {tests}, {secs:.1} seconds.",
            self.project, self.scope
        )
    }

    /// One finding per line of code, which is enough to act on, with the most telling first
    fn lines(&self) -> Vec<&Finding> {
        let mut places: BTreeMap<(&str, usize), &Finding> = BTreeMap::new();
        for f in self.findings.iter().filter(|f| f.group.is_some()) {
            let best = places.entry((&f.mutant.file, f.mutant.line)).or_insert(f);
            if (f.group, best.affected) < (best.group, f.affected) {
                *best = f;
            }
        }
        let mut worst: Vec<_> = places.into_values().collect();
        worst.sort_by_key(|f| f.group);
        worst
    }

    /// The report: one page that works on its own, without a network
    pub fn html(&self, root: &Path) -> String {
        const AROUND: usize = 10;
        let mut files: BTreeMap<&str, BTreeMap<usize, String>> = BTreeMap::new();
        for f in self.findings.iter().filter(|f| f.group.is_some()) {
            let m = &f.mutant;
            let src = std::fs::read_to_string(root.join(&m.file)).unwrap_or_default();
            let lines = files.entry(&m.file).or_default();
            let first = m.line.saturating_sub(AROUND).max(1);
            let count = m.end_line + AROUND + 1 - first;
            for (i, l) in src.lines().enumerate().skip(first - 1).take(count) {
                lines.insert(i + 1, l.to_string());
            }
        }
        let mut data = serde_json::to_value(self).unwrap_or_default();
        data["files"] = serde_json::to_value(files).unwrap_or_default();
        data["headline"] = self.headline().into();
        data["about"] = self.about().into();
        data["worst"] = self.lines().iter().map(|f| f.mutant.id).collect();
        // `<` could end the script that holds the data
        let data = data.to_string().replace('<', "\\u003c");
        include_str!("../report/template.html").replacen("/*DATA*/", &data, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutate::{Lang, instrument};

    fn results(src: &str) -> Results {
        let found = instrument(src, Lang::Ts, "gone.ts", None, 1)
            .unwrap()
            .mutants;
        Results {
            project: "p".into(),
            scope: "changes since main".into(),
            base: String::new(),
            seconds: 1.0,
            tests: 1,
            separate_runs: 0,
            notes: vec![],
            findings: found.into_iter().map(|m| Finding::new(m, &[])).collect(),
        }
    }

    #[test]
    fn code_cannot_escape_into_the_page() {
        let page = results("if (a < '</script><script>alert(1)//') {}").html(Path::new("/"));
        assert!(
            !page.contains("alert(1)//'</"),
            "the code must not appear unescaped"
        );
        assert_eq!(
            page.matches("</script>").count(),
            2,
            "only the page's own scripts end"
        );
    }

    #[test]
    fn one_finding_per_line() {
        let r = results("if (a < b && c > d) {}\nif (e) {}");
        assert!(r.findings.len() > 4);
        assert_eq!(r.lines().len(), 2);
    }

    #[test]
    fn untested_files_are_named_once() {
        let mut r = results("if (a < b) {}\nif (e) {}");
        assert_eq!(r.untested(), ["gone.ts"]);
        assert_eq!(r.headline(), "No test runs this code");
        assert!(r.worst().is_empty());
        // Another file, with one break noticed and the others not
        let mut more = results("if (a < b) {}").findings;
        for f in &mut more {
            f.mutant.file = "kept.ts".into();
        }
        more[0].group = None;
        let all = more.len();
        r.findings.extend(more);
        assert_eq!(r.untested(), ["gone.ts"]);
        assert_eq!(
            r.headline(),
            format!("{} of {all} breaks went unnoticed", all - 1)
        );
        assert!(r.worst().iter().all(|f| f.mutant.file == "kept.ts"));
    }
}
