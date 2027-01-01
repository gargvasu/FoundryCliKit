//! Structured output rendering (`table`, `text`, `json`, `jsonl`, `csv`, `markdown`, `quiet`)
//! with ANSI sanitization, RFC 4180 CSV escaping, Markdown escaping, Unicode width,
//! and broken-pipe tolerance.

use std::io::Write;

use clap::ValueEnum;
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

use crate::error::CliError;
use crate::metadata::sanitize_terminal_text;

/// Output formats supported uniformly across FoundryCliKit CLIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum OutputFormat {
    #[default]
    Table,
    Text,
    Json,
    Jsonl,
    Csv,
    Markdown,
    Quiet,
}

/// Simple column/row table model for format-agnostic rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabularData {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl TabularData {
    #[must_use]
    pub fn new(headers: Vec<String>, rows: Vec<Vec<String>>) -> Self {
        Self { headers, rows }
    }

    /// Renders this table into the chosen [`OutputFormat`].
    ///
    /// # Errors
    /// Returns [`CliError::Other`] if JSON serialization fails.
    pub fn render(&self, format: OutputFormat) -> Result<String, CliError> {
        match format {
            OutputFormat::Table => Ok(self.render_table()),
            OutputFormat::Text => Ok(self.render_text()),
            OutputFormat::Json => self.render_json(),
            OutputFormat::Jsonl => self.render_jsonl(),
            OutputFormat::Csv => Ok(self.render_csv()),
            OutputFormat::Markdown => Ok(self.render_markdown()),
            OutputFormat::Quiet => Ok(self.render_quiet()),
        }
    }

    fn render_table(&self) -> String {
        let mut widths: Vec<usize> = self
            .headers
            .iter()
            .map(|h| sanitize_terminal_text(h).width())
            .collect();
        for row in &self.rows {
            for (i, cell) in row.iter().enumerate() {
                if let Some(w) = widths.get_mut(i) {
                    *w = (*w).max(sanitize_terminal_text(cell).width());
                }
            }
        }
        let mut out = String::new();
        for (i, h) in self.headers.iter().enumerate() {
            if i > 0 {
                out.push_str("  ");
            }
            let clean = sanitize_terminal_text(h);
            let pad = widths
                .get(i)
                .copied()
                .unwrap_or(0)
                .saturating_sub(clean.width());
            out.push_str(&clean);
            out.push_str(&" ".repeat(pad));
        }
        out.push('\n');
        for (i, w) in widths.iter().enumerate() {
            if i > 0 {
                out.push_str("  ");
            }
            out.push_str(&"-".repeat(*w));
        }
        out.push('\n');
        for row in &self.rows {
            for (i, cell) in row.iter().enumerate() {
                if i > 0 {
                    out.push_str("  ");
                }
                let clean = sanitize_terminal_text(cell);
                let pad = widths
                    .get(i)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(clean.width());
                out.push_str(&clean);
                out.push_str(&" ".repeat(pad));
            }
            out.push('\n');
        }
        out
    }

    fn render_text(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            let line: Vec<String> = row.iter().map(|c| sanitize_terminal_text(c)).collect();
            out.push_str(&line.join("\t"));
            out.push('\n');
        }
        out
    }

    fn row_objects(&self) -> Vec<serde_json::Map<String, serde_json::Value>> {
        self.rows
            .iter()
            .map(|row| {
                let mut map = serde_json::Map::new();
                for (i, h) in self.headers.iter().enumerate() {
                    let val = row.get(i).map_or("", String::as_str);
                    map.insert(h.clone(), serde_json::Value::String(val.to_owned()));
                }
                map
            })
            .collect()
    }

    fn render_json(&self) -> Result<String, CliError> {
        let objs = self.row_objects();
        serde_json::to_string_pretty(&objs)
            .map(|s| format!("{s}\n"))
            .map_err(|e| CliError::Other(format!("json encode: {e}")))
    }

    fn render_jsonl(&self) -> Result<String, CliError> {
        let mut out = String::new();
        for obj in self.row_objects() {
            let line = serde_json::to_string(&obj)
                .map_err(|e| CliError::Other(format!("jsonl encode: {e}")))?;
            out.push_str(&line);
            out.push('\n');
        }
        Ok(out)
    }

    fn render_csv(&self) -> String {
        let mut out = String::new();
        out.push_str(
            &self
                .headers
                .iter()
                .map(|h| csv_escape(h))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
        for row in &self.rows {
            out.push_str(
                &row.iter()
                    .map(|c| csv_escape(c))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            out.push('\n');
        }
        out
    }

    fn render_markdown(&self) -> String {
        let mut out = String::new();
        out.push('|');
        for h in &self.headers {
            out.push(' ');
            out.push_str(&md_escape(h));
            out.push_str(" |");
        }
        out.push('\n');
        out.push('|');
        for _ in &self.headers {
            out.push_str(" --- |");
        }
        out.push('\n');
        for row in &self.rows {
            out.push('|');
            for cell in row {
                out.push(' ');
                out.push_str(&md_escape(cell));
                out.push_str(" |");
            }
            out.push('\n');
        }
        out
    }

    fn render_quiet(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            if let Some(first) = row.first() {
                out.push_str(&sanitize_terminal_text(first));
                out.push('\n');
            }
        }
        out
    }
}

/// Escapes a CSV field per RFC 4180.
#[must_use]
pub fn csv_escape(field: &str) -> String {
    let clean = sanitize_terminal_text(field);
    if clean.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", clean.replace('"', "\"\""))
    } else {
        clean
    }
}

/// Escapes a Markdown table cell.
#[must_use]
pub fn md_escape(cell: &str) -> String {
    sanitize_terminal_text(cell)
        .replace('|', "\\|")
        .replace('\n', " ")
}

/// Serializes any value as pretty JSON.
///
/// # Errors
/// Returns [`CliError::Other`] on serialization failure.
pub fn to_pretty_json<T: Serialize>(value: &T) -> Result<String, CliError> {
    serde_json::to_string_pretty(value)
        .map(|s| format!("{s}\n"))
        .map_err(|e| CliError::Other(format!("json encode: {e}")))
}

/// Writes `content` to `writer`, treating `BrokenPipe` cleanly as success.
///
/// # Errors
/// Returns [`CliError::Io`] on non-`BrokenPipe` write failures.
pub fn write_stdout_safe<W: Write>(writer: &mut W, content: &str) -> Result<(), CliError> {
    match writer.write_all(content.as_bytes()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(CliError::Io(e)),
    }
}
