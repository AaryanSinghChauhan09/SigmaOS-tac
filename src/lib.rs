// SPDX-License-Identifier: GPL-3.0-or-later
//! tac — write each file to standard output, last line first.
//!
//! Faithful port of GNU `tac(1)`: records are separated by newline (or a
//! custom `-s` string / `-r` regex), the separator attaches to the end of
//! the preceding record by default (`-b` attaches it to the start of the
//! following record), and records are emitted in reverse order. A final
//! record without a trailing separator is emitted first, verbatim.
//!
//! Regex separators use GNU `re_search` backward-scan semantics: at each
//! step the match with the greatest start position (ending within the
//! current bound) is chosen, which differs from forward leftmost
//! iteration when matches can overlap.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use regex::bytes::Regex;

/// Compiled regex separator: the translated pattern plus an anchored
/// `^(?:pat)` variant used for fast per-position probes. The anchored
/// variant is `None` when the pattern contains position-sensitive
/// operators (`^`, `\b`, `\B`, `\<`, `\>`, `` \` ``) whose meaning would
/// change at a slice boundary.
pub struct RegexSep {
    /// Full-haystack regex (`re.find_at` path).
    pub re: Regex,
    /// Anchored-at-slice-start regex, when safe to use.
    pub anchored: Option<Regex>,
}

/// Record separator selection.
pub enum Separator {
    /// Newline (default).
    Newline,
    /// Literal byte-string separator (`-s`).
    Literal(Vec<u8>),
    /// Regular-expression separator (`-r -s PATTERN`).
    Regex(RegexSep),
}

/// Filter options.
pub struct Opts {
    /// `-b`/`--before`: separator attaches to the following record.
    pub before: bool,
    /// Separator to split records on.
    pub sep: Separator,
}

/// Find the rightmost literal-separator occurrence ending within
/// `bound`: returns `(start, end)` of the match, scanning start positions
/// from `bound - sep.len()` downward (GNU backward sentinel scan).
fn find_literal(data: &[u8], sep: &[u8], bound: usize) -> Option<(usize, usize)> {
    let l = sep.len();
    if l == 0 || bound < l {
        return None;
    }
    let mut s = bound - l;
    loop {
        if &data[s..s + l] == sep {
            return Some((s, s + l));
        }
        if s == 0 {
            return None;
        }
        s -= 1;
    }
}

/// Find the separator match with the greatest start position whose end is
/// `<= bound` and start `<= bound - 1` (GNU backward `re_search` for
/// regexes; backward sentinel scan for literal separators).
fn find_backward(sep: &Separator, data: &[u8], bound: usize) -> Option<(usize, usize)> {
    match sep {
        Separator::Newline => find_literal(data, b"\n", bound),
        Separator::Literal(s) => find_literal(data, s, bound),
        Separator::Regex(r) => {
            if let Some(ar) = &r.anchored {
                for s in (0..bound).rev() {
                    if let Some(e) = match_at(ar, data, s, bound) {
                        return Some((s, e));
                    }
                }
                None
            } else {
                let hay = &data[..bound];
                for s in (0..bound).rev() {
                    if let Some(m) = r.re.find_at(hay, s) {
                        if m.start() == s {
                            return Some((s, m.end()));
                        }
                    }
                }
                None
            }
        }
    }
}

/// Reverse the record order of `data` per GNU tac semantics.
///
/// Unified backward scan for all separator kinds: repeatedly find the
/// rightmost separator match within `bound` (initially EOF), emit the
/// record that follows it, and continue with `bound = match.start`.
pub fn run(data: &[u8], opts: &Opts) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut past_end = data.len();
    let mut bound = data.len();
    let mut first = true;
    loop {
        match find_backward(&opts.sep, data, bound) {
            None => {
                out.extend_from_slice(&data[..past_end]);
                break;
            }
            Some((ms, me)) => {
                if opts.before {
                    out.extend_from_slice(&data[ms..past_end]);
                    past_end = ms;
                } else {
                    if !first || me != past_end {
                        out.extend_from_slice(&data[me..past_end]);
                    }
                    past_end = me;
                    first = false;
                }
                bound = ms;
            }
        }
    }
    out
}

/// Error returned when a GNU regex pattern is invalid.
#[derive(Debug)]
pub struct TranslateError;

/// Translate a GNU tac regex (glibc `re_compile_pattern` default syntax)
/// into a Rust `regex` pattern.
///
/// GNU default syntax quirks replicated here:
/// - `\|` alternation, `\(` `\)` groups; bare `|` `(` `)` are literal.
/// - `+` `?` `*` are quantifiers; `\+` `\?` `\*` are literal.
/// - `{` `}` literal; `\{` `\}` literal braces.
/// - `^` `$` are anchors only at pattern/group/alternation boundaries,
///   literal elsewhere.
/// - GNU operators `\w \W \s \S \b \B` work; `\<` `\>` `` \` `` `\'`
///   map to the nearest Rust equivalents (`\b`, `\A`, `\z`).
/// - POSIX classes `[:name:]` inside brackets are *not* special.
///
/// Returns `Ok((pattern, pos_sensitive))` where `pos_sensitive` is true
/// when the pattern contains operators whose meaning depends on absolute
/// position (`^` anchor, `\b`, `\B`, `\<`, `\>`, `` \` ``) — such patterns
/// cannot use the slice-anchored fast path. `Err` means invalid regex.
pub fn translate_gnu_regex(pat: &str) -> Result<(String, bool), TranslateError> {
    let b = pat.as_bytes();
    let mut out = String::with_capacity(pat.len() + 8);
    let mut pos_sensitive = false;
    let mut i = 0;
    // Whether the next token sits at a position where `^`/`$` are anchors:
    // start of pattern, or just after `\(` or `\|`.
    let mut at_boundary = true;
    // Stack for group depth; `$` is anchor only at end of pattern or
    // just before `\)` or `\|`.
    while i < b.len() {
        let c = b[i];
        match c {
            b'\\' => {
                if i + 1 >= b.len() {
                    return Err(TranslateError);
                }
                let n = b[i + 1];
                i += 2;
                match n {
                    b'|' => {
                        out.push('|');
                        at_boundary = true;
                    }
                    b'(' => {
                        out.push('(');
                        at_boundary = true;
                    }
                    b')' => {
                        out.push(')');
                        at_boundary = false;
                    }
                    b'+' => out.push_str("\\+"),
                    b'?' => out.push_str("\\?"),
                    b'*' => out.push_str("\\*"),
                    b'{' => out.push_str("\\{"),
                    b'}' => out.push_str("\\}"),
                    b'w' => out.push_str("[0-9A-Za-z_]"),
                    b'W' => out.push_str("[^0-9A-Za-z_]"),
                    b's' => out.push_str("[ \\t\\n\\x0b\\x0c\\r]"),
                    b'S' => out.push_str("[^ \\t\\n\\x0b\\x0c\\r]"),
                    b'b' | b'B' => {
                        pos_sensitive = true;
                        out.push('\\');
                        out.push(n as char);
                    }
                    b'<' | b'>' => {
                        pos_sensitive = true;
                        out.push_str("\\b");
                    }
                    b'`' => {
                        pos_sensitive = true;
                        out.push_str("\\A");
                    }
                    b'\'' => out.push_str("\\z"),
                    b'1'..=b'9' => return Err(TranslateError), // backrefs unsupported
                    _ => {
                        // Escaped ordinary char: literal (covers \., \n? no —
                        // GNU regex \n is 'n'; keep the char itself escaped
                        // for Rust when needed).
                        if n.is_ascii_alphanumeric() {
                            // \n \t etc are NOT C escapes in GNU regex;
                            // they mean the literal letter. But \., \[, etc
                            // are literal punctuation.
                            if n == b'.'
                                || n == b'['
                                || n == b']'
                                || n == b'^'
                                || n == b'$'
                                || n == b'-'
                                || n == b'/'
                            {
                                out.push('\\');
                                out.push(n as char);
                            } else {
                                out.push(n as char);
                            }
                        } else {
                            out.push('\\');
                            out.push(n as char);
                        }
                    }
                }
                if !matches!(n, b'|' | b'(') {
                    at_boundary = false;
                }
            }
            b'[' => {
                // Bracket expression: copy through, escaping for Rust and
                // disabling POSIX-class interpretation (GNU treats the
                // inner `[` `:` as ordinary class chars and the first `]`
                // closes the class).
                out.push('[');
                i += 1;
                if i < b.len() && b[i] == b'^' {
                    out.push('^');
                    i += 1;
                }
                // A `]` immediately after `[` or `[^` is a literal member.
                let mut first = true;
                let mut closed = false;
                while i < b.len() {
                    let d = b[i];
                    if d == b']' && !first {
                        closed = true;
                        i += 1;
                        break;
                    }
                    first = false;
                    if d == b'\\' && i + 1 < b.len() {
                        // GNU regex: backslash inside brackets escapes the
                        // next char (mostly literal).
                        let e = b[i + 1];
                        match e {
                            b']' | b'[' | b'\\' | b'^' | b'-' => {
                                out.push('\\');
                                out.push(e as char);
                            }
                            _ => out.push(e as char),
                        }
                        i += 2;
                        continue;
                    }
                    match d {
                        b'[' => out.push_str("\\["),
                        b']' => out.push_str("\\]"), // first-position literal ]
                        b'\\' => out.push_str("\\\\"),
                        _ => out.push(d as char),
                    }
                    i += 1;
                }
                if !closed {
                    return Err(TranslateError);
                }
                out.push(']');
                at_boundary = false;
            }
            b'^' => {
                if at_boundary {
                    pos_sensitive = true;
                    out.push('^');
                } else {
                    out.push_str("\\^");
                }
                at_boundary = false;
                i += 1;
            }
            b'$' => {
                // Anchor only if rest of pattern is `\)`/`\|`/end.
                let rest = &b[i + 1..];
                let anchor =
                    rest.is_empty() || rest.starts_with(b"\\)") || rest.starts_with(b"\\|");
                if anchor {
                    out.push('$');
                } else {
                    out.push_str("\\$");
                }
                at_boundary = false;
                i += 1;
            }
            b'|' | b'(' | b')' | b'{' | b'}' => {
                // Bare metachars are literal in GNU default syntax.
                out.push('\\');
                out.push(c as char);
                at_boundary = false;
                i += 1;
            }
            _ => {
                out.push(c as char);
                at_boundary = false;
                i += 1;
            }
        }
    }
    Ok((out, pos_sensitive))
}

/// Does a regex match start exactly at `pos`, ending within `end`?
/// Uses the anchored wrapper `^(?:pat)` on the slice so quantifiers can
/// backtrack to fit inside the bound.
fn match_at(anchored: &Regex, data: &[u8], pos: usize, end: usize) -> Option<usize> {
    if pos >= end {
        return None;
    }
    anchored
        .find(&data[pos..end])
        .filter(|m| m.start() == 0)
        .map(|m| pos + m.end())
}
