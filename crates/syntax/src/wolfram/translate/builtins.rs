//! The table of Wolfram functions the importer knows, with their MathCraft spelling.

use super::{Code, Local, R, Translator, literal_int, prec};
use crate::wolfram::parser::{Kind, Node};

/// Functions whose arguments carry over unchanged: (Wolfram, MathCraft, number of arguments).
const SIMPLE: &[(&str, &str, usize)] = &[
    ("Sin", "sin", 1),
    ("Cos", "cos", 1),
    ("Tan", "tan", 1),
    ("Sec", "sec", 1),
    ("Csc", "csc", 1),
    ("Cot", "cot", 1),
    ("ArcSin", "asin", 1),
    ("ArcCos", "acos", 1),
    ("ArcTan", "atan", 1),
    ("Sinh", "sinh", 1),
    ("Cosh", "cosh", 1),
    ("Tanh", "tanh", 1),
    ("ArcSinh", "asinh", 1),
    ("ArcCosh", "acosh", 1),
    ("ArcTanh", "atanh", 1),
    ("Exp", "exp", 1),
    ("Log", "log", 1),
    ("Sqrt", "sqrt", 1),
    ("Abs", "abs", 1),
    ("Re", "re", 1),
    ("Im", "im", 1),
    ("Conjugate", "conjugate", 1),
    ("Arg", "arg", 1),
    ("Factorial", "factorial", 1),
    ("Binomial", "binomial", 2),
    ("Gamma", "Gamma", 1),
    ("Erf", "erf", 1),
    ("Erfc", "erfc", 1),
    ("Erfi", "erfi", 1),
    ("Zeta", "zeta", 1),
    ("PolyLog", "polylog", 2),
    ("HeavisideTheta", "Heaviside", 1),
    ("DiracDelta", "DiracDelta", 1),
    ("ProductLog", "LambertW", 1),
    ("SinIntegral", "Si", 1),
    ("CosIntegral", "Ci", 1),
    ("ExpIntegralEi", "Ei", 1),
    ("Floor", "floor", 1),
    ("Ceiling", "ceil", 1),
    ("Round", "round", 1),
    ("Expand", "expand", 1),
    ("Factor", "factor", 1),
    ("Together", "together", 1),
    ("Cancel", "cancel", 1),
    ("Simplify", "simplify", 1),
    ("N", "N", 1),
    ("PrimeQ", "isprime", 1),
    ("NextPrime", "nextprime", 1),
    ("EulerPhi", "totient", 1),
    ("GCD", "gcd", 2),
    ("LCM", "lcm", 2),
    ("PolynomialGCD", "gcd", 2),
    ("Exponent", "degree", 2),
    ("TrigExpand", "expand_trig", 1),
    ("TrigToExp", "rewrite_exp", 1),
    ("ExpToTrig", "rewrite_trig", 1),
    ("Det", "det", 1),
];

/// Does the result have the list shape of what goes in?
pub fn keeps_lists(head: &str) -> bool {
    (head != "Det" && SIMPLE.iter().any(|s| s.0 == head))
        || matches!(head, "D" | "Integrate" | "NIntegrate" | "Limit" | "Series" | "FullSimplify" | "Normal" | "Apart" | "Log")
}

/// The MathCraft name of a function passed around by name, as in `Sin /@ list`.
pub fn function_value(name: &str) -> Option<&'static str> {
    SIMPLE.iter().find(|s| s.0 == name && s.2 == 1).map(|s| s.1)
}

/// An iteration specification such as `{k, 1, n}`.
pub enum Range<'a> {
    Count(&'a Node),
    Over { name: &'a str, from: Option<&'a Node>, to: &'a Node, step: Option<&'a Node> },
    Each { name: &'a str, list: &'a Node },
}

pub fn range_spec(n: &Node) -> R<Range<'_>> {
    let Some(parts) = n.args_of("List") else { return Err("an iteration that is not written {k, ...}".into()) };
    Ok(match parts {
        [count] => Range::Count(count),
        [k, x, rest @ ..] => {
            let Some(name) = k.name() else { return Err("an iterator that is not a name".into()) };
            match rest {
                [] if x.args_of("List").is_some() => Range::Each { name, list: x },
                [] => Range::Over { name, from: None, to: x, step: None },
                [to] => Range::Over { name, from: Some(x), to, step: None },
                [to, step] => Range::Over { name, from: Some(x), to, step: Some(step) },
                _ => return Err("this iteration".into()),
            }
        }
        _ => return Err("this iteration".into()),
    })
}

impl Translator {
    fn texts(&mut self, args: &[Node]) -> R<Vec<String>> {
        Ok(self.all(args)?.into_iter().map(|c| c.at(prec::LOOSE)).collect())
    }

    fn plain(&mut self, name: &str, args: &[Node]) -> R {
        Ok(Code::atom(format!("{name}({})", self.texts(args)?.join(", "))))
    }

    fn text(&mut self, n: &Node) -> R<String> {
        Ok(self.expr(n)?.at(prec::LOOSE))
    }

    /// Wolfram sets aside any value of an iterator; MathCraft's symbolic iterations cannot.
    fn symbolic_iterator(&mut self, name: &str) -> R<String> {
        if self.variables.contains_key(name) || self.functions.contains(name) {
            return Err(format!("the iterator `{name}` already has a definition, which Wolfram would set aside here"));
        }
        self.pending.free.insert(name.to_string());
        Ok(self.user_name(name))
    }

    /// The loop variable of a list comprehension. It also differs when the body reaches the iterator through a
    /// variable or a function: Wolfram substitutes there too, a loop does not.
    fn loop_iterator(&mut self, name: &str, body: &Node) -> R<String> {
        if let Some(through) = hidden_use(self, body, name) {
            return Err(format!("`{through}` contains `{name}`, which Wolfram would substitute here but MathCraft would not"));
        }
        Ok(self.user_name(name))
    }

    /// The integer bound of a list comprehension.
    fn bound(&mut self, n: &Node) -> R {
        if matches!(n.kind, Kind::Real(_)) {
            return Err("an iteration with decimal bounds".into());
        }
        self.expr(n)
    }

    fn plus_one(&mut self, n: &Node) -> R<String> {
        if let Some(k) = literal_int(n).and_then(|k| k.checked_add(1)) {
            return Ok(k.to_string());
        }
        Ok(format!("{} + 1", self.bound(n)?.at(prec::ADD)))
    }

    /// `(for clause, local binding)` for one specification of Table or Do.
    pub(super) fn comprehension(&mut self, spec: &Node, body: &Node) -> R<(String, Option<Local>)> {
        match range_spec(spec)? {
            Range::Count(count) => {
                let n = self.bound(count)?.at(prec::LOOSE);
                Ok((format!("for _count in range({n})"), None))
            }
            Range::Each { name, list } => {
                let l = self.expr(list)?;
                let var = self.loop_iterator(name, body)?;
                let depth = l.depth.saturating_sub(1);
                Ok((format!("for {var} in {}", l.at(prec::OR)), Some((name.to_string(), var, depth))))
            }
            Range::Over { name, from, to, step } => {
                let from = match from {
                    Some(f) => self.bound(f)?.at(prec::LOOSE),
                    None => "1".into(),
                };
                let range = match step {
                    None => format!("range({from}, {})", self.plus_one(to)?),
                    Some(s) => {
                        let s = literal_int(s).filter(|s| *s != 0).ok_or("an iteration step that is not a literal integer")?;
                        let to = literal_int(to).ok_or("an iteration with a step and a symbolic end")?;
                        let end = to.checked_add(s.signum()).ok_or("an iteration end that is too large")?;
                        format!("range({from}, {end}, {s})")
                    }
                };
                let var = self.loop_iterator(name, body)?;
                Ok((format!("for {var} in {range}"), Some((name.to_string(), var, 0))))
            }
        }
    }

    fn table(&mut self, body: &Node, specs: &[Node]) -> R {
        let Some((first, rest)) = specs.split_first() else { return self.expr(body) };
        let (clause, local) = self.comprehension(first, body)?;
        let inner = self.with_locals(local.into_iter().collect(), |t| t.table(body, rest))?;
        let depth = inner.depth.saturating_add(1);
        Ok(Code::atom(format!("[{} {clause}]", inner.at(prec::OR))).list(depth))
    }

    /// `(k, a, b)` of a sum or product, and the binding of `k`.
    fn series_range(&mut self, spec: &Node) -> R<(String, Local)> {
        let Range::Over { name, from, to, step: None } = range_spec(spec)? else { return Err("this range of a sum or product".into()) };
        let from = match from {
            Some(f) => self.text(f)?,
            None => "1".into(),
        };
        let to = self.text(to)?;
        let var = self.symbolic_iterator(name)?;
        Ok((format!("({var}, {from}, {to})"), (name.to_string(), var, 0)))
    }

    fn summed(&mut self, name: &str, body: &Node, specs: &[Node]) -> R {
        // The first range is the outermost one.
        let Some((first, rest)) = specs.split_first() else { return self.expr(body) };
        let (range, local) = self.series_range(first)?;
        let inner = self.with_locals(vec![local], |t| t.summed(name, body, rest))?.at(prec::LOOSE);
        Ok(Code::atom(format!("{name}({inner}, {range})")))
    }

    fn integral(&mut self, name: &str, body: &Node, specs: &[Node]) -> R {
        let Some((first, rest)) = specs.split_first() else { return self.expr(body) };
        let range = match first.args_of("List") {
            Some([x, a, b]) => {
                let var = x.name().ok_or("an integration variable that is not a name")?;
                let x = self.symbolic_iterator(var)?;
                let a = self.text(a)?;
                let b = self.text(b)?;
                format!("({x}, {a}, {b})")
            }
            None if first.name().is_some() => self.text(first)?,
            _ => return Err("this integration range".into()),
        };
        let inner = self.integral(name, body, rest)?.at(prec::LOOSE);
        Ok(Code::atom(format!("{name}({inner}, {range})")))
    }

    fn equations(&mut self, n: &Node) -> R<Vec<String>> {
        match n.call() {
            Some(("List" | "And", parts)) => {
                let mut out = Vec::new();
                for p in parts {
                    out.extend(self.equations(p)?);
                }
                Ok(out)
            }
            _ => Ok(vec![self.text(n)?]),
        }
    }

    fn solve(&mut self, eq: &Node, vars: &Node) -> R {
        let equations = self.equations(eq)?;
        let unknowns: Vec<&Node> = match vars.args_of("List") {
            Some(l) => l.iter().collect(),
            None => vec![vars],
        };
        let mut names = Vec::new();
        for u in &unknowns {
            if u.name().is_none() {
                return Err("an unknown that is not a name".into());
            }
            names.push(self.text(u)?);
        }
        self.note("Solve gives rules in Wolfram; solve() gives the values (or equations) themselves");
        let one = equations.len() == 1 && names.len() == 1;
        let brackets = |v: &[String]| match v {
            [x] => x.clone(),
            _ => format!("[{}]", v.join(", ")),
        };
        let mut code = Code::atom(format!("solve({}, {})", brackets(&equations), brackets(&names))).list(1);
        if one {
            code.solves = names.first().cloned();
        }
        Ok(code)
    }

    fn plot(&mut self, f: &Node, spec: &Node, options: usize) -> R {
        let Some([x, a, b]) = spec.args_of("List") else { return Err("a plot range that is not {x, a, b}".into()) };
        let x = x.name().ok_or("a plot variable that is not a name")?;
        let var = self.symbolic_iterator(x)?;
        let a = self.text(a)?;
        let b = self.text(b)?;
        let f = self.with_locals(vec![(x.to_string(), var.clone(), 0)], |t| t.text(f))?;
        if options > 0 {
            self.note("plot options were dropped");
        }
        Ok(Code::atom(format!("plot({f}, ({var}, {a}, {b}))")))
    }

    /// A list argument of a function that needs a flat list.
    fn flat(&mut self, n: &Node) -> R {
        let c = self.expr(n)?;
        if c.depth > 1 {
            return Err("this function on a list of lists".into());
        }
        Ok(c)
    }

    fn listed(&mut self, n: &Node) -> R {
        let c = self.expr(n)?;
        if c.depth == 0 {
            return Err("a list operation on something that is not known to be a list".into());
        }
        Ok(c)
    }

    /// Translate a call of a Wolfram function; `None` if the importer does not know the name.
    pub(super) fn builtin(&mut self, head: &str, args: &[Node]) -> R<Option<Code>> {
        let simple = SIMPLE.iter().find(|s| s.0 == head && s.2 == args.len());
        if let Some((_, name, _)) = simple {
            return self.plain(name, args).map(Some);
        }
        let code = match (head, args) {
            ("Log", [b, x]) => {
                let b = self.text(b)?;
                let x = self.text(x)?;
                Code::atom(format!("log({x}, {b})"))
            }
            ("ArcTan", [x, y]) => {
                let x = self.text(x)?;
                let y = self.text(y)?;
                Code::atom(format!("atan2({y}, {x})"))
            }
            ("Mod", [a, b]) => {
                let a = self.number(a, prec::MUL)?;
                let b = self.number(b, prec::NEG)?;
                Code::new(format!("{a} % {b}"), prec::MUL)
            }
            ("FullSimplify", [x]) => {
                self.note("FullSimplify became simplify(), which tries less");
                let x = self.text(x)?;
                Code::atom(format!("simplify({x})"))
            }
            ("Normal", [x]) => self.expr(x)?,
            ("D", [f, vars @ ..]) if !vars.is_empty() => {
                let mut out = self.text(f)?;
                for v in vars {
                    out = match v.args_of("List") {
                        Some([x, n]) if literal_int(n).is_some() => {
                            let x = self.text(x)?;
                            format!("diff({out}, {x}, {})", self.text(n)?)
                        }
                        None if v.name().is_some() => format!("diff({out}, {})", self.text(v)?),
                        _ => return Err("this form of D".into()),
                    };
                }
                Code::atom(out)
            }
            // The first range of a multiple integral is the outermost one.
            ("Integrate", [f, specs @ ..]) if !specs.is_empty() => self.integral("integrate", f, specs)?,
            ("NIntegrate", [f, spec]) if spec.args_of("List").is_some() => self.integral("nintegrate", f, std::slice::from_ref(spec))?,
            ("Sum", [f, specs @ ..]) if !specs.is_empty() => self.summed("summation", f, specs)?,
            ("Product", [f, specs @ ..]) if !specs.is_empty() => self.summed("product", f, specs)?,
            ("Limit", [f, rule]) => {
                let Some([x, to]) = rule.args_of("Rule") else { return Err("a limit not written x -> a".into()) };
                let f = self.text(f)?;
                let x = self.text(x)?;
                let to = self.text(to)?;
                Code::atom(format!("limit({f}, {x}, {to})"))
            }
            ("Series", [f, spec]) => {
                let Some([x, at, order]) = spec.args_of("List") else { return Err("a series not written {x, x0, n}".into()) };
                let f = self.text(f)?;
                let x = self.text(x)?;
                let at = self.text(at)?;
                let order = self.text(order)?;
                self.note("Series became series(), a polynomial without the O[x] term");
                Code::atom(format!("series({f}, {x}, x0={at}, n={order})"))
            }
            ("Solve", [eq, vars]) => self.solve(eq, vars)?,
            ("FindRoot", [eq, start]) => {
                let Some([x, guess]) = start.args_of("List") else { return Err("a start not written {x, x0}".into()) };
                let mut e = self.text(eq)?;
                if eq.args_of("Equal").is_none() {
                    e = format!("{} == 0", self.expr(eq)?.at(prec::ADD));
                }
                let x = self.text(x)?;
                let guess = self.text(guess)?;
                self.note("FindRoot gives a rule in Wolfram; nsolve() gives the number");
                Code::atom(format!("nsolve({e}, {x}, {guess})"))
            }
            ("Apart", [f, x]) => {
                let f = self.text(f)?;
                let x = self.text(x)?;
                Code::atom(format!("apart({f}, {x})"))
            }
            ("LaplaceTransform", [f, t, s]) | ("InverseLaplaceTransform", [f, t, s]) => {
                let name = if head == "LaplaceTransform" { "laplace" } else { "inverse_laplace" };
                let other = if head == "LaplaceTransform" { "s" } else { "t" };
                let f = self.text(f)?;
                let t = self.text(t)?;
                let s = self.text(s)?;
                Code::atom(format!("{name}({f}, {t}, {other}={s})"))
            }
            ("CoefficientList", [p, x]) => {
                let p = self.text(p)?;
                let x = self.text(x)?;
                Code::atom(format!("coeffs({p}, {x})")).list(1)
            }
            ("FactorInteger", [n]) => {
                let n = self.text(n)?;
                Code::atom(format!("factorint({n})")).list(2)
            }
            ("Table", [body, specs @ ..]) if !specs.is_empty() => self.table(body, specs)?,
            ("Range", [..]) if (1..=3).contains(&args.len()) => {
                let (from, to) = match args {
                    [to] => ("1".to_string(), to),
                    [from, to, ..] => (self.bound(from)?.at(prec::LOOSE), to),
                    [] => return Err("Range without bounds".into()),
                };
                let text = match args.get(2) {
                    None => format!("list(range({from}, {}))", self.plus_one(to)?),
                    Some(s) => {
                        let s = literal_int(s).filter(|s| *s != 0).ok_or("a Range step that is not a literal integer")?;
                        let to = literal_int(to).and_then(|t| t.checked_add(s.signum())).ok_or("a Range with a step and a symbolic end")?;
                        format!("list(range({from}, {to}, {s}))")
                    }
                };
                Code::atom(text).list(1)
            }
            ("If", [c, a, b]) => {
                let c = self.expr(c)?.at(prec::OR);
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                let depth = a.depth.max(b.depth);
                Code::new(format!("{} if {c} else {}", a.at(prec::OR), b.at(prec::LOOSE)), 0).list(depth)
            }
            ("Total", [l]) => {
                let l = self.flat(l)?;
                Code::atom(format!("sum({})", l.text))
            }
            ("Length", [l]) => {
                let l = self.listed(l)?;
                Code::atom(format!("len({})", l.text))
            }
            ("Max" | "Min", _) if !args.is_empty() => self.plain(&head.to_lowercase(), args)?,
            ("First" | "Last", [l]) => {
                let l = self.listed(l)?;
                let i = if head == "First" { 0 } else { -1 };
                Code::atom(format!("{}[{i}]", l.at(prec::ATOM))).list(l.depth - 1)
            }
            ("Rest" | "Most", [l]) => {
                let l = self.listed(l)?;
                let slice = if head == "Rest" { "1:" } else { ":-1" };
                Code::atom(format!("{}[{slice}]", l.at(prec::ATOM))).list(l.depth)
            }
            ("Reverse", [l]) => {
                let l = self.listed(l)?;
                Code::atom(format!("list(reversed({}))", l.text)).list(l.depth)
            }
            ("Sort", [l]) => {
                let l = self.listed(l)?;
                Code::atom(format!("sorted({})", l.text)).list(l.depth)
            }
            ("Join", [a, b]) => {
                let a = self.listed(a)?;
                let b = self.listed(b)?;
                Code::new(format!("{} + {}", a.at(prec::ADD), b.at(prec::MUL)), prec::ADD).list(a.depth.max(b.depth))
            }
            ("Append", [l, x]) => {
                let l = self.listed(l)?;
                let x = self.text(x)?;
                Code::new(format!("{} + [{x}]", l.at(prec::ADD)), prec::ADD).list(l.depth)
            }
            ("Transpose" | "Inverse", [m]) => {
                let name = if head == "Transpose" { "transpose" } else { "inv" };
                let m = self.text(m)?;
                Code::atom(format!("{name}({m})")).list(2)
            }
            ("IdentityMatrix", [n]) => {
                let n = self.text(n)?;
                Code::atom(format!("eye({n})")).list(2)
            }
            ("MatrixRank", [m]) => {
                let m = self.text(m)?;
                Code::atom(format!("rank({m})"))
            }
            ("Eigenvalues", [m]) => {
                let m = self.array(m)?;
                self.note("eigenvals() may list eigenvalues in a different order from Wolfram");
                Code::atom(format!("eigenvals({m})")).list(1)
            }
            ("NullSpace", [m]) => {
                let m = self.array(m)?;
                self.note("nullspace() may give a different basis from Wolfram");
                Code::atom(format!("nullspace({m})")).list(2)
            }
            ("RowReduce", [m]) => {
                let m = self.array(m)?;
                Code::atom(format!("rref({m})[0]")).list(2)
            }
            ("CharacteristicPolynomial", [m, x]) => {
                let m = self.array(m)?;
                let x = self.text(x)?;
                Code::atom(format!("charpoly({m}, {x})"))
            }
            ("Plot", [f, spec, options @ ..]) if options.iter().all(|o| o.args_of("Rule").is_some()) => self.plot(f, spec, options.len())?,
            ("ListPlot", [l]) => {
                let l = self.flat(l)?;
                Code::atom(format!("scatter({})", l.text))
            }
            ("BarChart", [l]) => {
                let l = self.flat(l)?;
                Code::atom(format!("bar({})", l.text))
            }
            ("Histogram", [l]) => {
                let l = self.flat(l)?;
                Code::atom(format!("hist({})", l.text))
            }
            ("Print", _) => self.plain("print", args)?,
            _ if SIMPLE.iter().any(|s| s.0 == head) => return Err(format!("`{head}` with {} argument(s)", args.len())),
            _ => return Ok(None),
        };
        Ok(Some(code))
    }
}

/// A variable used in `body` whose definition mentions `name`.
fn hidden_use(t: &Translator, body: &Node, name: &str) -> Option<String> {
    match &body.kind {
        Kind::Sym(s) if s != name => {
            let mentions = t.variables.get(s).map(|v| &v.mentions).or_else(|| t.bodies.get(s));
            mentions.filter(|m| m.contains(name)).map(|_| s.clone())
        }
        Kind::Node(h, args) => hidden_use(t, h, name).or_else(|| args.iter().find_map(|a| hidden_use(t, a, name))),
        _ => None,
    }
}
