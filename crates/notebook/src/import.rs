//! Importing files from other systems as notebooks.

use crate::{CellKind, format};
use mathcraft_syntax::wolfram;

/// Translate a Wolfram Language file (`.wl`, `.m`) into notebook file text, with the report of what was left out.
pub fn wolfram(source: &str) -> Result<(String, wolfram::Import), String> {
    let reserved: Vec<&str> = mathcraft_eval::DOCS.iter().map(|d| d.0).collect();
    let import = wolfram::import(source, &reserved)?;
    let cells: Vec<format::CellText> = import
        .cells
        .iter()
        .map(|c| format::CellText { kind: if c.markdown { CellKind::Markdown } else { CellKind::Code }, source: c.source.clone() })
        .collect();
    Ok((format::write(&cells), import))
}
