#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod argos;
mod config;
mod providers;
mod theme_ui;
mod translation;

use app::TranslatorApp;
use iced::window;
use iced::{Size, Theme};
use theme_ui::TEXT_PRIMARY;

fn main() -> iced::Result {
    iced::application(TranslatorApp::new, TranslatorApp::update, TranslatorApp::view)
        .settings(iced::Settings {
            default_text_size: 20.0.into(),
            ..Default::default()
        })
        .default_font(iced::Font::MONOSPACE)
        .title(|_: &TranslatorApp| String::from("Traductor"))
        .subscription(TranslatorApp::subscription)
        .theme(|_: &TranslatorApp| Theme::Dark)
        .style(|_, _| iced::theme::Style {
            background_color: iced::Color::TRANSPARENT,
            text_color: TEXT_PRIMARY,
        })
        .window(window::Settings {
            decorations: false,
            transparent: true,
            size: Size::new(1040.0, 660.0),
            min_size: Some(Size::new(640.0, 420.0)),
            icon: window::icon::from_rgba(
                include_bytes!("../assets/icon.rgba").to_vec(),
                64,
                64,
            )
            .ok(),
            platform_specific: window::settings::PlatformSpecific {
                #[cfg(target_os = "linux")]
                application_id: "traductor".to_string(),
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
