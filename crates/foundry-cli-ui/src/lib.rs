//! Reusable rich terminal presentation, ASCII art, charts, sparklines, gauges, and QR codes.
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

        let bars = render_bar_chart(&[("api", 10.0), ("db", 5.0)], 10, caps);
        assert!(bars.contains("##########"));

        let spark = render_sparkline(&[1.0, 2.0, 3.0, 2.0, 5.0], caps);
        assert_eq!(spark.chars().count(), 5);

        let gauge = render_gauge("CPU", 50.0, 10, caps);
        assert!(gauge.contains("#####....."));

        let qr = render_qr_code("https://example.com/device", false).unwrap();
        assert!(qr.contains('#'));
    }
}
