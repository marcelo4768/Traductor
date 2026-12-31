// Paleta, estilos e iconos tomados de ClassicNotes (theme_ui.rs) para mantener
// exactamente la misma línea visual.
use iced::mouse;
use iced::widget::{button, canvas, container, text_editor};
use iced::{Background, Border, Color, Element, Point, Rectangle, Renderer, Size, Theme};

pub const BG_GENERAL: Color = Color::from_rgb(0x1a as f32 / 255.0, 0x1e as f32 / 255.0, 0x26 as f32 / 255.0);

pub const BORDER_SUBTLE: Color = Color::from_rgb(0x2c as f32 / 255.0, 0x33 as f32 / 255.0, 0x3f as f32 / 255.0);
pub const BORDER_SELECTED: Color = Color::from_rgb(0x8a as f32 / 255.0, 0x8f as f32 / 255.0, 0x98 as f32 / 255.0);

pub const BUBBLE_BORDER: Color = BORDER_SUBTLE;
pub const BUBBLE_FOCUS: Color = Color::WHITE;

/// Fondo oscuro sutil de los botones circulares y cápsulas (ClassicNotes).
pub const BTN_BG: Color = Color::from_rgb(0x24 as f32 / 255.0, 0x2a as f32 / 255.0, 0x34 as f32 / 255.0);
pub const BTN_BG_HOVER: Color =
    Color::from_rgb(0x2f as f32 / 255.0, 0x37 as f32 / 255.0, 0x44 as f32 / 255.0);
pub const BTN_BG_PRESSED: Color =
    Color::from_rgb(0x35 as f32 / 255.0, 0x3e as f32 / 255.0, 0x4d as f32 / 255.0);

/// Radio muy grande: iced lo limita a `min(ancho, alto) / 2`, lo que produce
/// círculos perfectos en botones cuadrados y cápsulas/píldoras perfectas en
/// botones y campos rectangulares.
pub const PILL_RADIUS: f32 = 1000.0;

pub const TEXT_PRIMARY: Color = Color::from_rgb(0x8a as f32 / 255.0, 0x8f as f32 / 255.0, 0x98 as f32 / 255.0);
pub const TEXT_SECONDARY: Color = Color::from_rgb(0x9a as f32 / 255.0, 0xa3 as f32 / 255.0, 0xb2 as f32 / 255.0);
pub const TEXT_HINT: Color = Color { a: 0.55, ..TEXT_PRIMARY };
pub const ERROR_COLOR: Color = Color::from_rgb(0.95, 0.45, 0.45);

pub fn root_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_GENERAL)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            radius: 20.0.into(),
            width: 1.0,
            color: BORDER_SUBTLE,
        },
        ..Default::default()
    }
}

pub fn buffer_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::TRANSPARENT)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            radius: 16.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        ..Default::default()
    }
}

pub fn divider(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BORDER_SUBTLE)),
        border: Border {
            radius: 0.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        ..Default::default()
    }
}

pub fn editor_style(_theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            radius: 10.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        placeholder: TEXT_SECONDARY,
        value: TEXT_PRIMARY,
        selection: Color { a: 0.35, ..BORDER_SELECTED },
    }
}

pub fn editor_hint_style(_theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        value: TEXT_HINT,
        ..editor_style(_theme, _status)
    }
}

/// Botón circular ClassicNotes: mismo fondo oscuro sutil, contorno fino de 1 px
/// y forma circular perfecta. Al pasar el cursor el borde se ilumina.
pub fn round_floating_button(_theme: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(Background::Color(Color::TRANSPARENT)),
        text_color: TEXT_PRIMARY,
        border: Border {
            radius: 28.0.into(),
            width: 1.0,
            color: if hovered { Color::WHITE } else { BORDER_SUBTLE },
        },
        ..Default::default()
    }
}

/// Contenedor del menú contextual flotante (idéntico al de ClassicNotes).
pub fn context_menu_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_GENERAL)),
        border: Border {
            radius: 12.0.into(),
            width: 1.0,
            color: BORDER_SUBTLE,
        },
        ..Default::default()
    }
}

pub fn context_menu_item_button(_theme: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(Background::Color(Color::TRANSPARENT)),
        text_color: if hovered { Color::WHITE } else { TEXT_PRIMARY },
        border: Border {
            radius: 0.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        ..Default::default()
    }
}

pub fn settings_editor_style(
    masked: bool,
    _theme: &Theme,
    status: text_editor::Status,
) -> text_editor::Style {
    let focused = matches!(status, text_editor::Status::Focused { .. });
    let disabled = matches!(status, text_editor::Status::Disabled);
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            // Cápsula: los campos de ajustes tienen altura fija, así que el radio
            // equivale exactamente a media altura (extremos redondeados).
            radius: PILL_RADIUS.into(),
            width: 1.0,
            color: if focused && !disabled {
                Color::WHITE
            } else {
                BORDER_SUBTLE
            },
        },
        placeholder: if disabled { TEXT_HINT } else { TEXT_SECONDARY },
        value: if masked {
            Color::TRANSPARENT
        } else if disabled {
            TEXT_HINT
        } else {
            TEXT_PRIMARY
        },
        selection: if masked || disabled {
            Color::TRANSPARENT
        } else {
            Color {
                a: 0.35,
                ..BORDER_SELECTED
            }
        },
    }
}

/// Botón cápsula/píldora con contorno fino sutil y borde más claro cuando está
/// seleccionado o resaltado (tarjetas y tipos de proveedor en ajustes).
pub fn option_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            text_color: if selected || hovered {
                Color::WHITE
            } else {
                TEXT_PRIMARY
            },
            border: Border {
                radius: PILL_RADIUS.into(),
                width: 1.0,
                color: if selected || hovered {
                    Color::WHITE
                } else {
                    BORDER_SUBTLE
                },
            },
            ..Default::default()
        }
    }
}

pub fn bubble_button(_theme: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(Background::Color(Color::TRANSPARENT)),
        text_color: if hovered { Color::WHITE } else { TEXT_PRIMARY },
        border: Border {
            radius: PILL_RADIUS.into(),
            width: 1.0,
            color: if hovered { Color::WHITE } else { BORDER_SUBTLE },
        },
        ..Default::default()
    }
}

pub fn bubble_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::TRANSPARENT)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            radius: 14.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Minimize,
    Maximize,
    Close,
    Clear,
    Copy,
    Paste,
    Settings,
    Back,
}

#[derive(Debug, Clone, Copy)]
pub struct IconCanvas {
    icon: Icon,
    color: Color,
}

impl<Message> canvas::Program<Message> for IconCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let unit = bounds.width.min(bounds.height) / 24.0;
        frame.scale(unit);

        let stroke = canvas::Stroke::default()
            .with_color(self.color)
            .with_width(2.0)
            .with_line_cap(canvas::LineCap::Round)
            .with_line_join(canvas::LineJoin::Round);

        match self.icon {
            Icon::Minimize => {
                let path = canvas::Path::line(Point::new(5.0, 12.0), Point::new(19.0, 12.0));
                frame.stroke(&path, stroke);
            }
            Icon::Maximize => {
                let path = canvas::Path::rounded_rectangle(
                    Point::new(5.0, 5.0),
                    Size::new(14.0, 14.0),
                    2.0_f32.into(),
                );
                frame.stroke(&path, stroke);
            }
            Icon::Close => {
                let first = canvas::Path::line(Point::new(6.0, 6.0), Point::new(18.0, 18.0));
                let second = canvas::Path::line(Point::new(18.0, 6.0), Point::new(6.0, 18.0));
                frame.stroke(&first, stroke);
                frame.stroke(&second, stroke);
            }
            Icon::Copy => {
                let front = canvas::Path::rounded_rectangle(
                    Point::new(9.0, 9.0),
                    Size::new(13.0, 13.0),
                    2.0_f32.into(),
                );
                frame.stroke(&front, stroke);

                let back = canvas::Path::new(|p| {
                    p.move_to(Point::new(5.0, 15.0));
                    p.line_to(Point::new(4.0, 15.0));
                    p.arc_to(Point::new(2.0, 15.0), Point::new(2.0, 13.0), 2.0);
                    p.line_to(Point::new(2.0, 4.0));
                    p.arc_to(Point::new(2.0, 2.0), Point::new(4.0, 2.0), 2.0);
                    p.line_to(Point::new(13.0, 2.0));
                    p.arc_to(Point::new(15.0, 2.0), Point::new(15.0, 4.0), 2.0);
                    p.line_to(Point::new(15.0, 5.0));
                });
                frame.stroke(&back, stroke);
            }
            Icon::Paste => {
                let body = canvas::Path::new(|p| {
                    p.move_to(Point::new(16.0, 4.0));
                    p.line_to(Point::new(18.0, 4.0));
                    p.arc_to(Point::new(20.0, 4.0), Point::new(20.0, 6.0), 2.0);
                    p.line_to(Point::new(20.0, 20.0));
                    p.arc_to(Point::new(20.0, 22.0), Point::new(18.0, 22.0), 2.0);
                    p.line_to(Point::new(6.0, 22.0));
                    p.arc_to(Point::new(4.0, 22.0), Point::new(4.0, 20.0), 2.0);
                    p.line_to(Point::new(4.0, 6.0));
                    p.arc_to(Point::new(4.0, 4.0), Point::new(6.0, 4.0), 2.0);
                    p.line_to(Point::new(8.0, 4.0));
                });
                frame.stroke(&body, stroke);

                let clip = canvas::Path::rounded_rectangle(
                    Point::new(8.0, 2.0),
                    Size::new(8.0, 4.0),
                    1.0_f32.into(),
                );
                frame.stroke(&clip, stroke);
            }
            // `X` con el mismo trazo redondeado y grosor que el resto de iconos.
            Icon::Clear => {
                let first = canvas::Path::line(Point::new(6.0, 6.0), Point::new(18.0, 18.0));
                let second = canvas::Path::line(Point::new(18.0, 6.0), Point::new(6.0, 18.0));
                frame.stroke(&first, stroke);
                frame.stroke(&second, stroke);
            }
            Icon::Settings => {
                let center = Point::new(12.0, 12.0);
                let inner = canvas::Path::circle(center, 4.5);
                let outer = canvas::Path::circle(center, 7.5);
                frame.stroke(&inner, stroke);
                frame.stroke(&outer, stroke);

                let tooth_stroke = canvas::Stroke::default()
                    .with_color(self.color)
                    .with_width(2.2)
                    .with_line_cap(canvas::LineCap::Round);
                for index in 0..8 {
                    let angle = index as f32 * std::f32::consts::TAU / 8.0;
                    let (sin, cos) = angle.sin_cos();
                    let start = Point::new(
                        center.x + cos * 7.5,
                        center.y + sin * 7.5,
                    );
                    let end = Point::new(
                        center.x + cos * 10.2,
                        center.y + sin * 10.2,
                    );
                    let tooth = canvas::Path::line(start, end);
                    frame.stroke(&tooth, tooth_stroke);
                }
            }
            Icon::Back => {
                let shaft = canvas::Path::line(Point::new(19.0, 12.0), Point::new(5.0, 12.0));
                let head = canvas::Path::new(|p| {
                    p.move_to(Point::new(11.0, 6.0));
                    p.line_to(Point::new(5.0, 12.0));
                    p.line_to(Point::new(11.0, 18.0));
                });
                frame.stroke(&shaft, stroke);
                frame.stroke(&head, stroke);
            }
        }

        vec![frame.into_geometry()]
    }
}

pub fn make_icon<'a, Message: 'a>(icon: Icon, color: Color, size: f32) -> Element<'a, Message> {
    canvas::Canvas::new(IconCanvas { icon, color })
        .width(size)
        .height(size)
        .into()
}
