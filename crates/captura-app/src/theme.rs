//! Colors and egui style that match the old CSS (app.css variables).

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};

pub fn hex(s: &str) -> Option<Color32> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 { return None; }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}
fn c(n: u32) -> Color32 { Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8) }

pub const ACCENTS: [&str; 8] = ["#7c8cff", "#4f9dff", "#22b8cf", "#2fbf71", "#f5b041", "#ff7a45", "#ff4f7b", "#b07cff"];

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32, pub bg2: Color32, pub panel: Color32, pub panel2: Color32, pub line: Color32, pub line2: Color32,
    pub text: Color32, pub text2: Color32, pub text3: Color32, pub tile: Color32,
    pub accent: Color32, pub accent2: Color32, pub accent_ink: Color32,
    pub star: Color32, pub danger: Color32,
}

fn rgb_to_hsl(col: Color32) -> (f32, f32, f32) {
    let (r, g, b) = (col.r() as f32 / 255.0, col.g() as f32 / 255.0, col.b() as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((mx + mn) / 2.0, mx - mn);
    if d == 0.0 { return (0.0, 0.0, l); }
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r { (g - b) / d + if g < b { 6.0 } else { 0.0 } } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h * 60.0, s, l)
}
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Color32 {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| { let k = (n + h / 30.0) % 12.0; l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0) };
    Color32::from_rgb((f(0.0) * 255.0).round() as u8, (f(8.0) * 255.0).round() as u8, (f(4.0) * 255.0).round() as u8)
}

impl Palette {
    /// `theme`: "dark" | "light" | "system"; `accent`: "#rrggbb" or empty for the theme default.
    pub fn new(dark: bool, accent: Option<Color32>) -> Palette {
        let (acc, acc2, ink) = match accent {
            Some(a) => { let (h, s, l) = rgb_to_hsl(a); (a, hsl_to_rgb((h + 35.0) % 360.0, s, l), if l > 0.62 { c(0x0b0d1a) } else { Color32::WHITE }) }
            None if dark => (c(0x7c8cff), c(0xb48cff), c(0x0b0d1a)),
            None => (c(0x4f5bea), c(0x8a4fea), Color32::WHITE),
        };
        if dark {
            Palette { dark, bg: c(0x0e0f13), bg2: c(0x14161c), panel: c(0x171a21), panel2: c(0x1d2029), line: c(0x262a35), line2: c(0x323745),
                text: c(0xe9ebf2), text2: c(0xa4a9b8), text3: c(0x6d7384), tile: c(0x1a1d25), accent: acc, accent2: acc2, accent_ink: ink, star: c(0xffc94d), danger: c(0xff6b7a) }
        } else {
            Palette { dark, bg: c(0xf6f7fb), bg2: c(0xeef0f6), panel: c(0xffffff), panel2: c(0xf3f4f9), line: c(0xe2e5ee), line2: c(0xd3d7e3),
                text: c(0x171923), text2: c(0x555c6e), text3: c(0x8a90a0), tile: c(0xe7e9f1), accent: acc, accent2: acc2, accent_ink: ink, star: c(0xffc94d), danger: c(0xff6b7a) }
        }
    }
    pub fn hover(&self) -> Color32 { if self.dark { Color32::from_white_alpha(15) } else { Color32::from_rgba_unmultiplied(20, 30, 60, 15) } }
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.bg2;
    v.faint_bg_color = p.panel2;
    v.window_stroke = Stroke::new(1.0, p.line2);
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent.linear_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    let r = CornerRadius::same(10);
    // `.input`: panel background, line border, accent border on focus
    v.text_edit_bg_color = Some(p.panel);
    for (w, fill) in [(&mut v.widgets.inactive, p.panel2), (&mut v.widgets.hovered, p.line), (&mut v.widgets.active, p.line2), (&mut v.widgets.open, p.panel2)] {
        w.bg_fill = fill; w.weak_bg_fill = fill; w.corner_radius = r;
        w.bg_stroke = Stroke::new(1.0, p.line);
        w.fg_stroke = Stroke::new(1.0, p.text);
    }
    v.widgets.noninteractive.bg_fill = p.panel;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text2);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(12);
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(if p.dark { 150 } else { 50 }) };
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.slider_width = 160.0;
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.combo_height = 320.0;
        s.interaction.tooltip_delay = 0.4;
        // thin always-visible scrollbar like the old web UI (12 px gutter, 6 px pill)
        let mut sc = egui::style::ScrollStyle::solid();
        sc.bar_width = 12.0; sc.bar_inner_margin = 3.0; sc.bar_outer_margin = 0.0; sc.handle_min_length = 32.0;
        sc.dormant_background_opacity = 0.0; sc.active_background_opacity = 0.0; sc.interact_background_opacity = 0.0;
        sc.foreground_color = false;
        s.spacing.scroll = sc;
    });
}

/// Semibold face used for titles, brand and section headings.
pub fn semi(size: f32) -> egui::FontId { egui::FontId::new(size, FontFamily::Name("semibold".into())) }

/// Segoe UI (Latin, Cyrillic) plus a CJK font from the system, loaded at run time
/// (nothing bundled, so no font licence ends up in the binary).
pub fn install_fonts(ctx: &egui::Context) {
    let dir = std::path::Path::new("C:\\Windows\\Fonts");
    let mut fonts = FontDefinitions::default();
    let mut added = vec![];
    for (name, files) in [
        ("segoe", &["segoeui.ttf"][..]),
        ("cjk", &["msyh.ttc", "msyh.ttf", "simsun.ttc", "YuGothR.ttc", "malgun.ttf"][..]),
        ("symbols", &["seguisym.ttf"][..]),
        ("emoji", &["seguiemj.ttf"][..]),
    ] {
        if let Some(bytes) = files.iter().find_map(|f| std::fs::read(dir.join(f)).ok()) {
            fonts.font_data.insert(name.into(), std::sync::Arc::new(FontData::from_owned(bytes)));
            added.push(name.to_string());
        }
    }
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = fonts.families.entry(fam).or_default();
        for (i, n) in added.iter().enumerate() { list.insert(i, n.clone()); }
    }
    // Segoe UI Semibold for headings (the old UI used weight 600); falls back to the regular face
    let mut semi = added.clone();
    if let Ok(b) = std::fs::read(dir.join("seguisb.ttf")) {
        fonts.font_data.insert("segoe_sb".into(), std::sync::Arc::new(FontData::from_owned(b)));
        semi.retain(|n| n != "segoe");
        semi.insert(0, "segoe_sb".into());
        semi.insert(1, "segoe".into());
    }
    fonts.families.insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(fonts);
}
