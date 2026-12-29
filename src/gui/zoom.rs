//! Full-window image viewer (`z` / a click on an image): zoom with the
//! wheel, a pinch, `+` `-`, `0` fit, `1` actual size; pan by dragging or
//! `h` `j` `k` `l`; `q` / `Esc` closes.

use super::*;

const MIN_SCALE: f32 = 0.05;
const MAX_SCALE: f32 = 32.0;
const STEP: f32 = 1.25;
const PAN: f32 = 60.0;

pub(super) struct ImageZoom {
    tex: Option<TextureHandle>,
    /// Original size (the texture may be scaled down to the GPU limit).
    size: (u32, u32),
    /// Screen pixels per image pixel; None = fit the window.
    scale: Option<f32>,
    /// Image center relative to the view center.
    offset: Vec2,
}

impl App {
    /// Open the viewer on the selected item if it is an image.
    pub(super) fn open_zoom(&mut self, ctx: &egui::Context) -> bool {
        let Some(m) = self.items.get(self.selected) else { return false };
        if m.kind != Kind::Image {
            return false;
        }
        let id = m.id;
        let (tex, size) = match self.req(&Request::Get { id }) {
            Some(Response::Content(Some(Content::Image { png, .. }))) => match imgutil::decode_png(&png) {
                Some((w, h, rgba)) => {
                    let max = ctx.input(|i| i.max_texture_side).min(16384) as u32;
                    let (tw, th, rgba) = if w.max(h) > max { imgutil::thumbnail(w, h, &rgba, max) } else { (w, h, rgba) };
                    let img = egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], &rgba);
                    (Some(ctx.load_texture(format!("zoom-{id}"), img, TextureOptions::LINEAR)), (w, h))
                }
                None => (None, (0, 0)),
            },
            _ => (None, (0, 0)),
        };
        if tex.is_none() {
            self.notify(t!("无法读取图片", "cannot read the image"));
            return false;
        }
        self.pending_page = None;
        self.zoom = Some(ImageZoom { tex, size, scale: None, offset: Vec2::ZERO });
        self.search_mode = false;
        true
    }

    #[cfg(test)]
    pub(super) fn zoom_test(&mut self, ctx: &egui::Context, w: u32, h: u32, scale: Option<f32>) {
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 160, 255]).collect();
        let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        self.zoom = Some(ImageZoom { tex: Some(ctx.load_texture("zoom-test", img, TextureOptions::LINEAR)), size: (w, h), scale, offset: Vec2::ZERO });
    }

    /// Keys of the viewer; it owns the keyboard while open.
    pub(super) fn zoom_keys(&mut self, ctx: &egui::Context) {
        let Some(z) = &mut self.zoom else { return };
        let view = ctx.content_rect();
        let fit = fit_scale(z.size, view);
        let mut close = false;
        let mut page = None;
        let mut ocr = None;
        let mut factor = 1.0;
        let mut pan = Vec2::ZERO;
        ctx.input_mut(|i| {
            close = i.consume_key(Modifiers::NONE, Key::Escape);
            for (m, k, dir) in [
                (Modifiers::ALT, Key::ArrowUp, -1), (Modifiers::ALT, Key::ArrowDown, 1),
                (Modifiers::CTRL, Key::PageUp, -1), (Modifiers::CTRL, Key::PageDown, 1),
                (Modifiers::NONE, Key::PageUp, -1), (Modifiers::NONE, Key::PageDown, 1),
            ] {
                if i.consume_key(m, k) {
                    page = Some((Browse::Zoom, dir));
                }
            }
            for e in &i.events {
                if let egui::Event::Text(t) = e {
                    for c in t.chars() {
                        match c {
                            'q' => close = true,
                            '?' => self.help = true,
                            't' | 'T' => ocr = Some(c),
                            '[' => page = Some((Browse::Zoom, -1)),
                            ']' => page = Some((Browse::Zoom, 1)),
                            'J' => page = Some((Browse::Items, 1)),
                            'K' => page = Some((Browse::Items, -1)),
                            '+' | '=' => factor *= STEP,
                            '-' | '_' => factor /= STEP,
                            '0' => {
                                z.scale = None;
                                z.offset = Vec2::ZERO;
                            }
                            '1' => {
                                z.scale = Some(1.0);
                                z.offset = Vec2::ZERO;
                            }
                            'h' => pan.x += PAN,
                            'l' => pan.x -= PAN,
                            'k' => pan.y += PAN,
                            'j' => pan.y -= PAN,
                            _ => {}
                        }
                    }
                }
            }
            i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
            for (k, d) in [(Key::ArrowLeft, Vec2::new(PAN, 0.0)), (Key::ArrowRight, Vec2::new(-PAN, 0.0)), (Key::ArrowUp, Vec2::new(0.0, PAN)), (Key::ArrowDown, Vec2::new(0.0, -PAN))] {
                if i.consume_key(Modifiers::NONE, k) {
                    pan += d;
                }
            }
            if i.consume_key(Modifiers::COMMAND, Key::Plus) || i.consume_key(Modifiers::COMMAND, Key::Equals) {
                factor *= STEP;
            }
            if i.consume_key(Modifiers::COMMAND, Key::Minus) {
                factor /= STEP;
            }
            if i.consume_key(Modifiers::COMMAND, Key::Num0) {
                z.scale = None;
                z.offset = Vec2::ZERO;
            }
            // the list must not see Enter / Tab etc. while the viewer is open
            i.events.retain(|e| !matches!(e, egui::Event::Key { pressed: true, .. }));
        });
        if close {
            self.zoom = None;
            self.pending_page = None;
            return;
        }
        if let Some(c) = ocr {
            self.pending_page = None;
            if c == 't' { self.focus_ocr(ctx); } else { self.copy_ocr(ctx); }
            return;
        }
        if let Some((kind, dir)) = page {
            self.browse(ctx, kind, dir);
            return;
        }
        if factor != 1.0 {
            let s = z.scale.unwrap_or(fit);
            let to = (s * factor).clamp(MIN_SCALE, MAX_SCALE);
            z.offset *= to / s;
            z.scale = Some(to);
        }
        z.offset += pan;
    }

    pub(super) fn zoom_view(&mut self, ctx: &egui::Context, pal: &Palette) {
        let position = self.image_position();
        let Some(z) = &mut self.zoom else { return };
        let Some(tex) = z.tex.clone() else { return };
        let view = ctx.content_rect();
        let mut close = false;
        egui::Area::new(egui::Id::unique("zoom")).order(egui::Order::Foreground).fixed_pos(view.min).show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(view.size(), Sense::click_and_drag());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 0, if pal.dark { Color32::from_black_alpha(235) } else { Color32::from_rgba_unmultiplied(20, 20, 20, 225) });

            let fit = fit_scale(z.size, rect);
            let mut s = z.scale.unwrap_or(fit);
            // wheel / pinch: zoom around the pointer
            let (scroll, pinch, hover) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            let factor = pinch * (scroll.y * 0.0025).exp();
            if resp.hovered() && (factor - 1.0).abs() > 1e-4 {
                let to = (s * factor).clamp(MIN_SCALE, MAX_SCALE);
                if let Some(pos) = hover {
                    let rel = pos - rect.center() - z.offset;
                    z.offset += rel - rel * (to / s);
                } else {
                    z.offset *= to / s;
                }
                s = to;
                z.scale = Some(s);
            }
            if resp.dragged() {
                z.offset += resp.drag_delta();
            }
            if resp.double_clicked() {
                // toggle fit / enlarged, around the click
                let to = if z.scale.is_none() { 1.0f32.max(fit * 2.0).min(MAX_SCALE) } else { fit };
                if let Some(pos) = resp.interact_pointer_pos() {
                    let rel = pos - rect.center() - z.offset;
                    z.offset += rel - rel * (to / s);
                }
                s = to;
                if z.scale.is_none() {
                    z.scale = Some(to);
                } else {
                    z.scale = None;
                    z.offset = Vec2::ZERO;
                }
            } else if resp.clicked_by(egui::PointerButton::Secondary) {
                close = true;
            }
            let size = Vec2::new(z.size.0 as f32, z.size.1 as f32) * s;
            // keep at least part of the image in view
            let lim = (size + rect.size()) / 2.0 - Vec2::splat(40.0);
            z.offset = z.offset.clamp(-lim.max(Vec2::ZERO), lim.max(Vec2::ZERO));
            let img = Rect::from_center_size(rect.center() + z.offset, size);
            paint_checker(&p, img.intersect(rect), pal);
            p.image(tex.id(), img, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

            // status: size, zoom and the keys
            let text = format!(
                "{position}  ·  {}×{}  ·  {:.0}%  ·  {}",
                z.size.0,
                z.size.1,
                s * 100.0,
                t!("[ ] 翻图 · t 看文字 · T 复制 · +/- 缩放 · hjkl 移动 · 0 适应 · 1 原图 · q 关闭", "[ ] images · t OCR · T copy · +/- zoom · hjkl pan · 0 fit · 1 actual · q close")
            );
            let g = elided(&p, &text, FontId::proportional(12.0), Color32::from_gray(225), rect.width() - 32.0);
            let bar = Rect::from_center_size(Pos2::new(rect.center().x, rect.bottom() - 22.0), g.size() + Vec2::new(20.0, 10.0));
            p.rect_filled(bar, 6, Color32::from_black_alpha(170));
            p.galley(bar.min + Vec2::new(10.0, 5.0), g, Color32::from_gray(225));
        });
        if close {
            self.zoom = None;
            self.pending_page = None;
        }
    }
}

/// Scale that fits the whole image in the view (never above 1:1).
fn fit_scale(size: (u32, u32), view: Rect) -> f32 {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    ((view.width() - 40.0) / w).min((view.height() - 60.0) / h).clamp(MIN_SCALE, 1.0)
}
