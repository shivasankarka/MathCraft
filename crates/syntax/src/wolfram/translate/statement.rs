//! Top-level statements: definitions, loops, printing and plain expressions.

use super::{Code, R, Translator, Variable, prec};
use crate::wolfram::parser::{Kind, Node};
use std::collections::BTreeSet;

/// What a statement shows after it ran.
#[derive(Debug, Clone, Default)]
pub enum Show {
    #[default]
    Nothing,
    /// An expression whose value the file displays.
    Value(String),
    /// An expression ending in `;`: evaluated, not displayed.
    Hidden(String),
}

#[derive(Debug, Clone, Default)]
pub struct Item {
    pub lines: Vec<String>,
    pub show: Show,
    /// Wolfram names this statement defines.
    pub defines: Vec<String>,
    /// For `:=`, the names the definition will read whenever it is used.
    pub reads_later: Vec<String>,
}

/// The names a statement defines, and whether as a function.
pub fn definitions(n: &Node) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    collect(n, &mut out);
    out
}

fn collect(n: &Node, out: &mut Vec<(String, bool)>) {
    match n.call() {
        Some(("Set" | "SetDelayed" | "AddTo" | "SubtractFrom" | "TimesBy" | "DivideBy", [lhs, _])) => target(lhs, out),
        Some(("CompoundExpression", parts)) => parts.iter().for_each(|p| collect(p, out)),
        Some(("Do", [body, ..])) => collect(body, out),
        _ => {}
    }
}

fn target(lhs: &Node, out: &mut Vec<(String, bool)>) {
    match &lhs.kind {
        Kind::Sym(s) => out.push((s.clone(), false)),
        Kind::Node(h, args) => match h.name() {
            Some("List") => args.iter().for_each(|a| target(a, out)),
            Some("Part") => {
                if let Some(first) = args.first() {
                    target(first, out);
                }
            }
            Some(f) => out.push((f.to_string(), true)),
            None => target(h, out),
        },
        _ => {}
    }
}

/// Is this a function definition the importer can express: every argument a plain `name_`?
pub fn plain_definition(n: &Node) -> bool {
    match n.call() {
        Some(("Set" | "SetDelayed", [lhs, _])) => match &lhs.kind {
            Kind::Node(_, args) => args.iter().all(|a| matches!(&a.kind, Kind::Pattern { name, plain: true } if !name.is_empty())),
            _ => true,
        },
        _ => true,
    }
}

fn assignment_operator(head: &str) -> Option<&'static str> {
    Some(match head {
        "AddTo" => "+=",
        "SubtractFrom" => "-=",
        "TimesBy" => "*=",
        "DivideBy" => "/=",
        _ => return None,
    })
}

fn indent(lines: Vec<String>) -> impl Iterator<Item = String> {
    lines.into_iter().map(|l| format!("    {l}"))
}

impl Translator {
    /// Translate one top-level statement. On success its effects on the translator are kept.
    pub fn statement(&mut self, n: &Node, hidden: bool, line: u32) -> R<Item> {
        self.pending = Default::default();
        let mut delayed = false;
        let mut item = match n.call() {
            Some((head @ ("Set" | "SetDelayed"), [lhs, rhs])) => {
                delayed = head == "SetDelayed";
                match &lhs.kind {
                    Kind::Sym(name) => self.variable(name, rhs, delayed, hidden)?,
                    Kind::Node(f, args) if f.name() == Some("List") => self.several(args, rhs)?,
                    Kind::Node(f, args) => match f.name() {
                        Some("Part") => return Err("assigning to a part of a list".into()),
                        Some(f) => self.function(f, args, rhs, delayed)?,
                        None => return Err("this kind of definition".into()),
                    },
                    _ => return Err("this kind of definition".into()),
                }
            }
            Some((head, [lhs, rhs])) if assignment_operator(head).is_some() => {
                let name = lhs.name().filter(|s| self.variables.contains_key(*s)).ok_or("updating something that has no value yet")?;
                let line = self.update(head, name, rhs)?;
                let py = self.user_name(name);
                let show = if hidden { Show::Nothing } else { Show::Value(py) };
                Item { lines: vec![line], show, defines: vec![name.to_string()], ..Item::default() }
            }
            Some(("Do", [body, spec])) => {
                let lines = self.do_loop(body, spec, false)?;
                Item { lines, defines: definitions(n).into_iter().map(|d| d.0).collect(), ..Item::default() }
            }
            Some(("Print", _)) => Item { lines: vec![self.expr(n)?.text], ..Item::default() },
            Some(("Clear" | "ClearAll", args)) => {
                if args.iter().any(|a| a.name().is_none_or(|s| self.variables.contains_key(s) || self.returns.contains_key(s))) {
                    return Err("clearing a definition; a notebook name has one definition".into());
                }
                Item::default()
            }
            _ => {
                let code = self.expr(n)?.text;
                Item { show: if hidden { Show::Hidden(code) } else { Show::Value(code) }, ..Item::default() }
            }
        };
        let pending = std::mem::take(&mut self.pending);
        if delayed {
            item.reads_later = pending.mentions.into_iter().collect();
            if let Some(Kind::Sym(f)) = n.call().and_then(|c| c.1.first()).and_then(|lhs| match &lhs.kind {
                Kind::Node(head, _) => Some(&head.kind),
                _ => None,
            }) {
                item.reads_later.extend(self.bodies.get(f).into_iter().flatten().cloned());
            }
        } else {
            for name in pending.free {
                self.used_free.entry(name).or_insert(line);
            }
        }
        // A function called before the file gives the name a value stays an unknown function.
        for name in pending.unknown.iter().filter(|n| self.defined.contains_key(*n)) {
            self.used_free.entry(name.clone()).or_insert(line);
        }
        self.unknown_functions.extend(pending.unknown);
        self.pending.notes = pending.notes;
        for d in &item.defines {
            self.poisoned.remove(d);
        }
        Ok(item)
    }

    /// May `name` be defined here?
    fn check_target(&self, name: &str) -> R<()> {
        let protected =
            super::PROTECTED_LETTERS.contains(&name) || super::builtins::function_value(name).is_some() || matches!(name, "Pi" | "Infinity" | "Degree");
        if protected {
            return Err(format!("`{name}` is protected in the Wolfram Language"));
        }
        if self.functions.contains(name) {
            return Err(format!("`{name}` is defined both as a value and as a function"));
        }
        if let Some(line) = self.used_free.get(name).filter(|_| !self.variables.contains_key(name)) {
            return Err(format!("`{name}` is used as a symbol on line {line}, before it gets this value; a notebook would apply the value there too"));
        }
        Ok(())
    }

    fn variable(&mut self, name: &str, rhs: &Node, delayed: bool, hidden: bool) -> R<Item> {
        self.check_target(name)?;
        let known = self.variables.contains_key(name);
        let code = self.expr(rhs)?;
        if !known && self.pending.mentions.contains(name) {
            return Err(format!("`{name}` is defined in terms of itself"));
        }
        if delayed && let Some(m) = self.pending.mentions.iter().find(|m| self.defined.get(*m).is_some_and(|c| *c > 1)) {
            return Err(format!("`:=` re-reads `{m}`, which changes later; a notebook cell would not"));
        }
        let py = self.user_name(name);
        let function = rhs.args_of("Function").is_some();
        if code.gives > 0 {
            self.returns.insert(name.to_string(), code.gives);
        }
        let mentions = self.pending.mentions.clone();
        self.variables.insert(name.to_string(), Variable { depth: code.depth, mentions, solves: code.solves.clone() });
        let show = if hidden || delayed || function { Show::Nothing } else { Show::Value(py.clone()) };
        Ok(Item { lines: vec![format!("{py} = {}", code.text)], show, defines: vec![name.to_string()], ..Item::default() })
    }

    /// `{a, b} = {1, 2}`.
    fn several(&mut self, targets: &[Node], rhs: &Node) -> R<Item> {
        let values =
            rhs.args_of("List").filter(|v| v.len() == targets.len()).ok_or("assigning several names from something that is not a list of the same length")?;
        let mut names = Vec::new();
        for t in targets {
            let name = t.name().ok_or("assigning to something that is not a name")?;
            self.check_target(name)?;
            names.push(name.to_string());
        }
        let codes = self.all(values)?;
        if names.iter().any(|n| self.pending.mentions.contains(n) && !self.variables.contains_key(n)) {
            return Err("names defined in terms of themselves".into());
        }
        let mentions: BTreeSet<String> = self.pending.mentions.clone();
        let mut left = Vec::new();
        for (name, code) in names.iter().zip(&codes) {
            left.push(self.user_name(name));
            self.variables.insert(name.clone(), Variable { depth: code.depth, mentions: mentions.clone(), solves: code.solves.clone() });
        }
        let right: Vec<&str> = codes.iter().map(|c| c.text.as_str()).collect();
        Ok(Item { lines: vec![format!("{} = {}", left.join(", "), right.join(", "))], defines: names, ..Item::default() })
    }

    /// `x += e` and friends, for a variable or a local.
    fn update(&mut self, head: &str, name: &str, rhs: &Node) -> R<String> {
        let op = assignment_operator(head).ok_or("this assignment")?;
        let target = self.symbol(name)?;
        if target.depth > 0 {
            return Err("arithmetic on a list; how Wolfram lists map to MathCraft is not settled yet".into());
        }
        let value = self.number(rhs, prec::LOOSE)?;
        Ok(format!("{} {op} {value}", target.text))
    }

    fn function(&mut self, name: &str, args: &[Node], rhs: &Node, delayed: bool) -> R<Item> {
        if self.overloaded.contains(name) {
            return Err(format!("`{name}` has several definitions or one for particular values; pattern dispatch is not supported"));
        }
        if super::builtins::function_value(name).is_some() || super::PROTECTED_LETTERS.contains(&name) {
            return Err(format!("`{name}` is protected in the Wolfram Language"));
        }
        let mut params = Vec::new();
        for a in args {
            let Kind::Pattern { name: p, plain: true } = &a.kind else { return Err("arguments other than plain `name_` patterns".into()) };
            if p.is_empty() {
                return Err("an unnamed pattern".into());
            }
            if params.iter().any(|(w, _, _): &(String, String, u8)| w == p) {
                return Err("a repeated pattern name".into());
            }
            params.push((p.clone(), self.user_name(p), 0));
        }
        let py = self.user_name(name);
        let names: Vec<String> = params.iter().map(|p| p.1.clone()).collect();
        let header = format!("def {py}({}):", names.join(", "));
        let mut lines = Vec::new();
        let depth;
        if delayed {
            let (body, d) = self.with_locals(params.clone(), |t| t.body(rhs))?;
            depth = d;
            lines.push(header);
            lines.extend(indent(body));
        } else {
            // `=` evaluates the right side now, with the argument names as they are outside; calls substitute into it.
            let [param] = names.as_slice() else { return Err("`f[x_, y_] = ...` with several arguments; use `:=`".into()) };
            let value = self.expr(rhs)?;
            if value.depth > 0 {
                return Err("`f[x_] = ...` giving a list".into());
            }
            depth = 0;
            lines.push(format!("{py}_rhs = {}", value.text));
            lines.push(header);
            lines.push(format!("    return subs({py}_rhs, symbols(\"{param}\"), {param})"));
        }
        let mut mentions = std::mem::take(&mut self.pending.mentions);
        for (p, _, _) in &params {
            mentions.remove(p);
        }
        self.bodies.insert(name.to_string(), mentions);
        self.returns.insert(name.to_string(), depth);
        Ok(Item { lines, defines: vec![name.to_string()], ..Item::default() })
    }

    /// The lines of a function body and the list depth of its value.
    fn body(&mut self, n: &Node) -> R<(Vec<String>, u8)> {
        match n.call() {
            Some((head @ ("Module" | "With"), [declared, inner])) => {
                let declared = declared.args_of("List").ok_or_else(|| format!("{head} without a list of local names"))?;
                let mark = self.locals.len();
                let out = self.scoped(declared, inner);
                self.locals.truncate(mark);
                out
            }
            _ => self.steps(n),
        }
    }

    fn scoped(&mut self, declared: &[Node], inner: &Node) -> R<(Vec<String>, u8)> {
        let mut lines = Vec::new();
        let mut new: Vec<(String, String, u8)> = Vec::new();
        for d in declared {
            let (name, value) = match d.args_of("Set") {
                Some([n, v]) => (n.name(), Some(v)),
                _ => (d.name(), None),
            };
            let name = name.ok_or("a local that is not a name")?;
            let py = self.user_name(name);
            let mut depth = 0;
            if let Some(v) = value {
                // Initial values see the names outside, not the other locals.
                if new.iter().any(|l| mentions(v, &l.0)) {
                    return Err("a local initialised from another local of the same list".into());
                }
                let code = self.expr(v)?;
                depth = code.depth;
                lines.push(format!("{py} = {}", code.text));
            }
            new.push((name.to_string(), py, depth));
        }
        self.locals.extend(new);
        let (rest, depth) = self.steps(inner)?;
        lines.extend(rest);
        Ok((lines, depth))
    }

    fn steps(&mut self, n: &Node) -> R<(Vec<String>, u8)> {
        let parts: &[Node] = n.args_of("CompoundExpression").unwrap_or(std::slice::from_ref(n));
        let Some((last, before)) = parts.split_last() else { return Err("an empty body".into()) };
        let mut lines = Vec::new();
        for p in before {
            lines.extend(self.step(p)?);
        }
        let value = self.expr(last)?;
        lines.push(format!("return {}", value.text));
        Ok((lines, value.depth))
    }

    /// A statement inside a function body or a loop of one: only locals may change.
    fn step(&mut self, n: &Node) -> R<Vec<String>> {
        match n.call() {
            Some(("Set", [lhs, rhs])) => {
                let name = lhs.name().ok_or("this assignment inside a body")?;
                let at = self.local_index(name)?;
                let code = self.expr(rhs)?;
                let Some(local) = self.locals.get_mut(at) else { return Err("a local that vanished".into()) };
                local.2 = code.depth;
                Ok(vec![format!("{} = {}", local.1, code.text)])
            }
            Some((head, [lhs, rhs])) if assignment_operator(head).is_some() => {
                let name = lhs.name().ok_or("this assignment inside a body")?;
                self.local_index(name)?;
                Ok(vec![self.update(head, name, rhs)?])
            }
            Some(("Do", [body, spec])) => self.do_loop(body, spec, true),
            Some(("Print", _)) => Ok(vec![self.expr(n)?.text]),
            _ => Err("a statement in a body that the importer does not know".into()),
        }
    }

    fn local_index(&self, name: &str) -> R<usize> {
        self.locals.iter().rposition(|l| l.0 == name).ok_or_else(|| format!("a body that changes `{name}`, which is not one of its Module locals"))
    }

    fn do_loop(&mut self, body: &Node, spec: &Node, inside: bool) -> R<Vec<String>> {
        let (mut clause, mut local) = self.comprehension(spec, body)?;
        // A loop variable outside a function would otherwise become a notebook name.
        if !inside && let Some(l) = local.as_mut() {
            let private = format!("_{}", l.1);
            clause = clause.replacen(&format!("for {} in ", l.1), &format!("for {private} in "), 1);
            l.1 = private;
        }
        let parts: Vec<&Node> = match body.args_of("CompoundExpression") {
            Some(p) => p.iter().filter(|p| p.name() != Some("Null")).collect(),
            None => vec![body],
        };
        let inner = self.with_locals(local.into_iter().collect(), |t| {
            let mut lines = Vec::new();
            for p in &parts {
                if inside {
                    lines.extend(t.step(p)?);
                } else {
                    lines.extend(t.global_step(p)?);
                }
            }
            Ok::<_, String>(lines)
        })?;
        let mut lines = vec![format!("{clause}:")];
        lines.extend(indent(inner));
        Ok(lines)
    }

    /// A statement in a top-level loop: it may change variables that already have a value.
    fn global_step(&mut self, n: &Node) -> R<Vec<String>> {
        let existing = |t: &Translator, lhs: &Node| -> R<String> {
            let name = lhs.name().filter(|s| t.local(s).is_none() && t.variables.contains_key(*s));
            name.map(str::to_string).ok_or_else(|| "a loop that assigns a name which has no value before it".to_string())
        };
        match n.call() {
            Some(("Set", [lhs, rhs])) => {
                let name = existing(self, lhs)?;
                let code: Code = self.expr(rhs)?;
                let py = self.user_name(&name);
                let mentions = self.pending.mentions.clone();
                if let Some(v) = self.variables.get_mut(&name) {
                    v.depth = code.depth;
                    v.solves = code.solves.clone();
                    v.mentions.extend(mentions);
                }
                Ok(vec![format!("{py} = {}", code.text)])
            }
            Some((head, [lhs, rhs])) if assignment_operator(head).is_some() => {
                let name = existing(self, lhs)?;
                Ok(vec![self.update(head, &name, rhs)?])
            }
            Some(("Print", _)) => Ok(vec![self.expr(n)?.text]),
            _ => Err("a statement in a loop that the importer does not know".into()),
        }
    }
}

fn mentions(n: &Node, name: &str) -> bool {
    match &n.kind {
        Kind::Sym(s) => s == name,
        Kind::Node(h, args) => mentions(h, name) || args.iter().any(|a| mentions(a, name)),
        _ => false,
    }
}
