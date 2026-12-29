//! Render a bounded window around the cursor. Galley positions are local
//! character offsets, while find and clipboard ranges use full-text bytes.

use super::*;
use egui::text::CCursor;
use egui::text_selection::{CCursorRange, visuals::paint_text_selection};
use selection::char_byte;

impl DetailView {
    pub(super) fn place_window(&mut self, body: &str, at: usize) {
        if body.len() <= CHUNK {
            self.window = 0;
        } else if at < self.window || at >= body.floor_char_boundary(self.window + CHUNK) {
            let from = body.ceil_char_boundary(at.saturating_sub(CHUNK / 2));
            self.window = body[from..at].find('\n').map_or(from, |i| from + i + 1);
            self.offset = Vec2::ZERO;
        }
    }

    /// A click or a completed drag requests keyboard focus. Wait until
    /// release to change the layout, so the text stays under the pointer.
    pub(in crate::gui) fn text_view(&mut self, ui: &mut egui::Ui, pal: &Palette, body: &str, mono: bool) -> bool {
        self.prepare(body);
        let cursor_byte = self.byte(body, self.pos);
        self.place_window(body, cursor_byte);
        let start = self.window;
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
        let flen = self.find.len();
        let mut at = 0;
        for (n, &m) in self.matches.iter().enumerate() {
            if m < start || m + flen > end {
                continue;
            }
            let (a, b) = (m - start, m - start + flen);
            if a < at {
                continue; // overlapping ("aa" in "aaa")
            }
            job.append(&shown[at..a], 0.0, plain.clone());
            job.append(&shown[a..b], 0.0, if n == self.current { current_hit.clone() } else { hit.clone() });
            at = b;
        }
        job.append(&shown[at..], 0.0, plain);

        // line number gutter (only while the pane has the keyboard)
        let gutter_font = FontId::monospace(11.5);
        let gutter_w = if self.focused {
            let digits = self.total.max(1).ilog10() as usize + 1;
            let cw = ui.painter().layout_no_wrap("0".into(), gutter_font.clone(), pal.faint).size().x;
            (digits.max(3) as f32 + 1.0) * cw + 10.0
        } else {
            0.0
        };
        let width = ui.available_width() - gutter_w - 14.0; // room for the scroll bar
        if !mono {
            job.wrap.max_width = width.max(40.0);
        }
        let mut galley = ui.painter().layout_job(job);

        let cursor_at = |b: usize| CCursor { index: body[start..b.clamp(start, end)].chars().count().into(), prefer_next_row: true };
        let caret = galley.pos_from_cursor(cursor_at(cursor_byte));
        let line_span = self.line_span();
        if line_span.is_none()
            && let Some(range) = self.range(body, Scope::Selection)
        {
            let selected = CCursorRange::two(cursor_at(range.start), cursor_at(range.end));
            let mut visuals = ui.visuals().clone();
            visuals.selection.bg_fill = pal.accent;
            visuals.selection.stroke.color = pal.on_accent;
            paint_text_selection(&mut galley, &visuals, &selected, None);
        }

        // Logical lines can wrap onto several rows. Follow the actual
        // character (also for searches in a single very long line).
        let mut logical = self.starts.partition_point(|&s| s <= start) - 1;
        let mut row_line = Vec::with_capacity(galley.rows.len());
        for row in &galley.rows {
            row_line.push(logical);
            logical += usize::from(row.ends_with_newline);
        }
        self.row_h = caret.height();
        let mut area = egui::ScrollArea::both().min_scrolled_height(0.0).auto_shrink([false, false]).id_salt(("preview", self.id, start));
        if std::mem::take(&mut self.follow) {
            let view = ui.available_height();
            let margin = (self.row_h * 2.0).min(view * 0.25);
            if caret.top() - margin < self.offset.y {
                area = area.vertical_scroll_offset((caret.top() - margin).max(0.0));
            } else if caret.bottom() + margin > self.offset.y + view {
                area = area.vertical_scroll_offset(caret.bottom() + margin - view);
            }
            if mono && (caret.left() < self.offset.x || caret.left() + 16.0 > self.offset.x + width) {
                area = area.horizontal_scroll_offset((caret.left() - width / 3.0).max(0.0));
            }
        }
        let cursor = self.pos.line;
        let avail = ui.available_size();
        let mut focus = false;
        ui.allocate_ui_with_layout(avail, Layout::left_to_right(Align::Min), |ui| {
            let (gutter, _) = ui.allocate_exact_size(Vec2::new(gutter_w, avail.y), Sense::hover());
            let out = area.show(ui, |ui| {
                let size = galley.size().max(Vec2::new(width, avail.y));
                let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let resp = resp.on_hover_cursor(egui::CursorIcon::Text);
                let origin = rect.min;
                let byte_at = |p: Pos2| start + char_byte(shown, galley.cursor_from_pos(p - origin).index.into());
                if resp.clicked() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        self.click(body, byte_at(p), ui.input(|i| i.modifiers.shift));
                        focus = true;
                    }
                } else if resp.dragged() || resp.drag_stopped() {
                    if resp.drag_started() {
                        self.drag_start = ui.input(|i| i.pointer.press_origin()).map(byte_at);
                    }
                    if let (Some(from), Some(p)) = (self.drag_start, resp.interact_pointer_pos()) {
                        self.drag(body, from, byte_at(p));
                        if !ui.clip_rect().contains(p) {
                            ui.scroll_to_rect(Rect::from_center_size(p, Vec2::splat(8.0)), None);
                        }
                        focus = resp.drag_stopped();
                        ui.ctx().request_repaint();
                    }
                    if resp.drag_stopped() {
                        self.drag_start = None;
                    }
                }
                let painter = ui.painter();
                if self.focused {
                    for (row, &line) in galley.rows.iter().zip(&row_line) {
                        let r = row.rect().translate(origin.to_vec2());
                        if r.bottom() < ui.clip_rect().top() || r.top() > ui.clip_rect().bottom() {
                            continue;
                        }
                        let fill = if line_span.as_ref().is_some_and(|span| span.contains(&line)) {
                            pal.accent.gamma_multiply(0.42)
                        } else if line == cursor {
                            pal.selected
                        } else {
                            continue;
                        };
                        painter.rect_filled(Rect::from_x_y_ranges(rect.x_range(), r.y_range()), 0, fill);
                    }
                }
                painter.galley(origin, galley.clone(), pal.text);
                if self.focused && !self.finding {
                    let layout = galley.layout_from_cursor(cursor_at(cursor_byte));
                    let glyph = galley.rows.get(layout.row).and_then(|r| r.glyphs.get(layout.column.0));
                    let r = caret.translate(origin.to_vec2());
                    block_cursor(ui, rect, r, glyph.map_or(0.0, |g| g.advance_width));
                }
                origin
            });
            self.offset = out.state.clamped_offset();
            self.view_h = out.inner_rect.height();
            if gutter_w > 0.0 {
                // Vim's `set number relativenumber`: the cursor line shows its
                // number, the others how far they are from it
                let origin = out.inner;
                let p = ui.painter().with_clip_rect(gutter.intersect(out.inner_rect.expand2(Vec2::new(gutter_w + 8.0, 0.0))));
                let mut prev = None;
                for (r, &line) in galley.rows.iter().zip(&row_line) {
                    if prev == Some(line) || line >= self.total {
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
        focus
    }
}
