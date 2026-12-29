//! From a request to its results: finds the changes, breaks them and runs the tests.

use crate::diff;
use crate::mutate::{self, Lang, Mutant};
use crate::results::{Finding, Results};
use crate::run::{Project, plain, real};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Default)]
pub struct Request {
    /// Any folder inside the project
    pub dir: PathBuf,
    /// Only these files or folders; empty for everything that changed
    pub paths: Vec<PathBuf>,
    /// How many test runs may go on at once, if the user chose
    pub at_once: Option<usize>,
    pub base: Option<String>,
    /// Whole files, not only changed lines
    pub all: bool,
    pub python: Option<PathBuf>,
    pub separate: bool,
    /// Say nothing while working
    pub quiet: bool,
}

/// What will be broken, before any test runs
pub struct Plan {
    pub root: PathBuf,
    pub mutants: Vec<Mutant>,
    base: String,
    checks: mutate::Checks,
    notes: Vec<String>,
    groups: Vec<Group>,
    started: Instant,
}

/// Changed files that are tested together
struct Group {
    project: Project,
    /// Path -> the code with every break in it
    files: BTreeMap<String, String>,
    ids: Vec<usize>,
}

fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let in_folder = path
        .split('/')
        .rev()
        .skip(1)
        .any(|p| matches!(p, "test" | "tests" | "__tests__" | "node_modules"));
    let config = name.contains(".config.") || name.starts_with('.');
    let named = name.contains(".test.")
        || name.contains(".spec.")
        || name.contains(".bench.")
        || name.starts_with("test_")
        || name.ends_with("_test.py")
        || matches!(name, "conftest.py" | "setup.py" | "noxfile.py");
    in_folder || config || named
}

impl Request {
    pub fn plan(&self) -> Result<Plan> {
        let started = Instant::now();
        let root = real(&diff::root(&self.dir)?)?;
        let base = self
            .base
            .clone()
            .unwrap_or_else(|| diff::default_base(&root));
        let wanted: Vec<PathBuf> = self
            .paths
            .iter()
            .map(|p| real(&self.dir.join(p)).with_context(|| format!("can't find {}", p.display())))
            .collect::<Result<_>>()?;
        let changes = if self.all {
            let listed = diff::git(
                &root,
                &["ls-files", "--cached", "--others", "--exclude-standard"],
            )?;
            listed.lines().map(|f| (f.to_string(), None)).collect()
        } else {
            diff::changes(&root, &base)?
        };

        let mut mutants: Vec<Mutant> = vec![];
        let mut checks = mutate::Checks::new();
        let mut notes: Vec<String> = vec![];
        let mut groups: Vec<Group> = vec![];
        for (file, lines) in &changes {
            let path = root.join(file);
            let Some(lang) = Lang::from_path(file) else {
                continue;
            };
            if !path.is_file() {
                continue;
            }
            // In a folder the user names, only what is inside it says what is a test. It may
            // itself be in a folder called `tests`, as sample projects are.
            let inside = if wanted.is_empty() {
                Some(PathBuf::from(file))
            } else {
                let named = wanted
                    .iter()
                    .filter_map(|w| path.strip_prefix(w).ok())
                    .next();
                named.map(|rest| match rest.file_name() {
                    Some(_) => rest.to_path_buf(),
                    // The file itself was named
                    None => path.file_name().map(PathBuf::from).unwrap_or_default(),
                })
            };
            let Some(inside) = inside else { continue };
            if is_test_file(&inside.to_string_lossy().replace('\\', "/")) {
                continue;
            }
            let src = std::fs::read_to_string(&path)?;
            let next = mutants.len() + 1;
            let broken = match mutate::instrument(&src, lang, file, lines.as_ref(), next) {
                Ok(r) => r,
                Err(e) => {
                    notes.push(format!("Skipped {e}"));
                    continue;
                }
            };
            if broken.mutants.is_empty() {
                continue;
            }
            let project = Project::find(&path, &root, lang.is_js(), self.python.as_deref())?;
            let ids = broken.mutants.iter().map(|m| m.id);
            let same =
                |g: &Group| g.project.dir == project.dir && g.project.runner == project.runner;
            let at = groups.iter().position(same).unwrap_or_else(|| {
                groups.push(Group {
                    project,
                    files: BTreeMap::new(),
                    ids: vec![],
                });
                groups.len() - 1
            });
            groups[at].ids.extend(ids);
            groups[at].files.insert(plain(&path), broken.code);
            mutants.extend(broken.mutants);
            checks.extend(broken.checks);
        }

        Ok(Plan {
            root,
            mutants,
            base,
            checks,
            notes,
            groups,
            started,
        })
    }
}

/// The path of `dir` from `root`, or nothing if they are the same
fn inside(root: &Path, dir: &Path) -> String {
    let (root, dir) = (plain(root), plain(dir));
    let rest = dir.strip_prefix(&root).unwrap_or("");
    rest.trim_matches('/').into()
}

impl Plan {
    pub fn run(self, request: &Request) -> Result<Results> {
        let mut outcomes = vec![];
        let mut notes = self.notes;
        for Group {
            project,
            files,
            ids,
        } in &self.groups
        {
            if !request.quiet {
                let name = project.runner.name();
                match inside(&self.root, &project.dir).as_str() {
                    "" => eprintln!("Running your {name} tests..."),
                    place => eprintln!("Running your {name} tests in {place}..."),
                }
            }
            outcomes.push(project.check(
                files,
                &self.checks,
                ids,
                request.separate,
                request.at_once,
            )?);
        }
        if let Some(o) = outcomes.iter().find(|o| o.ran == 0) {
            match o.errors.len() {
                0 => bail!("your test runner started, but found no tests to run"),
                _ => bail!("no tests could run:\n  {}", o.errors.join("\n  ")),
            }
        }
        for (o, group) in outcomes.iter().zip(&self.groups) {
            if o.files.is_empty() {
                let tests = match inside(&self.root, &group.project.dir).as_str() {
                    "" => "your tests".into(),
                    place => format!("the tests in {place}"),
                };
                notes.push(format!(
                    "None of {tests} ran any of this code. If that's wrong, MuteBug may not \
                     understand this project's setup yet."
                ));
            }
            if !o.our_fault.is_empty() {
                notes.push(format!(
                "MuteBug broke {} of your tests by mistake and left them out, so some results may \
                 be wrong. Please report this. First: {}",
                o.our_fault.len(),
                o.our_fault[0]
            ));
            }
            if !o.already_failing.is_empty() {
                let n = o.already_failing.len();
                let (tests, were) = if n == 1 {
                    ("test", "was")
                } else {
                    ("tests", "were")
                };
                notes.push(format!(
                    "{n} {tests} already failed with nothing broken and {were} left out. First: {}",
                    o.already_failing[0]
                ));
            }
            notes.extend(o.errors.iter().map(|e| format!("Test problem: {e}")));
        }
        let short = |b: &str| {
            if b.len() == 40 {
                b[..7].to_string()
            } else {
                b.to_string()
            }
        };
        Ok(Results {
            project: self
                .root
                .file_name()
                .map_or("project".into(), |n| n.to_string_lossy().into_owned()),
            scope: match (request.all, self.base.trim()) {
                (true, _) => "whole files".into(),
                (false, "HEAD") => "changes since the last commit".into(),
                (false, b) => format!("changes since {}", short(b)),
            },
            base: self.base.trim().into(),
            seconds: self.started.elapsed().as_secs_f64(),
            tests: outcomes.iter().map(|o| o.ran).sum(),
            separate_runs: outcomes.iter().map(|o| o.separate_runs).sum(),
            notes,
            findings: self
                .mutants
                .into_iter()
                .map(|m| Finding::new(m, &outcomes))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_tests_from_code() {
        for test in [
            "tests/a.py",
            "src/a.test.ts",
            "src/__tests__/a.js",
            "conftest.py",
            "vite.config.ts",
        ] {
            assert!(is_test_file(test), "{test}");
        }
        for code in ["src/a.ts", "src/testing.ts", "contest/a.py", "attest.py"] {
            assert!(!is_test_file(code), "{code}");
        }
    }
}
