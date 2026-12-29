//! Lets AI agents use MuteBug, through the Model Context Protocol: one JSON message per line,
//! questions on standard input and answers on standard output.

use crate::check::Request;
use crate::results::{Finding, Results, many, plain_text};
use crate::run::STOP;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOOL: &str = "find_test_gaps";
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const ABOUT_SERVER: &str = "MuteBug checks whether tests would notice bugs. After writing or \
    changing code or tests, call find_test_gaps, improve the tests it points to, and call it \
    again to see which gaps are closed. Change tests, not the source code. Some gaps can't be \
    closed because the change makes no real difference: say so and move on.";

const ABOUT_TOOL: &str = "Finds bugs the tests would miss in the code that changed. Breaks each \
    changed line in small ways, in memory only, runs the project's own tests (Vitest, Jest or \
    pytest) and returns the breaks no test noticed, each with its place, the reason and an idea \
    for a test. Call it again after improving tests: it says which earlier gaps are closed. No \
    source file is edited. It can take from seconds to minutes, about as long as the tests.";

/// What makes a break the same one in the next call
type Key = (String, usize, usize, String, String);

fn key(f: &Finding) -> Key {
    let m = &f.mutant;
    (
        m.file.clone(),
        m.line,
        m.column,
        m.before.clone(),
        m.new_code.clone(),
    )
}

#[derive(Default)]
struct Memory {
    /// Project folder -> the gaps the last call found there
    gaps: HashMap<PathBuf, BTreeMap<Key, String>>,
}

pub fn serve() -> Result<()> {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let memory = Arc::new(Mutex::new(Memory::default()));
    let busy: Arc<Mutex<Option<Value>>> = Arc::default();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            send(
                &out,
                &json!({"jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": "not valid JSON"}}),
            );
            continue;
        };
        let method = message["method"].as_str().unwrap_or_default();
        let id = message.get("id").cloned();
        if method == "notifications/cancelled" {
            let current = busy.lock().unwrap();
            if current.is_some() && current.as_ref() == message["params"].get("requestId") {
                STOP.store(true, Ordering::Relaxed);
            }
        }
        // Messages without an id want no answer
        let Some(id) = id else { continue };
        let answer = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
        let refuse = |code: i32, why: &str| json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": why}});
        match method {
            "initialize" => {
                let asked = message["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or_default();
                let version = VERSIONS
                    .iter()
                    .find(|v| **v == asked)
                    .unwrap_or(&VERSIONS[1]);
                send(
                    &out,
                    &answer(json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "mutebug", "version": env!("CARGO_PKG_VERSION")},
                        "instructions": ABOUT_SERVER,
                    })),
                );
            }
            "ping" => send(&out, &answer(json!({}))),
            "tools/list" => send(&out, &answer(json!({"tools": [tool()]}))),
            "tools/call" if message["params"]["name"] != TOOL => {
                send(&out, &refuse(-32602, "there is no tool with that name"));
            }
            "tools/call" => {
                if busy.lock().unwrap().is_some() {
                    let text = "MuteBug is still working on the last call. Wait for its answer.";
                    send(&out, &answer(failure(text)));
                    continue;
                }
                *busy.lock().unwrap() = Some(id.clone());
                STOP.store(false, Ordering::Relaxed);
                let (out, memory, busy) = (out.clone(), memory.clone(), busy.clone());
                let params = message["params"].clone();
                std::thread::spawn(move || {
                    let done = Arc::new(AtomicBool::new(false));
                    keep_company(&out, params["_meta"]["progressToken"].clone(), &done);
                    let result = call(&params["arguments"], &memory)
                        .unwrap_or_else(|e| failure(&format!("{e:#}")));
                    done.store(true, Ordering::Relaxed);
                    // Free again before the answer, since the next call may follow at once
                    *busy.lock().unwrap() = None;
                    send(&out, &json!({"jsonrpc": "2.0", "id": id, "result": result}));
                });
            }
            _ => send(&out, &refuse(-32601, "MuteBug doesn't know that method")),
        }
    }
    // The agent has gone, so stop what is still running
    STOP.store(true, Ordering::Relaxed);
    let started = Instant::now();
    while busy.lock().unwrap().is_some() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn send(out: &Mutex<std::io::Stdout>, message: &Value) {
    let mut out = out.lock().unwrap();
    // Nothing to do when the agent has gone; the end of the input shows that too
    let _ = writeln!(out, "{message}").and_then(|()| out.flush());
}

/// Tells the agent now and then that work goes on, so that it doesn't give up waiting
fn keep_company(out: &Arc<Mutex<std::io::Stdout>>, token: Value, done: &Arc<AtomicBool>) {
    if token.is_null() {
        return;
    }
    let (out, done, started) = (out.clone(), done.clone(), Instant::now());
    std::thread::spawn(move || {
        let mut told = 0;
        while !done.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            let secs = started.elapsed().as_secs();
            if secs >= told + 3 && !done.load(Ordering::Relaxed) {
                told = secs;
                send(
                    &out,
                    &json!({"jsonrpc": "2.0", "method": "notifications/progress",
                    "params": {"progressToken": token, "progress": secs,
                        "message": format!("Running your tests, {secs} seconds so far")}}),
                );
            }
        }
    });
}

fn tool() -> Value {
    json!({
        "name": TOOL,
        "title": "Find test gaps",
        "description": ABOUT_TOOL,
        "inputSchema": {
            "type": "object",
            "properties": {
                "paths": {"type": "array", "items": {"type": "string"},
                    "description": "Only these source files or folders. Leave out for everything that changed."},
                "base": {"type": "string",
                    "description": "Commit or branch to compare with. Leave out for the point where this branch left the main one, or the last commit."},
                "whole_files": {"type": "boolean",
                    "description": "Check all code in `paths`, not only changed lines. Slower."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50,
                    "description": "The most gaps to describe, the most telling first. Default 10."},
                "directory": {"type": "string",
                    "description": "Absolute path of the project, if it isn't the folder MuteBug was started in."},
            },
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
    })
}

fn failure(why: &str) -> Value {
    json!({"content": [{"type": "text", "text": why}], "isError": true})
}

fn call(arguments: &Value, memory: &Mutex<Memory>) -> Result<Value> {
    let text = |k: &str| {
        arguments[k]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    let here = std::env::current_dir()?;
    let request = Request {
        dir: text("directory").map_or(here, PathBuf::from),
        paths: arguments["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str().map(PathBuf::from))
            .collect(),
        base: text("base"),
        at_once: None,
        all: arguments["whole_files"].as_bool().unwrap_or(false),
        quiet: true,
        ..Default::default()
    };
    if request.all && request.paths.is_empty() {
        anyhow::bail!("whole_files needs paths, so that it doesn't check the whole project");
    }
    let limit = arguments["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
    let plan = request.plan().context("MuteBug could not start")?;
    let root = plan.root.clone();
    let results = plan.run(&request)?;
    let mut memory = memory.lock().unwrap();
    let before = memory.gaps.entry(root).or_default();
    let compared = compare(before, &results);
    // Keeps gaps this call didn't look at, such as those in other files
    for f in &results.findings {
        before.remove(&key(f));
        if f.group.is_some() {
            before.insert(key(f), describe(f));
        }
    }
    let text = [compared, answer(&results, limit)].concat();
    Ok(json!({"content": [{"type": "text", "text": text}]}))
}

fn describe(f: &Finding) -> String {
    format!(
        "{}:{}  {}",
        f.mutant.file,
        f.mutant.line,
        plain_text(&f.change)
    )
}

/// How things changed since the last call
fn compare(before: &BTreeMap<Key, String>, now: &Results) -> String {
    let closed: Vec<_> = now
        .findings
        .iter()
        .filter(|f| f.group.is_none())
        .filter_map(|f| before.get(&key(f)))
        .collect();
    if closed.is_empty() {
        return String::new();
    }
    let mut text = format!(
        "Closed since the last call: {}.\n",
        many(closed.len(), "gap")
    );
    for gap in closed.iter().take(10) {
        text += &format!("- {gap}\n");
    }
    text + "\n"
}

fn answer(r: &Results, limit: usize) -> String {
    let mut text = format!("{}.\n{}\n", r.headline(), r.about());
    for n in &r.notes {
        text += &format!("Note: {n}\n");
    }
    let worst = r.worst();
    for (i, f) in worst.iter().take(limit).enumerate() {
        let m = &f.mutant;
        let group = f.group.map_or("", |g| g.name());
        text += &format!(
            "\n{}. {}:{}:{} ({group})\n",
            i + 1,
            m.file,
            m.line,
            m.column
        );
        text += &format!("   {}. {}\n", plain_text(&f.change), f.outcome);
        text += &format!("   {}\n", plain_text(&f.idea));
        let same_line =
            |o: &&Finding| o.group.is_some() && o.mutant.line == m.line && o.mutant.file == m.file;
        let others = r.findings.iter().filter(same_line).count() - 1;
        if others > 0 {
            text += &format!(
                "   {} on this line went unnoticed too.\n",
                many(others, "other break")
            );
        }
        if !f.examples.is_empty() {
            text += &format!(
                "   Tests that run it: {}\n",
                f.examples[..f.examples.len().min(3)].join("; ")
            );
        }
    }
    if let Some(line) = r.untested_line() {
        text += &format!("\n{line}\n");
        for file in r.untested().iter().take(20) {
            text += &format!("- {file}\n");
        }
        if r.untested().len() > 20 {
            text += &format!("- and {} more\n", r.untested().len() - 20);
        }
        text += "Ask the user before writing tests for a whole file that has none.\n";
    }
    let more = worst.len().saturating_sub(limit);
    if more > 0 {
        text += &format!(
            "\n{} not shown. Raise `limit` or narrow `paths` to see them.\n",
            many(more, "more line")
        );
    }
    if !worst.is_empty() {
        text += "\nImprove the tests so that each change above makes one fail, then call \
                 find_test_gaps again. Leave the source code as it is. If a change makes no real \
                 difference, say so and leave it.\n";
    }
    text
}
