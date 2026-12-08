//! The builtin function library: elementary functions, algebra, calculus, linear algebra, plotting and the
//! Python builtins people expect. `DOCS` is the single list of names, so `help()` and suggestions never drift.

use crate::array::{self, DType};
use crate::interp::{Interp, numeric, order_numbers};
use crate::numerics;
use crate::value::{EvalError, PlotSeries, PlotSpec, R, Value, err};
use dashu::integer::IBig;
use mathcraft_algebra as alg;
use mathcraft_algebra::linalg;
use mathcraft_amplitude as amp;
use mathcraft_core::expr::relation_op;
use mathcraft_core::numeric::{approximate, eval_f64};
use mathcraft_core::{Expr, Kind, Num, budget};
use std::cmp::Ordering;
use std::sync::Arc;

pub struct Args {
    pub pos: Vec<Value>,
    pub kw: Vec<(String, Value)>,
}

impl Args {
    fn limits(&self, f: &str, min: usize, max: usize) -> R<()> {
        if !self.kw.is_empty() {
            return err(format!("{f}() does not take keyword arguments"));
        }
        let n = self.pos.len();
        if n < min || n > max {
            let want = if min == max { format!("{min}") } else { format!("{min} to {max}") };
            return err(format!("{f}() takes {want} argument(s) but {n} were given (see help('{f}'))"));
        }
        Ok(())
    }

    /// Positional argument `i`, or the keyword `name`.
    pub(crate) fn opt(&self, i: usize, name: &str) -> Option<&Value> {
        self.pos.get(i).or_else(|| self.kw.iter().find(|(k, _)| k == name).map(|(_, v)| v))
    }

    pub(crate) fn get(&self, i: usize) -> R<&Value> {
        self.pos.get(i).ok_or_else(|| EvalError::new("missing argument"))
    }

    fn expr(&self, i: usize) -> R<Expr> {
        self.get(i)?.to_expr()
    }

    fn int(&self, i: usize) -> R<i64> {
        let v = self.get(i)?;
        numeric(v).and_then(|e| e.as_i64()).ok_or_else(|| EvalError::new(format!("expected an integer, got a {}", v.type_name())))
    }
}

/// `(name, signature, summary)` for every builtin. Python builtins first, then math.
pub const DOCS: &[(&str, &str, &str)] = &[
    ("print", "print(*values)", "show values in the output"),
    ("len", "len(x)", "number of items in a list, tuple, string or range"),
    ("range", "range(stop) | range(start, stop[, step])", "a sequence of integers"),
    ("sum", "sum(items[, start])", "add up a list"),
    ("prod", "prod(items)", "multiply a list together"),
    ("min", "min(items) | min(a, b, ...)", "smallest number"),
    ("max", "max(items) | max(a, b, ...)", "largest number"),
    ("list", "list(x)", "turn a range, tuple or string into a list"),
    ("zip", "zip(a, b, ...)", "pair up items from several lists"),
    ("enumerate", "enumerate(items)", "pairs of (index, item)"),
    ("sorted", "sorted(items, reverse=False)", "a sorted copy of a list"),
    ("reversed", "reversed(items)", "a reversed copy of a list"),
    ("any", "any(items)", "True if any item is true"),
    ("all", "all(items)", "True if every item is true"),
    ("str", "str(x)", "text form of a value"),
    ("format", "format(x, spec)", "x as text with a format spec like '.3f', ',d', '>8' or '08.2f'; what f\"{x:.3f}\" uses"),
    ("repr", "repr(x)", "the quoted, code-like text form of a value"),
    ("bool", "bool(x)", "truth value of a number or list"),
    ("int", "int(x)", "whole part of a number (towards zero)"),
    ("float", "float(x)", "machine-precision decimal value of a number or constant"),
    ("round", "round(x[, digits])", "round to the nearest integer (or to some decimals)"),
    ("floor", "floor(x)", "largest integer not above x"),
    ("ceil", "ceil(x)", "smallest integer not below x"),
    ("factorial", "factorial(n)", "n! as an exact integer"),
    ("binomial", "binomial(n, k)", "number of ways to choose k of n"),
    (
        "summation",
        "summation(f, (k, a, b))",
        "the sum of f for k from a to b: numeric bounds, polynomials in k, geometric and power series (exp, sin, log, atan, ...), telescoping fractions",
    ),
    (
        "product",
        "product(f, (k, a, b))",
        "the product of f for k from a to b: numeric bounds, or factors that are constants, powers and linear in k (through Gamma)",
    ),
    ("isprime", "isprime(n)", "is n a prime number"),
    ("nextprime", "nextprime(n)", "the smallest prime greater than n"),
    ("totient", "totient(n)", "Euler's totient: how many of 1..n are coprime to n"),
    ("factorint", "factorint(n)", "prime factorisation as [(prime, exponent), ...]"),
    ("gcd", "gcd(a, b)", "greatest common divisor of integers or of integer polynomials"),
    ("lcm", "lcm(a, b)", "least common multiple of integers"),
    ("sin", "sin(x)", "sine (radians); exact for multiples of pi/6 and pi/4"),
    ("cos", "cos(x)", "cosine"),
    ("tan", "tan(x)", "tangent"),
    ("asin", "asin(x)", "inverse sine"),
    ("acos", "acos(x)", "inverse cosine"),
    ("atan", "atan(x)", "inverse tangent"),
    ("sinh", "sinh(x)", "hyperbolic sine"),
    ("cosh", "cosh(x)", "hyperbolic cosine"),
    ("tanh", "tanh(x)", "hyperbolic tangent"),
    ("asinh", "asinh(x)", "inverse hyperbolic sine"),
    ("acosh", "acosh(x)", "inverse hyperbolic cosine"),
    ("atanh", "atanh(x)", "inverse hyperbolic tangent"),
    ("erf", "erf(x)", "error function, 2/sqrt(pi) times the integral of exp(-t**2) from 0 to x"),
    ("zeta", "zeta(s)", "the Riemann zeta function: exact at even integers (zeta(2) is pi**2/6), zeta(3) stays; numeric for s > 1"),
    ("polylog", "polylog(s, z)", "the polylogarithm, the sum of z**k/k**s; summation(x**k/k**2, (k, 1, oo)) is polylog(2, x)"),
    ("Heaviside", "Heaviside(x)", "the unit step: 0 for x < 0, 1 for x > 0 (1/2 at 0); its derivative is DiracDelta"),
    ("DiracDelta", "DiracDelta(x)", "the Dirac delta, zero except at the origin; laplace and fourier know it"),
    ("erfi", "erfi(x)", "imaginary error function, -I*erf(I*x); the integral of exp(x**2) is sqrt(pi)*erfi(x)/2"),
    ("LambertW", "LambertW(x)", "the Lambert W function, the inverse of w*exp(w) (principal branch)"),
    ("Si", "Si(x)", "the sine integral, the integral of sin(t)/t from 0 to x"),
    ("Ci", "Ci(x)", "the cosine integral, for x > 0"),
    ("Ei", "Ei(x)", "the exponential integral, the integral of exp(t)/t"),
    ("erfc", "erfc(x)", "complementary error function, 1 - erf(x)"),
    ("Gamma", "Gamma(x)", "the Gamma function (capital G; gamma is the Dirac matrix); exact for integers and half-integers"),
    ("sec", "sec(x)", "secant, 1/cos(x)"),
    ("csc", "csc(x)", "cosecant, 1/sin(x)"),
    ("cot", "cot(x)", "cotangent, cos(x)/sin(x)"),
    ("atan2", "atan2(y, x)", "angle of the point (x, y), exact when it is a multiple of pi/4"),
    ("exp", "exp(x)", "e to the power x"),
    ("log", "log(x[, base])", "natural logarithm (or logarithm in a base)"),
    ("sqrt", "sqrt(x)", "square root; exact, e.g. sqrt(8) is 2*sqrt(2)"),
    ("abs", "abs(x)", "absolute value (modulus of a complex number)"),
    ("re", "re(z)", "real part; symbols are taken to be real"),
    ("im", "im(z)", "imaginary part; symbols are taken to be real"),
    ("conjugate", "conjugate(z)", "complex conjugate"),
    ("arg", "arg(z)", "angle of a complex number in (-pi, pi], exact for multiples of pi/4: arg(1 + I) is pi/4"),
    ("expand_trig", "expand_trig(expr)", "sin, cos and tan of sums and multiples with the addition formulas: sin(x + y), cos(2*x)"),
    ("rewrite_trig", "rewrite_trig(expr)", "write complex exponentials with sin and cos: exp(I*x) becomes cos(x) + I*sin(x)"),
    ("rewrite_exp", "rewrite_exp(expr)", "write sin, cos, tan, sinh, cosh, tanh with exponentials"),
    ("symbols", "symbols('x y z')", "declare symbols (also names of unknown functions): x, y = symbols('x y')"),
    ("Eq", "Eq(lhs, rhs)", "an equation, for solve()"),
    ("expand", "expand(expr)", "multiply out products and powers of sums"),
    ("refine", "refine(expr)", "simplify using declared assumptions: x = symbols('x', positive=True) makes sqrt(x**2) just x"),
    (
        "is_positive",
        "is_positive(expr)",
        "True or False when the sign is known from the assumptions (also is_negative, is_nonnegative, is_nonpositive), else None",
    ),
    ("is_negative", "is_negative(expr)", "like is_positive, for < 0"),
    ("is_nonnegative", "is_nonnegative(expr)", "like is_positive, for >= 0"),
    ("is_nonpositive", "is_nonpositive(expr)", "like is_positive, for <= 0"),
    ("is_nonzero", "is_nonzero(expr)", "True or False when known from the assumptions, else None"),
    ("is_integer", "is_integer(expr)", "True or False when known (symbols('n', integer=True)), else None"),
    (
        "replace",
        "replace(expr, pattern, new) | replace(expr, [(p1, r1), (p2, r2)])",
        "rewrite every match of a pattern; names ending in _ are wildcards: replace(sin(t)**2 + cos(t)**2, sin(a_)**2 + cos(a_)**2, 1)",
    ),
    ("pattern_match", "pattern_match(expr, pattern)", "what each wildcard (a_, b_, ...) matches, as a list of a_ == value; None if there is no match"),
    ("findall", "findall(expr, pattern)", "every subexpression that matches the pattern"),
    ("together", "together(expr)", "combine a sum of fractions into one fraction (nothing is cancelled)"),
    ("cancel", "cancel(expr)", "cancel common factors of a fraction (any number of symbols)"),
    ("factor", "factor(poly[, extension=sqrt(2)])", "factor a polynomial with integer coefficients into irreducibles (any number of variables)"),
    ("trigsimp", "trigsimp(expr)", "same as simplify; it includes the sin^2+cos^2=1 and double-angle rules"),
    ("simplify", "simplify(expr)", "try expanding, factoring and sin^2+cos^2=1; keep the smallest form"),
    ("N", "N(expr)", "numeric approximation; symbols are kept"),
    ("subs", "subs(expr, old, new) | subs(expr, [x == 1, y == 2])", "substitute values or expressions"),
    ("diff", "diff(f, x[, n])", "derivative with respect to x (n times)"),
    ("integrate", "integrate(f, x) | integrate(f, (x, a, b))", "antiderivative, or definite integral (numeric if no closed form)"),
    ("Integral", "Integral(f, x) | Integral(f, (x, a, b))", "an integral left unevaluated and typeset as one; doit() evaluates it"),
    ("Sum", "Sum(f, (k, a, b))", "a sum left unevaluated and typeset as one; doit() evaluates it"),
    ("Derivative", "Derivative(f, x) | Derivative(f, x, n)", "a derivative left unevaluated and typeset as d/dx; doit() evaluates it"),
    ("Limit", "Limit(f, x, a)", "a limit left unevaluated and typeset as one; doit() evaluates it"),
    ("doit", "doit(expr)", "evaluate the Integral, Sum and Limit objects inside an expression"),
    ("limit", "limit(f, x, a, dir='+-')", "limit as x approaches a (a may be oo or -oo; dir='+' or '-' for one side)"),
    ("latex", "latex(value)", "LaTeX source of an expression, list or matrix"),
    ("pycode", "pycode(expr, args=None, name='f', numpy=False)", "Python source of a function computing expr (a list gives a tuple)"),
    ("rustcode", "rustcode(expr, args=None, name='f')", "Rust source of an f64 function computing expr"),
    ("nroots", "nroots(poly, x)", "every complex root of a polynomial, numerically (for equations solve cannot do)"),
    ("nintegrate", "nintegrate(f, (x, a, b))", "numeric integral by adaptive quadrature; a and b may be oo or -oo; for integrals with no closed form"),
    ("fzero", "fzero(f, (x, a, b))", "a root of f between a and b, where f changes sign (Brent's method)"),
    ("minimize", "minimize(f, (x, a, b))", "[x, f(x)] at the lowest point of f on [a, b]"),
    ("maximize", "maximize(f, (x, a, b))", "[x, f(x)] at the highest point of f on [a, b]"),
    ("nsolve", "nsolve(eq, x, guess)", "numeric root near a starting guess (Newton's method)"),
    ("apart", "apart(f, x)", "partial fractions of a rational function"),
    ("laplace", "laplace(f, t, s=s)", "Laplace transform of sums of t**n, exp, sin, cos, sinh and cosh terms"),
    ("inverse_laplace", "inverse_laplace(F, s, t=t)", "inverse Laplace transform of a rational function of s"),
    ("fourier", "fourier(f, t, w=w)", "Fourier transform of Gaussians, exp(-a*abs(t)) and 1/(t**2 + a**2), times powers of t"),
    ("inverse_fourier", "inverse_fourier(F, w, t=t)", "inverse Fourier transform (same table, by duality)"),
    ("series", "series(f, x, x0=0, n=6)", "Taylor polynomial up to order n"),
    (
        "solve",
        "solve(eq, x) | solve([eq1, eq2], [x, y]) | solve(x**2 > 4, x)",
        "solutions of one equation (polynomial, exp/log/trig), a linear system, a polynomial system (a list of solutions), or an inequality (an interval set)",
    ),
    (
        "dsolve",
        "dsolve(eq, y(x), ics=None, x0=0)",
        "solve an ordinary differential equation: first order linear, separable, Bernoulli or homogeneous, or linear with constant coefficients; ics lists y(x0), y'(x0), ...",
    ),
    ("coeffs", "coeffs(poly, x)", "coefficients, lowest degree first"),
    ("degree", "degree(poly, x)", "degree of a polynomial"),
    ("free_symbols", "free_symbols(expr)", "the symbols in an expression"),
    ("vec", "vec(items, dtype=exact)", "a numeric vector with an element type: exact (default), i8 i16 i32 i64, f32 f64"),
    ("matrix", "matrix([[1, 2], [3, 4]], dtype=exact)", "a numeric matrix with an element type"),
    ("zeros", "zeros(n | (rows, cols), dtype=exact)", "vector or matrix of zeros"),
    ("ones", "ones(n | (rows, cols), dtype=exact)", "vector or matrix of ones"),
    ("astype", "astype(a, dtype)", "convert a vector or matrix to another element type (explicit; types are never mixed implicitly)"),
    ("tolist", "tolist(a)", "a vector or matrix as a list"),
    ("shape", "shape(a)", "dimensions of a vector or matrix"),
    ("dot", "dot(u, v)", "dot product of two vectors"),
    ("norm", "norm(v)", "Euclidean length of a vector"),
    ("eigenvals", "eigenvals(matrix)", "eigenvalues of an exact matrix, repeated by multiplicity"),
    ("eigenvects", "eigenvects(matrix)", "[(eigenvalue, multiplicity, [eigenvectors])] of an exact matrix"),
    ("rref", "rref(matrix)", "(reduced row echelon form, [pivot columns]) of an exact matrix"),
    ("svd", "svd(matrix)", "(U, [singular values], V) with matrix == U * diag(s) * V^T, exactly (only the non-zero singular values)"),
    ("nullspace", "nullspace(matrix)", "a basis of the vectors v with matrix @ v == 0"),
    ("charpoly", "charpoly(matrix, x)", "det(matrix - x*I), the characteristic polynomial"),
    ("det", "det(matrix)", "determinant"),
    ("inv", "inv(matrix)", "inverse of a square matrix"),
    ("transpose", "transpose(matrix)", "swap rows and columns"),
    ("rank", "rank(matrix)", "rank of a matrix"),
    ("eye", "eye(n, dtype=exact)", "n by n identity matrix"),
    ("slider", "slider(lo, hi, value[, step])", "a number you can drag in the notebook; the cell shows a slider and dependents re-run as it moves"),
    ("gamma", "gamma(mu)", "the Dirac matrix γ^μ; use inside gamma_trace"),
    ("slash", "slash(p)", "the Dirac matrix p-slash for a momentum p (slash(p + q) is linear); use inside gamma_trace"),
    ("gamma_trace", "gamma_trace(a, b, ...)", "trace of a product of gamma(mu) and slash(p) matrices (items may be sums, e.g. slash(p) + m)"),
    ("metric", "metric(mu, nu)", "the metric tensor g^{mu nu}"),
    ("comp", "comp(p, mu)", "component p^mu of a four-vector"),
    ("pdot", "pdot(p, q)", "Lorentz product p.q of two four-vectors"),
    ("contract", "contract(expr)", "sum over repeated Lorentz indices (metric, comp); metric(mu, mu) is 4"),
    ("plot", "plot(f, (x, a, b)) | plot([f, g], (x, a, b))", "draw one or more curves"),
    ("scatter", "scatter(xs, ys) | scatter(ys)", "draw points (x against y, or against 0, 1, 2, …)"),
    ("bar", "bar(heights) | bar(labels, heights)", "draw a bar chart"),
    ("hist", "hist(data, bins=10)", "draw a histogram of the data"),
    ("read_csv", "read_csv(\"data.csv\", header=False, columns=False)", "read a CSV or TSV file from the notebook's folder"),
    ("write_csv", "write_csv(\"out.csv\", rows, header=None)", "write rows to a CSV or TSV file in the notebook's folder"),
    ("help", "help() | help('name')", "list the functions, or describe one"),
];

const METHODS: &[&str] = &[
    "expand",
    "cancel",
    "together",
    "factor",
    "simplify",
    "trigsimp",
    "refine",
    "replace",
    "findall",
    "subs",
    "diff",
    "integrate",
    "limit",
    "apart",
    "laplace",
    "inverse_laplace",
    "fourier",
    "inverse_fourier",
    "nroots",
    "nintegrate",
    "fzero",
    "minimize",
    "maximize",
    "nsolve",
    "latex",
    "pycode",
    "rustcode",
    "series",
    "solve",
    "dsolve",
    "coeffs",
    "degree",
    "free_symbols",
    "det",
    "inv",
    "transpose",
    "rank",
    "N",
    "astype",
    "slider",
    "tolist",
    "shape",
    "dot",
    "norm",
];

pub fn resolve(name: &str) -> Option<&'static str> {
    DOCS.iter().find(|d| d.0 == name).map(|d| d.0)
}

pub fn resolve_method(name: &str) -> Option<&'static str> {
    METHODS.iter().find(|m| **m == name).and_then(|m| resolve(m))
}

pub fn unknown_function_message(name: &str) -> String {
    let near = DOCS.iter().map(|d| d.0).filter(|c| edit_distance(name, c) <= 2.min(name.len() / 2)).min_by_key(|c| edit_distance(name, c));
    match near {
        Some(n) => format!("'{name}' is not defined. Did you mean '{n}'?"),
        None => format!("'{name}' is not defined. If it is an unknown function, declare it first: {name} = symbols('{name}')"),
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev.get(j).copied().unwrap_or(0) + usize::from(ca != cb);
            let del = prev.get(j + 1).copied().unwrap_or(0) + 1;
            let ins = cur.get(j).copied().unwrap_or(0) + 1;
            cur.push(sub.min(del).min(ins));
        }
        prev = cur;
    }
    prev.last().copied().unwrap_or(0)
}

// ---- helpers -----------------------------------------------------------------------------------------------------

fn as_symbol(v: &Value) -> R<Expr> {
    match v {
        Value::Expr(e) if e.as_sym().is_some() && !e.is_constant_symbol() => Ok(e.clone()),
        other => err(format!("expected a symbol such as x, got {other}")),
    }
}

/// The only free symbol of `e`, for calls like `diff(x**2)`.
fn only_symbol(e: &Expr, what: &str) -> R<Expr> {
    let syms = e.free_symbols();
    let mut it = syms.iter();
    match (it.next(), it.next()) {
        (Some(s), None) => Ok(Expr::sym(s)),
        (None, _) => err(format!("{what}: the expression has no symbol to work with")),
        _ => err(format!("{what}: which variable? Name it, e.g. {what}(expr, x)")),
    }
}

/// Apply `f` to a number/formula, or to every element of a (nested) list.
fn broadcast(v: &Value, f: &mut dyn FnMut(&Expr) -> R<Expr>) -> R<Value> {
    match v {
        Value::List(l) | Value::Tuple(l) => Ok(Value::list(l.iter().map(|x| broadcast(x, f)).collect::<R<_>>()?)),
        Value::Array(a) => Ok(Value::Array(Arc::new(a.map(f)?))),
        other => match numeric(other) {
            Some(e) => Ok(Value::from_expr(f(&e)?)),
            None => err(format!("expected a number or formula, got a {}", other.type_name())),
        },
    }
}

fn unary_math(name: &str, a: &Args, it: &Interp<'_>) -> R<Value> {
    a.limits(name, 1, 1)?;
    let out = broadcast(a.get(0)?, &mut |e| {
        let call = Expr::call(name, vec![e.clone()]);
        if matches!(name, "sqrt" | "sin" | "cos" | "tan") { Ok(alg::refine(&call, &it.assumptions(&[e]))?) } else { Ok(call) }
    })?;
    check_depth(it, out)
}

fn check_depth(it: &Interp<'_>, v: Value) -> R<Value> {
    match &v {
        Value::Expr(e) => it.checked(e.clone()),
        _ => Ok(v),
    }
}

fn eq_to_zero_form(e: &Expr) -> Expr {
    match e.kind() {
        Kind::Eq(l, r) => l.sub(r),
        _ => e.clone(),
    }
}

fn rules_from(v: &Value, out: &mut Vec<(Expr, Expr)>) -> R<()> {
    match v {
        Value::Expr(e) => match e.kind() {
            Kind::Eq(l, r) => {
                out.push((l.clone(), r.clone()));
                Ok(())
            }
            _ => err("substitution rules are written as x == value, or (x, value)"),
        },
        Value::List(l) | Value::Tuple(l) => {
            if let [a, b] = l.as_slice()
                && !matches!(a, Value::List(_) | Value::Tuple(_))
                && !is_equation(a)
                && !is_equation(b)
            {
                out.push((a.to_expr()?, b.to_expr()?));
                return Ok(());
            }
            l.iter().try_for_each(|x| rules_from(x, out))
        }
        other => err(format!("cannot use a {} as a substitution rule", other.type_name())),
    }
}

fn is_equation(v: &Value) -> bool {
    matches!(v, Value::Expr(e) if matches!(e.kind(), Kind::Eq(..)))
}

fn floor_div(n: &IBig, d: &IBig) -> IBig {
    let q = n / d;
    if (n - &q * d) * d.clone() < IBig::ZERO { q - IBig::ONE } else { q }
}

/// Floor and ceiling of an exact or float number as an integer expression.
fn floor_ceil(e: &Expr, ceil: bool) -> R<Expr> {
    let Some(n) = e.as_num() else {
        if e.free_symbols().is_empty() {
            let v = eval_f64(e, &|_| None)?;
            return float_to_int(if ceil { v.ceil() } else { v.floor() });
        }
        return err("floor/ceil need a number");
    };
    match n.parts() {
        Some((p, q)) => {
            let d = IBig::from(q);
            let f = floor_div(&p, &d);
            Ok(Expr::big(if ceil && &f * &d != p { f + IBig::ONE } else { f }))
        }
        None => float_to_int(if ceil { n.to_f64().ceil() } else { n.to_f64().floor() }),
    }
}

fn float_to_int(v: f64) -> R<Expr> {
    if !v.is_finite() || v.abs() > 1e30 {
        return err("the number is too large to turn into an integer");
    }
    Ok(Expr::big(IBig::from(v as i128)))
}

fn parse_symbol_names(s: &str) -> R<Vec<String>> {
    let names: Vec<String> = s.split(|c: char| c.is_whitespace() || c == ',').filter(|n| !n.is_empty()).map(str::to_string).collect();
    for n in &names {
        let mut chars = n.chars();
        let ok = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_') && chars.all(|c| c.is_alphanumeric() || c == '_');
        if !ok {
            return err(format!("'{n}' is not a valid symbol name"));
        }
        if matches!(n.as_str(), "E" | "pi" | "I") {
            return err(format!("'{n}' is already the constant {n}"));
        }
    }
    if names.is_empty() { err("symbols() needs at least one name") } else { Ok(names) }
}

fn plot_points(f: &Expr, x: &Expr, lo: f64, hi: f64) -> R<Vec<Vec<[f64; 2]>>> {
    const N: usize = 600;
    let name = x.as_sym().unwrap_or("x").to_string();
    let mut segments: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut cur: Vec<[f64; 2]> = Vec::new();
    for i in 0..=N {
        budget::tick()?;
        let t = lo + (hi - lo) * (i as f64) / (N as f64);
        match eval_f64(f, &|n| (n == name).then_some(t)) {
            Ok(y) if y.is_finite() && y.abs() < 1e12 => cur.push([t, y]),
            _ => {
                if !cur.is_empty() {
                    segments.push(std::mem::take(&mut cur));
                }
            }
        }
    }
    if !cur.is_empty() {
        segments.push(cur);
    }
    Ok(segments)
}

fn dtype_arg(a: &Args, at: usize) -> R<DType> {
    if let Some((k, _)) = a.kw.iter().find(|(k, _)| k != "dtype") {
        return err(format!("unknown keyword '{k}'; the only keyword is dtype="));
    }
    match a.opt(at, "dtype") {
        None => Ok(DType::Exact),
        Some(Value::DType(d)) => Ok(*d),
        Some(other) => err(format!("dtype must be one of exact, i8, i16, i32, i64, f32, f64, not {other}")),
    }
}

fn size_of(v: &Value) -> R<usize> {
    match numeric(v).and_then(|e| e.as_i64()).and_then(|n| usize::try_from(n).ok()) {
        Some(n) if n <= 100_000 => Ok(n),
        _ => err("a size must be a whole number between 0 and 100000"),
    }
}

fn matrix_arg(a: &Args) -> R<linalg::Matrix> {
    Ok(linalg::to_matrix(&a.expr(0)?)?)
}

// ---- dispatch ----------------------------------------------------------------------------------------------------

pub fn call(it: &mut Interp<'_>, name: &'static str, a: Args) -> R<Value> {
    budget::tick()?;
    match name {
        // ---- python builtins ----
        "print" => {
            let line = a.pos.iter().map(Value::to_text).collect::<Vec<_>>().join(" ");
            if it.stdout.len() + line.len() > 2_000_000 {
                return err("too much output");
            }
            it.stdout.push_str(&line);
            it.stdout.push('\n');
            Ok(Value::None)
        }
        "len" => {
            a.limits(name, 1, 1)?;
            let n = match a.get(0)? {
                Value::List(l) | Value::Tuple(l) => l.len(),
                Value::Str(s) => s.chars().count(),
                Value::Array(arr) => arr.rows,
                v @ Value::Range { .. } => it.iter_values(v)?.len(),
                other => return err(format!("a {} has no length", other.type_name())),
            };
            Ok(Value::int(i64::try_from(n).unwrap_or(i64::MAX)))
        }
        "range" => {
            a.limits(name, 1, 3)?;
            let (start, stop, step) = match a.pos.len() {
                1 => (0, a.int(0)?, 1),
                2 => (a.int(0)?, a.int(1)?, 1),
                _ => (a.int(0)?, a.int(1)?, a.int(2)?),
            };
            if step == 0 {
                return err("range() step cannot be zero");
            }
            Ok(Value::Range { start, stop, step })
        }
        "sum" | "prod" => {
            a.limits(name, 1, 2)?;
            let op = if name == "sum" { mathcraft_syntax::ast::BinOp::Add } else { mathcraft_syntax::ast::BinOp::Mul };
            let mut acc = match a.pos.get(1) {
                Some(v) => v.clone(),
                None => Value::int(i64::from(name == "prod")),
            };
            for v in it.iter_values(a.get(0)?)? {
                budget::tick()?;
                acc = it.binop(acc, op, v)?;
            }
            Ok(acc)
        }
        "min" | "max" => {
            let items = if a.pos.len() == 1 { it.iter_values(a.get(0)?)? } else { a.pos.clone() };
            let mut best: Option<(Expr, Value)> = None;
            for v in items {
                let Some(e) = numeric(&v) else { return err(format!("{name}() needs numbers")) };
                best = match best {
                    None => Some((e, v)),
                    Some((be, bv)) => {
                        let ord = order_numbers(&e, &be)?;
                        if (name == "min" && ord == Ordering::Less) || (name == "max" && ord == Ordering::Greater) { Some((e, v)) } else { Some((be, bv)) }
                    }
                };
            }
            best.map(|b| b.1).ok_or_else(|| EvalError::new(format!("{name}() of an empty sequence")))
        }
        "list" => {
            a.limits(name, 0, 1)?;
            match a.pos.first() {
                Some(v) => Ok(Value::list(it.iter_values(v)?)),
                None => Ok(Value::list(Vec::new())),
            }
        }
        "zip" => {
            let lists = a.pos.iter().map(|v| it.iter_values(v)).collect::<R<Vec<_>>>()?;
            let n = lists.iter().map(Vec::len).min().unwrap_or(0);
            Ok(Value::list((0..n).map(|i| Value::Tuple(Arc::new(lists.iter().filter_map(|l| l.get(i).cloned()).collect()))).collect()))
        }
        "enumerate" => {
            a.limits(name, 1, 1)?;
            let items = it.iter_values(a.get(0)?)?;
            Ok(Value::list(items.into_iter().enumerate().map(|(i, v)| Value::Tuple(Arc::new(vec![Value::int(i64::try_from(i).unwrap_or(0)), v]))).collect()))
        }
        "sorted" | "reversed" => {
            let mut items = it.iter_values(a.get(0)?)?;
            if name == "reversed" {
                items.reverse();
                return Ok(Value::list(items));
            }
            let mut failure = None;
            items.sort_by(|x, y| match (numeric(x), numeric(y), x, y) {
                (Some(p), Some(q), _, _) => order_numbers(&p, &q).unwrap_or_else(|e| {
                    failure = Some(e);
                    Ordering::Equal
                }),
                (_, _, Value::Str(p), Value::Str(q)) => p.cmp(q),
                _ => {
                    failure = Some(EvalError::new("sorted() needs numbers or strings"));
                    Ordering::Equal
                }
            });
            if let Some(e) = failure {
                return Err(e);
            }
            if let Some(v) = a.opt(1, "reverse")
                && it.truthy(v)?
            {
                items.reverse();
            }
            Ok(Value::list(items))
        }
        "any" | "all" => {
            a.limits(name, 1, 1)?;
            let mut result = name == "all";
            for v in it.iter_values(a.get(0)?)? {
                let t = it.truthy(&v)?;
                if name == "any" && t {
                    result = true;
                    break;
                }
                if name == "all" && !t {
                    result = false;
                    break;
                }
            }
            Ok(Value::Bool(result))
        }
        "format" => {
            a.limits(name, 1, 2)?;
            let spec = match a.pos.get(1) {
                Some(Value::Str(s)) => s.to_string(),
                Some(_) => return err("format() needs the spec as a string, like format(x, '.3f')"),
                None => String::new(),
            };
            Ok(Value::Str(Arc::from(crate::format::format_value(a.get(0)?, &spec)?.as_str())))
        }
        "repr" => {
            a.limits(name, 1, 1)?;
            Ok(Value::Str(Arc::from(a.get(0)?.to_string().as_str())))
        }
        "str" => {
            a.limits(name, 1, 1)?;
            Ok(Value::Str(Arc::from(a.get(0)?.to_text().as_str())))
        }
        "bool" => {
            a.limits(name, 1, 1)?;
            Ok(Value::Bool(it.truthy(a.get(0)?)?))
        }
        "float" => {
            a.limits(name, 1, 1)?;
            check_depth(it, broadcast(a.get(0)?, &mut |e| Ok(Expr::float(eval_f64(e, &|_| None)?)))?)
        }
        "int" => {
            a.limits(name, 1, 1)?;
            broadcast(a.get(0)?, &mut |e| match e.as_num().and_then(Num::parts) {
                Some((p, q)) => Ok(Expr::big(&p / IBig::from(q))),
                None => float_to_int(eval_f64(e, &|_| None)?.trunc()),
            })
        }
        "floor" | "ceil" => {
            a.limits(name, 1, 1)?;
            broadcast(a.get(0)?, &mut |e| floor_ceil(e, name == "ceil"))
        }
        "round" => {
            a.limits(name, 1, 2)?;
            let digits = a
                .opt(1, "digits")
                .map(|v| numeric(v).and_then(|e| e.as_i64()).ok_or_else(|| EvalError::new("round() digits must be an integer")))
                .transpose()?;
            broadcast(a.get(0)?, &mut |e| {
                let x = eval_f64(e, &|_| None)?;
                match digits {
                    None => {
                        let r = x.round();
                        // Python rounds half to even.
                        let r = if (x - x.trunc()).abs() == 0.5 && r % 2.0 != 0.0 { r - x.signum() } else { r };
                        float_to_int(r)
                    }
                    Some(d) => {
                        let m = 10f64.powi(i32::try_from(d).unwrap_or(0));
                        Ok(Expr::float((x * m).round() / m))
                    }
                }
            })
        }
        "factorial" => {
            a.limits(name, 1, 1)?;
            if let Value::Expr(e) = a.get(0)?
                && e.as_i64().is_none()
                && !e.free_symbols().is_empty()
            {
                return Ok(Value::from_expr(Expr::call("Gamma", vec![Expr::add(vec![e.clone(), Expr::one()])])));
            }
            let n = a.int(0)?;
            if !(0..=20_000).contains(&n) {
                return err("factorial() needs an integer from 0 to 20000");
            }
            let mut acc = IBig::ONE;
            for k in 2..=n {
                budget::tick()?;
                acc *= IBig::from(k);
            }
            Ok(Value::Expr(Expr::big(acc)))
        }
        "binomial" => {
            a.limits(name, 2, 2)?;
            let symbolic =
                |i: usize| a.get(i).ok().and_then(|v| if let Value::Expr(e) = v { Some(e.clone()) } else { None }).filter(|e| !e.free_symbols().is_empty());
            if symbolic(0).is_some() || symbolic(1).is_some() {
                return Ok(Value::from_expr(symbolic_binomial(&a.expr(0)?, &a.expr(1)?)?));
            }
            let (n, k) = (a.int(0)?, a.int(1)?);
            if n < 0 || k < 0 || k > n {
                return Ok(Value::int(0));
            }
            let k = k.min(n - k);
            let mut acc = IBig::ONE;
            for i in 0..k {
                budget::tick()?;
                acc = acc * IBig::from(n - i) / IBig::from(i + 1);
            }
            Ok(Value::Expr(Expr::big(acc)))
        }
        "summation" | "product" => {
            a.limits(name, 2, 2)?;
            let f = a.expr(0)?;
            let (Value::Tuple(range) | Value::List(range)) = a.get(1)? else { return err(format!("{name}(f, (k, a, b)) runs k from a to b")) };
            let [k, lo, hi] = range.as_slice() else { return err("the range is written (k, a, b)") };
            let (k, lo, hi) = (as_symbol(k)?, lo.to_expr()?, hi.to_expr()?);
            let result = if name == "product" { alg::product(&f, &k, &lo, &hi)? } else { alg::summation(&f, &k, &lo, &hi)? };
            match result {
                Some(s) => Ok(Value::from_expr(s)),
                None => err(format!("no closed form found for this {name}")),
            }
        }
        "isprime" | "nextprime" | "totient" | "factorint" => {
            a.limits(name, 1, 1)?;
            let n = a.int(0)?;
            let Ok(n) = u64::try_from(n) else { return err(format!("{name}() needs a non-negative integer that fits in 64 bits")) };
            let stuck = || EvalError::new(format!("{name}({n}): the number has no small factors and the search ran out of budget"));
            match name {
                "isprime" => Ok(Value::Bool(crate::numtheory::is_prime(n))),
                "nextprime" => crate::numtheory::next_prime(n).map(|p| Value::Expr(Expr::big(IBig::from(p)))).ok_or_else(stuck),
                "totient" => crate::numtheory::totient(n).map(|p| Value::Expr(Expr::big(IBig::from(p)))).ok_or_else(stuck),
                _ => {
                    let f = crate::numtheory::factor(n).ok_or_else(stuck)?;
                    Ok(Value::list(
                        f.into_iter().map(|(p, k)| Value::Tuple(Arc::new(vec![Value::Expr(Expr::big(IBig::from(p))), Value::int(i64::from(k))]))).collect(),
                    ))
                }
            }
        }
        "gcd" | "lcm" => {
            a.limits(name, 2, 2)?;
            if let (Some(Value::Expr(p)), Some(Value::Expr(q))) = (a.pos.first(), a.pos.get(1))
                && !(p.as_i64().is_some() && q.as_i64().is_some())
            {
                let r = if name == "gcd" { alg::poly_gcd(p, q)? } else { alg::poly_lcm(p, q)? };
                return match r {
                    Some(e) => Ok(Value::Expr(e)),
                    None => err(format!("{name}() of expressions needs polynomials with integer coefficients")),
                };
            }
            let (mut x, mut y) = (i128::from(a.int(0)?).abs(), i128::from(a.int(1)?).abs());
            let product = x * y;
            while y != 0 {
                (x, y) = (y, x % y);
            }
            Ok(Value::Expr(Expr::big(IBig::from(if name == "gcd" {
                x
            } else if x == 0 {
                0
            } else {
                product / x
            }))))
        }
        // ---- elementary functions ----
        "abs" => {
            a.limits(name, 1, 1)?;
            let out = broadcast(a.get(0)?, &mut |e| {
                if e.contains(&Expr::imag()) { Ok(alg::complex_abs(e)?) } else { Ok(alg::refine(&Expr::call("abs", vec![e.clone()]), &it.assumptions(&[e]))?) }
            })?;
            check_depth(it, out)
        }
        "arg" | "rewrite_trig" | "rewrite_exp" | "expand_trig" => {
            a.limits(name, 1, 1)?;
            let out = broadcast(a.get(0)?, &mut |e| {
                Ok(match name {
                    "arg" => alg::complex_arg(e)?,
                    "rewrite_trig" => alg::rewrite_trig(e)?,
                    "expand_trig" => alg::expand_trig(e)?,
                    _ => alg::rewrite_exp(e)?,
                })
            })?;
            check_depth(it, out)
        }
        "re" | "im" | "conjugate" => {
            a.limits(name, 1, 1)?;
            let out = broadcast(a.get(0)?, &mut |e| {
                Ok(match name {
                    "re" | "im" => {
                        let (re, im) = alg::complex_parts(e)?;
                        if name == "re" { re } else { im }
                    }
                    _ => alg::conjugate(e)?,
                })
            })?;
            check_depth(it, out)
        }
        "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "erf" | "erfi" | "Gamma" | "LambertW"
        | "Si" | "Ci" | "Ei" | "erfc" | "exp" | "sqrt" | "Heaviside" | "DiracDelta" | "zeta" => unary_math(name, &a, it),
        "sec" | "csc" | "cot" => {
            a.limits(name, 1, 1)?;
            let (num, den) = match name {
                "sec" => ("", "cos"),
                "csc" => ("", "sin"),
                _ => ("cos", "sin"),
            };
            let out = broadcast(a.get(0)?, &mut |e| {
                let top = if num.is_empty() { Expr::one() } else { Expr::call(num, vec![e.clone()]) };
                Ok(top.div(&Expr::call(den, vec![e.clone()])))
            })?;
            check_depth(it, out)
        }
        "polylog" => {
            a.limits(name, 2, 2)?;
            let (order, z) = (a.expr(0)?, a.expr(1)?);
            it.checked(Expr::call("polylog", vec![order, z]))
        }
        "atan2" => {
            a.limits(name, 2, 2)?;
            let (y, x) = (a.expr(0)?, a.expr(1)?);
            Ok(Value::Expr(alg::atan2(&y, &x)?))
        }
        "log" => {
            a.limits(name, 1, 2)?;
            let base = a.pos.get(1).map(Value::to_expr).transpose()?;
            let out = broadcast(a.get(0)?, &mut |e| {
                let ln = alg::refine(&Expr::call("log", vec![e.clone()]), &it.assumptions(&[e]))?;
                Ok(match &base {
                    Some(b) => ln.div(&Expr::call("log", vec![b.clone()])),
                    None => ln,
                })
            })?;
            check_depth(it, out)
        }
        // ---- algebra ----
        "symbols" => {
            if a.pos.len() != 1 {
                return err("symbols() takes a string such as 'x y z', plus keywords like positive=True");
            }
            let Value::Str(s) = a.get(0)? else { return err("symbols() takes a string such as 'x y z'") };
            let names = parse_symbol_names(s)?;
            let mut declared = Vec::new();
            for (k, v) in &a.kw {
                match v {
                    Value::Bool(true) => declared.push(k.as_str()),
                    Value::Bool(false) => {}
                    _ => return err(format!("{k}= takes True or False")),
                }
            }
            let facts = alg::Facts::from_names(declared).map_err(|bad| {
                EvalError::new(format!("unknown assumption '{bad}'; use positive, negative, nonnegative, nonpositive, nonzero, integer or real"))
            })?;
            for n in &names {
                it.declare(n, &facts);
            }
            let mut vals: Vec<Value> = names.iter().map(|n| Value::Expr(Expr::sym(n))).collect();
            if vals.len() == 1 { Ok(vals.swap_remove(0)) } else { Ok(Value::Tuple(Arc::new(vals))) }
        }
        "is_positive" | "is_negative" | "is_nonnegative" | "is_nonpositive" | "is_nonzero" | "is_integer" => {
            a.limits(name, 1, 1)?;
            let e = a.expr(0)?;
            let asm = it.assumptions(&[&e]);
            let sign = alg::sign_of(&e, &asm);
            use alg::Sign::{Neg, NonNeg, NonPos, Pos, Zero};
            let known = match name {
                "is_positive" => match sign {
                    Some(Pos) => Some(true),
                    Some(Neg | NonPos | Zero) => Some(false),
                    _ => None,
                },
                "is_negative" => match sign {
                    Some(Neg) => Some(true),
                    Some(Pos | NonNeg | Zero) => Some(false),
                    _ => None,
                },
                "is_nonnegative" => match sign {
                    Some(Pos | NonNeg | Zero) => Some(true),
                    Some(Neg) => Some(false),
                    _ => None,
                },
                "is_nonpositive" => match sign {
                    Some(Neg | NonPos | Zero) => Some(true),
                    Some(Pos) => Some(false),
                    _ => None,
                },
                "is_nonzero" => match sign {
                    Some(Zero) => Some(false),
                    _ if alg::is_nonzero(&e, &asm) => Some(true),
                    _ => None,
                },
                _ => match e.as_num() {
                    Some(n) if n.is_exact() => Some(n.is_integer()),
                    _ if alg::is_integer(&e, &asm) => Some(true),
                    _ => None,
                },
            };
            Ok(known.map_or(Value::None, Value::Bool))
        }
        "replace" => {
            a.limits(name, 2, 3)?;
            let mut rules: Vec<(Expr, Expr)> = Vec::new();
            if a.pos.len() == 3 {
                rules.push((a.expr(1)?, a.expr(2)?));
            } else {
                match a.get(1)? {
                    Value::List(items) | Value::Tuple(items) => {
                        for item in items.iter() {
                            match item {
                                Value::List(pair) | Value::Tuple(pair) => match pair.as_slice() {
                                    [p, r] => rules.push((p.to_expr()?, r.to_expr()?)),
                                    _ => return err("replace(expr, rules): each rule is a pair (pattern, replacement)"),
                                },
                                _ => return err("replace(expr, rules): each rule is a pair (pattern, replacement)"),
                            }
                        }
                    }
                    _ => return err("replace(expr, pattern, new) or replace(expr, [(pattern, new), ...])"),
                }
            }
            let out = broadcast(a.get(0)?, &mut |e| {
                let mut cur = e.clone();
                for (p, r) in &rules {
                    cur = alg::replace(&cur, p, r)?;
                }
                Ok(cur)
            })?;
            check_depth(it, out)
        }
        "pattern_match" => {
            a.limits(name, 2, 2)?;
            Ok(match alg::match_expr(&a.expr(0)?, &a.expr(1)?, true)? {
                Some(b) => Value::list(b.into_iter().map(|(n, v)| Value::Expr(Expr::eq(Expr::sym(&n), v))).collect()),
                None => Value::None,
            })
        }
        "findall" => {
            a.limits(name, 2, 2)?;
            Ok(Value::list(alg::find_all(&a.expr(0)?, &a.expr(1)?)?.into_iter().map(Value::from_expr).collect()))
        }
        "Eq" => {
            a.limits(name, 2, 2)?;
            Ok(Value::Expr(Expr::eq(a.expr(0)?, a.expr(1)?)))
        }
        "gamma" | "slash" | "comp" | "metric" | "pdot" => {
            let (lo, hi) = if matches!(name, "gamma" | "slash") { (1, 1) } else { (2, 2) };
            a.limits(name, lo, hi)?;
            let x = a.expr(0)?;
            Ok(Value::Expr(match name {
                "gamma" => amp::gamma(&x),
                "slash" => amp::slash(&x),
                _ => {
                    let y = a.expr(1)?;
                    match name {
                        "comp" => amp::comp(&x, &y),
                        "metric" => amp::metric(&x, &y),
                        _ => amp::pdot(&x, &y),
                    }
                }
            }))
        }
        "gamma_trace" => {
            let items = (0..a.pos.len()).map(|i| a.expr(i)).collect::<R<Vec<_>>>()?;
            check_depth(it, Value::Expr(amp::gamma_trace(&items)?))
        }
        "contract" => {
            a.limits(name, 1, 1)?;
            check_depth(it, Value::Expr(amp::contract(&a.expr(0)?)?))
        }
        "factor" if a.opt(1, "extension").is_some() => {
            if a.pos.len() > 2 || a.kw.iter().any(|(k, _)| k != "extension") {
                return err("factor(expr, extension=sqrt(2))");
            }
            let ext = a.opt(1, "extension").ok_or_else(|| EvalError::new("missing extension"))?.to_expr()?;
            let out = broadcast(a.get(0)?, &mut |e| Ok(alg::factor_over(e, &ext)?))?;
            check_depth(it, out)
        }
        "factor" if a.opt(1, "extension").is_some() => {
            if a.pos.len() > 2 || a.kw.iter().any(|(k, _)| k != "extension") {
                return err("factor(expr, extension=sqrt(2))");
            }
            let ext = a.opt(1, "extension").ok_or_else(|| EvalError::new("missing extension"))?.to_expr()?;
            let out = broadcast(a.get(0)?, &mut |e| Ok(alg::factor_over(e, &ext)?))?;
            check_depth(it, out)
        }
        "expand" | "simplify" | "trigsimp" | "factor" | "cancel" | "together" | "refine" => {
            a.limits(name, 1, 1)?;
            let out = broadcast(a.get(0)?, &mut |e| {
                Ok(match name {
                    "expand" => alg::expand(e)?,
                    "simplify" | "trigsimp" => alg::simplify_with(e, &it.assumptions(&[e]))?,
                    "refine" => alg::refine(e, &it.assumptions(&[e]))?,
                    "cancel" => alg::cancel(e)?,
                    "together" => {
                        let (n, d) = alg::together(e)?;
                        n.div(&d)
                    }
                    _ => alg::factor(e)?,
                })
            })?;
            check_depth(it, out)
        }
        "N" => {
            a.limits(name, 1, 1)?;
            check_depth(
                it,
                broadcast(a.get(0)?, &mut |e| {
                    // A complex result is shown as `re + im*I`, with the functions of a complex number evaluated.
                    if e.contains(&Expr::imag())
                        && let Ok((re, im)) = alg::complex_parts(e)
                    {
                        return Ok(alg::expand(&Expr::add(vec![approximate(&re)?, Expr::mul(vec![approximate(&im)?, Expr::imag()])]))?);
                    }
                    let v = approximate(e)?;
                    if v.contains(&Expr::imag()) { Ok(alg::expand(&v)?) } else { Ok(v) }
                })?,
            )
        }
        "subs" => {
            a.limits(name, 2, 3)?;
            let mut rules = Vec::new();
            if a.pos.len() == 3 {
                rules.push((a.expr(1)?, a.expr(2)?));
            } else {
                rules_from(a.get(1)?, &mut rules)?;
            }
            let out = broadcast(a.get(0)?, &mut |e| Ok(alg::subs(e, &rules)?))?;
            check_depth(it, out)
        }
        "diff" => {
            if a.pos.is_empty() {
                return err("diff() needs an expression: diff(f, x)");
            }
            let f = a.expr(0)?;
            let mut cur = f.clone();
            if a.pos.len() == 1 {
                cur = alg::diff(&cur, &only_symbol(&f, "diff")?)?;
            }
            let mut last: Option<Expr> = None;
            for arg in a.pos.iter().skip(1) {
                if let Some(n) = numeric(arg).and_then(|e| e.as_i64()) {
                    let Some(x) = &last else { return err("diff(f, x, n): name the variable (a symbol such as x) before the order") };
                    if !(1..=50).contains(&n) {
                        return err("the derivative order must be between 1 and 50");
                    }
                    cur = alg::diff_n(&cur, x, u32::try_from(n - 1).unwrap_or(0))?;
                } else {
                    let x = as_symbol(arg)?;
                    cur = alg::diff(&cur, &x)?;
                    last = Some(x);
                }
            }
            it.checked(cur)
        }
        "integrate" => {
            if a.pos.is_empty() {
                return err("integrate() needs an expression: integrate(f, x)");
            }
            let mut cur = a.expr(0)?;
            let mut specs: Vec<Value> = a.pos.iter().skip(1).cloned().collect();
            if specs.is_empty() {
                specs.push(Value::Expr(only_symbol(&cur, "integrate")?));
            }
            for spec in &specs {
                match spec {
                    Value::Tuple(t) | Value::List(t) => {
                        let [x, lo, hi] = t.as_slice() else { return err("a definite integral is written integrate(f, (x, a, b))") };
                        let (x, lo, hi) = (as_symbol(x)?, lo.to_expr()?, hi.to_expr()?);
                        let asm = it.assumptions(&[&cur, &lo, &hi]);
                        cur = alg::refine(&alg::integrate_definite_with(&cur, &x, &lo, &hi, &asm)?, &asm)?;
                    }
                    other => {
                        let x = as_symbol(other)?;
                        cur = match alg::integrate(&cur, &x)? {
                            Some(f) => alg::refine(&f, &it.assumptions(&[&cur]))?,
                            None => Expr::call("integrate", vec![cur, x]),
                        };
                    }
                }
            }
            it.checked(cur)
        }
        "Integral" => {
            a.limits(name, 2, 2)?;
            let f = a.expr(0)?;
            match a.get(1)? {
                Value::Tuple(t) | Value::List(t) => {
                    let [x, lo, hi] = t.as_slice() else { return err("a definite integral is written Integral(f, (x, a, b))") };
                    it.checked(Expr::call(name, vec![f, as_symbol(x)?, lo.to_expr()?, hi.to_expr()?]))
                }
                other => it.checked(Expr::call(name, vec![f, as_symbol(other)?])),
            }
        }
        "Sum" => {
            a.limits(name, 2, 2)?;
            let (Value::Tuple(range) | Value::List(range)) = a.get(1)? else { return err("Sum(f, (k, a, b)) sums f over k = a..b") };
            let [k, lo, hi] = range.as_slice() else { return err("the range is written (k, a, b)") };
            it.checked(Expr::call(name, vec![a.expr(0)?, as_symbol(k)?, lo.to_expr()?, hi.to_expr()?]))
        }
        "Derivative" => {
            a.limits(name, 2, 3)?;
            let mut parts = vec![a.expr(0)?, as_symbol(a.get(1)?)?];
            if a.pos.len() == 3 {
                parts.push(a.expr(2)?);
            }
            it.checked(Expr::call(name, parts))
        }
        "Limit" => {
            a.limits(name, 3, 3)?;
            it.checked(Expr::call(name, vec![a.expr(0)?, as_symbol(a.get(1)?)?, a.expr(2)?]))
        }
        "doit" => {
            a.limits(name, 1, 1)?;
            let out = broadcast(a.get(0)?, &mut |e| doit(e, &it.assumptions(&[e])))?;
            check_depth(it, out)
        }
        "limit" => {
            if a.pos.len() < 3 || a.pos.len() > 4 {
                return err("limit(f, x, a, dir='+-')");
            }
            let side = match a.opt(3, "dir") {
                None => alg::Side::Both,
                Some(Value::Str(s)) => match &**s {
                    "+" => alg::Side::Right,
                    "-" => alg::Side::Left,
                    "+-" => alg::Side::Both,
                    other => return err(format!("dir must be '+', '-' or '+-', not '{other}'")),
                },
                Some(_) => return err("dir must be the string '+', '-' or '+-'"),
            };
            let (f, x, at) = (a.expr(0)?, as_symbol(a.get(1)?)?, a.expr(2)?);
            let asm = it.assumptions(&[&f, &at]);
            it.checked(alg::refine(&alg::limit_side_with(&f, &x, &at, side, &asm)?, &asm)?)
        }
        "latex" => {
            a.limits(name, 1, 1)?;
            match a.get(0)?.latex() {
                Some(s) => Ok(Value::Str(s.into())),
                None => err("latex() takes an expression, a list or a matrix"),
            }
        }
        "pycode" | "rustcode" => {
            if a.pos.is_empty() || a.pos.len() > 4 {
                return err(format!("{name}(expr, args=None, name='f'{})", if name == "pycode" { ", numpy=False" } else { "" }));
            }
            let body = a.expr(0)?;
            let args: Vec<Expr> = match a.opt(1, "args") {
                None | Some(Value::None) => {
                    let mut all: Vec<Expr> = body.free_symbols().iter().map(|s| Expr::sym(s)).filter(|s| !s.is_constant_symbol()).collect();
                    all.sort();
                    all
                }
                Some(Value::List(v) | Value::Tuple(v)) => v.iter().map(as_symbol).collect::<R<_>>()?,
                Some(single) => vec![as_symbol(single)?],
            };
            let fname = match a.opt(2, "name") {
                None => "f".to_owned(),
                Some(Value::Str(s)) => s.to_string(),
                Some(_) => return err("name must be a string"),
            };
            let numpy = matches!(a.opt(3, "numpy"), Some(Value::Bool(true)));
            let target = if name == "rustcode" {
                mathcraft_core::codegen::Target::Rust
            } else if numpy {
                mathcraft_core::codegen::Target::NumPy
            } else {
                mathcraft_core::codegen::Target::Python
            };
            let code = mathcraft_core::codegen::function(&body, &args, &fname, target)?;
            Ok(Value::Str(code.into()))
        }
        "nintegrate" | "fzero" | "minimize" | "maximize" => numeric_tool(it, name, &a),
        "nsolve" => {
            a.limits(name, 3, 3)?;
            let f = eq_to_zero_form(&a.expr(0)?);
            let x = as_symbol(a.get(1)?)?;
            let df = alg::diff(&f, &x)?;
            let at = |e: &Expr, v: f64| eval_f64(e, &|n| (Some(n) == x.as_sym()).then_some(v));
            let mut v = eval_f64(&a.expr(2)?, &|_| None)?;
            for _ in 0..100 {
                it.checked(Expr::zero())?;
                let (fv, dv) = (at(&f, v)?, at(&df, v)?);
                if dv == 0.0 || !dv.is_finite() || !fv.is_finite() {
                    return err("nsolve: the derivative vanished; try another starting guess");
                }
                let step = fv / dv;
                v -= step;
                if step.abs() <= 1e-14 * (1.0 + v.abs()) {
                    return Ok(Value::Expr(Expr::float(v)));
                }
            }
            err("nsolve did not converge; try another starting guess")
        }
        "apart" => {
            a.limits(name, 1, 2)?;
            let e = a.expr(0)?;
            let x = match a.pos.get(1) {
                Some(v) => as_symbol(v)?,
                None => only_symbol(&e, "apart")?,
            };
            it.checked(alg::apart(&e, &x)?)
        }
        "laplace" | "inverse_laplace" | "fourier" | "inverse_fourier" => {
            a.limits(name, 2, 3)?;
            let e = a.expr(0)?;
            let to = if matches!(name, "laplace") {
                "s"
            } else if name == "fourier" {
                "w"
            } else {
                "t"
            };
            let x = as_symbol(a.pos.get(1).ok_or_else(|| EvalError::new(format!("{name}: name the variable")))?)?;
            let y = match a.pos.get(2) {
                Some(v) => as_symbol(v)?,
                None => Expr::sym(to),
            };
            let found = match name {
                "laplace" => alg::laplace(&e, &x, &y)?,
                "inverse_laplace" => alg::inverse_laplace(&e, &x, &y)?,
                "fourier" => alg::fourier(&e, &x, &y)?,
                _ => alg::inverse_fourier(&e, &x, &y)?,
            };
            match found {
                Some(r) => it.checked(r),
                None => err(format!("no closed form found for this {name}")),
            }
        }
        "series" => {
            if a.pos.len() < 2 || a.pos.len() > 4 {
                return err("series(f, x, x0=0, n=6)");
            }
            let x0 = a.opt(2, "x0").map(Value::to_expr).transpose()?.unwrap_or_else(Expr::zero);
            let n = a
                .opt(3, "n")
                .map(|v| numeric(v).and_then(|e| e.as_i64()).ok_or_else(|| EvalError::new("the series order must be an integer")))
                .transpose()?
                .unwrap_or(6);
            let order = u32::try_from(n).map_err(|_| EvalError::new("the series order must not be negative"))?;
            let s = alg::series(&a.expr(0)?, &as_symbol(a.get(1)?)?, &x0, order)?;
            it.checked(alg::expand(&s)?)
        }
        "solve" => solve(it, &a),
        "dsolve" => dsolve(it, &a),
        "nroots" => {
            a.limits(name, 1, 2)?;
            let f = eq_to_zero_form(&a.expr(0)?);
            let x = match a.pos.get(1) {
                Some(v) => as_symbol(v)?,
                None => only_symbol(&f, name)?,
            };
            Ok(Value::list(alg::nroots(&f, &x)?.into_iter().map(Value::from_expr).collect()))
        }
        "coeffs" | "degree" => {
            a.limits(name, 1, 2)?;
            let f = a.expr(0)?;
            let x = match a.pos.get(1) {
                Some(v) => as_symbol(v)?,
                None => only_symbol(&f, name)?,
            };
            let Some(c) = alg::to_poly(&f, &x)? else { return err("this is not a polynomial in that variable") };
            if name == "degree" {
                return Ok(Value::int(i64::try_from(c.len().saturating_sub(1)).unwrap_or(0)));
            }
            Ok(Value::list(c.into_iter().map(Value::Expr).collect()))
        }
        "free_symbols" => {
            a.limits(name, 1, 1)?;
            Ok(Value::list(a.expr(0)?.free_symbols().iter().map(|s| Value::Expr(Expr::sym(s))).collect()))
        }
        // ---- linear algebra ----
        "det" | "inv" | "transpose" | "rank" if matches!(a.pos.first(), Some(Value::Array(_))) => {
            a.limits(name, 1, 1)?;
            let Value::Array(arr) = a.get(0)? else { return err("expected a matrix") };
            match name {
                "det" => arr.det(),
                "inv" => Ok(Value::Array(Arc::new(arr.inverse()?))),
                "transpose" => Ok(Value::Array(Arc::new(arr.transpose()))),
                _ => Ok(Value::int(i64::try_from(arr.rank()?).unwrap_or(0))),
            }
        }
        "rref" | "svd" if matches!(a.pos.first(), Some(Value::Array(_))) => {
            a.limits(name, 1, 1)?;
            let Value::Array(arr) = a.get(0)? else { return err("expected a matrix") };
            if name == "rref" { arr.rref() } else { arr.svd() }
        }
        "eigenvals" | "eigenvects" | "nullspace" | "charpoly" if matches!(a.pos.first(), Some(Value::Array(_))) => {
            let Value::Array(arr) = a.get(0)? else { return err("expected a matrix") };
            match name {
                "eigenvals" => {
                    a.limits(name, 1, 1)?;
                    arr.eigenvals()
                }
                "eigenvects" => {
                    a.limits(name, 1, 1)?;
                    arr.eigenvects()
                }
                "nullspace" => {
                    a.limits(name, 1, 1)?;
                    arr.nullspace()
                }
                _ => {
                    a.limits(name, 2, 2)?;
                    arr.charpoly(&as_symbol(a.get(1)?)?)
                }
            }
        }
        "vec" | "matrix" => {
            let dt = dtype_arg(&a, 1)?;
            if a.pos.len() != 1 {
                return err(format!("{name}() takes the items and an optional dtype, e.g. {name}(..., dtype=f64)"));
            }
            Ok(Value::Array(Arc::new(array::build(dt, a.get(0)?, name == "matrix")?)))
        }
        "zeros" | "ones" | "eye" => {
            let dt = dtype_arg(&a, 1)?;
            if a.pos.len() != 1 {
                return err(format!("{name}() takes a size and an optional dtype, e.g. {name}(3, dtype=f64)"));
            }
            let (rows, cols) = match a.get(0)? {
                Value::Tuple(t) | Value::List(t) => match t.as_slice() {
                    [r, c] => (size_of(r)?, Some(size_of(c)?)),
                    _ => return err("a shape is (rows, columns)"),
                },
                v => (size_of(v)?, if name == "eye" { Some(size_of(v)?) } else { None }),
            };
            let one = i64::from(name != "zeros");
            Ok(Value::Array(Arc::new(array::filled(dt, rows, cols, &|i, j| if name == "eye" { i64::from(i == j) } else { one })?)))
        }
        "slider" => {
            let step = a.opt(3, "step");
            if a.pos.len() < 2 || a.pos.len() > 4 || a.kw.iter().any(|(k, _)| k != "step" && k != "value") {
                return err("slider(lo, hi, value) takes a range and a starting value, e.g. a = slider(0, 10, 2)");
            }
            let value = a.opt(2, "value").unwrap_or(a.get(0)?);
            let mut n = Vec::new();
            for v in [a.get(0)?, a.get(1)?, value].into_iter().chain(step) {
                match numeric(v).and_then(|e| e.as_num().map(|x| x.to_f64())) {
                    Some(x) if x.is_finite() => n.push(x),
                    _ => return err("slider() needs plain numbers, e.g. slider(0, 10, 2)"),
                }
            }
            let [lo, hi, x, ..] = n[..] else { return err("slider() needs a range and a value") };
            if lo >= hi {
                return err(format!("slider() needs lo < hi, got {lo} and {hi}"));
            }
            if x < lo || x > hi {
                return err(format!("slider value {x} is outside the range {lo} to {hi}"));
            }
            if n.get(3).is_some_and(|s| *s <= 0.0) {
                return err("slider() step must be positive");
            }
            Ok(value.clone())
        }
        "astype" => {
            a.limits(name, 2, 2)?;
            let (Value::Array(arr), Value::DType(d)) = (a.get(0)?, a.get(1)?) else {
                return err("astype(a, dtype) converts a vector or matrix, e.g. astype(A, f64)");
            };
            Ok(Value::Array(Arc::new(arr.cast(*d)?)))
        }
        "tolist" => {
            a.limits(name, 1, 1)?;
            match a.get(0)? {
                Value::Array(arr) => Ok(arr.to_list()),
                other => Ok(other.clone()),
            }
        }
        "shape" => {
            a.limits(name, 1, 1)?;
            let Value::Array(arr) = a.get(0)? else { return err("shape() takes a vector or matrix") };
            Ok(Value::Tuple(Arc::new(arr.shape().into_iter().map(|n| Value::int(i64::try_from(n).unwrap_or(0))).collect())))
        }
        "dot" | "norm" => {
            let want = if name == "dot" { 2 } else { 1 };
            a.limits(name, want, want)?;
            let (Value::Array(x), y) = (a.get(0)?, a.pos.get(1)) else { return err(format!("{name}() takes vectors; make one with vec([...])")) };
            if x.is_matrix() {
                return err(format!("{name}() takes vectors, not a matrix"));
            }
            let y = match y {
                Some(Value::Array(y)) if !y.is_matrix() => y.clone(),
                Some(_) => return err("dot() takes two vectors"),
                None => x.clone(),
            };
            let d = x.matmul(&y)?;
            if name == "dot" {
                return Ok(d);
            }
            match d {
                Value::Expr(e) => it.checked(Expr::pow(&e, &Expr::half())),
                other => Ok(other),
            }
        }
        "det" => {
            a.limits(name, 1, 1)?;
            it.checked(linalg::det(&matrix_arg(&a)?)?)
        }
        "inv" => {
            a.limits(name, 1, 1)?;
            it.checked(linalg::from_matrix(&linalg::inverse(&matrix_arg(&a)?)?))
        }
        "transpose" => {
            a.limits(name, 1, 1)?;
            it.checked(linalg::from_matrix(&linalg::transpose(&matrix_arg(&a)?)))
        }
        "rank" => {
            a.limits(name, 1, 1)?;
            Ok(Value::int(i64::try_from(linalg::rank(&matrix_arg(&a)?)?).unwrap_or(0)))
        }
        "plot" => plot(&a),
        "scatter" => crate::plots::scatter(&a),
        "bar" => crate::plots::bar(&a),
        "hist" => crate::plots::hist(&a),
        "read_csv" => crate::files::read_csv(&a),
        "write_csv" => crate::files::write_csv(&a),
        "help" => {
            a.limits(name, 0, 1)?;
            let text = match a.pos.first() {
                Some(Value::Str(n)) => match DOCS.iter().find(|d| d.0 == &**n) {
                    Some((_, sig, summary)) => format!("{sig}\n    {summary}"),
                    None => return err(unknown_function_message(n)),
                },
                Some(Value::Builtin(n)) => DOCS.iter().find(|d| d.0 == *n).map(|(_, sig, summary)| format!("{sig}\n    {summary}")).unwrap_or_default(),
                Some(_) => return err("help('name') takes the name of a function"),
                None => DOCS.iter().map(|(_, sig, summary)| format!("{sig:<52} {summary}")).collect::<Vec<_>>().join("\n"),
            };
            it.stdout.push_str(&text);
            it.stdout.push('\n');
            Ok(Value::None)
        }
        other => err(format!("'{other}' is not implemented")),
    }
}

fn solve(it: &Interp<'_>, a: &Args) -> R<Value> {
    a.limits("solve", 1, 2)?;
    match a.get(0)? {
        Value::List(items) | Value::Tuple(items) => {
            let eqs = items.iter().map(Value::to_expr).collect::<R<Vec<_>>>()?;
            let vars: Vec<Expr> = match a.pos.get(1) {
                Some(Value::List(v) | Value::Tuple(v)) => v.iter().map(as_symbol).collect::<R<_>>()?,
                Some(single) => vec![as_symbol(single)?],
                None => {
                    let mut all = std::collections::BTreeSet::new();
                    for e in &eqs {
                        all.extend(e.free_symbols());
                    }
                    all.iter().map(|s| Expr::sym(s)).collect()
                }
            };
            match linalg::solve_linear(&eqs, &vars) {
                Ok(Some(sol)) => Ok(Value::list(sol.into_iter().map(Value::Expr).collect())),
                Ok(None) => Ok(Value::list(Vec::new())),
                // not linear: eliminate variables; the answer is a list of solutions, each a list of `var == value`
                Err(e) if e.to_string().contains("only linear systems") => {
                    let sols = alg::solve_system(&eqs, &vars)?;
                    Ok(Value::list(
                        sols.into_iter().map(|s| Value::list(vars.iter().zip(s).map(|(v, val)| Value::Expr(Expr::eq(v.clone(), val))).collect())).collect(),
                    ))
                }
                Err(e) => Err(e.into()),
            }
        }
        single => {
            let eq = single.to_expr()?;
            if let Kind::Call(name, _) = eq.kind()
                && relation_op(name).is_some()
            {
                let x = match a.pos.get(1) {
                    Some(v) => as_symbol(v)?,
                    None => only_symbol(&eq, "solve")?,
                };
                return it.checked(alg::solve_inequality(&eq, &x)?);
            }
            let f = eq_to_zero_form(&eq);
            let x = match a.pos.get(1) {
                Some(v) => as_symbol(v)?,
                None => only_symbol(&f, "solve")?,
            };
            let asm = it.assumptions(&[&f]);
            let roots = alg::solve(&f, &x)?;
            // roots that depend on other symbols (solving for y in a circle) read better with the squares taken out of roots
            let tidy = |r: Expr| if r.free_symbols().is_empty() { r } else { alg::pull_squares(&r).unwrap_or(r) };
            roots.into_iter().filter(|r| alg::admissible(r, &x, &asm)).map(|r| it.checked(tidy(r))).collect::<R<Vec<_>>>().map(Value::list)
        }
    }
}

/// An end point of a numeric range: a number, or `oo` / `-oo`.
fn numeric_bound(e: &Expr) -> R<f64> {
    if *e == Expr::infinity() {
        return Ok(f64::INFINITY);
    }
    if *e == Expr::infinity().neg() {
        return Ok(f64::NEG_INFINITY);
    }
    eval_f64(e, &|_| None).map_err(Into::into)
}

/// `nintegrate`, `fzero`, `minimize` and `maximize`: `name(f, (x, a, b))` on plain floats.
fn numeric_tool(it: &Interp<'_>, name: &str, a: &Args) -> R<Value> {
    a.limits(name, 2, 2)?;
    let f = a.expr(0)?;
    let (Value::Tuple(range) | Value::List(range)) = a.get(1)? else { return err(format!("the range is written {name}(f, (x, a, b))")) };
    let [x, lo, hi] = range.as_slice() else { return err("the range is written (x, a, b)") };
    let (x, lo, hi) = (as_symbol(x)?, numeric_bound(&lo.to_expr()?)?, numeric_bound(&hi.to_expr()?)?);
    if lo.is_nan() || hi.is_nan() || (name != "nintegrate" && (!lo.is_finite() || !hi.is_finite() || lo >= hi)) {
        return err(if name == "nintegrate" { "the range ends must be numbers or oo" } else { "the range must be finite numbers with a < b" });
    }
    if f.free_symbols().iter().any(|s| Some(&**s) != x.as_sym()) {
        return err(format!("{name}: the only symbol allowed is {x}; give the others values"));
    }
    // a runaway call is stopped through the budget: the first error is kept and the function turns into NaN
    let failure = std::cell::RefCell::new(None);
    let sign = if name == "maximize" { -1.0 } else { 1.0 };
    let mut eval = |v: f64| match (budget::tick(), eval_f64(&f, &|n| (Some(n) == x.as_sym()).then_some(v))) {
        (Ok(()), Ok(r)) => sign * r,
        (Err(e), _) => {
            failure.borrow_mut().get_or_insert(EvalError::new(e.to_string()));
            f64::NAN
        }
        (_, Err(_)) => f64::NAN,
    };
    let out = match name {
        "nintegrate" => numerics::integrate(&mut eval, lo, hi).map(|v| Value::Expr(Expr::float(v))),
        "fzero" => numerics::find_root(&mut eval, lo, hi).map(|v| Value::Expr(Expr::float(v))),
        _ => numerics::minimize(&mut eval, lo, hi).map(|(p, v)| Value::list(vec![Value::Expr(Expr::float(p)), Value::Expr(Expr::float(sign * v))])),
    };
    if let Some(e) = failure.into_inner() {
        return Err(e);
    }
    let _ = it;
    out.ok_or_else(|| {
        EvalError::new(match name {
            "nintegrate" => "nintegrate: the integrand is not finite on this range, or the integral did not settle".to_owned(),
            "fzero" => "fzero: f must be finite and change sign between a and b".to_owned(),
            _ => format!("{name}: f has no finite value on this range"),
        })
    })
}

fn dsolve(it: &Interp<'_>, a: &Args) -> R<Value> {
    if a.pos.len() < 2 || a.pos.len() > 4 {
        return err("dsolve(eq, y(x), ics=None, x0=0)");
    }
    if let (Value::List(eqs), Value::List(fs)) = (a.get(0)?, a.get(1)?) {
        return dsolve_system(it, a, eqs, fs);
    }
    let (eq, f) = (a.expr(0)?, a.expr(1)?);
    let mut sols = alg::dsolve(&eq, &f)?;
    if let Some(ics) = a.opt(2, "ics") {
        let items: Vec<&Value> = match ics {
            Value::List(v) | Value::Tuple(v) => v.iter().collect(),
            single => vec![single],
        };
        // `y(0) == 1` is a comparison (a boolean) or an equation, never a value
        if items.iter().any(|v| matches!(v, Value::Bool(_)) || matches!(v, Value::Expr(e) if matches!(e.kind(), Kind::Eq(..)))) {
            return err("ics lists the values y(x0), y'(x0), ...: write ics=[1, 0], not equations like y(0) == 1");
        }
        let values: Vec<Expr> = items.into_iter().map(Value::to_expr).collect::<R<_>>()?;
        let x0 = a.opt(3, "x0").map(Value::to_expr).transpose()?.unwrap_or_else(Expr::zero);
        let Some(x) = f.children().first().cloned() else { return err("the unknown is written y(x)") };
        let mut fixed = Vec::new();
        for sol in &sols {
            let Kind::Eq(l, r) = sol.kind() else { continue };
            fixed.extend(alg::apply_conditions(r, &x, &x0, &values)?.into_iter().map(|v| Expr::eq(l.clone(), v)));
        }
        sols = fixed;
    }
    let mut out = Vec::new();
    for s in sols {
        out.push(it.checked(s)?);
    }
    Ok(if out.len() == 1 { out.remove(0) } else { Value::list(out) })
}

/// `dsolve([eq1, eq2], [x(t), y(t)], ics=[x(0), x'(0), ..., y(0), ...])`: a linear system with constant
/// coefficients through the Laplace transform; the constants are the initial values.
fn dsolve_system(it: &Interp<'_>, a: &Args, eqs: &[Value], fs: &[Value]) -> R<Value> {
    let eqs: Vec<Expr> = eqs.iter().map(Value::to_expr).collect::<R<_>>()?;
    let fs: Vec<Expr> = fs.iter().map(Value::to_expr).collect::<R<_>>()?;
    let Some(t) = fs.first().and_then(|f| f.children().first().cloned()) else { return err("the unknowns are written x(t), y(t)") };
    if fs.iter().any(|f| f.children() != [t.clone()]) {
        return err("every unknown must depend on the same variable");
    }
    let mut sols = alg::dsolve_laplace(&eqs, &fs, &t)?;
    if let Some(ics) = a.opt(2, "ics") {
        let items: Vec<Expr> = match ics {
            Value::List(v) | Value::Tuple(v) => v.iter().map(Value::to_expr).collect::<R<_>>()?,
            single => vec![single.to_expr()?],
        };
        let constants: Vec<Expr> = (1..=items.len()).map(|k| Expr::sym(&format!("C{k}"))).collect();
        if sols.iter().any(|s| s.contains(&Expr::sym(&format!("C{}", items.len() + 1)))) {
            return err("ics must list the initial value of every unknown and each derivative below its order, in order");
        }
        if a.opt(3, "x0").is_some_and(|v| v.to_expr().is_ok_and(|e| !e.is_zero())) {
            return err("a system is solved from x0 = 0");
        }
        let rules: Vec<(Expr, Expr)> = constants.into_iter().zip(items).collect();
        sols = sols
            .iter()
            .map(|s| match s.kind() {
                Kind::Eq(l, r) => alg::subs(r, &rules).map(|v| Expr::eq(l.clone(), v)).map_err(EvalError::from),
                _ => Ok(s.clone()),
            })
            .collect::<R<_>>()?;
    }
    let mut out = Vec::new();
    for s in sols {
        out.push(it.checked(s)?);
    }
    Ok(Value::list(out))
}

fn plot(a: &Args) -> R<Value> {
    if a.pos.is_empty() || a.pos.len() > 2 {
        return err("plot(f, (x, a, b)) draws f for x from a to b");
    }
    let curves: Vec<Expr> = match a.get(0)? {
        Value::List(l) => l.iter().map(Value::to_expr).collect::<R<_>>()?,
        single => vec![single.to_expr()?],
    };
    let (x, lo, hi) = match a.pos.get(1) {
        Some(Value::Tuple(t) | Value::List(t)) => {
            let [x, lo, hi] = t.as_slice() else { return err("the range is written (x, a, b)") };
            let (lo, hi) = (eval_f64(&lo.to_expr()?, &|_| None)?, eval_f64(&hi.to_expr()?, &|_| None)?);
            (as_symbol(x)?, lo, hi)
        }
        Some(_) => return err("the range is written (x, a, b)"),
        None => {
            let first = curves.first().ok_or_else(|| EvalError::new("nothing to plot"))?;
            (only_symbol(first, "plot")?, -10.0, 10.0)
        }
    };
    if lo.partial_cmp(&hi) != Some(Ordering::Less) || !lo.is_finite() || !hi.is_finite() {
        return err("the plot range must satisfy a < b");
    }
    let mut series = Vec::new();
    for c in &curves {
        if let Some(extra) = c.free_symbols().iter().find(|s| Some(&***s) != x.as_sym()) {
            return err(format!("cannot plot: '{extra}' has no value (plot only varies {x})"));
        }
        if c.contains(&Expr::imag()) {
            // a complex curve is drawn as its real and imaginary parts
            let (re, im) = alg::complex_parts(c)?;
            for (label, part) in [("re", re), ("im", im)] {
                if !part.is_zero() {
                    series.push(PlotSeries::line(format!("{label}({c})"), plot_points(&part, &x, lo, hi)?));
                }
            }
            continue;
        }
        series.push(PlotSeries::line(c.to_string(), plot_points(c, &x, lo, hi)?));
    }
    Ok(Value::Plot(Arc::new(PlotSpec { series, x_label: x.to_string(), x_ticks: Vec::new() })))
}

/// `binomial(n, k)` with symbols: `n*(n - 1)/2` for a small whole `k`, otherwise through Gamma as `factorial` does.
fn symbolic_binomial(n: &Expr, k: &Expr) -> Result<Expr, EvalError> {
    match k.as_i64() {
        Some(j) if j < 0 => Ok(Expr::zero()),
        Some(j) if j <= 20 => {
            let mut factors = Vec::new();
            for i in 0..j {
                factors.push(Expr::add(vec![n.clone(), Expr::int(-i)]).div(&Expr::int(i + 1)));
            }
            Ok(Expr::mul(factors))
        }
        _ => {
            let gamma = |u: &Expr| Expr::call("Gamma", vec![Expr::add(vec![u.clone(), Expr::one()])]);
            let rest = Expr::add(vec![n.clone(), k.neg()]);
            Ok(gamma(n).div(&Expr::mul(vec![gamma(k), gamma(&rest)])))
        }
    }
}

/// Evaluate the `Integral`, `Sum`, `Limit` and `Derivative` objects inside `e`; one with no closed form stays as it is.
fn doit(e: &Expr, asm: &alg::Assumptions) -> Result<Expr, EvalError> {
    let inner = e.map_children(|c| doit(c, asm).map_err(|x| mathcraft_core::MathError::unsupported(x.to_string())))?;
    let Kind::Call(name, args) = inner.kind() else { return Ok(inner) };
    Ok(match (&**name, args.as_slice()) {
        ("Integral", [f, x]) => alg::integrate(f, x)?.unwrap_or(inner),
        ("Integral", [f, x, lo, hi]) => alg::integrate_definite_with(f, x, lo, hi, asm)?,
        ("Sum", [f, k, lo, hi]) => alg::summation(f, k, lo, hi)?.unwrap_or(inner),
        ("Limit", [f, x, a]) => alg::limit_side_with(f, x, a, alg::Side::Both, asm)?,
        ("Derivative", [f, x]) => alg::diff(f, x)?,
        ("Derivative", [f, x, n]) => match n.as_i64().and_then(|k| u32::try_from(k).ok()) {
            Some(k) => alg::diff_n(f, x, k)?,
            None => inner,
        },
        _ => inner,
    })
}
