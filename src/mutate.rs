//! Finds small ways to break code and writes one copy of the file holding all of them.
//! Each break sits behind a switch (`__mb__(id)`), so one test run can try every one in turn.

use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Ts,
    Tsx,
    Python,
}

impl Lang {
    pub fn from_path(path: &str) -> Option<Lang> {
        let ext = path.rsplit('.').next()?;
        if path.ends_with(".d.ts") || path.ends_with(".d.mts") || path.ends_with(".d.cts") {
            return None;
        }
        match ext {
            "ts" | "mts" | "cts" => Some(Lang::Ts),
            "tsx" | "js" | "jsx" | "mjs" | "cjs" => Some(Lang::Tsx),
            "py" => Some(Lang::Python),
            _ => None,
        }
    }
    pub fn is_js(self) -> bool {
        self != Lang::Python
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Mutant {
    pub id: usize,
    pub file: String,
    pub line: usize,
    /// Counted in characters, from 1
    pub column: usize,
    /// Where the changed code ends
    pub end_line: usize,
    pub end_column: usize,
    /// What was there and what replaced it, as short code
    pub before: String,
    pub after: String,
    pub kind: &'static str,
    /// The whole new code, where `after` may be shortened
    pub new_code: String,
    /// Whether this break always gives another value, whatever the test
    pub always: bool,
    /// Whether the rest of a longer condition can hide the difference, as `false &&` does
    pub hidden: bool,
    /// Whether MuteBug can tell that a test got the same value anyway
    pub checked: bool,
}

/// How to tell, while the normal code runs, whether a break would have made any difference
#[derive(Clone, Debug, PartialEq)]
enum Check {
    /// Can't tell without trying it
    None,
    /// Different unless the value is exactly this
    Is(String),
    /// Different unless the value counts as this, in a place that only asks yes or no
    CountsAs(bool),
    /// `&&` and `||` swapped, in a place that only asks yes or no
    Logic(bool),
    /// Both answers are worked out from the same two sides
    Operator(String, String),
}

/// What the helpers need to know to use a `Check`: `[break id, kind, value]`
pub type Checks = BTreeMap<usize, Vec<(usize, &'static str, String)>>;

pub struct Broken {
    pub code: String,
    pub mutants: Vec<Mutant>,
    pub checks: Checks,
}

struct Edit {
    id: usize,
    code: String,
    check: Check,
}

struct Pass<'a> {
    src: &'a str,
    lang: Lang,
    file: &'a str,
    lines: Option<&'a HashSet<usize>>,
    next_id: usize,
    mutants: Vec<Mutant>,
    edits: HashMap<usize, Vec<Edit>>,
    checks: Checks,
    /// Loop conditions that need an endless-loop guard
    loops: HashSet<usize>,
}

/// Returns the switched source and its breaks. `lines` limits breaks to those lines (1-based).
pub fn instrument(
    src: &str,
    lang: Lang,
    file: &str,
    lines: Option<&HashSet<usize>>,
    first_id: usize,
) -> Result<Broken> {
    let mut parser = Parser::new();
    let language = match lang {
        Lang::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        Lang::Python => tree_sitter_python::LANGUAGE.into(),
    };
    parser.set_language(&language)?;
    let tree = parser.parse(src, None).context("could not read the file")?;
    if tree.root_node().has_error() {
        bail!("{file}: contains code MuteBug can't read yet");
    }
    let mut p = Pass {
        src,
        lang,
        file,
        lines,
        next_id: first_id,
        mutants: vec![],
        edits: HashMap::new(),
        checks: Checks::new(),
        loops: HashSet::new(),
    };
    p.find(tree.root_node());
    if p.mutants.is_empty() {
        return Ok(Broken {
            code: src.to_string(),
            mutants: vec![],
            checks: Checks::new(),
        });
    }
    let code = p.render(tree.root_node());
    Ok(Broken {
        code,
        mutants: p.mutants,
        checks: p.checks,
    })
}

fn swap(op: &str) -> Option<&'static str> {
    Some(match op {
        "<" => "<=",
        "<=" => "<",
        ">" => ">=",
        ">=" => ">",
        "==" => "!=",
        "!=" => "==",
        "===" => "!==",
        "!==" => "===",
        "&&" => "||",
        "||" => "&&",
        "and" => "or",
        "or" => "and",
        "in" => "not in",
        "not in" => "in",
        "is" => "is not",
        "is not" => "is",
        "+" => "-",
        "-" => "+",
        "*" => "/",
        "/" => "*",
        "%" => "*",
        "//" => "*",
        _ => return None,
    })
}

const SKIP: &[&str] = &[
    // Types, imports and other code that has no behaviour of its own
    "type_annotation",
    "type_arguments",
    "type_parameters",
    "interface_declaration",
    "type_alias_declaration",
    "enum_declaration",
    "ambient_declaration",
    "literal_type",
    "import_statement",
    "import_from_statement",
    "future_import_statement",
    "decorator",
    "type",
    "string",
    "case_pattern",
    "default_parameter",
    "typed_default_parameter",
];

impl<'a> Pass<'a> {
    fn text(&self, n: Node) -> &'a str {
        &self.src[n.byte_range()]
    }

    fn wanted(&self, n: Node) -> bool {
        let line = n.start_position().row + 1;
        self.lines.is_none_or(|l| l.contains(&line))
    }

    #[allow(clippy::too_many_arguments)]
    /// `at` is where the change shows; `target` is the expression that gets replaced.
    fn add(
        &mut self,
        target: Node,
        at: Node,
        code: String,
        before: String,
        after: String,
        kind: &'static str,
        check: Check,
    ) {
        if !self.wanted(at) {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let (pos, end) = (at.start_position(), at.end_position());
        // The parser counts bytes, people count characters
        let column = |byte: usize, back: usize| self.src[byte - back..byte].chars().count() + 1;
        let start_column = column(at.start_byte(), pos.column);
        let end_column = column(at.end_byte(), end.column);
        let new_code = match kind {
            "pattern" => code.clone(),
            "negation" => code[1..code.len() - 1].to_string(),
            "removed call" => String::new(),
            _ => after.clone(),
        };
        self.mutants.push(Mutant {
            id,
            file: self.file.to_string(),
            line: pos.row + 1,
            column: start_column,
            end_line: end.row + 1,
            end_column,
            before,
            after,
            kind,
            new_code,
            always: matches!(kind, "negation" | "true/false" | "number")
                || kind == "comparison" && check == Check::None,
            hidden: self.can_be_hidden(target),
            checked: check != Check::None,
        });
        self.edits
            .entry(target.id())
            .or_default()
            .push(Edit { id, code, check });
    }

    /// Code that only looks things up, so running it or not changes nothing else
    fn is_plain(&self, n: Node) -> bool {
        const HARMLESS: &[&str] = &[
            "startsWith",
            "endsWith",
            "includes",
            "indexOf",
            "charCodeAt",
            "isArray",
            "isNaN",
            "isInteger",
            "hasOwnProperty",
            "len",
            "isinstance",
            "startswith",
            "endswith",
            "isdigit",
        ];
        match n.kind() {
            "call_expression" | "call" => {
                let Some(f) = n.child_by_field_name("function") else {
                    return false;
                };
                let name = self.text(f);
                if !HARMLESS.contains(&name.rsplit(['.', '?']).next().unwrap_or(name)) {
                    return false;
                }
            }
            "new_expression"
            | "await_expression"
            | "await"
            | "yield_expression"
            | "yield"
            | "assignment_expression"
            | "augmented_assignment_expression"
            | "update_expression"
            | "named_expression"
            | "arrow_function"
            | "function_expression"
            | "lambda"
            | "generator_expression"
            | "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension" => return false,
            _ if SKIP.contains(&n.kind()) => return true,
            _ => {}
        }
        let mut cursor = n.walk();
        n.children(&mut cursor).all(|c| self.is_plain(c))
    }

    /// Whether `n` is part of a longer condition with `&&` or `||`
    fn can_be_hidden(&self, n: Node) -> bool {
        let mut around = n.parent();
        while let Some(p) = around {
            let kind = p.kind();
            let logic = kind == "boolean_operator"
                || p.child_by_field_name("operator")
                    .is_some_and(|o| matches!(self.text(o), "&&" | "||" | "??"));
            if logic {
                return true;
            }
            if [
                "statement",
                "declaration",
                "block",
                "module",
                "program",
                "function",
            ]
            .iter()
            .any(|end| kind.ends_with(end))
            {
                return false;
            }
            around = p.parent();
        }
        false
    }

    /// Whether the code around `n` only asks if it is true, as in `if (n)`
    fn only_yes_or_no(&self, mut n: Node) -> bool {
        while let Some(p) = n.parent() {
            match p.kind() {
                "parenthesized_expression" | "boolean_operator" => {}
                "binary_expression" => {
                    let op = p.child_by_field_name("operator").map(|o| self.text(o));
                    if !matches!(op, Some("&&" | "||")) {
                        return false;
                    }
                }
                "not_operator" => return true,
                "unary_expression" => return self.text(p).starts_with('!'),
                "if_statement" | "elif_clause" | "while_statement" | "do_statement"
                | "for_statement" | "ternary_expression" => {
                    return p
                        .child_by_field_name("condition")
                        .is_some_and(|c| c.id() == n.id());
                }
                "conditional_expression" => {
                    return p.named_child(1).is_some_and(|c| c.id() == n.id());
                }
                _ => return false,
            }
            n = p;
        }
        false
    }

    fn unwrap_parens<'t>(&self, mut n: Node<'t>) -> Node<'t> {
        while n.kind() == "parenthesized_expression" {
            match n.named_child(0) {
                Some(c) => n = c,
                None => break,
            }
        }
        n
    }

    /// Already returns nothing, or a plain true/false that is flipped instead
    fn is_nothing(&self, v: Node) -> bool {
        let v = self.unwrap_parens(v);
        match v.kind() {
            "as_expression" | "satisfies_expression" | "non_null_expression" => {
                v.named_child(0).is_none_or(|c| self.is_nothing(c))
            }
            "true" | "false" | "none" | "null" | "undefined" | "comment" => true,
            _ => self.text(v) == "void 0",
        }
    }

    fn bools(&self) -> (&'static str, &'static str, &'static str) {
        if self.lang.is_js() {
            ("true", "false", "undefined")
        } else {
            ("True", "False", "None")
        }
    }

    fn condition(&mut self, cond: Node, only_false: bool) {
        let c = self.unwrap_parens(cond);
        let text = self.text(c);
        if matches!(c.kind(), "true" | "false" | "comment") || is_about_setup(text) {
            return;
        }
        let (t, f, _) = self.bools();
        let short = shorten(text);
        let check = |v| {
            if self.is_plain(c) {
                Check::CountsAs(v)
            } else {
                Check::None
            }
        };
        let (no, yes) = (check(false), check(true));
        self.add(c, c, f.into(), short.clone(), f.into(), "condition", no);
        if !only_false {
            self.add(c, c, t.into(), short, t.into(), "condition", yes);
        }
    }

    fn operator(&mut self, n: Node, left: Node, op: Node, right: Node) {
        let sym = self.text(op);
        if self.lang.is_js() && matches!(sym, "in" | "instanceof") {
            let code = format!("!({})", self.text(n));
            let after = format!("not {sym}");
            // `#field in x` is only valid on its own, which the brackets keep
            self.add(n, op, code, sym.into(), after, "comparison", Check::None);
            return;
        }
        let Some(new) = swap(sym) else { return };
        if is_about_setup(self.text(n)) {
            return;
        }
        let stringy = |k: &str| matches!(k, "string" | "template_string" | "concatenated_string");
        if matches!(sym, "+" | "%") && (stringy(left.kind()) || stringy(right.kind())) {
            return;
        }
        let kind = match sym {
            "&&" | "||" | "and" | "or" => "logic",
            "+" | "-" | "*" | "/" | "%" | "//" => "arithmetic",
            _ => "comparison",
        };
        let base = n.start_byte();
        let code = format!(
            "({}{}{})",
            &self.src[base..op.start_byte()],
            new,
            &self.src[op.end_byte()..n.end_byte()]
        );
        let check = match sym {
            "&&" | "and" if self.is_plain(n) && self.only_yes_or_no(n) => Check::Logic(true),
            "||" | "or" if self.is_plain(n) && self.only_yes_or_no(n) => Check::Logic(false),
            "<" | "<=" | ">" | ">=" | "+" | "-" | "*" | "/" | "%" | "//" => {
                Check::Operator(sym.into(), new.into())
            }
            // The opposite answer is always different
            _ => Check::None,
        };
        self.add(n, op, code, sym.into(), new.into(), kind, check);
        if kind == "logic" {
            // Take one part out of a longer condition, to see if any test needs it
            let (t, f, _) = self.bools();
            let off = if matches!(sym, "&&" | "and") { t } else { f };
            let mut around = n.parent();
            while let Some(p) = around
                && matches!(p.kind(), "parenthesized_expression" | "sequence_expression")
            {
                around = p.parent();
            }
            let action = around.is_some_and(|p| p.kind() == "expression_statement");
            for part in [left, right] {
                // In `ready && start()` on a line of its own, the right side is something to do
                if action && part.id() == right.id() {
                    if matches!(part.kind(), "call_expression" | "call") {
                        let (code, text) = (self.bools().2, shorten(self.text(part)));
                        let after = "(removed)".into();
                        self.add(
                            part,
                            part,
                            code.into(),
                            text,
                            after,
                            "removed call",
                            Check::None,
                        );
                    }
                    continue;
                }
                let part = self.unwrap_parens(part);
                if self.is_check(part) {
                    let check = match (self.is_plain(part), self.only_yes_or_no(part)) {
                        (false, _) => Check::None,
                        (true, true) => Check::CountsAs(off == t),
                        (true, false) => Check::Is(off.into()),
                    };
                    self.add(
                        part,
                        part,
                        off.into(),
                        shorten(self.text(part)),
                        off.into(),
                        "part",
                        check,
                    );
                }
            }
        }
    }

    /// Code that answers yes or no, and isn't itself made of smaller such parts
    fn is_check(&self, n: Node) -> bool {
        let text = self.text(n);
        if is_about_setup(text) {
            return false;
        }
        match n.kind() {
            "comparison_operator" | "not_operator" | "call_expression" | "call" => true,
            "unary_expression" => text.starts_with('!'),
            "binary_expression" => n.child_by_field_name("operator").is_some_and(|o| {
                let o = self.text(o);
                o.contains('=') || matches!(o, "<" | ">" | "in" | "instanceof")
            }),
            _ => false,
        }
    }

    /// Search patterns (regular expressions)
    fn pattern(&mut self, n: Node) {
        let whole = self.text(n);
        let range = if self.lang.is_js() {
            whole.rfind('/').filter(|end| *end > 0).map(|end| 1..end)
        } else {
            let raw = whole.starts_with(['r', 'R']);
            let quote = usize::from(raw);
            let plain = whole[quote..].starts_with(['"', '\'']) && !whole.contains("\"\"\"");
            let ok = plain && !whole.contains("'''") && (raw || !whole.contains('\\'));
            ok.then(|| quote + 1..whole.len() - 1)
        };
        let Some(range) = range.filter(|r| r.start < r.end) else {
            return;
        };
        let pattern = &whole[range.clone()];
        for (at, old, new) in pattern_breaks(pattern) {
            let changed = format!("{}{new}{}", &pattern[..at], &pattern[at + old.len()..]);
            // An empty pattern would turn into a comment in JavaScript
            if changed.is_empty() {
                continue;
            }
            let code = format!("{}{changed}{}", &whole[..range.start], &whole[range.end..]);
            let after = shorten(&code);
            self.add(n, n, code, shorten(whole), after, "pattern", Check::None);
        }
    }

    fn find(&mut self, n: Node) {
        if n.kind() == "regex" {
            return self.pattern(n);
        }
        if n.kind() == "call" {
            let name = n
                .child_by_field_name("function")
                .map_or("", |f| self.text(f));
            let first = n
                .child_by_field_name("arguments")
                .and_then(|a| a.named_child(0));
            const USES: &[&str] = &[
                "re.compile",
                "re.match",
                "re.search",
                "re.fullmatch",
                "re.sub",
                "re.split",
                "re.findall",
                "re.finditer",
            ];
            if let Some(text) = first.filter(|f| f.kind() == "string" && USES.contains(&name)) {
                self.pattern(text);
            }
        }
        if SKIP.contains(&n.kind()) {
            return;
        }
        let (_, _, nothing) = self.bools();
        match n.kind() {
            "binary_expression" | "boolean_operator" | "binary_operator" => {
                if let (Some(l), Some(o), Some(r)) = (
                    n.child_by_field_name("left"),
                    n.child_by_field_name("operator"),
                    n.child_by_field_name("right"),
                ) {
                    self.operator(n, l, o, r);
                }
            }
            "comparison_operator" if n.child_count() == 3 => {
                if let (Some(l), Some(o), Some(r)) = (n.child(0), n.child(1), n.child(2)) {
                    self.operator(n, l, o, r);
                }
            }
            // `-1` often means "not found", so `1` is a fair thing to try
            "unary_expression" | "unary_operator"
                if n.child(0).is_some_and(|c| self.text(c) == "-")
                    && n.child_by_field_name("argument")
                        .is_some_and(|a| matches!(a.kind(), "number" | "integer" | "float")) =>
            {
                let (before, after) = (self.text(n), self.text(n).trim_start_matches('-').trim());
                self.add(
                    n,
                    n,
                    after.into(),
                    before.into(),
                    after.into(),
                    "number",
                    Check::None,
                );
            }
            "unary_expression" | "not_operator" => {
                let negated = n
                    .child(0)
                    .is_some_and(|c| matches!(self.text(c), "!" | "not"));
                if let (true, Some(arg)) = (negated, n.child_by_field_name("argument")) {
                    // `!!x` only converts to a boolean, so removing one side is noise
                    let inner_not = arg.kind() == "unary_expression";
                    let outer_not = n.parent().is_some_and(|p| p.kind() == "unary_expression");
                    if !inner_not && !outer_not {
                        let code = format!("({})", self.text(arg));
                        let before = shorten(self.text(n));
                        self.add(
                            n,
                            n,
                            code,
                            before,
                            shorten(self.text(arg)),
                            "negation",
                            Check::None,
                        );
                    }
                }
            }
            "if_statement" | "elif_clause" | "ternary_expression" => {
                if let Some(c) = n.child_by_field_name("condition") {
                    self.condition(c, false);
                }
            }
            "conditional_expression" => {
                if let Some(c) = n.named_child(1) {
                    self.condition(c, false);
                }
            }
            "while_statement" | "for_statement" | "do_statement" => {
                if let Some(c) = n.child_by_field_name("condition") {
                    let c = self.unwrap_parens(c);
                    let c = if c.kind() == "expression_statement" {
                        c.named_child(0).unwrap_or(c)
                    } else {
                        c
                    };
                    if c.is_named() && c.kind() != "empty_statement" {
                        self.loops.insert(c.id());
                        self.condition(c, true);
                    }
                }
            }
            "return_statement" => {
                if let Some(v) = n.named_child(0)
                    && !self.is_nothing(v)
                {
                    let before = format!("return {}", shorten(self.text(v)));
                    let after = format!("return {nothing}");
                    let check = if self.is_plain(v) {
                        Check::Is(nothing.into())
                    } else {
                        Check::None
                    };
                    self.add(v, n, nothing.into(), before, after, "return value", check);
                }
            }
            "expression_statement" => {
                if let Some(c) = n.named_child(0) {
                    let call = match c.kind() {
                        "await_expression" | "await" => c.named_child(0).unwrap_or(c),
                        _ => c,
                    };
                    if matches!(call.kind(), "call_expression" | "call")
                        && !is_noise_call(self.text(call))
                    {
                        let before = shorten(self.text(c));
                        self.add(
                            c,
                            c,
                            nothing.into(),
                            before,
                            "(removed)".into(),
                            "removed call",
                            Check::None,
                        );
                    }
                }
            }
            // `TYPE_CHECKING = False` is only there for tools
            "true" | "false" if n.parent().is_some_and(|p| is_about_setup(self.text(p))) => {}
            "true" | "false" => {
                let (t, f, _) = self.bools();
                let (b, a) = if n.kind() == "true" { (t, f) } else { (f, t) };
                self.add(
                    n,
                    n,
                    a.into(),
                    b.into(),
                    a.into(),
                    "true/false",
                    Check::None,
                );
            }
            _ => {}
        }
        let mut cursor = n.walk();
        let children: Vec<Node> = n.children(&mut cursor).collect();
        for c in children {
            self.find(c);
        }
    }

    fn render(&mut self, n: Node) -> String {
        let mut out = String::new();
        let mut pos = n.start_byte();
        let mut cursor = n.walk();
        let mut sides = vec![]; // for operators: the code on each side
        for c in n.children(&mut cursor) {
            let code = self.render(c);
            out.push_str(&self.src[pos..c.start_byte()]);
            out.push_str(&code);
            if c.is_named() && !c.kind().contains("comment") {
                sides.push(code);
            }
            pos = c.end_byte();
        }
        out.push_str(&self.src[pos..n.end_byte()]);
        let js = self.lang.is_js();
        let edits = self.edits.remove(&n.id()).unwrap_or_default();
        // The helpers work out both answers themselves, so they need each side on its own
        if let Some((id, old, new)) = edits.iter().find_map(|e| match &e.check {
            Check::Operator(old, new) => Some((e.id, old, new)),
            _ => None,
        }) {
            let [left, right] = &sides[..] else {
                unreachable!("an operator has two sides")
            };
            out = format!("__mb__.op({id}, \"{old}\", \"{new}\", {left}, {right})");
        }
        let checks: Vec<_> = edits
            .iter()
            .filter_map(|e| match &e.check {
                Check::Is(v) => Some((e.id, "is", v.to_lowercase())),
                Check::CountsAs(v) => Some((e.id, "counts as", v.to_string())),
                Check::Logic(and) => Some((e.id, "logic", and.to_string())),
                Check::None | Check::Operator(..) => None,
            })
            .collect();
        if let Some(first) = checks.first() {
            let key = first.0;
            // In brackets, because `return a, b` would otherwise turn into two arguments
            out = format!("__mb__.see({key}, ({out}))");
            self.checks.insert(key, checks);
        }
        for Edit { id, code, check } in &edits {
            if matches!(check, Check::Operator(..)) {
                continue;
            }
            out = if js {
                format!("(__mb__({id}) ? {code} : ({out}))")
            } else {
                format!("({code} if __mb__({id}) else ({out}))")
            };
        }
        if self.loops.contains(&n.id()) {
            out = if js {
                format!("(__mb__.loop(), ({out}))")
            } else {
                format!("(__mb__.loop() or ({out}))")
            };
        }
        // Without semicolons, a line that now starts with "(" would join the line above
        if js
            && n.kind() == "expression_statement"
            && out.starts_with('(')
            && !self.text(n).starts_with('(')
        {
            let body = out.trim_end_matches(';');
            let semi = &out[body.len()..];
            out = format!("void ({body}){semi}");
        }
        // The root node leaves out blank space at the start of the file
        if n.parent().is_none() {
            out = format!(
                "{}{}{}",
                &self.src[..n.start_byte()],
                out,
                &self.src[n.end_byte()..]
            );
        }
        out
    }
}

/// Small changes to a search pattern that keep it valid: (position, old, new), at most four
fn pattern_breaks(pattern: &str) -> Vec<(usize, &'static str, &'static str)> {
    let mut found = vec![];
    let mut chars = pattern.char_indices().peekable();
    let (mut in_set, mut after_part) = (false, false);
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|n| n.1);
        let part = !matches!(c, '^' | '$' | '|' | '(' | '+' | '*' | '?' | '{');
        match c {
            '\\' => {
                chars.next();
            }
            ']' if in_set => in_set = false,
            _ if in_set => {}
            '[' => {
                in_set = true;
                if next == Some('^') {
                    chars.next();
                    if chars.peek().is_some_and(|n| n.1 != ']') {
                        found.push((at, "[^", "["));
                    }
                }
            }
            '^' => found.push((at, "^", "")),
            '$' => found.push((at, "$", "")),
            '+' if after_part => found.push((at, "+", "*")),
            '*' if after_part => found.push((at, "*", "+")),
            _ => {}
        }
        after_part = part;
    }
    found.truncate(4);
    found
}

/// Code about the Python version, the system or the type checker, which tests can't vary
fn is_about_setup(text: &str) -> bool {
    [
        "TYPE_CHECKING",
        "__name__",
        "sys.version_info",
        "sys.platform",
    ]
    .iter()
    .any(|w| text.contains(w))
}

fn is_noise_call(text: &str) -> bool {
    const NOISE: &[&str] = &[
        "console.",
        "print(",
        "logger.",
        "logging.",
        "log.",
        "debug(",
        "super(",
        "super.",
        "warnings.warn(",
    ];
    NOISE.iter().any(|p| text.starts_with(p))
}

fn shorten(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 60 {
        one.chars().take(57).collect::<String>() + "..."
    } else {
        one
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, lang: Lang) -> (String, Vec<Mutant>) {
        let b = instrument(src, lang, "f", None, 1).unwrap();
        (b.code, b.mutants)
    }

    #[test]
    fn swaps_a_comparison() {
        let (code, m) = run("const x = a < b", Lang::Ts);
        assert_eq!(code, r#"const x = __mb__.op(1, "<", "<=", a, b)"#);
        assert_eq!((m[0].before.as_str(), m[0].after.as_str()), ("<", "<="));
    }

    #[test]
    fn python_uses_its_own_syntax() {
        let (code, _) = run("x = a and b\n", Lang::Python);
        assert_eq!(code, "x = ((a or b) if __mb__(1) else (a and b))\n");
    }

    #[test]
    fn a_line_without_semicolon_stays_separate() {
        let (code, _) = run("foo()\nbar()\n", Lang::Ts);
        assert!(code.starts_with("void ((__mb__(1)"), "{code}");
        assert!(code.contains("\nvoid ((__mb__(2)"), "{code}");
    }

    #[test]
    fn takes_out_one_part_of_a_condition() {
        let (_, m) = run("if (a === 1 && b) {}", Lang::Ts);
        let parts: Vec<_> = m.iter().filter(|m| m.kind == "part").collect();
        assert_eq!(parts.len(), 1);
        assert_eq!(
            (parts[0].before.as_str(), parts[0].after.as_str()),
            ("a === 1", "true")
        );
    }

    #[test]
    fn javascript_in_is_not_python_in() {
        let (code, _) = run("x = k in o", Lang::Ts);
        assert!(code.contains("!(k in o)"), "{code}");
    }

    #[test]
    fn only_checks_values_where_that_is_safe() {
        let kinds = |src: &str| {
            let b = instrument(src, Lang::Ts, "f", None, 1).unwrap();
            b.checks
                .into_values()
                .flatten()
                .map(|c| c.1)
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds("if (a) {}"), ["counts as", "counts as"]);
        assert_eq!(kinds("if (queue.pop()) {}"), [""; 0]);
        assert_eq!(kinds("x = a === 1 && b"), ["is"]);
        assert_eq!(kinds("if (a === 1 && b()) {}"), ["counts as"]);
    }

    #[test]
    fn changes_search_patterns_without_breaking_them() {
        assert_eq!(
            pattern_breaks(r"^\+[^a-z+]+(x*)\$$"),
            [(0, "^", ""), (3, "[^", "["), (10, "+", "*"), (13, "*", "+")]
        );
        let (code, m) = run("x = /a+/g", Lang::Ts);
        assert_eq!(code, "x = (__mb__(1) ? /a*/g : (/a+/g))");
        assert_eq!(m[0].kind, "pattern");
        let (_, m) = run(r#"x = re.sub(r"\s+", "+", y)"#, Lang::Python);
        assert_eq!(m.iter().filter(|m| m.kind == "pattern").count(), 1);
    }

    #[test]
    fn two_returned_values_stay_together() {
        let (code, _) = run("def f():\n    return a, b\n", Lang::Python);
        assert!(code.contains("see(1, (a, b))"), "{code}");
    }

    #[test]
    fn counts_characters_not_bytes() {
        let (_, m) = run("x = 'ü'; y = a < b", Lang::Ts);
        assert_eq!((m[0].column, m[0].end_column), (16, 17));
    }

    #[test]
    fn a_call_after_a_condition_is_something_to_do() {
        let (_, m) = run("(a > b && fail('x'), i++)", Lang::Ts);
        assert!(m.iter().any(|m| m.kind == "removed call"), "{m:?}");
        assert!(
            !m.iter()
                .any(|m| m.kind == "part" && m.before.starts_with("fail"))
        );
    }

    #[test]
    fn knows_when_a_difference_can_be_hidden() {
        let hidden = |src: &str, before: &str| {
            let (_, m) = run(src, Lang::Ts);
            m.iter().find(|m| m.before == before).unwrap().hidden
        };
        assert!(hidden("if (a > 5 && b) {}", ">"));
        assert!(!hidden("if (a > 5) {}", ">"));
        assert!(!hidden("if (a > 5 && b) {}", "&&"));
        assert!(!hidden("if (x && y) { z = a > 5 }", ">"));
    }

    #[test]
    fn leaves_types_alone() {
        let (_, m) = run("type A = true; let x: Array<true> = y as true", Lang::Ts);
        assert!(m.is_empty(), "{m:?}");
    }

    #[test]
    fn skips_returns_that_already_return_nothing() {
        let (_, m) = run("function f() { return undefined as T }", Lang::Ts);
        assert!(m.is_empty(), "{m:?}");
    }

    #[test]
    fn only_changed_lines() {
        let lines = HashSet::from([2]);
        let b = instrument("a < b\nc < d\n", Lang::Ts, "f", Some(&lines), 1).unwrap();
        assert_eq!(b.mutants.iter().map(|m| m.line).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn loops_get_a_guard_and_never_become_endless() {
        let (code, m) = run("while i < 3:\n    i += 1\n", Lang::Python);
        assert!(code.contains("__mb__.loop()"), "{code}");
        assert!(m.iter().all(|m| m.after != "True"));
    }

    #[test]
    fn keeps_text_around_the_code() {
        let (code, _) = run("\n\n# note\nx = a < b  # ü\n\n", Lang::Python);
        assert!(
            code.starts_with("\n\n# note\n") && code.ends_with("  # ü\n\n"),
            "{code}"
        );
    }
}
