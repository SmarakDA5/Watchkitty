use iced::widget::svg::{self, Svg};
use iced::{Color, Length};

fn hex_str(c: Color) -> String {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn icon_svg<'a>(path_data: &str, color: Color, size: f32) -> Svg<'a> {
    let col = hex_str(color);
    let markup = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{path_data}</svg>"#
    );
    iced::widget::svg(svg::Handle::from_memory(markup.into_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
}

pub fn home<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(r#"<path d="M3 10.5L12 3l9 7.5"/><path d="M5 9.5V20h5v-6h4v6h5V9.5"/>"#, c, s)
}

pub fn shorts<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<rect x="6" y="3" width="12" height="18" rx="3"/><polygon points="10.5 9 15.5 12 10.5 15 10.5 9" fill="none"/>"#,
        c,
        s,
    )
}

pub fn search<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(r#"<circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.2" y2="16.2"/>"#, c, s)
}

pub fn player<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(r#"<polygon points="6 4 20 12 6 20 6 4"/>"#, c, s)
}

pub fn queue<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<line x1="3" y1="6" x2="15" y2="6"/><line x1="3" y1="12" x2="15" y2="12"/><line x1="3" y1="18" x2="11" y2="18"/><polygon points="16 14 21 17 16 20 16 14"/>"#,
        c,
        s,
    )
}

pub fn history<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><polyline points="3 3 3 8 8 8"/><polyline points="12 7 12 12 15.5 14"/>"#,
        c,
        s,
    )
}

pub fn saved<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(r#"<path d="M6 3h12a1 1 0 0 1 1 1v17l-7-4-7 4V4a1 1 0 0 1 1-1z"/>"#, c, s)
}

pub fn subscriptions<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<rect x="3" y="7" width="18" height="14" rx="2"/><line x1="6" y1="3" x2="18" y2="3"/><polygon points="10 11 15 14 10 17 10 11"/>"#,
        c,
        s,
    )
}

pub fn downloads<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<path d="M12 3v12"/><polyline points="7 10 12 15 17 10"/><path d="M4 19h16"/>"#,
        c,
        s,
    )
}

pub fn settings<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01A1.65 1.65 0 0 0 10 3.09V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.01a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>"#,
        c,
        s,
    )
}

pub fn mic<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0"/><line x1="12" y1="18" x2="12" y2="21"/><line x1="8" y1="21" x2="16" y2="21"/>"#,
        c,
        s,
    )
}

pub fn share<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<path d="M4 12v7a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-7"/><polyline points="16 6 12 2 8 6"/><line x1="12" y1="2" x2="12" y2="15"/>"#,
        c,
        s,
    )
}

pub fn thumb_up<'a>(c: Color, s: f32) -> Svg<'a> {
    icon_svg(
        r#"<path d="M14 9V5a3 3 0 0 0-3-3l-4 9v11h11.28a2 2 0 0 0 2-1.7l1.38-9a2 2 0 0 0-2-2.3H14z"/><path d="M7 22H4a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2h3"/>"#,
        c,
        s,
    )
}
