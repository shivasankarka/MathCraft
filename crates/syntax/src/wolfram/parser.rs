//! A precedence-climbing parser from tokens to Wolfram-style trees: every operator becomes a head applied to
//! arguments. Precedence follows the order of the table "Operator Input Forms" in the Wolfram Language
//! documentation (reference.wolfram.com/language/tutorial/OperatorInputForms.html).

use super::lexer::{Tok, Token};

/// Deepest tree that is built; the translator recurses over it.
const MAX_DEPTH: u32 = 150;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Int(String),
    Real(String),
    Str(String),
    Sym(String),
    Pattern { name: String, plain: bool },
    Slot(u32),
    Node(Box<Node>, Vec<Node>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: Kind,
    depth: u32,
}

impl Node {
    pub fn leaf(kind: Kind) -> Node {
        Node { kind, depth: 1 }
    }

    pub fn sym(name: &str) -> Node {
        Node::leaf(Kind::Sym(name.to_string()))
    }

    fn apply(head: Node, args: Vec<Node>) -> Result<Node, String> {
        let depth = args.iter().map(|a| a.depth).chain([head.depth]).max().unwrap_or(0).saturating_add(1);
        if depth > MAX_DEPTH {
            return Err("an expression nested too deeply".into());
        }
        Ok(Node { kind: Kind::Node(Box::new(head), args), depth })
    }

    fn op(name: &str, args: Vec<Node>) -> Result<Node, String> {
        Node::apply(Node::sym(name), args)
    }

    /// `head[self, right]`, extending `self` if it already is a `head` (sums and products stay flat, so long ones do
    /// not become deep trees).
    fn join(mut self, head: &str, right: Node) -> Result<Node, String> {
        if let Kind::Node(h, args) = &mut self.kind
            && h.name() == Some(head)
        {
            if right.depth >= MAX_DEPTH {
                return Err("an expression nested too deeply".into());
            }
            self.depth = self.depth.max(right.depth.saturating_add(1));
            args.push(right);
            return Ok(self);
        }
        Node::op(head, vec![self, right])
    }

    /// The name of a symbol.
    pub fn name(&self) -> Option<&str> {
        match &self.kind {
            Kind::Sym(s) => Some(s),
            _ => None,
        }
    }

    /// `(head name, arguments)` of an application of a symbol.
    pub fn call(&self) -> Option<(&str, &[Node])> {
        match &self.kind {
            Kind::Node(h, args) => h.name().map(|n| (n, args.as_slice())),
            _ => None,
        }
    }

    /// The arguments if this is `head[...]`.
    pub fn args_of(&self, head: &str) -> Option<&[Node]> {
        self.call().filter(|(h, _)| *h == head).map(|(_, a)| a)
    }
}

/// Binding powers, loosest first (the documentation's table read from the bottom).
mod bp {
    pub const SEQUENCE: u8 = 10;
    pub const SET: u8 = 20;
    pub const POSTFIX: u8 = 30;
    pub const FUNCTION: u8 = 40;
    pub const REPLACE: u8 = 50;
    pub const RULE: u8 = 60;
    pub const OR: u8 = 70;
    pub const AND: u8 = 80;
    pub const NOT: u8 = 90;
    pub const COMPARE: u8 = 100;
    pub const PLUS: u8 = 110;
    pub const TIMES: u8 = 120;
    pub const DIVIDE: u8 = 130;
    pub const MINUS: u8 = 140;
    pub const DOT: u8 = 150;
    pub const POWER: u8 = 160;
    pub const STRING: u8 = 170;
    pub const FACTORIAL: u8 = 180;
    pub const MAP: u8 = 190;
    pub const APPLICATION: u8 = 200;
    pub const CALL: u8 = 210;
}

enum Assoc {
    Left,
    Right,
}

fn infix(op: &str) -> Option<(u8, Assoc, &'static str)> {
    use Assoc::{Left, Right};
    Some(match op {
        "=" => (bp::SET, Right, "Set"),
        ":=" => (bp::SET, Right, "SetDelayed"),
        "//" => (bp::POSTFIX, Left, "Postfix"),
        "/." => (bp::REPLACE, Left, "ReplaceAll"),
        "->" => (bp::RULE, Right, "Rule"),
        ":>" => (bp::RULE, Right, "RuleDelayed"),
        "||" => (bp::OR, Left, "Or"),
        "&&" => (bp::AND, Left, "And"),
        "==" => (bp::COMPARE, Left, "Equal"),
        "!=" => (bp::COMPARE, Left, "Unequal"),
        "<" => (bp::COMPARE, Left, "Less"),
        ">" => (bp::COMPARE, Left, "Greater"),
        "<=" => (bp::COMPARE, Left, "LessEqual"),
        ">=" => (bp::COMPARE, Left, "GreaterEqual"),
        "+" => (bp::PLUS, Left, "Plus"),
        "-" => (bp::PLUS, Left, "Subtract"),
        "+=" => (bp::SET, Right, "AddTo"),
        "-=" => (bp::SET, Right, "SubtractFrom"),
        "*=" => (bp::SET, Right, "TimesBy"),
        "/=" => (bp::SET, Right, "DivideBy"),
        "*" => (bp::TIMES, Left, "Times"),
        "/" => (bp::DIVIDE, Left, "Divide"),
        "." => (bp::DOT, Left, "Dot"),
        "^" => (bp::POWER, Right, "Power"),
        "<>" => (bp::STRING, Left, "StringJoin"),
        "/@" => (bp::MAP, Right, "Map"),
        "@@" => (bp::MAP, Right, "Apply"),
        "@" => (bp::APPLICATION, Right, "Prefix"),
        _ => return None,
    })
}

pub struct Parser<'a> {
    tokens: &'a [Token],
    pub pos: usize,
    /// Open brackets around the current position; at zero a line break may end the expression.
    open: u32,
    /// Recursion depth of the parser itself.
    nesting: u32,
}

type P = Result<Node, String>;

impl<'a> Parser<'a> {
    pub fn new(tokens: &'a [Token]) -> Self {
        Parser { tokens, pos: 0, open: 0, nesting: 0 }
    }

    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn peek_op(&self) -> Option<&'static str> {
        match self.peek()?.tok {
            Tok::Op(o) => Some(o),
            _ => None,
        }
    }

    fn eat(&mut self, op: &str) -> bool {
        let hit = self.peek_op() == Some(op);
        if hit {
            self.pos = self.pos.saturating_add(1);
        }
        hit
    }

    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.eat(op) { Ok(()) } else { Err(format!("expected `{op}`")) }
    }

    /// True where a line break ends the statement.
    fn line_ends(&self) -> bool {
        self.open == 0 && self.peek().is_none_or(|t| t.newline_before)
    }

    /// One statement, without the `;` that may follow it.
    pub fn statement(&mut self) -> P {
        self.open = 0;
        self.nesting = 0;
        self.expr(bp::SEQUENCE)
    }

    /// Skip to the first token that starts a new line outside every bracket, beginning at `start`.
    pub fn recover(&mut self, start: usize) {
        let mut depth = 0i64;
        let mut i = start;
        while let Some(t) = self.tokens.get(i) {
            if i > start && depth <= 0 && t.newline_before {
                break;
            }
            match t.tok {
                Tok::Op("(" | "[" | "{") => depth = depth.saturating_add(1),
                Tok::Op(")" | "]" | "}") => depth = depth.saturating_sub(1),
                _ => {}
            }
            i = i.saturating_add(1);
        }
        self.pos = i.max(self.pos);
    }

    fn expr(&mut self, min: u8) -> P {
        self.nesting = self.nesting.saturating_add(1);
        if self.nesting > MAX_DEPTH {
            return Err("an expression nested too deeply".into());
        }
        let r = self.climb(min);
        self.nesting = self.nesting.saturating_sub(1);
        r
    }

    fn climb(&mut self, min: u8) -> P {
        let mut left = self.prefix()?;
        loop {
            if self.line_ends() {
                break;
            }
            let Some(token) = self.peek() else { break };
            match &token.tok {
                Tok::Op(op) => {
                    let op = *op;
                    if op == "[" && bp::CALL > min {
                        left = self.bracket(left)?;
                    } else if op == "&" {
                        if bp::FUNCTION <= min {
                            break;
                        }
                        self.pos = self.pos.saturating_add(1);
                        left = Node::op("Function", vec![left])?;
                    } else if op == "!" {
                        if bp::FACTORIAL <= min {
                            break;
                        }
                        self.pos = self.pos.saturating_add(1);
                        if token.adjacent && self.peek().is_some_and(|t| t.adjacent && t.tok == Tok::Op("!")) {
                            return Err("the double factorial !!".into());
                        }
                        left = Node::op("Factorial", vec![left])?;
                    } else if op == "'" {
                        if bp::FACTORIAL <= min {
                            break;
                        }
                        let mut order = 0u32;
                        while self.eat("'") {
                            order = order.saturating_add(1);
                        }
                        left = Node::op("$Prime", vec![left, Node::leaf(Kind::Int(order.to_string()))])?;
                    } else if op == "(" || op == "{" {
                        if bp::TIMES <= min {
                            break;
                        }
                        let right = self.expr(bp::TIMES)?;
                        left = left.join("Times", right)?;
                    } else if let Some((power, assoc, head)) = infix(op) {
                        if power <= min {
                            break;
                        }
                        self.pos = self.pos.saturating_add(1);
                        let right_min = match assoc {
                            Assoc::Left => power,
                            Assoc::Right => power.saturating_sub(1),
                        };
                        let right = self.expr(right_min)?;
                        left = match head {
                            "Prefix" => Node::apply(left, vec![right])?,
                            "Postfix" => Node::apply(right, vec![left])?,
                            "Plus" | "Times" | "And" | "Or" => left.join(head, right)?,
                            "Subtract" => left.join("Plus", Node::op("Minus", vec![right])?)?,
                            _ => Node::op(head, vec![left, right])?,
                        };
                    } else if matches!(op, ")" | "]" | "}" | "," | ";") {
                        break;
                    } else {
                        return Err(format!("the operator `{op}`"));
                    }
                }
                // Two things side by side are a product.
                _ => {
                    if bp::TIMES <= min {
                        break;
                    }
                    let right = self.expr(bp::TIMES)?;
                    left = left.join("Times", right)?;
                }
            }
        }
        Ok(left)
    }

    fn prefix(&mut self) -> P {
        let Some(token) = self.peek() else { return Err("the input ends in the middle of an expression".into()) };
        self.pos = self.pos.saturating_add(1);
        Ok(match &token.tok {
            Tok::Int(s) => Node::leaf(Kind::Int(s.clone())),
            Tok::Real(s) => Node::leaf(Kind::Real(s.clone())),
            Tok::Str(s) => Node::leaf(Kind::Str(s.clone())),
            Tok::Sym(s) => Node::leaf(Kind::Sym(s.clone())),
            Tok::Pattern { name, plain } => Node::leaf(Kind::Pattern { name: name.clone(), plain: *plain }),
            Tok::Slot(n) => Node::leaf(Kind::Slot(*n)),
            Tok::Bad(what) => return Err(what.clone()),
            Tok::Op("(") => {
                self.open = self.open.saturating_add(1);
                let inner = self.sequence()?;
                self.expect(")")?;
                self.open = self.open.saturating_sub(1);
                inner
            }
            Tok::Op("{") => {
                let items = self.items("}")?;
                Node::op("List", items)?
            }
            Tok::Op("-") => {
                let x = self.expr(bp::MINUS)?;
                Node::op("Minus", vec![x])?
            }
            Tok::Op("+") => self.expr(bp::MINUS)?,
            Tok::Op("!") => {
                let x = self.expr(bp::NOT)?;
                Node::op("Not", vec![x])?
            }
            Tok::Op(op) => return Err(format!("the operator `{op}` here")),
        })
    }

    /// `a; b; c` inside brackets; a trailing `;` leaves `Null` as the last part.
    fn sequence(&mut self) -> P {
        let first = self.expr(bp::SEQUENCE)?;
        if self.peek_op() != Some(";") {
            return Ok(first);
        }
        let mut parts = vec![first];
        while self.eat(";") {
            if self.peek().is_none() || matches!(self.peek_op(), Some(")" | "]" | "}" | ",")) {
                parts.push(Node::sym("Null"));
                break;
            }
            parts.push(self.expr(bp::SEQUENCE)?);
        }
        Node::op("CompoundExpression", parts)
    }

    /// Comma-separated expressions up to `close`; the opening bracket has been consumed.
    fn items(&mut self, close: &str) -> Result<Vec<Node>, String> {
        self.open = self.open.saturating_add(1);
        let mut out = Vec::new();
        if !self.eat(close) {
            loop {
                out.push(self.sequence()?);
                if self.eat(close) {
                    break;
                }
                self.expect(",")?;
            }
        }
        self.open = self.open.saturating_sub(1);
        Ok(out)
    }

    /// `head[...]` or `head[[...]]`.
    fn bracket(&mut self, head: Node) -> P {
        self.pos = self.pos.saturating_add(1);
        if self.peek().is_some_and(|t| t.adjacent && t.tok == Tok::Op("[")) {
            self.pos = self.pos.saturating_add(1);
            self.open = self.open.saturating_add(1);
            let mut args = vec![head];
            args.extend(self.items("]")?);
            self.expect("]")?;
            self.open = self.open.saturating_sub(1);
            return Node::op("Part", args);
        }
        let args = self.items("]")?;
        Node::apply(head, args)
    }
}
