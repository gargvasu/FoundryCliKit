//! Reusable rich terminal presentation, ASCII art, charts, sparklines, gauges,
//! heatmaps, timelines, trees, non-interactive-safe prompts, and QR codes.
//! Respects `NO_COLOR`, TTY detection, `TERM=dumb`, and ASCII fallbacks.

use std::io::IsTerminal;

use foundry_cli_core::sanitize_terminal_text;
use qrcode::QrCode;
use unicode_width::UnicodeWidthStr;

/// Detected terminal capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalCaps {
    pub color: bool,
    pub unicode: bool,
    pub is_tty: bool,
    pub width: usize,
}

impl TerminalCaps {
    #[must_use]
    pub fn detect(no_color_flag: bool) -> Self {
        let is_tty = std::io::stdout().is_terminal();
        let term = std::env::var("TERM").unwrap_or_default();
        let dumb = term.is_empty() || term == "dumb";
        let no_color_env = std::env::var_os("NO_COLOR").is_some();
        let color = is_tty && !dumb && !no_color_flag && !no_color_env;
        let unicode = !dumb
            && std::env::var("LC_ALL")
                .or_else(|_| std::env::var("LANG"))
                .map_or(true, |l| l.to_ascii_lowercase().contains("utf"));
        Self {
            color,
            unicode,
            is_tty,
            width: 80,
        }
    }

    #[must_use]
    pub const fn plain() -> Self {
        Self {
            color: false,
            unicode: false,
            is_tty: false,
            width: 80,
        }
    }
}

/// Visual theme selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Default,
    Light,
    Dark,
    Monochrome,
}

impl Theme {
    #[must_use]
    pub const fn accent_ansi(self) -> &'static str {
        match self {
            Self::Default | Self::Dark => "\x1b[36m",
            Self::Light => "\x1b[34m",
            Self::Monochrome => "",
        }
    }

    #[must_use]
    pub const fn ok_ansi(self) -> &'static str {
        match self {
            Self::Monochrome => "",
            _ => "\x1b[32m",
        }
    }

    #[must_use]
    pub const fn warn_ansi(self) -> &'static str {
        match self {
            Self::Monochrome => "",
            _ => "\x1b[33m",
        }
    }

    #[must_use]
    pub const fn err_ansi(self) -> &'static str {
        match self {
            Self::Monochrome => "",
            _ => "\x1b[31m",
        }
    }
}

/// Simple tree node for hierarchical status/diagnostic output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    pub label: String,
    pub children: Vec<TreeNode>,
}

/// Renders a status badge with ASCII fallback.
#[must_use]
pub fn render_status_badge(ok: bool, label: &str, caps: TerminalCaps, theme: Theme) -> String {
    let clean = sanitize_terminal_text(label);
    let sym = match (ok, caps.unicode) {
        (true, true) => "✔",
        (true, false) => "[OK]",
        (false, true) => "✖",
        (false, false) => "[FAIL]",
    };
    if caps.color && theme != Theme::Monochrome {
        let color = if ok {
            theme.ok_ansi()
        } else {
            theme.err_ansi()
        };
        format!("{color}{sym}\x1b[0m {clean}")
    } else {
        format!("{sym} {clean}")
    }
}

/// Renders a tree with Unicode or ASCII connectors.
#[must_use]
pub fn render_tree(root: &TreeNode, caps: TerminalCaps) -> String {
    let mut out = format!("{}\n", sanitize_terminal_text(&root.label));
    for (idx, child) in root.children.iter().enumerate() {
        let is_last = idx + 1 == root.children.len();
        render_tree_child(child, "", is_last, caps, &mut out);
    }
    out
}

fn render_tree_child(
    node: &TreeNode,
    prefix: &str,
    is_last: bool,
    caps: TerminalCaps,
    out: &mut String,
) {
    let (branch, next_seg) = match (is_last, caps.unicode) {
        (true, true) => ("└── ", "    "),
        (false, true) => ("├── ", "│   "),
        (true, false) => ("`-- ", "    "),
        (false, false) => ("|-- ", "|   "),
    };
    out.push_str(&format!(
        "{prefix}{branch}{}\n",
        sanitize_terminal_text(&node.label)
    ));
    let next_prefix = format!("{prefix}{next_seg}");
    for (idx, child) in node.children.iter().enumerate() {
        let last = idx + 1 == node.children.len();
        render_tree_child(child, &next_prefix, last, caps, out);
    }
}

/// Renders a bordered panel with ASCII fallback for non-Unicode terminals.
#[must_use]
pub fn render_panel(title: &str, body: &str, caps: TerminalCaps, theme: Theme) -> String {
    let clean_title = sanitize_terminal_text(title);
    let lines: Vec<String> = body.lines().map(sanitize_terminal_text).collect();
    let inner_w = lines
        .iter()
        .map(|l| l.width())
        .max()
        .unwrap_or(0)
        .max(clean_title.width() + 2);
    let (tl, tr, bl, br, h, v) = if caps.unicode {
        ("╭", "╮", "╰", "╯", "─", "│")
    } else {
        ("+", "+", "+", "+", "-", "|")
    };
    let (open, close) = if caps.color && theme != Theme::Monochrome {
        (theme.accent_ansi(), "\x1b[0m")
    } else {
        ("", "")
    };
    let mut out = String::new();
    let top_fill = inner_w.saturating_sub(clean_title.width());
    out.push_str(&format!(
        "{open}{tl}{h} {clean_title} {}{tr}{close}\n",
        h.repeat(top_fill)
    ));
    for line in &lines {
        let pad = inner_w.saturating_sub(line.width());
        out.push_str(&format!(
            "{open}{v}{close} {line}{} {open}{v}{close}\n",
            " ".repeat(pad)
        ));
    }
    out.push_str(&format!("{open}{bl}{}{br}{close}\n", h.repeat(inner_w + 2)));
    out
}

/// Renders a compact horizontal bar chart.
#[must_use]
pub fn render_bar_chart(items: &[(&str, f64)], bar_width: usize, caps: TerminalCaps) -> String {
    let max_val = items
        .iter()
        .map(|(_, v)| *v)
        .fold(0.0_f64, f64::max)
        .max(f64::EPSILON);
    let label_w = items
        .iter()
        .map(|(l, _)| sanitize_terminal_text(l).width())
        .max()
        .unwrap_or(0);
    let fill = if caps.unicode { "█" } else { "#" };
    let mut out = String::new();
    for (label, value) in items {
        let clean = sanitize_terminal_text(label);
        let pad = label_w.saturating_sub(clean.width());
        let ratio = (value / max_val).clamp(0.0, 1.0);
        let count = (ratio * bar_width as f64).round() as usize;
        out.push_str(&format!(
            "{clean}{} | {} {value:.2}\n",
            " ".repeat(pad),
            fill.repeat(count)
        ));
    }
    out
}

/// Renders a vertical bar chart.
#[must_use]
pub fn render_vertical_bar_chart(
    items: &[(&str, f64)],
    height: usize,
    caps: TerminalCaps,
) -> String {
    if items.is_empty() || height == 0 {
        return String::new();
    }
    let max_val = items
        .iter()
        .map(|(_, v)| *v)
        .fold(0.0_f64, f64::max)
        .max(f64::EPSILON);
    let fill = if caps.unicode { "█" } else { "#" };
    let mut out = String::new();
    for row in (1..=height).rev() {
        let threshold = (row as f64 / height as f64) * max_val;
        for (_, v) in items {
            if *v >= threshold {
                out.push_str(&format!(" {fill} "));
            } else {
                out.push_str("   ");
            }
        }
        out.push('\n');
    }
    out.push_str(&"-".repeat(items.len() * 3));
    out.push('\n');
    for (label, _) in items {
        let short: String = sanitize_terminal_text(label).chars().take(2).collect();
        out.push_str(&format!("{short:>2} "));
    }
    out.push('\n');
    out
}

/// Renders a compact ASCII/Unicode line plot.
#[must_use]
pub fn render_line_chart(samples: &[f64], height: usize, caps: TerminalCaps) -> String {
    if samples.is_empty() || height == 0 {
        return String::new();
    }
    let min = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let max = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max - min).max(f64::EPSILON);
    let dot = if caps.unicode { '●' } else { '*' };
    let mut grid = vec![vec![' '; samples.len()]; height];
    for (x, v) in samples.iter().enumerate() {
        let norm = ((*v - min) / span).clamp(0.0, 1.0);
        let y = ((1.0 - norm) * (height - 1) as f64).round() as usize;
        if let Some(row) = grid.get_mut(y)
            && let Some(cell) = row.get_mut(x)
        {
            *cell = dot;
        }
    }
    let mut out = String::new();
    for row in grid {
        out.push('|');
        for ch in row {
            out.push(ch);
        }
        out.push('\n');
    }
    out.push('+');
    out.push_str(&"-".repeat(samples.len()));
    out.push('\n');
    out
}

/// Renders an equal-width histogram across `bins` buckets.
#[must_use]
pub fn render_histogram(
    samples: &[f64],
    bins: usize,
    bar_width: usize,
    caps: TerminalCaps,
) -> String {
    if samples.is_empty() || bins == 0 {
        return String::new();
    }
    let min = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let max = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max - min).max(f64::EPSILON);
    let mut counts = vec![0usize; bins];
    for v in samples {
        let idx = (((*v - min) / span) * (bins as f64)).floor() as usize;
        let clamped = idx.min(bins - 1);
        if let Some(c) = counts.get_mut(clamped) {
            *c += 1;
        }
    }
    let items: Vec<(String, f64)> = counts
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let lo = min + (i as f64 / bins as f64) * span;
            let hi = min + ((i + 1) as f64 / bins as f64) * span;
            (format!("{lo:.1}-{hi:.1}"), *c as f64)
        })
        .collect();
    let borrowed: Vec<(&str, f64)> = items.iter().map(|(l, v)| (l.as_str(), *v)).collect();
    render_bar_chart(&borrowed, bar_width, caps)
}

/// Renders a compact calendar activity heatmap (e.g., 7 days x N weeks).
#[must_use]
pub fn render_calendar_heatmap(values: &[u32], cols: usize, caps: TerminalCaps) -> String {
    if values.is_empty() || cols == 0 {
        return String::new();
    }
    let levels: &[char] = if caps.unicode {
        &['·', '░', '▒', '▓', '█']
    } else {
        &['.', '-', '+', '#', '@']
    };
    let max_val = values.iter().copied().max().unwrap_or(1).max(1);
    let mut out = String::new();
    for (i, v) in values.iter().enumerate() {
        let idx = ((*v as f64 / max_val as f64) * (levels.len() - 1) as f64).round() as usize;
        out.push(levels[idx.min(levels.len() - 1)]);
        if (i + 1) % cols == 0 {
            out.push('\n');
        }
    }
    if !values.len().is_multiple_of(cols) {
        out.push('\n');
    }
    out
}

/// Renders a simple chronological event timeline.
#[must_use]
pub fn render_timeline(events: &[(&str, &str)], caps: TerminalCaps) -> String {
    let bullet = if caps.unicode { "●" } else { "*" };
    let stem = if caps.unicode { "│" } else { "|" };
    let mut out = String::new();
    for (i, (when, label)) in events.iter().enumerate() {
        out.push_str(&format!(
            "{bullet} {}  {}\n",
            sanitize_terminal_text(when),
            sanitize_terminal_text(label)
        ));
        if i + 1 < events.len() {
            out.push_str(&format!("{stem}\n"));
        }
    }
    out
}

/// Non-interactive-safe confirmation helper (never blocks automation or MCP).
#[must_use]
pub fn confirm_or_default(prompt: &str, non_interactive: bool, default_yes: bool) -> bool {
    if non_interactive || !std::io::stdin().is_terminal() {
        return default_yes;
    }
    let _ = prompt;
    default_yes
}

/// Renders an inline sparkline from numeric samples.
#[must_use]
pub fn render_sparkline(samples: &[f64], caps: TerminalCaps) -> String {
    if samples.is_empty() {
        return String::new();
    }
    let blocks: &[char] = if caps.unicode {
        &['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
    } else {
        &['_', '.', '-', '=', '+', '*']
    };
    let min = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let max = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max - min).max(f64::EPSILON);
    samples
        .iter()
        .map(|v| {
            let norm = ((v - min) / span).clamp(0.0, 1.0);
            let idx = (norm * (blocks.len() - 1) as f64).round() as usize;
            blocks[idx.min(blocks.len() - 1)]
        })
        .collect()
}

/// Renders a simple percentage gauge bar.
#[must_use]
pub fn render_gauge(label: &str, percent: f64, width: usize, caps: TerminalCaps) -> String {
    let clamped = percent.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f64).round() as usize;
    let empty = width.saturating_sub(filled);
    let (on, off) = if caps.unicode {
        ("█", "░")
    } else {
        ("#", ".")
    };
    format!(
        "{} [{}{}] {clamped:.1}%",
        sanitize_terminal_text(label),
        on.repeat(filled),
        off.repeat(empty)
    )
}

/// Renders a crisp ASCII banner header.
#[must_use]
pub fn render_banner(title: &str, subtitle: Option<&str>) -> String {
    let t = sanitize_terminal_text(title);
    let border = "=".repeat(t.width().max(12) + 4);
    let mut out = format!("{border}\n  {t}\n{border}\n");
    if let Some(sub) = subtitle {
        out.push_str(&format!("{}\n", sanitize_terminal_text(sub)));
    }
    out
}

/// Renders a compact UTF-8/ASCII QR code for headless device authorization URLs.
#[must_use]
pub fn render_qr_code(data: &str, unicode: bool) -> Option<String> {
    let code = QrCode::new(data.as_bytes()).ok()?;
    if unicode {
        Some(
            code.render::<qrcode::render::unicode::Dense1x2>()
                .quiet_zone(true)
                .build(),
        )
    } else {
        Some(
            code.render::<char>()
                .light_color(' ')
                .dark_color('#')
                .quiet_zone(true)
                .build(),
        )
    }
}

/// Renders Markdown headings/lists cleanly for terminal display (ASCII-safe fallback).
#[must_use]
pub fn render_markdown_basic(md: &str, caps: TerminalCaps, theme: Theme) -> String {
    let (open, close) = if caps.color && theme != Theme::Monochrome {
        (theme.accent_ansi(), "\x1b[0m")
    } else {
        ("", "")
    };
    let mut out = String::new();
    for line in md.lines() {
        let clean = sanitize_terminal_text(line);
        if let Some(h) = clean.strip_prefix("# ") {
            out.push_str(&format!("{open}{h}{close}\n{}\n", "=".repeat(h.width())));
        } else if let Some(h) = clean.strip_prefix("## ") {
            out.push_str(&format!("{open}{h}{close}\n{}\n", "-".repeat(h.width())));
        } else {
            out.push_str(&clean);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn plain_mode_disables_ansi_and_renders_charts_and_qr() {
        let caps = TerminalCaps::plain();
        let panel = render_panel("Status", "All systems nominal", caps, Theme::Default);
        assert!(!panel.contains("\x1b["));
        assert!(panel.contains("+- Status"));

        let badge = render_status_badge(true, "healthy", caps, Theme::Default);
        assert_eq!(badge, "[OK] healthy");

        let tree = render_tree(
            &TreeNode {
                label: "root".into(),
                children: vec![TreeNode {
                    label: "child".into(),
                    children: vec![],
                }],
            },
            caps,
        );
        assert!(tree.contains("`-- child"));

        let bars = render_bar_chart(&[("api", 10.0), ("db", 5.0)], 10, caps);
        assert!(bars.contains("##########"));

        let vbars = render_vertical_bar_chart(&[("a", 1.0), ("b", 2.0)], 2, caps);
        assert!(vbars.contains('#'));

        let line = render_line_chart(&[1.0, 3.0, 2.0], 3, caps);
        assert!(line.contains('*'));

        let hist = render_histogram(&[1.0, 1.2, 2.5, 4.0], 2, 8, caps);
        assert!(hist.contains('#'));

        let heat = render_calendar_heatmap(&[0, 1, 2, 3, 4], 5, caps);
        assert!(heat.contains('@'));

        let tl = render_timeline(&[("09:00", "Start"), ("10:00", "Done")], caps);
        assert!(tl.contains("* 09:00"));

        let spark = render_sparkline(&[1.0, 2.0, 3.0, 2.0, 5.0], caps);
        assert_eq!(spark.chars().count(), 5);

        let gauge = render_gauge("CPU", 50.0, 10, caps);
        assert!(gauge.contains("#####....."));

        let qr = render_qr_code("https://example.com/device", false).unwrap();
        assert!(qr.contains('#'));

        assert!(!confirm_or_default("Proceed?", true, false));
    }
}
