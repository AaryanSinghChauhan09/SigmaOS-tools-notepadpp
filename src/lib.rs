// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! Notepad++-style editor buffer: lexed tokens (Scintilla-style
//! styling), search/replace, line operations, and position math.

/// Byte/char offset span of a styled token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LexerToken {
    pub start: usize,
    pub length: usize,
    pub token_type: TokenType,
}

/// Token classes mirroring Scintilla's default styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TokenType {
    /// Plain text / identifiers.
    Default,
    /// Language keywords.
    Keyword,
    /// Numeric literals.
    Number,
    /// String literals.
    String,
    /// Line and block comments.
    Comment,
    /// Preprocessor directives.
    Preprocessor,
    /// Operators and punctuation.
    Operator,
}

impl TokenType {
    /// CSS-ish style class name for rendering.
    pub fn style_class(self) -> &'static str {
        match self {
            TokenType::Default => "tok-default",
            TokenType::Keyword => "tok-keyword",
            TokenType::Number => "tok-number",
            TokenType::String => "tok-string",
            TokenType::Comment => "tok-comment",
            TokenType::Preprocessor => "tok-preprocessor",
            TokenType::Operator => "tok-operator",
        }
    }
}

/// Result of [`NotepadppBuffer::lex`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LexError {
    /// Unterminated string/comment at EOF.
    Unterminated { line: usize },
}

impl std::fmt::Display for LexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LexError::Unterminated { line } => {
                write!(f, "unterminated literal starting at line {line}")
            }
        }
    }
}
impl std::error::Error for LexError {}

/// Line/column position (1-based line, 0-based column in chars).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub col: usize,
}

/// An editor buffer with token styling.
pub struct NotepadppBuffer {
    pub text: String,
    pub tokens: Vec<LexerToken>,
    /// Language keyword set for `lex` (empty = no keyword styling).
    keywords: Vec<String>,
}

impl NotepadppBuffer {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tokens: Vec::new(),
            keywords: Vec::new(),
        }
    }

    /// Set the keyword list used by `lex`.
    pub fn with_keywords(mut self, words: &[&str]) -> Self {
        self.keywords = words.iter().map(|s| s.to_string()).collect();
        self
    }

    /// Line count (always >= 1, like editors).
    pub fn line_count(&self) -> usize {
        self.text.lines().count().max(1)
    }

    /// Text of line `n` (1-based); empty string if out of range.
    pub fn line(&self, n: usize) -> &str {
        self.text.lines().nth(n.saturating_sub(1)).unwrap_or("")
    }

    /// Convert byte offset → (line, col).
    pub fn position_of(&self, offset: usize) -> Position {
        let offset = offset.min(self.text.len());
        let prefix = &self.text[..offset];
        let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
        let col = prefix
            .rsplit('\n')
            .next()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        Position { line, col }
    }

    /// Convert (line, col) → byte offset; clamps to document end.
    pub fn offset_of(&self, pos: Position) -> usize {
        let mut offset = 0usize;
        for (i, l) in self.text.split_inclusive('\n').enumerate() {
            if i + 1 == pos.line {
                let line_len = l.trim_end_matches('\n').chars().count();
                let skip = pos.col.min(line_len);
                let byte_col = l
                    .char_indices()
                    .nth(skip)
                    .map(|(b, _)| b)
                    .unwrap_or(l.len());
                return offset + byte_col;
            }
            offset += l.len();
        }
        self.text.len()
    }

    /// Lex the buffer into styled tokens (C-like syntax:
    /// `//` and `/* */` comments, `"..."`/`'...'` strings,
    /// `#`-directives, numbers, keywords, identifiers, operators).
    pub fn lex(&mut self) -> Result<(), LexError> {
        self.tokens.clear();
        let b = self.text.as_bytes();
        let mut i = 0usize;
        let mut line = 1usize;
        let mut line_start = 0usize;

        macro_rules! push {
            ($start:expr, $len:expr, $ty:expr) => {
                self.tokens.push(LexerToken {
                    start: $start,
                    length: $len,
                    token_type: $ty,
                })
            };
        }

        while i < b.len() {
            let c = b[i] as char;
            match c {
                '\n' => {
                    line += 1;
                    line_start = i + 1;
                    i += 1;
                }
                c if c.is_whitespace() => i += 1,
                '/' if i + 1 < b.len() && b[i + 1] == b'/' => {
                    let start = i;
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                    push!(start, i - start, TokenType::Comment);
                }
                '/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                    let start = i;
                    let l0 = line;
                    i += 2;
                    let mut closed = false;
                    while i + 1 < b.len() {
                        if b[i] == b'*' && b[i + 1] == b'/' {
                            i += 2;
                            closed = true;
                            break;
                        }
                        if b[i] == b'\n' {
                            line += 1;
                        }
                        i += 1;
                    }
                    if !closed {
                        return Err(LexError::Unterminated { line: l0 });
                    }
                    push!(start, i - start, TokenType::Comment);
                }
                '"' | '\'' => {
                    let start = i;
                    let l0 = line;
                    let quote = b[i];
                    i += 1;
                    let mut closed = false;
                    while i < b.len() {
                        match b[i] {
                            b'\\' => i += 2,
                            b if b == quote => {
                                i += 1;
                                closed = true;
                                break;
                            }
                            b'\n' => break, // unterminated at EOL
                            _ => i += 1,
                        }
                    }
                    if !closed {
                        return Err(LexError::Unterminated { line: l0 });
                    }
                    push!(start, i - start, TokenType::String);
                }
                '#' if i == line_start => {
                    let start = i;
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                    push!(start, i - start, TokenType::Preprocessor);
                }
                c if c.is_ascii_digit()
                    || (c == '.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) =>
                {
                    let start = i;
                    while i < b.len()
                        && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'.' | b'_'))
                    {
                        i += 1;
                    }
                    push!(start, i - start, TokenType::Number);
                }
                c if c.is_ascii_alphabetic() || c == '_' => {
                    let start = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                    let word = &self.text[start..i];
                    let ty = if self.keywords.iter().any(|k| k == word) {
                        TokenType::Keyword
                    } else {
                        TokenType::Default
                    };
                    push!(start, i - start, ty);
                }
                _ => {
                    let start = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() {
                        let ch = b[i] as char;
                        if ch.is_ascii_alphanumeric() || ch == '_' {
                            break;
                        }
                        // stop at comment/string starters
                        if (ch == '/' && i + 1 < b.len() && matches!(b[i + 1], b'/' | b'*'))
                            || matches!(ch, '"' | '\'')
                        {
                            break;
                        }
                        i += 1;
                    }
                    if i == start {
                        i += 1; // lone char (e.g. non-ASCII)
                    }
                    push!(start, i - start, TokenType::Operator);
                }
            }
        }
        Ok(())
    }

    /// Tokens covering a byte range (for style-at-point queries).
    pub fn tokens_in(&self, start: usize, end: usize) -> Vec<&LexerToken> {
        self.tokens
            .iter()
            .filter(|t| t.start < end && t.start + t.length > start)
            .collect()
    }

    /// Find all case-sensitive occurrences of `needle`.
    /// Returns byte offsets.
    pub fn find_all(&self, needle: &str) -> Vec<usize> {
        if needle.is_empty() {
            return Vec::new();
        }
        self.text.match_indices(needle).map(|(i, _)| i).collect()
    }

    /// Replace the `n`-th occurrence (0-based) of `needle` with `rep`.
    /// Returns the byte offset of the replacement.
    pub fn replace_nth(&mut self, needle: &str, rep: &str, n: usize) -> Option<usize> {
        let hits = self.find_all(needle);
        let &off = hits.get(n)?;
        self.text.replace_range(off..off + needle.len(), rep);
        self.tokens.clear();
        Some(off)
    }

    /// Replace all occurrences; returns count replaced.
    pub fn replace_all(&mut self, needle: &str, rep: &str) -> usize {
        if needle.is_empty() {
            return 0;
        }
        let n = self.find_all(needle).len();
        self.text = self.text.replace(needle, rep);
        self.tokens.clear();
        n
    }

    /// Insert text at byte offset (clamped).
    pub fn insert_at(&mut self, offset: usize, text: &str) {
        let off = offset.min(self.text.len());
        self.text.insert_str(off, text);
        self.tokens.clear();
    }

    /// Delete `len` bytes at offset (clamped, char-boundary safe).
    pub fn delete_range(&mut self, offset: usize, len: usize) {
        let mut start = offset.min(self.text.len());
        let mut end = (offset + len).min(self.text.len());
        while start > 0 && !self.text.is_char_boundary(start) {
            start -= 1;
        }
        while end < self.text.len() && !self.text.is_char_boundary(end) {
            end += 1;
        }
        self.text.replace_range(start..end, "");
        self.tokens.clear();
    }

    /// Render tokens as HTML spans (Notepad++ "export as HTML" style).
    pub fn to_html(&self) -> String {
        let mut out = String::from("<pre>\n");
        for t in &self.tokens {
            let text = &self.text[t.start..t.start + t.length];
            let escaped = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            out.push_str(&format!(
                "<span class=\"{}\">{}</span>",
                t.token_type.style_class(),
                escaped
            ));
        }
        out.push_str("\n</pre>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kw_buffer(src: &str) -> NotepadppBuffer {
        NotepadppBuffer::new(src).with_keywords(&["if", "else", "return", "fn"])
    }

    #[test]
    fn lex_keywords_strings_comments() {
        let mut b = kw_buffer(
            "fn main() {\n  // hi\n  let s = \"x\\\"y\";\n  if s.len() > 0 { return; }\n}\n",
        );
        b.lex().unwrap();
        let types: Vec<TokenType> = b.tokens.iter().map(|t| t.token_type).collect();
        assert!(types.contains(&TokenType::Keyword)); // fn, if, return
        assert!(types.contains(&TokenType::String)); // "x\"y"
        assert!(types.contains(&TokenType::Comment)); // // hi
        assert!(types.contains(&TokenType::Number)); // 0
    }

    #[test]
    fn lex_block_comment_and_directive() {
        let mut b = NotepadppBuffer::new("/* multi\nline */\n#include <x>\nint 42;");
        b.lex().unwrap();
        let comments = b
            .tokens
            .iter()
            .filter(|t| t.token_type == TokenType::Comment)
            .count();
        assert_eq!(comments, 1);
        assert!(b
            .tokens
            .iter()
            .any(|t| t.token_type == TokenType::Preprocessor));
    }

    #[test]
    fn lex_unterminated_errors() {
        let mut b = NotepadppBuffer::new("let s = \"oops");
        assert!(matches!(b.lex(), Err(LexError::Unterminated { line: 1 })));
        let mut b2 = NotepadppBuffer::new("/* never ends");
        assert!(b2.lex().is_err());
    }

    #[test]
    fn position_roundtrip() {
        let b = NotepadppBuffer::new("ab\ncd\nef");
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.line(2), "cd");
        assert_eq!(b.position_of(4), Position { line: 2, col: 1 });
        assert_eq!(b.offset_of(Position { line: 2, col: 1 }), 4);
        // clamp at end
        assert_eq!(b.offset_of(Position { line: 99, col: 0 }), 8);
    }

    #[test]
    fn search_replace() {
        let mut b = NotepadppBuffer::new("foo bar foo baz foo");
        assert_eq!(b.find_all("foo"), vec![0, 8, 16]);
        let off = b.replace_nth("foo", "qux", 1).unwrap();
        assert_eq!(off, 8);
        assert_eq!(b.text, "foo bar qux baz foo");
        assert_eq!(b.replace_all("foo", "X"), 2);
        assert_eq!(b.text, "X bar qux baz X");
        assert_eq!(b.replace_all("", "y"), 0);
    }

    #[test]
    fn insert_delete() {
        let mut b = NotepadppBuffer::new("hello world");
        b.insert_at(5, " beautiful");
        assert_eq!(b.text, "hello beautiful world");
        b.delete_range(5, 10); // removes " beautiful" (space + 9 letters)
        assert_eq!(b.text, "hello world");
        // clamp + utf8 boundary safety
        let mut u = NotepadppBuffer::new("héllo");
        u.delete_range(1, 1); // inside 'é' → boundary-adjusted
        assert!(u.text.starts_with('h'));
    }

    #[test]
    fn html_export_escapes() {
        let mut b = kw_buffer("if a < b { // c\n}");
        b.lex().unwrap();
        let html = b.to_html();
        assert!(html.contains("tok-keyword"));
        assert!(html.contains("&lt;"));
        assert!(html.contains("<pre>"));
    }
}
