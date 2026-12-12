//! The detail pane with the keyboard (`l` / `→` / a click), like a read-only
//! Vim buffer: a cursor line (`j` `k` with counts, `^d` `^u`, `gg` `G`),
//! line numbers relative to it (`set nu rnu`), and find (`/`, `n`, `N`).

use super::*;

/// Text shown at once; a longer text is shown in a chunk around the cursor.
const CHUNK: usize = 128 * 1024;
/// Lines kept above the cursor when a long text moves its chunk.
const CHUNK_CONTEXT: usize = 200;
/// More matches than this are not highlighted / counted.
const MAX_MATCHES: usize = 100_000;

#[derive(Default)]
pub(super) struct DetailView {
    /// Item this state belongs to (reset when the selection changes).
    pub id: u64,
    /// The pane has the keyboard.
    pub focused: bool,
    /// Typing the find text (`/`).
    pub finding: bool,
    pub find: String,
    /// Byte offsets of the matches in the full text, for `searched`.
    matches: Vec<usize>,
    searched: String,
    pub current: usize,
    /// Cursor line (0-based, in the whole text).
    pub cursor: usize,
    /// Lines of the whole text (0 = not counted yet).
    pub total: usize,
    /// Byte offset where the shown chunk starts, and its line number.
    window: usize,
    window_line: usize,
    /// Keep the cursor line in view on the next frame.
    follow: bool,
    /// Bring the current match into view on the next frame.
    reveal: bool,
    offset: f32,
    view_h: f32,
    row_h: f32,
    /// Count typed so far ("12" of "12j").
    pub count: String,
    /// `g` typed (waiting for the second `g`).
    pending_g: bool,
}

impl DetailView {
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    fn prepare(&mut self, body: &str) {
        if self.total == 0 {
            // like Vim: a final newline ends the last line, it does not start a new one
            let newlines = memchr::memchr_iter(b'\n', body.as_bytes()).count();
            self.total = (newlines + usize::from(!body.ends_with('\n'))).max(1);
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
            self.cursor = memchr::memchr_iter(b'\n', &body.as_bytes()[..m]).count();
            self.reveal = true;
            self.follow = true;
        }
    }

    fn step(&mut self, body: &str, d: isize) {
        let n = self.matches.len() as isize;
        if n > 0 {
            self.current = (self.current as isize + d).rem_euclid(n) as usize;
            self.goto_match(body);
        }
    }

    fn move_cursor(&mut self, d: isize) {
        let last = self.total.saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + d).clamp(0, last) as usize;
        self.follow = true;
    }

    /// Lines in one screen (at least 1).
    fn page(&self) -> isize {
        if self.row_h > 0.0 {
            ((self.view_h / self.row_h).floor() as isize).max(1)
        } else {
            20
        }
    }

    /// The count typed before a motion (`default` without one).
    fn take_count(&mut self, default: usize) -> usize {
        let n = self.count.parse().unwrap_or(default);
        self.count.clear();
        n
    }

    /// Move the shown chunk of a long text so it holds the cursor line (and the current match).
    fn place_window(&mut self, body: &str) {
        if body.len() <= CHUNK {
            self.window = 0;
            self.window_line = 0;
            return;
        }
        let end = self.window + CHUNK;
        let cur = self.matches.get(self.current).copied().filter(|_| self.reveal);
        let need = match cur {
            // a match outside: start just before it (inside a very long line, if need be)
            Some(m) if m < self.window || m + self.find.len() > end => Some(line_start(body, m, 4096)),
            _ => {
                let in_window = self.cursor >= self.window_line && {
                    // the cursor line starts before the end of the chunk
                    let off = line_offset(body, self.cursor);
                    off < end || end >= body.len()
                };
                (!in_window).then(|| line_offset(body, self.cursor.saturating_sub(CHUNK_CONTEXT)))
            }
        };
        if let Some(w) = need {
            self.window = w;
            self.window_line = memchr::memchr_iter(b'\n', &body.as_bytes()[..w]).count();
        }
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

/// Start of the line containing byte `at` (at most `back` bytes earlier).
fn line_start(s: &str, at: usize, back: usize) -> usize {
    let from = s.floor_char_boundary(at.saturating_sub(back));
    match s[from..at].rfind('\n') {
        Some(i) => from + i + 1,
        None => from,
    }
}

/// Byte offset of line `line` (0-based); the end of the text past the last line.
fn line_offset(s: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    memchr::memchr_iter(b'\n', s.as_bytes()).nth(line - 1).map_or(s.len(), |i| i + 1)
}

/// What a key asks for (applied once the keys of the frame are read).
enum Cmd {
    Move(isize),
    Page(isize),
    HalfPage(isize),
    /// `gg` / `G`: to line n (1-based), or the end.
    Line(Option<usize>),
    Last(Option<usize>),
    Find,
    Next(isize),
    Esc,
    Leave,
    Activate(bool),
    Cmdline,
    Help,
    Note,
    Edit,
}

impl App {
    /// `l` / `→` / click: the detail pane takes the keyboard.
    pub(super) fn focus_detail(&mut self, ctx: &egui::Context) {
        let Some(id) = self.items.get(self.selected).map(|m| m.id) else { return };
        if !matches!(self.detail(ctx, id), Detail::Text { .. }) {
            if !self.open_zoom(ctx) {
                self.notify(t!("无法读取内容", "cannot read the content"));
            }
            return;
        }
        if self.dview.id != id {
            self.dview = DetailView { id, ..Default::default() };
        }
        self.dview.focused = true;
        self.dview.follow = true;
        self.search_mode = false;
    }

    pub(super) fn detail_keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        let body: &str = match &self.detail {
            Some((id, Detail::Text { body, .. })) if *id == self.dview.id => body,
            _ => {
                self.dview.focused = false;
                return None;
            }
        };
        let dv = &mut self.dview;
        dv.prepare(body);
        if dv.finding {
            // the text itself goes to the find field in the footer
            let (enter, esc, clear) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::CTRL, Key::OpenBracket),
                    i.consume_key(Modifiers::CTRL, Key::U),
                )
            });
            if clear {
                dv.find.clear();
            }
            if esc {
                dv.find.clear();
                dv.finding = false;
            }
            let mut missing = None;
            if enter {
                dv.finding = false;
                if dv.matches.is_empty() && !dv.find.is_empty() {
                    missing = Some(dv.find.clone());
                }
            }
            if let Some(f) = missing {
                self.notify(tf!("找不到：{f}", "Pattern not found: {f}"));
            }
            return None;
        }

        let mut cmds = Vec::new();
        let mut chars = Vec::new();
        ctx.input_mut(|i| {
            for (m, k, cmd) in [
                (Modifiers::NONE, Key::ArrowDown, Cmd::Move(1)),
                (Modifiers::NONE, Key::ArrowUp, Cmd::Move(-1)),
                (Modifiers::CTRL, Key::E, Cmd::Move(1)),
                (Modifiers::CTRL, Key::Y, Cmd::Move(-1)),
                (Modifiers::CTRL, Key::N, Cmd::Move(1)),
                (Modifiers::CTRL, Key::P, Cmd::Move(-1)),
                (Modifiers::CTRL, Key::D, Cmd::HalfPage(1)),
                (Modifiers::CTRL, Key::U, Cmd::HalfPage(-1)),
                (Modifiers::CTRL, Key::F, Cmd::Page(1)),
                (Modifiers::CTRL, Key::B, Cmd::Page(-1)),
                (Modifiers::NONE, Key::PageDown, Cmd::Page(1)),
                (Modifiers::NONE, Key::PageUp, Cmd::Page(-1)),
                (Modifiers::NONE, Key::Home, Cmd::Line(None)),
                (Modifiers::NONE, Key::End, Cmd::Last(None)),
                (Modifiers::NONE, Key::ArrowLeft, Cmd::Leave),
                (Modifiers::NONE, Key::Escape, Cmd::Esc),
                (Modifiers::SHIFT, Key::Enter, Cmd::Activate(!self.cfg.paste_on_enter)),
                (Modifiers::NONE, Key::Enter, Cmd::Activate(self.cfg.paste_on_enter)),
            ] {
                if i.consume_key(m, k) {
                    cmds.push(cmd);
                }
            }
            for e in &i.events {
                if let egui::Event::Text(t) = e {
                    chars.extend(t.chars());
                }
            }
            i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
        });
        for c in chars {
            let g = std::mem::take(&mut dv.pending_g);
            if c.is_ascii_digit() && !(c == '0' && dv.count.is_empty()) {
                dv.count.push(c);
                continue;
            }
            let explicit = (!dv.count.is_empty()).then(|| dv.take_count(1));
            let n = explicit.unwrap_or(1) as isize;
            cmds.push(match c {
                'j' => Cmd::Move(n),
                'k' => Cmd::Move(-n),
                'd' => Cmd::HalfPage(n),
                'u' => Cmd::HalfPage(-n),
                ' ' | 'f' => Cmd::Page(n),
                'b' => Cmd::Page(-n),
                '0' | '^' => continue,
                'g' if g => Cmd::Line(explicit),
                'g' => {
                    dv.pending_g = true;
                    if let Some(e) = explicit {
                        dv.count = e.to_string(); // 12gg
                    }
                    continue;
                }
                'G' => Cmd::Last(explicit),
                '/' => Cmd::Find,
                'n' => Cmd::Next(n),
                'N' => Cmd::Next(-n),
                'h' | 'q' => Cmd::Leave,
                'p' => Cmd::Activate(true),
                'y' => Cmd::Activate(false),
                'e' => Cmd::Note,
                'E' => Cmd::Edit,
                ':' => Cmd::Cmdline,
                '?' => Cmd::Help,
                _ => continue,
            });
        }
        let mut after = Vec::new();
        for cmd in cmds {
            match cmd {
                Cmd::Move(d) => {
                    let n = dv.take_count(1) as isize;
                    dv.move_cursor(d * n);
                }
                Cmd::HalfPage(d) => dv.move_cursor(d * (dv.page() / 2).max(1)),
                Cmd::Page(d) => dv.move_cursor(d * dv.page()),
                Cmd::Line(n) => {
                    dv.cursor = n.unwrap_or(1).saturating_sub(1).min(dv.total.saturating_sub(1));
                    dv.follow = true;
                }
                Cmd::Last(n) => {
                    dv.cursor = n.map_or(usize::MAX, |n| n.saturating_sub(1)).min(dv.total.saturating_sub(1));
                    dv.follow = true;
                }
                Cmd::Find => {
                    dv.finding = true;
                    dv.find.clear();
                }
                Cmd::Next(d) => dv.step(body, d),
                Cmd::Esc if !dv.count.is_empty() || dv.pending_g => {
                    dv.count.clear();
                    dv.pending_g = false;
                }
                Cmd::Esc if !dv.find.is_empty() => dv.find.clear(),
                Cmd::Esc | Cmd::Leave => dv.focused = false,
                other => after.push(other),
            }
        }
        let sel = self.selected;
        for cmd in after {
            match cmd {
                Cmd::Activate(paste) => return Some(Action::Activate(sel, paste)),
                Cmd::Cmdline => self.cmdline = Some(String::new()),
                Cmd::Help => self.help = true,
                Cmd::Note => self.edit_note(),
                Cmd::Edit => self.edit_text(),
                _ => {}
            }
        }
        None
    }

    /// Plain text of the detail pane: find matches highlighted and, while the
    /// pane has the keyboard, the cursor line and a line number gutter.
    pub(super) fn text_view(&mut self, ui: &mut egui::Ui, pal: &Palette, id: u64, body: &str, mono: bool) {
        if self.dview.id != id {
            self.dview = DetailView { id, ..Default::default() };
        }
        let dv = &mut self.dview;
        dv.prepare(body);
        dv.place_window(body);
        let start = dv.window.min(body.len());
        let end = body.floor_char_boundary((start + CHUNK).min(body.len()));
        let shown = &body[start..end];
        if start > 0 || end < body.len() {
            ui.label(
                RichText::new(tf!(
                    "长文本：显示 {}–{} KB，共 {} KB（g/G 到开头/结尾，/ 搜索全文）",
                    "long text: showing {}–{} KB of {} KB (g/G start/end, / finds in all)",
                    start / 1024,
                    end / 1024,
                    body.len().div_ceil(1024)
                ))
                .size(11.0)
                .color(pal.faint),
            );
        }

        let font = if mono { FontId::monospace(12.5) } else { FontId::proportional(13.5) };
        let plain = TextFormat { font_id: font.clone(), color: pal.text, ..Default::default() };
        let hit = TextFormat { background: pal.accent.gamma_multiply(0.35), ..plain.clone() };
        let current_hit = TextFormat { background: pal.accent, color: pal.on_accent, ..plain.clone() };
        let mut job = LayoutJob::default();
        let flen = dv.find.len();
        let mut at = 0;
        let mut cur_byte = None;
        for (n, &m) in dv.matches.iter().enumerate() {
            if m < start || m + flen > end {
                continue;
            }
            let (a, b) = (m - start, m - start + flen);
            if a < at {
                continue; // overlapping ("aa" in "aaa")
            }
            job.append(&shown[at..a], 0.0, plain.clone());
            if n == dv.current {
                cur_byte = Some(a);
            }
            job.append(&shown[a..b], 0.0, if n == dv.current { current_hit.clone() } else { hit.clone() });
            at = b;
        }
        job.append(&shown[at..], 0.0, plain);

        // line number gutter (only while the pane has the keyboard)
        let gutter_font = FontId::monospace(11.5);
        let gutter_w = if dv.focused {
            let digits = dv.total.max(1).ilog10() as usize + 1;
            let cw = ui.painter().layout_no_wrap("0".into(), gutter_font.clone(), pal.faint).size().x;
            (digits.max(3) as f32 + 1.0) * cw + 10.0
        } else {
            0.0
        };
        let width = ui.available_width() - gutter_w - 14.0; // room for the scroll bar
        if !mono {
            job.wrap.max_width = width.max(40.0);
        }
        let galley = ui.painter().layout_job(job);

        // logical line of every row (a wrapped line spans several rows)
        let mut row_line = Vec::with_capacity(galley.rows.len());
        let mut li = 0;
        for r in &galley.rows {
            row_line.push(dv.window_line + li);
            if r.ends_with_newline {
                li += 1;
            }
        }
        if let Some(r) = galley.rows.first() {
            dv.row_h = r.rect().height();
        }
        let cursor_rows: Option<(f32, f32)> = row_line.iter().zip(&galley.rows).filter(|(l, _)| **l == dv.cursor).fold(None, |acc, (_, r)| {
            let rr = r.rect();
            Some(acc.map_or((rr.top(), rr.bottom()), |(a, b): (f32, f32)| (a.min(rr.top()), b.max(rr.bottom()))))
        });

        let mut area = egui::ScrollArea::both().auto_shrink([false, false]).id_salt(("preview", id, start));
        if std::mem::take(&mut dv.reveal) {
            if let Some(a) = cur_byte {
                let r = galley.pos_from_cursor(egui::text::CCursor::new(shown[..a].chars().count()));
                if mono {
                    area = area.horizontal_scroll_offset((r.left() - width / 3.0).max(0.0));
                }
            }
        }
        if std::mem::take(&mut dv.follow) {
            if let Some((top, bottom)) = cursor_rows {
                // keep two rows of context around the cursor, like 'scrolloff'
                let margin = dv.row_h * 2.0;
                let view = if dv.view_h > 0.0 { dv.view_h } else { ui.available_height() };
                if top - margin < dv.offset {
                    area = area.vertical_scroll_offset((top - margin).max(0.0));
                } else if bottom + margin > dv.offset + view {
                    area = area.vertical_scroll_offset(bottom + margin - view);
                }
            }
        }
        let focused = dv.focused;
        let cursor = dv.cursor;
        let avail = ui.available_size();
        let mut clicked_line = None;
        ui.allocate_ui_with_layout(avail, Layout::left_to_right(Align::Min), |ui| {
            let (gutter, _) = ui.allocate_exact_size(Vec2::new(gutter_w, avail.y), Sense::hover());
            let out = area.show(ui, |ui| {
                let bg = ui.painter().add(egui::Shape::Noop);
                let resp = ui.add(egui::Label::new(galley.clone()).selectable(true));
                let origin = resp.rect.min;
                if let (true, Some((top, bottom))) = (focused, cursor_rows) {
                    let w = ui.max_rect().width().max(galley.size().x);
                    let line = Rect::from_min_max(Pos2::new(origin.x - 4.0, origin.y + top), Pos2::new(origin.x + w, origin.y + bottom));
                    ui.painter().set(bg, egui::Shape::rect_filled(line, 0, pal.selected));
                }
                if resp.clicked() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        let y = p.y - origin.y;
                        clicked_line = galley.rows.iter().position(|r| r.rect().bottom() >= y).and_then(|i| row_line.get(i).copied());
                    }
                }
                origin
            });
            let dv = &mut self.dview;
            dv.offset = out.state.clamped_offset().y;
            dv.view_h = out.inner_rect.height();
            if gutter_w > 0.0 {
                // Vim's `set number relativenumber`: the cursor line shows its
                // number, the others how far they are from it
                let origin = out.inner;
                let p = ui.painter().with_clip_rect(gutter.intersect(out.inner_rect.expand2(Vec2::new(gutter_w + 8.0, 0.0))));
                let mut prev = None;
                for (r, &line) in galley.rows.iter().zip(&row_line) {
                    if prev == Some(line) {
                        continue; // a wrapped line: number on its first row only
                    }
                    prev = Some(line);
                    let rr = r.rect();
                    let y = origin.y + rr.top();
                    if y + rr.height() < out.inner_rect.top() || y > out.inner_rect.bottom() {
                        continue;
                    }
                    let cy = y + rr.height() / 2.0;
                    if line == cursor {
                        p.text(Pos2::new(gutter.left() + 2.0, cy), Align2::LEFT_CENTER, (line + 1).to_string(), gutter_font.clone(), pal.accent);
                    } else {
                        p.text(Pos2::new(gutter.right() - 6.0, cy), Align2::RIGHT_CENTER, line.abs_diff(cursor).to_string(), gutter_font.clone(), pal.faint);
                    }
                }
                ui.painter().vline(gutter.right() - 2.0, out.inner_rect.y_range(), Stroke::new(1.0, pal.border));
            }
        });
        if let Some(l) = clicked_line {
            self.dview.cursor = l;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ignoring_ascii_case() {
        assert_eq!(find_all("Hello hello HELLO", "hello"), vec![0, 6, 12]);
        assert_eq!(find_all("验证码 482913 验证码", "验证码"), vec![0, 17]);
        assert!(find_all("abc", "").is_empty());
    }

    #[test]
    fn chunk_starts_at_a_line() {
        let s = "aaa\nbbb\nccc";
        assert_eq!(line_start(s, 9, 4096), 8);
        assert_eq!(line_start(s, 2, 4096), 0);
        assert_eq!(line_start("一二三四", 6, 2), 3);
        assert_eq!(line_offset(s, 0), 0);
        assert_eq!(line_offset(s, 2), 8);
        assert_eq!(line_offset(s, 9), s.len());
    }

    #[test]
    fn cursor_moves_with_counts_and_matches() {
        let body: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        let mut dv = DetailView { id: 1, ..Default::default() };
        dv.prepare(&body);
        assert_eq!(dv.total, 100); // the final newline ends line 100
        dv.move_cursor(5);
        assert_eq!(dv.cursor, 5);
        dv.move_cursor(-50);
        assert_eq!(dv.cursor, 0);
        dv.find = "line 42".into();
        dv.prepare(&body);
        assert_eq!(dv.cursor, 41);
        dv.step(&body, 1); // only one match: stays
        assert_eq!(dv.cursor, 41);
    }
}
