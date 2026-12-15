//! Limits: at finite points (two-sided and one-sided, including poles) and at plus or minus infinity.

use crate::assume::{Assumptions, Sign};
use crate::calculus::diff;
use crate::expand::expand;
use crate::poly::to_poly;
use crate::util::{guard, has_singularity, is_zero_expr, require_symbol, sign_of, split_fraction, subs};
use mathcraft_core::{Expr, Kind, MathError, MathResult};

/// Which side a finite limit is approached from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Both,
    /// From above: `x -> a+`.
    Right,
    /// From below: `x -> a-`.
    Left,
}

/// A limit value: a finite expression, or infinity with a sign.
enum Lim {
    Fin(Expr),
    Inf(i8),
}

const MAX_ROUNDS: usize = 8;
const MAX_DEPTH: u32 = 24;

fn unsupported() -> MathError {
    MathError::unsupported("could not determine the limit")
}

fn lim_expr(l: Lim) -> Expr {
    match l {
        Lim::Fin(e) => e,
        Lim::Inf(s) if s > 0 => Expr::infinity(),
        Lim::Inf(_) => Expr::infinity().neg(),
    }
}

fn infinity_sign(a: &Expr) -> Option<i8> {
    if a == &Expr::infinity() {
        Some(1)
    } else if a == &Expr::infinity().neg() {
        Some(-1)
    } else {
        None
    }
}

/// Two-sided limit of `e` as `x -> a` (`a` may be `oo` or `-oo`).
pub fn limit(e: &Expr, x: &Expr, a: &Expr) -> MathResult<Expr> {
    limit_side(e, x, a, Side::Both)
}

/// Limit of `e` as `x -> a` from the given side. Direct substitution, then L'Hôpital's rule, then the sign of a pole.
pub fn limit_side(e: &Expr, x: &Expr, a: &Expr, side: Side) -> MathResult<Expr> {
    limit_side_with(e, x, a, side, &Assumptions::new())
}

/// [`limit_side`] using what is declared about the other symbols: `exp(-k*x)` tends to zero only for positive `k`.
pub fn limit_side_with(e: &Expr, x: &Expr, a: &Expr, side: Side, asm: &Assumptions) -> MathResult<Expr> {
    require_symbol(x)?;
    let found = match infinity_sign(a) {
        Some(s) => at_infinity(e, x, s, 0, asm).map(lim_expr),
        None => finite(e, x, a, side, asm),
    };
    found.map_err(|error| match crate::assume::undeclared(&[e, a], x, asm) {
        Some(hint) if error.to_string().contains("could not determine") => MathError::unsupported(format!("could not determine the limit; {hint}")),
        _ => error,
    })
}

/// The sign of a constant: numerically, or from what is declared about its symbols.
fn signed(e: &Expr, asm: &Assumptions) -> Option<i8> {
    sign_of(e).or_else(|| match crate::assume::sign_of(e, asm)? {
        Sign::Pos => Some(1),
        Sign::Neg => Some(-1),
        Sign::Zero => Some(0),
        Sign::NonNeg | Sign::NonPos => None,
    })
}

/// `tan(u)` as `sin(u)/cos(u)`, so that poles at odd multiples of pi/2 show up as a division by zero.
fn tan_as_ratio(e: &Expr) -> MathResult<Expr> {
    let inner = e.map_children(tan_as_ratio)?;
    match inner.kind() {
        Kind::Call(name, args) if &**name == "tan" && args.len() == 1 => Ok(Expr::call("sin", args.clone()).div(&Expr::call("cos", args.clone()))),
        _ => Ok(inner),
    }
}

fn has_abs(e: &Expr) -> bool {
    matches!(e.kind(), Kind::Call(n, _) if &**n == "abs") || e.children().iter().any(has_abs)
}

/// Replaces `abs(u)` by `u` or `-u` according to the sign of `u` just to the given side of `a` (the sign of `u(a)`, or of
/// its first non-zero derivative there). Needs a one-sided limit.
fn resolve_abs(e: &Expr, x: &Expr, a: &Expr, side: Side, asm: &Assumptions) -> MathResult<Expr> {
    let inner = e.map_children(|c| resolve_abs(c, x, a, side, asm))?;
    let Kind::Call(name, args) = inner.kind() else { return Ok(inner) };
    let ([u], "abs") = (args.as_slice(), &**name) else { return Ok(inner) };
    if !u.contains(x) {
        return Ok(inner);
    }
    let mut d = u.clone();
    for k in 0..=8u32 {
        let v = expand(&subs(&d, &[(x.clone(), a.clone())])?)?;
        if !is_zero_expr(&v)? {
            let Some(sign) = signed(&v, asm) else { return Ok(inner) };
            let flip = if side == Side::Left && k % 2 == 1 { -1 } else { 1 };
            return Ok(if sign * flip > 0 { u.clone() } else { u.neg() });
        }
        d = diff(&d, x)?;
    }
    Ok(inner)
}

fn finite(e: &Expr, x: &Expr, a: &Expr, side: Side, asm: &Assumptions) -> MathResult<Expr> {
    let mut e = tan_as_ratio(e)?;
    if side == Side::Both && has_abs(&e) {
        let (r, l) = (finite(&e, x, a, Side::Right, asm)?, finite(&e, x, a, Side::Left, asm)?);
        return if r == l { Ok(r) } else { Err(MathError::domain("the limit differs on the two sides; give a side, e.g. dir='+'")) };
    }
    if side != Side::Both {
        e = resolve_abs(&e, x, a, side, asm)?;
    }
    let e = &e;
    let at = |t: &Expr| subs(t, &[(x.clone(), a.clone())]);
    let direct = at(e)?;
    if !has_singularity(&direct) {
        return Ok(direct);
    }
    if let Some(l) = structural(e, x, a, side, asm) {
        return Ok(lim_expr(l));
    }
    let (mut num, mut den) = split_fraction(e);
    for _ in 0..MAX_ROUNDS {
        let n0 = expand(&at(&num)?)?;
        let d0 = expand(&at(&den)?)?;
        if has_singularity(&n0) || has_singularity(&d0) {
            return via_infinity(e, x, a, side, asm);
        }
        if !d0.is_zero() {
            return Ok(n0.div(&d0));
        }
        if !n0.is_zero() && !is_zero_expr(&n0)? {
            return pole(&n0, &den, x, a, side, asm);
        }
        num = diff(&num, x)?;
        den = diff(&den, x)?;
    }
    via_infinity(e, x, a, side, asm)
}

/// The limit of a sum, product or function value from the limits of its parts, when one of them is infinite (so that
/// substitution fails) and the combination is unambiguous: `atan(tan(x/2))` at `pi` from the left, `2*atan(..)/3`.
fn structural(e: &Expr, x: &Expr, a: &Expr, side: Side, asm: &Assumptions) -> Option<Lim> {
    let part = |t: &Expr| -> Option<Lim> {
        match finite(t, x, a, side, asm).ok()? {
            v if v == Expr::infinity() => Some(Lim::Inf(1)),
            v if v == Expr::infinity().neg() => Some(Lim::Inf(-1)),
            v if has_singularity(&v) => None,
            v => Some(Lim::Fin(v)),
        }
    };
    match e.kind() {
        Kind::Call(name, args) => {
            let [u] = args.as_slice() else { return None };
            match (&**name, part(u)?) {
                ("atan", Lim::Inf(d)) => Some(Lim::Fin(Expr::mul(vec![Expr::rational(i64::from(d), 2)?, Expr::pi()]))),
                ("tanh" | "erf", Lim::Inf(d)) => Some(Lim::Fin(Expr::int(i64::from(d)))),
                ("exp", Lim::Inf(d)) => Some(if d > 0 { Lim::Inf(1) } else { Lim::Fin(Expr::zero()) }),
                ("asinh", Lim::Inf(d)) => Some(Lim::Inf(d)),
                _ => None,
            }
        }
        Kind::Mul(fs) => {
            let (mut sign, mut infinite, mut values) = (1i8, false, Vec::new());
            for f in fs {
                match part(f)? {
                    Lim::Inf(d) => {
                        infinite = true;
                        sign *= d;
                    }
                    Lim::Fin(v) => values.push(v),
                }
            }
            if !infinite {
                return Some(Lim::Fin(Expr::mul(values)));
            }
            // every finite factor needs a known non-zero sign
            let known = values.iter().all(|v| signed(v, asm).is_some_and(|s| s != 0));
            known.then(|| Lim::Inf(sign * values.iter().filter_map(|v| signed(v, asm)).product::<i8>()))
        }
        Kind::Add(ts) => {
            let (mut dir, mut values) = (0i8, Vec::new());
            for t in ts {
                match part(t)? {
                    Lim::Inf(d) if dir == 0 || dir == d => dir = d,
                    Lim::Inf(_) => return None,
                    Lim::Fin(v) => values.push(v),
                }
            }
            Some(if dir == 0 { Lim::Fin(Expr::add(values)) } else { Lim::Inf(dir) })
        }
        _ => None,
    }
}

/// Last resort at a finite point: put `x = a + 1/t` and take `t -> +-oo`, where the growth rules (exp, log, powers,
/// `0 * oo`) are stronger than L'Hôpital's rule on the original expression.
fn via_infinity(e: &Expr, x: &Expr, a: &Expr, side: Side, asm: &Assumptions) -> MathResult<Expr> {
    let t = Expr::sym("t_limit");
    let go = |s: i8| -> MathResult<Expr> {
        let inv = Expr::pow(&t, &Expr::int(-1));
        let moved = subs(e, &[(x.clone(), Expr::add(vec![a.clone(), inv]))])?;
        Ok(lim_expr(at_infinity(&moved, &t, s, 0, asm)?))
    };
    if e.contains(&t) {
        return Err(unsupported());
    }
    match side {
        Side::Right => go(1),
        Side::Left => go(-1),
        Side::Both => {
            let (r, l) = (go(1)?, go(-1)?);
            if r == l { Ok(r) } else { Err(MathError::domain("the limit differs on the two sides; give a side, e.g. dir='+'")) }
        }
    }
}

/// The numerator is a non-zero `n0` at `a` and the denominator vanishes there: the result is `+oo` or `-oo`, decided by
/// the signs of the numerator and of the denominator's first non-zero derivative.
fn pole(n0: &Expr, den: &Expr, x: &Expr, a: &Expr, side: Side, asm: &Assumptions) -> MathResult<Expr> {
    let sn = signed(n0, asm).ok_or_else(unsupported)?;
    let mut d = den.clone();
    for k in 1..=12u32 {
        d = diff(&d, x)?;
        let v = expand(&subs(&d, &[(x.clone(), a.clone())])?)?;
        if is_zero_expr(&v)? {
            continue;
        }
        let sc = signed(&v, asm).ok_or_else(unsupported)?;
        let odd = k % 2 == 1;
        let flip = match side {
            Side::Right => 1,
            Side::Left if odd => -1,
            Side::Left => 1,
            Side::Both if odd => {
                return Err(MathError::domain("the limit differs on the two sides (oo on one, -oo on the other); give a side, e.g. dir='+'"));
            }
            Side::Both => 1,
        };
        return Ok(lim_expr(Lim::Inf(sn * sc * flip)));
    }
    Err(unsupported())
}

// ---- infinity ----------------------------------------------------------------------------------------------------

fn at_infinity(e: &Expr, x: &Expr, s: i8, depth: u32, asm: &Assumptions) -> MathResult<Lim> {
    guard(e)?;
    if depth > MAX_DEPTH {
        return Err(unsupported());
    }
    if !e.contains(x) {
        return Ok(Lim::Fin(e.clone()));
    }
    if e == x {
        return Ok(Lim::Inf(s));
    }
    match e.kind() {
        Kind::Add(ts) => {
            let (mut fin, mut inf): (Vec<Expr>, Option<i8>) = (Vec::new(), None);
            for t in ts {
                match at_infinity(t, x, s, depth + 1, asm)? {
                    Lim::Fin(v) => fin.push(v),
                    Lim::Inf(d) => match inf {
                        None => inf = Some(d),
                        Some(p) if p == d => {}
                        // a polynomial: the leading term decides
                        Some(_) if let Some(c) = to_poly(e, x)? => {
                            let n = c.len().saturating_sub(1);
                            let sign = c.last().and_then(|c| signed(c, asm)).ok_or_else(unsupported)?;
                            let flip = if s < 0 && n % 2 == 1 { -1 } else { 1 };
                            return Ok(Lim::Inf(sign * flip));
                        }
                        // oo - oo between two square roots: multiply by the conjugate
                        Some(_)
                            if depth < MAX_DEPTH / 2
                                && let Some(q) = sqrt_conjugate(ts)
                                && let Ok(l) = at_infinity(&q, x, s, depth + 8, asm) =>
                        {
                            return Ok(l);
                        }
                        // oo - oo between logarithms with the same coefficient: c*log(A) - c*log(B) = c*log(A/B)
                        Some(_) if depth < MAX_DEPTH / 2 && merge_logs(ts).is_some() => {
                            return match merge_logs(ts) {
                                Some(m) => at_infinity(&m, x, s, depth + 8, asm),
                                None => Err(unsupported()),
                            };
                        }
                        // oo - oo with radicals: factor the dominant power out of each root, then out of the sum.
                        Some(_) if s > 0 && depth < MAX_DEPTH / 2 && factor_out_x(e, x)?.is_some() => {
                            return match factor_out_x(e, x)? {
                                Some(f) => at_infinity(&f, x, s, depth + 8, asm),
                                None => Err(unsupported()),
                            };
                        }
                        // oo - oo: combine into one fraction and use L'Hôpital.
                        Some(_) => {
                            let (n, d) = crate::rational::together(e)?;
                            return if d.is_one() { Err(unsupported()) } else { ratio(&n, &d, x, s, depth + 1, asm) };
                        }
                    },
                }
            }
            Ok(inf.map_or_else(|| Lim::Fin(Expr::add(fin)), Lim::Inf))
        }
        Kind::Mul(fs) => {
            let (num, den) = split_fraction(e);
            if !den.is_one() {
                if is_bounded(&num, x) && matches!(at_infinity(&den, x, s, depth + 1, asm), Ok(Lim::Inf(_))) {
                    return Ok(Lim::Fin(Expr::zero()));
                }
                return ratio(&num, &den, x, s, depth + 1, asm);
            }
            let (mut finite, mut zeros, mut infs, mut sign) = (Vec::new(), Vec::new(), Vec::new(), 1i8);
            let mut bounded = false;
            for f in fs {
                let lim = match at_infinity(f, x, s, depth + 1, asm) {
                    Err(_) if is_bounded(f, x) => {
                        bounded = true;
                        continue;
                    }
                    other => other?,
                };
                match lim {
                    Lim::Fin(v) if is_zero_expr(&v)? => zeros.push(f.clone()),
                    Lim::Fin(v) => finite.push(v),
                    Lim::Inf(d) => {
                        sign *= d;
                        infs.push(f.clone());
                    }
                }
            }
            if bounded {
                // a bounded oscillating factor times something that tends to zero
                return if infs.is_empty() && !zeros.is_empty() { Ok(Lim::Fin(Expr::zero())) } else { Err(unsupported()) };
            }
            if infs.is_empty() {
                return Ok(Lim::Fin(if zeros.is_empty() { Expr::mul(finite) } else { Expr::zero() }));
            }
            if !zeros.is_empty() {
                // 0 * oo: write it as a quotient (either way round) and use L'Hôpital.
                let (zero, inf) = (Expr::mul(zeros), Expr::mul(infs));
                let inverse = |t: &Expr| Expr::pow(t, &Expr::int(-1));
                return ratio(&inf, &inverse(&zero), x, s, depth + 1, asm).or_else(|_| ratio(&zero, &inverse(&inf), x, s, depth + 1, asm));
            }
            let c = signed(&Expr::mul(finite), asm).ok_or_else(unsupported)?;
            Ok(Lim::Inf(sign * c))
        }
        Kind::Pow(b, k) => {
            if k.contains(x) {
                // b ** k with a constant positive base: grows or decays according to k and whether b is above 1.
                let base = if b.contains(x) { None } else { mathcraft_core::numeric::eval_f64(b, &|_| None).ok().filter(|v| *v > 0.0) };
                let Some(base) = base else {
                    // x-dependent base and exponent: b ** k = exp(k * log(b)).
                    let log_b = Expr::call("log", vec![b.clone()]);
                    let rewritten = Expr::pow(&Expr::e(), &Expr::mul(vec![k.clone(), log_b]));
                    return if depth < MAX_DEPTH / 2 { at_infinity(&rewritten, x, s, depth + 8, asm) } else { Err(unsupported()) };
                };
                return Ok(match at_infinity(k, x, s, depth + 1, asm)? {
                    Lim::Fin(v) => Lim::Fin(Expr::pow(b, &v)),
                    Lim::Inf(d) => {
                        let up = (base > 1.0) == (d > 0);
                        if (base - 1.0).abs() < f64::EPSILON {
                            Lim::Fin(Expr::one())
                        } else if up {
                            Lim::Inf(1)
                        } else {
                            Lim::Fin(Expr::zero())
                        }
                    }
                });
            }
            let Some(kn) = k.as_num() else {
                // x ** p with a declared sign for p
                return match (at_infinity(b, x, s, depth + 1, asm)?, signed(k, asm)) {
                    (Lim::Inf(1), Some(1)) => Ok(Lim::Inf(1)),
                    (Lim::Inf(1), Some(-1)) => Ok(Lim::Fin(Expr::zero())),
                    _ => Err(unsupported()),
                };
            };
            match at_infinity(b, x, s, depth + 1, asm)? {
                Lim::Fin(v) if kn.is_negative() && is_zero_expr(&v)? => Err(unsupported()),
                Lim::Fin(v) => Ok(Lim::Fin(Expr::pow(&v, k))),
                Lim::Inf(_) if kn.is_negative() => Ok(Lim::Fin(Expr::zero())),
                Lim::Inf(d) if kn.is_integer() => Ok(Lim::Inf(if k.as_i64().is_some_and(|n| n % 2 == 0) { 1 } else { d })),
                Lim::Inf(d) if d > 0 => Ok(Lim::Inf(1)),
                Lim::Inf(_) => Err(unsupported()),
            }
        }
        Kind::Call(name, args) => {
            let [u] = args.as_slice() else { return Err(unsupported()) };
            let lu = at_infinity(u, x, s, depth + 1, asm)?;
            match (&**name, lu) {
                ("log", Lim::Fin(v)) if v.is_zero() => Ok(Lim::Inf(-1)),
                (_, Lim::Fin(v)) => Ok(Lim::Fin(Expr::call(name, vec![v]))),
                ("exp", Lim::Inf(d)) => Ok(if d > 0 { Lim::Inf(1) } else { Lim::Fin(Expr::zero()) }),
                ("log", Lim::Inf(1)) => Ok(Lim::Inf(1)),
                ("atan", Lim::Inf(d)) => Ok(Lim::Fin(Expr::mul(vec![Expr::rational(i64::from(d), 2).unwrap_or_else(Expr::zero), Expr::pi()]))),
                ("tanh" | "erf", Lim::Inf(d)) => Ok(Lim::Fin(Expr::int(i64::from(d)))),
                ("Ci", Lim::Inf(1)) => Ok(Lim::Fin(Expr::zero())),
                ("Ei", Lim::Inf(-1)) => Ok(Lim::Fin(Expr::zero())),
                ("Ei", Lim::Inf(1)) => Ok(Lim::Inf(1)),
                ("Si", Lim::Inf(d)) => Ok(Lim::Fin(Expr::mul(vec![Expr::rational(i64::from(d), 2).unwrap_or_else(Expr::zero), Expr::pi()]))),
                ("asinh", Lim::Inf(d)) => Ok(Lim::Inf(d)),
                ("acosh", Lim::Inf(1)) => Ok(Lim::Inf(1)),
                _ => Err(MathError::domain(format!("`{name}` has no limit here (it oscillates or is undefined)"))),
            }
        }
        _ => Err(unsupported()),
    }
}

/// `c * sqrt(P)` as `(c, P)`, with `c` a number.
fn sqrt_term(t: &Expr) -> Option<(Expr, Expr)> {
    match t.kind() {
        Kind::Pow(p, k) if k.as_num().is_some_and(|n| n.parts().is_some_and(|(a, b)| a == 1.into() && b == 2u8.into())) => Some((Expr::one(), p.clone())),
        Kind::Mul(fs) => {
            let [c, r] = fs.as_slice() else { return None };
            let (coef, root) = if c.is_num() { (c, r) } else { (r, c) };
            let (_, p) = sqrt_term(root)?;
            coef.is_num().then(|| (coef.clone(), p))
        }
        _ => None,
    }
}

/// `A + B` with `A = c1 sqrt(P1)`, `B = c2 sqrt(P2)` as `(c1^2 P1 - c2^2 P2) / (A - B)`.
fn sqrt_conjugate(ts: &[Expr]) -> Option<Expr> {
    let [a, b] = ts else { return None };
    let ((c1, p1), (c2, p2)) = (sqrt_term(a)?, sqrt_term(b)?);
    let square = |c: &Expr, p: &Expr| Expr::mul(vec![Expr::pow(c, &Expr::int(2)), p.clone()]);
    let num = crate::expand::expand(&Expr::add(vec![square(&c1, &p1), square(&c2, &p2).neg()])).ok()?;
    let den = Expr::add(vec![a.clone(), b.neg()]);
    Some(num.div(&den))
}

/// `true` when `e` stays between fixed bounds as its argument grows (sines, cosines, arctangents and their sums,
/// products and integer powers), so that it only oscillates or settles.
fn is_bounded(e: &Expr, x: &Expr) -> bool {
    if !e.contains(x) {
        return true;
    }
    match e.kind() {
        Kind::Call(name, _) => matches!(name.as_ref(), "sin" | "cos" | "atan" | "tanh" | "erf"),
        Kind::Add(v) | Kind::Mul(v) => v.iter().all(|t| is_bounded(t, x)),
        Kind::Pow(b, k) => k.as_i64().is_some_and(|k| k > 0) && is_bounded(b, x),
        _ => false,
    }
}

/// `c*log(A)` as `(c, A)`, with `c` the product of the other factors.
fn log_term(t: &Expr) -> Option<(Expr, Expr)> {
    let parts = match t.kind() {
        Kind::Mul(v) => v.clone(),
        _ => vec![t.clone()],
    };
    let mut found: Option<Expr> = None;
    let mut rest = Vec::new();
    for f in parts {
        match f.kind() {
            Kind::Call(name, args) if &**name == "log" && found.is_none() => found = args.first().cloned(),
            _ => rest.push(f),
        }
    }
    Some((Expr::mul(rest), found?))
}

/// Merge pairs of logarithms in a sum whose coefficients are equal or opposite into one logarithm each.
/// `None` when no pair merges.
fn merge_logs(terms: &[Expr]) -> Option<Expr> {
    let mut logs: Vec<Option<(Expr, Expr)>> = terms.iter().map(log_term).collect();
    let mut out: Vec<Expr> = Vec::new();
    let mut merged = false;
    for i in 0..logs.len() {
        let Some((c, a)) = logs.get(i).cloned().flatten() else { continue };
        let mut arg = a;
        for j in i + 1..logs.len() {
            let Some((cj, aj)) = logs.get(j).cloned().flatten() else { continue };
            if cj == c {
                arg = Expr::mul(vec![arg, aj]);
            } else if cj == c.neg() {
                arg = Expr::mul(vec![arg, Expr::pow(&aj, &Expr::int(-1))]);
            } else {
                continue;
            }
            if let Some(slot) = logs.get_mut(j) {
                *slot = None;
            }
            merged = true;
        }
        out.push(Expr::mul(vec![c, Expr::call("log", vec![arg])]));
    }
    let others = terms.iter().zip(logs_any(terms)).filter(|(_, is_log)| !is_log).map(|(t, _)| t.clone());
    out.extend(others);
    merged.then(|| Expr::add(out))
}

fn logs_any(terms: &[Expr]) -> Vec<bool> {
    terms.iter().map(|t| log_term(t).is_some()).collect()
}

/// For `x -> +oo`: rewrite every root `b ** (p/q)` of a polynomial `b` of degree `n` as `x ** (n*p/q) * (b / x**n) ** (p/q)`,
/// then, if every term of the resulting sum carries a factor `x`, pull it out: `sqrt(x**2 + x) - x` becomes
/// `x * (sqrt(1 + 1/x) - 1)`, a `oo * 0` form the rest of the machinery can handle.
fn factor_out_x(e: &Expr, x: &Expr) -> MathResult<Option<Expr>> {
    fn pull(e: &Expr, x: &Expr) -> MathResult<Expr> {
        if let Kind::Pow(b, k) = e.kind()
            && b.contains(x)
            && !k.contains(x)
            && k.as_num().is_some_and(|n| !n.is_integer())
            && let Some(coeffs) = crate::poly::to_poly(b, x)?
            && coeffs.len() > 1
        {
            let n = Expr::int(i64::try_from(coeffs.len() - 1).unwrap_or(1));
            let inner = expand(&b.div(&Expr::pow(x, &n)))?;
            return Ok(Expr::mul(vec![Expr::pow(x, &Expr::mul(vec![n, k.clone()])), Expr::pow(&inner, k)]));
        }
        e.map_children(|c| pull(c, x))
    }
    let pulled = pull(e, x)?;
    let Kind::Add(terms) = pulled.kind() else { return Ok(None) };
    let divided: Vec<Expr> = terms.iter().map(|t| t.div(x)).collect();
    let has_x = |t: &Expr| t.contains(x);
    // every term must have shed an x (no term left with a bare 1/x it cannot absorb), and something must have changed
    if divided.iter().any(|t| matches!(t.kind(), Kind::Num(_)) && !has_x(t)) && !divided.iter().any(has_x) {
        return Ok(None);
    }
    let sum = Expr::add(divided);
    Ok((&pulled != e).then(|| Expr::mul(vec![x.clone(), sum])))
}

/// `num / den` at infinity: compare the limits of both, using L'Hôpital's rule for `oo/oo` and `0/0`.
/// `P(x) * exp(a*x)` as `(coefficients of P, a)` for a polynomial `P` and a number `a` (zero when there is no `exp`).
fn exp_poly(e: &Expr, x: &Expr) -> MathResult<Option<(Vec<Expr>, f64)>> {
    let factors: Vec<Expr> = match e.kind() {
        Kind::Mul(fs) => fs.clone(),
        _ => vec![e.clone()],
    };
    let (mut rate, mut rest) = (0.0, Vec::new());
    for f in &factors {
        if let Kind::Pow(b, k) = f.kind()
            && b.as_sym() == Some(mathcraft_core::expr::SYM_E)
            && let Some((c, body)) = Some(k.split_coeff())
            && &body == x
        {
            rate += c.to_f64();
        } else {
            rest.push(f.clone());
        }
    }
    Ok(to_poly(&Expr::mul(rest), x)?.map(|c| (c, rate)))
}

/// A quotient of `P*exp(a*x)` terms as `x -> +oo`, decided by the rates and then the degrees: `exp(x)/x**10` is `oo`
/// without ten rounds of L'Hopital. `None` when either side is not of that form or the rates are equal.
fn exp_dominance(num: &Expr, den: &Expr, x: &Expr, asm: &Assumptions) -> MathResult<Option<Lim>> {
    let (Some((p, a)), Some((q, b))) = (exp_poly(num, x)?, exp_poly(den, x)?) else { return Ok(None) };
    if (a - b).abs() < 1e-12 {
        return Ok(None);
    }
    let sign = |c: &[Expr]| c.last().and_then(|v| signed(v, asm));
    let (Some(sp), Some(sq)) = (sign(&p), sign(&q)) else { return Ok(None) };
    Ok(Some(if a > b { Lim::Inf(sp * sq) } else { Lim::Fin(Expr::zero()) }))
}

/// The sign of a product of polynomials and square roots of polynomials as `x -> s*oo`, and whether a root is in it.
/// `None` when a factor is anything else, or a root's argument is not eventually positive.
fn root_sign(e: &Expr, x: &Expr, s: i8, asm: &Assumptions) -> MathResult<Option<(i8, bool)>> {
    let lead = |p: &Expr| -> MathResult<Option<i8>> {
        let Some(c) = to_poly(p, x)? else { return Ok(None) };
        let n = c.len().saturating_sub(1);
        Ok(c.last().and_then(|c| signed(c, asm)).map(|v| v * if s < 0 && n % 2 == 1 { -1 } else { 1 }))
    };
    let (mut sign, mut root) = (1i8, false);
    let factors = match e.kind() {
        Kind::Mul(fs) => fs.clone(),
        _ => vec![e.clone()],
    };
    for f in &factors {
        if let Some((c, p)) = sqrt_term(f) {
            let (Some(sc), Some(sp)) = (signed(&c, asm), lead(&p)?) else { return Ok(None) };
            if sp <= 0 || sc == 0 {
                return Ok(None);
            }
            (sign, root) = (sign * sc, true);
        } else if let Some(v) = lead(f)? {
            if v == 0 {
                return Ok(None);
            }
            sign *= v;
        } else {
            return Ok(None);
        }
    }
    Ok(Some((sign, root)))
}

/// A quotient with a square root of a polynomial, such as `sqrt(x**2 + 1)/x`, as `x -> s*oo`. Its square is a rational
/// function with a limit `L`, and the quotient itself has the sign of its factors' leading terms, so it tends to
/// `sign*sqrt(L)` (or to infinity when `L` does). `None` when the quotient is not of that form.
fn root_ratio(num: &Expr, den: &Expr, x: &Expr, s: i8, depth: u32, asm: &Assumptions) -> MathResult<Option<Lim>> {
    let (Some((sn, rn)), Some((sd, rd))) = (root_sign(num, x, s, asm)?, root_sign(den, x, s, asm)?) else { return Ok(None) };
    if !(rn || rd) {
        return Ok(None);
    }
    let sq = |e: &Expr| Expr::pow(e, &Expr::int(2));
    let square = expand(&sq(num))?.div(&expand(&sq(den))?);
    let Ok(cancelled) = crate::rational::cancel(&square) else { return Ok(None) };
    let (n2, d2) = split_fraction(&cancelled);
    if to_poly(&n2, x)?.is_none() || to_poly(&d2, x)?.is_none() {
        return Ok(None);
    }
    let sign = sn * sd;
    Ok(Some(match ratio(&n2, &d2, x, s, depth + 1, asm)? {
        Lim::Inf(_) => Lim::Inf(sign),
        Lim::Fin(l) => match signed(&l, asm) {
            Some(0) => Lim::Fin(Expr::zero()),
            Some(1) => {
                let root = Expr::pow(&l, &Expr::rational(1, 2).ok_or_else(unsupported)?);
                Lim::Fin(if sign < 0 { root.neg() } else { root })
            }
            _ => return Ok(None),
        },
    }))
}

fn ratio(num: &Expr, den: &Expr, x: &Expr, s: i8, depth: u32, asm: &Assumptions) -> MathResult<Lim> {
    if let Some(l) = root_ratio(num, den, x, s, depth, asm)? {
        return Ok(l);
    }
    if s > 0
        && let Some(l) = exp_dominance(num, den, x, asm)?
    {
        return Ok(l);
    }
    let (mut n, mut d) = (num.clone(), den.clone());
    for _ in 0..MAX_ROUNDS {
        match (at_infinity(&n, x, s, depth, asm)?, at_infinity(&d, x, s, depth, asm)?) {
            (Lim::Fin(a), Lim::Fin(b)) => {
                if !is_zero_expr(&b)? {
                    return Ok(Lim::Fin(a.div(&b)));
                }
                if !is_zero_expr(&a)? {
                    return Err(unsupported());
                }
            }
            (Lim::Fin(_), Lim::Inf(_)) => return Ok(Lim::Fin(Expr::zero())),
            (Lim::Inf(t), Lim::Fin(b)) => {
                if is_zero_expr(&b)? {
                    return Err(unsupported());
                }
                return Ok(Lim::Inf(t * signed(&b, asm).ok_or_else(unsupported)?));
            }
            (Lim::Inf(_), Lim::Inf(_)) => {}
        }
        let (dn, dd) = (diff(&n, x)?, diff(&d, x)?);
        // Cancel the new quotient so common factors (like -1/x**2 in both) do not keep it indeterminate.
        (n, d) = match crate::rational::cancel(&dn.div(&dd)) {
            Ok(q) if !q.divides_by_zero() => split_fraction(&q),
            _ => (dn, dd),
        };
    }
    Err(unsupported())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }
    fn lim(e: &Expr, a: &Expr, side: Side) -> String {
        limit_side(e, &x(), a, side).map_or_else(|err| format!("error: {err}"), |v| v.to_string())
    }
    fn oo() -> Expr {
        Expr::infinity()
    }

    #[test]
    fn limits_at_infinity() {
        let i = Expr::int;
        let rational = Expr::add(vec![Expr::pow(&x(), &i(2)), i(1)]).div(&Expr::add(vec![Expr::mul(vec![i(2), Expr::pow(&x(), &i(2))]), x()]));
        assert_eq!(lim(&rational, &oo(), Side::Both), "1/2");
        assert_eq!(lim(&Expr::pow(&x(), &i(3)).div(&Expr::pow(&x(), &i(2))), &oo(), Side::Both), "oo");
        assert_eq!(lim(&Expr::pow(&x(), &i(3)), &oo().neg(), Side::Both), "-oo");
        assert_eq!(lim(&Expr::call("exp", vec![x().neg()]), &oo(), Side::Both), "0");
        assert_eq!(lim(&Expr::mul(vec![x(), Expr::call("exp", vec![x().neg()])]), &oo(), Side::Both), "0");
        assert_eq!(lim(&Expr::call("atan", vec![x()]), &oo(), Side::Both), "pi/2");
        assert_eq!(lim(&Expr::pow(&x(), &i(2)).div(&Expr::add(vec![x(), i(1)])).sub(&x()), &oo(), Side::Both), "-1");
    }

    #[test]
    fn poles_and_one_sided_limits() {
        let i = Expr::int;
        let inv = Expr::pow(&x(), &i(-1));
        assert_eq!(lim(&inv, &i(0), Side::Right), "oo");
        assert_eq!(lim(&inv, &i(0), Side::Left), "-oo");
        assert!(lim(&inv, &i(0), Side::Both).starts_with("error: the limit differs"));
        assert_eq!(lim(&Expr::pow(&x(), &i(-2)), &i(0), Side::Both), "oo");
        assert_eq!(lim(&Expr::mul(vec![i(-1), Expr::pow(&x(), &i(-2))]), &i(0), Side::Both), "-oo");
    }
}
