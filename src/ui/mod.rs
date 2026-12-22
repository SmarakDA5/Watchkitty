pub mod channel;
pub mod home;
pub mod messages;
pub mod player;
pub mod search;
pub mod settings;

use crate::models::ThemeMode;
use iced::border::Radius;
use iced::widget::{button, container, text, Container, Text};
use iced::{Border, Color, Element, Theme};

/// Clean, original palette (Slate + Teal/Amber accents) intentionally distinct from YouTube's red/black clone.
#[derive(Debug, Clone, Copy)]
pub struct PaletteTokens {
    pub bg: Color,
    pub surface: Color,
    pub surface_elevated: Color,
    pub surface_hover: Color,
    pub border: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_text: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
}

impl PaletteTokens {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg: Color::from_rgb(0.055, 0.067, 0.086),              // #0E1116 deep slate
                surface: Color::from_rgb(0.086, 0.106, 0.133),         // #161B22
                surface_elevated: Color::from_rgb(0.118, 0.141, 0.18), // #1E242E
                surface_hover: Color::from_rgb(0.153, 0.184, 0.235),   // #272F3C
                border: Color::from_rgb(0.188, 0.224, 0.278),          // #303947
                text_primary: Color::from_rgb(0.925, 0.945, 0.969),    // #ECF1F7
                text_secondary: Color::from_rgb(0.678, 0.729, 0.796),  // #ADBACC
                text_muted: Color::from_rgb(0.478, 0.533, 0.612),      // #7A889C
                accent: Color::from_rgb(0.176, 0.729, 0.659),          // #2DBAA8 crisp teal
                accent_hover: Color::from_rgb(0.243, 0.808, 0.737),
                accent_text: Color::from_rgb(0.04, 0.09, 0.09),
                danger: Color::from_rgb(0.898, 0.349, 0.349),
                success: Color::from_rgb(0.255, 0.776, 0.49),
                warning: Color::from_rgb(0.945, 0.722, 0.243),
            },
            ThemeMode::Light => Self {
                bg: Color::from_rgb(0.961, 0.969, 0.980),              // #F5F7FA crisp paper
                surface: Color::from_rgb(1.0, 1.0, 1.0),               // #FFFFFF
                surface_elevated: Color::from_rgb(0.933, 0.949, 0.969),// #EEF2F7
                surface_hover: Color::from_rgb(0.894, 0.918, 0.949),
                border: Color::from_rgb(0.824, 0.855, 0.898),          // #D2DAE5
                text_primary: Color::from_rgb(0.094, 0.118, 0.153),    // #181E27
                text_secondary: Color::from_rgb(0.322, 0.376, 0.451),
                text_muted: Color::from_rgb(0.475, 0.525, 0.600),
                accent: Color::from_rgb(0.067, 0.545, 0.490),          // #118B7D deep teal
                accent_hover: Color::from_rgb(0.090, 0.635, 0.573),
                accent_text: Color::WHITE,
                danger: Color::from_rgb(0.824, 0.220, 0.220),
                success: Color::from_rgb(0.118, 0.616, 0.349),
                warning: Color::from_rgb(0.812, 0.553, 0.055),
            },
        }
    }
}

pub fn iced_theme(mode: ThemeMode) -> Theme {
    let t = PaletteTokens::for_mode(mode);
    let palette = iced::theme::Palette {
        background: t.bg,
        text: t.text_primary,
        primary: t.accent,
        success: t.success,
        warning: t.warning,
        danger: t.danger,
    };
    let name = match mode {
        ThemeMode::Dark => "Watchkitty Dark",
        ThemeMode::Light => "Watchkitty Light",
    };
    Theme::custom(name.to_string(), palette)
}

pub fn card_style(mode: ThemeMode) -> impl Fn(&Theme) -> container::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme| container::Style {
        background: Some(t.surface.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: Radius::from(10.0),
        },
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

pub fn elevated_style(mode: ThemeMode) -> impl Fn(&Theme) -> container::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme| container::Style {
        background: Some(t.surface_elevated.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: Radius::from(8.0),
        },
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

pub fn sidebar_style(mode: ThemeMode) -> impl Fn(&Theme) -> container::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme| container::Style {
        background: Some(t.surface.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: Radius::from(0.0),
        },
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

pub fn primary_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => t.accent_hover,
            button::Status::Disabled => t.surface_elevated,
            button::Status::Active => t.accent,
        };
        let tc = match status {
            button::Status::Disabled => t.text_muted,
            _ => t.accent_text,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: tc,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn ghost_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered => Some(t.surface_hover.into()),
            button::Status::Pressed => Some(t.surface_elevated.into()),
            _ => Some(Color::TRANSPARENT.into()),
        };
        button::Style {
            background: bg,
            text_color: match status {
                button::Status::Disabled => t.text_muted,
                _ => t.text_primary,
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn nav_button_style(
    mode: ThemeMode,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = if active {
            t.surface_elevated
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            t.surface_hover
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active { t.accent } else { t.text_primary },
            border: Border {
                color: if active { t.accent } else { Color::TRANSPARENT },
                width: if active { 1.0 } else { 0.0 },
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn toggle_button_style(
    mode: ThemeMode,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        if active {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => t.accent_hover,
                button::Status::Disabled => t.surface_elevated,
                button::Status::Active => t.accent,
            };
            let tc = match status {
                button::Status::Disabled => t.text_muted,
                _ => t.accent_text,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: tc,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: Radius::from(8.0),
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => t.surface_hover,
                _ => t.surface,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: match status {
                    button::Status::Disabled => t.text_muted,
                    _ => t.text_primary,
                },
                border: Border {
                    color: t.border,
                    width: 1.0,
                    radius: Radius::from(8.0),
                },
                ..Default::default()
            }
        }
    }
}

pub fn danger_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => t.danger,
            _ => t.surface_elevated,
        };
        let tc = match status {
            button::Status::Hovered | button::Status::Pressed => Color::WHITE,
            _ => t.danger,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: tc,
            border: Border {
                color: t.danger,
                width: 1.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn outline_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => t.surface_hover,
            _ => t.surface,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: match status {
                button::Status::Disabled => t.text_muted,
                _ => t.text_primary,
            },
            border: Border {
                color: t.border,
                width: 1.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn badge<'a, M: 'a>(label: String, mode: ThemeMode) -> Container<'a, M> {
    let t = PaletteTokens::for_mode(mode);
    container(text(label).size(11).color(t.text_primary))
        .padding([2, 7])
        .style(move |_| container::Style {
            background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.72).into()),
            border: Border {
                radius: Radius::from(4.0),
                ..Default::default()
            },
            text_color: Some(Color::WHITE),
            ..Default::default()
        })
}

pub fn muted_text<'a>(content: impl Into<String>, mode: ThemeMode, size: f32) -> Text<'a> {
    let t = PaletteTokens::for_mode(mode);
    text(content.into()).size(size).color(t.text_secondary)
}

pub fn truncate_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn thumbnail_box<'a, M: 'a>(
    handle: Option<iced::widget::image::Handle>,
    duration: &str,
    width: f32,
    height: f32,
    mode: ThemeMode,
) -> Element<'a, M> {
    let t = PaletteTokens::for_mode(mode);
    let media: Element<'a, M> = if let Some(h) = handle {
        iced::widget::image(h)
            .width(width)
            .height(height)
            .content_fit(iced::ContentFit::Cover)
            .into()
    } else {
        container(text("VIDEO").size(11).color(t.text_muted))
            .width(width)
            .height(height)
            .center_x(width)
            .center_y(height)
            .style(move |_| container::Style {
                background: Some(t.surface_elevated.into()),
                border: Border {
                    radius: Radius::from(6.0),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    };

    if duration.is_empty() {
        media
    } else {
        let overlay = container(badge(duration.to_string(), mode))
            .width(width)
            .height(height)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(6);
        iced::widget::stack![media, overlay].into()
    }
}
