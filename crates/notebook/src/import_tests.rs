//! Imported snippets, run: each cell's value must be what the Wolfram statement means.

use crate::{CellKind, CellState, Notebook, RunRequest, Runner};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Import, run every cell and return the values shown, in order.
fn values(source: &str) -> Vec<String> {
    let (text, report) = crate::import::wolfram(source).unwrap();
    assert_eq!(report.translated, report.statements, "{:?}\n{text}", report.issues);
    run(&text)
}

fn run(text: &str) -> Vec<String> {
    let mut notebook = Notebook::from_text(text);
    let problems = notebook.check();
    assert!(problems.is_empty(), "{problems:?}\n{text}");
    let mut runner = Runner::new(Arc::new(AtomicBool::new(false)));
    notebook.run_blocking(&mut runner, RunRequest::All);
    let mut shown = Vec::new();
    for cell in notebook.cells.iter().filter(|c| c.kind == CellKind::Code) {
        assert_eq!(cell.state, CellState::Fresh, "{:?}\n{text}", cell.output);
        if let Some(Ok(Some(value))) = cell.output.as_ref().map(|o| &o.result) {
            shown.push(value.to_string());
        }
    }
    shown
}

#[test]
fn imported_snippets_evaluate() {
    let cases: &[(&str, &[&str])] = &[
        ("Integrate[x^2, {x, 0, 1}]", &["1/3"]),
        ("Integrate[1, {x, 0, 1}, {y, 0, x}]", &["1/2"]),
        ("f = x^3;\nD[f, x]", &["3*x**2"]),
        ("Limit[Sin[x]/x, x -> 0]", &["1"]),
        ("Sum[1/k^2, {k, 1, Infinity}]", &["pi**2/6"]),
        ("x /. Solve[x^2 == 4, x]", &["[-2, 2]"]),
        ("p = x^2 - 1;\np /. x -> 3", &["8"]),
        ("(x + 2 y) /. {x -> y, y -> x}", &["2*x + y"]),
        ("g[x_] := x^2 + 1\ng[3]", &["10"]),
        ("h[x_] = D[x^3, x]\nh[2]", &["12"]),
        ("g[x_] := x^3\ng'[t]\ng'[2]", &["3*t**2", "12"]),
        ("fact[n_] := If[n <= 1, 1, n fact[n - 1]]\nfact[5]", &["120"]),
        ("t[n_] := Module[{s = 0}, Do[s += i, {i, n}]; s]\nt[10]", &["55"]),
        ("#^2 + 1 &[4]", &["17"]),
        ("Table[i j, {i, 2}, {j, 3}]", &["[[1, 2, 3], [2, 4, 6]]"]),
        ("sq = #^2 &;\nsq /@ Range[3]", &["[1, 4, 9]"]),
        ("s = 0;\nDo[s = s + k, {k, 10}]\ns", &["55"]),
        ("m = {{1, 2}, {3, 4}};\nDet[m]\nm[[2, 1]]", &["-2", "3"]),
        ("{{1, 2}, {3, 4}} . {1, 1}", &["vec([3, 7])"]),
        ("Eigenvalues[{{2, 0}, {0, 3}}]", &["[2, 3]"]),
        ("a = b + 1\nu[a]", &["b + 1", "u(b + 1)"]),
        ("re = 3\nre + 1", &["3", "4"]),
        ("Apply[Plus, {1, 2, 3}]", &["6"]),
        ("Mod[-7, 3]", &["2"]),
        // A function that reads a name which changes: both have to share the cell.
        ("f[y_] := y + c\nc = 1;\nf[0]\nc = 2;\nf[0]", &["2"]),
        ("v[t]\nv[s] + 1", &["v(t)", "v(s) + 1"]),
    ];
    for (source, expected) in cases {
        assert_eq!(values(source), *expected, "for {source}");
    }
}

#[test]
fn a_partly_translated_file_still_runs() {
    let source = "(* ::Title:: *)\n(*Notes*)\n\nv = {1, 2};\n2 v\nw = Foo[v]\nw + 1\nz = 1\n";
    let (text, report) = crate::import::wolfram(source).unwrap();
    assert_eq!((report.statements, report.translated), (5, 2));
    assert_eq!(run(&text), ["1"]);
}
