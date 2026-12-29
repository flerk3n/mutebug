//! Shows the results in the terminal. `anstream` leaves out the colours where they don't belong,
//! such as in files, and where `NO_COLOR` is set.

use crate::results::{Bit, Group, Results, many};
use anstream::println;
use std::path::Path;

const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const PINK: &str = "\x1b[35m";
const YELLOW: &str = "\x1b[33m";
const GREEN: &str = "\x1b[32m";
const CYAN: &str = "\x1b[36m";
const OFF: &str = "\x1b[0m";

/// Longer lists are easier to read in the report
const SHOWN: usize = 10;

fn phrase(bits: &[Bit]) -> String {
    let show = |b: &Bit| match b {
        Bit::Text(t) => t.clone(),
        Bit::Code { code } => format!("{CYAN}`{code}`{OFF}"),
    };
    bits.iter().map(show).collect()
}

/// One character per break: tall if a test noticed it, flat if none did
fn strip(r: &Results) -> String {
    let most = r.findings.iter().map(|f| f.tests).max().unwrap_or(0).max(1) as f64;
    let bars = ['▃', '▄', '▅', '▆', '▇'];
    let mut out = String::new();
    for (i, f) in r.findings.iter().enumerate() {
        if i % 72 == 0 {
            out += if i == 0 { "  " } else { "\n  " };
        }
        match f.group {
            None => {
                let share = (f.tests as f64 + 1.0).ln() / (most + 1.0).ln();
                out.push(bars[(share * 4.0).round().clamp(0.0, 4.0) as usize]);
            }
            Some(Group::NotTested) => out += &format!("{YELLOW}_{OFF}"),
            Some(_) => out += &format!("{PINK}_{OFF}"),
        }
    }
    out
}

pub fn print(r: &Results, root: &Path, report: Option<&Path>) {
    let missed = r.unnoticed();
    let colour = if missed > 0 { PINK } else { GREEN };
    println!("\n{BOLD}{colour}{}{OFF}", r.headline());
    println!("{DIM}{}{OFF}", r.about());
    if r.findings.is_empty() {
        println!("\nNone of the changed lines hold code that MuteBug can break.");
        println!("To check whole files, use --all with their names.");
    } else if r.findings.len() <= 288 {
        println!("\n{}", strip(r));
    }
    let worst = r.worst();
    for f in worst.iter().take(SHOWN) {
        let m = &f.mutant;
        let Some(group) = f.group else { continue };
        let colour = if group == Group::NotTested {
            YELLOW
        } else {
            PINK
        };
        println!(
            "\n{BOLD}{}:{}{OFF}  {colour}{}{OFF}",
            m.file,
            m.line,
            group.name()
        );
        let src = std::fs::read_to_string(root.join(&m.file)).unwrap_or_default();
        if let Some(line) = src.lines().nth(m.line - 1) {
            let skip = line.chars().take_while(|c| c.is_whitespace()).count();
            let end = if m.end_line == m.line {
                m.end_column
            } else {
                line.chars().count() + 1
            };
            let from = m.column.saturating_sub(1 + skip);
            let shown: String = line.chars().skip(skip).collect();
            println!("  {shown}");
            println!(
                "  {}{colour}{}{OFF}",
                " ".repeat(from),
                "^".repeat((end - m.column).max(1))
            );
        }
        println!("  {}. {}", phrase(&f.change), f.outcome);
        println!("  {DIM}To catch it:{OFF} {}", phrase(&f.idea));
    }
    if let Some(line) = r.untested_line() {
        println!("\n{BOLD}{YELLOW}{line}{OFF}");
        let files = r.untested();
        for file in files.iter().take(SHOWN) {
            println!("  {file}");
        }
        if files.len() > SHOWN {
            println!("  and {} more", files.len() - SHOWN);
        }
    }
    let hidden = worst.len().saturating_sub(SHOWN);
    if let Some(path) = report {
        println!("\nReport: {}", path.display());
    } else if hidden > 0 {
        let more = many(hidden, "more line");
        println!("\n{more} like these. Use {BOLD}--open{OFF} to see everything in your browser.");
    } else if missed > 0 {
        println!("\n{DIM}Use --open to see this in your browser, next to your code.{OFF}");
    }
    for note in &r.notes {
        println!("{YELLOW}Note:{OFF} {note}");
    }
}
