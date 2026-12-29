//! Editing the text of an item (`E`, `:edit`): fix a typo, trim a log, fill
//! in a template, then save it in place or save and copy it.

use super::*;

/// Longer texts are not edited here (the text field lays them out every frame).
const MAX_EDIT_BYTES: usize = 1 << 20;

pub(super) struct TextEditor {
    pub id: u64,
    pub text: String,
    original: String,
    /// Focus the field on the first frame.
    fresh: bool,
    /// Esc was pressed once with unsaved changes.
    esc_armed: bool,
}

impl TextEditor {
    pub(super) fn new(id: u64, text: String) -> Self {
        Self { id, original: text.clone(), text, fresh: true, esc_armed: false }
    }
}

impl App {
    /// `E`: edit the text of the selected item.
    pub(super) fn edit_text(&mut self) {
        let Some(m) = self.items.get(self.selected) else { return };
        let id = m.id;
        if m.kind != Kind::Text {
            self.notify(t!("只能编辑文本条目", "only text items can be edited"));
            return;
        }
        if m.bytes as usize > MAX_EDIT_BYTES {
            self.notify(t!("文本超过 1 MB，无法在这里编辑", "texts over 1 MB cannot be edited here"));
            return;
        }
        match self.req(&Request::Get { id }) {
            Some(Response::Content(Some(Content::Text(t)))) => {
                self.edit = Some(TextEditor::new(id, t));
            }
            _ => self.notify(t!("读取内容失败", "cannot read the item")),
        }
    }

    fn save_text(&mut self, id: u64, text: String, copy: bool) -> bool {
        match self.req(&Request::EditText { id, text, copy }) {
            Some(Response::Ok) => {
                self.detail = None; // shown again from the new text
                self.dirty = true;
                if copy {
                    self.after.lock().unwrap().paste = false;
                    self.notify(t!("已保存并复制", "saved and copied"));
                } else {
                    self.notify(t!("已保存修改", "changes saved"));
                }
                true
            }
            Some(Response::Err(e)) => {
                self.notify(e);
                false
            }
            _ => {
                self.notify(t!("保存失败", "cannot save"));
                false
            }
        }
    }

    pub(super) fn edit_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(ed) = &mut self.edit else { return };
        let (save, save_copy, esc) = ctx.input_mut(|i| {
            let copy = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter);
            (
                i.consume_key(Modifiers::COMMAND, Key::Enter) || i.consume_key(Modifiers::CTRL, Key::S) || i.consume_key(Modifiers::COMMAND, Key::S),
                copy,
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let changed = ed.text != ed.original;
        let mut close = false;
        if esc {
            if !changed || ed.esc_armed {
                close = true;
            } else {
                ed.esc_armed = true;
            }
        }
        let (mut ok, mut ok_copy) = (save, save_copy);
        let (w, h) = dialog_room(ctx, 760.0);
        let field_h = (h - 150.0).clamp(120.0, 520.0);
        egui::Modal::new(egui::Id::unique("edit-text")).frame(dialog_frame(pal)).show(ctx, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(t!("编辑内容", "edit text")).size(16.0).strong().color(pal.text));
                let n = ed.text.chars().count();
                let lines = ed.text.lines().count().max(1);
                let mut stat = tf!("{lines} 行 · {n} 字", "{lines} lines · {n} chars");
                if changed {
                    stat.push_str(t!(" · 已修改", " · modified"));
                }
                ui.label(RichText::new(stat).size(12.0).color(if changed { pal.accent } else { pal.faint }));
            });
            egui::ScrollArea::vertical().max_height(field_h).min_scrolled_height(field_h).auto_shrink([false, true]).show(ui, |ui| {
                let edit = egui::TextEdit::multiline(&mut ed.text)
                    .id(egui::Id::unique("edit-text-field"))
                    .desired_width(f32::INFINITY)
                    .desired_rows(((field_h / 18.0) as usize).max(4))
                    .font(FontId::monospace(13.0))
                    .text_color(pal.text)
                    .lock_focus(true)
                    .code_editor();
                let r = ui.add(vim_edit(edit));
                if std::mem::take(&mut ed.fresh) {
                    r.request_focus();
                }
                if r.changed() {
                    ed.esc_armed = false;
                }
            });
            let hint = if ed.esc_armed {
                RichText::new(t!("有未保存的修改：再按一次 Esc 放弃", "unsaved changes: press Esc again to discard")).color(pal.danger)
            } else {
                RichText::new(t!(
                    "保存后条目留在原位，固定和备注不变 · 原内容不再保留 · Ctrl+Z 撤销",
                    "the item keeps its place, pin and note · the old text is not kept · Ctrl+Z undoes",
                ))
                .color(pal.faint)
            };
            ui.label(hint.size(11.5));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mac = cfg!(target_os = "macos");
                if ui.add_enabled(changed, primary_button(pal, t!("保存", "save"))).on_hover_text(if mac { "⌘⏎" } else { "Ctrl+Enter" }).clicked() {
                    ok = true;
                }
                if ui.add_enabled(!ed.text.is_empty(), egui::Button::new(t!("保存并复制", "save and copy"))).on_hover_text(if mac { "⇧⌘⏎" } else { "Ctrl+Shift+Enter" }).clicked() {
                    ok_copy = true;
                }
                if ui.button(t!("取消", "cancel")).on_hover_text("Esc").clicked() {
                    close = true;
                }
                let keys = if mac {
                    t!("⌘⏎ 保存 · ⇧⌘⏎ 保存并复制 · Esc", "⌘⏎ save · ⇧⌘⏎ save and copy · Esc")
                } else {
                    t!("Ctrl+Enter 保存 · Ctrl+Shift+Enter 保存并复制 · Esc", "Ctrl+Enter save · Ctrl+Shift+Enter save and copy · Esc")
                };
                ui.label(RichText::new(keys).size(11.5).color(pal.faint));
            });
        });
        if ok_copy || (ok && changed) {
            let ed = self.edit.take().unwrap();
            if ed.text.is_empty() {
                self.notify(t!("内容不能为空（要删除条目请按 d）", "the text cannot be empty (d deletes the item)"));
                self.edit = Some(ed);
                return;
            }
            if self.save_text(ed.id, ed.text, ok_copy) && ok_copy {
                self.close(ctx);
            }
        } else if close || ok {
            self.edit = None;
        }
    }
}
