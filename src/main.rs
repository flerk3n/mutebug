mod agent;
mod check;
mod diff;
mod markdown;
mod mutate;
mod results;
mod run;
mod terminal;

use anyhow::{Context, Result};
use check::Request;
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Finds the bugs your tests stay silent about
///
/// Breaks the lines you changed, one small way at a time, and shows which breaks no test
/// noticed. Your files are never edited.
#[derive(Parser)]
#[command(version, args_conflicts_with_subcommands = true)]
struct Args {
    #[command(subcommand)]
    command: Option<Cmd>,
    /// Only look at these files or folders
    paths: Vec<PathBuf>,
    /// Compare with this commit or branch [default: where your branch left main]
    #[arg(long)]
    base: Option<String>,
    /// Check whole files, not only the lines you changed
    #[arg(long, requires = "paths")]
    all: bool,
    /// Python program to run your tests with
    #[arg(long)]
    python: Option<PathBuf>,
    /// Give every break a test run of its own. Slow; used to check the fast way is right
    #[arg(long, hide = true)]
    separate: bool,
    /// How many test runs may go on at once. More is faster, but takes more memory
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u8).range(1..=64))]
    at_once: Option<u8>,
    /// Show the breaks that would be tried, without running any tests
    #[arg(long)]
    list: bool,
    /// Show the results in your browser, next to your code
    #[arg(long)]
    open: bool,
    /// Write the report to this file
    #[arg(long, value_name = "FILE")]
    html: Option<PathBuf>,
    /// Write a short summary for a pull request to this file
    #[arg(long, value_name = "FILE")]
    markdown: Option<PathBuf>,
    /// Print the results as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Connect to an AI agent, such as Claude Code, Codex or Cursor
    ///
    /// The agent starts this itself. To set it up:
    ///
    ///   Claude Code   claude mcp add mutebug -- mutebug mcp
    ///
    ///   Codex         codex mcp add mutebug -- mutebug mcp
    ///
    ///   Cursor        add to ~/.cursor/mcp.json:
    ///                 {"mcpServers": {"mutebug": {"command": "mutebug", "args": ["mcp"]}}}
    #[command(verbatim_doc_comment)]
    Mcp,
}

fn main() {
    match real_main() {
        Ok(missed) => std::process::exit(if missed { 1 } else { 0 }),
        Err(e) => {
            eprintln!("mutebug: {e:#}");
            std::process::exit(2);
        }
    }
}

fn real_main() -> Result<bool> {
    let args = Args::parse();
    ctrlc::set_handler(|| run::STOP.store(true, std::sync::atomic::Ordering::Relaxed))?;
    run::clean_up_old();
    if let Some(Cmd::Mcp) = args.command {
        agent::serve()?;
        return Ok(false);
    }
    let request = Request {
        dir: std::env::current_dir()?,
        paths: args.paths,
        base: args.base,
        at_once: args.at_once.map(usize::from),
        all: args.all,
        python: args.python,
        separate: args.separate,
        quiet: args.json,
    };
    let plan = request.plan()?;
    if args.list {
        for m in &plan.mutants {
            println!("{}:{}  {} -> {}", m.file, m.line, m.before, m.after);
        }
        println!("{} breaks to try.", plan.mutants.len());
        return Ok(false);
    }
    let root = plan.root.clone();
    let results = plan.run(&request)?;
    let mut report = args.html.clone();
    if args.open && report.is_none() {
        let name = format!("mutebug-report-{}.html", results.project);
        report = Some(std::env::temp_dir().join(name));
    }
    if let Some(path) = &report {
        std::fs::write(path, results.html(&root))
            .with_context(|| format!("could not write {}", path.display()))?;
    }
    if let Some(path) = &args.markdown {
        std::fs::write(path, markdown::write(&results, markdown::link().as_deref()))
            .with_context(|| format!("could not write {}", path.display()))?;
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&results)?);
    } else {
        terminal::print(&results, &root, report.as_deref());
    }
    if let Some(path) = report.filter(|_| args.open) {
        open(&path).with_context(|| format!("could not open {}", path.display()))?;
    }
    Ok(results.unnoticed() > 0)
}

/// Opens a file with the program the user has chosen for it
fn open(path: &Path) -> Result<()> {
    let mut c = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else {
        Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        })
    };
    c.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}
