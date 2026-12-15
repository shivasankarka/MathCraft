//! Differentiation, integration, series and limits.

use crate::assume::{Assumptions, Sign};
use crate::expand::expand;
use crate::poly::{linear_in, to_poly};
use crate::rational::together_deep;
use crate::util::{guard, has_singularity, require_symbol, sign_of, split_fraction, subs};
use mathcraft_core::numeric::eval_f64;
use mathcraft_core::{Expr, Kind, MathError, MathResult, Num};

// ---- differentiation ---------------------------------------------------------------------------------------------

/// Derivative of `e` with respect to the symbol `x`.
pub fn diff(e: &Expr, x: &Expr) -> MathResult<Expr> {
    require_symbol(x)?;
    d(e, x)
}

pub fn diff_n(e: &Expr, x: &Expr, n: u32) -> MathResult<Expr> {
    let mut cur = e.clone();
    for _ in 0..n {
        cur = diff(&cur, x)?;
    }
    Ok(cur)
}

fn d(e: &Expr, x: &Expr) -> MathResult<Expr> {
    guard(e)?;
    if !e.contains(x) {
        return Ok(Expr::zero());
    }
    match e.kind() {
        Kind::Num(_) => Ok(Expr::zero()),
        Kind::Sym(_) => Ok(Expr::one()),
        Kind::Add(ts) => Ok(Expr::add(ts.iter().map(|t| d(t, x)).collect::<MathResult<_>>()?)),
        Kind::Mul(fs) => {
            let mut terms = Vec::with_capacity(fs.len());
            for i in 0..fs.len() {
                let mut factors = fs.clone();
                if let Some(slot) = factors.get_mut(i) {
                    *slot = d(slot, x)?;
                }
                terms.push(Expr::mul(factors));
            }
            Ok(Expr::add(terms))
        }
        Kind::Pow(b, ex) => {
            if !ex.contains(x) {
                // d(b^n) = n * b^(n-1) * b'
                let lower = Expr::pow(b, &Expr::add(vec![ex.clone(), Expr::int(-1)]));
                Ok(Expr::mul(vec![ex.clone(), lower, d(b, x)?]))
            } else if !b.contains(x) {
                // d(c^u) = c^u * log(c) * u'
                Ok(Expr::mul(vec![e.clone(), Expr::call("log", vec![b.clone()]), d(ex, x)?]))
            } else {
                // d(b^u) = b^u * (u' log b + u b'/b)
                let left = Expr::mul(vec![d(ex, x)?, Expr::call("log", vec![b.clone()])]);
                let right = Expr::mul(vec![ex.clone(), d(b, x)?]).div(b);
                Ok(Expr::mul(vec![e.clone(), Expr::add(vec![left, right])]))
            }
        }
        Kind::Call(name, args) => match args.as_slice() {
            [u] => {
                let outer = derivative_of(name, u).ok_or_else(|| MathError::unsupported(format!("do not know the derivative of `{name}`")));
                match outer {
                    Ok(o) => Ok(Expr::mul(vec![o, d(u, x)?])),
                    // An unknown function of x stays as an unevaluated derivative.
                    Err(_) => Ok(Expr::call("diff", vec![e.clone(), x.clone()])),
                }
            }
            // atan2(y, u) has the differential (u dy - y du)/(u**2 + y**2)
            [y, u] if &**name == "atan2" => {
                let top = Expr::add(vec![Expr::mul(vec![u.clone(), d(y, x)?]), Expr::mul(vec![Expr::int(-1), y.clone(), d(u, x)?])]);
                Ok(top.div(&Expr::add(vec![Expr::pow(u, &Expr::int(2)), Expr::pow(y, &Expr::int(2))])))
            }
            _ => Ok(Expr::call("diff", vec![e.clone(), x.clone()])),
        },
        Kind::List(v) => Ok(Expr::list(v.iter().map(|t| d(t, x)).collect::<MathResult<_>>()?)),
        Kind::Eq(l, r) => Ok(Expr::eq(d(l, x)?, d(r, x)?)),
    }
}

/// `f'(u)` for a built-in function `f`.
fn derivative_of(name: &str, u: &Expr) -> Option<Expr> {
    let one = Expr::one();
    let two = Expr::int(2);
    let c = |n: &str| Expr::call(n, vec![u.clone()]);
    let one_minus_u2 = || Expr::add(vec![Expr::one(), Expr::pow(u, &Expr::int(2)).neg()]);
    Some(match name {
        "sin" => c("cos"),
        "cos" => c("sin").neg(),
        "tan" => Expr::pow(&c("cos"), &Expr::int(-2)),
        "asin" => Expr::pow(&one_minus_u2(), &Expr::rational(-1, 2)?),
        "acos" => Expr::pow(&one_minus_u2(), &Expr::rational(-1, 2)?).neg(),
        "atan" => Expr::pow(&Expr::add(vec![one, Expr::pow(u, &two)]), &Expr::int(-1)),
        "sinh" => c("cosh"),
        "cosh" => c("sinh"),
        "tanh" => Expr::pow(&c("cosh"), &Expr::int(-2)),
        "asinh" => Expr::pow(&Expr::add(vec![one, Expr::pow(u, &two)]), &Expr::rational(-1, 2)?),
        "acosh" => Expr::pow(&Expr::add(vec![Expr::pow(u, &two), Expr::int(-1)]), &Expr::rational(-1, 2)?),
        "atanh" => Expr::pow(&one_minus_u2(), &Expr::int(-1)),
        "erf" => Expr::mul(vec![Expr::int(2), Expr::pow(&Expr::pi(), &Expr::rational(-1, 2)?), Expr::pow(&Expr::e(), &Expr::pow(u, &two).neg())]),
        "erfi" => Expr::mul(vec![Expr::int(2), Expr::pow(&Expr::pi(), &Expr::rational(-1, 2)?), Expr::pow(&Expr::e(), &Expr::pow(u, &two))]),
        "LambertW" => c("LambertW").div(&Expr::mul(vec![u.clone(), Expr::add(vec![one.clone(), c("LambertW")])])),
        "Si" => c("sin").div(u),
        "Ci" => c("cos").div(u),
        "Ei" => c("exp").div(u),
        "log" => Expr::pow(u, &Expr::int(-1)),
        "abs" => u.div(&c("abs")),
        "Heaviside" => Expr::call("DiracDelta", vec![u.clone()]),
        _ => return None,
    })
}

// ---- integration -------------------------------------------------------------------------------------------------

/// An antiderivative of `e` in `x`, or `None` when the integrators here cannot find one.
pub fn integrate(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    require_symbol(x)?;
    int(e, x, 0)
}

const MAX_INT_DEPTH: u32 = 6;

fn int(e: &Expr, x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    guard(e)?;
    if !e.contains(x) {
        return Ok(Some(Expr::mul(vec![e.clone(), x.clone()])));
    }
    let direct = match e.kind() {
        Kind::Add(ts) => {
            let mut parts = Vec::with_capacity(ts.len());
            for t in ts {
                match int(t, x, depth)? {
                    Some(p) => parts.push(p),
                    None => {
                        parts.clear();
                        break;
                    }
                }
            }
            (!parts.is_empty()).then(|| Expr::add(parts))
        }
        Kind::Mul(fs) => {
            let (consts, vars): (Vec<Expr>, Vec<Expr>) = fs.iter().cloned().partition(|f| !f.contains(x));
            if !consts.is_empty() {
                return Ok(int(&Expr::mul(vars), x, depth)?.map(|r| Expr::mul(vec![Expr::mul(consts), r])));
            }
            match sinc(fs, x)? {
                Some(r) => Some(r),
                None if let Some(sum) = trig_product(fs, x)? => int(&sum, x, depth + 1)?,
                None if let Some(r) = poly_exp_trig(fs, x, depth)? => Some(r),
                None => match by_parts(fs, x, depth)? {
                    Some(r) => Some(r),
                    None => parts_inverse(fs, x, depth)?,
                },
            }
        }
        _ => match log_power(e, x, depth)? {
            Some(r) => Some(r),
            None => elementary(e, x)?,
        },
    };
    if direct.is_some() {
        return Ok(direct);
    }
    if depth < MAX_INT_DEPTH
        && let Some(r) = families(e, x, depth)?
    {
        return Ok(Some(r));
    }
    if depth < MAX_INT_DEPTH
        && let Some(r) = crate::rational::integrate_rational(e, x, &mut |t| int(t, x, depth + 1))?
    {
        return Ok(Some(r));
    }
    // Fallbacks: expand and retry, then simplify (e.g. sin^2 + cos^2 = 1) and retry, then substitution.
    let ex = expand(e)?;
    if &ex != e
        && let Some(r) = int(&ex, x, depth)?
    {
        return Ok(Some(r));
    }
    if depth < MAX_INT_DEPTH {
        let sm = crate::simplify::simplify(e)?;
        if &sm != e
            && sm != ex
            && let Some(r) = int(&sm, x, depth + 1)?
        {
            return Ok(Some(r));
        }
    }
    if depth >= MAX_INT_DEPTH {
        return Ok(None);
    }
    match u_substitution(e, x, depth)? {
        Some(r) => Ok(Some(r)),
        None => half_angle(e, x, depth),
    }
}

/// A rational function of `sin(u)` and `cos(u)` for one linear `u`: the substitution `w = tan(u/2)` turns it into a rational function of `w`.
/// The result has `tan(u/2)` inside, so it jumps wherever `u` is an odd multiple of `pi`.
fn half_angle(e: &Expr, x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    // inside a trigonometric substitution the hyperbolic route gives the neater answer
    if x.as_sym() == Some("_theta") {
        return Ok(None);
    }
    let Some(u) = first_sin_cos_argument(e) else { return Ok(None) };
    let Some((a, _)) = linear_in(&u, x)? else { return Ok(None) };
    let w = Expr::sym("_w");
    let denom = Expr::add(vec![Expr::one(), Expr::pow(&w, &Expr::int(2))]);
    let sin_w = Expr::mul(vec![Expr::int(2), w.clone()]).div(&denom);
    let cos_w = Expr::add(vec![Expr::one(), Expr::pow(&w, &Expr::int(2)).neg()]).div(&denom);
    let rules = [(Expr::call("sin", vec![u.clone()]), sin_w), (Expr::call("cos", vec![u.clone()]), cos_w)];
    let rewritten = subs(e, &rules)?;
    if rewritten.contains(x) {
        return Ok(None);
    }
    let integrand = crate::rational::cancel(&Expr::mul(vec![rewritten, Expr::int(2).div(&Expr::mul(vec![a, denom]))]))?;
    let Some(anti) = int(&integrand, &w, depth + 1)? else { return Ok(None) };
    let back = subs(&anti, &[(w.clone(), Expr::call("tan", vec![Expr::mul(vec![Expr::half(), u])]))])?;
    Ok((!back.contains(&w)).then_some(back))
}

fn first_sin_cos_argument(e: &Expr) -> Option<Expr> {
    if let Kind::Call(name, args) = e.kind()
        && matches!(&**name, "sin" | "cos")
        && let [u] = args.as_slice()
    {
        return Some(u.clone());
    }
    e.children().iter().find_map(first_sin_cos_argument)
}

/// `sin(a)*cos(b)`, `cos(a)*cos(b)` and `sin(a)*sin(b)` with different linear arguments, as sums of single sines and cosines.
fn trig_product(fs: &[Expr], x: &Expr) -> MathResult<Option<Expr>> {
    let [p, q] = fs else { return Ok(None) };
    let (Some((p_sin, a)), Some((q_sin, b))) = (trig_arg(p), trig_arg(q)) else { return Ok(None) };
    if a == b || linear_in(&a, x)?.is_none() || linear_in(&b, x)?.is_none() {
        return Ok(None);
    }
    let (sum, diff) = (Expr::add(vec![a.clone(), b.clone()]), Expr::add(vec![a.clone(), b.neg()]));
    let (sin, cos) = (|u: &Expr| Expr::call("sin", vec![u.clone()]), |u: &Expr| Expr::call("cos", vec![u.clone()]));
    let terms = match (p_sin, q_sin) {
        // sin a cos b = (sin(a + b) + sin(a - b))/2
        (true, false) => vec![sin(&sum), sin(&diff)],
        (false, true) => vec![sin(&sum), sin(&diff).neg()],
        // cos a cos b = (cos(a - b) + cos(a + b))/2
        (false, false) => vec![cos(&diff), cos(&sum)],
        // sin a sin b = (cos(a - b) - cos(a + b))/2
        (true, true) => vec![cos(&diff), cos(&sum).neg()],
    };
    Ok(Some(Expr::mul(vec![Expr::half(), Expr::add(terms)])))
}

/// `sin(a*x)/x` is `Si(a*x)`, `cos(a*x)/x` is `Ci(a*x)` (for `a > 0`) and `exp(a*x)/x` is `Ei(a*x)`.
fn sinc(fs: &[Expr], x: &Expr) -> MathResult<Option<Expr>> {
    let [a, b] = fs else { return Ok(None) };
    let inverse = Expr::pow(x, &Expr::int(-1));
    let s = if b == &inverse {
        a
    } else if a == &inverse {
        b
    } else {
        return Ok(None);
    };
    let (kind, u) = match s.kind() {
        Kind::Call(name, args) if matches!(&**name, "sin" | "cos") => match args.as_slice() {
            [u] => (&**name, u.clone()),
            _ => return Ok(None),
        },
        Kind::Pow(base, u) if base.as_sym() == Some(mathcraft_core::expr::SYM_E) => ("exp", u.clone()),
        _ => return Ok(None),
    };
    let Some((slope, shift)) = linear_in(&u, x)? else { return Ok(None) };
    if !shift.is_zero() {
        return Ok(None);
    }
    let name = match kind {
        "sin" => "Si",
        "exp" => "Ei",
        _ if sign_of(&slope) == Some(1) => "Ci",
        _ => return Ok(None),
    };
    Ok(Some(Expr::call(name, vec![u])))
}

/// Antiderivatives of single elementary terms with a linear inner argument.
fn elementary(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    let lin = |u: &Expr| linear_in(u, x);
    Ok(match e.kind() {
        Kind::Sym(_) => Some(Expr::mul(vec![Expr::rational(1, 2).unwrap_or_else(Expr::one), Expr::pow(x, &Expr::int(2))])),
        Kind::Pow(b, k) if *k == Expr::int(2) && trig_arg(b).is_some() => {
            // power reduction: sin^2 u = (1 - cos 2u)/2, cos^2 u = (1 + cos 2u)/2
            let Some((is_sin, u)) = trig_arg(b) else { return Ok(None) };
            match lin(&u)? {
                Some((a, _)) => {
                    let half_u = Expr::mul(vec![Expr::half(), u.clone()]);
                    let quarter_sin =
                        Expr::mul(vec![Expr::rational(1, 4).unwrap_or_else(Expr::one), Expr::call("sin", vec![Expr::mul(vec![Expr::int(2), u])])]);
                    let anti = if is_sin { Expr::add(vec![half_u, quarter_sin.neg()]) } else { Expr::add(vec![half_u, quarter_sin]) };
                    Some(anti.div(&a))
                }
                None => None,
            }
        }
        // sec and csc: log((1 + sin u)/cos u) and log((1 - cos u)/sin u)
        Kind::Pow(b, k) if *k == Expr::int(-1) && trig_arg(b).is_some() && lin(&trig_arg(b).map(|t| t.1).unwrap_or_else(Expr::zero))?.is_some() => {
            let Some((is_sin, u)) = trig_arg(b) else { return Ok(None) };
            let Some((a, _)) = lin(&u)? else { return Ok(None) };
            let (s, c) = (Expr::call("sin", vec![u.clone()]), Expr::call("cos", vec![u]));
            let log = |t: Expr| Expr::call("log", vec![t]);
            let anti = if is_sin {
                Expr::add(vec![log(Expr::add(vec![Expr::one(), c.neg()])), log(s).neg()])
            } else {
                Expr::add(vec![log(Expr::add(vec![Expr::one(), s])), log(c).neg()])
            };
            Some(anti.div(&a))
        }
        Kind::Pow(b, k) if !k.contains(x) => {
            if let Some((a, _)) = lin(b)? {
                if *k == Expr::int(-1) {
                    Some(Expr::call("log", vec![b.clone()]).div(&a))
                } else {
                    let k1 = Expr::add(vec![k.clone(), Expr::one()]);
                    Some(Expr::pow(b, &k1).div(&Expr::mul(vec![a, k1])))
                }
            } else {
                None
            }
        }
        Kind::Pow(b, k) if b.as_sym() == Some(mathcraft_core::expr::SYM_E) => lin(k)?.map(|(a, _)| e.div(&a)),
        Kind::Pow(b, k) if !b.contains(x) => lin(k)?.map(|(a, _)| e.div(&Expr::mul(vec![a, Expr::call("log", vec![b.clone()])]))),
        Kind::Call(name, args) => match args.as_slice() {
            [u] => match lin(u)? {
                Some((a, _)) => {
                    let c = |n: &str| Expr::call(n, vec![u.clone()]);
                    let anti = match name.as_ref() {
                        "sin" => Some(c("cos").neg()),
                        "cos" => Some(c("sin")),
                        "tan" => Some(Expr::call("log", vec![c("cos")]).neg()),
                        "sinh" => Some(c("cosh")),
                        "cosh" => Some(c("sinh")),
                        "tanh" => Some(Expr::call("log", vec![c("cosh")])),
                        "log" => Some(Expr::add(vec![Expr::mul(vec![u.clone(), c("log")]), u.neg()])),
                        "atan" if u == x => Some(Expr::add(vec![
                            Expr::mul(vec![x.clone(), c("atan")]),
                            Expr::mul(vec![
                                Expr::rational(-1, 2).unwrap_or_else(Expr::one),
                                Expr::call("log", vec![Expr::add(vec![Expr::one(), Expr::pow(x, &Expr::int(2))])]),
                            ]),
                        ])),
                        "asin" if u == x => Some(Expr::add(vec![
                            Expr::mul(vec![x.clone(), c("asin")]),
                            Expr::pow(&Expr::add(vec![Expr::one(), Expr::pow(x, &Expr::int(2)).neg()]), &Expr::half()),
                        ])),
                        _ => None,
                    };
                    anti.map(|f| f.div(&a))
                }
                None => None,
            },
            _ => None,
        },
        _ => None,
    })
}

// ---- recognised families -----------------------------------------------------------------------------------------

/// Integrals of whole families: powers of sin and cos, exp times sin or cos, `|u|`, hyperbolic functions (through
/// exponentials), square roots of quadratics (inverse trigonometric and hyperbolic results) and Gaussians (erf).
fn families(e: &Expr, x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    if let Some(r) = trig_powers(e, x)? {
        return Ok(Some(r));
    }
    if let Some(r) = reciprocal_trig_powers(e, x)? {
        return Ok(Some(r));
    }
    if let Some(r) = exp_trig(e, x)? {
        return Ok(Some(r));
    }
    if let Some(r) = quadratic_root(e, x)? {
        return Ok(Some(r));
    }
    if let Some(r) = gaussian(e, x)? {
        return Ok(Some(r));
    }
    if let Some(r) = trig_substitution(e, x, depth, false)? {
        return Ok(Some(r));
    }
    if let Some(r) = trig_substitution(e, x, depth, true)? {
        return Ok(Some(r));
    }
    if let Kind::Call(name, args) = e.kind()
        && name.as_ref() == "abs"
        && let [u] = args.as_slice()
        && let Some((a, _)) = linear_in(u, x)?
    {
        return Ok(Some(Expr::mul(vec![u.clone(), e.clone()]).div(&Expr::mul(vec![Expr::int(2), a]))));
    }
    if has_call(e, &["sinh", "cosh"]) && !has_call(e, &["tanh"]) {
        let rewritten = expand(&hyperbolic_to_exp(e)?)?;
        if &rewritten != e {
            return int(&rewritten, x, depth + 1);
        }
    }
    Ok(None)
}

fn has_call(e: &Expr, names: &[&str]) -> bool {
    match e.kind() {
        Kind::Call(n, _) if names.contains(&n.as_ref()) => true,
        _ => e.children().iter().any(|c| has_call(c, names)),
    }
}

fn hyperbolic_to_exp(e: &Expr) -> MathResult<Expr> {
    if let Kind::Call(name, args) = e.kind()
        && let [u] = args.as_slice()
        && matches!(name.as_ref(), "sinh" | "cosh")
    {
        let (p, m) = (Expr::pow(&Expr::e(), u), Expr::pow(&Expr::e(), &u.neg()));
        let second = if name.as_ref() == "sinh" { m.neg() } else { m };
        return Ok(Expr::add(vec![p, second]).div(&Expr::int(2)));
    }
    e.map_children(hyperbolic_to_exp)
}

/// `tan(u)**n` (n >= 2), `sin(u)**-n` and `cos(u)**-n` (n >= 3), and `sin(u)**m * cos(u)**-n` or `cos(u)**m * sin(u)**-n`
/// with an even `m >= 2`, for a linear `u`. The reduction formulas are the standard ones (Stewart, Calculus, section
/// 7.2). In the mixed products `sin**2` becomes `1 - cos**2` (or the reverse) and the single powers are integrated.
fn reciprocal_trig_powers(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    // inside a trigonometric substitution the hyperbolic route gives the neater answer
    if x.as_sym() == Some("_theta") {
        return Ok(None);
    }
    let factors: Vec<Expr> = match e.kind() {
        Kind::Mul(fs) => fs.clone(),
        _ => vec![e.clone()],
    };
    // (function, exponent) for each factor, all with the same argument
    let mut parts: Vec<(&str, i64)> = Vec::new();
    let mut arg: Option<Expr> = None;
    for f in &factors {
        let (base, k) = match f.kind() {
            Kind::Pow(b, k) => (b, k.as_i64()),
            _ => (f, Some(1)),
        };
        let (Some(k), Kind::Call(name, args)) = (k, base.kind()) else { return Ok(None) };
        let ([u], name) = (args.as_slice(), &**name) else { return Ok(None) };
        let name = match name {
            "sin" => "sin",
            "cos" => "cos",
            "tan" => "tan",
            _ => return Ok(None),
        };
        if arg.get_or_insert_with(|| u.clone()) != u {
            return Ok(None);
        }
        parts.push((name, k));
    }
    let Some(u) = arg else { return Ok(None) };
    let Some((a, _)) = linear_in(&u, x)? else { return Ok(None) };
    // tan times sines and cosines is a product of sines and cosines alone
    if parts.len() > 1 && parts.iter().any(|(f, _)| *f == "tan") {
        let exponent = |name: &str| parts.iter().filter(|(f, _)| *f == name).map(|(_, k)| *k).sum::<i64>();
        let (m, n) = (exponent("sin") + exponent("tan"), exponent("cos") - exponent("tan"));
        parts = [("sin", m), ("cos", n)].into_iter().filter(|(_, k)| *k != 0).collect();
    }
    let anti = match parts.as_slice() {
        [("tan", n)] if (2..=40).contains(n) => tan_power(*n, &u)?,
        [(f @ ("sin" | "cos"), n)] if (-40..=-3).contains(n) => trig_power(*f == "sin", *n, &u)?,
        [(f1 @ ("sin" | "cos"), p), (f2 @ ("sin" | "cos"), q)] if f1 != f2 => {
            let ((m, n), neg_is_sin) = if *p > 0 { ((*p, *q), *f2 == "sin") } else { ((*q, *p), *f1 == "sin") };
            if m < 2 || m % 2 != 0 || m > 40 || !(-40..=-1).contains(&n) {
                return Ok(None);
            }
            // (1 - w**2)**(m/2) * w**n with w the function that has the negative power
            let half = m / 2;
            let mut total = Vec::new();
            let mut binom = 1i64;
            for i in 0..=half {
                let sign = if i % 2 == 0 { 1 } else { -1 };
                total.push(Expr::mul(vec![Expr::int(sign * binom), trig_power(neg_is_sin, n + 2 * i, &u)?]));
                binom = binom * (half - i) / (i + 1);
            }
            Expr::add(total)
        }
        _ => return Ok(None),
    };
    Ok(Some(expand(&anti.div(&a))?))
}

/// An antiderivative with respect to `u` of `tan(u)**n`, n >= 0: `tan**(n-1)/(n-1) - (the integral of tan**(n-2))`.
fn tan_power(n: i64, u: &Expr) -> MathResult<Expr> {
    guard(u)?;
    let tan = Expr::call("tan", vec![u.clone()]);
    Ok(match n {
        0 => u.clone(),
        1 => Expr::call("log", vec![Expr::call("cos", vec![u.clone()])]).neg(),
        _ => Expr::add(vec![Expr::pow(&tan, &Expr::int(n - 1)).div(&Expr::int(n - 1)), tan_power(n - 2, u)?.neg()]),
    })
}

/// An antiderivative with respect to `u` of `sin(u)**j` (or `cos(u)**j`) for any whole `j`. Negative powers use
/// `sec**n = sec**(n-2)*tan/(n-1) + (n-2)/(n-1) * sec**(n-2)` and its cosecant twin; the bases are `sec` and `csc`.
fn trig_power(is_sin: bool, j: i64, u: &Expr) -> MathResult<Expr> {
    guard(u)?;
    let (s, c) = (Expr::call("sin", vec![u.clone()]), Expr::call("cos", vec![u.clone()]));
    if j >= 0 {
        return trig_antiderivative(if is_sin { j } else { 0 }, if is_sin { 0 } else { j }, u);
    }
    let n = -j;
    Ok(match (is_sin, n) {
        // d/du [log(1 + sin) - log(cos)] = 1/cos, and d/du [log(1 - cos) - log(sin)] = 1/sin
        (false, 1) => Expr::add(vec![Expr::call("log", vec![Expr::add(vec![Expr::one(), s])]), Expr::call("log", vec![c]).neg()]),
        (true, 1) => Expr::add(vec![Expr::call("log", vec![Expr::add(vec![Expr::one(), c.neg()])]), Expr::call("log", vec![s]).neg()]),
        (false, 2) => s.div(&c),
        (true, 2) => c.div(&s).neg(),
        (false, _) => {
            let first = s.div(&Expr::pow(&c, &Expr::int(n - 1))).div(&Expr::int(n - 1));
            Expr::add(vec![first, Expr::mul(vec![Expr::rational(n - 2, n - 1).unwrap_or_else(Expr::one), trig_power(false, j + 2, u)?])])
        }
        (true, _) => {
            let first = c.div(&Expr::pow(&s, &Expr::int(n - 1))).div(&Expr::int(n - 1)).neg();
            Expr::add(vec![first, Expr::mul(vec![Expr::rational(n - 2, n - 1).unwrap_or_else(Expr::one), trig_power(true, j + 2, u)?])])
        }
    })
}

/// `sin(u)**m * cos(u)**n` for a linear `u` and whole `m, n >= 0` with `m + n >= 2` (and `1/cos**2`, `1/sin**2`).
fn trig_powers(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    let factors: Vec<Expr> = match e.kind() {
        Kind::Mul(fs) => fs.clone(),
        _ => vec![e.clone()],
    };
    let (mut m, mut n, mut arg) = (0i64, 0i64, None::<Expr>);
    for f in &factors {
        let (base, k) = match f.kind() {
            Kind::Pow(b, k) => (b.clone(), k.as_i64()),
            _ => (f.clone(), Some(1)),
        };
        let (Some((is_sin, u)), Some(k)) = (trig_arg(&base), k) else { return Ok(None) };
        if arg.get_or_insert_with(|| u.clone()) != &u {
            return Ok(None);
        }
        if k == -2 && factors.len() == 1 {
            let Some((a, _)) = linear_in(&u, x)? else { return Ok(None) };
            let anti = if is_sin { Expr::call("cos", vec![u.clone()]).div(&Expr::call("sin", vec![u])).neg() } else { Expr::call("tan", vec![u]) };
            return Ok(Some(anti.div(&a)));
        }
        if k < 1 {
            return Ok(None);
        }
        if is_sin { m += k } else { n += k }
    }
    let Some(u) = arg else { return Ok(None) };
    if m + n < 2 || m + n > 40 {
        return Ok(None);
    }
    let Some((a, _)) = linear_in(&u, x)? else { return Ok(None) };
    // expanded, so the nested reduction steps come out as one flat sum
    Ok(Some(expand(&trig_antiderivative(m, n, &u)?.div(&a))?))
}

/// An antiderivative with respect to `u` of `sin(u)**m * cos(u)**n`.
fn trig_antiderivative(m: i64, n: i64, u: &Expr) -> MathResult<Expr> {
    guard(u)?;
    let (s, c) = (Expr::call("sin", vec![u.clone()]), Expr::call("cos", vec![u.clone()]));
    let frac = |p: i64, q: i64| Expr::rational(p, q).unwrap_or_else(Expr::one);
    if m == 0 && n == 0 {
        return Ok(u.clone());
    }
    // an odd power peels one factor off: substitute w = the other function and integrate a polynomial in w
    let poly_in = |w_power: i64, k: i64, at: &Expr, sign: i64| -> MathResult<Expr> {
        let w = Expr::sym("_w");
        let p = expand(&Expr::mul(vec![
            Expr::pow(&w, &Expr::int(w_power)),
            Expr::pow(&Expr::add(vec![Expr::one(), Expr::pow(&w, &Expr::int(2)).neg()]), &Expr::int(k)),
        ]))?;
        let coeffs = crate::poly::to_poly(&p, &w)?.unwrap_or_default();
        let anti = Expr::add(
            coeffs.iter().enumerate().map(|(j, cj)| Expr::mul(vec![cj.clone(), Expr::pow(&w, &Expr::int(j as i64 + 1)), frac(1, j as i64 + 1)])).collect(),
        );
        Ok(Expr::mul(vec![Expr::int(sign), subs(&anti, &[(w, at.clone())])?]))
    };
    if n % 2 == 1 {
        return poly_in(m, (n - 1) / 2, &s, 1);
    }
    if m % 2 == 1 {
        return poly_in(n, (m - 1) / 2, &c, -1);
    }
    if n == 0 {
        let first = Expr::mul(vec![Expr::pow(&s, &Expr::int(m - 1)), c, frac(-1, m)]);
        return Ok(Expr::add(vec![first, Expr::mul(vec![frac(m - 1, m), trig_antiderivative(m - 2, 0, u)?])]));
    }
    if m == 0 {
        let first = Expr::mul(vec![Expr::pow(&c, &Expr::int(n - 1)), s, frac(1, n)]);
        return Ok(Expr::add(vec![first, Expr::mul(vec![frac(n - 1, n), trig_antiderivative(0, n - 2, u)?])]));
    }
    // both even, both positive: sin^m cos^n = sin^m cos^(n-2) - sin^(m+2) cos^(n-2)
    Ok(Expr::add(vec![trig_antiderivative(m, n - 2, u)?, trig_antiderivative(m + 2, n - 2, u)?.neg()]))
}

/// `exp(p) * sin(q)` and `exp(p) * cos(q)` with linear `p` and `q`.
fn exp_trig(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    let Kind::Mul(fs) = e.kind() else { return Ok(None) };
    let [f, g] = fs.as_slice() else { return Ok(None) };
    let (ex, tr) = if matches!(f.kind(), Kind::Pow(b, _) if b.as_sym() == Some(mathcraft_core::expr::SYM_E)) { (f, g) } else { (g, f) };
    let (Kind::Pow(b, p), Some((is_sin, q))) = (ex.kind(), trig_arg(tr)) else { return Ok(None) };
    if b.as_sym() != Some(mathcraft_core::expr::SYM_E) {
        return Ok(None);
    }
    let (Some((a, _)), Some((bb, _))) = (linear_in(p, x)?, linear_in(&q, x)?) else { return Ok(None) };
    let (s, c) = (Expr::call("sin", vec![q.clone()]), Expr::call("cos", vec![q]));
    let inner = if is_sin {
        Expr::add(vec![Expr::mul(vec![a.clone(), s]), Expr::mul(vec![bb.clone(), c]).neg()])
    } else {
        Expr::add(vec![Expr::mul(vec![a.clone(), c]), Expr::mul(vec![bb.clone(), s])])
    };
    let norm = Expr::add(vec![Expr::pow(&a, &Expr::int(2)), Expr::pow(&bb, &Expr::int(2))]);
    Ok(Some(Expr::mul(vec![ex.clone(), inner]).div(&norm)))
}

/// A quadratic `A*x**2 + B*x + C` with rational coefficients, as `(A, h, D)` with `q = A*(x + h)**2 + D`.
fn complete_square(q: &Expr, x: &Expr) -> MathResult<Option<(Expr, Expr, Expr)>> {
    let Some(c) = crate::poly::to_poly(q, x)? else { return Ok(None) };
    let [c0, c1, c2] = c.as_slice() else { return Ok(None) };
    if [c0, c1, c2].iter().any(|t| t.as_num().is_none_or(|n| !n.is_exact())) || c2.is_zero() {
        return Ok(None);
    }
    square_form(c0, c1, c2)
}

/// [`complete_square`] with coefficients that may hold parameters.
fn square_form(c0: &Expr, c1: &Expr, c2: &Expr) -> MathResult<Option<(Expr, Expr, Expr)>> {
    let h = c1.div(&Expr::mul(vec![Expr::int(2), c2.clone()]));
    let d = expand(&Expr::add(vec![c0.clone(), Expr::mul(vec![c2.clone(), Expr::pow(&h, &Expr::int(2))]).neg()]))?;
    Ok(Some((c2.clone(), h, d)))
}

/// `1/sqrt(q)` and `sqrt(q)` for a quadratic `q`.
fn quadratic_root(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    let Kind::Pow(q, k) = e.kind() else { return Ok(None) };
    let inverse = if *k == Expr::rational(-1, 2).unwrap_or_else(Expr::zero) {
        true
    } else if *k == Expr::half() {
        false
    } else {
        return Ok(None);
    };
    let Some((a, h, d)) = complete_square(q, x)? else { return Ok(None) };
    let (Some(sa), Some(sd)) = (sign_of(&a), sign_of(&d)) else { return Ok(None) };
    let v = Expr::add(vec![x.clone(), h]);
    let sqrt = |t: &Expr| Expr::pow(t, &Expr::half());
    let inv = match (sa, sd) {
        (1, 1) => Expr::call("asinh", vec![Expr::mul(vec![v.clone(), sqrt(&a.div(&d))])]).div(&sqrt(&a)),
        (1, -1) => Expr::call("log", vec![Expr::add(vec![Expr::mul(vec![sqrt(&a), v.clone()]), sqrt(q)])]).div(&sqrt(&a)),
        (-1, 1) => Expr::call("asin", vec![Expr::mul(vec![v.clone(), sqrt(&a.neg().div(&d))])]).div(&sqrt(&a.neg())),
        _ => return Ok(None),
    };
    if inverse {
        return Ok(Some(inv));
    }
    // ∫ sqrt(q) = v*sqrt(q)/2 + D/2 * ∫ 1/sqrt(q)
    Ok(Some(Expr::add(vec![Expr::mul(vec![v, sqrt(q), Expr::half()]), Expr::mul(vec![d, Expr::half(), inv])])))
}

/// `n` when `k` is `n/2` for an odd `n`.
fn half_odd(k: &Expr) -> Option<i64> {
    let n = k.as_num()?;
    let twice = n.mul(&Num::int(2));
    (twice.is_integer() && !n.is_integer()).then(|| twice.as_i64()).flatten()
}

/// The base of the first half-integer power of a non-constant expression, as in `(1 - x**2)**(-1/2)`.
fn root_base(e: &Expr, x: &Expr) -> Option<Expr> {
    match e.kind() {
        Kind::Pow(b, k) if b.contains(x) && half_odd(k).is_some() => Some(b.clone()),
        _ => e.children().iter().find_map(|c| root_base(c, x)),
    }
}

/// Replace `x` and the powers of `sqrt(q)` by their expressions in the substitution angle.
fn rewrite_for_angle(e: &Expr, x: &Expr, q: &Expr, root: &Expr, x_of_t: &Expr) -> MathResult<Expr> {
    guard(e)?;
    if e == x {
        return Ok(x_of_t.clone());
    }
    if let Kind::Pow(b, k) = e.kind()
        && b == q
        && let Some(n) = half_odd(k)
    {
        return Ok(Expr::pow(root, &Expr::int(n)));
    }
    e.map_children(|c| rewrite_for_angle(c, x, q, root, x_of_t))
}

/// Trigonometric substitution for odd powers of `sqrt(q)` with a quadratic `q = a*(x + h)**2 + d` and any other factors in `x`:
/// `d - |a| v**2` uses `v = A*sin(t)`, `d + a v**2` uses `v = A*tan(t)`. The angle integral is done by `int` and turned back into `x`.
fn trig_substitution(e: &Expr, x: &Expr, depth: u32, hyperbolic: bool) -> MathResult<Option<Expr>> {
    let Some(q) = root_base(e, x) else { return Ok(None) };
    let Some((a, h, d)) = complete_square(&q, x)? else { return Ok(None) };
    let (Some(sa), Some(sd)) = (sign_of(&a), sign_of(&d)) else { return Ok(None) };
    if sd != 1 || (hyperbolic && sa != 1) {
        return Ok(None);
    }
    let t = Expr::sym("_theta");
    if hyperbolic {
        return hyperbolic_substitution(e, x, depth, (&q, &a, &h, &d), &t);
    }
    let (sin, cos) = (Expr::call("sin", vec![t.clone()]), Expr::call("cos", vec![t.clone()]));
    let sqrt = |u: &Expr| Expr::pow(u, &Expr::half());
    let amp = sqrt(&d.div(&if sa == -1 { a.neg() } else { a.clone() }));
    let sec = Expr::pow(&cos, &Expr::int(-1));
    // (v as a function of t, sqrt(q) as a function of t, dv/dt)
    let (v_t, root_t, dv) = if sa == -1 {
        (Expr::mul(vec![amp.clone(), sin.clone()]), Expr::mul(vec![sqrt(&d), cos.clone()]), Expr::mul(vec![amp.clone(), cos.clone()]))
    } else {
        (
            Expr::mul(vec![amp.clone(), sin.clone(), sec.clone()]),
            Expr::mul(vec![sqrt(&d), sec.clone()]),
            Expr::mul(vec![amp.clone(), Expr::pow(&cos, &Expr::int(-2))]),
        )
    };
    let x_t = Expr::add(vec![v_t, h.neg()]);
    let integrand = expand(&Expr::mul(vec![rewrite_for_angle(e, x, &q, &root_t, &x_t)?, dv]))?;
    let Some(anti) = int(&integrand, &t, depth + 1)? else { return Ok(None) };
    if anti.contains(x) {
        return Ok(None);
    }
    let anti = crate::trig::expand_trig(&anti)?;
    let v = Expr::add(vec![x.clone(), h]);
    let ratio = v.div(&amp);
    let root_q = sqrt(&q);
    let (sin_x, cos_x, angle) = if sa == -1 {
        (ratio.clone(), root_q.div(&sqrt(&d)), Expr::call("asin", vec![ratio.clone()]))
    } else {
        let cos_x = sqrt(&d).div(&root_q);
        (Expr::mul(vec![ratio.clone(), cos_x.clone()]), cos_x, Expr::call("atan", vec![ratio.clone()]))
    };
    let tan_x = sin_x.div(&cos_x);
    let back = subs(&anti, &[(sin, sin_x), (cos, cos_x), (Expr::call("tan", vec![t.clone()]), tan_x), (t, angle)])?;
    Ok(Some(back))
}

/// `d + a*v**2` with `v = x + h`: substitute `v = A*sinh(t)`, so `sqrt(q)` is `sqrt(d)*cosh(t)`; the exponentials of the result turn back into `x`.
fn hyperbolic_substitution(e: &Expr, x: &Expr, depth: u32, (q, a, h, d): (&Expr, &Expr, &Expr, &Expr), t: &Expr) -> MathResult<Option<Expr>> {
    let sqrt = |u: &Expr| Expr::pow(u, &Expr::half());
    let amp = sqrt(&d.div(a));
    let (sinh, cosh) = (Expr::call("sinh", vec![t.clone()]), Expr::call("cosh", vec![t.clone()]));
    let x_t = Expr::add(vec![Expr::mul(vec![amp.clone(), sinh]), h.neg()]);
    let root_t = Expr::mul(vec![sqrt(d), cosh.clone()]);
    let integrand = expand(&Expr::mul(vec![rewrite_for_angle(e, x, q, &root_t, &x_t)?, Expr::mul(vec![amp.clone(), cosh])]))?;
    let Some(anti) = int(&integrand, t, depth + 1)? else { return Ok(None) };
    let w = Expr::add(vec![x.clone(), h.clone()]).div(&amp);
    let r = sqrt(q).div(&sqrt(d));
    fn back(e: &Expr, t: &Expr, w: &Expr, r: &Expr) -> MathResult<Expr> {
        guard(e)?;
        if e == t {
            return Ok(Expr::call("asinh", vec![w.clone()]));
        }
        match e.kind() {
            Kind::Pow(b, k) if b.as_sym() == Some(mathcraft_core::expr::SYM_E) => {
                let (c, rest) = k.split_coeff();
                if &rest == t
                    && let Some(n) = c.as_i64()
                {
                    // e**t is w + r and e**(-t) is r - w, because r**2 - w**2 is 1
                    let base = if n >= 0 { Expr::add(vec![w.clone(), r.clone()]) } else { Expr::add(vec![r.clone(), w.neg()]) };
                    return Ok(Expr::pow(&base, &Expr::int(n.abs())));
                }
            }
            Kind::Call(name, args) if args.as_slice() == std::slice::from_ref(t) => match &**name {
                "sinh" => return Ok(w.clone()),
                "cosh" => return Ok(r.clone()),
                _ => {}
            },
            _ => {}
        }
        e.map_children(|c| back(c, t, w, r))
    }
    let out = back(&anti, t, &w, &r)?;
    (!out.contains(t)).then(|| crate::simplify::simplify(&out)).transpose()
}

/// `exp(-a*(x + h)**2 + D)` with a positive `a`: a multiple of `erf`; with a negative one (`exp(x**2)`), of `erfi`.
fn gaussian(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    let Kind::Pow(b, k) = e.kind() else { return Ok(None) };
    if b.as_sym() != Some(mathcraft_core::expr::SYM_E) {
        return Ok(None);
    }
    let Some((a, h, d)) = complete_square(k, x)? else { return Ok(None) };
    let (name, curve) = match sign_of(&a) {
        Some(-1) => ("erf", a.neg()),
        Some(1) => ("erfi", a),
        _ => return Ok(None),
    };
    let r = Expr::pow(&curve, &Expr::half());
    let v = Expr::add(vec![x.clone(), h]);
    let scale = Expr::mul(vec![Expr::pow(&Expr::e(), &d), Expr::pow(&Expr::pi(), &Expr::half()), Expr::half()]).div(&r);
    Ok(Some(Expr::mul(vec![scale, Expr::call(name, vec![Expr::mul(vec![r, v])])])))
}

/// Antiderivatives that need the sign of a parameter: `c*exp(a*(x + h)**2 + d)` with negative `a`, and
/// `c/(a*(x + h)**2 + d)` with positive `a` and `d`.
fn with_parameters(e: &Expr, x: &Expr, asm: &Assumptions) -> MathResult<Option<Expr>> {
    let factors = match e.kind() {
        Kind::Mul(fs) => fs.clone(),
        _ => vec![e.clone()],
    };
    let (vars, consts): (Vec<Expr>, Vec<Expr>) = factors.into_iter().partition(|f| f.contains(x));
    let [core] = vars.as_slice() else { return Ok(None) };
    let Kind::Pow(b, k) = core.kind() else { return Ok(None) };
    let sign = |u: &Expr| crate::assume::sign_of(u, asm);
    let quadratic = |q: &Expr| -> MathResult<Option<(Expr, Expr, Expr)>> {
        let Some(c) = to_poly(q, x)? else { return Ok(None) };
        let [c0, c1, c2] = c.as_slice() else { return Ok(None) };
        square_form(c0, c1, c2)
    };
    let root = |u: &Expr| Expr::pow(u, &Expr::half());
    let found = if b.as_sym() == Some(mathcraft_core::expr::SYM_E) {
        let Some((a, h, d)) = quadratic(k)? else { return Ok(None) };
        if sign(&a) != Some(Sign::Neg) {
            return Ok(None);
        }
        // sqrt(1/(2*s**2)) as sqrt(2)/(2*s) when s is known positive
        let width = a.neg();
        let r = match width.kind() {
            Kind::Mul(fs) if fs.iter().all(|f| sign(f) == Some(Sign::Pos)) => Expr::mul(fs.iter().map(&root).collect()),
            _ => root(&width),
        };
        let r = crate::assume::refine(&r, asm)?;
        let erf = Expr::call("erf", vec![Expr::mul(vec![r.clone(), Expr::add(vec![x.clone(), h])])]);
        Expr::mul(vec![Expr::pow(&Expr::e(), &d), root(&Expr::pi()), Expr::half(), erf]).div(&r)
    } else {
        let Some((a, h, d)) = (if k.as_i64() == Some(-1) { quadratic(b)? } else { None }) else { return Ok(None) };
        if sign(&a) != Some(Sign::Pos) || sign(&d) != Some(Sign::Pos) {
            return Ok(None);
        }
        let (ra, rd) = (root(&a), root(&d));
        let atan = Expr::call("atan", vec![Expr::mul(vec![ra.clone(), Expr::add(vec![x.clone(), h])]).div(&rd)]);
        atan.div(&Expr::mul(vec![ra, rd]))
    };
    Ok(Some(Expr::mul(vec![Expr::mul(consts), found])))
}

/// `(is_sin, u)` when `e` is `sin(u)` or `cos(u)`.
fn trig_arg(e: &Expr) -> Option<(bool, Expr)> {
    match e.kind() {
        Kind::Call(name, args) => match (name.as_ref(), args.as_slice()) {
            ("sin", [u]) => Some((true, u.clone())),
            ("cos", [u]) => Some((false, u.clone())),
            _ => None,
        },
        _ => None,
    }
}

/// `x**n * g(x)` where `g` is sin, cos, sinh, cosh, exp of a linear argument, or `log(x)`: integration by parts.
fn by_parts(fs: &[Expr], x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    let [a, b] = fs else { return Ok(None) };
    // x**r log x for a rational r other than -1
    for (m, g) in [(a, b), (b, a)] {
        if let Kind::Pow(base, r) = m.kind()
            && base == x
            && r.as_num().is_some_and(|n| n.is_exact() && !n.is_integer())
            && matches!(g.kind(), Kind::Call(n, args) if &**n == "log" && args.first() == Some(x))
        {
            let r1 = Expr::add(vec![r.clone(), Expr::one()]);
            let xp = Expr::pow(x, &r1);
            let first = Expr::mul(vec![xp.clone(), g.clone()]).div(&r1);
            return Ok(Some(Expr::add(vec![first, xp.div(&Expr::pow(&r1, &Expr::int(2))).neg()])));
        }
    }
    let (mono, g) = if power_of_x(a, x).is_some() { (a, b) } else { (b, a) };
    let Some(n) = power_of_x(mono, x) else { return Ok(None) };
    if let Kind::Call(name, args) = g.kind()
        && name.as_ref() == "log"
        && args.first() == Some(x)
        && n != -1
    {
        // ∫ x^n log x = x^(n+1)/(n+1) log x - x^(n+1)/(n+1)^2
        let n1 = Expr::int(n + 1);
        let xp = Expr::pow(x, &n1);
        let first = Expr::mul(vec![xp.clone(), g.clone()]).div(&n1);
        let second = xp.div(&Expr::pow(&n1, &Expr::int(2))).neg();
        return Ok(Some(Expr::add(vec![first, second])));
    }
    if n >= 2
        && let Kind::Pow(base, k) = g.kind()
        && base.as_sym() == Some(mathcraft_core::expr::SYM_E)
        && let Some(poly) = to_poly(k, x)?
        && let [z0, z1, c2] = poly.as_slice()
        && z0.is_zero()
        && z1.is_zero()
        && !c2.contains(x)
    {
        // ∫ x^n e^(c x²) = x^(n-1) e^(c x²) / (2c) - (n-1)/(2c) ∫ x^(n-2) e^(c x²)
        let rest = Expr::mul(vec![Expr::pow(x, &Expr::int(n - 2)), g.clone()]);
        if let Some(r) = int(&rest, x, depth + 1)? {
            let two_c = Expr::mul(vec![Expr::int(2), c2.clone()]);
            let first = Expr::mul(vec![Expr::pow(x, &Expr::int(n - 1)), g.clone()]).div(&two_c);
            let second = Expr::mul(vec![Expr::int(n - 1), r]).div(&two_c).neg();
            return Ok(Some(Expr::add(vec![first, second])));
        }
    }
    let by_parts_ok = match g.kind() {
        Kind::Call(name, _) => matches!(name.as_ref(), "sin" | "cos" | "sinh" | "cosh"),
        Kind::Pow(base, _) => base.as_sym() == Some(mathcraft_core::expr::SYM_E),
        _ => false,
    };
    if !by_parts_ok || n < 1 {
        return Ok(None);
    }
    let Some(big_g) = elementary(g, x)? else { return Ok(None) };
    // ∫ x^n g = x^n G - n ∫ x^(n-1) G
    let rest = Expr::mul(vec![Expr::pow(x, &Expr::int(n - 1)), big_g.clone()]);
    let Some(r) = int(&rest, x, depth + 1)? else { return Ok(None) };
    let total = Expr::add(vec![Expr::mul(vec![mono.clone(), big_g]), Expr::mul(vec![Expr::int(-n), r])]);
    Ok(Some(expand(&total)?))
}

/// `x**n * exp(p) * sin(q)` (or `cos`) with linear `p` and `q`: by parts with `u = x**n`, using the closed form of
/// `∫ exp(p) sin(q)`, so `∫ x^n E = x^n F - n ∫ x^(n-1) F`. Each step lowers `n` until `exp_trig` finishes it.
fn poly_exp_trig(fs: &[Expr], x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    if fs.len() != 3 || depth >= MAX_INT_DEPTH + 4 {
        return Ok(None);
    }
    for (i, mono) in fs.iter().enumerate() {
        let Some(n) = power_of_x(mono, x).filter(|n| *n >= 1) else { continue };
        let rest = Expr::mul(fs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| f.clone()).collect());
        let Some(big_f) = exp_trig(&rest, x)? else { continue };
        let lower = expand(&Expr::mul(vec![Expr::pow(x, &Expr::int(n - 1)), big_f.clone()]))?;
        let Some(r) = int(&lower, x, depth + 1)? else { continue };
        let total = Expr::add(vec![Expr::mul(vec![mono.clone(), big_f]), Expr::mul(vec![Expr::int(-n), r])]);
        return Ok(Some(expand(&total)?));
    }
    Ok(None)
}

/// Functions that are easier to differentiate than to integrate: `log(x)`, `atan(x)`, `asin(x)` and friends.
fn is_inverse_function(f: &Expr, x: &Expr) -> bool {
    matches!(f.kind(), Kind::Call(name, args) if matches!(name.as_ref(), "log" | "atan" | "asin" | "acos" | "asinh" | "acosh" | "atanh") && args.first() == Some(x))
}

/// `p(x) * f(x)` with `f` an inverse function and `p` a power of `x`: by parts with `u = f`, so
/// `∫ p f = P f - ∫ P f'` where `P = ∫ p`.
fn parts_inverse(fs: &[Expr], x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    let [a, b] = fs else { return Ok(None) };
    if depth >= MAX_INT_DEPTH {
        return Ok(None);
    }
    for (f, r) in [(a, b), (b, a)] {
        if !is_inverse_function(f, x) || power_of_x(r, x).is_none_or(|n| n == -1) {
            continue;
        }
        let Some(big_p) = int(r, x, depth + 1)? else { continue };
        let rest = expand(&Expr::mul(vec![big_p.clone(), d(f, x)?]))?;
        let Some(ri) = int(&rest, x, depth + 1)? else { continue };
        return Ok(Some(expand(&Expr::add(vec![Expr::mul(vec![big_p, f.clone()]), ri.neg()]))?));
    }
    Ok(None)
}

/// `log(x) ** k` for an integer `k >= 2`: `∫ log^k = x log^k - k ∫ log^(k-1)`.
fn log_power(e: &Expr, x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    let Kind::Pow(base, k) = e.kind() else { return Ok(None) };
    let (Kind::Call(name, args), Some(k)) = (base.kind(), k.as_i64()) else { return Ok(None) };
    if name.as_ref() != "log" || args.first() != Some(x) || !(2..=12).contains(&k) || depth >= MAX_INT_DEPTH {
        return Ok(None);
    }
    let Some(r) = int(&Expr::pow(base, &Expr::int(k - 1)), x, depth + 1)? else { return Ok(None) };
    Ok(Some(Expr::add(vec![Expr::mul(vec![x.clone(), e.clone()]), Expr::mul(vec![Expr::int(-k), r])])))
}

/// Exponentials of one argument `c*x`: `u = exp(c*x)`, `dx = du / (c u)`.
fn exp_substitution(e: &Expr, x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    fn exponents(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
        if let Kind::Pow(b, k) = e.kind()
            && b.as_sym() == Some(mathcraft_core::expr::SYM_E)
            && k.contains(x)
        {
            out.push(k.clone());
        }
        for c in e.children() {
            exponents(&c, x, out);
        }
    }
    let mut atoms = Vec::new();
    exponents(e, x, &mut atoms);
    atoms.dedup();
    let w = Expr::sym("_u");
    for atom in atoms {
        let Some(step) = crate::solve::exp_step(&Expr::pow(&Expr::e(), &atom)) else { continue };
        if step.is_zero() || atom.split_coeff().1 != *x {
            continue;
        }
        let Some(replaced) = crate::solve::replace_exp(e, x, &step, &w) else { continue };
        if replaced.contains(x) {
            continue;
        }
        let q = replaced.div(&Expr::mul(vec![step.clone(), w.clone()]));
        if let Some(f) = int(&q, &w, depth + 1)? {
            return Ok(Some(subs(&f, &[(w, Expr::pow(&Expr::e(), &Expr::mul(vec![step, x.clone()])))])?));
        }
    }
    Ok(None)
}

fn power_of_x(e: &Expr, x: &Expr) -> Option<i64> {
    match e.kind() {
        Kind::Sym(_) if e == x => Some(1),
        Kind::Pow(b, k) if b == x => k.as_i64(),
        _ => None,
    }
}

/// Try substituting `u` for each candidate inner expression: `∫ f(u) u' dx = ∫ f(w) dw`.
fn u_substitution(e: &Expr, x: &Expr, depth: u32) -> MathResult<Option<Expr>> {
    let mut cands: Vec<Expr> = Vec::new();
    collect_inner(e, x, &mut cands);
    cands.sort_by_key(|c| std::cmp::Reverse(c.size()));
    cands.dedup();
    let w = Expr::sym("_u");
    if let Some(r) = exp_substitution(e, x, depth)? {
        return Ok(Some(r));
    }
    for u in cands.into_iter().take(8) {
        // a linear inner argument a*x + b: x = (u - b)/a, dx = du/a
        if let Some((a, b)) = linear_in(&u, x)? {
            let back = Expr::add(vec![w.clone(), b.neg()]).div(&a);
            let q = expand(&subs(e, &[(x.clone(), back)])?.div(&a))?;
            if !q.contains(x)
                && let Some(f) = int(&q, &w, depth + 1)?
            {
                return Ok(Some(subs(&f, &[(w, u)])?));
            }
        }
        let du = d(&u, x)?;
        if du.is_zero() {
            continue;
        }
        let q = subs(&e.div(&du), &[(u.clone(), w.clone())])?;
        if q.contains(x) {
            continue;
        }
        if let Some(f) = int(&q, &w, depth + 1)? {
            return Ok(Some(subs(&f, &[(w, u)])?));
        }
    }
    Ok(None)
}

fn collect_inner(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
    match e.kind() {
        Kind::Pow(b, k) => {
            if b.contains(x) && b != x {
                out.push(b.clone());
            }
            if k.contains(x) && k != x {
                out.push(k.clone());
            }
        }
        Kind::Call(_, args) => {
            out.extend(args.iter().filter(|a| a.contains(x) && *a != x).cloned());
            if args.iter().any(|a| a.contains(x)) {
                out.push(e.clone());
            }
        }
        _ => {}
    }
    for c in e.children() {
        collect_inner(&c, x, out);
    }
}

/// What the antiderivative does at one end of a piece of the interval.
enum End {
    Value(Expr),
    Infinite,
    Unknown,
}

/// Real points in `[lo, hi]` where the integrand may blow up: zeros of its denominator, and of the cosine or sine
/// under `tan`, `sec`, `cot` and `csc`. Trigonometric zeros are the principal ones (one period), so a long interval can miss some.
fn poles_between(e: &Expr, x: &Expr, lo: f64, hi: f64) -> Vec<(f64, Expr)> {
    let dens = denominators(e, x);
    let none = |_: &str| None;
    let mut out: Vec<(f64, Expr)> = Vec::new();
    for d in dens {
        let Ok(roots) = crate::solve::solve(&d, x) else { continue };
        for r in roots {
            if let Ok(v) = eval_f64(&r, &none)
                && (lo..=hi).contains(&v)
                && !out.iter().any(|(w, _)| (w - v).abs() < 1e-12)
            {
                out.push((v, r));
            }
        }
    }
    out.sort_by(|p, q| p.0.total_cmp(&q.0));
    out
}

/// What can vanish below the integrand.
fn denominators(e: &Expr, x: &Expr) -> Vec<Expr> {
    let mut dens = Vec::new();
    if let Ok((_, den)) = together_deep(e)
        && den.contains(x)
    {
        dens.push(den);
    }
    trig_denominators(e, x, &mut dens);
    dens
}

/// `to - from` for the ends of an interval, which may be infinite.
fn sign_between(from: &Expr, to: &Expr, asm: &Assumptions) -> Option<Sign> {
    let minus_oo = Expr::infinity().neg();
    if *to == Expr::infinity() || *from == minus_oo {
        return Some(Sign::Pos);
    }
    if *from == Expr::infinity() || *to == minus_oo {
        return Some(Sign::Neg);
    }
    let difference = Expr::add(vec![to.clone(), from.neg()]);
    match crate::util::sign_of(&difference) {
        Some(1) => Some(Sign::Pos),
        Some(-1) => Some(Sign::Neg),
        Some(_) => Some(Sign::Zero),
        None => crate::assume::sign_of(&difference, asm),
    }
}

/// `i` times something real and not zero (also written as the root of a negative), plus anything real: off the real axis.
fn is_complex(r: &Expr, asm: &Assumptions) -> bool {
    let terms = match r.kind() {
        Kind::Add(ts) => ts.clone(),
        _ => vec![r.clone()],
    };
    let imaginary_unit =
        |f: &Expr| *f == Expr::imag() || matches!(f.kind(), Kind::Pow(b, k) if half_odd(k).is_some() && crate::assume::sign_of(b, asm) == Some(Sign::Neg));
    let mut off_axis = 0;
    for term in &terms {
        let factors = match term.kind() {
            Kind::Mul(fs) => fs.clone(),
            _ => vec![term.clone()],
        };
        if factors.iter().filter(|f| imaginary_unit(f)).count() == 1
            && factors.iter().all(|f| imaginary_unit(f) || matches!(crate::assume::sign_of(f, asm), Some(Sign::Pos | Sign::Neg)))
        {
            off_axis += 1;
        } else if !is_real(term, asm) {
            return false;
        }
    }
    off_axis == 1
}

/// Whether `r` is certainly real: no `i`, and roots and logarithms only of what cannot be negative.
fn is_real(r: &Expr, asm: &Assumptions) -> bool {
    let here = match r.kind() {
        Kind::Pow(b, k) if k.as_num().is_none_or(|n| !n.is_integer()) => matches!(crate::assume::sign_of(b, asm), Some(Sign::Pos | Sign::NonNeg | Sign::Zero)),
        Kind::Call(name, args) if &**name == "log" => args.first().is_some_and(|u| crate::assume::sign_of(u, asm) == Some(Sign::Pos)),
        _ => *r != Expr::imag(),
    };
    here && r.children().iter().all(|c| is_real(c, asm))
}

/// A quadratic `a*(x + h)**2 + d` with `a` and `d` of the same sign.
fn never_zero(q: &Expr, x: &Expr, asm: &Assumptions) -> MathResult<bool> {
    let Some(c) = to_poly(q, x)? else { return Ok(false) };
    let [c0, c1, c2] = c.as_slice() else { return Ok(false) };
    let Some((a, _, d)) = square_form(c0, c1, c2)? else { return Ok(false) };
    let sign = |u: &Expr| crate::assume::sign_of(u, asm);
    Ok(matches!((sign(&a), sign(&d)), (Some(Sign::Pos), Some(Sign::Pos)) | (Some(Sign::Neg), Some(Sign::Neg))))
}

/// Poles whose position involves a parameter, which the numeric search cannot place: those known to lie inside the
/// interval. When the declared signs do not settle where one lies, the integral has no single answer.
fn symbolic_poles(e: &Expr, x: &Expr, a: &Expr, b: &Expr, asm: &Assumptions) -> MathResult<Vec<Expr>> {
    let mut inside: Vec<Expr> = Vec::new();
    for den in denominators(e, x) {
        // a denominator of one sign everywhere, such as (x + 1)**2 + a with positive a, has no poles
        if matches!(crate::assume::sign_of(&den, asm), Some(Sign::Pos | Sign::Neg)) || never_zero(&den, x, asm)? {
            continue;
        }
        let Ok(roots) = crate::solve::solve(&den, x) else { continue };
        for r in roots {
            let parameter = r.free_symbols().iter().any(|n| !matches!(&**n, "pi" | "E" | "I" | "oo"));
            let ends_known = [a, b].iter().all(|end| end.free_symbols().iter().all(|n| matches!(&**n, "pi" | "E" | "oo")));
            if is_complex(&r, asm) || (!parameter && ends_known) {
                continue;
            }
            let real = !parameter || is_real(&r, asm);
            let (above, below) = if real { (sign_between(a, &r, asm), sign_between(&r, b, asm)) } else { (None, None) };
            let positive = |s: Option<Sign>| s == Some(Sign::Pos);
            let negative = |s: Option<Sign>| s == Some(Sign::Neg);
            // a root at an end, or beyond one, is left to the one-sided limits there
            let outside = [above, below].contains(&Some(Sign::Zero))
                || (matches!(above, Some(Sign::Neg | Sign::NonPos)) && positive(below))
                || (positive(above) && matches!(below, Some(Sign::Neg | Sign::NonPos)));
            if (positive(above) && positive(below)) || (negative(above) && negative(below)) {
                if !inside.contains(&r) {
                    inside.push(r);
                }
            } else if !outside && (parameter || !ends_known) {
                // a pole at a fixed place, but an end that is a symbol: where the pole lies depends on that symbol too
                let hint = crate::assume::undeclared(&[&r, a, b], x, asm).unwrap_or_else(|| "give the parameter a value".to_string());
                return Err(MathError::unsupported(format!("whether the pole at {x} = {r} lies inside the interval is not known; {hint}")));
            }
        }
    }
    Ok(inside)
}

/// Points strictly inside `(lo, hi)` where the argument of a `tan` in `f` (linear in `x`) is an odd multiple of `pi/2`.
fn tan_jumps(f: &Expr, x: &Expr, lo: f64, hi: f64) -> MathResult<Vec<(f64, Expr)>> {
    fn args(e: &Expr, out: &mut Vec<Expr>) {
        if let Kind::Call(name, a) = e.kind()
            && &**name == "tan"
            && let [g] = a.as_slice()
        {
            out.push(g.clone());
        }
        e.children().iter().for_each(|c| args(c, out));
    }
    let mut gs = Vec::new();
    args(f, &mut gs);
    let none = |_: &str| None;
    let mut out: Vec<(f64, Expr)> = Vec::new();
    for g in gs {
        let Some((a, b)) = linear_in(&g, x)? else { continue };
        let (Ok(av), Ok(bv)) = (eval_f64(&a, &none), eval_f64(&b, &none)) else { continue };
        // k from the interval ends: av*x + bv = pi/2 + k*pi
        let ks = [(av * lo + bv - std::f64::consts::FRAC_PI_2) / std::f64::consts::PI, (av * hi + bv - std::f64::consts::FRAC_PI_2) / std::f64::consts::PI];
        let (k0, k1) = (ks[0].min(ks[1]).floor() as i64, ks[0].max(ks[1]).ceil() as i64);
        if k1 - k0 > 64 {
            continue;
        }
        for k in k0..=k1 {
            let angle = Expr::add(vec![Expr::mul(vec![Expr::half(), Expr::pi()]), Expr::mul(vec![Expr::int(k), Expr::pi()])]);
            let at = expand(&Expr::add(vec![angle, b.neg()]).div(&a))?;
            if let Ok(v) = eval_f64(&at, &none)
                && v > lo
                && v < hi
                && !out.iter().any(|(w, _)| (w - v).abs() < 1e-12)
            {
                out.push((v, at));
            }
        }
    }
    Ok(out)
}

pub(crate) fn trig_denominators(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
    if let Kind::Call(name, args) = e.kind()
        && let [g] = args.as_slice()
        && g.contains(x)
    {
        let below = match &**name {
            "tan" | "sec" => Some("cos"),
            "cot" | "csc" => Some("sin"),
            _ => None,
        };
        if let Some(b) = below {
            out.push(Expr::call(b, vec![g.clone()]));
        }
    }
    for c in e.children() {
        trig_denominators(&c, x, out);
    }
}

/// Definite integral over `[a, b]`: exact via an antiderivative when possible, otherwise numeric for numeric limits.
/// A pole inside the interval splits it, and an infinite one-sided limit of the antiderivative means the integral diverges.
pub fn integrate_definite(e: &Expr, x: &Expr, a: &Expr, b: &Expr) -> MathResult<Expr> {
    integrate_definite_with(e, x, a, b, &Assumptions::new())
}

/// [`integrate_definite`] using what is declared about the other symbols.
pub fn integrate_definite_with(e: &Expr, x: &Expr, a: &Expr, b: &Expr, asm: &Assumptions) -> MathResult<Expr> {
    require_symbol(x)?;
    if a.is_zero()
        && *b == Expr::infinity()
        && let Some(v) = log_times_rational(e, x)?
    {
        return Ok(v);
    }
    let none = |_: &str| None;
    let antiderivative = match int(e, x, 0)? {
        Some(f) => Some(f),
        None => with_parameters(e, x, asm)?,
    };
    if let Some(f) = antiderivative {
        let inside_symbolic = symbolic_poles(e, x, a, b, asm)?;
        // An endpoint where the antiderivative is not defined (oo, or a pole) is replaced by a one-sided limit.
        let end = |f: &Expr, at: &Expr, side: crate::limits::Side| -> End {
            match subs(f, &[(x.clone(), at.clone())]) {
                Ok(direct) if !has_singularity(&direct) => return End::Value(direct),
                _ => {}
            }
            match crate::limits::limit_side_with(f, x, at, side, asm) {
                Ok(v) if has_singularity(&v) => End::Infinite,
                Ok(v) => End::Value(v),
                Err(_) => End::Unknown,
            }
        };
        let mut points = vec![a.clone()];
        if let [pole] = inside_symbolic.as_slice() {
            points.push(pole.clone());
        } else if !inside_symbolic.is_empty() {
            return Err(MathError::unsupported("several poles that depend on parameters lie inside the interval"));
        } else if let (Ok(lo), Ok(hi)) = (eval_f64(a, &none), eval_f64(b, &none)) {
            let (low, high) = (lo.min(hi), lo.max(hi));
            let mut inside: Vec<(f64, Expr)> = poles_between(e, x, low, high).into_iter().filter(|(v, _)| *v > low && *v < high).collect();
            // tan in the antiderivative (from the half-angle substitution) jumps where its argument passes pi/2 + k*pi
            inside.extend(tan_jumps(&f, x, low, high)?);
            inside.sort_by(|p, q| p.0.total_cmp(&q.0));
            inside.dedup_by(|p, q| (p.0 - q.0).abs() < 1e-12);
            if lo > hi {
                inside.reverse();
            }
            points.extend(inside.into_iter().map(|(_, r)| r));
        }
        points.push(b.clone());
        let mut parts = Vec::new();
        let mut known = true;
        for w in points.windows(2) {
            if let [p, q] = w {
                // an interval written backwards is approached from the other sides
                let backwards = sign_between(a, b, asm) == Some(Sign::Neg) && !inside_symbolic.is_empty();
                let (upper, lower) =
                    if backwards { (crate::limits::Side::Right, crate::limits::Side::Left) } else { (crate::limits::Side::Left, crate::limits::Side::Right) };
                let f = match (eval_f64(p, &none), eval_f64(q, &none)) {
                    (Ok(u), Ok(v)) if u.is_finite() && v.is_finite() => logs_of_positives(&f, x, 0.5 * (u + v)),
                    _ => f.clone(),
                };
                match (end(&f, q, upper), end(&f, p, lower)) {
                    (End::Value(hi), End::Value(lo)) => parts.push(Expr::add(vec![hi, lo.neg()])),
                    (End::Infinite, _) | (_, End::Infinite) => {
                        return Err(MathError::domain("the integral diverges (the antiderivative is infinite at a pole or an infinite limit)"));
                    }
                    _ => known = false,
                }
            }
        }
        if known {
            // log(x - 2) stands in for log|x - 2|, so the pieces can differ by cancelling multiples of i*pi.
            let total = Expr::add(parts);
            return if total.contains(&Expr::imag()) { expand(&total) } else { crate::simplify::simplify(&total) };
        }
    }
    if let Some(total) = split_at_abs(e, x, a, b, asm)? {
        return Ok(total);
    }
    match (eval_f64(a, &none), eval_f64(b, &none)) {
        (Ok(lo), Ok(hi)) => {
            let f = |t: f64| eval_f64(e, &|n| (x.as_sym() == Some(n)).then_some(t));
            let v = adaptive_simpson(&f, lo, hi)?;
            if !v.is_finite() {
                return Err(MathError::domain("no closed form found, and numeric integration failed (the integrand blows up inside the interval)"));
            }
            Ok(Expr::float(v))
        }
        _ => {
            let hint = crate::assume::undeclared(&[e, a, b], x, asm).map_or_else(String::new, |h| format!("; {h}"));
            Err(MathError::unsupported(format!("no closed form found, and numeric integration needs numeric limits{hint}")))
        }
    }
}

/// Every `abs(u)` in `e` with `u` linear in `x`.
fn linear_abs_arguments(e: &Expr, x: &Expr, out: &mut Vec<Expr>) -> MathResult<()> {
    if let Kind::Call(name, args) = e.kind()
        && &**name == "abs"
        && let [u] = args.as_slice()
        && u.contains(x)
        && crate::poly::linear_in(u, x)?.is_some()
        && !out.contains(u)
    {
        out.push(u.clone());
    }
    for c in e.children() {
        linear_abs_arguments(&c, x, out)?;
    }
    Ok(())
}

/// A definite integral whose integrand has `abs(u)`, `u` linear: split where `u` changes sign, drop the bars on each
/// piece and integrate that (so `1/sqrt(abs(x))` on `(-1, 1)` becomes two convergent integrals). `None` when there is no
/// such `abs` or the limits are not numbers.
fn split_at_abs(e: &Expr, x: &Expr, a: &Expr, b: &Expr, asm: &Assumptions) -> MathResult<Option<Expr>> {
    let none = |_: &str| None;
    let bound = |t: &Expr| -> Option<f64> {
        if *t == Expr::infinity() {
            Some(f64::INFINITY)
        } else if *t == Expr::infinity().neg() {
            Some(f64::NEG_INFINITY)
        } else {
            eval_f64(t, &none).ok()
        }
    };
    let (Some(lo), Some(hi)) = (bound(a), bound(b)) else { return Ok(None) };
    let mut args = Vec::new();
    linear_abs_arguments(e, x, &mut args)?;
    if args.is_empty() {
        return Ok(None);
    }
    let (low, high, flip) = if lo <= hi { (lo, hi, false) } else { (hi, lo, true) };
    let (start, end) = if flip { (b.clone(), a.clone()) } else { (a.clone(), b.clone()) };
    let mut cuts: Vec<(f64, Expr)> = Vec::new();
    for u in &args {
        let Some((slope, icept)) = crate::poly::linear_in(u, x)? else { continue };
        let root = expand(&icept.neg().div(&slope))?;
        if let Ok(v) = eval_f64(&root, &none)
            && v > low
            && v < high
            && !cuts.iter().any(|(w, _)| (w - v).abs() < 1e-12)
        {
            cuts.push((v, root));
        }
    }
    cuts.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut points = vec![(low, start)];
    points.extend(cuts);
    points.push((high, end));
    let mut total = Vec::new();
    for w in points.windows(2) {
        let [(p, pe), (q, qe)] = w else { continue };
        let mid = match (p.is_finite(), q.is_finite()) {
            (true, true) => 0.5 * (p + q),
            (true, false) => p + 1.0,
            (false, true) => q - 1.0,
            (false, false) => 0.0,
        };
        let mut rules = Vec::new();
        for u in &args {
            let sign = eval_f64(u, &|n| (x.as_sym() == Some(n)).then_some(mid))?;
            rules.push((Expr::call("abs", vec![u.clone()]), if sign >= 0.0 { u.clone() } else { u.neg() }));
        }
        total.push(integrate_definite_with(&subs(e, &rules)?, x, pe, qe, asm)?);
    }
    let sum = Expr::add(total);
    Ok(Some(if flip { sum.neg() } else { sum }))
}

/// One Simpson interval: endpoints, the function values at both ends and the middle, and the interval's estimate.
struct Panel {
    a: f64,
    b: f64,
    fa: f64,
    fm: f64,
    fb: f64,
    whole: f64,
}

impl Panel {
    fn new(f: &dyn Fn(f64) -> MathResult<f64>, a: f64, b: f64) -> MathResult<Panel> {
        let (fa, fb, fm) = (f(a)?, f(b)?, f(0.5 * (a + b))?);
        Ok(Panel { a, b, fa, fm, fb, whole: (b - a) / 6.0 * (fa + 4.0 * fm + fb) })
    }
}

fn adaptive_simpson(f: &dyn Fn(f64) -> MathResult<f64>, a: f64, b: f64) -> MathResult<f64> {
    fn rec(f: &dyn Fn(f64) -> MathResult<f64>, p: &Panel, tol: f64, depth: u32) -> MathResult<f64> {
        let m = 0.5 * (p.a + p.b);
        let (flm, frm) = (f(0.5 * (p.a + m))?, f(0.5 * (m + p.b))?);
        let left = Panel { a: p.a, b: m, fa: p.fa, fm: flm, fb: p.fm, whole: (m - p.a) / 6.0 * (p.fa + 4.0 * flm + p.fm) };
        let right = Panel { a: m, b: p.b, fa: p.fm, fm: frm, fb: p.fb, whole: (p.b - m) / 6.0 * (p.fm + 4.0 * frm + p.fb) };
        let delta = left.whole + right.whole - p.whole;
        if depth == 0 || delta.abs() <= 15.0 * tol {
            return Ok(left.whole + right.whole + delta / 15.0);
        }
        Ok(rec(f, &left, tol / 2.0, depth - 1)? + rec(f, &right, tol / 2.0, depth - 1)?)
    }
    // start from several panels: a single one can look converged by coincidence, as on a symmetric interval
    const PANELS: u32 = 32;
    let step = (b - a) / f64::from(PANELS);
    let mut total = 0.0;
    for k in 0..PANELS {
        let lo = a + step * f64::from(k);
        let hi = if k + 1 == PANELS { b } else { lo + step };
        total += rec(f, &Panel::new(f, lo, hi)?, 1e-10 / f64::from(PANELS), 40)?;
    }
    Ok(total)
}

// ---- series and limits -------------------------------------------------------------------------------------------

/// Whether some part of `e` divides by, or takes the logarithm of, something that is zero at `x = x0`. Checked before
/// substituting, because `x**2*(1/x + 1)` at 0 collapses to `0` and would hide the division.
fn singular_inside(e: &Expr, x: &Expr, x0: &Expr) -> MathResult<bool> {
    let vanishes = |u: &Expr| -> MathResult<bool> {
        if !u.contains(x) {
            return Ok(false);
        }
        let at = subs(u, &[(x.clone(), x0.clone())])?;
        Ok(has_singularity(&at) || crate::util::is_zero_expr(&at)?)
    };
    let here = match e.kind() {
        Kind::Pow(b, k) if k.as_num().is_some_and(Num::is_negative) => vanishes(b)?,
        Kind::Call(name, args) if &**name == "log" => match args.first() {
            Some(u) => vanishes(u)?,
            None => false,
        },
        _ => false,
    };
    if here {
        return Ok(true);
    }
    for c in e.children() {
        if singular_inside(&c, x, x0)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `e` as one numerator over one denominator, clearing nested reciprocals: `1/(1/x + 1)` is `x/(1 + x)`.
fn single_fraction(e: &Expr) -> MathResult<Expr> {
    fn parts(e: &Expr) -> (Expr, Expr) {
        match e.kind() {
            Kind::Add(ts) => ts.iter().map(parts).fold((Expr::zero(), Expr::one()), |(n, d), (tn, td)| {
                if d == td {
                    (Expr::add(vec![n, tn]), d)
                } else {
                    (Expr::add(vec![Expr::mul(vec![n, td.clone()]), Expr::mul(vec![tn, d.clone()])]), Expr::mul(vec![d, td]))
                }
            }),
            Kind::Mul(fs) => fs.iter().map(parts).fold((Expr::one(), Expr::one()), |(n, d), (fnum, fden)| (Expr::mul(vec![n, fnum]), Expr::mul(vec![d, fden]))),
            Kind::Pow(b, k) => match k.as_i64() {
                Some(j) if j.unsigned_abs() <= 64 => {
                    let ((n, d), p) = (parts(b), Expr::int(j.abs()));
                    let (n, d) = (Expr::pow(&n, &p), Expr::pow(&d, &p));
                    if j < 0 { (d, n) } else { (n, d) }
                }
                _ => (e.clone(), Expr::one()),
            },
            _ => (e.clone(), Expr::one()),
        }
    }
    let (n, d) = parts(e);
    let (n, d) = (expand(&n)?, expand(&d)?);
    if d.is_zero() {
        return Err(MathError::domain("division by zero"));
    }
    crate::rational::cancel(&n.div(&d))
}

/// `log(x)*R(x)` over `(0, oo)` for two kinds of rational `R`. The denominator of `R` must have coefficients of one sign
/// and a nonzero constant term (so no pole on `[0, oo)`) and exceed the numerator's degree by two, which makes the
/// integral converge absolutely. Then
/// - if `R(1/x)/x**2 == R(x)`, substituting `x -> 1/x` turns the integral into its own negative, so it is 0;
/// - `c/(x**2 + b)` gives `c*pi*log(b)/(4*sqrt(b))` (put `x = sqrt(b)*u`: the `log(u)` part is the previous case).
fn log_times_rational(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    let Kind::Mul(fs) = e.kind() else { return Ok(None) };
    let log_x = Expr::call("log", vec![x.clone()]);
    let rest: Vec<Expr> = fs.iter().filter(|f| **f != log_x).cloned().collect();
    if rest.len() + 1 != fs.len() {
        return Ok(None);
    }
    let r = Expr::mul(rest);
    let Ok(whole) = single_fraction(&r) else { return Ok(None) };
    let (num, den) = split_fraction(&whole);
    let (num, den) = (expand(&num)?, expand(&den)?);
    let (Some(n), Some(d)) = (to_poly(&num, x)?, to_poly(&den, x)?) else { return Ok(None) };
    let values: Option<Vec<f64>> = d.iter().map(|c| eval_f64(c, &|_| None).ok()).collect();
    let Some(values) = values else { return Ok(None) };
    let one_sign = values.iter().all(|v| *v >= 0.0) || values.iter().all(|v| *v <= 0.0);
    if !one_sign || values.first().is_none_or(|v| *v == 0.0) || d.len() < n.len() + 2 || values.last().is_none_or(|v| *v == 0.0) {
        return Ok(None);
    }
    let inverted = subs(&r, &[(x.clone(), Expr::pow(x, &Expr::int(-1)))])?.div(&Expr::pow(x, &Expr::int(2)));
    if let Ok(gap) = single_fraction(&Expr::add(vec![inverted, r.neg()]))
        && gap.is_zero()
    {
        return Ok(Some(Expr::zero()));
    }
    if let ([c], [d0, d1, d2]) = (n.as_slice(), d.as_slice())
        && d1.is_zero()
    {
        let scale = d0.div(d2);
        let Some(half) = Expr::rational(1, 2) else { return Ok(None) };
        let value =
            Expr::mul(vec![c.div(d2), Expr::pi(), Expr::call("log", vec![scale.clone()])]).div(&Expr::mul(vec![Expr::int(4), Expr::pow(&scale, &half)]));
        return Ok(Some(crate::simplify::simplify(&value)?));
    }
    Ok(None)
}

/// `f` with every `log(u)` whose `u` is negative at `x = at` written as `log(-u)`: the derivative is the same, and on a
/// stretch where `u` stays negative the values are then real.
fn logs_of_positives(f: &Expr, x: &Expr, at: f64) -> Expr {
    if let Kind::Call(name, args) = f.kind()
        && &**name == "log"
        && let [u] = args.as_slice()
        && u.contains(x)
        && eval_f64(u, &|s: &str| (Some(s) == x.as_sym()).then_some(at)).is_ok_and(|v| v < 0.0)
    {
        return Expr::call("log", vec![u.neg()]);
    }
    f.map_children(|c| Ok(logs_of_positives(c, x, at))).unwrap_or_else(|_| f.clone())
}

/// Taylor coefficients `f^(k)(x0) / k!` for `k = 0..=order`.
fn taylor_coefficients(e: &Expr, x: &Expr, x0: &Expr, order: u32) -> MathResult<Vec<Expr>> {
    if singular_inside(e, x, x0)? {
        return Err(MathError::domain("the function is not analytic at the expansion point"));
    }
    let mut out = Vec::new();
    let mut deriv = e.clone();
    let mut fact = Expr::one();
    for k in 0..=order {
        let at = expand(&subs(&deriv, &[(x.clone(), x0.clone())])?)?;
        if has_singularity(&at) {
            return Err(MathError::domain("the function is not analytic at the expansion point"));
        }
        out.push(at.div(&fact));
        deriv = diff(&deriv, x)?;
        fact = Expr::mul(vec![fact, Expr::int(i64::from(k) + 1)]);
    }
    Ok(out)
}

/// Taylor polynomial of `e` around `x = x0` up to and including `(x - x0) ** order`.
/// Quotients with a removable singularity, like `sin(x)/x`, are expanded by dividing the series of top and bottom.
pub fn series(e: &Expr, x: &Expr, x0: &Expr, order: u32) -> MathResult<Expr> {
    require_symbol(x)?;
    if order > 64 {
        return Err(MathError::too_large("series order is limited to 64"));
    }
    if *x0 == Expr::infinity() || *x0 == Expr::infinity().neg() {
        // an expansion in powers of 1/x: the Taylor series in t = 1/x at t = 0
        let t = Expr::sym("_t");
        let in_t = subs(e, &[(x.clone(), Expr::pow(&t, &Expr::int(-1)))])?;
        let at_zero = series(&in_t, &t, &Expr::zero(), order).map_err(|_| MathError::domain("the function has no expansion in powers of 1/x at infinity"))?;
        return subs(&at_zero, &[(t, Expr::pow(x, &Expr::int(-1)))]);
    }
    let (shift, coeffs) = match taylor_coefficients(e, x, x0, order) {
        Ok(c) => (0, c),
        // as written, else as one fraction of polynomials (`1/(1/x + 1)` is `x/(1 + x)`)
        Err(direct) => series_of_quotient(e, x, x0, order)
            .or_else(|first| match single_fraction(e) {
                Ok(q) if q != *e => match taylor_coefficients(&q, x, x0, order) {
                    Ok(c) => Ok((0, c)),
                    Err(_) => series_of_quotient(&q, x, x0, order),
                },
                _ => Err(first),
            })
            .map_err(|_| direct)?,
    };
    let dx = Expr::add(vec![x.clone(), x0.neg()]);
    Ok(Expr::add(coeffs.into_iter().enumerate().map(|(k, c)| Expr::mul(vec![c, Expr::pow(&dx, &Expr::int(k as i64 + shift))])).collect()))
}

/// Index of the first nonzero coefficient, or `None` when all of them are zero.
fn valuation(c: &[Expr]) -> Option<usize> {
    c.iter().position(|v| !v.is_zero())
}

/// Series of a quotient by dividing the series of top and bottom. Returns the power of `(x - x0)` of the first
/// coefficient (negative for a pole, which gives a Laurent series) and the coefficients up to `(x - x0) ** order`.
fn series_of_quotient(e: &Expr, x: &Expr, x0: &Expr, order: u32) -> MathResult<(i64, Vec<Expr>)> {
    let (num, den) = split_fraction(e);
    let probe = 12u32;
    let (n0, d0) = (taylor_coefficients(&num, x, x0, probe)?, taylor_coefficients(&den, x, x0, probe)?);
    let k = valuation(&n0).ok_or_else(|| MathError::unsupported("cannot expand this quotient"))?;
    let m = valuation(&d0).ok_or_else(|| MathError::unsupported("the denominator vanishes to too high an order"))?;
    let shift = k as i64 - m as i64;
    let count = i64::from(order) - shift + 1;
    if count <= 0 {
        return Ok((0, vec![Expr::zero()]));
    }
    let count = count as usize;
    let n = taylor_coefficients(&num, x, x0, (k + count) as u32)?;
    let d = taylor_coefficients(&den, x, x0, (m + count) as u32)?;
    let lead = d.get(m).cloned().ok_or_else(|| MathError::unsupported("cannot expand this quotient"))?;
    let mut q: Vec<Expr> = Vec::new();
    for i in 0..count {
        let mut acc = n.get(i + k).cloned().unwrap_or_else(Expr::zero);
        for j in 1..=i {
            let (dj, qj) = (d.get(j + m).cloned().unwrap_or_else(Expr::zero), q.get(i - j).cloned().unwrap_or_else(Expr::zero));
            acc = Expr::add(vec![acc, Expr::mul(vec![dj, qj]).neg()]);
        }
        q.push(expand(&acc.div(&lead))?);
    }
    Ok((shift, q))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::limit;

    fn x() -> Expr {
        Expr::sym("x")
    }
    fn i(v: i64) -> Expr {
        Expr::int(v)
    }
    fn f(name: &str, a: Expr) -> Expr {
        Expr::call(name, vec![a])
    }
    fn p(b: &Expr, e: i64) -> Expr {
        Expr::pow(b, &i(e))
    }

    #[test]
    fn derivatives() {
        assert_eq!(diff(&p(&x(), 3), &x()).unwrap().to_string(), "3*x**2");
        assert_eq!(diff(&f("sin", x()), &x()).unwrap().to_string(), "cos(x)");
        assert_eq!(diff(&Expr::mul(vec![x(), f("sin", x())]), &x()).unwrap().to_string(), "x*cos(x) + sin(x)");
        assert_eq!(diff(&f("exp", Expr::mul(vec![i(2), x()])), &x()).unwrap().to_string(), "2*exp(2*x)");
        assert_eq!(diff(&f("log", x()), &x()).unwrap().to_string(), "1/x");
        assert_eq!(diff(&Expr::pow(&x(), &x()), &x()).unwrap().to_string(), "x**x*(log(x) + 1)");
        assert_eq!(diff(&f("sin", p(&x(), 2)), &x()).unwrap().to_string(), "2*x*cos(x**2)");
    }

    /// Antiderivatives are checked by differentiating back, which is independent of how they were found.
    #[test]
    fn integrals_differentiate_back() {
        let cases = vec![
            p(&x(), 3),
            Expr::add(vec![p(&x(), 2), i(3)]),
            f("sin", x()),
            f("cos", Expr::mul(vec![i(3), x()])),
            f("exp", x()),
            Expr::mul(vec![x(), f("exp", x())]),
            Expr::mul(vec![p(&x(), 2), f("sin", x())]),
            Expr::mul(vec![Expr::mul(vec![i(2), x()]), f("cos", p(&x(), 2))]),
            p(&Expr::add(vec![x(), i(1)]), 3),
            Expr::pow(&x(), &i(-1)),
            Expr::mul(vec![x(), p(&Expr::add(vec![p(&x(), 2), i(1)]), -1)]),
            f("log", x()),
            Expr::mul(vec![x(), f("log", x())]),
        ];
        for e in cases {
            let anti = integrate(&e, &x()).unwrap().unwrap_or_else(|| panic!("no antiderivative for {e}"));
            let back = expand(&diff(&anti, &x()).unwrap()).unwrap();
            let want = expand(&e).unwrap();
            let delta = expand(&Expr::add(vec![back.clone(), want.neg()])).unwrap();
            let ok = delta.is_zero() || {
                // trig/log forms may differ structurally; compare numerically.
                [0.3, 1.1, 2.7].iter().all(|t| {
                    let env = |n: &str| (n == "x").then_some(*t);
                    (eval_f64(&back, &env).unwrap() - eval_f64(&want, &env).unwrap()).abs() < 1e-9
                })
            };
            assert!(ok, "d/dx ∫ {e} = {back}, expected {want} (antiderivative {anti})");
        }
    }

    #[test]
    fn definite_integrals() {
        let one = integrate_definite(&p(&x(), 2), &x(), &i(0), &i(3)).unwrap();
        assert_eq!(one, i(9));
        let sin = integrate_definite(&f("sin", x()), &x(), &i(0), &Expr::pi()).unwrap();
        assert_eq!(sin, i(2));
        let gauss = integrate_definite(&f("exp", p(&x(), 2).neg()), &x(), &i(0), &i(1)).unwrap();
        // exact now: sqrt(pi)*erf(1)/2
        assert!((eval_f64(&gauss, &|_| None).unwrap() - 0.746_824_132_812_427).abs() < 1e-8);
    }

    #[test]
    fn definite_integrals_across_poles() {
        let diverges = |e: Expr, a: i64, b: i64| integrate_definite(&e, &x(), &i(a), &i(b)).unwrap_err().to_string().contains("diverges");
        assert!(diverges(p(&x(), -2), -1, 1));
        assert!(diverges(p(&x(), -2), 0, 1));
        assert!(diverges(p(&x(), -1), -1, 1));
        assert!(diverges(f("tan", x()), 0, 3));
        // convergent improper integrals and an offset pole outside the interval stay exact
        let root = integrate_definite(&Expr::pow(&x(), &Expr::rational(-1, 2).unwrap()), &x(), &i(0), &i(1)).unwrap();
        assert_eq!(root, i(2));
        let off = integrate_definite(&p(&Expr::add(vec![x(), i(-2)]), -1), &x(), &i(0), &i(1)).unwrap();
        assert_eq!(off.to_string(), "-log(2)");
    }

    #[test]
    fn taylor_series() {
        let s = series(&f("exp", x()), &x(), &i(0), 3).unwrap();
        assert_eq!(expand(&s).unwrap().to_string(), "x**3/6 + x**2/2 + x + 1");
        let s = series(&f("sin", x()), &x(), &i(0), 5).unwrap();
        assert_eq!(expand(&s).unwrap().to_string(), "x**5/120 - x**3/6 + x");
    }

    #[test]
    fn limits() {
        let e = f("sin", x()).div(&x());
        assert_eq!(limit(&e, &x(), &i(0)).unwrap(), i(1));
        let e = Expr::add(vec![p(&x(), 2), i(-1)]).div(&Expr::add(vec![x(), i(-1)]));
        assert_eq!(limit(&e, &x(), &i(1)).unwrap(), i(2));
    }
}
