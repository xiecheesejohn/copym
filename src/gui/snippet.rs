//! Snippets: a pinned text with `{{date}}`, `{{clipboard}}`,
//! `{{input:name}}` … is filled in when it is pasted or copied (see
//! `copym_core::template`). The filled-in text goes to the clipboard but not
//! into the history; the snippet itself stays as it is.

use super::*;
use copym_core::template;

pub(super) struct Fill {
    text: String,
    fields: Vec<template::Field>,
    values: Vec<String>,
    paste: bool,
    fresh: bool,
}

impl Fill {
    pub fn new(text: String, paste: bool) -> Self {
        let fields = template::fields(&text);
        let values = fields.iter().map(|f| f.default.clone()).collect();
        Self { text, fields, values, paste, fresh: true }
    }
}

impl App {
    /// Paste / copy item `i` as a snippet when it is one. Returns false for
    /// ordinary items.
    pub(super) fn activate_snippet(&mut self, ctx: &egui::Context, i: usize, paste: bool) -> bool {
        let Some(m) = self.items.get(i) else { return false };
        if !m.pinned || m.kind != Kind::Text {
            return false;
        }
        let id = m.id;
        let Some(Response::Content(Some(Content::Text(text)))) = self.req(&Request::Get { id }) else { return false };
        if !template::is_template(&text) {
            return false;
        }
        let fill = Fill::new(text, paste);
        if fill.fields.is_empty() {
            self.send_snippet(ctx, &fill.text, &HashMap::new(), paste);
        } else {
            self.fill = Some(fill);
        }
        true
    }

    /// The text that `{{clipboard}}` stands for: the newest item.
    fn clipboard_text(&mut self) -> String {
        let newest = match self.req(&Request::List { query: String::new(), filter: copym_core::model::Filter::Text, regex: false, limit: 1 }) {
            Some(Response::Items(items)) => items.first().map(|m| m.id),
            _ => None,
        };
        match newest.and_then(|id| self.req(&Request::Get { id })) {
            Some(Response::Content(Some(Content::Text(t)))) => t,
            _ => String::new(),
        }
    }

    fn expand(&mut self, text: &str, inputs: &HashMap<String, String>) -> String {
        let clipboard = if text.contains("{{clipboard}}") { self.clipboard_text() } else { String::new() };
        let env = template::Env { local_secs: copym_core::model::now_secs() + local_offset(), clipboard: &clipboard, inputs };
        template::expand(text, &env)
    }

    fn send_snippet(&mut self, ctx: &egui::Context, text: &str, inputs: &HashMap<String, String>, paste: bool) {
        let out = self.expand(text, inputs);
        if self.req(&Request::CopyText { text: out, record: false }).is_some() {
            self.after.lock().unwrap().paste = paste;
            self.close(ctx);
        }
    }

    pub(super) fn fill_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(f) = &mut self.fill else { return };
        let (shift_enter, enter, esc) =
            ctx.input_mut(|i| (i.consume_key(Modifiers::SHIFT, Key::Enter), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        let (mut done, mut copy_only, mut close) = (enter, shift_enter, esc);
        let fresh = std::mem::take(&mut f.fresh);
        let inputs: HashMap<String, String> = f.fields.iter().zip(&f.values).map(|(k, v)| (k.name.clone(), v.clone())).collect();
        let preview = {
            // no clipboard lookup for the preview: show the placeholder
            let env = template::Env { local_secs: copym_core::model::now_secs() + local_offset(), clipboard: "{{clipboard}}", inputs: &inputs };
            template::expand(&f.text, &env)
        };
        let (w, h) = dialog_room(ctx, 560.0);
        egui::Modal::new(egui::Id::unique("fill")).frame(dialog_frame(pal)).show(ctx, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new(t!("填写片段", "fill in the snippet")).size(16.0).strong().color(pal.text));
            egui::Grid::new("fill-fields").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                for (n, (field, value)) in f.fields.iter().zip(f.values.iter_mut()).enumerate() {
                    ui.label(RichText::new(&field.name).color(pal.dim));
                    let r = ui.add(vim_edit(egui::TextEdit::singleline(value).desired_width(w - 140.0).font(FontId::proportional(14.0)).text_color(pal.text)));
                    if fresh && n == 0 {
                        r.request_focus();
                    }
                    ui.end_row();
                }
            });
            ui.label(RichText::new(t!("预览", "preview")).size(12.0).color(pal.faint));
            egui::Frame::new().fill(pal.bg).stroke(Stroke::new(1.0, pal.border)).inner_margin(Margin::same(8)).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height((h - 240.0).clamp(60.0, 260.0)).auto_shrink([false, true]).show(ui, |ui| {
                    ui.label(RichText::new(&preview).font(FontId::monospace(12.5)).color(pal.text));
                });
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(primary_button(pal, if f.paste { t!("粘贴", "paste") } else { t!("复制", "copy") })).on_hover_text("⏎").clicked() {
                    done = true;
                }
                if f.paste && ui.button(t!("只复制", "copy only")).on_hover_text("⇧⏎").clicked() {
                    copy_only = true;
                }
                if ui.button(t!("取消", "cancel")).on_hover_text("Esc").clicked() {
                    close = true;
                }
                ui.label(RichText::new(t!("Tab 下一项 · 填好的内容不进历史", "Tab next field · the result is not added to the history")).size(11.5).color(pal.faint));
            });
        });
        if done || copy_only {
            let f = self.fill.take().unwrap();
            let paste = f.paste && !copy_only;
            self.send_snippet(ctx, &f.text, &inputs, paste);
        } else if close {
            self.fill = None;
        }
    }
}
