//! Shared terminal cells. Only generated style sequences may enter a rendered line.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]

use unicode_width::UnicodeWidthStr as _;

const INDENT: &str = "  ";
const RESET: &str = "\u{1b}[0m";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Plain,
    Good,
    Bad,
    Quiet,
}

/// One value with its tone. The width of a cell is the width of its text.
pub struct Cell {
    text: String,
    tone: Tone,
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-7]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
pub fn cell(text: impl Into<String>, tone: Tone) -> Cell {
    Cell {
        text: crate::sanitize::single_line(&text.into()),
        tone,
    }
}

pub fn plain(text: impl Into<String>) -> Cell {
    cell(text, Tone::Plain)
}

impl Cell {
    pub fn painted(&self, color: bool) -> String {
        let code = match (color, self.tone) {
            (false, _) | (true, Tone::Plain) => return self.text.clone(),
            (true, Tone::Good) => "\u{1b}[32m",
            (true, Tone::Bad) => "\u{1b}[31m",
            (true, Tone::Quiet) => "\u{1b}[2m",
        };
        format!("{code}{}{RESET}", self.text)
    }
}

/// Aligned columns. A column is as wide as its widest cell plus `gap`, and at least `min`.
pub struct Columns {
    headers: Vec<&'static str>,
    widths: Vec<usize>,
}

impl Columns {
    pub fn new(headers: &[&'static str], rows: &[Vec<Cell>], min: usize, gap: usize) -> Self {
        let widths = headers
            .iter()
            .enumerate()
            .map(|(at, header)| {
                let widest = rows
                    .iter()
                    .map(|row| row[at].text.width())
                    .chain([(*header).width()])
                    .max()
                    .unwrap_or(0);
                (widest + gap).max(min)
            })
            .collect();
        Self {
            headers: headers.to_vec(),
            widths,
        }
    }

    pub fn line(&self, cells: &[Cell], color: bool) -> String {
        let mut line = String::from(INDENT);
        let last = cells.len() - 1;
        for (at, cell) in cells.iter().enumerate() {
            line.push_str(&cell.painted(color));
            if at != last {
                let used = cell.text.width();
                line.push_str(&" ".repeat(self.widths[at].saturating_sub(used)));
            }
        }
        line.push('\n');
        line
    }

    pub fn header(&self) -> String {
        let cells: Vec<_> = self.headers.iter().map(|header| plain(*header)).collect();
        self.line(&cells, false)
    }
}

/// Wrap already sanitised text, preserving trusted colour sequences and wide characters.
#[must_use]
pub fn wrap(text: &str, columns: usize) -> String {
    let mut out = String::new();
    let mut width = 0;
    let mut escape = false;
    for c in text.chars() {
        if c == '\x1b' {
            escape = true;
        }
        if escape {
            out.push(c);
            if c == 'm' {
                escape = false;
            }
            continue;
        }
        if c == '\n' {
            width = 0;
        }
        let size = unicode_width::UnicodeWidthChar::width(c).unwrap_or_default();
        if width > 0 && width + size > columns.max(1) {
            out.push('\n');
            width = 0;
        }
        out.push(c);
        width += size;
    }
    out
}

use std::path::PathBuf;
#[must_use]
pub fn access_root() -> Option<PathBuf> {
    std::env::var_os("OXIDEVAULT_ACCESS_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join(".oxidevault")))
        .filter(|dir| dir.is_absolute())
}

#[must_use]
pub fn width(text: &str) -> usize {
    text.width()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sixty_columns_with_wide_text() {
        let path = "東".repeat(61);
        let out = wrap(&path, 60);
        assert!(out.lines().all(|line| line.width() <= 60));
        assert_eq!(out.replace('\n', ""), path);
    }
}
