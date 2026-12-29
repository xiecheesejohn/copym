//! The same read-only Vim buffer serves plain text and full image OCR.

use super::*;
use selection::{Pos, Scope, Selection};

mod browse;
mod selection;
#[cfg(test)]
mod tests;
mod view;
pub(super) use browse::{Browse, PendingPage, empty_ocr};

/// Text laid out at once. Motions, find and copy use the entire buffer.
const CHUNK: usize = 128 * 1024;
const MAX_MATCHES: usize = 100_000;

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(super) enum DetailTarget {
    #[default]
    Text,
    ImageOcr,
}

#[derive(Default)]
pub(super) struct DetailView {
    pub id: u64,
    pub target: DetailTarget,
    pub focused: bool,
    pub finding: bool,
    pub find: String,
    matches: Vec<usize>,
    searched: String,
    pub current: usize,
    pub pos: Pos,
    /// Preferred column for vertical motions.
    goal: usize,
    /// Byte offsets of logical line starts in the full text.
    starts: Vec<usize>,
    pub total: usize,
    selection: Option<Selection>,
    /// Mouse-down boundary in the full text, stable while scrolling.
    drag_start: Option<usize>,
    window: usize,
    follow: bool,
    offset: Vec2,
    view_h: f32,
    row_h: f32,
    pub count: String,
    pending: Option<char>,
    ocr_polled: Option<Instant>,
}

impl DetailView {
    pub fn reset(&mut self, meta: &ItemMeta) {
        let target = if meta.kind == Kind::Image { DetailTarget::ImageOcr } else { DetailTarget::Text };
        *self = Self { id: meta.id, target, ..Default::default() };
    }

    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    pub fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    pub fn label(&self) -> &'static str {
        match self.selection {
            Some(Selection::Lines(_)) => " DETAIL VISUAL LINE ",
            Some(_) => " DETAIL VISUAL ",
            None => " DETAIL ",
        }
    }

    pub fn showcmd(&self) -> String {
        let mut cmd = self.count.clone();
        cmd.extend(self.pending);
        cmd
    }

    pub fn leave(&mut self) {
        self.focused = false;
        self.selection = None;
        self.finding = false;
        self.find.clear();
        self.pending = None;
        self.count.clear();
        self.drag_start = None;
    }

    fn prepare(&mut self, body: &str) {
        if self.total == 0 {
            self.index(body);
        }
        if self.searched != self.find {
            self.searched = self.find.clone();
            self.matches = find_all(body, &self.find);
            self.current = 0;
            self.goto_match(body);
        }
    }

    fn goto_match(&mut self, body: &str) {
        if let Some(&m) = self.matches.get(self.current) {
            let p = self.position(body, m);
            self.goto(body, p.line, p.col);
        }
    }

    fn step(&mut self, body: &str, d: isize) {
        let n = self.matches.len() as isize;
        if n > 0 {
            self.current = (self.current as isize + d.rem_euclid(n)).rem_euclid(n) as usize;
            self.goto_match(body);
        }
    }

    fn page(&self) -> isize {
        if self.row_h > 0.0 { ((self.view_h / self.row_h).floor() as isize).max(1) } else { 20 }
    }

    /// Apply each event in order, including counts, operators and motions
    /// received together in one frame. Only application actions escape.
    fn command(&mut self, body: &str, cmd: Cmd) -> Option<Cmd> {
        use Cmd::*;
        if let Char(c @ '0'..='9') = cmd
            && (c != '0' || !self.count.is_empty())
        {
            if self.count.len() < 9 {
                self.count.push(c);
            }
            return None;
        }
        let op = self.pending.take();
        if let Char(c @ ('g' | 'y')) = cmd
            && op != Some(c)
            && (c == 'g' || self.selection.is_none())
        {
            self.pending = Some(c);
            return None;
        }
        let explicit = self.count.parse::<usize>().ok();
        self.count.clear();
        let count = explicit.unwrap_or(1);
        let n = count as isize;
        let cmd = match cmd {
            Char('j') => Move(1),
            Char('k') => Move(-1),
            Char('d') => HalfPage(1),
            Char('u') => HalfPage(-1),
            Char(' ' | 'f') => Page(1),
            // At the left margin b still pages back. In character visual
            // mode (even at column zero), b always moves by words.
            Char('b') if matches!(self.selection, Some(Selection::Lines(_))) || (self.selection.is_none() && self.pos.col == 0) => Page(-1),
            Char('g') => First,
            Char('G') => Last,
            Char('h') if self.selection.is_none() && self.pos.col == 0 => Leave,
            Left if self.selection.is_none() => Leave,
            Left => Char('h'),
            Char('q') => Leave,
            Char('y') if self.selection.is_none() => Copy(Scope::Line, false),
            Char('y') | Yank => Copy(Scope::Selection, false),
            Char('Y') => Copy(Scope::All, false),
            Char('p') | Paste | ShiftEnter => Copy(if self.selection.is_some() { Scope::Selection } else { Scope::All }, cmd != ShiftEnter),
            Char('[') => BrowseTo(Browse::Images, -1),
            Char(']') => BrowseTo(Browse::Images, 1),
            Char('K') => BrowseTo(Browse::Items, -1),
            Char('J') => BrowseTo(Browse::Items, 1),
            other => other,
        };
        if matches!(self.selection, Some(Selection::All))
            && matches!(cmd, Move(_) | Page(_) | HalfPage(_) | First | Last | Char('h' | 'l' | 'w' | 'b' | 'e' | '0' | '^' | '$' | '/' | 'n' | 'N'))
        {
            self.selection = Some(Selection::Chars(Pos::default()));
        }
        match cmd {
            Move(d) => self.vertical(body, d * n),
            HalfPage(d) => self.vertical(body, (d * n).saturating_mul((self.page() / 2).max(1))),
            Page(d) => self.vertical(body, (d * n).saturating_mul(self.page())),
            First => self.goto(body, count - 1, 0),
            Last => self.goto(body, explicit.unwrap_or(usize::MAX) - 1, 0),
            Char(c @ ('h' | 'l' | 'w' | 'b' | 'e' | '0' | '^' | '$')) => self.horizontal(body, c, count),
            Char(c @ ('v' | 'V')) => self.select(body, c),
            SelectAll => self.select(body, 'a'),
            Char('/') => {
                self.finding = true;
                self.find.clear();
            }
            Char('n') => self.step(body, n),
            Char('N') => self.step(body, -n),
            Esc if self.selection.take().is_some() => self.find.clear(),
            Esc if explicit.is_some() || op.is_some() => {}
            Esc | Leave => self.leave(),
            Char(':' | '?' | 'E' | 'z' | 't' | 'T') | BrowseTo(..) | Copy(..) => return Some(cmd),
            _ => {}
        }
        None
    }
}

/// Case-insensitive (ASCII) positions of `needle` in `hay`.
pub(super) fn find_all(hay: &str, needle: &str) -> Vec<usize> {
    if needle.is_empty() {
        return Vec::new();
    }
    let needle = needle.to_ascii_lowercase();
    // ASCII lowercasing keeps every byte offset (and char boundary) in place
    let hay = hay.to_ascii_lowercase();
    memchr::memmem::find_iter(hay.as_bytes(), needle.as_bytes()).take(MAX_MATCHES).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmd {
    Char(char),
    Move(isize),
    Page(isize),
    HalfPage(isize),
    First,
    Last,
    Left,
    Esc,
    Leave,
    SelectAll,
    ShiftEnter,
    Paste,
    Yank,
    Copy(Scope, bool),
    BrowseTo(Browse, isize),
}

fn commands(i: &mut egui::InputState) -> Vec<Cmd> {
    use Cmd::*;
    let mut cmds = Vec::new();
    let space_text = i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t.contains(' ')));
    i.events.retain(|e| {
        let cmd = match e {
            egui::Event::Copy => Yank,
            egui::Event::Text(text) => {
                cmds.extend(text.chars().map(Char));
                return false;
            }
            egui::Event::Key { key, pressed: true, modifiers: m, .. } => match key {
                Key::A if m.command || m.ctrl => SelectAll,
                Key::C if m.command || m.ctrl => Yank,
                Key::OpenBracket if m.ctrl => Esc,
                Key::PageDown if m.ctrl => BrowseTo(Browse::Images, 1),
                Key::PageUp if m.ctrl => BrowseTo(Browse::Images, -1),
                Key::ArrowDown if m.alt => BrowseTo(Browse::Images, 1),
                Key::ArrowUp if m.alt => BrowseTo(Browse::Images, -1),
                Key::E | Key::N if m.ctrl => Move(1),
                Key::Y | Key::P if m.ctrl => Move(-1),
                Key::D if m.ctrl => HalfPage(1),
                Key::U if m.ctrl => HalfPage(-1),
                Key::F if m.ctrl => Page(1),
                Key::B if m.ctrl => Page(-1),
                Key::ArrowDown => Move(1),
                Key::ArrowUp => Move(-1),
                Key::ArrowLeft => Left,
                Key::ArrowRight => Char('l'),
                Key::PageDown => Page(1),
                Key::Space if space_text => return false,
                Key::Space => Page(1),
                Key::PageUp => Page(-1),
                Key::Home => First,
                Key::End => Last,
                Key::Escape => Esc,
                Key::Enter if m.shift => ShiftEnter,
                Key::Enter => Paste,
                _ => return true,
            },
            _ => return true,
        };
        cmds.push(cmd);
        false
    });
    cmds
}

impl Detail {
    fn body(&self) -> &str {
        match self {
            Self::Text { body, .. } => body,
            Self::Image { ocr, .. } => ocr.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(""),
            Self::Missing => "",
        }
    }
}

impl App {
    pub(super) fn detail_keys(&mut self, ctx: &egui::Context) {
        let Some((id, detail)) = &self.detail else { return };
        if *id != self.dview.id {
            self.dview.leave();
            return;
        }
        let body = detail.body();
        let dv = &mut self.dview;
        dv.prepare(body);
        if dv.finding {
            let (enter, esc, clear) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::CTRL, Key::OpenBracket),
                    i.consume_key(Modifiers::CTRL, Key::U),
                )
            });
            if clear || esc {
                dv.find.clear();
            }
            if esc || enter {
                dv.finding = false;
                ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique("detail-find")));
            }
            if enter && dv.matches.is_empty() && !dv.find.is_empty() {
                let f = dv.find.clone();
                self.notify(tf!("找不到：{f}", "Pattern not found: {f}"));
            }
            return;
        }
        for key in ctx.input_mut(commands) {
            let cmd = dv.command(body, key);
            if !dv.focused || dv.finding {
                self.pending_page = None;
                break;
            }
            let Some(cmd) = cmd else { continue };
            match cmd {
                Cmd::Copy(scope, paste) => self.copy_detail(ctx, scope, paste),
                Cmd::BrowseTo(kind, d) => self.browse(ctx, kind, d),
                Cmd::Char(':') => self.cmdline = Some(String::new()),
                Cmd::Char('?') => self.help = true,
                Cmd::Char('E') => self.edit_text(),
                Cmd::Char('z') => {
                    self.open_zoom(ctx);
                }
                Cmd::Char('t') => self.focus_ocr(ctx),
                Cmd::Char('T') => self.copy_ocr(ctx),
                _ => unreachable!(),
            }
            break;
        }
    }

    pub(super) fn activate_detail(&mut self, ctx: &egui::Context, paste: bool) {
        let scope = if self.dview.selection.is_some() { Scope::Selection } else { Scope::All };
        self.copy_detail(ctx, scope, paste);
    }

    fn copy_detail(&mut self, ctx: &egui::Context, scope: Scope, paste: bool) {
        let Some((id, detail)) = &self.detail else { return };
        let dv = &self.dview;
        if *id != dv.id {
            return;
        }
        let body = detail.body();
        let Some(range) = dv.range(body, scope) else { return };
        let lines = match scope {
            Scope::Line => Some(1),
            Scope::Selection => dv.line_span().map(|r| r.len()),
            Scope::All => None,
        };
        // JSON may be pretty-printed for viewing. Preserve the original
        // clipboard bytes for a whole-item copy or paste.
        let text = match detail {
            Detail::Text { original: Some(raw), .. } if scope == Scope::All || (scope == Scope::Selection && matches!(dv.selection, Some(Selection::All))) => {
                raw.clone()
            }
            _ => body[range].to_owned(),
        };
        self.copy_buffer(ctx, text, lines, paste);
    }

    fn copy_buffer(&mut self, ctx: &egui::Context, text: String, lines: Option<usize>, paste: bool) {
        if text.is_empty() {
            self.notify(t!("没有可复制的文字", "no text to copy"));
            return;
        }
        let chars = text.chars().count();
        let hash = Content::text_hash(&text);
        if !matches!(self.req(&Request::CopyText { text, record: true }), Some(Response::Ok)) {
            self.notify(t!("复制失败", "copy failed"));
            return;
        }
        self.dview.selection = None;
        self.pending_page = None;
        if paste {
            self.after.lock().unwrap().paste = true;
            self.close(ctx);
        } else {
            self.show_recorded(hash);
            self.notify(match lines {
                Some(1) => t!("已复制 1 行", "copied 1 line").to_owned(),
                Some(n) => tf!("已复制 {n} 行", "copied {n} lines"),
                None => tf!("已复制 {chars} 字", "copied {chars} characters"),
            });
        }
    }

    /// A recorded copy can move an existing entry to a new ID. Read only
    /// the first row of the current filter, retaining the loaded pages and
    /// the active buffer (including its cursor and search).
    fn show_recorded(&mut self, hash: u64) {
        let Some(Response::Page { items, .. }) = self.req(&self.page_request(None, 1)) else { return };
        if let Some(top) = items.into_iter().next().filter(|m| m.hash == hash) {
            let source = self.items[self.selected].hash;
            if source == hash {
                self.dview.id = top.id;
                self.dview.follow = true;
                if let Some((id, _)) = &mut self.detail {
                    *id = top.id;
                }
            }
            self.items.retain(|m| m.hash != hash);
            self.items.insert(0, top);
            self.selected = self.items.iter().position(|m| m.hash == source).unwrap_or(0);
            self.layout_list();
            self.scroll_to_selected = true;
        }
        self.refresh_counts();
    }
}
