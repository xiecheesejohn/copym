//! Opening buffers and moving between entries in the current filtered list.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::gui) enum Browse {
    Items,
    Images,
    Zoom,
}

/// A run of text items can span several lazy pages. Continue one page per
/// frame, without losing the current image or repeatedly scanning old rows.
pub(in crate::gui) struct PendingPage {
    source: u64,
    scanned: usize,
    kind: Browse,
}

fn neighbor(items: &[ItemMeta], from: usize, kind: Browse, dir: isize) -> Option<usize> {
    let matches = |i: &usize| kind == Browse::Items || items[*i].kind == Kind::Image;
    if dir < 0 { (0..from).rev().find(matches) } else { (from + 1..items.len()).find(matches) }
}

#[derive(Clone, Copy, PartialEq)]
enum Entry {
    Auto,
    Ocr,
    Browse,
}

pub(in crate::gui) fn empty_ocr(pending: bool, available: bool) -> &'static str {
    if !pending {
        t!("图中未识别到文字", "no text found in the image")
    } else if available {
        t!("正在识别图中文字…", "recognizing text…")
    } else {
        t!("未启用图片文字识别", "text recognition is off")
    }
}

impl App {
    pub(in crate::gui) fn focus_detail(&mut self, ctx: &egui::Context) {
        self.enter(ctx, Entry::Auto);
    }

    pub(in crate::gui) fn focus_ocr(&mut self, ctx: &egui::Context) {
        self.enter(ctx, Entry::Ocr);
    }

    /// Always ask the store. The list preview can be truncated or stale if
    /// recognition finished while the popup was open.
    fn read_ocr(&mut self) -> Result<Option<String>, ()> {
        let Some(m) = self.items.get(self.selected).filter(|m| m.kind == Kind::Image) else { return Err(()) };
        let id = m.id;
        let Some(Response::Ocr(ocr)) = self.req(&Request::GetOcr { id, access: OcrAccess::Popup }) else {
            self.notify(t!("无法读取图中文字", "cannot read image text"));
            return Err(());
        };
        let meta = &mut self.items[self.selected];
        let preview = ocr.as_ref().map(|s| s.chars().take(copym_core::store::OCR_VIEW_CHARS).collect());
        let mut changed = meta.ocr != preview;
        meta.ocr = preview;
        if let Some((cached_id, Detail::Image { ocr: cached, .. })) = &mut self.detail
            && *cached_id == id
            && *cached != ocr
        {
            changed |= cached.is_some();
            if !changed && self.dview.id == id {
                // Retain a drag made in the preview when its prefix is unchanged.
                self.dview.starts.clear();
                self.dview.total = 0;
            }
            cached.clone_from(&ocr);
        }
        if changed && self.dview.id == id {
            let focused = self.dview.focused;
            self.dview.reset(meta);
            self.dview.focused = focused;
        }
        Ok(ocr)
    }

    /// A pending image reached via [ or ] can finish while it has focus.
    pub(in crate::gui) fn poll_pending_ocr(&mut self, ctx: &egui::Context) {
        let dv = &mut self.dview;
        if !dv.focused
            || dv.target != DetailTarget::ImageOcr
            || !self.ocr_available
            || self.zoom.is_some()
            || !matches!(&self.detail, Some((id, Detail::Image { ocr: None, .. })) if *id == dv.id)
        {
            return;
        }
        let interval = Duration::from_secs(1);
        let elapsed = dv.ocr_polled.get_or_insert_with(Instant::now).elapsed();
        if elapsed >= interval {
            dv.ocr_polled = Some(Instant::now());
            let _ = self.read_ocr();
        }
        ctx.request_repaint_after(interval.checked_sub(elapsed).unwrap_or(interval));
    }

    pub(in crate::gui) fn copy_ocr(&mut self, ctx: &egui::Context) {
        let Ok(ocr) = self.read_ocr() else { return };
        match ocr {
            Some(text) if !text.trim().is_empty() => self.copy_buffer(ctx, text, None, false),
            _ => self.notify(empty_ocr(ocr.is_none(), self.ocr_available)),
        }
    }

    fn enter(&mut self, ctx: &egui::Context, entry: Entry) -> bool {
        let Some(m) = self.items.get(self.selected) else { return false };
        let id = m.id;
        let target = match m.kind {
            Kind::Text if entry == Entry::Ocr => return false,
            Kind::Text => DetailTarget::Text,
            Kind::Image => DetailTarget::ImageOcr,
        };
        if matches!(self.detail(ctx, id), Detail::Missing) {
            self.notify(t!("无法读取内容", "cannot read the content"));
            return false;
        }
        if target == DetailTarget::ImageOcr {
            let Ok(ocr) = self.read_ocr() else { return false };
            if ocr.as_deref().is_none_or(|s| s.trim().is_empty()) {
                match entry {
                    Entry::Auto => return self.open_zoom(ctx),
                    Entry::Ocr => {
                        self.notify(empty_ocr(ocr.is_none(), self.ocr_available));
                        return false;
                    }
                    Entry::Browse => {} // stay in detail even on a blank image
                }
            }
        }
        if self.dview.id != id || self.dview.target != target {
            self.dview = DetailView { id, target, ..Default::default() };
        }
        self.dview.focused = true;
        self.dview.follow = true;
        self.zoom = None;
        self.blur_search |= self.search_mode;
        self.search_mode = false;
        true
    }

    pub(in crate::gui) fn browse(&mut self, ctx: &egui::Context, kind: Browse, dir: isize) {
        self.pending_page = None;
        self.browse_from(ctx, self.selected, kind, dir);
    }

    pub(in crate::gui) fn resume_browse(&mut self, ctx: &egui::Context) {
        let Some(page) = self.pending_page.take() else { return };
        if self.items.get(self.selected).is_some_and(|m| m.id == page.source) {
            self.browse_from(ctx, page.scanned - 1, page.kind, 1);
        }
    }

    fn browse_from(&mut self, ctx: &egui::Context, from: usize, kind: Browse, dir: isize) {
        let Some(current) = self.items.get(self.selected) else { return };
        let Some(next) = neighbor(&self.items, from, kind, dir) else {
            if dir > 0 && self.next.is_some() {
                self.pending_page = Some(PendingPage { source: current.id, scanned: self.items.len(), kind });
                ctx.request_repaint();
            } else {
                self.notify(match (kind, dir > 0) {
                    (Browse::Items, true) => t!("已是最后一条", "last item"),
                    (Browse::Items, false) => t!("已是第一条", "first item"),
                    (_, true) => t!("已是最后一张图片", "last image"),
                    (_, false) => t!("已是第一张图片", "first image"),
                });
            }
            return;
        };
        let prev = std::mem::replace(&mut self.selected, next);
        let ok = if kind == Browse::Zoom { self.open_zoom(ctx) } else { self.enter(ctx, Entry::Browse) };
        if ok {
            self.scroll_to_selected = true;
            if kind == Browse::Zoom {
                self.dview.leave();
            }
        } else {
            self.selected = prev;
        }
        ctx.request_repaint();
    }

    pub(in crate::gui) fn image_position(&self) -> String {
        let mut n = 0;
        let mut total = 0;
        for (i, m) in self.items.iter().enumerate() {
            if m.kind == Kind::Image {
                total += 1;
                n += usize::from(i <= self.selected);
            }
        }
        let more = if self.next.is_some() { "+" } else { "" };
        tf!("图片 {n}/{total}{more}", "image {n}/{total}{more}")
    }
}
