//! Runs the real program on small projects. They need `uv` for Python and `npm` for JavaScript.

use std::path::{Path, PathBuf};
use std::process::Command;

fn sh(dir: &Path, program: &str, args: &[&str]) {
    let program = if cfg!(windows) && program == "npm" {
        "npm.cmd"
    } else {
        program
    };
    let out = Command::new(program).args(args).current_dir(dir).output();
    let out = out.unwrap_or_else(|e| panic!("{program}: {e}"));
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(f.file_name());
        if f.path().is_dir() {
            copy(&f.path(), &target);
        } else {
            std::fs::copy(f.path(), target).unwrap();
        }
    }
}

/// A fresh git project made from one of the samples
fn project(sample: &str) -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("p");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/samples")
            .join(sample),
        &dir,
    );
    std::fs::write(dir.join(".gitignore"), "node_modules\n.venv\n__pycache__\n").unwrap();
    sh(&dir, "git", &["init", "-q"]);
    sh(&dir, "git", &["add", "-A"]);
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
    sh(
        &dir,
        "git",
        &[&who[..], &["commit", "-qm", "start"]].concat(),
    );
    (temp, dir)
}

fn start(dir: &Path, args: &[&str]) -> std::process::Output {
    start_with(dir, args, &[])
}

fn start_with(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mutebug"));
    c.envs(env.iter().copied());
    c.args(args)
        .current_dir(dir)
        .env_remove("VIRTUAL_ENV")
        .output()
        .unwrap()
}

/// What MuteBug says when it can't go on
fn complaint(dir: &Path, args: &[&str]) -> String {
    let out = start(dir, args);
    assert_eq!(out.status.code(), Some(2));
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn mutebug(dir: &Path, args: &[&str]) -> serde_json::Value {
    let out = start(dir, &[args, &["--json"]].concat());
    assert_ne!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// "line before -> after = result" for every break
fn lines(report: &serde_json::Value) -> Vec<String> {
    let text = |f: &serde_json::Value, k: &str| f[k].as_str().unwrap().to_string();
    let all = report["findings"].as_array().unwrap().iter();
    all.map(|f| {
        let (b, a, r) = (text(f, "before"), text(f, "after"), text(f, "result"));
        format!("{} {b} -> {a} = {r}", f["line"])
    })
    .collect()
}

fn install_js(dir: &Path) {
    let quiet = [
        "--no-audit",
        "--no-fund",
        "--ignore-scripts",
        "--legacy-peer-deps",
    ];
    sh(dir, "npm", &[&["install"], &quiet[..]].concat());
}

fn install_python(dir: &Path, packages: &[&str]) {
    sh(dir, "uv", &["venv", "-q"]);
    sh(
        dir,
        "uv",
        &[&["pip", "install", "-q", "pytest"], packages].concat(),
    );
}

fn same_as_separate_runs(dir: &Path, path: &str) -> Vec<String> {
    let fast = lines(&mutebug(dir, &["--all", path]));
    // These samples share nothing, so two runs at once are safe, also for Python
    let slow = mutebug(dir, &["--all", path, "--separate", "--at-once", "2"]);
    assert!(
        !slow["notes"].to_string().contains("by mistake"),
        "{}",
        slow["notes"]
    );
    let slow = lines(&slow);
    assert_eq!(fast, slow);
    // With no time for repeats in the first run, everything is shared out over several
    let shared = start_with(dir, &["--all", path, "--json"], &[("MUTEBUG_BUDGET", "1")]);
    let shared = serde_json::from_slice(&shared.stdout).unwrap();
    assert_eq!(lines(&shared), slow, "shared out");
    fast
}

#[test]
fn python() {
    let (_temp, dir) = project("python");
    install_python(&dir, &[]);
    let found = same_as_separate_runs(&dir, "src");
    let has = |s: &str| assert!(found.iter().any(|f| f == s), "{s} not in {found:#?}");
    has("7 > -> >= = missed"); // no test buys exactly 10
    has("7 and -> or = missed");
    has("9 * -> / = caught");
    has("14 count > 5 -> False = caught"); // remembered by lru_cache
    has("19 items -> False = caught"); // empties its own input
    has("26 >= -> > = missed"); // inside a class
    has("30 + -> - = not run");
    has("40 hour > 8 -> False = caught"); // makes a test wait
    let report = mutebug(&dir, &["--all", "src"]);
    let notes = report["notes"].to_string();
    assert!(notes.contains("test_already_broken"), "{notes}");
}

#[test]
fn javascript() {
    let (_temp, dir) = project("js");
    sh(
        &dir,
        "npm",
        &[
            "install",
            "--no-audit",
            "--no-fund",
            "--ignore-scripts",
            "--legacy-peer-deps",
        ],
    );
    let found = same_as_separate_runs(&dir, "src");
    let has = |s: &str| assert!(found.iter().any(|f| f == s), "{s} not in {found:#?}");
    has("4 > -> >= = missed");
    has("4 && -> || = missed");
    has("5 * -> / = caught");
    has("11 < -> <= = caught");
    has("19 + -> - = not run");
    has("28 hour > 8 -> false = caught"); // makes a test wait for ever
}

#[test]
fn only_changed_lines_and_no_edits() {
    let (_temp, dir) = project("python");
    install_python(&dir, &[]);
    let file = dir.join("src/shop/__init__.py");
    let code = std::fs::read_to_string(&file)
        .unwrap()
        .replace("count * 3", "3 * count");
    std::fs::write(&file, &code).unwrap();
    let found = lines(&mutebug(&dir, &[]));
    assert!(
        !found.is_empty() && found.iter().all(|f| f.starts_with("9 ")),
        "{found:#?}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), code);
}

/// Coverage and parallel tests, as many projects turn on for every run
#[test]
fn python_with_other_plugins() {
    let (_temp, dir) = project("python");
    let config = dir.join("pyproject.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text += "addopts = [\"-n\", \"2\", \"--cov=shop\", \"--cov-fail-under=99\", \"-x\"]\n";
    std::fs::write(&config, text).unwrap();
    install_python(&dir, &["pytest-xdist", "pytest-cov"]);
    let found = same_as_separate_runs(&dir, "src");
    assert!(
        found.contains(&"9 * -> / = caught".to_string()),
        "{found:#?}"
    );
}

/// Async tests, shared state, unittest classes, random order and more
#[test]
fn python_test_styles() {
    let (_temp, dir) = project("styles-py");
    let plugins = [
        "pytest-asyncio",
        "pytest-randomly",
        "pytest-timeout",
        "pytest-rerunfailures",
    ];
    install_python(&dir, &plugins);
    let found = same_as_separate_runs(&dir, "src");
    assert!(found.iter().any(|f| f.ends_with("= caught")), "{found:#?}");
}

/// Mocks, fake timers, snapshots, a browser-like setup and tests that run at the same time
#[test]
fn javascript_test_styles() {
    let (_temp, dir) = project("styles-js");
    install_js(&dir);
    let found = same_as_separate_runs(&dir, "src");
    assert!(found.iter().any(|f| f.ends_with("= caught")), "{found:#?}");
    let out = Command::new("git")
        .args(["status", "--short"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let changed = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(changed.replace("?? package-lock.json", "").trim(), "");
}

#[test]
fn jest() {
    let (_temp, dir) = project("jest");
    install_js(&dir);
    let found = same_as_separate_runs(&dir, "src");
    let has = |s: &str| {
        assert!(
            found.iter().any(|f| f.ends_with(s)),
            "{s} not in {found:#?}"
        )
    };
    has(" > -> >= = missed");
    has(" * -> / = caught");
    has(" + -> - = not run");
    has(" hour > 8 -> false = caught"); // makes a test wait for ever
}

/// The same styles with Jest and TypeScript, plus tests that are retried when they fail
#[test]
fn jest_test_styles() {
    let (_temp, dir) = project("styles-jest");
    install_js(&dir);
    let found = same_as_separate_runs(&dir, "src");
    assert!(found.iter().any(|f| f.ends_with("= caught")), "{found:#?}");
    let notes = mutebug(&dir, &["--all", "src"])["notes"].to_string();
    assert_eq!(notes, "[]", "no test fails here with nothing broken");
}

/// Two packages in one repository, tested together by Vitest projects
#[test]
fn javascript_packages() {
    let (_temp, dir) = project("js");
    for name in ["a", "b"] {
        let package = dir.join("packages").join(name);
        copy(&dir.join("src"), &package.join("src"));
        copy(&dir.join("test"), &package.join("test"));
        let text = format!("{{ \"name\": \"{name}\", \"type\": \"module\" }}");
        std::fs::write(package.join("package.json"), text).unwrap();
    }
    std::fs::remove_dir_all(dir.join("src")).unwrap();
    std::fs::remove_dir_all(dir.join("test")).unwrap();
    let config = "export default { test: { projects: ['packages/*'] } }\n";
    std::fs::write(dir.join("vitest.config.js"), config).unwrap();
    install_js(&dir);
    let found = same_as_separate_runs(&dir, "packages/a/src");
    assert!(
        found.contains(&"5 * -> / = caught".to_string()),
        "{found:#?}"
    );
}

/// The report and the terminal output, on code with a tricky name in it
#[test]
fn shows_results() {
    let (_temp, dir) = project("python");
    install_python(&dir, &[]);
    let file = dir.join("src/shop/__init__.py");
    let code = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, code.replace("\"many\"", "\"</script><b>\"")).unwrap();
    let page = dir.join("report.html");
    let out = start(
        &dir,
        &[
            "--all",
            "src",
            "--html",
            "report.html",
            "--markdown",
            "note.md",
        ],
    );
    assert_eq!(out.status.code(), Some(1), "some breaks go unnoticed");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("went unnoticed") && text.contains("To catch it:"),
        "{text}"
    );
    assert!(
        !text.contains('\u{1b}'),
        "no colour codes outside a terminal"
    );
    let note = std::fs::read_to_string(dir.join("note.md")).unwrap();
    assert!(
        note.starts_with("### MuteBug: ") && note.contains(" more line"),
        "{note}"
    );
    assert!(
        !note.replace("`", "\u{1}").contains("\n</script>"),
        "{note}"
    );
    let page = std::fs::read_to_string(page).unwrap();
    assert!(page.contains("went unnoticed") && !page.contains("/*DATA*/"));
    assert!(
        !page.contains("</script><b>"),
        "code must not end up as part of the page"
    );
    assert!(
        !page.contains("http://") && !page.contains("https://"),
        "works without a network"
    );
}

/// An AI agent asks for gaps, improves a test and asks again
#[test]
fn works_for_agents() {
    use std::io::{BufRead, BufReader, Write};
    let (_temp, dir) = project("python");
    install_python(&dir, &[]);
    let mut c = Command::new(env!("CARGO_BIN_EXE_mutebug"));
    c.arg("mcp").current_dir(&dir).env_remove("VIRTUAL_ENV");
    c.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut child = c.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = |id: u32, method: &str, params: serde_json::Value| -> serde_json::Value {
        let m = serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(input, "{m}").unwrap();
        loop {
            let line = output.next().expect("an answer").unwrap();
            let answer: serde_json::Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == id {
                return answer;
            }
        }
    };
    let hello = ask(
        1,
        "initialize",
        serde_json::json!({"protocolVersion": "2025-06-18"}),
    );
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        ask(2, "tools/list", serde_json::json!({}))["result"]["tools"][0]["name"],
        "find_test_gaps"
    );
    let mut gaps = |id: u32, paths: &str| {
        let arguments = serde_json::json!({"paths": [paths], "whole_files": true});
        let params = serde_json::json!({"name": "find_test_gaps", "arguments": arguments});
        let answer = ask(id, "tools/call", params);
        let text = answer["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        (answer["result"]["isError"] == true, text)
    };
    let (failed, first) = gaps(3, "src");
    assert!(
        !failed && first.contains("Missing case") && !first.contains("Closed"),
        "{first}"
    );
    let tests = dir.join("tests/test_shop.py");
    let more = "\n\ndef test_edge():\n    assert Basket().big(100)\n";
    std::fs::write(&tests, std::fs::read_to_string(&tests).unwrap() + more).unwrap();
    let (_, second) = gaps(4, "src");
    assert!(
        second.contains("Closed since the last call: 1 gap"),
        "{second}"
    );
    let (failed, text) = gaps(5, "nothing.py");
    assert!(failed && text.contains("can't find nothing.py"), "{text}");
    drop(input);
    assert!(
        child.wait().unwrap().success(),
        "ends when the agent goes away"
    );
}

#[test]
fn says_what_is_wrong() {
    let empty = tempfile::tempdir().unwrap();
    assert!(complaint(empty.path(), &[]).contains("isn't in a git repository"));

    let (_temp, js) = project("js");
    assert!(complaint(&js, &["--all", "src"]).contains("Vitest isn't installed"));

    let (_temp, python) = project("python");
    sh(&python, "uv", &["venv", "-q"]);
    assert!(complaint(&python, &["--all", "src"]).contains("pytest isn't installed"));
    sh(&python, "uv", &["pip", "install", "-q", "pytest"]);
    std::fs::write(python.join("tests/test_shop.py"), "import nothing_here\n").unwrap();
    assert!(complaint(&python, &["--all", "src"]).contains("No module named 'nothing_here'"));
}

/// Test runners start processes of their own. None may outlive MuteBug, however it ends
#[test]
fn leaves_no_processes_behind() {
    let (_temp, dir) = project("js");
    install_js(&dir);
    // Blocked, as busy code would be, so it can't notice by itself that everyone else is gone
    let test = "import { appendFileSync } from 'node:fs'
import { test } from 'vitest'
import { price } from '../src/shop'
test('waits', () => {
  price(1, false)
  appendFileSync('started.txt', `${process.pid}\\n`)
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 30_000)
}, 90_000)
";
    std::fs::write(dir.join("test/waits.test.ts"), test).unwrap();
    let mut mutebug = Command::new(env!("CARGO_BIN_EXE_mutebug"))
        .args(["--all", "src", "--json"])
        .current_dir(&dir)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let second = std::time::Duration::from_secs(1);
    let started = || std::fs::read_to_string(dir.join("started.txt")).unwrap_or_default();
    for _ in 0..60 {
        if !started().is_empty() {
            break;
        }
        std::thread::sleep(second);
    }
    // Can't be noticed or prevented by MuteBug
    mutebug.kill().unwrap();
    mutebug.wait().unwrap();
    std::thread::sleep(second * 2);
    let started = started();
    assert!(!started.is_empty(), "the test never started");
    for id in started.lines() {
        let alive = if cfg!(windows) {
            let filter = format!("PID eq {id}");
            let list = Command::new("tasklist")
                .args(["/NH", "/FI", &filter])
                .output();
            let list = list.unwrap().stdout;
            String::from_utf8_lossy(&list).contains(&format!(" {id} "))
        } else {
            let kill = Command::new("kill").args(["-0", id]).output();
            kill.unwrap().status.success()
        };
        assert!(!alive, "process {id} is still there");
    }
}
