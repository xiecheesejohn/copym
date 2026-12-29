//! Notes on items (`e`, `:note`): a few words of your own, shown in the list
//! and the detail pane and found by search.

use super::*;

pub(super) struct NoteEdit {
    pub id: u64,
    pub text: String,
    /// Focus the field on the first frame.
    fresh: bool,
}

impl App {
    /// `e`: edit the note of the selected item.
    pub(super) fn edit_note(&mut self) {
        if let Some(m) = self.items.get(self.selected) {
            self.note_edit = Some(NoteEdit { id: m.id, text: m.note.clone().unwrap_or_default(), fresh: true });
        }
    }

    /// Save a note (empty removes it) and show it right away.
    pub(super) fn save_note(&mut self, id: u64, text: &str) {
        let text = text.trim().to_string();
        match self.req(&Request::SetNote { id, note: text.clone() }) {
            Some(Response::Ok) => {
                if let Some(m) = self.items.iter_mut().find(|m| m.id == id) {
                    m.note = (!text.is_empty()).then_some(text.clone());
                }
                self.notify(if text.is_empty() { t!("已删除备注", "note removed") } else { t!("已保存备注", "note saved") });
                if !self.query.is_empty() {
                    self.dirty = true; // the note may change what the search finds
                }
            }
            Some(Response::Err(e)) => self.notify(e),
            _ => self.notify(t!("保存备注失败", "cannot save the note")),
        }
    }

    pub(super) fn note_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(ed) = &mut self.note_edit else { return };
        let (save, cancel) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::Enter) || i.consume_key(Modifiers::CTRL, Key::S) || i.consume_key(Modifiers::COMMAND, Key::S),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let title = self.items.iter().find(|m| m.id == ed.id).map(|m| match m.kind {
            Kind::Text => one_line(&m.preview),
            Kind::Image => tf!("图片 {}×{}", "image {}×{}", m.width, m.height),
        });
        let (mut ok, mut close) = (save, cancel);
        egui::Modal::new(egui::Id::unique("note")).frame(dialog_frame(pal)).show(ctx, |ui| {
            let (w, _) = dialog_room(ctx, 440.0);
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new(t!("备注", "note")).size(16.0).strong().color(pal.text));
            if let Some(t) = &title {
                let g = elided(ui.painter(), t, FontId::proportional(12.0), pal.faint, w);
                ui.label(g);
            }
            ui.add_space(4.0);
            let edit = egui::TextEdit::multiline(&mut ed.text)
                .id(egui::Id::unique("note-text"))
                .hint_text(RichText::new(t!("例如：生产服务器、客户 A 的地址、下周要用…", "e.g. prod server, client A's address, for next week…")).color(pal.faint))
                .desired_rows(3)
                .desired_width(w)
                .font(FontId::proportional(14.0))
                .text_color(pal.text);
            let r = ui.add(vim_edit(edit));
            if std::mem::take(&mut ed.fresh) {
                r.request_focus();
            }
            ui.label(RichText::new(t!("搜索时会一并搜索备注 · 留空即删除 · 会同步到已配对设备", "search finds notes too · empty removes it · synced to paired devices")).size(11.5).color(pal.faint));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(primary_button(pal, t!("保存", "save"))).on_hover_text(if cfg!(target_os = "macos") { "⌘⏎" } else { "Ctrl+Enter" }).clicked() {
                    ok = true;
                }
                if ui.button(t!("取消", "cancel")).on_hover_text("Esc").clicked() {
                    close = true;
                }
                ui.label(RichText::new(if cfg!(target_os = "macos") { "⌘⏎ / Esc" } else { "Ctrl+Enter / Esc" }).size(11.5).color(pal.faint));
            });
        });
        if ok {
            if let Some(ed) = self.note_edit.take() {
                self.save_note(ed.id, &ed.text);
            }
        } else if close {
            self.note_edit = None;
        }
    }
}
