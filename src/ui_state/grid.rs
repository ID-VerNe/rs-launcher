//! Grid position resolution, cell hit-testing, and shared scroll-window clamping.

use std::collections::HashSet;

use super::UiState;
use super::layout::grid_cell_rect;
use super::types::GridHit;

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
    /// Returns true if visible cell `(vr, col)` is the fixed non-scrolling `+ 添加` tile at
    /// absolute cell `(grid_rows - 1, grid_cols - 1)`.
    pub fn is_add_tile_cell(&self, vr: usize, col: usize) -> bool {
        let abs_row = self.grid_scroll_row + vr;
        abs_row + 1 == self.grid_rows() && col + 1 == self.grid_cols()
    }

    /// Fixed absolute `(row, col)` reserved for the `+ 添加` tile.
    pub fn add_tile_pos(&self) -> (usize, usize) {
        (self.grid_rows() - 1, self.grid_cols() - 1)
    }

    /// Resolves `(shortcut_idx, abs_row, col)` for every shortcut, honoring persisted explicit
    /// `(grid_col, grid_row)` coordinates and placing unplaced items into the first free slot
    /// (skipping the fixed `(grid_rows - 1, grid_cols - 1)` `+ 添加` tile).
    pub fn resolve_grid_positions(&self) -> Vec<(usize, usize, usize)> {
        let cols = self.grid_cols();
        let mut occupied = HashSet::<(usize, usize)>::new();
        // Reserve the fixed bottom-right base cell for `+ 添加` regardless of scroll offset so
        // scrolling never displaces placed shortcuts.
        occupied.insert(self.add_tile_pos());

        let mut placed: Vec<Option<(usize, usize)>> = vec![None; self.shortcuts.len()];
        for (idx, s) in self.shortcuts.iter().enumerate() {
            if let (Some(c), Some(r)) = (s.grid_col, s.grid_row)
                && c >= 0
                && r >= 0
            {
                let pos = (r as usize, c as usize);
                if pos.1 < cols && !occupied.contains(&pos) {
                    occupied.insert(pos);
                    placed[idx] = Some(pos);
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

    /// Returns all navigable grid items (shortcuts + trailing `+ 添加` tile as index
    /// `self.shortcuts.len()`) sorted in visual `(abs_row, col)` reading order.
    pub fn grid_item_positions(&self) -> Vec<(usize, usize, usize)> {
        let mut items = self.resolve_grid_positions();
        let (add_r, add_c) = self.add_tile_pos();
        items.push((self.shortcuts.len(), add_r, add_c));
        items.sort_by_key(|&(_, r, c)| (r, c));
        items
    }

    /// Returns the absolute `(abs_row, col)` of `grid_sel` if present.
    pub fn grid_item_pos(&self, idx: usize) -> Option<(usize, usize)> {
        self.grid_item_positions()
            .into_iter()
            .find(|&(i, _, _)| i == idx)
            .map(|(_, r, c)| (r, c))
    }

    /// Returns the absolute `(abs_row, col)` cell under `(x, y)` (whether occupied or empty),
    /// excluding the fixed `+ 添加` cell.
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

    /// Computes `(src_idx, (dst_row, dst_col))` for keyboard Grid tile reordering (`Ctrl+Arrow`),
    /// returning `None` if `+ 添加` is selected or the move stays out of bounds / lands on `+ 添加`.
    pub fn grid_reorder_target(&self, dr: isize, dc: isize) -> Option<(usize, (usize, usize))> {
        if self.grid_sel >= self.shortcuts.len() {
            return None;
        }
        let positions = self.resolve_grid_positions();
        let &(_, src_r, src_c) = positions.iter().find(|&&(i, _, _)| i == self.grid_sel)?;
        let cols = self.grid_cols() as isize;
        let max_row = self.grid_total_rows().max(self.grid_rows()) as isize;
        let next_r = src_r as isize + dr;
        let next_c = src_c as isize + dc;
        if next_r < 0 || next_r >= max_row || next_c < 0 || next_c >= cols {
            return None;
        }
        let dst = (next_r as usize, next_c as usize);
        if dst == self.add_tile_pos() {
            return None;
        }
        Some((self.grid_sel, dst))
    }
}
