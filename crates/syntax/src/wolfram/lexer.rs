//! Tokens of the Wolfram Language subset. Nothing here fails: input the lexer does not understand becomes a
//! [`Tok::Bad`] token, so one odd line only loses its own statement.

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Int(String),
    Real(String),
    Str(String),
    Sym(String),
    /// `x_`, `x_Integer`, `x__`: a pattern; `plain` is true only for the first form.
    Pattern {
        name: String,
        plain: bool,
    },
    /// `#` or `#2`.
    Slot(u32),
    Op(&'static str),
    Bad(String),
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
    /// Line on which the token ends (strings may span lines).
    pub end_line: u32,
    /// True if at least one line break separates it from the previous token.
    pub newline_before: bool,
    /// True if it touches the previous token (no space or comment between them).
    pub adjacent: bool,
}

#[derive(Debug, Clone)]
pub struct Comment {
    pub text: String,
    pub line: u32,
    /// Number of tokens that come before the comment.
    pub before: usize,
}

/// Longest first, so that `//.` wins over `//` and `/`.
const OPERATORS: &[&str] = &[
    "===", "=!=", "//.", "@@@", ">>>", "^:=", ":=", "==", "!=", "<=", ">=", "->", ":>", "/.", "//", "/@", "/;", "/:", "@@", "@*", "&&", "||", "<>", "<<", ">>",
    ";;", "+=", "-=", "*=", "/=", "++", "--", "~~", "^=", "..", "=", "<", ">", "!", "@", "&", "|", "+", "-", "*", "/", "^", ".", "'", ";", ",", "{", "}", "(",
    ")", "[", "]", "~", "?", ":",
];

/// `\[Name]` characters: Greek letters keep their names, a few symbols map to their ASCII input forms.
fn named(name: &str) -> Option<Tok> {
    const GREEK: &[&str] = &[
        "Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta", "Eta", "Theta", "Iota", "Kappa", "Lambda", "Mu", "Nu", "Xi", "Omicron", "Pi", "Rho", "Sigma",
        "Tau", "Upsilon", "Phi", "Chi", "Psi", "Omega",
    ];
    match name {
        "Pi" => return Some(Tok::Sym("Pi".into())),
        "Infinity" => return Some(Tok::Sym("Infinity".into())),
        "ImaginaryI" | "ImaginaryJ" => return Some(Tok::Sym("I".into())),
        "ExponentialE" => return Some(Tok::Sym("E".into())),
        "Rule" => return Some(Tok::Op("->")),
        "RuleDelayed" => return Some(Tok::Op(":>")),
        "Equal" => return Some(Tok::Op("==")),
        "NotEqual" => return Some(Tok::Op("!=")),
        "LessEqual" => return Some(Tok::Op("<=")),
        "GreaterEqual" => return Some(Tok::Op(">=")),
        "Times" => return Some(Tok::Op("*")),
        "And" => return Some(Tok::Op("&&")),
        "Or" => return Some(Tok::Op("||")),
        _ => {}
    }
    if GREEK.contains(&name) {
        return Some(Tok::Sym(name.to_lowercase()));
    }
    let capital = name.strip_prefix("Capital")?;
    GREEK.contains(&capital).then(|| Tok::Sym(capital.to_string()))
}

fn unicode_op(c: char) -> Option<Tok> {
    Some(match c {
        'π' => Tok::Sym("Pi".into()),
        '∞' => Tok::Sym("Infinity".into()),
        '→' => Tok::Op("->"),
        '≤' => Tok::Op("<="),
        '≥' => Tok::Op(">="),
        '≠' => Tok::Op("!="),
        '×' => Tok::Op("*"),
        _ => return None,
    })
}

struct Cursor<'a> {
    rest: &'a str,
    line: u32,
}

impl<'a> Cursor<'a> {
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn peek_second(&self) -> Option<char> {
        self.rest.chars().nth(1)
    }

    fn bump(&mut self) -> Option<char> {
        let mut it = self.rest.chars();
        let c = it.next()?;
        self.rest = it.as_str();
        if c == '\n' {
            self.line = self.line.saturating_add(1);
        }
        Some(c)
    }

    fn eat(&mut self, prefix: &str) -> bool {
        match self.rest.strip_prefix(prefix) {
            Some(r) => {
                self.rest = r;
                true
            }
            None => false,
        }
    }

    fn take_while(&mut self, f: impl Fn(char) -> bool) -> &'a str {
        let whole = self.rest;
        let end = whole.find(|c| !f(c)).unwrap_or(whole.len());
        let (head, tail) = whole.split_at_checked(end).unwrap_or((whole, ""));
        self.line = self.line.saturating_add(u32::try_from(head.matches('\n').count()).unwrap_or(u32::MAX));
        self.rest = tail;
        head
    }

    /// The text of a comment whose opening `(*` has been consumed; comments nest.
    fn comment(&mut self) -> String {
        let mut depth = 1u32;
        let mut text = String::new();
        loop {
            if self.eat("*)") {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
                text.push_str("*)");
            } else if self.eat("(*") {
                depth = depth.saturating_add(1);
                text.push_str("(*");
            } else if let Some(c) = self.bump() {
                text.push(c);
            } else {
                break;
            }
        }
        text
    }

    fn string(&mut self) -> Tok {
        let mut s = String::new();
        loop {
            match self.bump() {
                Some('"') => return Tok::Str(s),
                Some('\\') => match self.bump() {
                    Some('n') => s.push('\n'),
                    Some('t') => s.push('\t'),
                    Some(c @ ('"' | '\\')) => s.push(c),
                    _ => {
                        self.take_while(|c| c != '"');
                        self.bump();
                        return Tok::Bad("a special character inside a string".into());
                    }
                },
                Some(c) => s.push(c),
                None => return Tok::Bad("a string that is never closed".into()),
            }
        }
    }

    fn number(&mut self) -> Tok {
        let mut s = self.take_while(|c| c.is_ascii_digit()).to_string();
        let mut real = false;
        if self.peek() == Some('.') && self.peek_second() != Some('.') {
            self.bump();
            real = true;
            s.push('.');
            s.push_str(self.take_while(|c| c.is_ascii_digit()));
        }
        if self.peek() == Some('`') {
            self.take_while(|c| c == '`' || c == '.' || c.is_ascii_digit());
            return Tok::Bad("a number with a precision mark (`)".into());
        }
        if self.rest.starts_with("^^") {
            self.take_while(|c| c == '^' || c.is_ascii_alphanumeric());
            return Tok::Bad("a number in another base (^^)".into());
        }
        if self.eat("*^") {
            real = true;
            s.push('e');
            if self.eat("-") {
                s.push('-');
            }
            s.push_str(self.take_while(|c| c.is_ascii_digit()));
        }
        if real { Tok::Real(s) } else { Tok::Int(s) }
    }

    fn symbol(&mut self) -> Tok {
        let name = self.take_while(|c| c.is_alphanumeric() || c == '$' || c == '`');
        if self.peek() == Some('_') {
            let blanks = self.take_while(|c| c == '_');
            let tail = self.take_while(|c| c.is_alphanumeric() || c == '$' || c == '.');
            return Tok::Pattern { name: name.to_string(), plain: blanks.len() == 1 && tail.is_empty() };
        }
        if name.contains(['$', '`']) {
            return Tok::Bad(format!("the name `{name}` (contexts and $ names)"));
        }
        Tok::Sym(name.to_string())
    }

    fn token(&mut self) -> Option<Tok> {
        let c = self.peek()?;
        if let Some(t) = unicode_op(c) {
            self.bump();
            return Some(t);
        }
        Some(if c.is_ascii_digit() || (c == '.' && self.peek_second().is_some_and(|d| d.is_ascii_digit())) {
            self.number()
        } else if c.is_alphabetic() || c == '$' {
            self.symbol()
        } else if c == '_' {
            self.take_while(|c| c == '_' || c.is_alphanumeric());
            Tok::Pattern { name: String::new(), plain: false }
        } else if c == '"' {
            self.bump();
            self.string()
        } else if c == '#' {
            self.bump();
            if self.peek().is_some_and(|d| d == '#' || d.is_alphabetic()) {
                self.take_while(|d| d == '#' || d.is_alphanumeric());
                Tok::Bad("## and named slots".into())
            } else {
                let n = self.take_while(|d| d.is_ascii_digit());
                Tok::Slot(if n.is_empty() { 1 } else { n.parse().unwrap_or(u32::MAX) })
            }
        } else if self.eat("\\[") {
            let name = self.take_while(char::is_alphanumeric);
            self.eat("]");
            named(name).unwrap_or_else(|| Tok::Bad(format!("the character \\[{name}]")))
        } else if let Some(op) = OPERATORS.iter().find(|op| self.rest.starts_with(**op)) {
            // `x/.5` is a division by 0.5, not a replacement.
            if *op == "/." && self.rest.chars().nth(2).is_some_and(|d| d.is_ascii_digit()) {
                self.eat("/");
                Tok::Op("/")
            } else {
                self.eat(op);
                Tok::Op(op)
            }
        } else {
            self.bump();
            Tok::Bad(format!("the character `{c}`"))
        })
    }
}

pub fn lex(source: &str) -> (Vec<Token>, Vec<Comment>) {
    let mut cur = Cursor { rest: source, line: 1 };
    let mut tokens: Vec<Token> = Vec::new();
    let mut comments = Vec::new();
    let mut newline = false;
    let mut space = true;
    while let Some(c) = cur.peek() {
        if c.is_whitespace() {
            newline |= c == '\n';
            space = true;
            cur.bump();
        } else if cur.eat("\\\r\n") || cur.eat("\\\n") {
            cur.line = cur.line.saturating_add(1);
        } else if cur.rest.starts_with("(*") {
            let line = cur.line;
            cur.eat("(*");
            let text = cur.comment();
            comments.push(Comment { text, line, before: tokens.len() });
            space = true;
        } else {
            let line = cur.line;
            let Some(tok) = cur.token() else { break };
            tokens.push(Token { tok, line, end_line: cur.line, newline_before: newline, adjacent: !space });
            newline = false;
            space = false;
        }
    }
    (tokens, comments)
}
