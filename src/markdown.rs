//! A short summary for a pull request on GitHub

use crate::results::{Bit, Finding, Results, many};

/// More than this belongs in the report, not in a conversation
const SHOWN: usize = 5;
const FOLDED: usize = 20;

/// Code that shows exactly as it is. Names and code come from the pull request, so nothing in
/// them may turn into a link, a mention or HTML.
fn code(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let longest = clean.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    // Spaces keep backticks at the edges apart from the fence; GitHub doesn't show them
    let pad = if clean.starts_with('`') || clean.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{clean}{pad}{fence}")
}

fn phrase(bits: &[Bit]) -> String {
    let show = |b: &Bit| match b {
        Bit::Text(t) => t.clone(),
        Bit::Code { code: c } => code(c),
    };
    bits.iter().map(show).collect()
}

fn encoded(path: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    path.bytes()
        .map(|b| {
            if plain(b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn entry(f: &Finding, link: Option<&str>) -> String {
    let m = &f.mutant;
    let place = format!("{}, line {}", code(&m.file), m.line);
    let place = match link {
        Some(link) => format!("[{place}]({link}/{}#L{})", encoded(&m.file), m.line),
        None => place,
    };
    let group = f.group.map_or("", |g| g.name());
    let (change, idea) = (phrase(&f.change), phrase(&f.idea));
    format!(
        "**{group}** in {place}\n{change}. {}\n**To catch it:** {idea}\n",
        f.outcome
    )
}

/// `link` is the address of the code on GitHub, up to the file's name
pub fn write(r: &Results, link: Option<&str>) -> String {
    let mut text = format!("### MuteBug: {}\n\n", lower_first(&r.headline()));
    let worst = r.worst();
    if r.findings.is_empty() {
        text += "None of the changed lines hold code that MuteBug can break.\n";
    } else if worst.is_empty() && !r.untested().is_empty() {
        // The list below says it all
    } else if worst.is_empty() {
        text += "Every small bug it put into the changed lines made at least one test fail.\n";
    } else {
        text += "It put small bugs into the changed lines, one at a time, and ran the tests. \
                 They all still passed with these:\n\n";
        let entries: Vec<_> = worst.iter().map(|f| entry(f, link)).collect();
        let (first, rest) = entries.split_at(entries.len().min(SHOWN));
        text += &first.join("\n");
        if !rest.is_empty() {
            let shown = &rest[..rest.len().min(FOLDED)];
            text += &format!(
                "\n<details><summary>{}</summary>\n\n",
                many(rest.len(), "more line")
            );
            text += &shown.join("\n");
            if rest.len() > FOLDED {
                text += &format!("\nand {} more.\n", rest.len() - FOLDED);
            }
            text += "\n</details>\n";
        }
        text += "\nSome of these may make no real difference, and then no test can catch them.\n";
    }
    if let Some(line) = r.untested_line() {
        text += &format!("\n**{line}**\n");
        let files = r.untested();
        for file in files.iter().take(FOLDED) {
            text += &format!("- {}\n", code(file));
        }
        if files.len() > FOLDED {
            text += &format!("- and {} more\n", files.len() - FOLDED);
        }
    }
    for n in &r.notes {
        text += &format!("\nNote: {}\n", code(n));
    }
    let (tests, secs) = (many(r.tests, "test"), r.seconds);
    if !r.findings.is_empty() {
        text += &format!("\n<sub>{tests}, {secs:.1} seconds</sub>\n");
    }
    text
}

fn lower_first(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map_or(String::new(), |c| c.to_lowercase().chain(chars).collect())
}

/// Where GitHub shows the code of this run
pub fn link() -> Option<String> {
    let get = |k| std::env::var(k).ok().filter(|v| !v.is_empty());
    let (server, repo) = (get("GITHUB_SERVER_URL")?, get("GITHUB_REPOSITORY")?);
    Some(format!("{server}/{repo}/blob/{}", get("GITHUB_SHA")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_stays_code() {
        assert_eq!(code("a < b"), "`a < b`");
        assert_eq!(code("`x`"), "`` `x` ``");
        assert_eq!(code("a``b\n@someone"), "```a``b @someone```");
    }

    #[test]
    fn addresses_are_safe() {
        assert_eq!(encoded("src/a b(1).ts"), "src/a%20b%281%29.ts");
    }
}
