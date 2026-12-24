//! Grid position resolution, cell hit-testing, and shared scroll-window clamping.

use std::collections::HashSet;

use super::layout::grid_cell_rect;
use super::types::GridHit;
use super::UiState;

/// Keeps `scroll_offset` adjusted so `selected` is visible within `visible` rows,
/// and clamps `scroll_offset` to `[0, total.saturating_sub(visible)]`.
pub(super) fn clamp_scroll_window(
    selected: usize,
    scroll_offset: &mut usize,
    visible: usize,
    total: usize,
) {
    if selected < *scroll_offset {
        *scroll_offset = selected;
    } else if selected >= *scroll_offset + visible {
        *scroll_offset = selected + 1 - visible;
    }
    let max_scroll = total.saturating_sub(visible);
    if *scroll_offset > max_scroll {
        *scroll_offset = max_scroll;
    }
}

impl UiState {
    pub fn is_add_tile_cell(&self, vr: usize, col: usize) -> bool {
        vr + 1 == self.grid_rows() && col + 1 == self.grid_cols()
    }

    /// Resolves `(shortcut_idx, abs_row, col)` for every shortcut, honoring persisted explicit
    /// `(grid_col, grid_row)` coordinates and placing unplaced items into the first free slot
    /// (skipping the pinned bottom-right `+ 添加` tile).
    pub fn resolve_grid_positions(&self) -> Vec<(usize, usize, usize)> {
        let cols = self.grid_cols();
        let vis_rows = self.grid_rows();
        let mut occupied = HashSet::<(usize, usize)>::new();
        // Reserve the bottom-right visible cell for `+ 添加`.
        occupied.insert((self.grid_scroll_row + vis_rows - 1, cols - 1));

        let mut placed: Vec<Option<(usize, usize)>> = vec![None; self.shortcuts.len()];
        for (idx, s) in self.shortcuts.iter().enumerate() {
            if let (Some(c), Some(r)) = (s.grid_col, s.grid_row) {
                if c >= 0 && r >= 0 {
                    let pos = (r as usize, c as usize);
                    if pos.1 < cols && !occupied.contains(&pos) {
                        occupied.insert(pos);
                        placed[idx] = Some(pos);
                    }
                }
            }
        }

        let mut cursor_r = 0usize;
        let mut cursor_c = 0usize;
        let mut out = Vec::with_capacity(self.shortcuts.len());
        for (idx, slot) in placed.into_iter().enumerate() {
            let pos = if let Some(p) = slot {
                p
            } else {
                while occupied.contains(&(cursor_r, cursor_c)) {
                    cursor_c += 1;
                    if cursor_c >= cols {
                        cursor_c = 0;
                        cursor_r += 1;
                    }
                }
                let p = (cursor_r, cursor_c);
                occupied.insert(p);
                p
            };
            out.push((idx, pos.0, pos.1));
        }
        out
    }

    /// Returns the absolute `(abs_row, col)` cell under `(x, y)` (whether occupied or empty),
    /// excluding the pinned bottom-right `+ 添加` cell.
    pub fn grid_cell_at(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let cols = self.grid_cols();
        let vis_rows = self.grid_rows();
        for vr in 0..vis_rows {
            for col in 0..cols {
                if !grid_cell_rect(vr, col).contains(x, y) {
                    continue;
                }
                if self.is_add_tile_cell(vr, col) {
                    return None;
                }
                return Some((self.grid_scroll_row + vr, col));
            }
        }
        None
    }

    pub fn grid_total_rows(&self) -> usize {
        let max_placed = self
            .resolve_grid_positions()
            .into_iter()
            .map(|(_, r, _)| r + 1)
            .max()
            .unwrap_or(0);
        max_placed.max(self.grid_rows())
    }

    pub fn hit_test_grid(&self, x: i32, y: i32) -> Option<GridHit> {
        let cols = self.grid_cols();
        let vis_rows = self.grid_rows();
        let positions = self.resolve_grid_positions();
        for vr in 0..vis_rows {
            for col in 0..cols {
                if !grid_cell_rect(vr, col).contains(x, y) {
                    continue;
                }
                if self.is_add_tile_cell(vr, col) {
                    return Some(GridHit::AddTile);
                }
                let abs_row = self.grid_scroll_row + vr;
                return positions
                    .iter()
                    .find(|&&(_, r, c)| r == abs_row && c == col)
                    .map(|&(idx, _, _)| GridHit::Shortcut(idx));
            }
        }
        None
    }
}
