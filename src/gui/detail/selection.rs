//! Logical lines and Unicode scalar columns. Only offsets obtained from a
//! char boundary or a newline are ever used to slice the original string.

use super::DetailView;
use std::ops::Range;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::gui) struct Pos {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Selection {
    Chars(Pos),
    Lines(Pos),
    All,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Scope {
    Selection,
    Line,
    All,
}

impl DetailView {
    pub(super) fn index(&mut self, body: &str) {
        // A terminal newline ends the last line, as in Vim.
        self.starts.push(0);
        self.starts.extend(memchr::memchr_iter(b'\n', body.as_bytes()).map(|i| i + 1).filter(|&i| i < body.len()));
        self.total = self.starts.len();
    }

    fn line<'a>(&self, body: &'a str, line: usize) -> &'a str {
        let end = self.starts.get(line + 1).copied().unwrap_or(body.len());
        let s = &body[self.starts[line]..end];
        s.strip_suffix("\r\n").or_else(|| s.strip_suffix('\n')).unwrap_or(s)
    }

    pub(super) fn byte(&self, body: &str, pos: Pos) -> usize {
        let start = self.starts[pos.line];
        start + char_byte(&body[start..], pos.col)
    }

    /// A mouse selection may end on the newline itself.
    pub(super) fn position(&self, body: &str, byte: usize) -> Pos {
        let line = self.starts.partition_point(|&start| start <= byte) - 1;
        Pos { line, col: body[self.starts[line]..byte].chars().count() }
    }

    pub(super) fn goto(&mut self, body: &str, line: usize, col: usize) {
        let line = line.min(self.total - 1);
        self.pos = Pos { line, col: col.min(self.line(body, line).chars().count().saturating_sub(1)) };
        self.goal = self.pos.col;
        self.follow = true;
    }

    pub(super) fn vertical(&mut self, body: &str, delta: isize) {
        let goal = self.goal;
        self.goto(body, self.pos.line.saturating_add_signed(delta), goal);
        self.goal = goal; // retain the preferred column across short lines
    }

    pub(super) fn horizontal(&mut self, body: &str, key: char, count: usize) {
        let line = self.pos.line;
        let col = match key {
            'h' => self.pos.col.saturating_sub(count),
            'l' => self.pos.col.saturating_add(count),
            '0' => 0,
            '^' => self.line(body, line).chars().position(|c| !c.is_whitespace()).unwrap_or(0),
            '$' => usize::MAX,
            'w' | 'b' | 'e' => {
                let mut at = self.byte(body, self.pos);
                for _ in 0..count {
                    let next = word(body, at, key);
                    if next == at {
                        break;
                    }
                    at = next;
                }
                let pos = self.position(body, at);
                self.goto(body, pos.line, pos.col);
                return;
            }
            _ => unreachable!(),
        };
        self.goto(body, line, col);
    }

    pub(super) fn select(&mut self, body: &str, key: char) {
        use Selection::*;
        self.selection = match (key, self.selection) {
            ('v', Some(Chars(_) | All)) | ('V', Some(Lines(_))) => None,
            ('v', Some(Lines(p))) => Some(Chars(p)),
            ('V', Some(Chars(p))) => Some(Lines(p)),
            ('V', _) => Some(Lines(self.pos)),
            ('v', _) => Some(Chars(self.pos)),
            ('a', _) => {
                self.goto(body, usize::MAX, usize::MAX);
                Some(All)
            }
            _ => unreachable!(),
        };
    }

    pub(super) fn line_span(&self) -> Option<Range<usize>> {
        let Some(Selection::Lines(anchor)) = self.selection else { return None };
        Some(anchor.line.min(self.pos.line)..anchor.line.max(self.pos.line) + 1)
    }

    /// Vim positions are inclusive. The galley and Rust slices use half-open ranges.
    pub(super) fn range(&self, body: &str, scope: Scope) -> Option<Range<usize>> {
        let lines = match scope {
            Scope::All => return Some(0..body.len()),
            Scope::Line => self.pos.line..self.pos.line + 1,
            Scope::Selection => match self.selection? {
                Selection::All => return Some(0..body.len()),
                Selection::Lines(_) => self.line_span()?,
                Selection::Chars(anchor) => {
                    let start = self.byte(body, anchor.min(self.pos));
                    let end = self.byte(body, anchor.max(self.pos));
                    return Some(start..body.ceil_char_boundary(end.saturating_add(1)));
                }
            },
        };
        let last = lines.end - 1;
        Some(self.starts[lines.start]..self.starts[last] + self.line(body, last).len())
    }

    pub(super) fn click(&mut self, body: &str, byte: usize, shift: bool) {
        let p = self.position(body, byte);
        self.selection = if shift {
            Some(Selection::Chars(match self.selection {
                Some(Selection::Chars(anchor) | Selection::Lines(anchor)) => anchor,
                Some(Selection::All) => Pos::default(),
                None => self.pos,
            }))
        } else {
            None
        };
        self.goto(body, p.line, p.col);
        self.follow = false;
    }

    /// Drag endpoints fall *between* glyphs. Convert to inclusive positions
    /// once, so continuing with Vim motions works in either direction.
    pub(super) fn drag(&mut self, body: &str, from: usize, to: usize) {
        if from == to {
            self.click(body, from, false);
            return;
        }
        let first = self.position(body, from.min(to));
        let last = self.position(body, body.floor_char_boundary(from.max(to) - 1));
        let (anchor, head) = if from < to { (first, last) } else { (last, first) };
        self.selection = Some(Selection::Chars(anchor));
        self.pos = head;
        self.goal = head.col;
        self.follow = false;
    }
}

pub(super) fn char_byte(s: &str, index: usize) -> usize {
    s.char_indices().nth(index).map_or(s.len(), |(i, _)| i)
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Space,
    Letter,
    Number,
    Ideograph,
    Punctuation,
}

fn class(c: char) -> Class {
    match c {
        '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}' | '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7af}' => Class::Ideograph,
        _ if c.is_whitespace() => Class::Space,
        _ if c.is_numeric() => Class::Number,
        _ if c.is_alphabetic() || c == '_' => Class::Letter,
        _ => Class::Punctuation,
    }
}

/// Letters, digits and punctuation form separate runs. Each CJK character
/// stands on its own, since OCR often gives us no spaces between them.
fn word(body: &str, at: usize, key: char) -> usize {
    fn same(a: char, b: char) -> bool {
        class(a) != Class::Ideograph && class(a) == class(b)
    }
    if key == 'b' {
        let mut prev = body[..at].char_indices().rev().skip_while(|&(_, c)| c.is_whitespace());
        let Some((start, first)) = prev.next() else { return 0 };
        return prev.take_while(|&(_, c)| same(c, first)).last().map_or(start, |(i, _)| i);
    }
    let mut next = body[at..].char_indices();
    let Some((_, current)) = next.next() else { return at };
    if key == 'w' {
        return next
            .skip_while(|&(_, c)| same(c, current))
            .find(|&(_, c)| !c.is_whitespace())
            .map_or_else(|| body.floor_char_boundary(body.len() - 1), |(i, _)| at + i);
    }
    let Some((start, first)) = next.find(|&(_, c)| !c.is_whitespace()) else { return at };
    at + next.take_while(|&(_, c)| same(c, first)).last().map_or(start, |(i, _)| i)
}
