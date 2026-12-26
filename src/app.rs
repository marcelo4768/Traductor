use crate::config::Config;
use crate::providers;
use crate::theme_ui::*;
use crate::translation::{self, TranslationEvent};
use iced::event::{self, Event};
use iced::futures::StreamExt;
use iced::widget::{button, column, container, mouse_area, row, stack, text, text_editor, Space};
use iced::{clipboard, mouse, window, Alignment, Color, Element, Length, Padding, Subscription, Task};
use reqwest::Client;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const DEBOUNCE_MS: u64 = 250;
const LOADING_HINT: &str = "...";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    fn editor_id(self) -> iced::widget::Id {
        match self {
            Side::Left => iced::widget::Id::new("editor_left"),
            Side::Right => iced::widget::Id::new("editor_right"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    EditorAction {
        side: Side,
        action: text_editor::Action,
    },
    DebounceDue {
        gen: u64,
        side: Side,
    },
    TranslationEvent {
        gen: u64,
        target: Side,
        event: TranslationEvent,
    },
    Clear,
    Copy(Side),
    Paste(Side),
    ClipboardPasted {
        side: Side,
        text: Option<String>,
    },
    FocusEditor(Side),
    CursorMoved(f32, f32),
    WindowResized(f32, f32),
    OpenContextMenu {
        side: Side,
    },
    CloseContextMenu,
    ContextCut(Side),
    ContextCopy(Side),
    ContextPaste(Side),
    ContextSelectAll(Side),
    DragWindow,
    ResizeWindow(window::Direction),
    MinimizeWindow,
    ToggleMaximizeWindow,
    CloseApp,
}

pub struct TranslatorApp {
    left: text_editor::Content,
    right: text_editor::Content,
    /// Texto de estado mostrado tenue en el panel (`...` o error breve).
    left_hint: Option<String>,
    right_hint: Option<String>,
    config: Config,
    client: Client,
    generation: u64,
    cancel: Option<CancellationToken>,
    translated: String,
    is_maximized: bool,
    /// Menú contextual: panel sobre el que se abrió y posición en la ventana.
    context_menu: Option<(Side, f32, f32)>,
    cursor_x: f32,
    cursor_y: f32,
    window_w: f32,
    window_h: f32,
}

impl TranslatorApp {
    pub fn new() -> (Self, Task<Message>) {
        providers::init_crypto();
        let mut app = Self {
            left: text_editor::Content::new(),
            right: text_editor::Content::new(),
            left_hint: None,
            right_hint: None,
            config: crate::config::load(),
            client: providers::http_client().expect("no se pudo crear el cliente HTTP"),
            generation: 0,
            cancel: None,
            translated: String::new(),
            is_maximized: false,
            context_menu: None,
            cursor_x: 100.0,
            cursor_y: 80.0,
            window_w: 1040.0,
            window_h: 660.0,
        };
        // [temporal verificación visual]
        if std::env::var_os("TRADUCTOR_VISUAL_CHECK").is_some() {
            app.left = text_editor::Content::with_text("hola mundo");
            app.right = text_editor::Content::with_text("hello world");
            app.left.perform(text_editor::Action::SelectAll);
            app.context_menu = Some((Side::Left, 300.0, 300.0));
        }
        let focus = iced::widget::operation::focus(Side::Left.editor_id());
        (app, focus)
    }

    /// Rastrea el cursor y el tamaño de ventana para colocar el menú contextual
    /// exactamente igual que ClassicNotes.
    pub fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|event, _status, _id| match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                Some(Message::CursorMoved(position.x, position.y))
            }
            Event::Window(window::Event::Resized(size)) => {
                Some(Message::WindowResized(size.width, size.height))
            }
            _ => None,
        })
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::EditorAction { side, action } => {
                let is_edit = action.is_edit();
                let is_paste = matches!(
                    action,
                    text_editor::Action::Edit(text_editor::Edit::Paste(_))
                );
                // Si el usuario escribe sobre el indicador/mensaje de estado,
                // se descarta para no mezclarlo con el texto introducido.
                if is_edit && self.hint(side).is_some() {
                    *self.hint_mut(side) = None;
                    self.replace_editor(side, "");
                }

                self.editor_mut(side).perform(action);
                if !is_edit {
                    return Task::none();
                }
                // Pegar por teclado (Ctrl+V) traduce de inmediato; escribir usa debounce.
                self.on_text_changed(side, is_paste)
            }
            Message::DebounceDue { gen, side } => {
                if gen != self.generation {
                    return Task::none();
                }
                let text = self.editor_text(side);
                if text.trim().is_empty() {
                    self.replace_editor(side.other(), "");
                    return Task::none();
                }
                self.spawn_translation(text, side.other(), gen)
            }
            Message::TranslationEvent { gen, target, event } => {
                if gen != self.generation {
                    return Task::none();
                }
                match event {
                    TranslationEvent::Started { provider } => {
                        eprintln!("[traductor] usando {}", provider.as_str());
                        self.translated.clear();
                        self.set_display(target, LOADING_HINT, true);
                    }
                    TranslationEvent::ProviderFailed {
                        provider,
                        error,
                        had_output,
                    } => {
                        eprintln!(
                            "[traductor] fallback desde {} ({}): {}",
                            provider.as_str(),
                            if had_output { "salida parcial" } else { "sin salida" },
                            error
                        );
                        if had_output {
                            self.translated.clear();
                            self.set_display(target, LOADING_HINT, true);
                        }
                    }
                    TranslationEvent::Delta { text } => {
                        *self.hint_mut(target) = None;
                        self.translated.push_str(&text);
                        let translated = self.translated.clone();
                        self.replace_editor(target, &translated);
                    }
                    TranslationEvent::Finished { provider } => {
                        eprintln!("[traductor] completado por {}", provider.as_str());
                    }
                    TranslationEvent::AllFailed(error) => {
                        eprintln!("[traductor] traducción fallida: {}", error);
                        let short = if error.contains("No hay proveedores") {
                            "sin proveedores activos"
                        } else {
                            "error de traducción"
                        };
                        self.translated.clear();
                        self.set_display(target, short, true);
                    }
                }
                Task::none()
            }
            Message::Clear => {
                self.invalidate();
                self.replace_editor(Side::Left, "");
                self.replace_editor(Side::Right, "");
                iced::widget::operation::focus(Side::Left.editor_id())
            }
            // Botón inferior Copiar: copia todo el texto de ese panel.
            Message::Copy(side) => {
                let text = self.editor_text(side);
                if !text.is_empty() && self.hint(side).is_none() {
                    write_wayland_clip(&text);
                    clipboard::write(text)
                } else {
                    Task::none()
                }
            }
            // Menú contextual Copiar: copia la selección, o todo el panel si no hay selección.
            Message::ContextCopy(side) => {
                self.context_menu = None;
                let to_copy = self
                    .editor(side)
                    .selection()
                    .unwrap_or_else(|| self.editor_text(side));
                if !to_copy.is_empty() && self.hint(side).is_none() {
                    write_wayland_clip(&to_copy);
                    clipboard::write(to_copy)
                } else {
                    Task::none()
                }
            }
            Message::Paste(side) => self.read_clipboard(side),
            Message::ClipboardPasted { side, text } => {
                let Some(text) = text else {
                    return Task::none();
                };
                self.invalidate();
                if self.hint(side).is_some() {
                    *self.hint_mut(side) = None;
                    self.replace_editor(side, "");
                }
                self.editor_mut(side).perform(text_editor::Action::Edit(
                    text_editor::Edit::Paste(Arc::new(text)),
                ));
                self.on_text_changed(side, true)
            }
            Message::FocusEditor(side) => iced::widget::operation::focus(side.editor_id()),
            Message::CursorMoved(x, y) => {
                self.cursor_x = x;
                self.cursor_y = y;
                Task::none()
            }
            Message::WindowResized(w, h) => {
                self.window_w = w;
                self.window_h = h;
                Task::none()
            }
            Message::OpenContextMenu { side } => {
                self.context_menu = Some((side, self.cursor_x, self.cursor_y));
                iced::widget::operation::focus(side.editor_id())
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
                Task::none()
            }
            Message::ContextCut(side) => {
                self.context_menu = None;
                if let Some(sel) = self.editor(side).selection() {
                    write_wayland_clip(&sel);
                    let _: Task<Message> = clipboard::write(sel);
                    self.editor_mut(side).perform(text_editor::Action::Edit(
                        text_editor::Edit::Backspace,
                    ));
                    return self.on_text_changed(side, false);
                }
                Task::none()
            }
            Message::ContextPaste(side) => {
                self.context_menu = None;
                self.read_clipboard(side)
            }
            Message::ContextSelectAll(side) => {
                self.context_menu = None;
                self.editor_mut(side)
                    .perform(text_editor::Action::SelectAll);
                iced::widget::operation::focus(side.editor_id())
            }
            Message::DragWindow => window::latest().and_then(window::drag),
            Message::ResizeWindow(dir) => {
                window::latest().and_then(move |id| window::drag_resize(id, dir))
            }
            Message::MinimizeWindow => window::latest().and_then(|id| window::minimize(id, true)),
            Message::ToggleMaximizeWindow => {
                self.is_maximized = !self.is_maximized;
                let max = self.is_maximized;
                window::latest().and_then(move |id| window::maximize(id, max))
            }
            Message::CloseApp => iced::exit(),
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let content = container(
            column![
                self.top_bar(),
                row![
                    self.panel(Side::Left),
                    container(Space::new().width(1.0).height(Length::Fill)).style(divider),
                    self.panel(Side::Right),
                ]
                .height(Length::Fill),
            ]
            .spacing(10)
            .padding(10)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(root_container);

        #[derive(Clone)]
        struct CornerResize(window::Direction);

        let corner_handle = |direction: window::Direction,
                             cursor: mouse::Interaction|
         -> Element<'_, CornerResize> {
            mouse_area(Space::new().width(16).height(16))
                .interaction(cursor)
                .on_press(CornerResize(direction))
                .into()
        };

        let corners_overlay: Element<'_, Message> = Element::new(
            column![
                row![
                    corner_handle(
                        window::Direction::NorthWest,
                        mouse::Interaction::ResizingDiagonallyDown,
                    ),
                    Space::new().width(Length::Fill),
                    corner_handle(
                        window::Direction::NorthEast,
                        mouse::Interaction::ResizingDiagonallyUp,
                    ),
                ],
                Space::new().height(Length::Fill),
                row![
                    corner_handle(
                        window::Direction::SouthWest,
                        mouse::Interaction::ResizingDiagonallyUp,
                    ),
                    Space::new().width(Length::Fill),
                    corner_handle(
                        window::Direction::SouthEast,
                        mouse::Interaction::ResizingDiagonallyDown,
                    ),
                ],
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .map(|CornerResize(dir)| Message::ResizeWindow(dir));

        let base = stack![content, corners_overlay]
            .width(Length::Fill)
            .height(Length::Fill);

        if let Some((menu_side, mx, my)) = self.context_menu {
            let menu_w = 150.0;
            let menu_h = 168.0;
            let x = mx.clamp(10.0, (self.window_w - menu_w - 10.0).max(10.0));
            let y = my.clamp(10.0, (self.window_h - menu_h - 10.0).max(10.0));

            let menu = container(
                column![
                    button(text("Cortar").size(16))
                        .width(Length::Fill)
                        .padding([8, 12])
                        .style(context_menu_item_button)
                        .on_press(Message::ContextCut(menu_side)),
                    button(text("Copiar").size(16))
                        .width(Length::Fill)
                        .padding([8, 12])
                        .style(context_menu_item_button)
                        .on_press(Message::ContextCopy(menu_side)),
                    button(text("Pegar").size(16))
                        .width(Length::Fill)
                        .padding([8, 12])
                        .style(context_menu_item_button)
                        .on_press(Message::ContextPaste(menu_side)),
                    button(text("Seleccionar todo").size(16))
                        .width(Length::Fill)
                        .padding([8, 12])
                        .style(context_menu_item_button)
                        .on_press(Message::ContextSelectAll(menu_side)),
                ]
                .spacing(4),
            )
            .padding(6)
            .width(Length::Fixed(menu_w))
            .style(context_menu_container);

            let backdrop = mouse_area(
                container(Space::new().width(Length::Fill).height(Length::Fill))
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::CloseContextMenu);

            let menu_layer = column![
                Space::new().height(Length::Fixed(y)),
                row![
                    Space::new().width(Length::Fixed(x)),
                    menu,
                    Space::new().width(Length::Fill),
                ],
                Space::new().height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill);

            return stack![base, backdrop, menu_layer]
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }

        base.into()
    }

    fn top_bar(&self) -> Element<'_, Message> {
        let drag_area = mouse_area(
            container(Space::new().width(Length::Fill).height(Length::Fixed(38.0))),
        )
        .on_press(Message::DragWindow);

        row![drag_area, self.window_controls()]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
    }

    fn window_controls(&self) -> Element<'_, Message> {
        let make_win_btn = |icon: Icon, color: Color, size: f32, msg: Message| {
            button(
                container(make_icon(icon, color, size))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
            )
            .padding(0)
            .width(Length::Fixed(38.0))
            .height(Length::Fixed(38.0))
            .style(round_floating_button)
            .on_press(msg)
        };

        row![
            make_win_btn(Icon::Minimize, TEXT_SECONDARY, 20.0, Message::MinimizeWindow),
            make_win_btn(Icon::Maximize, TEXT_SECONDARY, 18.0, Message::ToggleMaximizeWindow),
            make_win_btn(Icon::Close, TEXT_PRIMARY, 20.0, Message::CloseApp),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    }

    fn panel(&self, side: Side) -> Element<'_, Message> {
        let is_hint = self.hint(side).is_some();
        let editor = text_editor(self.editor(side))
            .id(side.editor_id())
            .on_action(move |action| Message::EditorAction { side, action })
            .style(move |theme, status| {
                if is_hint {
                    editor_hint_style(theme, status)
                } else {
                    editor_style(theme, status)
                }
            })
            .font(iced::Font::MONOSPACE)
            .size(20)
            .padding([10, 14])
            .height(Length::Fill);

        // Igual que ClassicNotes: mouse_area alrededor del editor para el menú
        // contextual de clic derecho, sin interferir con la selección con ratón.
        let editor_zone = mouse_area(editor)
            .on_press(Message::FocusEditor(side))
            .on_right_press(Message::OpenContextMenu { side });

        let make_btn = |icon: Icon, size: f32, msg: Message| {
            button(
                container(make_icon(icon, TEXT_PRIMARY, size))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
            )
            .padding(0)
            .width(Length::Fixed(54.0))
            .height(Length::Fixed(54.0))
            .style(round_floating_button)
            .on_press(msg)
        };

        let controls = row![
            make_btn(Icon::Clear, 24.0, Message::Clear),
            make_btn(Icon::Copy, 24.0, Message::Copy(side)),
            make_btn(Icon::Paste, 24.0, Message::Paste(side)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let controls_row = container(controls)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 10.0,
                left: 0.0,
            });

        container(column![editor_zone, controls_row].width(Length::Fill).height(Length::Fill))
            .width(Length::FillPortion(1))
            .height(Length::Fill)
            .style(buffer_panel)
            .into()
    }

    fn editor(&self, side: Side) -> &text_editor::Content {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn editor_mut(&mut self, side: Side) -> &mut text_editor::Content {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    fn editor_text(&self, side: Side) -> String {
        self.editor(side).text()
    }

    fn hint(&self, side: Side) -> &Option<String> {
        match side {
            Side::Left => &self.left_hint,
            Side::Right => &self.right_hint,
        }
    }

    fn hint_mut(&mut self, side: Side) -> &mut Option<String> {
        match side {
            Side::Left => &mut self.left_hint,
            Side::Right => &mut self.right_hint,
        }
    }

    fn replace_editor(&mut self, side: Side, text: &str) {
        *self.editor_mut(side) = text_editor::Content::with_text(text);
    }

    fn set_display(&mut self, side: Side, text: &str, is_hint: bool) {
        *self.hint_mut(side) = if is_hint { Some(text.to_string()) } else { None };
        self.replace_editor(side, text);
    }

    fn invalidate(&mut self) {
        if let Some(token) = self.cancel.take() {
            token.cancel();
        }
        self.generation = self.generation.wrapping_add(1);
        self.cancel = Some(CancellationToken::new());
        self.translated.clear();
        self.left_hint = None;
        self.right_hint = None;
    }

    /// Programa la traducción tras cualquier cambio de texto del panel `side`.
    fn on_text_changed(&mut self, side: Side, immediate: bool) -> Task<Message> {
        let text = self.editor_text(side);
        self.invalidate();

        if text.trim().is_empty() {
            self.replace_editor(side.other(), "");
            return Task::none();
        }

        // Indicador discreto desde que se detecta la edición (incluye
        // el debounce y la espera del primer token).
        self.set_display(side.other(), LOADING_HINT, true);

        let gen = self.generation;
        if immediate {
            return self.spawn_translation(text, side.other(), gen);
        }
        Task::perform(
            async move {
                tokio::time::sleep(Duration::from_millis(DEBOUNCE_MS)).await;
            },
            move |_| Message::DebounceDue { gen, side },
        )
    }

    fn read_clipboard(&mut self, side: Side) -> Task<Message> {
        if let Some(clip) = read_wayland_clip(false) {
            self.update(Message::ClipboardPasted {
                side,
                text: Some(clip),
            })
        } else {
            clipboard::read().map(move |text| Message::ClipboardPasted { side, text })
        }
    }

    fn spawn_translation(&self, source_text: String, target: Side, gen: u64) -> Task<Message> {
        let client = self.client.clone();
        let config = self.config.clone();
        let cancel = self.cancel.clone().unwrap_or_default();

        Task::stream(
            translation::translation_stream(client, config, source_text, cancel)
                .map(move |event| Message::TranslationEvent { gen, target, event }),
        )
    }
}

fn write_wayland_clip(text: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

fn read_wayland_clip(primary: bool) -> Option<String> {
    let args: &[&str] = if primary { &["-p", "-n"] } else { &["-n"] };
    let out = std::process::Command::new("wl-paste")
        .args(args)
        .output()
        .ok()?;
    if out.status.success() {
        String::from_utf8(out.stdout)
            .ok()
            .filter(|s| !s.is_empty())
    } else if primary {
        read_wayland_clip(false)
    } else {
        None
    }
}
