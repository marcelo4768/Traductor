use crate::config::{Config, ProviderFormat, ProviderProfile};
use crate::providers;
use crate::theme_ui::*;
use crate::translation::{self, TranslationEvent};
use iced::event::{self, Event};
use iced::futures::StreamExt;
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, stack, text, text_editor, Space,
};
use iced::{clipboard, mouse, window, Alignment, Element, Length, Padding, Subscription, Task};
use reqwest::Client;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const DEBOUNCE_MS: u64 = 250;
const LOADING_HINT: &str = "...";
const ROOT_PADDING: f32 = 10.0;
const ACTION_BUTTON_SIZE: f32 = 54.0;
const WINDOW_BUTTON_SIZE: f32 = 38.0;
const ACTION_BUTTON_MARGIN: f32 = 20.0;
const ACTION_BUTTON_SPACING: f32 = 10.0;
const SETTINGS_FIELD_HEIGHT: f32 = 36.0;
const SETTINGS_SCROLL_ID: &str = "settings_scroll";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    Name,
    Url,
    ApiKey,
    Model,
}

impl SettingsField {
    fn widget_id(self) -> iced::widget::Id {
        match self {
            SettingsField::Name => iced::widget::Id::new("settings_name"),
            SettingsField::Url => iced::widget::Id::new("settings_url"),
            SettingsField::ApiKey => iced::widget::Id::new("settings_api_key"),
            SettingsField::Model => iced::widget::Id::new("settings_model"),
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
    CopyTranslation,
    PasteSource,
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
    OpenSettings,
    SettingsSelectProvider(usize),
    SettingsAddCustom,
    SettingsDeleteProvider,
    SettingsFormat(ProviderFormat),
    SettingsFieldAction {
        field: SettingsField,
        action: text_editor::Action,
    },
    SettingsScrolled { offset_y: f32, max_offset_y: f32 },
    SettingsFieldMenu(SettingsField),
    CloseSettingsFieldMenu,
    SettingsFieldPaste(SettingsField),
    SettingsFieldCopy(SettingsField),
    SettingsFieldPasted {
        field: SettingsField,
        text: Option<String>,
    },
    SettingsToggleShowApiKey,
    SettingsSaveProfile,
    SettingsSaveAndClose,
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
    /// Último panel usado como origen / destino de traducción.
    last_source: Side,
    last_target: Side,
    is_maximized: bool,
    /// Menú contextual: panel sobre el que se abrió y posición en la ventana.
    context_menu: Option<(Side, f32, f32)>,
    cursor_x: f32,
    cursor_y: f32,
    window_w: f32,
    window_h: f32,
    settings_open: bool,
    settings_draft: Config,
    form_profile: ProviderProfile,
    editing_index: Option<usize>,
    settings_error: Option<String>,
    settings_notice: Option<String>,
    name_editor: text_editor::Content,
    url_editor: text_editor::Content,
    api_key_editor: text_editor::Content,
    model_editor: text_editor::Content,
    settings_menu: Option<(SettingsField, f32, f32)>,
    show_api_key: bool,
    /// `Id` persistente del `scrollable` de ajustes (`iced::widget::Id` en iced 0.14).
    /// Se crea una sola vez en `new`, nunca dinámicamente en `view()`.
    settings_scroll_id: iced::widget::Id,
    /// Último offset vertical conocido del `scrollable` de ajustes, para restaurarlo
    /// si iced llegara a reiniciarlo o auto-desplazarlo al reconstruir widgets.
    settings_scroll_offset: f32,
    settings_max_scroll: f32,
}

impl TranslatorApp {
    pub fn new() -> (Self, Task<Message>) {
        providers::init_crypto();
        let config = crate::config::load();
        let initial_profile = config
            .active_profile()
            .cloned()
            .unwrap_or_else(ProviderProfile::default);
        let initial_index = config
            .providers
            .iter()
            .position(|p| p.name == initial_profile.name);

        let mut app = Self {
            left: text_editor::Content::new(),
            right: text_editor::Content::new(),
            left_hint: None,
            right_hint: None,
            settings_draft: config.clone(),
            config,
            client: providers::http_client().expect("no se pudo crear el cliente HTTP"),
            generation: 0,
            cancel: None,
            translated: String::new(),
            last_source: Side::Left,
            last_target: Side::Right,
            is_maximized: false,
            context_menu: None,
            cursor_x: 100.0,
            cursor_y: 80.0,
            window_w: 1040.0,
            window_h: 660.0,
            settings_open: false,
            form_profile: initial_profile.clone(),
            editing_index: initial_index,
            settings_error: None,
            settings_notice: None,
            name_editor: text_editor::Content::with_text(&initial_profile.name),
            url_editor: text_editor::Content::with_text(&initial_profile.base_url),
            api_key_editor: text_editor::Content::with_text(&initial_profile.api_key),
            model_editor: text_editor::Content::with_text(&initial_profile.model),
            settings_menu: None,
            show_api_key: false,
            settings_scroll_id: iced::widget::Id::new(SETTINGS_SCROLL_ID),
            settings_scroll_offset: 0.0,
            settings_max_scroll: 0.0,
        };
        app.editing_index = initial_index;
        let focus = iced::widget::operation::focus(Side::Left.editor_id());
        (app, focus)
    }

    /// Rastrea el cursor y el tamaño de ventana para colocar el menú contextual.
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
                self.last_source = side;
                self.last_target = side.other();
                self.spawn_translation(text, side.other(), gen)
            }
            Message::TranslationEvent { gen, target, event } => {
                if gen != self.generation {
                    return Task::none();
                }
                match event {
                    TranslationEvent::Started => {
                        self.translated.clear();
                        self.set_display(target, LOADING_HINT, true);
                    }
                    TranslationEvent::Delta { text } => {
                        self.last_target = target;
                        *self.hint_mut(target) = None;
                        self.translated.push_str(&text);
                        let translated = self.translated.clone();
                        self.replace_editor(target, &translated);
                    }
                    TranslationEvent::Finished => {
                        *self.hint_mut(target) = None;
                    }
                    TranslationEvent::AllFailed(error) => {
                        eprintln!("[traductor] traducción fallida: {:#}", error);
                        self.translated.clear();
                        let detail = format!("Error: {}", error);
                        self.set_display(target, &detail, true);
                    }
                }
                Task::none()
            }
            Message::Clear => {
                self.invalidate();
                self.replace_editor(Side::Left, "");
                self.replace_editor(Side::Right, "");
                self.last_source = Side::Left;
                self.last_target = Side::Right;
                iced::widget::operation::focus(Side::Left.editor_id())
            }
            Message::CopyTranslation => {
                let side = self.last_target;
                let text = self.editor_text(side);
                if !text.is_empty() && self.hint(side).is_none() {
                    write_wayland_clip(&text);
                    clipboard::write(text)
                } else {
                    Task::none()
                }
            }
            Message::PasteSource => self.read_clipboard(self.last_source),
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
                if self.settings_open {
                    return Task::none();
                }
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
                    self.editor_mut(side)
                        .perform(text_editor::Action::Edit(text_editor::Edit::Delete));
                    let translate = self.on_text_changed(side, false);
                    let copy: Task<Message> = clipboard::write(sel);
                    return Task::batch([copy, translate]);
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
            Message::OpenSettings => {
                self.context_menu = None;
                self.settings_menu = None;
                self.settings_draft = self.config.clone();
                self.settings_error = None;
                self.settings_notice = None;
                self.show_api_key = false;

                if let Some(index) = self
                    .settings_draft
                    .providers
                    .iter()
                    .position(|p| p.name == self.settings_draft.active_provider)
                    .or(if self.settings_draft.providers.is_empty() {
                        None
                    } else {
                        Some(0)
                    })
                {
                    let profile = self.settings_draft.providers[index].clone();
                    self.editing_index = Some(index);
                    self.load_form(&profile);
                } else {
                    self.editing_index = None;
                    let custom = ProviderProfile::default();
                    self.load_form(&custom);
                }

                self.settings_open = true;
                self.settings_scroll_offset = 0.0;
                iced::widget::operation::scroll_to(
                    self.settings_scroll_id.clone(),
                    iced::widget::scrollable::AbsoluteOffset {
                        x: Some(0.0),
                        y: Some(0.0),
                    },
                )
            }
            Message::SettingsSelectProvider(index) => {
                if let Some(profile) = self.settings_draft.providers.get(index).cloned() {
                    self.editing_index = Some(index);
                    self.load_form(&profile);
                    self.settings_draft.active_provider = profile.name;
                    self.settings_notice = None;
                    self.settings_menu = None;
                    if let Err(error) = self.persist_draft() {
                        self.settings_error = Some(error);
                    } else {
                        self.settings_error = None;
                    }
                }
                self.preserve_settings_scroll()
            }
            Message::SettingsAddCustom => {
                self.editing_index = None;
                let name = unique_name(&self.settings_draft.providers, "Custom");
                let profile = ProviderProfile::with_format(name, ProviderFormat::OpenAi);
                self.load_form(&profile);
                self.settings_error = None;
                self.settings_notice = None;
                self.settings_menu = None;
                Task::none()
            }
            Message::SettingsDeleteProvider => {
                if let Some(index) = self
                    .editing_index
                    .filter(|&i| i < self.settings_draft.providers.len())
                {
                    let removed_name = self.settings_draft.providers[index].name.clone();
                    self.settings_draft.providers.remove(index);
                    if self.settings_draft.active_provider == removed_name {
                        self.settings_draft.active_provider = self
                            .settings_draft
                            .providers
                            .first()
                            .map(|p| p.name.clone())
                            .unwrap_or_default();
                    }

                    self.settings_menu = None;
                    self.settings_notice = None;
                    self.settings_error = None;

                    if let Err(error) = self.persist_draft() {
                        self.settings_error = Some(error);
                    }

                    if self.settings_draft.providers.is_empty() {
                        self.editing_index = None;
                        let custom = ProviderProfile::with_format("Custom", ProviderFormat::OpenAi);
                        self.load_form(&custom);
                    } else {
                        let next_index = index.min(self.settings_draft.providers.len() - 1);
                        self.select_profile_index(next_index);
                    }
                }
                Task::none()
            }
            Message::SettingsFormat(format) => {
                let previous = self.form_profile.format;
                if previous != format {
                    let url = self.form_profile.base_url.trim();
                    if url.is_empty() || self.form_profile.base_url == previous.default_base_url() {
                        self.form_profile.base_url = format.default_base_url().to_string();
                        self.url_editor =
                            text_editor::Content::with_text(&self.form_profile.base_url);
                    }

                    if format == ProviderFormat::GoogleTranslate {
                        self.form_profile.model.clear();
                        self.model_editor = text_editor::Content::new();
                    } else if self.form_profile.model.trim().is_empty()
                        || (previous == ProviderFormat::GoogleTranslate)
                    {
                        self.form_profile.model = format.default_model().to_string();
                        self.model_editor =
                            text_editor::Content::with_text(&self.form_profile.model);
                    }

                    self.form_profile.format = format;
                }
                self.settings_error = None;
                self.settings_notice = None;
                Task::none()
            }
            Message::SettingsFieldAction { field, action } => {
                // `text_editor` captura la rueda del ratón sobre el campo y emite
                // `Action::Scroll`. La redirigimos al `scrollable` de ajustes para
                // que la rueda funcione también encima de los campos de texto.
                if let text_editor::Action::Scroll { lines } = action {
                    if lines == 0 {
                        return Task::none();
                    }
                    let delta_y = lines as f32 * 12.0;
                    self.settings_scroll_offset = (self.settings_scroll_offset + delta_y)
                        .clamp(0.0, self.settings_max_scroll);
                    return iced::widget::operation::scroll_by(
                        self.settings_scroll_id.clone(),
                        iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: delta_y },
                    );
                }
                self.settings_error = None;
                self.settings_notice = None;
                if self.is_field_disabled(field) {
                    return Task::none();
                }
                let action = match action {
                    text_editor::Action::SelectWord | text_editor::Action::SelectLine => {
                        text_editor::Action::SelectAll
                    }
                    text_editor::Action::Edit(
                        text_editor::Edit::Enter
                        | text_editor::Edit::Indent
                        | text_editor::Edit::Unindent,
                    ) => return Task::none(),
                    text_editor::Action::Edit(text_editor::Edit::Insert('\n' | '\r')) => {
                        return Task::none();
                    }
                    text_editor::Action::Edit(text_editor::Edit::Paste(text)) => {
                        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(
                            sanitize_single_line(&text),
                        )))
                    }
                    other => other,
                };
                let is_edit = action.is_edit();
                self.settings_field_content_mut(field).perform(action);
                if is_edit {
                    self.sync_form_from_field(field);
                }
                Task::none()
            }
            Message::SettingsScrolled {
                offset_y,
                max_offset_y,
            } => {
                self.settings_scroll_offset = offset_y;
                self.settings_max_scroll = max_offset_y;
                Task::none()
            }
            Message::SettingsFieldMenu(field) => {
                if self.is_field_disabled(field) {
                    return Task::none();
                }
                self.settings_menu = Some((field, self.cursor_x, self.cursor_y));
                // No llamamos a `operation::focus` aquí: `text_editor` ya enfoca
                // con clic izquierdo por sí mismo, y forzar foco al abrir el menú
                // puede disparar auto-scroll o reconstrucciones con salto.
                self.preserve_settings_scroll()
            }
            Message::CloseSettingsFieldMenu => {
                self.settings_menu = None;
                self.preserve_settings_scroll()
            }
            Message::SettingsFieldPaste(field) => {
                self.settings_menu = None;
                let restore = self.preserve_settings_scroll();
                Task::batch([restore, self.paste_settings_field(field)])
            }
            Message::SettingsFieldCopy(field) => {
                self.settings_menu = None;
                let to_copy = self
                    .settings_field_content(field)
                    .selection()
                    .unwrap_or_else(|| self.settings_field_content(field).text());
                if !to_copy.is_empty() {
                    write_wayland_clip(&to_copy);
                    clipboard::write(to_copy)
                } else {
                    Task::none()
                }
            }
            Message::SettingsFieldPasted { field, text } => {
                if let Some(text) = text {
                    if self.settings_open {
                        self.apply_settings_paste(field, text);
                    }
                }
                self.preserve_settings_scroll()
            }
            Message::SettingsToggleShowApiKey => {
                self.show_api_key = !self.show_api_key;
                self.preserve_settings_scroll()
            }
            Message::SettingsSaveProfile => {
                match self.upsert_form_into_draft() {
                    Ok(index) => {
                        self.editing_index = Some(index);
                        let saved = self.settings_draft.providers[index].clone();
                        self.load_form(&saved);
                        self.settings_menu = None;
                        match self.persist_draft() {
                            Ok(()) => {
                                self.settings_error = None;
                                self.settings_notice = Some("Guardado en config.toml".into());
                            }
                            Err(error) => {
                                self.settings_error = Some(error);
                                self.settings_notice = None;
                            }
                        }
                    }
                    Err(error) => {
                        self.settings_error = Some(error);
                        self.settings_notice = None;
                    }
                }
                self.preserve_settings_scroll()
            }
            Message::SettingsSaveAndClose => match self.upsert_form_into_draft() {
                Ok(_) => {
                    self.settings_menu = None;
                    match self.persist_draft() {
                        Ok(()) => {
                            self.settings_open = false;
                            self.settings_error = None;
                            self.settings_notice = None;
                            iced::widget::operation::focus(Side::Left.editor_id())
                        }
                        Err(error) => {
                            self.settings_error = Some(error);
                            Task::none()
                        }
                    }
                }
                Err(error) => {
                    self.settings_error = Some(error);
                    self.settings_notice = None;
                    Task::none()
                }
            },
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
        if self.settings_open {
            return self.settings_view();
        }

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
            .padding(ROOT_PADDING)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(root_container);

        let corners_overlay = self.corners_overlay();

        // 4 botones circulares individuales (sin burbuja que los envuelva) en
        // columna al borde derecho, con 15 px entre ellos y 15 px de margen
        // tanto respecto al borde derecho/inferior como al área de texto.
        let actions_column = column![
            floating_icon_button(Icon::Clear, Message::Clear),
            floating_icon_button(Icon::Copy, Message::CopyTranslation),
            floating_icon_button(Icon::Paste, Message::PasteSource),
            floating_icon_button(Icon::Settings, Message::OpenSettings),
        ]
        .spacing(ACTION_BUTTON_SPACING)
        .align_x(Alignment::Center);

        let floating_layer: Element<'_, Message> = container(
            column![
                Space::new().height(Length::Fill),
                row![Space::new().width(Length::Fill), actions_column],
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: ACTION_BUTTON_MARGIN,
            bottom: ACTION_BUTTON_MARGIN,
            left: 0.0,
        })
        .into();

        let mut root: Element<'_, Message> =
            stack![content, corners_overlay, floating_layer]
                .width(Length::Fill)
                .height(Length::Fill)
                .into();

        if let Some((menu_side, mx, my)) = self.context_menu {
            let menu_w = 220.0;
            let menu_h = 180.0;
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

            root = stack![root, backdrop, menu_layer]
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }

        root
    }

    fn corners_overlay(&self) -> Element<'_, Message> {
        let corner_handle = |direction: window::Direction,
                             cursor: mouse::Interaction|
         -> Element<'_, Message> {
            mouse_area(Space::new().width(16).height(16))
                .interaction(cursor)
                .on_press(Message::ResizeWindow(direction))
                .into()
        };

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
        .height(Length::Fill)
        .into()
    }

    fn settings_view(&self) -> Element<'_, Message> {
        let drag_area = mouse_area(
            container(Space::new().width(Length::Fill).height(Length::Fixed(38.0))),
        )
        .on_press(Message::DragWindow);

        let top_bar = row![drag_area, self.window_controls()]
            .spacing(10)
            .align_y(Alignment::Center);

        let centered_content = container(self.settings_content())
            .width(Length::Fill)
            .max_width(840.0);

        let settings_scroll = scrollable(
            container(centered_content)
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .padding(Padding {
                    top: 2.0,
                    right: 20.0,
                    bottom: 56.0,
                    left: 20.0,
                }),
        )
        .id(self.settings_scroll_id.clone())
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::hidden(),
        ))
        .on_scroll(|viewport| Message::SettingsScrolled {
            offset_y: viewport.absolute_offset().y,
            max_offset_y: (viewport.content_bounds().height - viewport.bounds().height).max(0.0),
        })
        .width(Length::Fill)
        .height(Length::Fill);

        let settings_root = container(
            column![top_bar, settings_scroll]
                .spacing(8)
                .padding(10)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(root_container);

        // Botón volver / guardar circular en la esquina inferior derecha, con
        // exactamente el mismo estilo, tamaño y posición que la rueda dentada.
        let back_button = floating_icon_button(Icon::Back, Message::SettingsSaveAndClose);

        let back_layer: Element<'_, Message> = container(
            column![
                Space::new().height(Length::Fill),
                row![Space::new().width(Length::Fill), back_button],
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: ACTION_BUTTON_MARGIN,
            bottom: ACTION_BUTTON_MARGIN,
            left: 0.0,
        })
        .into();

        // Capas del menú contextual SIEMPRE presentes en la misma posición del
        // `stack`. Antes se envolvía `root` en otro `stack` al abrir el menú, lo
        // que cambiaba el tipo/posición del hijo 0 y destruía el `Tree` del
        // `scrollable` (reiniciando el scroll a 0 y el estado de los editores).
        let (backdrop_inner, menu_inner): (Element<'_, Message>, Element<'_, Message>) =
            if let Some((field, mx, my)) = self.settings_menu {
                let menu_w = 170.0;
                let menu_h = 90.0;
                let x = mx.clamp(10.0, (self.window_w - menu_w - 10.0).max(10.0));
                let y = my.clamp(10.0, (self.window_h - menu_h - 10.0).max(10.0));

                let menu = container(
                    column![
                        button(text("Pegar").size(15))
                            .width(Length::Fill)
                            .padding([8, 12])
                            .style(context_menu_item_button)
                            .on_press(Message::SettingsFieldPaste(field)),
                        button(text("Copiar").size(15))
                            .width(Length::Fill)
                            .padding([8, 12])
                            .style(context_menu_item_button)
                            .on_press(Message::SettingsFieldCopy(field)),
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
                .on_press(Message::CloseSettingsFieldMenu)
                .on_right_press(Message::CloseSettingsFieldMenu);

                let positioned_menu = column![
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

                (backdrop.into(), positioned_menu.into())
            } else {
                (
                    Space::new().width(Length::Fill).height(Length::Fill).into(),
                    Space::new().width(Length::Fill).height(Length::Fill).into(),
                )
            };

        let backdrop_layer: Element<'_, Message> = container(backdrop_inner)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();

        let menu_layer: Element<'_, Message> = container(menu_inner)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();

        stack![
            settings_root,
            self.corners_overlay(),
            back_layer,
            backdrop_layer,
            menu_layer,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn settings_field_widget(&self, field: SettingsField) -> Element<'_, Message> {
        let masked = field == SettingsField::ApiKey && !self.show_api_key;
        let disabled = self.is_field_disabled(field);
        let stars = if masked {
            "*".repeat(self.api_key_editor.text().chars().count())
        } else {
            String::new()
        };

        let base = text_editor(self.settings_field_content(field))
            .id(field.widget_id())
            .style(move |theme, status| settings_editor_style(masked, theme, status))
            .size(14)
            .padding([6, 14])
            .wrapping(iced::widget::text::Wrapping::None)
            .height(Length::Fixed(SETTINGS_FIELD_HEIGHT));

        let editor = if disabled {
            base.placeholder("No requerido para Google Translate v2")
        } else {
            base.on_action(move |action| Message::SettingsFieldAction { field, action })
        };

        let field_element: Element<'_, Message> = if masked {
            let overlay = container(text(stars).size(14).color(TEXT_PRIMARY))
                .width(Length::Fill)
                .height(Length::Fixed(SETTINGS_FIELD_HEIGHT))
                .padding([6, 14]);
            stack![editor, overlay]
                .width(Length::Fill)
                .height(Length::Fixed(SETTINGS_FIELD_HEIGHT))
                .into()
        } else {
            editor.into()
        };

        // El foco al hacer clic izquierdo lo gestiona el propio `text_editor`;
        // no envolvemos con `.on_press` ni lanzamos `operation::focus` para
        // evitar auto-scrolls del `scrollable` contenedor.
        mouse_area(field_element)
            .on_right_press(Message::SettingsFieldMenu(field))
            .into()
    }

    fn settings_content(&self) -> Element<'_, Message> {
        let toolbar_button = |label: &'static str,
                             enabled: bool,
                             message: Message|
         -> Element<'_, Message> {
            let btn = button(text(label).size(13))
                .padding([4, 12])
                .style(option_button(false));
            if enabled {
                btn.on_press(message).into()
            } else {
                btn.into()
            }
        };

        let field_label = |label: &'static str| text(label).size(12).color(TEXT_SECONDARY);

        // --- Sección 1: Proveedores Preconfigurados ---
        let add_button = toolbar_button("+ Agregar", true, Message::SettingsAddCustom);
        let delete_selected_button = toolbar_button(
            "Eliminar",
            self.editing_index.is_some(),
            Message::SettingsDeleteProvider,
        );

        let section1_header = row![
            text("Proveedores Preconfigurados").size(24.0).color(TEXT_PRIMARY),
            Space::new().width(Length::Fill),
            add_button,
            delete_selected_button,
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        const CARDS_PER_ROW: usize = 4;
        let mut cards_grid = column![].spacing(6).width(Length::Fill);
        if self.settings_draft.providers.is_empty() {
            cards_grid = cards_grid.push(
                text("No hay proveedores en la lista. Pulsa «+ Agregar» para crear uno.")
                    .size(13)
                    .color(TEXT_SECONDARY),
            );
        } else {
            let mut index = 0usize;
            for chunk in self.settings_draft.providers.chunks(CARDS_PER_ROW) {
                let mut r = row![].spacing(6).width(Length::Fill);
                for profile in chunk {
                    r = r.push(provider_card(
                        profile,
                        index,
                        self.editing_index == Some(index),
                        profile.name == self.settings_draft.active_provider,
                    ));
                    index += 1;
                }
                for _ in chunk.len()..CARDS_PER_ROW {
                    r = r.push(container(Space::new()).width(Length::FillPortion(1)));
                }
                cards_grid = cards_grid.push(r);
            }
        }

        let section1 = bubble(column![section1_header, cards_grid].spacing(8));

        // --- Sección 2: Parámetros del Proveedor ---
        let mut format_row = row![].spacing(6).width(Length::Fill);
        for format in ProviderFormat::ALL {
            format_row = format_row.push(
                button(text(format.label()).size(13))
                    .width(Length::Fill)
                    .padding([5, 12])
                    .style(option_button(self.form_profile.format == format))
                    .on_press(Message::SettingsFormat(format)),
            );
        }

        let name_field = column![
            field_label("Nombre del perfil"),
            self.settings_field_widget(SettingsField::Name),
        ]
        .spacing(3)
        .width(Length::Fill);

        let format_field = column![field_label("Tipo / Formato de API"), format_row]
            .spacing(4)
            .width(Length::Fill);

        let url_field = column![
            field_label("URL"),
            self.settings_field_widget(SettingsField::Url),
        ]
        .spacing(3)
        .width(Length::Fill);

        let api_key_field = column![
            field_label("API Key"),
            row![
                self.settings_field_widget(SettingsField::ApiKey),
                button(text(if self.show_api_key { "Ocultar" } else { "Mostrar" }).size(13))
                    .height(Length::Fixed(SETTINGS_FIELD_HEIGHT))
                    .padding(Padding {
                        top: 0.0,
                        right: 10.0,
                        bottom: 0.0,
                        left: 10.0,
                    })
                    .style(bubble_button)
                    .on_press(Message::SettingsToggleShowApiKey),
                button(
                    container(make_icon(Icon::Paste, TEXT_SECONDARY, 18.0))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .center_x(Length::Fill)
                        .center_y(Length::Fill),
                )
                .padding(0)
                .width(Length::Fixed(SETTINGS_FIELD_HEIGHT))
                .height(Length::Fixed(SETTINGS_FIELD_HEIGHT))
                .style(bubble_button)
                .on_press(Message::SettingsFieldPaste(SettingsField::ApiKey)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(3)
        .width(Length::Fill);

        let model_field = column![
            field_label("Modelo"),
            self.settings_field_widget(SettingsField::Model),
        ]
        .spacing(3)
        .width(Length::Fill);

        let save_profile_button = button(text("Guardar").size(13))
            .padding([5, 14])
            .style(bubble_button)
            .on_press(Message::SettingsSaveProfile);

        let delete_profile_button = toolbar_button(
            "Eliminar",
            self.editing_index.is_some(),
            Message::SettingsDeleteProvider,
        );

        let mut notice_or_space: Element<'_, Message> = Space::new().width(Length::Fill).into();
        if let Some(notice) = &self.settings_notice {
            notice_or_space = row![
                Space::new().width(Length::Fill),
                text(notice.clone()).size(12).color(TEXT_SECONDARY),
            ]
            .align_y(Alignment::Center)
            .into();
        }

        let form_actions = row![
            save_profile_button,
            delete_profile_button,
            notice_or_space,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut section2_col = column![
            text("Parámetros del Proveedor").size(24.0).color(TEXT_PRIMARY),
            name_field,
            format_field,
            url_field,
            api_key_field,
            model_field,
        ]
        .spacing(7)
        .width(Length::Fill);

        if let Some(error) = &self.settings_error {
            section2_col = section2_col.push(text(error.clone()).size(12).color(ERROR_COLOR));
        }
        section2_col = section2_col.push(form_actions);

        column![section1, bubble(section2_col)]
            .spacing(10)
            .width(Length::Fill)
            .into()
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
        // Los 3 botones comparten exactamente diámetro, radio de borde, fondo,
        // grosor de contorno y tamaño de icono (–, □, ×).
        let make_win_btn = |icon: Icon, color: iced::Color, size: f32, msg: Message| {
            button(
                container(make_icon(icon, color, size))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
            )
            .padding(0)
            .width(Length::Fixed(WINDOW_BUTTON_SIZE))
            .height(Length::Fixed(WINDOW_BUTTON_SIZE))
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
            .padding(Padding {
                top: 10.0,
                // Reserva 15 px entre el texto y la columna de botones, más el
                // diámetro de los botones y 15 px hasta el borde derecho.
                right: if side == Side::Right {
                    ACTION_BUTTON_MARGIN * 2.0 + ACTION_BUTTON_SIZE - ROOT_PADDING
                } else {
                    14.0
                },
                bottom: 10.0,
                left: 14.0,
            })
            .height(Length::Fill);

        let editor_zone = mouse_area(editor)
            .on_press(Message::FocusEditor(side))
            .on_right_press(Message::OpenContextMenu { side });

        container(editor_zone)
            .width(Length::FillPortion(1))
            .height(Length::Fill)
            .style(buffer_panel)
            .into()
    }

    fn is_field_disabled(&self, field: SettingsField) -> bool {
        field == SettingsField::Model
            && self.form_profile.format == ProviderFormat::GoogleTranslate
    }

    /// Restaura el offset vertical guardado del `scrollable` de ajustes para que
    /// ninguna reconstrucción del árbol o enfoque cambie la posición de scroll.
    fn preserve_settings_scroll(&self) -> Task<Message> {
        iced::widget::operation::scroll_to(
            self.settings_scroll_id.clone(),
            iced::widget::scrollable::AbsoluteOffset {
                x: None,
                y: Some(self.settings_scroll_offset),
            },
        )
    }

    fn load_form(&mut self, profile: &ProviderProfile) {
        self.name_editor = text_editor::Content::with_text(&profile.name);
        self.url_editor = text_editor::Content::with_text(&profile.base_url);
        self.api_key_editor = text_editor::Content::with_text(&profile.api_key);
        self.model_editor = text_editor::Content::with_text(&profile.model);
        self.form_profile = profile.clone();
    }

    fn select_profile_index(&mut self, index: usize) {
        if let Some(profile) = self.settings_draft.providers.get(index).cloned() {
            self.editing_index = Some(index);
            self.load_form(&profile);
        }
    }

    fn upsert_form_into_draft(&mut self) -> Result<usize, String> {
        let profile = self.form_profile.normalized();
        profile.validate()?;

        if self
            .settings_draft
            .providers
            .iter()
            .enumerate()
            .any(|(i, existing)| Some(i) != self.editing_index && existing.name == profile.name)
        {
            return Err(format!(
                "Ya existe otro perfil llamado '{}'; usa un nombre distinto",
                profile.name
            ));
        }

        let index = match self.editing_index.filter(|&i| i < self.settings_draft.providers.len()) {
            Some(i) => {
                self.settings_draft.providers[i] = profile.clone();
                i
            }
            None => {
                self.settings_draft.providers.push(profile.clone());
                self.settings_draft.providers.len() - 1
            }
        };

        self.settings_draft.active_provider = profile.name;
        Ok(index)
    }

    fn persist_draft(&mut self) -> Result<(), String> {
        let normalized = self.settings_draft.normalized();
        normalized.save().map(|path| {
            eprintln!(
                "[traductor] configuración guardada en {}",
                path.display()
            );
            self.settings_draft = normalized.clone();
            self.config = normalized;
        })
    }

    fn settings_field_content(&self, field: SettingsField) -> &text_editor::Content {
        match field {
            SettingsField::Name => &self.name_editor,
            SettingsField::Url => &self.url_editor,
            SettingsField::ApiKey => &self.api_key_editor,
            SettingsField::Model => &self.model_editor,
        }
    }

    fn settings_field_content_mut(
        &mut self,
        field: SettingsField,
    ) -> &mut text_editor::Content {
        match field {
            SettingsField::Name => &mut self.name_editor,
            SettingsField::Url => &mut self.url_editor,
            SettingsField::ApiKey => &mut self.api_key_editor,
            SettingsField::Model => &mut self.model_editor,
        }
    }

    fn sync_form_from_field(&mut self, field: SettingsField) {
        match field {
            SettingsField::Name => self.form_profile.name = self.name_editor.text(),
            SettingsField::Url => self.form_profile.base_url = self.url_editor.text(),
            SettingsField::ApiKey => self.form_profile.api_key = self.api_key_editor.text(),
            SettingsField::Model => self.form_profile.model = self.model_editor.text(),
        }
    }

    fn paste_settings_field(&mut self, field: SettingsField) -> Task<Message> {
        if self.is_field_disabled(field) {
            return Task::none();
        }
        if let Some(clip) = read_wayland_clip(false) {
            self.apply_settings_paste(field, clip);
            Task::none()
        } else {
            clipboard::read().map(move |text| Message::SettingsFieldPasted { field, text })
        }
    }

    fn apply_settings_paste(&mut self, field: SettingsField, text: String) {
        if self.is_field_disabled(field) {
            return;
        }
        let text = sanitize_single_line(&text);
        self.settings_error = None;
        self.settings_notice = None;
        self.settings_field_content_mut(field)
            .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                Arc::new(text),
            )));
        self.sync_form_from_field(field);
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
        self.last_source = side;
        self.last_target = side.other();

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

fn provider_card<'a>(
    profile: &'a ProviderProfile,
    index: usize,
    selected: bool,
    active: bool,
) -> Element<'a, Message> {
    let marker = if active { "●" } else { "" };
    let top_row = row![
        text(profile.name.clone()).size(13),
        Space::new().width(Length::Fill),
        text(marker).size(9).color(TEXT_SECONDARY),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let content = column![top_row, text(profile.format.label()).size(10).color(TEXT_SECONDARY)]
        .spacing(1)
        .width(Length::Fill);

    let card = button(content)
        .width(Length::FillPortion(1))
        .padding([5, 14])
        .style(option_button(selected))
        .on_press(Message::SettingsSelectProvider(index));

    card.into()
}

fn unique_name(existing: &[ProviderProfile], base: &str) -> String {
    if !existing.iter().any(|p| p.name == base) {
        return base.to_string();
    }
    let mut counter = 2;
    loop {
        let candidate = format!("{} {}", base, counter);
        if !existing.iter().any(|p| p.name == candidate) {
            return candidate;
        }
        counter += 1;
    }
}

fn floating_icon_button(icon: Icon, msg: Message) -> Element<'static, Message> {
    button(
        container(make_icon(icon, TEXT_PRIMARY, 24.0))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .padding(0)
    .width(Length::Fixed(ACTION_BUTTON_SIZE))
    .height(Length::Fixed(ACTION_BUTTON_SIZE))
    .style(round_floating_button)
    .on_press(msg)
    .into()
}

fn sanitize_single_line(text: &str) -> String {
    text.chars()
        .map(|ch| if ch == '\n' || ch == '\r' { ' ' } else { ch })
        .collect()
}

fn bubble<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .padding(Padding {
            top: 8.0,
            right: 12.0,
            bottom: 8.0,
            left: 12.0,
        })
        .style(bubble_container)
        .into()
}

#[cfg(target_os = "linux")]
fn write_wayland_clip(text: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    if let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

#[cfg(not(target_os = "linux"))]
fn write_wayland_clip(_text: &str) {}

#[cfg(target_os = "linux")]
fn read_wayland_clip(primary: bool) -> Option<String> {
    std::env::var_os("WAYLAND_DISPLAY")?;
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

#[cfg(not(target_os = "linux"))]
fn read_wayland_clip(_primary: bool) -> Option<String> {
    None
}
