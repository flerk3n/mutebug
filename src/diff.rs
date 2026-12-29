//! Finds which lines changed, by asking git.

use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Changed lines per file. `None` means the whole file counts, as for a new file.
pub type Changes = BTreeMap<String, Option<HashSet<usize>>>;

pub fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .output()
        .context("git is needed to find your changes, but it could not be started")?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn root(dir: &Path) -> Result<PathBuf> {
    match git(dir, &["rev-parse", "--show-toplevel"]) {
        Ok(found) => Ok(PathBuf::from(found.trim())),
        Err(e) if e.to_string().contains("not a git repository") => {
            bail!("this folder isn't in a git repository, so there are no changes to check")
        }
        Err(e) => Err(e),
    }
}

/// The commit to compare with: where this branch left the main one, or the last commit.
pub fn default_base(dir: &Path) -> String {
    let head = git(dir, &["rev-parse", "HEAD"]).unwrap_or_default();
    for main in [
        "origin/HEAD",
        "origin/main",
        "origin/master",
        "main",
        "master",
    ] {
        if let Ok(base) = git(dir, &["merge-base", "HEAD", main])
            && base != head
        {
            return base.trim().to_string();
        }
    }
    "HEAD".into()
}

pub fn changes(root: &Path, base: &str) -> Result<Changes> {
    let mut found = parse(&git(
        root,
        &[
            "diff",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            "--diff-filter=AMR",
            base,
            "--",
        ],
    )?);
    for f in git(root, &["ls-files", "--others", "--exclude-standard"])?.lines() {
        found.insert(f.to_string(), None);
    }
    Ok(found)
}

fn parse(diff: &str) -> Changes {
    let mut found = Changes::new();
    let mut file = String::new();
    for line in diff.lines() {
        if let Some(f) = line.strip_prefix("+++ b/") {
            file = f.trim_end_matches('\t').to_string();
        } else if let Some(rest) = line.strip_prefix("@@ ") {
            let Some(new) = rest.split(' ').find_map(|p| p.strip_prefix('+')) else {
                continue;
            };
            let (start, count) = new.split_once(',').unwrap_or((new, "1"));
            let (Ok(start), Ok(count)) = (start.parse::<usize>(), count.parse::<usize>()) else {
                continue;
            };
            if let Some(lines) = found
                .entry(file.clone())
                .or_insert_with(|| Some(HashSet::new()))
            {
                lines.extend(start..start + count);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_added_lines_only() {
        let d = "--- a/x.py\n+++ b/x.py\n@@ -1,0 +2,3 @@ def f():\n+a\n@@ -9,2 +11,0 @@\n-b\n@@ -20 +21 @@\n+c\n";
        let c = parse(d);
        assert_eq!(c["x.py"], Some(HashSet::from([2, 3, 4, 21])));
    }
}
