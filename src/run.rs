//! Starts the project's own test runner and collects what its helpers wrote down.

use crate::mutate::Checks;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Runner {
    Vitest,
    Jest,
    Pytest,
}

impl Runner {
    pub fn name(self) -> &'static str {
        match self {
            Runner::Vitest => "Vitest",
            Runner::Jest => "Jest",
            Runner::Pytest => "pytest",
        }
    }
}

pub struct Project {
    pub runner: Runner,
    /// Where the tests are started
    pub dir: PathBuf,
    pub program: PathBuf,
    /// The `node_modules` folder that holds Vitest
    modules: PathBuf,
}

/// Test file -> the tests in it to run again, or `None` for all of them
type Doubt = BTreeMap<String, Option<BTreeSet<String>>>;

/// Adds the tests of `more` to `all`
fn join(all: &mut Doubt, more: &Doubt) {
    for (file, tests) in more {
        let known = all
            .entry(file.clone())
            .or_insert_with(|| Some(BTreeSet::new()));
        match (known, tests) {
            (Some(known), Some(tests)) => known.extend(tests.iter().cloned()),
            (known, _) => *known = None,
        }
    }
}

#[derive(Default, Debug)]
pub struct Outcome {
    /// Break id -> the test that noticed it
    pub killed: BTreeMap<usize, String>,
    /// Break id -> names of tests that ran it
    pub tests: HashMap<usize, BTreeSet<String>>,
    /// Break id -> those of the tests that may have got a different value from it
    pub felt: HashMap<usize, BTreeSet<String>>,
    /// The same, but only where that is certain
    pub differed: HashMap<usize, BTreeSet<String>>,
    /// Test files that ran each break
    pub files: HashMap<usize, BTreeSet<String>>,
    failing_in: Doubt,
    /// Breaks that need a run of their own to be sure, and the tests that left doubt
    alone: BTreeMap<usize, Doubt>,
    /// Breaks the first run had no time for, and the tests still to try
    later: BTreeMap<usize, Doubt>,
    /// How many processes the project's own settings allow
    workers: Option<usize>,
    /// Test -> its usual time in milliseconds
    took: HashMap<String, u64>,
    pub already_failing: Vec<String>,
    /// Tests that only fail because of something MuteBug does wrong
    pub our_fault: Vec<String>,
    pub errors: Vec<String>,
    pub ran: usize,
    pub separate_runs: usize,
}

#[derive(Deserialize)]
struct Line {
    test: Option<String>,
    failed: Option<String>,
    file: String,
    #[serde(default)]
    hits: Vec<usize>,
    #[serde(default)]
    felt: Vec<usize>,
    #[serde(default)]
    differed: Vec<usize>,
    #[serde(default)]
    unsure: Vec<usize>,
    #[serde(default)]
    later: Vec<usize>,
    /// Usual time in milliseconds
    #[serde(default)]
    took: u64,
    /// Touched outside tests, where it made a difference
    #[serde(default)]
    loose: Vec<usize>,
    /// Touched outside tests, all together
    #[serde(default)]
    outside: Vec<usize>,
}

#[derive(Deserialize, Default)]
struct Done {
    ran: usize,
    failed: usize,
    errors: Vec<String>,
    /// How many processes the project's own settings allow, as far as the helper can tell
    #[serde(default)]
    workers: Option<usize>,
}

/// Set when the user presses Ctrl-C, so everything can be stopped and cleaned up
pub static STOP: AtomicBool = AtomicBool::new(false);

/// Shows how far it is on one line that keeps changing, but only to a person watching
struct Progress(Option<Instant>);

impl Progress {
    fn show(&mut self, line: impl FnOnce() -> String) {
        if self
            .0
            .is_some_and(|t| t.elapsed() > Duration::from_millis(200))
        {
            eprint!("\r\x1b[2K{}", line());
            self.0 = Some(Instant::now());
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if self.0.is_some() {
            eprint!("\r\x1b[2K");
        }
    }
}

fn watched() -> bool {
    std::io::stderr().is_terminal() && std::env::var_os("CI").is_none()
}

/// How long one process may keep repeating tests before the rest is shared out
const BUDGET: Duration = Duration::from_secs(4);

/// The tests make this tiny, to see that sharing out gives the same answers
fn budget() -> u64 {
    let set = std::env::var("MUTEBUG_BUDGET").ok();
    set.and_then(|ms| ms.parse().ok())
        .unwrap_or(BUDGET.as_millis() as u64)
}

/// Tests below this (in ms) hardly ever fail just because the computer is busy
const QUICK: u64 = 300;

fn cores() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get())
}

const STUCK: Duration = Duration::from_secs(60);

/// The real, absolute path. Windows would add `\\?\` in front, which Node can't open.
pub fn real(p: &Path) -> std::io::Result<PathBuf> {
    let full = p.canonicalize()?;
    let text = full.to_string_lossy();
    Ok(match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => full,
    })
}

/// Paths as the helpers see them: real, absolute, with forward slashes on Windows
pub fn plain(p: &Path) -> String {
    let s = real(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .into_owned();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s
    }
}

impl Project {
    pub fn find(file: &Path, root: &Path, js: bool, python: Option<&Path>) -> Result<Project> {
        let mut dirs: Vec<&Path> = file.ancestors().skip(1).collect();
        let end = dirs
            .iter()
            .position(|d| *d == root)
            .unwrap_or(dirs.len() - 1);
        dirs.truncate(end + 1);
        if js {
            Self::find_js(file, &dirs)
        } else {
            Self::find_pytest(&dirs, python)
        }
    }

    fn find_js(file: &Path, dirs: &[&Path]) -> Result<Project> {
        let package = |d: &Path| fs::read_to_string(d.join("package.json")).unwrap_or_default();
        // The closest folder that sets up tests, as packages in one repository each may
        let sets_up = |d: &Path| {
            let files: Vec<String> = fs::read_dir(d)
                .into_iter()
                .flatten()
                .flatten()
                .map(|f| f.file_name().to_string_lossy().into_owned())
                .collect();
            let has = |starts: &[&str]| {
                files
                    .iter()
                    .any(|f| starts.iter().any(|s| f.starts_with(s)))
            };
            if has(&["vitest.config.", "vitest.workspace."]) || package(d).contains("vitest") {
                Some((Runner::Vitest, "vitest"))
            } else if has(&["jest.config."]) || package(d).contains("\"jest\"") {
                Some((Runner::Jest, "jest"))
            } else {
                None
            }
        };
        let found = dirs
            .iter()
            .find_map(|d| sets_up(d).map(|(runner, name)| (runner, name, *d)));
        let Some((runner, name, dir)) = found else {
            let all: String = dirs.iter().map(|d| package(d)).collect();
            let what = [
                "react-scripts test",
                "mocha",
                "ava",
                "node --test",
                "bun test",
            ];
            match what.iter().find(|w| all.contains(**w)) {
                Some(w) => {
                    bail!("this project tests with `{w}`. MuteBug supports Vitest and Jest so far")
                }
                None => bail!("found no Vitest or Jest setup for {}", file.display()),
            }
        };
        let modules = dir
            .ancestors()
            .map(|d| d.join("node_modules"))
            .find(|m| m.join(name).join("package.json").is_file())
            .with_context(|| {
                format!(
                    "{} isn't installed in {}. Install your packages first, for example with `npm install`",
                    runner.name(),
                    dir.display()
                )
            })?;
        let oldest = if runner == Runner::Jest { 27 } else { 2 };
        let text = fs::read_to_string(modules.join(name).join("package.json"))?;
        let version = serde_json::from_str::<serde_json::Value>(&text)?["version"].clone();
        let version = version.as_str().unwrap_or_default();
        let major = version
            .split('.')
            .next()
            .and_then(|v| v.parse::<u32>().ok());
        if major.is_some_and(|m| m < oldest) {
            bail!(
                "this project uses {} {version}, and MuteBug needs version {oldest} or newer",
                runner.name()
            );
        }
        Ok(Project {
            runner,
            dir: dir.to_path_buf(),
            program: "node".into(),
            modules,
        })
    }

    fn find_pytest(dirs: &[&Path], python: Option<&Path>) -> Result<Project> {
        let marks = [
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "pytest.ini",
            "tox.ini",
        ];
        let has_mark = |d: &&&Path| marks.iter().any(|m| d.join(m).is_file());
        let dir = dirs
            .iter()
            .find(has_mark)
            .or(dirs.last())
            .context("no project folder")?;
        let program = python
            .map(Path::to_path_buf)
            .unwrap_or_else(|| find_python(dir));
        let check = Command::new(&program)
            .args(["-c", "import pytest"])
            .output();
        let check = check.with_context(|| format!("could not start {}", program.display()))?;
        if !check.status.success() {
            bail!(
                "pytest isn't installed in {}. Install it there, or choose another Python with --python",
                program.display()
            );
        }
        let dir = dir.to_path_buf();
        Ok(Project {
            runner: Runner::Pytest,
            dir,
            program,
            modules: PathBuf::new(),
        })
    }

    /// Checks every break. Most are tried inside one test run; the rest get a run of their own.
    pub fn check(
        &self,
        broken: &BTreeMap<String, String>,
        checks: &Checks,
        ids: &[usize],
        separate: bool,
        at_once: Option<usize>,
    ) -> Result<Outcome> {
        let mut work = tempfile::Builder::new().prefix("mutebug-").tempdir()?;
        if std::env::var_os("MUTEBUG_KEEP").is_some() {
            work.disable_cleanup(true);
            eprintln!("Working folder: {}", work.path().display());
        }
        let helper = self.install(work.path())?;
        let mut files = BTreeMap::new();
        for (i, (path, code)) in broken.iter().enumerate() {
            let copy = work.path().join(format!("{i}.txt"));
            fs::write(&copy, code)?;
            files.insert(path.clone(), plain(&copy));
        }
        let out = work.path().join("all");
        fs::create_dir_all(out.join("killed"))?;
        let mut stuck: Vec<usize> = vec![];
        let count = ids.iter().max().copied().unwrap_or(0);
        // Python tests often share a database, so two runs at once could disturb each other
        let at_once = at_once.or((self.runner == Runner::Pytest).then_some(1));
        // Sharing out only helps if several runs may go on at once
        let budget = if at_once == Some(1) {
            None
        } else {
            Some(budget())
        };
        let mut related = self.runner != Runner::Pytest;
        let started = Instant::now();
        let mut o = loop {
            let job = serde_json::json!({
                "files": files, "dir": plain(&self.dir), "out": plain(&out), "active": 0, "count": count,
                "limit": 0, "leave_out": [], "checks": checks, "skip": stuck,
                "tests": Vec::<String>::new(), "related": related, "budget": budget, "total": ids.len(),
                "workers": (cores() / 2).max(1),
            });
            clear_logs(&out);
            match self.start(work.path(), "all", &helper, &job, STUCK)? {
                End::Finished => {
                    let o = read(&out)?;
                    // Tests can reach code in ways imports don't show, so try all of them before
                    // saying that no test runs a line
                    if related && ids.iter().any(|id| !o.files.contains_key(id)) {
                        related = false;
                        continue;
                    }
                    break o;
                }
                End::Stuck if stuck.len() < 10 => {
                    let now = current(&out);
                    if now.is_empty() || now.iter().all(|i| stuck.contains(i)) {
                        bail!("your tests stopped responding, even with nothing broken");
                    }
                    for id in now {
                        fs::write(out.join("killed").join(id.to_string()), "the tests froze")?;
                        stuck.push(id);
                    }
                }
                End::Stuck => bail!("too many breaks froze your tests"),
            }
        };
        let took = started.elapsed();
        // Did these tests really fail before MuteBug came along?
        if !o.already_failing.is_empty() {
            let plain_out = work.path().join("plain");
            fs::create_dir_all(plain_out.join("killed"))?;
            let failing: BTreeMap<String, Option<BTreeSet<String>>> = o.failing_in.clone();
            let job = serde_json::json!({
                "files": {}, "dir": plain(&self.dir), "out": plain(&plain_out), "active": 0,
                "count": 0, "limit": 0, "leave_out": [], "skip": [], "related": false,
                "tests": failing.keys().collect::<Vec<_>>(), "only": failing,
            });
            if self.start(work.path(), "plain", &helper, &job, STUCK)? == End::Finished {
                let really = read(&plain_out)?.already_failing;
                o.our_fault = o.already_failing.clone();
                o.our_fault.retain(|t| !really.contains(t));
                o.already_failing.retain(|t| really.contains(t));
            }
        }
        if separate {
            o.killed.clear();
            let all = |f: &BTreeSet<String>| f.iter().map(|f| (f.clone(), None)).collect();
            o.alone = o.files.iter().map(|(id, f)| (*id, all(f))).collect();
        }

        // Each run starts processes of its own, and every one of them takes memory
        let at_once = at_once.unwrap_or(match o.workers {
            Some(1) => 1,
            _ => (cores() / 4).clamp(1, 2),
        });
        if !separate {
            self.share_out(work.path(), &helper, &files, checks, count, at_once, &mut o)?;
        }

        // Breaks in code that runs while files load can't be switched on halfway
        let alone: Vec<usize> = o
            .alone
            .keys()
            .copied()
            .filter(|i| !o.killed.contains_key(i))
            .collect();
        o.separate_runs = alone.len();
        let progress = Mutex::new(Progress(watched().then(Instant::now)));
        let next = AtomicUsize::new(0);
        let found = Mutex::new(vec![]);
        let limit = took.max(Duration::from_secs(5)) * 3;
        std::thread::scope(|s| {
            for _ in 0..at_once.min(alone.len()) {
                s.spawn(|| {
                    while let Some(&id) = alone.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let r = self.one(work.path(), &helper, &files, id, &o, limit);
                        let done = {
                            let mut found = found.lock().unwrap();
                            found.push((id, r));
                            found.len()
                        };
                        let all = alone.len();
                        progress.lock().unwrap().show(|| {
                            format!("  Checking the last breaks one by one: {done} of {all}")
                        });
                    }
                });
            }
        });
        drop(progress);
        for (id, r) in found.into_inner().unwrap() {
            if let Some(by) = r? {
                o.killed.insert(id, by);
            }
        }
        Ok(o)
    }

    /// Tries the breaks the first run had no time for, in several runs side by side
    #[allow(clippy::too_many_arguments)]
    fn share_out(
        &self,
        work: &Path,
        helper: &Path,
        files: &BTreeMap<String, String>,
        checks: &Checks,
        count: usize,
        at_once: usize,
        o: &mut Outcome,
    ) -> Result<()> {
        let later = std::mem::take(&mut o.later);
        let left: Vec<usize> = later
            .keys()
            .copied()
            .filter(|i| !o.killed.contains_key(i))
            .collect();
        // A run has to be worth starting
        let runs = at_once.min(left.len().div_ceil(4));
        let leave_out = [&o.already_failing[..], &o.our_fault[..]].concat();
        let done: Vec<Result<Outcome>> = std::thread::scope(|s| {
            let start = |run: usize| {
                let mine: BTreeSet<usize> = left.iter().copied().skip(run).step_by(runs).collect();
                let mut only = Doubt::new();
                mine.iter().for_each(|i| join(&mut only, &later[i]));
                let out = work.join(format!("part-{run}"));
                let (leave_out, later) = (&leave_out, &later);
                s.spawn(move || -> Result<Outcome> {
                    fs::create_dir_all(out.join("killed"))?;
                    let skip: Vec<usize> = (1..=count).filter(|i| !mine.contains(i)).collect();
                    let job = serde_json::json!({
                        "files": files, "dir": plain(&self.dir), "out": plain(&out), "active": 0,
                        "count": count, "limit": 0, "leave_out": leave_out, "checks": checks,
                        "skip": skip, "tests": only.keys().collect::<Vec<_>>(), "only": only,
                        "related": false, "workers": (cores() / 4).max(1),
                    });
                    let name = format!("part-{run}");
                    if self.start(work, &name, helper, &job, STUCK)? == End::Finished {
                        return read(&out);
                    }
                    // Frozen: that says enough about the current one, and the rest go alone
                    let mut o = Outcome::default();
                    let now = current(&out);
                    for id in mine {
                        if now.contains(&id) {
                            o.killed.insert(id, "the tests froze".into());
                        } else {
                            o.alone.insert(id, later[&id].clone());
                        }
                    }
                    Ok(o)
                })
            };
            let started: Vec<_> = (0..runs).map(start).collect();
            started
                .into_iter()
                .map(|t| {
                    t.join()
                        .unwrap_or_else(|_| bail!("a test run stopped unexpectedly"))
                })
                .collect()
        });
        for part in done {
            let part = part?;
            o.killed.extend(part.killed);
            for (id, doubt) in part.alone.into_iter().filter(|(id, _)| left.contains(id)) {
                join(o.alone.entry(id).or_default(), &doubt);
            }
        }
        Ok(())
    }

    fn one(
        &self,
        work: &Path,
        helper: &Path,
        files: &BTreeMap<String, String>,
        id: usize,
        o: &Outcome,
        limit: Duration,
    ) -> Result<Option<String>> {
        let leave_out = [&o.already_failing[..], &o.our_fault[..]].concat();
        let mut only = o.alone.get(&id).cloned().unwrap_or_default();
        let mut by = None;
        for attempt in ["", "-again"] {
            let name = format!("one-{id}{attempt}");
            let out = work.join(&name);
            fs::create_dir_all(&out)?;
            let job = serde_json::json!({
                "files": files, "dir": plain(&self.dir), "out": plain(&out), "active": id, "count": id,
                "limit": limit.as_millis() as u64, "skip": [],
                "tests": only.keys().collect::<Vec<_>>(), "only": only,
                "took": o.took, "workers": (cores() / 4).max(1),
                // Tests that fail anyway would make every break look caught
                "leave_out": leave_out,
            });
            if self.start(work, &name, helper, &job, limit * 2)? == End::Stuck {
                return Ok(Some("the tests froze".into()));
            }
            let d = done(&out)?;
            // These tests ran before, so if none run now, the break stopped them loading
            if d.failed == 0 && d.ran > 0 && d.errors.is_empty() {
                return Ok(None);
            }
            let r = read(&out)?;
            let noted = r.already_failing.into_iter().next();
            let quick = noted.as_ref().and_then(|t| o.took.get(t));
            let sure = quick.is_some_and(|ms| *ms < QUICK);
            by = Some(noted.unwrap_or_else(|| "a run of its own".into()));
            if sure {
                break;
            }
            // Slow tests can also fail because the computer is busy, so they have to fail twice
            if !r.failing_in.is_empty() {
                only = r.failing_in;
            }
        }
        Ok(by)
    }

    fn install(&self, work: &Path) -> Result<PathBuf> {
        match self.runner {
            Runner::Vitest | Runner::Jest => {
                // Kept beside other tool caches so that it finds the project's own packages
                let dir = self.modules.join(".mutebug");
                fs::create_dir_all(&dir)?;
                write_if_new(&dir.join("core.cjs"), include_str!("../helpers/core.cjs"))?;
                write_if_new(&dir.join("stop.cjs"), include_str!("../helpers/stop.cjs"))?;
                let (runner, start) = if self.runner == Runner::Jest {
                    let runner = include_str!("../helpers/jest-runner.cjs");
                    let start = include_str!("../helpers/run-jest.cjs");
                    (("jest-runner.cjs", runner), ("run-jest.cjs", start))
                } else {
                    let runner = include_str!("../helpers/runner.mjs");
                    let start = include_str!("../helpers/run.mjs");
                    (("runner.mjs", runner), ("run.mjs", start))
                };
                write_if_new(&dir.join(runner.0), runner.1)?;
                write_if_new(&dir.join(start.0), start.1)?;
                Ok(dir.join(start.0))
            }
            Runner::Pytest => {
                let dir = work.join("helper");
                fs::create_dir_all(&dir)?;
                let code = include_str!("../helpers/mutebug_pytest.py");
                fs::write(dir.join("mutebug_pytest.py"), code)?;
                Ok(dir)
            }
        }
    }

    fn start(
        &self,
        work: &Path,
        name: &str,
        helper: &Path,
        job: &serde_json::Value,
        patience: Duration,
    ) -> Result<End> {
        let job_file = work.join(format!("{name}.json"));
        fs::write(&job_file, job.to_string())?;
        let out = PathBuf::from(job["out"].as_str().unwrap_or_default());
        let said = work.join(format!("{name}.log"));
        let mut c = Command::new(&self.program);
        c.current_dir(&self.dir)
            .env("MUTEBUG_JOB", &job_file)
            .env("CI", "1");
        match self.runner {
            Runner::Vitest | Runner::Jest => {
                c.arg(helper).env("NODE_ENV", "test");
            }
            Runner::Pytest => {
                let mut path = vec![helper.to_path_buf()];
                if let Some(old) = std::env::var_os("PYTHONPATH") {
                    path.extend(std::env::split_paths(&old));
                }
                c.env("PYTHONPATH", std::env::join_paths(path)?);
                // Python shuffles sets on every start. Always the same way, or answers vary by luck
                if std::env::var_os("PYTHONHASHSEED").is_none() {
                    c.env("PYTHONHASHSEED", "0");
                }
                c.args([
                    "-m",
                    "pytest",
                    "-q",
                    "-p",
                    "mutebug_pytest",
                    "-p",
                    "no:cacheprovider",
                ]);
                if job["active"] != 0 {
                    c.arg("-x");
                }
                c.args(
                    job["tests"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|t| t.as_str()),
                );
            }
        }
        let log = fs::File::create(&said)?;
        c.stdin(Stdio::piped()).stdout(log.try_clone()?).stderr(log);
        // Test runners start processes of their own. In a group they can all be stopped together
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let mut child = c
            .spawn()
            .with_context(|| format!("could not start {}", self.program.display()))?;
        let total = if job["active"] == 0 {
            job["total"].as_u64().unwrap_or(0) as usize
        } else {
            0
        };
        let end = wait(&mut child, &out, patience, total);
        stop_all(&mut child);
        let end = end?;
        if end == End::Finished && !out.join("done.json").is_file() {
            let text = fs::read_to_string(&said).unwrap_or_default();
            let tail: Vec<_> = text.lines().rev().take(15).collect();
            let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            bail!("your tests could not be started:\n{tail}");
        }
        Ok(end)
    }
}

#[derive(PartialEq, Eq)]
enum End {
    Finished,
    Stuck,
}

/// Stops the tests and every process they started, also those that outlived a finished run
fn stop_all(child: &mut Child) {
    let id = child.id();
    let mut c = if cfg!(windows) {
        // Can only find the others through the first one, so that must still be there
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &id.to_string()]);
        c
    } else {
        let mut c = Command::new("kill");
        c.args(["-KILL", "--", &format!("-{id}")]);
        c
    };
    let _ = c.stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Waits for the tests, and gives up when nothing has happened for too long.
fn wait(child: &mut Child, out: &Path, patience: Duration, total: usize) -> Result<End> {
    let mut progress = Progress((total > 0 && watched()).then(Instant::now));
    let killed = out.join("killed");
    let started = SystemTime::now();
    let mut last_look = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            return Ok(End::Finished);
        }
        if STOP.load(Ordering::Relaxed) {
            bail!("stopped");
        }
        progress.show(|| {
            let noticed = fs::read_dir(&killed).map_or(0, |d| d.count());
            format!("  {noticed} of {total} breaks noticed so far")
        });
        if last_look.elapsed() > Duration::from_secs(1) {
            last_look = Instant::now();
            let latest = fs::read_dir(out)?
                .flatten()
                .filter_map(|f| f.metadata().ok()?.modified().ok())
                .max()
                .unwrap_or(started)
                .max(started);
            if latest.elapsed().unwrap_or_default() > patience {
                return Ok(End::Stuck);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Removes working folders that a forced stop left behind more than a day ago
pub fn clean_up_old() {
    for f in fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        let ours = f.file_name().to_string_lossy().starts_with("mutebug-");
        let age = f
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok()?.elapsed().ok());
        if ours && age.is_some_and(|a| a > Duration::from_secs(24 * 3600)) {
            let _ = fs::remove_dir_all(f.path());
        }
    }
}

fn write_if_new(path: &Path, text: &str) -> Result<()> {
    if fs::read_to_string(path).ok().as_deref() != Some(text) {
        fs::write(path, text)?;
    }
    Ok(())
}

fn clear_logs(out: &Path) {
    for f in fs::read_dir(out).into_iter().flatten().flatten() {
        if f.path().is_file() {
            let _ = fs::remove_file(f.path());
        }
    }
}

/// Breaks being tried when the tests froze
fn current(out: &Path) -> Vec<usize> {
    fs::read_dir(out)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with("now-"))
        .filter_map(|f| fs::read_to_string(f.path()).ok()?.trim().parse().ok())
        .collect()
}

fn done(out: &Path) -> Result<Done> {
    Ok(serde_json::from_str(&fs::read_to_string(
        out.join("done.json"),
    )?)?)
}

fn read(out: &Path) -> Result<Outcome> {
    let d = done(out)?;
    let mut o = Outcome {
        ran: d.ran,
        errors: d.errors,
        workers: d.workers,
        ..Default::default()
    };
    for f in fs::read_dir(out)?.flatten() {
        if !f.file_name().to_string_lossy().starts_with("log-") {
            continue;
        }
        for l in fs::read_to_string(f.path())?.lines() {
            let l: Line = serde_json::from_str(l)?;
            if let Some(name) = l.failed {
                let tests = o
                    .failing_in
                    .entry(l.file)
                    .or_insert_with(|| Some(BTreeSet::new()));
                if let Some(tests) = tests {
                    tests.insert(name.clone());
                }
                o.already_failing.push(name);
                continue;
            }
            for &id in l.hits.iter().chain(&l.loose).chain(&l.outside) {
                o.files.entry(id).or_default().insert(l.file.clone());
            }
            let name = l.test;
            for id in l.differed {
                o.differed.entry(id).or_default().extend(name.clone());
            }
            for id in l.felt {
                o.felt.entry(id).or_default().extend(name.clone());
            }
            if let Some(name) = &name {
                o.took.insert(name.clone(), l.took);
                for id in l.hits {
                    o.tests.entry(id).or_default().insert(name.clone());
                }
            }
            for id in l.loose {
                o.alone.entry(id).or_default().insert(l.file.clone(), None);
            }
            for (ids, list) in [(l.unsure, &mut o.alone), (l.later, &mut o.later)] {
                for id in ids {
                    let tests = list.entry(id).or_default().entry(l.file.clone());
                    if let Some(tests) = tests.or_insert_with(|| Some(BTreeSet::new())) {
                        tests.extend(name.clone());
                    }
                }
            }
        }
    }
    for f in fs::read_dir(out.join("killed"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(id) = f.file_name().to_string_lossy().parse() {
            o.killed.insert(id, fs::read_to_string(f.path())?);
        }
    }
    Ok(o)
}

fn find_python(dir: &Path) -> PathBuf {
    let inside = if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    };
    let conda = if cfg!(windows) {
        "python.exe"
    } else {
        "bin/python"
    };
    let set = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let near = dir
        .ancestors()
        .flat_map(|d| [d.join(".venv"), d.join("venv")]);
    let tools: [(&str, &str, &[&str]); 2] = [
        ("poetry.lock", "poetry", &["env", "info", "--path"]),
        ("Pipfile", "pipenv", &["--venv"]),
    ];
    // Poetry and Pipenv can keep their environments somewhere else
    let elsewhere = tools
        .into_iter()
        .filter(|t| dir.join(t.0).is_file())
        .filter_map(|t| {
            let out = Command::new(t.1).args(t.2).current_dir(dir).output().ok()?;
            Some(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
        });
    set("VIRTUAL_ENV")
        .into_iter()
        .chain(near)
        .chain(elsewhere)
        .map(|v| v.join(inside))
        .chain(set("CONDA_PREFIX").map(|c| c.join(conda)))
        .find(|p| p.is_file())
        .or_else(|| past_our_own(&std::env::current_exe().ok()?, &std::env::var_os("PATH")?))
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "python".into()
            } else {
                "python3".into()
            }
        })
}

/// `uvx` and `pipx` give MuteBug an environment of its own, which has a Python but no pytest, and
/// `uvx` puts it first on the PATH. The user's Python is then the next one.
fn past_our_own(program: &Path, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let (python, pytest) = if cfg!(windows) {
        ("python.exe", "pytest.exe")
    } else {
        ("python3", "pytest")
    };
    let ours = real(program.parent()?).ok()?;
    if !ours.join(python).is_file() || ours.join(pytest).is_file() {
        return None;
    }
    std::env::split_paths(path)
        .filter(|d| real(d).is_ok_and(|d| d != ours))
        .map(|d| d.join(python))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_python_of_the_user() {
        let temp = tempfile::tempdir().unwrap();
        let (python, pytest) = if cfg!(windows) {
            ("python.exe", "pytest.exe")
        } else {
            ("python3", "pytest")
        };
        let [ours, theirs] = ["ours", "theirs"].map(|d| temp.path().join(d));
        for d in [&ours, &theirs] {
            fs::create_dir(d).unwrap();
            fs::write(d.join(python), "").unwrap();
        }
        let path = std::env::join_paths([&ours, &theirs]).unwrap();
        let program = ours.join("mutebug");
        assert_eq!(past_our_own(&program, &path), Some(theirs.join(python)));
        // Installed next to pytest, that Python is the right one
        fs::write(ours.join(pytest), "").unwrap();
        assert_eq!(past_our_own(&program, &path), None);
    }
}
