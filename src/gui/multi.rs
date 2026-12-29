//! Several items at once: `v` marks the item under the cursor, `V` marks a
//! range (VISUAL), Ctrl/⌘-click and Shift-click do the same with the mouse.
//! Then: `y` merge and copy, `⏎`/`p` merge and paste, `J` merge with a
//! separator of your choice, `P` paste them one by one (paste queue),
//! `m` pin, `d` delete, `Esc` drop the marks.

use super::*;

#[derive(Default)]
pub(super) struct Marks {
    /// Marked ids, in the order they were marked (ranges oldest first).
    pub ids: Vec<u64>,
    /// VISUAL: the item where `V` was pressed, and the marks made before.
    anchor: Option<u64>,
    base: Vec<u64>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.anchor.is_none()
    }

    pub fn visual(&self) -> bool {
        self.anchor.is_some()
    }

    pub fn contains(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }
}

/// Separators offered by the merge dialog: (label, text).
fn separators() -> [(&'static str, &'static str); 6] {
    [
        (t!("换行", "newline"), "\n"),
        (t!("空行", "blank line"), "\n\n"),
        (t!("空格", "space"), " "),
        (t!("逗号", "comma"), ", "),
        (t!("制表符", "tab"), "\t"),
        (t!("无", "nothing"), ""),
    ]
}

/// The `J` dialog.
pub(super) struct Merge {
    texts: Vec<String>,
    /// Index into [`separators`]; `None` = `custom`.
    sep: Option<usize>,
    custom: String,
    /// Oldest first instead of the marking order.
    reverse: bool,
    skipped: usize,
}

impl Merge {
    pub fn new(texts: Vec<String>) -> Self {
        Self { texts, sep: Some(0), custom: String::new(), reverse: false, skipped: 0 }
    }

    fn joined(&self) -> String {
        let sep = match self.sep {
            Some(i) => separators()[i].1.to_string(),
            None => self.custom.replace("\\n", "\n").replace("\\t", "\t"),
        };
        let mut texts: Vec<&str> = self.texts.iter().map(String::as_str).collect();
        if self.reverse {
            texts.reverse();
        }
        texts.join(&sep)
    }
}

impl App {
    /// `v`: mark / unmark the item under the cursor.
    pub(super) fn toggle_mark(&mut self) {
        let Some(id) = self.items.get(self.selected).map(|m| m.id) else { return };
        let m = &mut self.marks;
        if let Some(p) = m.ids.iter().position(|x| *x == id) {
            m.ids.remove(p);
            m.base.retain(|x| *x != id);
        } else {
            m.ids.push(id);
            m.base.push(id);
        }
    }

    /// `V`: start (or end) a range.
    pub(super) fn toggle_visual(&mut self) {
        if self.marks.anchor.take().is_some() {
            self.marks.base = self.marks.ids.clone();
            return;
        }
        let Some(id) = self.items.get(self.selected).map(|m| m.id) else { return };
        self.marks.base = self.marks.ids.clone();
        self.marks.anchor = Some(id);
        self.update_visual();
    }

    /// The range of VISUAL follows the cursor.
    pub(super) fn update_visual(&mut self) {
        let Some(anchor) = self.marks.anchor else { return };
        let Some(a) = self.items.iter().position(|m| m.id == anchor) else {
            self.marks.anchor = None;
            return;
        };
        let (lo, hi) = (a.min(self.selected), a.max(self.selected));
        let mut ids = self.marks.base.clone();
        // the list is newest first: walk up from the oldest
        for i in (lo..=hi).rev() {
            let id = self.items[i].id;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        self.marks.ids = ids;
    }

    /// Shift-click: mark from the cursor to `i`.
    pub(super) fn mark_range_to(&mut self, i: usize) {
        let (lo, hi) = (i.min(self.selected), i.max(self.selected));
        for j in (lo..=hi).rev() {
            let id = self.items[j].id;
            if !self.marks.ids.contains(&id) {
                self.marks.ids.push(id);
                self.marks.base.push(id);
            }
        }
        self.selected = i;
    }

    /// Ctrl/⌘-click.
    pub(super) fn click_mark(&mut self, i: usize) {
        self.selected = i;
        self.toggle_mark();
    }

    pub(super) fn clear_marks(&mut self) {
        self.marks = Marks::default();
    }

    /// The texts of the marked items (images are skipped), in marking order.
    fn marked_texts(&mut self) -> (Vec<String>, usize) {
        let ids = self.marks.ids.clone();
        let (mut texts, mut skipped) = (Vec::new(), 0);
        for id in ids {
            match self.req(&Request::Get { id }) {
                Some(Response::Content(Some(Content::Text(t)))) => texts.push(t),
                _ => skipped += 1,
            }
        }
        (texts, skipped)
    }

    /// `y` / `⏎`: one item from the marked ones (joined by newlines), copied
    /// or pasted; it is added to the history.
    pub(super) fn merge_marked(&mut self, ctx: &egui::Context, paste: bool) {
        let (texts, skipped) = self.marked_texts();
        if texts.is_empty() {
            self.notify(t!("选中的条目里没有文本", "no text among the marked items"));
            return;
        }
        self.copy_merged(ctx, texts.join("\n"), paste, skipped);
    }

    fn copy_merged(&mut self, ctx: &egui::Context, text: String, paste: bool, skipped: usize) {
        if self.req(&Request::CopyText { text, record: true }).is_some() {
            if skipped > 0 {
                // shown next time (the popup closes)
                self.notify(tf!("已跳过 {skipped} 张图片", "{skipped} images skipped"));
            }
            self.clear_marks();
            self.after.lock().unwrap().paste = paste;
            self.close(ctx);
        }
    }

    /// `J`: choose the separator first.
    pub(super) fn open_merge(&mut self) {
        let (texts, skipped) = self.marked_texts();
        if texts.is_empty() {
            self.notify(t!("选中的条目里没有文本", "no text among the marked items"));
            return;
        }
        self.merge = Some(Merge { skipped, ..Merge::new(texts) });
    }

    /// `P`: paste the marked items one by one.
    pub(super) fn queue_marked(&mut self, ctx: &egui::Context) {
        let ids = self.marks.ids.clone();
        if let Some(Response::Queue { left, hotkey, .. }) = self.req(&Request::QueueStart { ids }) {
            self.clear_marks();
            let key = if hotkey.is_empty() { "copym paste-next".to_string() } else { hotkey };
            if let Some(r) = &self.resident {
                // the popup host shows it next time
                *r.notice.lock().unwrap() = Some(tf!("粘贴队列：还剩 {left} 条，按 {key} 粘贴下一条", "paste queue: {left} left, {key} pastes the next"));
            }
            self.after.lock().unwrap().paste = true;
            self.close(ctx);
        }
    }

    /// `d`: delete every marked item.
    pub(super) fn delete_marked(&mut self) {
        let ids = std::mem::take(&mut self.marks.ids);
        for id in &ids {
            self.req(&Request::Delete { id: *id });
            self.thumbs.remove(id);
        }
        self.clear_marks();
        self.dirty = true;
        self.notify(tf!("已删除 {} 条", "{} items deleted", ids.len()));
    }

    /// `m`: pin every marked item (or unpin them when all are pinned).
    pub(super) fn pin_marked(&mut self) {
        let ids = self.marks.ids.clone();
        let all_pinned = ids.iter().all(|id| self.items.iter().any(|m| m.id == *id && m.pinned));
        let board = if all_pinned { 0 } else { self.groups.first_board() };
        for id in &ids {
            let pinned = self.items.iter().any(|m| m.id == *id && m.pinned);
            if all_pinned || !pinned {
                self.req(&Request::SetPin { id: *id, board });
            }
        }
        self.clear_marks();
        self.dirty = true;
        self.notify(if all_pinned { tf!("已取消固定 {} 条", "{} items unpinned", ids.len()) } else { tf!("已固定 {} 条", "{} items pinned", ids.len()) });
    }

    pub(super) fn merge_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(m) = &mut self.merge else { return };
        let (copy_key, paste_key, cancel) = ctx.input_mut(|i| {
            (i.consume_key(Modifiers::SHIFT, Key::Enter), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape))
        });
        let (mut copy, mut paste, mut close) = (copy_key, paste_key, cancel);
        let (w, h) = dialog_room(ctx, 620.0);
        egui::Modal::new(egui::Id::unique("merge")).frame(dialog_frame(pal)).show(ctx, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(tf!("合并 {} 条", "merge {} items", m.texts.len())).size(16.0).strong().color(pal.text));
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t!("分隔：", "separator:")).color(pal.dim));
                for (i, (label, _)) in separators().iter().enumerate() {
                    if ui.selectable_label(m.sep == Some(i), *label).clicked() {
                        m.sep = Some(i);
                    }
                }
                if ui.selectable_label(m.sep.is_none(), t!("自定义", "custom")).clicked() {
                    m.sep = None;
                }
                if m.sep.is_none() {
                    ui.add(vim_edit(egui::TextEdit::singleline(&mut m.custom).desired_width(90.0).hint_text(r" | \n")));
                }
            });
            ui.checkbox(&mut m.reverse, t!("倒序（与选择顺序相反）", "reverse (against the marking order)"));
            let joined = m.joined();
            ui.label(RichText::new(tf!("预览 · {} 字", "preview · {} chars", joined.chars().count())).size(12.0).color(pal.faint));
            egui::Frame::new().fill(pal.bg).stroke(Stroke::new(1.0, pal.border)).inner_margin(Margin::same(8)).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height((h - 260.0).clamp(80.0, 300.0)).auto_shrink([false, true]).show(ui, |ui| {
                    let shown: String = joined.chars().take(20_000).collect();
                    ui.label(RichText::new(shown).font(FontId::monospace(12.5)).color(pal.text));
                });
            });
            if m.skipped > 0 {
                ui.label(RichText::new(tf!("{} 张图片不能合并，已跳过", "{} images cannot be merged and are skipped", m.skipped)).size(11.5).color(pal.faint));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(primary_button(pal, t!("粘贴", "paste"))).on_hover_text("⏎").clicked() {
                    paste = true;
                }
                if ui.button(t!("复制", "copy")).on_hover_text("⇧⏎").clicked() {
                    copy = true;
                }
                if ui.button(t!("取消", "cancel")).on_hover_text("Esc").clicked() {
                    close = true;
                }
                ui.label(RichText::new(t!("⏎ 粘贴 · ⇧⏎ 复制 · 合并结果会加入历史", "⏎ paste · ⇧⏎ copy · the result is added to the history")).size(11.5).color(pal.faint));
            });
        });
        if copy || paste {
            let m = self.merge.take().unwrap();
            let text = m.joined();
            self.copy_merged(ctx, text, paste && !copy, m.skipped);
        } else if close {
            self.merge = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with(n: u64) -> App {
        let mut a = App::new(Config::default(), Arc::default(), Arc::default());
        a.items = (1..=n)
            .map(|id| ItemMeta {
                id,
                kind: Kind::Text,
                preview: format!("item {id}"),
                chars: 6,
                lines: 1,
                bytes: 6,
                width: 0,
                height: 0,
                created: 0,
                pinned: false,
                source: None,
                hash: id,
                ocr: None,
                board: 0,
                note: None,
            })
            .collect();
        a
    }

    #[test]
    fn marks_and_ranges() {
        let mut a = app_with(6);
        a.selected = 0;
        a.toggle_mark(); // id 1
        a.selected = 2;
        a.toggle_visual(); // anchor on id 3
        a.selected = 4;
        a.update_visual();
        // ranges are added oldest first (the list is newest first)
        assert_eq!(a.marks.ids, vec![1, 5, 4, 3]);
        // moving back shrinks the range, the earlier mark stays
        a.selected = 3;
        a.update_visual();
        assert_eq!(a.marks.ids, vec![1, 4, 3]);
        a.toggle_visual(); // end the range, keep the marks
        assert!(!a.marks.visual());
        a.selected = 0;
        a.toggle_mark(); // unmark id 1
        assert_eq!(a.marks.ids, vec![4, 3]);
        a.selected = 5;
        a.mark_range_to(4); // shift-click
        assert_eq!(a.marks.ids, vec![4, 3, 6, 5]);
        a.clear_marks();
        assert!(a.marks.is_empty());
    }

    #[test]
    fn merge_separators() {
        let mut m = Merge::new(vec!["a".into(), "b".into(), "c".into()]);
        assert_eq!(m.joined(), "a\nb\nc");
        m.sep = Some(3);
        assert_eq!(m.joined(), "a, b, c");
        m.sep = None;
        m.custom = " | ".into();
        m.reverse = true;
        assert_eq!(m.joined(), "c | b | a");
        m.custom = r"\n---\n".into();
        m.reverse = false;
        assert_eq!(m.joined(), "a\n---\nb\n---\nc");
    }
}
