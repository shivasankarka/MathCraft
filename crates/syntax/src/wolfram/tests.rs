//! Translations of single snippets. What the results evaluate to is tested in `mathcraft-notebook`.

use super::*;

const RESERVED: &[&str] = &["re", "sum", "gamma", "det"];

fn run(source: &str) -> Import {
    import(source, RESERVED).unwrap()
}

/// The code of all code cells, with a blank line between cells.
fn code(source: &str) -> String {
    run(source).cells.iter().filter(|c| !c.markdown).map(|c| c.source.as_str()).collect::<Vec<_>>().join("\n\n")
}

/// The reasons statements were refused.
fn refused(source: &str) -> Vec<(u32, String)> {
    run(source).issues.into_iter().filter(|i| i.skipped).map(|i| (i.line, i.message)).collect()
}

#[track_caller]
fn check(source: &str, expected: &str) {
    assert_eq!(code(source), expected, "for {source}");
    assert_eq!(refused(source), vec![], "for {source}");
}

#[track_caller]
fn refuses(source: &str, line: u32, part: &str) {
    let r = refused(source);
    assert!(r.iter().any(|(l, m)| *l == line && m.contains(part)), "{source} gave {r:?}");
}

#[test]
fn operators_follow_wolfram_precedence() {
    check("a + b c^2", "a + b*c**2");
    check("-x^2", "-x**2");
    check("(-x)^2", "(-x)**2");
    check("x^-1", "x**-1");
    check("a^b^c", "a**b**c");
    check("(a^b)^c", "(a**b)**c");
    check("a/b c", "a/b*c");
    check("a/(b c)", "a/(b*c)");
    check("a - (b - c)", "a - (b - c)");
    check("2 x (x + 1)", "2*x*(x + 1)");
    check("a < b <= c", "a < b <= c");
    check("!(a && b) || c", "not (a and b) or c");
    check("x // Sin", "sin(x)");
    check("Sin @ x", "sin(x)");
    check("n! + 1", "factorial(n) + 1");
}

#[test]
fn literals_and_names() {
    check("007 + 1. + .5 + 2.5*^-3", "7 + 1.0 + 0.5 + 2.5e-3");
    check("\\[Alpha] + π + Infinity + I E", "alpha + pi + oo + I*E");
    check("re = 2;\nre + sum", "re_w = 2\nre_w + sum_w");
    check("Print[\"a \\\"b\\\"\"]", "print(\"a \\\"b\\\"\")");
}

#[test]
fn calculus_and_algebra() {
    check("D[f[x], {x, 2}]", "# functions the file uses without defining them\nf = symbols(\"f\")\n\ndiff(f(x), x, 2)");
    check("D[x y, x, y]", "diff(diff(x*y, x), y)");
    check("Integrate[x y, {x, 0, 1}, {y, 0, x}]", "integrate(integrate(x*y, (y, 0, x)), (x, 0, 1))");
    check("Sum[k, {k, n}]", "summation(k, (k, 1, n))");
    check("Product[k, {k, 2, 5}]", "product(k, (k, 2, 5))");
    check("Limit[1/x, x -> Infinity]", "limit(1/x, x, oo)");
    check("Log[2, 8]", "log(8, 2)");
    check("ArcTan[x, y]", "atan2(y, x)");
    check("LaplaceTransform[t, t, s]", "laplace(t, t, s=s)");
    check("expr /. {a -> b, b -> a}", "subs(expr, [a == b, b == a])");
}

#[test]
fn solving() {
    check("x /. Solve[x^2 == 1, x]", "solve(x**2 == 1, x)");
    check("s = Solve[x^2 == 1, x];\ns[[2]]\nx /. s[[1]]\nx^3 /. s", "s = solve(x**2 == 1, x)\ns[1]\n\ns[0]\n\n[subs(x**3, x, root_w) for root_w in s]");
    check("Solve[{x + y == 1, x - y == 0}, {x, y}]", "solve([x + y == 1, x - y == 0], [x, y])");
    check("FindRoot[Cos[x] - x, {x, 1}]", "nsolve(cos(x) - x == 0, x, 1)");
    refuses("s = Solve[{x + y == 1, x - y == 0}, {x, y}]\nx /. s", 2, "something other than rules");
}

#[test]
fn definitions_and_functions() {
    check("f[x_, y_] := x + y", "def f(x, y):\n    return x + y");
    check("h[x_] = D[x^3, x]", "h_rhs = diff(x**3, x)\ndef h(x):\n    return subs(h_rhs, symbols(\"x\"), x)");
    check("t[n_] := Module[{s = 0}, Do[s += i, {i, n}]; s]", "def t(n):\n    s = 0\n    for i in range(1, n + 1):\n        s += i\n    return s");
    check("w[n_] := With[{m = n + 1}, m^2]", "def w(n):\n    m = n + 1\n    return m**2");
    check("sq = #^2 &;\nsq[3]", "sq = lambda slot_0_1: slot_0_1**2\nsq(3)");
    check("Function[{a, b}, a b][2, 3]", "(lambda a, b: a*b)(2, 3)");
    check("{a, b} = {1, 2};", "a, b = 1, 2");
    refuses("f[0] = 1\nf[n_] := n f[n - 1]", 2, "several definitions");
    refuses("f[x_Integer] := x", 1, "several definitions or one for particular values");
    refuses("g[x_] := (y = x; y)", 1, "not one of its Module locals");
}

#[test]
fn tables_and_lists() {
    check("Table[i j, {i, 2}, {j, 0, 4, 2}]", "[[i*j for j in range(0, 5, 2)] for i in range(1, 3)]");
    check("Table[0, {3}]", "[0 for _count in range(3)]");
    check("Range[2, n]", "list(range(2, n + 1))");
    check("m = {{1, 2}, {3, 4}};\nm[[2, -1]]", "m = [[1, 2], [3, 4]]\nm[1][-1]");
    check("{1, 2} . {3, 4}", "vec([1, 2]) @ vec([3, 4])");
    check("Total[{1, 2}]", "sum([1, 2])");
}

#[test]
fn lists_are_not_guessed_at() {
    refuses("2 {1, 2}", 1, "arithmetic on a list");
    refuses("v = {1, 2}\nv + 1", 2, "arithmetic on a list");
    refuses("m = {{1, 2}}\n-m[[1]]", 2, "arithmetic on a list");
    refuses("Table[k, {k, 3}]^2", 1, "arithmetic on a list");
    refuses("f[x_] := 2 x\nf[{1, 2}]", 2, "a list passed to `f`");
    refuses("Total[{{1}, {2}}]", 1, "list of lists");
    refuses("v = {1, 2}\nv[[k]]", 2, "not a literal integer");
}

#[test]
fn lists_stay_known_through_functions() {
    // Each of these would silently repeat a list if the importer lost track of it.
    refuses("v = N[{1, 2}]\n2 v", 2, "arithmetic on a list");
    refuses("2 D[{x, x^2}, x]", 1, "arithmetic on a list");
    refuses("2 ({a, b} /. a -> 1)", 1, "arithmetic on a list");
    refuses("g = {#, 1} &;\n2 g[3]", 2, "arithmetic on a list");
    refuses("2 ({#, 1} &)[3]", 1, "arithmetic on a list");
    refuses("g = {#, 1} &;\n2 (g /@ {1, 2})", 2, "arithmetic on a list");
    refuses("f[x_] := 2 g[x]\ng[x_] := {x}\nf[1]", 1, "arithmetic on a list");
    refuses("f[v_] := 2 v\nf /@ {{1, 2}}", 2, "list of lists");
    check("2 Det[{{1, 2}, {3, 4}}]", "2*det([[1, 2], [3, 4]])");
    check("Sin[{1, 2}]", "sin([1, 2])");
}

#[test]
fn meaning_that_would_change_is_refused() {
    // Wolfram substitutes the iterator into g; a loop over `i` would leave g alone.
    refuses("g = i^2\nTable[g, {i, 3}]", 2, "`g` contains `i`");
    refuses("g[x_] := x + i\nTable[g[1], {i, 3}]", 2, "`g` contains `i`");
    refuses("k = 3\nSum[k, {k, 5}]", 2, "already has a definition");
    // The earlier use of `a` as a symbol must stay a symbol.
    refuses("D[a^2, a]\na = 3", 2, "used as a symbol on line 1");
    refuses("a = a + 1", 1, "in terms of itself");
    refuses("b = 1\nc := b\nb = 2", 2, "changes later");
    refuses("N = 3", 1, "protected");
    refuses("Select[v, EvenQ]", 1, "`Select` is not supported");
    refuses("x = Automatic", 1, "`Automatic`");
    refuses("y = %", 1, "`%`");
}

#[test]
fn whatever_depends_on_a_refusal_is_refused_too() {
    refuses("a = Foo[1]\nb = a + 1\nc = b", 3, "depends on `b`");
    // Even when the failure comes after the use.
    refuses("f[y_] := y + g[y]\ng[y_] := Foo[y]\nf[1]", 1, "depends on `g`");
    refuses("a[[1]] = 2\na", 2, "depends on `a`");
    refuses("l = {}\nAppendTo[l, 1]\nl", 3, "depends on `l`");
    refuses("n = 1\nn++\nn", 3, "depends on `n`");
}

#[test]
fn cells_follow_the_file() {
    let out = run("(* ::Section:: *)\n(*Title*)\n\n(* note *)\na = 1;\nb = a\n\nc = 2\n");
    assert_eq!(out.cells[1], Cell { markdown: true, source: "## Title".into() });
    assert_eq!(out.cells[2].source, "# note\na = 1\nb = a\nb");
    assert_eq!(out.cells[3].source, "c = 2\nc");
    // One name, one cell.
    check("s = 0;\n\nt = 1\n\ns = s + t", "s = 0\nt = 1\nprint(t)\ns = s + t\ns");
    check("x^2;", "_ = x**2");
    check("t = 0;\nDo[t += k, {k, 3}]", "t = 0\nfor _k in range(1, 4):\n    t += _k");
    refuses("Do[u += k, {k, 3}]", 1, "no value before it");
}

#[test]
fn comments_cannot_forge_cells() {
    let out = code("(* %% *)\n(*\n%% [markdown]\n*)\nFoo[\"\n%% x\"]");
    assert!(out.lines().all(|l| !l.starts_with("# %%")), "{out}");
}

#[test]
fn hostile_input_gives_errors() {
    let deep = format!("{}x{}", "(".repeat(100_000), ")".repeat(100_000));
    assert_eq!(refused(&deep).len(), 1);
    assert_eq!(refused(&format!("x{}", "^x".repeat(100_000))).len(), 1);
    assert_eq!(refused(&format!("f{}", "[1]".repeat(100_000))).len(), 1);
    assert_eq!(refused(&"-".repeat(100_000)).len(), 1);
    assert!(refused(&format!("1{}", " + x".repeat(20_000))).is_empty());
    for s in ["", "(*", "\"", "[", "]]]", "a[[", "x_", "#", "##", "\\[", "1^^", "1`", "$x", "@", "&", "f[,]", "{,", "a b )\nc", "é + 𝛼"] {
        let _ = run(s);
    }
    assert!(import(&" ".repeat(MAX_SOURCE + 1), RESERVED).is_err());
}

#[test]
fn one_bad_line_loses_only_itself() {
    let out = run("a = 1\nb = a /; True\nc = a + 1\n");
    assert_eq!((out.statements, out.translated), (3, 2));
}

#[test]
fn notebook_files_are_refused_with_advice() {
    for source in
        ["(*^\n::[ Information ]\n^*)\n", "(* Content-type: application/vnd.wolfram.mathematica *)\nNotebook[{}]", "\nNotebook[{Cell[\"x\", \"Input\"]}]"]
    {
        let error = import(source, &[]).err().unwrap_or_default();
        assert!(error.contains("notebook file"), "{source:?} gave {error:?}");
    }
}
