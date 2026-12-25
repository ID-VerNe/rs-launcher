//! Reusable single-line text editing cursor and selection state.
//!
//! All indices are Unicode scalar (`char`) offsets so CJK and emoji never split UTF-8 bytes.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextEdit {
    pub cursor: usize,
    pub anchor: Option<usize>,
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn is_word_sep(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\\' | '/' | '.' | '-' | '_')
}

impl TextEdit {
    pub const fn new() -> Self {
        Self {
            cursor: 0,
            anchor: None,
        }
    }

    /// Clamps `cursor` and `anchor` to `0..=len`.
    pub fn clamp(&mut self, len: usize) {
        self.cursor = self.cursor.min(len);
        if let Some(a) = self.anchor {
            let clamped = a.min(len);
            self.anchor = if clamped == self.cursor {
                None
            } else {
                Some(clamped)
            };
        }
    }

    /// Returns `(start_char, end_char)` when a non-empty selection is active.
    pub fn selection_range(&self, len: usize) -> Option<(usize, usize)> {
        let a = self.anchor?.min(len);
        let c = self.cursor.min(len);
        if a == c {
            None
        } else {
            Some((a.min(c), a.max(c)))
        }
    }

    pub fn selected_text<'a>(&self, s: &'a str) -> Option<&'a str> {
        let (start, end) = self.selection_range(char_len(s))?;
        let sb = char_to_byte(s, start);
        let eb = char_to_byte(s, end);
        Some(&s[sb..eb])
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    pub fn select_all(&mut self, len: usize) {
        if len == 0 {
            self.cursor = 0;
            self.anchor = None;
        } else {
            self.anchor = Some(0);
            self.cursor = len;
        }
    }

    fn begin_or_clear_anchor(&mut self, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
    }

    pub fn move_left(&mut self, s: &str, extend: bool) {
        let len = char_len(s);
        self.clamp(len);
        if !extend {
            if let Some((start, _)) = self.selection_range(len) {
                self.cursor = start;
                self.anchor = None;
                return;
            }
        }
        self.begin_or_clear_anchor(extend);
        self.cursor = self.cursor.saturating_sub(1);
        self.clamp(len);
    }

    pub fn move_right(&mut self, s: &str, extend: bool) {
        let len = char_len(s);
        self.clamp(len);
        if !extend {
            if let Some((_, end)) = self.selection_range(len) {
                self.cursor = end;
                self.anchor = None;
                return;
            }
        }
        self.begin_or_clear_anchor(extend);
        self.cursor = (self.cursor + 1).min(len);
        self.clamp(len);
    }

    /// Moves the caret left by one word (skipping separators first, then word chars).
    pub fn move_word_left(&mut self, s: &str, extend: bool) {
        let chars: Vec<char> = s.chars().collect();
        self.clamp(chars.len());
        self.begin_or_clear_anchor(extend);
        let mut i = self.cursor;
        while i > 0 && is_word_sep(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && !is_word_sep(chars[i - 1]) {
            i -= 1;
        }
        self.cursor = i;
        self.clamp(chars.len());
    }

    /// Moves the caret right by one word (skipping word chars first, then separators).
    pub fn move_word_right(&mut self, s: &str, extend: bool) {
        let chars: Vec<char> = s.chars().collect();
        let len = chars.len();
        self.clamp(len);
        self.begin_or_clear_anchor(extend);
        let mut i = self.cursor;
        while i < len && !is_word_sep(chars[i]) {
            i += 1;
        }
        while i < len && is_word_sep(chars[i]) {
            i += 1;
        }
        self.cursor = i;
        self.clamp(len);
    }

    pub fn move_home(&mut self, extend: bool) {
        self.begin_or_clear_anchor(extend);
        self.cursor = 0;
        if self.anchor == Some(0) {
            self.anchor = None;
        }
    }

    pub fn move_end(&mut self, s: &str, extend: bool) {
        let len = char_len(s);
        self.clamp(len);
        self.begin_or_clear_anchor(extend);
        self.cursor = len;
        self.clamp(len);
    }

    pub fn delete_selection(&mut self, s: &mut String) -> bool {
        let len = char_len(s);
        let Some((start, end)) = self.selection_range(len) else {
            return false;
        };
        let sb = char_to_byte(s, start);
        let eb = char_to_byte(s, end);
        s.drain(sb..eb);
        self.cursor = start;
        self.anchor = None;
        true
    }

    pub fn insert_str(&mut self, s: &mut String, text: &str, max_chars: usize) {
        self.clamp(char_len(s));
        self.delete_selection(s);
        let cur_len = char_len(s);
        if cur_len >= max_chars {
            return;
        }
        let allowed = max_chars - cur_len;
        let clean: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(allowed)
            .collect();
        if clean.is_empty() {
            return;
        }
        let byte_pos = char_to_byte(s, self.cursor);
        s.insert_str(byte_pos, &clean);
        self.cursor += clean.chars().count();
        self.anchor = None;
    }

    pub fn backspace(&mut self, s: &mut String) -> bool {
        self.clamp(char_len(s));
        if self.delete_selection(s) {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let prev = self.cursor - 1;
        let sb = char_to_byte(s, prev);
        let eb = char_to_byte(s, self.cursor);
        s.drain(sb..eb);
        self.cursor = prev;
        true
    }

    pub fn delete_forward(&mut self, s: &mut String) -> bool {
        let len = char_len(s);
        self.clamp(len);
        if self.delete_selection(s) {
            return true;
        }
        if self.cursor >= len {
            return false;
        }
        let sb = char_to_byte(s, self.cursor);
        let eb = char_to_byte(s, self.cursor + 1);
        s.drain(sb..eb);
        true
    }

    pub fn delete_prev_word(&mut self, s: &mut String) -> bool {
        self.clamp(char_len(s));
        if self.delete_selection(s) {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let chars: Vec<char> = s.chars().collect();
        let mut i = self.cursor;
        while i > 0 && is_word_sep(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && !is_word_sep(chars[i - 1]) {
            i -= 1;
        }
        let sb = char_to_byte(s, i);
        let eb = char_to_byte(s, self.cursor);
        s.drain(sb..eb);
        self.cursor = i;
        true
    }

    /// Returns the char prefix slice up to `self.cursor` (for measuring caret X offset).
    pub fn prefix_to_cursor<'a>(&self, s: &'a str) -> &'a str {
        let c = self.cursor.min(char_len(s));
        &s[..char_to_byte(s, c)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_and_replacement_work_with_cjk() {
        let mut s = String::from("你好世界");
        let mut e = TextEdit::new();
        e.move_end(&s, false);
        assert_eq!(e.cursor, 4);

        e.move_left(&s, true);
        e.move_left(&s, true);
        assert_eq!(e.selection_range(4), Some((2, 4)));
        assert_eq!(e.selected_text(&s), Some("世界"));

        e.insert_str(&mut s, "Rust", 20);
        assert_eq!(s, "你好Rust");
        assert_eq!(e.cursor, 6);
        assert_eq!(e.selection_range(6), None);
    }

    #[test]
    fn select_all_copy_and_delete_word() {
        let mut s = String::from(r"C:\foo\bar baz");
        let mut e = TextEdit::new();
        e.select_all(s.chars().count());
        assert_eq!(e.selected_text(&s), Some(r"C:\foo\bar baz"));

        e.move_end(&s, false);
        assert!(e.delete_prev_word(&mut s));
        assert_eq!(s, r"C:\foo\bar ");
        assert!(e.delete_prev_word(&mut s));
        assert_eq!(s, r"C:\foo\");
    }

    #[test]
    fn backspace_and_delete_forward_middle() {
        let mut s = String::from("abcdef");
        let mut e = TextEdit::new();
        e.cursor = 3;
        assert!(e.backspace(&mut s));
        assert_eq!(s, "abdef");
        assert_eq!(e.cursor, 2);
        assert!(e.delete_forward(&mut s));
        assert_eq!(s, "abef");
        assert_eq!(e.cursor, 2);
    }

    #[test]
    fn ctrl_shift_word_selection_left_and_right() {
        let s = "hello world rust_launcher";
        let mut e = TextEdit::new();
        e.move_word_right(s, true);
        assert_eq!(e.selected_text(s), Some("hello "));
        e.move_word_right(s, true);
        assert_eq!(e.selected_text(s), Some("hello world "));

        let mut e2 = TextEdit::new();
        e2.move_end(s, false);
        e2.move_word_left(s, true);
        assert_eq!(e2.selected_text(s), Some("launcher"));
        e2.move_word_left(s, true);
        assert_eq!(e2.selected_text(s), Some("rust_launcher"));
    }
}
