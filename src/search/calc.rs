//! Pure-Rust recursive-descent inline arithmetic evaluator (`calc:<result>`) with bounded
//! nesting depth (`MAX_PARSE_DEPTH = 64`).

use crate::model::{ResultSource, SearchResult, ShortcutKind};

/// Maximum nesting depth for parenthesized expressions and unary chains.
const MAX_PARSE_DEPTH: usize = 64;

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    op_count: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
            op_count: 0,
            depth: 0,
        }
    }

    fn with_depth<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= MAX_PARSE_DEPTH {
            return None;
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        while let Some(op) = self.peek() {
            match op {
                b'+' | b'-' => {
                    self.pos += 1;
                    let rhs = self.parse_term()?;
                    self.op_count += 1;
                    lhs = if op == b'+' { lhs + rhs } else { lhs - rhs };
                    if !lhs.is_finite() {
                        return None;
                    }
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_unary()?;
        while let Some(op) = self.peek() {
            match op {
                b'*' | b'/' | b'%' => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    self.op_count += 1;
                    lhs = match op {
                        b'*' => lhs * rhs,
                        b'/' => {
                            if rhs == 0.0 {
                                return None;
                            }
                            lhs / rhs
                        }
                        b'%' => {
                            if rhs == 0.0 {
                                return None;
                            }
                            lhs % rhs
                        }
                        _ => unreachable!(),
                    };
                    if !lhs.is_finite() {
                        return None;
                    }
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'+' => {
                self.pos += 1;
                self.with_depth(Self::parse_unary)
            }
            b'-' => {
                self.pos += 1;
                let v = self.with_depth(Self::parse_unary)?;
                Some(-v)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'(' => {
                self.pos += 1;
                let val = self.with_depth(Self::parse_expr)?;
                if self.peek() != Some(b')') {
                    return None;
                }
                self.pos += 1;
                Some(val)
            }
            b'0'..=b'9' | b'.' => self.parse_number(),
            _ => None,
        }
    }

    fn parse_number(&mut self) -> Option<f64> {
        let start = self.pos;
        let mut seen_dot = false;
        let mut seen_digit = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_digit() {
                seen_digit = true;
                self.pos += 1;
            } else if b == b'.' && !seen_dot {
                seen_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if !seen_digit {
            return None;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        let val = s.parse::<f64>().ok()?;
        val.is_finite().then_some(val)
    }
}

/// Evaluates a pure arithmetic expression.
/// Returns `None` for non-expressions, bare single numbers, division by zero, overflow, or syntax errors.
pub fn eval_expr(query: &str) -> Option<f64> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parser = Parser::new(trimmed);
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() || parser.op_count == 0 || !val.is_finite() {
        return None;
    }
    Some(if val == 0.0 { 0.0 } else { val })
}

/// Formats a finite `f64` result cleanly without unnecessary trailing zeros.
pub fn format_number(val: f64) -> String {
    let clean = if val == 0.0 { 0.0 } else { val };
    if clean.abs() < 1e15 && (clean - clean.round()).abs() < 1e-10 {
        return format!("{}", clean.round() as i64);
    }
    let raw = format!("{clean:.10}");
    let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Returns a pinned calculator `SearchResult` if `query` is a valid arithmetic expression.
pub fn try_calc_result(query: &str) -> Option<SearchResult> {
    let val = eval_expr(query)?;
    let formatted = format_number(val);
    Some(SearchResult {
        id: None,
        name: format!("= {formatted}"),
        target: format!("calc:{formatted}"),
        kind: ShortcutKind::File,
        source: ResultSource::Shortcut,
        score: 9_500,
        use_count: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_precedence_parens_unary_and_decimals() {
        assert_eq!(eval_expr("1 + 2 * 3"), Some(7.0));
        assert_eq!(eval_expr("(1 + 2) * (3 + 4)"), Some(21.0));
        assert_eq!(eval_expr("-5 + 8"), Some(3.0));
        assert_eq!(eval_expr("10 % 3"), Some(1.0));
        assert_eq!(eval_expr("3.5 * 2"), Some(7.0));
        assert_eq!(format_number(eval_expr("0.1 + 0.2").unwrap()), "0.3");
        assert_eq!(format_number(eval_expr("1 / 4").unwrap()), "0.25");
        assert_eq!(format_number(eval_expr("((10 - 4) / 2) + 1").unwrap()), "4");
    }

    #[test]
    fn rejects_single_numbers_div_zero_and_non_expressions() {
        assert_eq!(eval_expr(""), None);
        assert_eq!(eval_expr("   "), None);
        assert_eq!(eval_expr("123"), None);
        assert_eq!(eval_expr("-42"), None);
        assert_eq!(eval_expr("(3.14)"), None);
        assert_eq!(eval_expr("1 / 0"), None);
        assert_eq!(eval_expr("5 % 0"), None);
        assert_eq!(eval_expr("1 + "), None);
        assert_eq!(eval_expr("notepad"), None);
        assert_eq!(eval_expr("1 + foo"), None);
        assert_eq!(eval_expr("(1 + 2"), None);
    }

    #[test]
    fn try_calc_result_formats_expected_search_result() {
        let res = try_calc_result("2 + 3 * 4").expect("should compute");
        assert_eq!(res.name, "= 14");
        assert_eq!(res.target, "calc:14");
        assert_eq!(res.source, ResultSource::Shortcut);
        assert_eq!(res.score, 9_500);
        assert_eq!(res.id, None);
        assert!(try_calc_result("42").is_none());
    }

    #[test]
    fn rejects_deeply_nested_parens_and_unary_chains() {
        let deep_parens = format!("{}1+2{}", "(".repeat(200), ")".repeat(200));
        assert_eq!(eval_expr(&deep_parens), None);

        let deep_unary = format!("{}1+1", "-".repeat(200));
        assert_eq!(eval_expr(&deep_unary), None);

        let ok_nested = format!("{}1+2{}", "(".repeat(10), ")".repeat(10));
        assert_eq!(eval_expr(&ok_nested), Some(3.0));
    }
}
