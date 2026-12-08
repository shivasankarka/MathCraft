//! A one-way importer for Wolfram Language source files (`.wl`, `.m`), written from the language's public
//! documentation. The result is ordinary MathCraft cells. Statements it cannot translate faithfully stay in the
//! output as comments with the reason, and so does everything that depends on them.

mod lexer;
mod parser;
mod translate;

use lexer::{Comment, Tok, Token};
use parser::{Node, Parser};
use std::collections::{HashMap, HashSet};
use translate::{Item, Show, Translator, definitions};

/// Larger inputs are refused.
const MAX_SOURCE: usize = 512 * 1024;
const MAX_STATEMENTS: usize = 5000;

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub markdown: bool,
    pub source: String,
}

/// Something the reader of the result should know.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub line: u32,
    /// The statement was left untranslated (otherwise it was translated, with a difference to be aware of).
    pub skipped: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct Import {
    pub cells: Vec<Cell>,
    pub issues: Vec<Issue>,
    pub statements: usize,
    pub translated: usize,
}

struct Statement {
    first: usize,
    line: u32,
    end_line: u32,
    parsed: Result<(Node, bool), String>,
    /// Names the statement would define or change, known even if it cannot be parsed.
    touched: Vec<String>,
}

/// Names that an unreadable statement seems to assign.
fn assigned_in(tokens: &[Token]) -> Vec<String> {
    const ASSIGN: &[&str] = &["=", ":=", "+=", "-=", "*=", "/=", "++", "--", "^=", "^:=", "/:"];
    let mut out = Vec::new();
    let assigns = tokens.iter().any(|t| matches!(t.tok, Tok::Op(o) if ASSIGN.contains(&o)));
    if assigns && let Some(Tok::Sym(s)) = tokens.first().map(|t| &t.tok) {
        out.push(s.clone());
    }
    for pair in tokens.windows(2) {
        if let [a, b] = pair
            && let (Tok::Sym(s), Tok::Op(o)) = (&a.tok, &b.tok)
            && ASSIGN.contains(o)
        {
            out.push(s.clone());
        }
    }
    out
}

fn touched(node: &Node) -> Vec<String> {
    let mut out: Vec<String> = definitions(node).into_iter().map(|d| d.0).collect();
    if let Some((head, args)) = node.call() {
        if matches!(head, "Clear" | "ClearAll") {
            out.extend(args.iter().filter_map(|a| a.name().map(str::to_string)));
        } else if matches!(head, "AppendTo" | "PrependTo" | "Increment" | "Decrement") {
            out.extend(args.first().and_then(|a| a.name().map(str::to_string)));
        }
    }
    out
}

fn split(tokens: &[Token]) -> Vec<Statement> {
    let mut parser = Parser::new(tokens);
    let mut out = Vec::new();
    while out.len() < MAX_STATEMENTS {
        while tokens.get(parser.pos).is_some_and(|t| t.tok == Tok::Op(";")) {
            parser.pos += 1;
        }
        let first = parser.pos;
        let Some(start) = tokens.get(first) else { break };
        let mut parsed = parser.statement().map(|n| (n, false));
        if parsed.is_ok() {
            if tokens.get(parser.pos).is_some_and(|t| t.tok == Tok::Op(";")) {
                parsed = parsed.map(|(n, _)| (n, true));
                parser.pos += 1;
            } else if tokens.get(parser.pos).is_some_and(|t| !t.newline_before) {
                parsed = Err("input the importer cannot read after an expression".into());
            }
        }
        if parsed.is_err() {
            parser.recover(first);
        }
        let used = tokens.get(first..parser.pos).unwrap_or_default();
        let touched = match &parsed {
            Ok((n, _)) => touched(n),
            Err(_) => assigned_in(used),
        };
        out.push(Statement { first, line: start.line, end_line: used.last().map_or(start.line, |t| t.end_line), parsed, touched });
    }
    out
}

/// A translated statement with the differences to mention, or why it was refused.
type Outcome = Result<(Item, Vec<String>), String>;

/// One pass over the statements. `never` holds names whose definitions failed in an earlier pass, `returns` what
/// the functions gave back in it.
fn translate(statements: &[Statement], reserved: &[&str], never: &HashSet<String>, returns: &HashMap<String, u8>) -> (Translator, Vec<Outcome>) {
    let mut t = Translator::new(reserved);
    let mut function_definitions: HashMap<String, usize> = HashMap::new();
    for s in statements {
        let Ok((node, _)) = &s.parsed else { continue };
        for (name, function) in definitions(node) {
            *t.defined.entry(name.clone()).or_default() += 1;
            if function {
                *function_definitions.entry(name.clone()).or_default() += 1;
                if !translate::plain_definition(node) {
                    t.overloaded.insert(name.clone());
                }
                t.functions.insert(name);
            }
        }
    }
    t.overloaded.extend(function_definitions.into_iter().filter(|f| f.1 > 1).map(|f| f.0));
    t.never = never.clone();
    t.later_returns = returns.clone();
    let results = statements
        .iter()
        .map(|s| {
            let result = match &s.parsed {
                Ok((node, hidden)) => t.statement(node, *hidden, s.line).map(|item| (item, std::mem::take(&mut t.pending.notes).into_iter().collect())),
                Err(e) => Err(e.clone()),
            };
            if result.is_err() {
                for name in &s.touched {
                    // A value refused only because the name served as a symbol earlier leaves those earlier uses right.
                    if !t.used_free.contains_key(name) {
                        t.failed.insert(name.clone());
                    }
                    t.variables.remove(name);
                    t.poisoned.insert(name.clone());
                }
            }
            result
        })
        .collect();
    (t, results)
}

/// Notebook files wrap the code in front-end data: old ones (`.ma`) open with `(*^`, newer ones (`.nb`) are one
/// `Notebook[...]` expression, usually after a content-type comment.
fn is_notebook(source: &str) -> bool {
    let start = source.trim_start();
    start.starts_with("(*^") || start.starts_with("(* Content-type: application/vnd.wolfram") || start.starts_with("Notebook[")
}

/// Translate a Wolfram Language file. `reserved` are the names MathCraft already gives a meaning to.
pub fn import(source: &str, reserved: &[&str]) -> Result<Import, String> {
    if source.len() > MAX_SOURCE {
        return Err(format!("the file is larger than {} KB", MAX_SOURCE / 1024));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if is_notebook(source) {
        return Err(
            "this is a Mathematica notebook file, which cannot be imported; save it from Mathematica as a package (.wl or .m) and import that".to_string()
        );
    }
    let (tokens, comments) = lexer::lex(source);
    let statements = split(&tokens);
    if statements.len() >= MAX_STATEMENTS {
        return Err(format!("the file has more than {MAX_STATEMENTS} statements"));
    }
    // A statement may rely on what a definition further down turns out to be (refused, or a function giving a list);
    // repeat until nothing new is learnt.
    let mut never = HashSet::new();
    let mut returns = HashMap::new();
    let (mut translator, mut results) = translate(&statements, reserved, &never, &returns);
    // A statement that fails on its own keeps that reason; later passes would only say that it depends on a failure.
    let own: Vec<Option<String>> = results.iter().map(|r| r.as_ref().err().cloned()).collect();
    for _ in 0..statements.len().min(50) {
        let before = never.len();
        never.extend(translator.failed.iter().filter(|n| !translator.variables.contains_key(*n) && !translator.returns.contains_key(*n)).cloned());
        let mut learnt = never.len() != before;
        for (name, depth) in &translator.returns {
            if *depth > returns.get(name).copied().unwrap_or(0) {
                returns.insert(name.clone(), (*depth).min(8));
                learnt = true;
            }
        }
        if !learnt {
            break;
        }
        (translator, results) = translate(&statements, reserved, &never, &returns);
    }
    for (result, reason) in results.iter_mut().zip(own) {
        if let (Err(message), Some(reason)) = (result, reason) {
            *message = reason;
        }
    }
    Ok(assemble(source, &statements, &comments, &translator, results))
}

enum Unit {
    Text(String),
    Code { comments: Vec<String>, item: Item, blank_before: bool },
}

/// Comment lines must never look like a `# %%` cell marker.
fn commented(prefix: &str, line: &str) -> String {
    let guard = if line.trim_start().starts_with('%') { "| " } else { "" };
    format!("{prefix}{guard}{line}").trim_end().to_string()
}

fn heading(style: &str) -> Option<usize> {
    let name = style.trim().strip_prefix("::")?.split(':').next()?;
    Some(match name {
        "Title" | "Chapter" => 1,
        "Section" => 2,
        "Subsection" => 3,
        "Subsubsection" => 4,
        "Text" => 0,
        _ => return None,
    })
}

fn assemble(source: &str, statements: &[Statement], comments: &[Comment], translator: &Translator, results: Vec<Outcome>) -> Import {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Import { statements: statements.len(), ..Import::default() };
    let mut units: Vec<Unit> = Vec::new();
    let mut waiting: Vec<String> = Vec::new();
    let mut style: Option<usize> = None;
    let mut next_comment = 0;
    let mut previous_end = 0u32;
    let mut take_comments = |upto: usize, units: &mut Vec<Unit>, waiting: &mut Vec<String>| -> Option<u32> {
        let mut first_line = None;
        while let Some(c) = comments.get(next_comment).filter(|c| c.before <= upto) {
            next_comment += 1;
            // Comments inside a statement go with the output of the next one.
            first_line.get_or_insert(c.line);
            let text = c.text.trim();
            if text.starts_with("::") {
                style = heading(text);
            } else if let Some(level) = style.take() {
                let marks = if level == 0 { String::new() } else { format!("{} ", "#".repeat(level)) };
                units.push(Unit::Text(format!("{marks}{}", text.lines().map(str::trim).collect::<Vec<_>>().join("\n"))));
            } else {
                waiting.extend(text.lines().map(|l| commented("# ", l.trim())));
            }
        }
        first_line
    };
    for (s, result) in statements.iter().zip(results) {
        let comment_line = take_comments(s.first, &mut units, &mut waiting);
        let start = comment_line.map_or(s.line, |l| l.min(s.line));
        let blank_before = start > previous_end.saturating_add(1);
        previous_end = s.end_line;
        let item = match result {
            Ok((item, notes)) => {
                out.translated += 1;
                out.issues.extend(notes.into_iter().map(|message| Issue { line: s.line, skipped: false, message }));
                item
            }
            Err(message) => {
                let mut kept = vec![format!("# not translated (line {}): {message}", s.line)];
                let from = (s.line as usize).saturating_sub(1);
                let count = (s.end_line.saturating_sub(s.line) as usize).saturating_add(1);
                kept.extend(lines.iter().skip(from).take(count).map(|l| commented("#     ", l)));
                out.issues.push(Issue { line: s.line, skipped: true, message });
                Item { lines: kept, ..Item::default() }
            }
        };
        units.push(Unit::Code { comments: std::mem::take(&mut waiting), item, blank_before });
    }
    take_comments(usize::MAX, &mut units, &mut waiting);
    if !waiting.is_empty() {
        units.push(Unit::Code { comments: waiting, item: Item::default(), blank_before: true });
    }

    out.cells.push(Cell { markdown: true, source: summary(&out) });
    let mut setup: Vec<String> =
        translator.unknown_functions.iter().map(|f| (f, translator.renamed.get(f).unwrap_or(f))).map(|(w, p)| format!("{p} = symbols(\"{w}\")")).collect();
    if !setup.is_empty() {
        setup.insert(0, "# functions the file uses without defining them".into());
        out.cells.push(Cell { markdown: false, source: setup.join("\n") });
    }
    out.cells.extend(cells(units));
    out
}

fn summary(import: &Import) -> String {
    let mut text = format!("Imported from a Mathematica file: {} of {} statements translated.", import.translated, import.statements);
    if import.translated < import.statements {
        text.push_str(" The others are kept as comments; search for `not translated`.");
    }
    let mut notes: Vec<&str> = import.issues.iter().filter(|i| !i.skipped).map(|i| i.message.as_str()).collect();
    notes.sort_unstable();
    notes.dedup();
    if !notes.is_empty() {
        text.push_str("\n\nDifferences to keep in mind:\n");
        text.push_str(&notes.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n"));
    }
    text
}

/// Group statements into cells: a cell ends after something it shows or at a blank line, and all definitions of one
/// name share a cell, because a notebook name has one defining cell.
fn cells(units: Vec<Unit>) -> Vec<Cell> {
    let mut groups: Vec<Vec<Unit>> = Vec::new();
    let mut open = false;
    for unit in units {
        let (starts, ends) = match &unit {
            Unit::Text(_) => (true, true),
            Unit::Code { item, blank_before, .. } => (*blank_before, matches!(item.show, Show::Value(_))),
        };
        match groups.last_mut() {
            Some(group) if open && !starts => group.push(unit),
            _ => groups.push(vec![unit]),
        }
        open = !ends;
    }
    let mut span: HashMap<&str, (usize, usize)> = HashMap::new();
    for (i, group) in groups.iter().enumerate() {
        for unit in group {
            if let Unit::Code { item, .. } = unit {
                for name in &item.defines {
                    let entry = span.entry(name).or_insert((i, i));
                    entry.1 = i;
                }
            }
        }
    }
    // A `:=` definition that reads such a name belongs in the same cell, or the two cells would need each other.
    let shared: Vec<&str> = span.iter().filter(|(_, (first, last))| first < last).map(|(name, _)| *name).collect();
    for name in shared {
        for (i, group) in groups.iter().enumerate() {
            let reads = group.iter().any(|u| matches!(u, Unit::Code { item, .. } if item.reads_later.iter().any(|r| r == name)));
            if reads && let Some(entry) = span.get_mut(name) {
                *entry = (entry.0.min(i), entry.1.max(i));
            }
        }
    }
    let mut joins = vec![false; groups.len()];
    for (first, last) in span.values() {
        for flag in joins.iter_mut().take(*last + 1).skip(first + 1) {
            *flag = true;
        }
    }
    let mut merged: Vec<Vec<Unit>> = Vec::new();
    for (group, join) in groups.into_iter().zip(joins) {
        match merged.last_mut() {
            Some(m) if join => m.extend(group),
            _ => merged.push(group),
        }
    }
    merged.into_iter().filter_map(render).collect()
}

fn render(units: Vec<Unit>) -> Option<Cell> {
    if let [Unit::Text(text)] = units.as_slice() {
        let source = text.lines().map(|l| if l.starts_with('%') { format!("| {l}") } else { l.to_string() }).collect::<Vec<_>>().join("\n");
        return Some(Cell { markdown: true, source });
    }
    let count = units.len();
    let mut lines = Vec::new();
    for (i, unit) in units.into_iter().enumerate() {
        let last = i + 1 == count;
        match unit {
            Unit::Text(text) => lines.extend(text.lines().map(|l| commented("# ", l))),
            Unit::Code { comments, item, .. } => {
                lines.extend(comments);
                lines.extend(item.lines);
                match item.show {
                    Show::Nothing => {}
                    Show::Value(code) if last => lines.push(code),
                    // Only the last expression of a cell is displayed; earlier ones are printed.
                    Show::Value(code) if code.starts_with("plot(") => lines.push(code),
                    Show::Value(code) => lines.push(format!("print({code})")),
                    Show::Hidden(code) if last => lines.push(format!("_ = {code}")),
                    Show::Hidden(code) => lines.push(code),
                }
            }
        }
    }
    (!lines.is_empty()).then(|| Cell { markdown: false, source: lines.join("\n") })
}

#[cfg(test)]
mod tests;
