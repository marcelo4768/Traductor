// Paleta, estilos e iconos tomados de ClassicNotes (theme_ui.rs) para mantener
// exactamente la misma línea visual.
use iced::mouse;
use iced::widget::{button, canvas, container, text_editor};
use iced::{Background, Border, Color, Element, Point, Rectangle, Renderer, Size, Theme};

pub const BG_GENERAL: Color = Color::from_rgb(0x1a as f32 / 255.0, 0x1e as f32 / 255.0, 0x26 as f32 / 255.0);

pub const BORDER_SUBTLE: Color = Color::from_rgb(0x2c as f32 / 255.0, 0x33 as f32 / 255.0, 0x3f as f32 / 255.0);
pub const BORDER_SELECTED: Color = Color::from_rgb(0x8a as f32 / 255.0, 0x8f as f32 / 255.0, 0x98 as f32 / 255.0);

pub const TEXT_PRIMARY: Color = Color::from_rgb(0x8a as f32 / 255.0, 0x8f as f32 / 255.0, 0x98 as f32 / 255.0);
pub const TEXT_SECONDARY: Color = Color::from_rgb(0x9a as f32 / 255.0, 0xa3 as f32 / 255.0, 0xb2 as f32 / 255.0);
pub const TEXT_HINT: Color = Color { a: 0.55, ..TEXT_PRIMARY };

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

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Minimize,
    Maximize,
    Close,
    Clear,
    Copy,
    Paste,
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
