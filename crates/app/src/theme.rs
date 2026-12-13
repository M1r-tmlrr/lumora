
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter, Pos2,
    Rect, Stroke, TextStyle, TextureHandle, TextureOptions, pos2,
};

pub const DUSK: Color32 = Color32::from_rgb(0x1B, 0x1F, 0x29);
pub const PAPER: Color32 = Color32::from_rgb(0xEE, 0xF0, 0xF3);
pub const FOG: Color32 = Color32::from_rgb(0xA6, 0xAC, 0xB8);
pub const HAZE: Color32 = Color32::from_rgb(0x6E, 0x75, 0x83);
pub const HORIZON: Color32 = Color32::from_rgb(0xFF, 0xB8, 0x6B);
pub const ALERT: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x80);

pub const R_IMAGE: u8 = 4;

pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

pub mod size {
    pub const SMALL: f32 = 12.5;
    pub const BODY: f32 = 14.0;
    pub const LEAD: f32 = 17.0;
    pub const TITLE: f32 = 24.0;
    pub const HERO: f32 = 44.0;
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn med(size: f32) -> FontId {
    FontId::new(size, medium())
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, display())
}

macro_rules! font {
    ($name:literal) => {
        include_bytes!(concat!("../assets/fonts/", $name)).as_slice()
    };
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &'static [u8]); 6] = [
        ("b400", font!("bricolage-latin-400.ttf")),
        ("b400x", font!("bricolage-latin-ext-400.ttf")),
        ("b500", font!("bricolage-latin-500.ttf")),
        ("b500x", font!("bricolage-latin-ext-500.ttf")),
        ("b700", font!("bricolage-latin-700.ttf")),
        ("b700x", font!("bricolage-latin-ext-700.ttf")),
    ];
    for (name, bytes) in faces {
        fonts.font_data.insert(name.into(), FontData::from_static(bytes).into());
    }
    let mut fallback: Vec<String> = Vec::new();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), FontData::from_owned(bytes).into());
        fallback.push("segoe".into());
    }
    fallback.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());

    let family = |a: &str, b: &str| {
        let mut v = vec![a.to_string(), b.to_string()];
        v.extend(fallback.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, family("b400", "b400x"));
    fonts.families.insert(medium(), family("b500", "b500x"));
    fonts.families.insert(display(), family("b700", "b700x"));
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Body, body(size::BODY));
        style.text_styles.insert(TextStyle::Button, med(size::BODY));
        style.text_styles.insert(TextStyle::Small, body(size::SMALL));
        style.text_styles.insert(TextStyle::Heading, bold(size::TITLE));
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.interact_size.y = 32.0;
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.floating = true;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.override_text_color = Some(PAPER);
        v.panel_fill = DUSK;
        v.window_fill = Color32::from_rgb(0x22, 0x26, 0x30);
        v.window_stroke = Stroke::new(1.0, Color32::from_white_alpha(18));
        v.window_corner_radius = CornerRadius::same(6);
        v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
        v.popup_shadow = v.window_shadow;
        v.menu_corner_radius = CornerRadius::same(6);
        v.extreme_bg_color = Color32::from_black_alpha(90);
        v.selection.bg_fill = Color32::from_white_alpha(40);
        v.selection.stroke = Stroke::new(1.0, PAPER);
        v.hyperlink_color = PAPER;

        let r = CornerRadius::same(R_IMAGE);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(16));
        w.noninteractive.fg_stroke = Stroke::new(1.0, FOG);
        for (state, fill) in [
            (&mut w.inactive, Color32::TRANSPARENT),
            (&mut w.hovered, Color32::from_white_alpha(14)),
            (&mut w.active, Color32::from_white_alpha(24)),
            (&mut w.open, Color32::from_white_alpha(14)),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.corner_radius = r;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, PAPER);
            state.expansion = 0.0;
        }
    });
}

pub struct Ambient {
    pub key: String,
    pub texture: TextureHandle,
    pub accent: Color32,
    aspect: f32,
}

impl Ambient {
    pub fn from_image(ctx: &egui::Context, key: &str, path: &std::path::Path) -> Option<Self> {
        let img = image::open(path).ok()?.to_rgb8();
        let aspect = img.width() as f32 / img.height().max(1) as f32;
        let small = image::imageops::resize(&img, 48, 27, image::imageops::FilterType::Triangle);
        let tiny = image::imageops::resize(&small, 24, 14, image::imageops::FilterType::Triangle);
        let blurred = image::imageops::resize(
            &image::imageops::blur(&tiny, 1.6),
            48,
            27,
            image::imageops::FilterType::CatmullRom,
        );

        let mut pixels = Vec::with_capacity(48 * 27);
        for p in blurred.pixels() {
            let [r, g, b] = p.0.map(|c| c as f32 / 255.0);
            let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let mix = |c: f32| ((c * 0.75 + l * 0.25) * 0.34 * 255.0).round() as u8;
            pixels.push(Color32::from_rgb(mix(r), mix(g), mix(b)));
        }
        let color = ColorImage::new([48, 27], pixels);
        let texture = ctx.load_texture(format!("ambient-{key}"), color, TextureOptions::LINEAR);
        Some(Self { key: key.to_string(), texture, accent: dominant(&small).unwrap_or(HORIZON), aspect })
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let uv = cover_uv(self.aspect, rect.aspect_ratio());
        painter.image(self.texture.id(), rect, uv, Color32::WHITE);
    }
}

pub fn cover_uv(img: f32, target: f32) -> Rect {
    if img > target {
        let w = target / img;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = img / target;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

fn dominant(img: &image::RgbImage) -> Option<Color32> {
    let (mut x, mut y, mut weight) = (0.0f32, 0.0f32, 0.0f32);
    for p in img.pixels() {
        let [r, g, b] = p.0.map(|c| c as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
        if sat < 0.25 || max < 0.2 {
            continue;
        }
        let hue = hue_of(r, g, b, max, min);
        let w = sat * max;
        x += hue.cos() * w;
        y += hue.sin() * w;
        weight += w;
    }
    if weight < 2.0 {
        return None;
    }
    let hue = y.atan2(x).rem_euclid(std::f32::consts::TAU);
    Some(hsv(hue, 0.5, 1.0))
}

fn hue_of(r: f32, g: f32, b: f32, max: f32, min: f32) -> f32 {
    let d = max - min;
    if d == 0.0 {
        return 0.0;
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h / 6.0 * std::f32::consts::TAU
}

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let h6 = h / std::f32::consts::TAU * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h6.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h6 as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |u: f32| ((u + m) * 255.0).round() as u8;
    Color32::from_rgb(to(r), to(g), to(b))
}

pub fn vertical_fade(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    let i = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(Pos2::new(rect.left(), rect.bottom()), bottom);
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i, i + 2, i + 3);
    painter.add(mesh);
}
