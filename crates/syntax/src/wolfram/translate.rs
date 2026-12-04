//! Statements and expressions from Wolfram trees to MathCraft source. The rule throughout is not to guess: anything
//! whose meaning would change is refused with a reason, and so is everything that depends on what was refused.

use super::parser::{Kind, Node};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

mod builtins;
mod statement;

pub use statement::{Item, Show, definitions, plain_definition};

/// Python binding strengths of the emitted code, loosest first.
mod prec {
    pub const LOOSE: u8 = 1;
    pub const OR: u8 = 3;
    pub const AND: u8 = 4;
    pub const NOT: u8 = 5;
    pub const COMPARE: u8 = 6;
    pub const ADD: u8 = 8;
    pub const MUL: u8 = 9;
    pub const NEG: u8 = 10;
    pub const POW: u8 = 11;
    pub const ATOM: u8 = 12;
}

const KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for",
    "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "match",
    "case", "type", "pi", "E", "I", "oo",
];

/// Single capital letters that the Wolfram Language reserves.
const PROTECTED_LETTERS: &[&str] = &["C", "D", "E", "I", "K", "N", "O"];

/// A bound name: (Wolfram name, code, list depth).
type Local = (String, String, u8);

/// Translated code for an expression.
#[derive(Debug, Clone)]
pub struct Code {
    pub text: String,
    prec: u8,
    /// How deeply it is known to be a list: 0 for a number or expression (or unknown), 1 for a list, 2 for a table.
    pub depth: u8,
    /// For a function passed around as a value: the list depth of what it returns.
    gives: u8,
    /// Set for the values `Solve` returns for one unknown: the unknown's name in MathCraft.
    pub solves: Option<String>,
}

impl Code {
    fn new(text: impl Into<String>, prec: u8) -> Code {
        Code { text: text.into(), prec, depth: 0, gives: 0, solves: None }
    }

    pub fn atom(text: impl Into<String>) -> Code {
        Code::new(text, prec::ATOM)
    }

    fn list(mut self, depth: u8) -> Code {
        self.depth = depth;
        self
    }

    /// The text, in parentheses if it binds looser than `min`.
    fn at(&self, min: u8) -> String {
        if self.prec < min { format!("({})", self.text) } else { self.text.clone() }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Variable {
    pub depth: u8,
    /// Wolfram names that appear in its definition, directly or through other variables.
    pub mentions: BTreeSet<String>,
    pub solves: Option<String>,
}

/// What is known about the file while its statements are translated in order.
#[derive(Default)]
pub struct Translator {
    reserved: HashSet<String>,
    /// How often each name is defined anywhere in the file.
    pub defined: HashMap<String, usize>,
    /// Names defined with `name[...] =` anywhere.
    pub functions: HashSet<String>,
    /// Functions with several definitions, which would need pattern dispatch.
    pub overloaded: HashSet<String>,
    pub variables: HashMap<String, Variable>,
    /// Translated functions and the list depth of what they return.
    pub returns: HashMap<String, u8>,
    /// What each function returned in an earlier pass, for uses above its definition.
    pub later_returns: HashMap<String, u8>,
    /// The deepest list among the expressions translated since this was last reset.
    deepest: u8,
    /// Names whose latest definition was not translated.
    pub poisoned: HashSet<String>,
    /// Names with a definition that failed in this pass, and those that never got one in an earlier pass.
    pub failed: HashSet<String>,
    pub never: HashSet<String>,
    /// Translated functions and the names their bodies mention.
    pub bodies: HashMap<String, BTreeSet<String>>,
    /// Names already used as plain symbols, with the line of the first such use.
    pub used_free: HashMap<String, u32>,
    /// Undefined functions that need `name = symbols('name')`.
    pub unknown_functions: BTreeSet<String>,
    pub renamed: BTreeMap<String, String>,
    /// Names bound by an enclosing function, table or pure function.
    locals: Vec<Local>,
    slots: Vec<String>,
    /// Per statement, committed only if it translates.
    pub pending: Pending,
}

#[derive(Default)]
pub struct Pending {
    pub free: BTreeSet<String>,
    pub mentions: BTreeSet<String>,
    pub notes: BTreeSet<String>,
    pub unknown: BTreeSet<String>,
}

type R<T = Code> = Result<T, String>;

fn depends(name: &str) -> String {
    format!("it depends on `{name}`, which was not translated")
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn integer(text: &str) -> String {
    let t = text.trim_start_matches('0');
    if t.is_empty() { "0".into() } else { t.into() }
}

fn real(text: &str) -> String {
    let (mantissa, exponent) = match text.split_once('e') {
        Some((m, e)) => (m, Some(e)),
        None => (text, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut out = format!("{}.{}", integer(whole), if fraction.is_empty() { "0" } else { fraction });
    if let Some(e) = exponent {
        out.push('e');
        out.push_str(e);
    }
    out
}

/// A literal integer, with its sign.
fn literal_int(n: &Node) -> Option<i64> {
    match &n.kind {
        Kind::Int(s) => s.parse().ok(),
        _ => match n.args_of("Minus") {
            Some([x]) => literal_int(x).and_then(i64::checked_neg),
            _ => None,
        },
    }
}

impl Translator {
    pub fn new(reserved: &[&str]) -> Self {
        Translator { reserved: reserved.iter().chain(KEYWORDS).map(|s| (*s).to_string()).collect(), ..Translator::default() }
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.pending.notes.insert(text.into());
    }

    /// The MathCraft spelling of a user's name. Wolfram names cannot contain `_`, so the suffix cannot collide.
    pub fn user_name(&mut self, name: &str) -> String {
        if !self.reserved.contains(name) {
            return name.to_string();
        }
        let new = format!("{name}_w");
        self.renamed.insert(name.to_string(), new.clone());
        new
    }

    fn local(&self, name: &str) -> Option<Code> {
        self.locals.iter().rev().find(|l| l.0 == name).map(|l| Code::atom(l.1.clone()).list(l.2))
    }

    fn with_locals<T>(&mut self, add: Vec<Local>, f: impl FnOnce(&mut Self) -> T) -> T {
        let mark = self.locals.len();
        self.locals.extend(add);
        let out = f(self);
        self.locals.truncate(mark);
        out
    }

    /// May this name stand for itself, as an undefined symbol?
    fn may_be_symbol(&self, name: &str) -> bool {
        let mut chars = name.chars();
        let Some(first) = chars.next() else { return false };
        if !first.is_uppercase() || self.defined.contains_key(name) {
            return true;
        }
        // Capitalised names belong to the system, except single letters and Greek capitals.
        (chars.next().is_none() && !PROTECTED_LETTERS.contains(&name))
            || (!first.is_ascii() && chars.next().is_none())
            || ["Gamma", "Delta", "Theta", "Lambda", "Xi", "Sigma", "Phi", "Psi", "Omega"].contains(&name)
    }

    fn returned(&self, name: &str) -> u8 {
        self.returns.get(name).or_else(|| self.later_returns.get(name)).copied().unwrap_or(0)
    }

    /// A symbol used as a value.
    fn symbol(&mut self, name: &str) -> R {
        if let Some(c) = self.local(name) {
            return Ok(c);
        }
        let constant = match name {
            "Pi" => Some("pi"),
            "E" => Some("E"),
            "I" => Some("I"),
            "Infinity" => Some("oo"),
            "True" => Some("True"),
            "False" => Some("False"),
            "Null" => Some("None"),
            _ => None,
        };
        if let Some(c) = constant {
            return Ok(Code::atom(c));
        }
        if name == "Degree" {
            return Ok(Code::new("pi/180", prec::MUL));
        }
        if self.poisoned.contains(name) || (self.never.contains(name) && !self.variables.contains_key(name)) {
            return Err(depends(name));
        }
        if let Some(v) = self.variables.get(name).cloned() {
            self.pending.mentions.insert(name.to_string());
            self.pending.mentions.extend(v.mentions.iter().cloned());
            let mut c = Code::atom(self.user_name(name)).list(v.depth);
            c.solves = v.solves;
            c.gives = self.returned(name);
            return Ok(c);
        }
        if self.functions.contains(name) {
            let mut c = Code::atom(self.user_name(name));
            c.gives = self.returned(name);
            return Ok(c);
        }
        if let Some(f) = builtins::function_value(name) {
            return Ok(Code::atom(f));
        }
        if !self.may_be_symbol(name) {
            return Err(format!("`{name}` is a Wolfram built-in that the importer does not know"));
        }
        self.pending.free.insert(name.to_string());
        self.pending.mentions.insert(name.to_string());
        Ok(Code::atom(self.user_name(name)))
    }

    pub fn expr(&mut self, n: &Node) -> R {
        let before = std::mem::take(&mut self.deepest);
        let out = self.node(n);
        self.deepest = before.max(out.as_ref().map_or(0, |c| c.depth));
        out
    }

    fn node(&mut self, n: &Node) -> R {
        match &n.kind {
            Kind::Int(s) => Ok(Code::atom(integer(s))),
            Kind::Real(s) => Ok(Code::atom(real(s))),
            Kind::Str(s) => Ok(Code::atom(quote(s))),
            Kind::Sym(s) => self.symbol(s),
            Kind::Pattern { .. } => Err("a pattern outside the arguments of a definition".into()),
            Kind::Slot(k) => self.slot(*k),
            Kind::Node(head, args) => match head.name() {
                Some(h) => self.apply(h, args),
                None => self.apply_expression(head, args),
            },
        }
    }

    fn all(&mut self, args: &[Node]) -> R<Vec<Code>> {
        args.iter().map(|a| self.expr(a)).collect()
    }

    /// An operand of arithmetic. Lists are refused: `2*{1, 2}` would repeat the list instead of doubling it.
    fn number(&mut self, n: &Node, min: u8) -> R<String> {
        let c = self.expr(n)?;
        if c.depth > 0 {
            return Err("arithmetic on a list; how Wolfram lists map to MathCraft is not settled yet".into());
        }
        Ok(c.at(min))
    }

    fn join(&mut self, args: &[Node], op: &str, p: u8) -> R {
        let mut parts = Vec::new();
        for a in args {
            parts.push(self.expr(a)?.at(p.saturating_add(1)));
        }
        Ok(Code::new(parts.join(op), p))
    }

    fn sum(&mut self, args: &[Node]) -> R {
        let mut out = String::new();
        for (i, a) in args.iter().enumerate() {
            match a.args_of("Minus") {
                Some([x]) if i > 0 => {
                    out.push_str(" - ");
                    out.push_str(&self.number(x, prec::MUL)?);
                }
                _ => {
                    if i > 0 {
                        out.push_str(" + ");
                    }
                    out.push_str(&self.number(a, if i == 0 { prec::ADD } else { prec::MUL })?);
                }
            }
        }
        Ok(Code::new(out, prec::ADD))
    }

    fn comparison(&mut self, head: &str, a: &Node, b: &Node) -> R {
        let op = match head {
            "Equal" => "==",
            "Unequal" => "!=",
            "Less" => "<",
            "Greater" => ">",
            "LessEqual" => "<=",
            _ => ">=",
        };
        // `a < b < c` parses as `(a < b) < c`; Python's chain means what Wolfram means.
        let left = match a.call() {
            Some((h @ ("Less" | "Greater" | "LessEqual" | "GreaterEqual" | "Equal"), [x, y])) => self.comparison(h, x, y)?.text,
            _ => self.expr(a)?.at(prec::ADD),
        };
        let right = self.expr(b)?.at(prec::ADD);
        Ok(Code::new(format!("{left} {op} {right}"), prec::COMPARE))
    }

    fn apply(&mut self, head: &str, args: &[Node]) -> R {
        match (head, args) {
            ("Plus", _) => self.sum(args),
            ("Times", _) => {
                let mut parts = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    parts.push(self.number(a, if i == 0 { prec::MUL } else { prec::NEG })?);
                }
                Ok(Code::new(parts.join("*"), prec::MUL))
            }
            ("Divide", [a, b]) => {
                let a = self.number(a, prec::MUL)?;
                let b = self.number(b, prec::NEG)?;
                Ok(Code::new(format!("{a}/{b}"), prec::MUL))
            }
            ("Power", [a, b]) => {
                let base = self.number(a, prec::ATOM)?;
                let exponent = self.number(b, prec::NEG)?;
                Ok(Code::new(format!("{base}**{exponent}"), prec::POW))
            }
            ("Minus", [a]) => {
                let a = self.number(a, prec::NEG)?;
                Ok(Code::new(format!("-{a}"), prec::NEG))
            }
            ("Equal" | "Unequal" | "Less" | "Greater" | "LessEqual" | "GreaterEqual", [a, b]) => self.comparison(head, a, b),
            ("And", _) => self.join(args, " and ", prec::AND),
            ("Or", _) => self.join(args, " or ", prec::OR),
            ("Not", [a]) => {
                let a = self.expr(a)?.at(prec::NOT);
                Ok(Code::new(format!("not {a}"), prec::NOT))
            }
            ("StringJoin", [a, b]) => {
                let a = self.expr(a)?.at(prec::ADD);
                let b = self.expr(b)?.at(prec::MUL);
                Ok(Code::new(format!("{a} + {b}"), prec::ADD))
            }
            ("List", _) => {
                let items = self.all(args)?;
                let depth = items.iter().map(|c| c.depth).max().unwrap_or(0).saturating_add(1);
                Ok(Code::atom(format!("[{}]", items.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(", "))).list(depth))
            }
            ("Factorial", [a]) => {
                let a = self.number(a, prec::LOOSE)?;
                Ok(Code::atom(format!("factorial({a})")))
            }
            ("Function", _) => self.pure(args),
            ("Part", [x, indices @ ..]) => self.part(x, indices),
            ("ReplaceAll", [x, rules]) => self.replace(x, rules),
            ("Dot", [a, b]) => self.dot(a, b),
            ("Map", [f, l]) => self.map(f, l),
            ("Apply", [f, l]) => self.apply_to(f, l),
            ("$Prime", _) => Err("a derivative written f' without an argument".into()),
            ("Set" | "SetDelayed" | "AddTo" | "SubtractFrom" | "TimesBy" | "DivideBy", _) => Err("an assignment inside an expression".into()),
            ("CompoundExpression", _) => Err("several statements inside an expression".into()),
            ("Rule" | "RuleDelayed", _) => Err("a rule outside `/.`".into()),
            ("ReplaceRepeated", _) => Err("repeated replacement `//.`".into()),
            _ => self.call(head, args),
        }
    }

    /// `head[args]` where `head` is a name.
    fn call(&mut self, head: &str, args: &[Node]) -> R {
        let user = self.local(head).is_some() || self.variables.contains_key(head) || self.functions.contains(head) || self.poisoned.contains(head);
        if !user {
            let before = std::mem::take(&mut self.deepest);
            let known = self.builtin(head, args);
            let inside = std::mem::replace(&mut self.deepest, before);
            if let Some(mut code) = known? {
                // These work through lists item by item, so a list going in means a list coming out.
                if builtins::keeps_lists(head) {
                    code.depth = code.depth.max(inside);
                }
                return Ok(code);
            }
            if !self.may_be_symbol(head) {
                return Err(format!("the function `{head}` is not supported"));
            }
        }
        if self.local(head).is_none() && self.never.contains(head) && !self.variables.contains_key(head) && !self.returns.contains_key(head) {
            return Err(depends(head));
        }
        let codes = self.all(args)?;
        let list = codes.iter().any(|c| c.depth > 0);
        let name = if let Some(c) = self.local(head) {
            c.text
        } else if self.poisoned.contains(head) {
            return Err(depends(head));
        } else {
            if user && list {
                return Err(format!("a list passed to `{head}`; how Wolfram lists map to MathCraft is not settled yet"));
            }
            if !user {
                self.pending.unknown.insert(head.to_string());
            }
            self.pending.mentions.insert(head.to_string());
            if let Some(more) = self.variables.get(head).map(|v| &v.mentions).or_else(|| self.bodies.get(head)) {
                let more: Vec<String> = more.iter().cloned().collect();
                self.pending.mentions.extend(more);
            }
            self.user_name(head)
        };
        let texts: Vec<&str> = codes.iter().map(|c| c.text.as_str()).collect();
        let depth = self.returned(head);
        Ok(Code::atom(format!("{name}({})", texts.join(", "))).list(depth))
    }

    /// `expr[args]` where the head is itself an expression: a pure function or a derivative.
    fn apply_expression(&mut self, head: &Node, args: &[Node]) -> R {
        if let Some(("$Prime", [f, order])) = head.call() {
            return self.derivative_of(f, order, args);
        }
        if head.args_of("Function").is_none() {
            return Err("applying the result of an expression as a function".into());
        }
        let function = self.expr(head)?;
        let f = function.at(prec::ATOM);
        let codes = self.all(args)?;
        if codes.iter().any(|c| c.depth > 0) {
            return Err("a list passed to a pure function; how Wolfram lists map to MathCraft is not settled yet".into());
        }
        Ok(Code::atom(format!("{f}({})", codes.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(", "))).list(function.gives))
    }

    /// `f'[a]`.
    fn derivative_of(&mut self, f: &Node, order: &Node, args: &[Node]) -> R {
        let (Some(name), [at]) = (f.name(), args) else { return Err("this form of derivative".into()) };
        if !self.functions.contains(name) {
            return Err(format!("the derivative of `{name}`, which has no definition in this file"));
        }
        if self.poisoned.contains(name) {
            return Err(depends(name));
        }
        let order = literal_int(order).unwrap_or(1);
        let f = self.user_name(name);
        let times = if order == 1 { String::new() } else { format!(", {order}") };
        let a = self.number(at, prec::LOOSE)?;
        self.pending.mentions.insert(name.to_string());
        // At a plain symbol this is the derivative; elsewhere differentiate first, then substitute.
        let plain = at.name().is_some_and(|s| !self.variables.contains_key(s) && self.may_be_symbol(s) && s != "E" && s != "I" && s != "Pi");
        if plain && self.local(at.name().unwrap_or_default()).is_none() {
            return Ok(Code::atom(format!("diff({f}({a}), {a}{times})")));
        }
        let t = "symbols(\"t_w\")";
        Ok(Code::atom(format!("subs(diff({f}({t}), {t}{times}), {t}, {a})")))
    }

    fn slot(&mut self, k: u32) -> R {
        let Some(prefix) = self.slots.last() else { return Err("a # outside a pure function".into()) };
        Ok(Code::atom(format!("{prefix}{k}")))
    }

    fn pure(&mut self, args: &[Node]) -> R {
        match args {
            [body] => {
                let used = highest_slot(body);
                if used > 9 {
                    return Err("a pure function with more than nine arguments".into());
                }
                let prefix = format!("slot_{}_", self.slots.len());
                let params: Vec<String> = (1..=used.max(1)).map(|k| format!("{prefix}{k}")).collect();
                self.slots.push(prefix);
                let body = self.expr(body);
                self.slots.pop();
                Ok(lambda(&params, &body?))
            }
            [vars, body] => {
                let names: Vec<&Node> = match vars.args_of("List") {
                    Some(l) => l.iter().collect(),
                    None => vec![vars],
                };
                let mut locals = Vec::new();
                for v in names {
                    let name = v.name().ok_or("the parameters of Function must be names")?;
                    locals.push((name.to_string(), self.user_name(name), 0));
                }
                let params: Vec<String> = locals.iter().map(|l| l.1.clone()).collect();
                let body = self.with_locals(locals, |t| t.expr(body))?;
                Ok(lambda(&params, &body))
            }
            _ => Err("this form of Function".into()),
        }
    }

    /// `x[[i, j]]`: Wolfram counts from 1, MathCraft from 0.
    fn part(&mut self, x: &Node, indices: &[Node]) -> R {
        let base = self.expr(x)?;
        let mut text = base.at(prec::ATOM);
        let mut depth = base.depth;
        for i in indices {
            let k = literal_int(i).ok_or("a part index that is not a literal integer")?;
            let k = match k {
                0 => return Err("part 0 (the head of an expression)".into()),
                k if k > 0 => k - 1,
                k => k,
            };
            if depth == 0 {
                return Err("a part of something that is not known to be a list".into());
            }
            text.push_str(&format!("[{k}]"));
            depth -= 1;
        }
        Ok(Code::atom(text).list(depth))
    }

    /// `x /. rules`.
    fn replace(&mut self, x: &Node, rules: &Node) -> R {
        let literal: Option<Vec<&Node>> = match rules.call() {
            Some(("Rule", _)) => Some(vec![rules]),
            Some(("List", l)) if !l.is_empty() && l.iter().all(|r| r.args_of("Rule").is_some()) => Some(l.iter().collect()),
            _ => None,
        };
        if let Some(list) = literal {
            let target = self.expr(x)?.at(prec::LOOSE);
            let mut pairs = Vec::new();
            for r in &list {
                let Some([from, to]) = r.args_of("Rule") else { return Err("this kind of rule".into()) };
                if from.name().is_none() {
                    return Err("a rule whose left side is not a name".into());
                }
                pairs.push((self.expr(from)?.at(prec::ADD), self.expr(to)?.at(prec::ADD)));
            }
            let depth = std::mem::take(&mut self.deepest);
            return Ok(Code::atom(match pairs.as_slice() {
                [(a, b)] => format!("subs({target}, {a}, {b})"),
                _ => format!("subs({target}, [{}])", pairs.iter().map(|(a, b)| format!("{a} == {b}")).collect::<Vec<_>>().join(", ")),
            })
            .list(depth));
        }
        // The other common right side is what Solve returned, directly, by name, or one of its entries.
        let (source, index) = match rules.args_of("Part") {
            Some([s, i]) => (s, Some(literal_int(i).filter(|k| *k > 0).ok_or("a part index that is not a positive literal integer")?)),
            _ => (rules, None),
        };
        let solved = self.expr(source)?;
        let Some(unknown) = solved.solves.clone() else { return Err("`/.` with something other than rules or the result of Solve for one unknown".into()) };
        let values = solved.at(prec::ATOM);
        let one = index.map(|k| format!("{values}[{}]", k - 1));
        let same = x.name().is_some_and(|n| self.local(n).is_none() && !self.variables.contains_key(n) && self.user_name(n) == unknown);
        if same {
            return Ok(match one {
                Some(v) => Code::atom(v),
                None => Code::atom(values).list(1),
            });
        }
        let target = self.expr(x)?;
        if target.depth > 0 {
            return Err("replacing inside a list with the result of Solve".into());
        }
        let target = target.at(prec::LOOSE);
        Ok(match one {
            Some(v) => Code::atom(format!("subs({target}, {unknown}, {v})")),
            None => Code::atom(format!("[subs({target}, {unknown}, root_w) for root_w in {values}]")).list(1),
        })
    }

    /// An argument of a matrix operation, written as an array so that `@` and the like apply.
    fn array(&mut self, n: &Node) -> R<String> {
        let c = self.expr(n)?;
        Ok(match c.depth {
            0 => c.at(prec::ATOM),
            1 => format!("vec({})", c.text),
            _ => format!("matrix({})", c.text),
        })
    }

    fn dot(&mut self, a: &Node, b: &Node) -> R {
        let a = self.array(a)?;
        let b = self.array(b)?;
        Ok(Code::new(format!("{a} @ {b}"), prec::MUL))
    }

    fn map(&mut self, f: &Node, l: &Node) -> R {
        let list = self.expr(l)?;
        let own = f.name().is_none_or(|n| builtins::function_value(n).is_none());
        if own && list.depth > 1 {
            return Err("mapping your own function over a list of lists; how Wolfram lists map to MathCraft is not settled yet".into());
        }
        let function = self.expr(f)?;
        let depth = list.depth.max(1).saturating_add(function.gives);
        Ok(Code::atom(format!("[{}(item_w) for item_w in {}]", function.at(prec::ATOM), list.at(prec::OR))).list(depth))
    }

    fn apply_to(&mut self, f: &Node, l: &Node) -> R {
        let list = self.expr(l)?;
        let name = match f.name() {
            Some("Plus") => "sum",
            Some("Times") => "prod",
            _ => return Err("`@@` with anything but Plus or Times".into()),
        };
        if list.depth > 1 {
            return Err("adding or multiplying a list of lists".into());
        }
        Ok(Code::atom(format!("{name}({})", list.text)))
    }
}

fn lambda(params: &[String], body: &Code) -> Code {
    let mut code = Code::new(format!("lambda {}: {}", params.join(", "), body.at(prec::LOOSE)), 0);
    code.gives = body.depth;
    code
}

fn highest_slot(n: &Node) -> u32 {
    match &n.kind {
        Kind::Slot(k) => *k,
        // An inner pure function owns its slots.
        Kind::Node(_, args) if n.args_of("Function").is_some_and(|a| a.len() == 1) && !args.is_empty() => 0,
        Kind::Node(h, args) => args.iter().map(highest_slot).chain([highest_slot(h)]).max().unwrap_or(0),
        _ => 0,
    }
}
