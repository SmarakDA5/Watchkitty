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

/// Retro Watchkitty palette sampled directly from the Kitty app icon:
/// terracotta frame (#AB503E), mint-sage screen (#7CBBB3 / #64AC94),
/// charcoal-pine silhouette (#151B19 / #293430), cream dot (#C3B8A4 / #EFE7D8), espresso ink (#4C2C1D).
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
    pub frame: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
}

impl PaletteTokens {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg: Color::from_rgb(0.082, 0.106, 0.098),               // #151B19 deep warm charcoal-pine
                surface: Color::from_rgb(0.118, 0.149, 0.137),          // #1E2623 dark sage-slate
                surface_elevated: Color::from_rgb(0.161, 0.204, 0.188), // #293430 cat-shadow card
                surface_hover: Color::from_rgb(0.208, 0.263, 0.243),    // #35433E
                border: Color::from_rgb(0.369, 0.220, 0.180),           // #5E382E muted terracotta
                text_primary: Color::from_rgb(0.937, 0.906, 0.847),     // #EFE7D8 warm cream parchment
                text_secondary: Color::from_rgb(0.765, 0.722, 0.643),   // #C3B8A4 icon cream dot
                text_muted: Color::from_rgb(0.561, 0.620, 0.588),       // #8F9E96 muted sage
                accent: Color::from_rgb(0.486, 0.733, 0.702),           // #7CBBB3 icon mint-sage
                accent_hover: Color::from_rgb(0.392, 0.675, 0.580),     // #64AC94 deeper mint
                accent_text: Color::from_rgb(0.082, 0.106, 0.098),      // #151B19
                frame: Color::from_rgb(0.671, 0.314, 0.243),            // #AB503E icon terracotta
                danger: Color::from_rgb(0.788, 0.322, 0.247),           // #C9523F retro rust-red
                success: Color::from_rgb(0.392, 0.675, 0.580),          // #64AC94 icon mint-green
                warning: Color::from_rgb(0.851, 0.627, 0.357),          // #D9A05B retro ochre
            },
            ThemeMode::Light => Self {
                bg: Color::from_rgb(0.929, 0.898, 0.835),               // #EDE5D5 warm vintage paper
                surface: Color::from_rgb(0.969, 0.945, 0.898),          // #F7F1E5 cream card
                surface_elevated: Color::from_rgb(0.886, 0.843, 0.765), // #E2D7C3 cream dot tint
                surface_hover: Color::from_rgb(0.839, 0.788, 0.690),    // #D6C9B0
                border: Color::from_rgb(0.671, 0.314, 0.243),           // #AB503E icon terracotta
                text_primary: Color::from_rgb(0.169, 0.114, 0.086),     // #2B1D16 espresso ink
                text_secondary: Color::from_rgb(0.298, 0.173, 0.114),   // #4C2C1D icon "Kitty" ink
                text_muted: Color::from_rgb(0.431, 0.353, 0.306),       // #6E5A4E warm sepia
                accent: Color::from_rgb(0.671, 0.314, 0.243),           // #AB503E icon terracotta
                accent_hover: Color::from_rgb(0.557, 0.243, 0.180),     // #8E3E2E
                accent_text: Color::from_rgb(0.969, 0.945, 0.898),      // #F7F1E5
                frame: Color::from_rgb(0.671, 0.314, 0.243),            // #AB503E
                danger: Color::from_rgb(0.659, 0.196, 0.149),           // #A83226
                success: Color::from_rgb(0.231, 0.478, 0.412),          // #3B7A69
                warning: Color::from_rgb(0.722, 0.471, 0.165),          // #B8782A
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
                color: if active { t.frame } else { Color::TRANSPARENT },
                width: if active { 1.5 } else { 0.0 },
                radius: Radius::from(6.0),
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
