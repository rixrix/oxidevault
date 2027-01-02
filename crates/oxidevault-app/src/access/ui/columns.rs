//! Column widths for the tables of the screen.
//!
//! The library's cells all start from one full-width basis and a minimum of 100 points, so a
//! long text in a narrow row is drawn under its neighbour. Every table is built with a list of
//! [`Col`]s instead: a short column keeps one fixed width and its text wraps inside it, and a
//! long column takes the rest, down to its own minimum.
// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]

use std::cell::Cell;

use gpui::{InteractiveElement as _, IntoElement, ParentElement as _, Styled, div, px};
use gpui_component::table::{TableCell, TableHead};

/// How one column is sized.
#[derive(Clone, Copy)]
pub(super) enum Col {
    /// A short column: this many points, never more and never less.
    Fixed(f32),
    /// A long column: shares the remaining width by `grow`, and never gets narrower than `min`.
    Flex { min: f32, grow: f32 },
}

impl Col {
    /// A flexible column of weight 1.
    pub(super) const fn flex(min: f32) -> Self {
        Self::Flex { min, grow: 1. }
    }

    fn size<T: Styled>(self, el: T) -> T {
        match self {
            Self::Fixed(width) => el.w(px(width)).min_w(px(width)).flex_none(),
            Self::Flex { min, grow } => el.min_w(px(min)).flex_grow(grow).flex_shrink_1().flex_basis(px(0.)),
        }
    }
}

/// A head cell for `col`.
pub(super) fn head(col: Col) -> TableHead {
    col.size(TableHead::new())
}

/// Hands out the cells of one row in column order, each sized as its column. The content of
/// each is held in a box named `cell-<table>-<row>-<column>`, as wide as the column and free
/// to shrink, so a long text wraps inside its own cell.
pub(super) struct Cells {
    cols: &'static [Col],
    name: String,
    next: Cell<usize>,
}

impl Cells {
    pub(super) fn new(cols: &'static [Col], table: &str, row: impl std::fmt::Display) -> Self {
        Self {
            cols,
            name: format!("cell-{table}-{row}"),
            next: Cell::new(0),
        }
    }

    /// The cell of the next column, holding `content`.
    pub(super) fn put(&self, content: impl IntoElement) -> TableCell {
        let at = self.next.get();
        self.next.set(at + 1);
        let selector = format!("{}-{at}", self.name);
        self.cols
            .get(at)
            .copied()
            .unwrap_or(Col::flex(100.))
            .size(TableCell::new())
            .child(div().debug_selector(move || selector).w_full().min_w_0().child(content))
    }
}
