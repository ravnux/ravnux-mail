//! Colours and fonts of the RAVNUX design.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x0a, 0x0b, 0x0d);
pub const PANEL: Color32 = Color32::from_rgb(0x12, 0x14, 0x18);
pub const LINE: Color32 = Color32::from_rgb(0x1c, 0x1f, 0x25);
pub const RAISED: Color32 = Color32::from_rgb(0x21, 0x25, 0x2c);
pub const EMPTY: Color32 = Color32::from_rgb(0x17, 0x1a, 0x1f);
pub const TEXT: Color32 = Color32::from_rgb(0xf3, 0xf5, 0xf8);
pub const MUTED: Color32 = Color32::from_rgb(0xa0, 0xa8, 0xb5);
pub const FIELD: Color32 = Color32::from_rgb(0x5f, 0x69, 0x77);
pub const ACCENT: Color32 = Color32::from_rgb(0xff, 0x56, 0x30);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0xff, 0x8a, 0x6b);
pub const DARK: Color32 = Color32::from_rgb(0x14, 0x17, 0x1c);

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let fallback = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    f.font_data.insert("emoji".into(), Arc::new(FontData::from_static(include_bytes!("../../../assets/NotoColorEmoji.ttf"))));
    for (name, family, data) in [
        ("barlow", FontFamily::Proportional, &include_bytes!("../../../assets/Barlow-Regular.ttf")[..]),
        ("barlow-medium", FontFamily::Name("medium".into()), &include_bytes!("../../../assets/Barlow-Medium.ttf")[..]),
        ("barlow-bold", FontFamily::Name("bold".into()), &include_bytes!("../../../assets/Barlow-SemiBold.ttf")[..]),
    ] {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
        let mut list = vec![name.to_owned(), "emoji".into()];
        list.extend(fallback.iter().cloned());
        f.families.insert(family, list);
    }
    if let Some(l) = f.families.get_mut(&FontFamily::Monospace) {
        l.insert(1.min(l.len()), "emoji".into());
    }
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, regular(15.0));
        s.text_styles.insert(egui::TextStyle::Button, regular(15.0));
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(13.0, 9.0);
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.extreme_bg_color = PANEL;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = Color32::from_rgb(0x7a, 0x32, 0x20);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        for (w, fill) in [(&mut v.widgets.inactive, Color32::from_rgb(0x1b, 0x1e, 0x24)), (&mut v.widgets.hovered, Color32::from_rgb(0x2a, 0x2f, 0x38)), (&mut v.widgets.active, Color32::from_rgb(0x36, 0x3c, 0x47))] {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = 10.into();
            w.expansion = 0.0;
        }
        v.window_corner_radius = 14.into();
        v.menu_corner_radius = 14.into();
        v.window_stroke = Stroke::new(1.0, RAISED);
        v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(150) };
        s.spacing.menu_margin = 8.into();
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        // Visible frame for use with the keyboard.
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, FIELD);
    });
}
