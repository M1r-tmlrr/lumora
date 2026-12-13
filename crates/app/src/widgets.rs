
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Image, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2,
    vec2,
};

use crate::theme::{self, FOG, HAZE, PAPER, R_IMAGE, size};

pub fn toggle(ui: &mut Ui, on: &mut bool, accent: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.1);
    let p = ui.painter();
    if *on {
        p.rect_filled(rect, CornerRadius::same(11), accent);
    } else {
        p.rect(rect, CornerRadius::same(11), Color32::TRANSPARENT, Stroke::new(1.5, HAZE), StrokeKind::Inside);
    }
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    let knob = if *on { Color32::from_rgb(0x14, 0x16, 0x1C) } else { FOG };
    p.circle_filled(pos2(x, rect.center().y), if *on { 7.0 } else { 6.0 }, knob);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let rtl = ui.layout().prefer_right_to_left();
        let ordered: Vec<_> = if rtl { options.iter().rev().collect() } else { options.iter().collect() };
        for (opt, label) in ordered {
            let selected = *value == *opt;
            let font = theme::med(13.0);
            let g = ui.painter().layout_no_wrap(label.to_string(), font, PAPER);
            let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(22.0, 14.0), Sense::click());
            let p = ui.painter();
            if selected {
                p.rect_filled(rect, CornerRadius::same(R_IMAGE), PAPER);
            } else if resp.hovered() {
                p.rect_filled(rect, CornerRadius::same(R_IMAGE), Color32::from_white_alpha(16));
            }
            let color = if selected { Color32::from_rgb(0x14, 0x16, 0x1C) } else { FOG };
            p.galley_with_override_text_color(rect.center() - g.size() / 2.0, g, color);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !selected {
                *value = *opt;
                changed = true;
            }
        }
    });
    changed
}

pub fn primary(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, true)
}

pub fn secondary(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, false)
}

fn button(ui: &mut Ui, label: &str, filled: bool) -> Response {
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::med(13.5), PAPER);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 34.0), Sense::click());
    let p = ui.painter();
    let r = CornerRadius::same(R_IMAGE);
    let text = if filled {
        p.rect_filled(rect, r, if resp.hovered() { Color32::WHITE } else { PAPER });
        Color32::from_rgb(0x14, 0x16, 0x1C)
    } else {
        let fill = if resp.hovered() { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(40) };
        p.rect(rect, r, fill, Stroke::new(1.0, Color32::from_white_alpha(60)), StrokeKind::Inside);
        PAPER
    };
    p.galley_with_override_text_color(rect.center() - g.size() / 2.0, g, text);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn grid_layout(available: f32, min_w: f32, gap: f32) -> (usize, f32) {
    let cols = (((available + gap) / (min_w + gap)).floor() as usize).max(1);
    let w = (available - gap * (cols as f32 - 1.0)) / cols as f32;
    (cols, w)
}

pub struct Tile<'a> {
    pub image: Option<Image<'a>>,
    pub title: &'a str,
    pub meta: String,
    pub action: Option<&'a str>,
    pub tag: Option<&'a str>,
    pub progress: Option<f32>,
    pub accent: Color32,
}

pub const TILE_TEXT_H: f32 = 46.0;

pub fn tile(ui: &mut Ui, width: f32, t: Tile) -> Response {
    let img_h = (width * 9.0 / 16.0).round();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, img_h + TILE_TEXT_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hovered = resp.hovered();
    let img_rect = Rect::from_min_size(rect.min, vec2(width, img_h));
    let r = CornerRadius::same(R_IMAGE);
    ui.painter().rect_filled(img_rect, r, Color32::from_white_alpha(10));
    if let Some(img) = t.image {
        img.corner_radius(r).show_loading_spinner(false).paint_at(ui, img_rect);
    }
    let p = ui.painter();
    if hovered {
        p.rect_stroke(img_rect, r, Stroke::new(1.5, PAPER), StrokeKind::Inside);
    }
    if let Some(prog) = t.progress {
        let bar = Rect::from_min_size(pos2(img_rect.left(), img_rect.bottom() + 4.0), vec2(width, 2.0));
        p.rect_filled(bar, CornerRadius::same(1), Color32::from_white_alpha(25));
        let mut fill = bar;
        fill.set_width(width * prog.clamp(0.0, 1.0));
        p.rect_filled(fill, CornerRadius::same(1), t.accent);
    }

    let y = img_rect.bottom() + 10.0;
    let tag_w = t.tag.map(|s| p.layout_no_wrap(s.to_string(), theme::med(11.5), HAZE).size().x + 8.0).unwrap_or(0.0);
    let title_font = theme::med(size::BODY);
    let title = elide(ui, t.title, &title_font, width - tag_w);
    let p = ui.painter();
    p.text(pos2(rect.left(), y), Align2::LEFT_TOP, title, title_font, PAPER);
    if let Some(tag) = t.tag {
        p.text(pos2(rect.right(), y + 2.0), Align2::RIGHT_TOP, tag, theme::med(11.5), HAZE);
    }
    p.text(pos2(rect.left(), y + 20.0), Align2::LEFT_TOP, &t.meta, theme::body(size::SMALL), FOG);
    if let (true, Some(action)) = (hovered, t.action) {
        p.text(pos2(rect.right(), y + 20.0), Align2::RIGHT_TOP, action, theme::med(size::SMALL), t.accent);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn elide(ui: &Ui, text: &str, font: &egui::FontId, max_w: f32) -> String {
    let fits = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), PAPER).size().x <= max_w;
    if fits(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        let s: String = chars[..n].iter().collect::<String>() + "…";
        if fits(&s) {
            return s;
        }
        n -= 1;
    }
    "…".into()
}

pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, value: &T, items: &[(T, &str)], font_size: f32, accent: Color32) -> Option<T> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        for (item, label) in items {
            let selected = value == item;
            let font = theme::med(font_size);
            let g = ui.painter().layout_no_wrap(label.to_string(), font, PAPER);
            let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(0.0, 10.0), Sense::click());
            let color = if selected || resp.hovered() { PAPER } else { FOG };
            let p = ui.painter();
            p.galley_with_override_text_color(rect.min, g, color);
            if selected {
                let line = Rect::from_min_size(pos2(rect.left(), rect.bottom() - 2.0), vec2(rect.width(), 2.0));
                p.rect_filled(line, CornerRadius::same(1), accent);
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !selected {
                picked = Some(*item);
            }
        }
    });
    picked
}

pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
    } else {
        format!("{:.0} MB", mb)
    }
}
