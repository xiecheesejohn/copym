//! The detail pane with the keyboard (`l` / `→` / a click): scroll the
//! content like a pager and find inside it (`/`, `n`, `N`), like `less`.

use super::*;

/// Text shown at once; a longer text is shown in a chunk around the match.
const CHUNK: usize = 128 * 1024;
/// More matches than this are not highlighted / counted.
const MAX_MATCHES: usize = 100_000;
const LINE: f32 = 20.0;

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
    /// Byte offset where the shown chunk starts.
    window: usize,
    /// Scroll position wanted for the next frame.
    scroll_to: Option<f32>,
    /// Bring the current match into view on the next frame.
    reveal: bool,
    offset: f32,
    view_h: f32,
    /// `g` typed (waiting for the second `g`).
    pending_g: bool,
}

impl DetailView {
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// Find the text again after it changed; jump to the first match.
    fn search(&mut self, body: &str) {
        if self.searched == self.find {
            return;
        }
        self.searched = self.find.clone();
        self.matches = find_all(body, &self.find);
        self.current = 0;
        self.reveal = true;
    }

    fn step(&mut self, d: isize) {
        let n = self.matches.len() as isize;
        if n > 0 {
            self.current = (self.current as isize + d).rem_euclid(n) as usize;
            self.reveal = true;
        }
    }

    fn scroll_by(&mut self, dy: f32) {
        self.scroll_to = Some((self.scroll_to.unwrap_or(self.offset) + dy).max(0.0));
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

impl App {
    /// `l` / `→` / click: the detail pane takes the keyboard.
    pub(super) fn focus_detail(&mut self, ctx: &egui::Context) {
        let Some(id) = self.items.get(self.selected).map(|m| m.id) else { return };
        if !matches!(self.detail(ctx, id), Detail::Text { .. }) {
            self.notify(t!("图片没有可滚动的文字", "nothing to scroll in an image"));
            return;
        }
        if self.dview.id != id {
            self.dview = DetailView { id, ..Default::default() };
        }
        self.dview.focused = true;
        self.search_mode = false;
    }

    pub(super) fn detail_keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        let body = match &self.detail {
            Some((id, Detail::Text { body, .. })) if *id == self.dview.id => body.clone(),
            _ => {
                self.dview.focused = false;
                return None;
            }
        };
        let dv = &mut self.dview;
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
            if enter {
                dv.finding = false;
                if dv.matches.is_empty() && !dv.find.is_empty() {
                    let f = dv.find.clone();
                    self.notify(tf!("找不到：{f}", "Pattern not found: {f}"));
                }
            }
            self.dview.search(&body);
            return None;
        }

        let page = (dv.view_h - LINE * 2.0).max(LINE);
        let mut chars = Vec::new();
        let mut keys = Vec::new();
        ctx.input_mut(|i| {
            for (m, k, name) in [
                (Modifiers::NONE, Key::ArrowDown, "down"),
                (Modifiers::NONE, Key::ArrowUp, "up"),
                (Modifiers::CTRL, Key::E, "down"),
                (Modifiers::CTRL, Key::Y, "up"),
                (Modifiers::CTRL, Key::N, "down"),
                (Modifiers::CTRL, Key::P, "up"),
                (Modifiers::CTRL, Key::D, "half-down"),
                (Modifiers::CTRL, Key::U, "half-up"),
                (Modifiers::CTRL, Key::F, "page-down"),
                (Modifiers::CTRL, Key::B, "page-up"),
                (Modifiers::NONE, Key::PageDown, "page-down"),
                (Modifiers::NONE, Key::PageUp, "page-up"),
                (Modifiers::NONE, Key::Home, "top"),
                (Modifiers::NONE, Key::End, "bottom"),
                (Modifiers::NONE, Key::ArrowLeft, "leave"),
                (Modifiers::NONE, Key::Escape, "esc"),
                (Modifiers::SHIFT, Key::Enter, "enter-shift"),
                (Modifiers::NONE, Key::Enter, "enter"),
            ] {
                if i.consume_key(m, k) {
                    keys.push(name);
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
            let g = std::mem::take(&mut self.dview.pending_g);
            keys.push(match c {
                'j' => "down",
                'k' => "up",
                'd' => "half-down",
                'u' => "half-up",
                ' ' | 'f' => "page-down",
                'b' => "page-up",
                'g' if g => "top",
                'g' => {
                    self.dview.pending_g = true;
                    continue;
                }
                'G' => "bottom",
                '/' => "find",
                'n' => "next",
                'N' => "prev",
                'h' | 'q' => "leave",
                'p' => "enter-paste",
                'y' => "enter-yank",
                'e' => "note",
                ':' => "cmdline",
                '?' => "help",
                _ => continue,
            });
        }
        let paste = self.cfg.paste_on_enter;
        let sel = self.selected;
        for k in keys {
            let dv = &mut self.dview;
            match k {
                "down" => dv.scroll_by(LINE),
                "up" => dv.scroll_by(-LINE),
                "half-down" => dv.scroll_by(page / 2.0),
                "half-up" => dv.scroll_by(-page / 2.0),
                "page-down" => dv.scroll_by(page),
                "page-up" => dv.scroll_by(-page),
                "top" => {
                    dv.window = 0;
                    dv.scroll_to = Some(0.0);
                }
                "bottom" => {
                    dv.window = if body.len() > CHUNK { line_start(&body, body.len() - CHUNK / 2, 4096) } else { 0 };
                    dv.scroll_to = Some(f32::MAX / 2.0); // clamped by the scroll area
                }
                "find" => {
                    dv.finding = true;
                    dv.find.clear();
                }
                "next" => dv.step(1),
                "prev" => dv.step(-1),
                "esc" if !dv.find.is_empty() => dv.find.clear(),
                "esc" | "leave" => dv.focused = false,
                "enter" => return Some(Action::Activate(sel, paste)),
                "enter-shift" => return Some(Action::Activate(sel, !paste)),
                "enter-paste" => return Some(Action::Activate(sel, true)),
                "enter-yank" => return Some(Action::Activate(sel, false)),
                "cmdline" => self.cmdline = Some(String::new()),
                "help" => self.help = true,
                "note" => self.edit_note(),
                _ => {}
            }
        }
        self.dview.search(&body);
        None
    }

    /// Plain text of the detail pane, with the find matches highlighted.
    pub(super) fn text_view(&mut self, ui: &mut egui::Ui, pal: &Palette, id: u64, body: &str, mono: bool) {
        if self.dview.id != id {
            self.dview = DetailView { id, ..Default::default() };
        }
        let dv = &mut self.dview;
        dv.search(body);
        // a long text: show the chunk with the current match
        let cur = dv.matches.get(dv.current).copied();
        if dv.reveal {
            if let Some(m) = cur {
                if m < dv.window || m + dv.find.len() > dv.window + CHUNK {
                    dv.window = line_start(body, m, 4096);
                }
            }
        }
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
        let cur_char = cur_byte.map(|a| shown[..a].chars().count());
        let width = ui.available_width() - 14.0; // room for the scroll bar
        if !mono {
            job.wrap.max_width = width.max(40.0);
        }
        let galley = ui.painter().layout_job(job);

        let mut area = egui::ScrollArea::both().auto_shrink([false, false]).id_salt(("preview", id, start));
        if dv.reveal {
            dv.reveal = false;
            if let Some(c) = cur_char {
                let r = galley.pos_from_cursor(egui::text::CCursor::new(c));
                let h = ui.available_height();
                dv.scroll_to = Some((r.top() - h / 3.0).max(0.0));
                if mono {
                    area = area.horizontal_scroll_offset((r.left() - width / 3.0).max(0.0));
                }
            }
        }
        if let Some(y) = dv.scroll_to.take() {
            area = area.vertical_scroll_offset(y);
        }
        let out = area.show(ui, |ui| {
            ui.add(egui::Label::new(galley).selectable(true));
        });
        let dv = &mut self.dview;
        dv.offset = out.state.clamped_offset().y;
        dv.view_h = out.inner_rect.height();
        if dv.focused {
            ui.painter().rect_stroke(out.inner_rect.expand(4.0), 3, Stroke::new(1.0, pal.accent.gamma_multiply(0.6)), egui::StrokeKind::Outside);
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
    }
}
