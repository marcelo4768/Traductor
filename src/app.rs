use crate::argos::{self, ArgosStatus};
use crate::config::{Config, ProviderFormat, TranslationMode};
use crate::providers;
use crate::theme_ui::*;
use crate::translation::{self, TranslationEvent};
use iced::event::{self, Event};
use iced::futures::StreamExt;
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, stack, text, text_editor, Space,
};
use iced::{clipboard, mouse, window, Alignment, Color, Element, Length, Padding, Subscription, Task};
use reqwest::Client;
use std::collections::VecDeque;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    Url,
    ApiKey,
    Model,
}

impl SettingsField {
    fn widget_id(self) -> iced::widget::Id {
        match self {
            SettingsField::Url => iced::widget::Id::new("settings_url"),
            SettingsField::ApiKey => iced::widget::Id::new("settings_api_key"),
            SettingsField::Model => iced::widget::Id::new("settings_model"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgosJob {
    InstallBase,
    InstallLanguage(String),
    UninstallLanguage(String),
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
    OpenSettings,
    SettingsMode(TranslationMode),
    SettingsFormat(ProviderFormat),
    SettingsFieldAction {
        field: SettingsField,
        action: text_editor::Action,
    },
    SettingsFieldFocus(SettingsField),
    SettingsFieldMenu(SettingsField),
    CloseSettingsFieldMenu,
    SettingsFieldPaste(SettingsField),
    SettingsFieldCopy(SettingsField),
    SettingsFieldPasted {
        field: SettingsField,
        text: Option<String>,
    },
    SettingsToggleShowApiKey,
    SettingsSave,
    ArgosStatusLoaded(ArgosStatus),
    ArgosToggleLanguage(String),
    ArgosJobFinished {
        job: ArgosJob,
        result: Result<String, String>,
    },
    ArgosClearNotice(String),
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
    settings_open: bool,
    settings_draft: Config,
    settings_error: Option<String>,
    url_editor: text_editor::Content,
    api_key_editor: text_editor::Content,
    model_editor: text_editor::Content,
    settings_menu: Option<(SettingsField, f32, f32)>,
    show_api_key: bool,
    argos_status: Option<ArgosStatus>,
    argos_queue: VecDeque<ArgosJob>,
    argos_active_job: Option<ArgosJob>,
    argos_installing_languages: Vec<String>,
    argos_removing_language: Option<String>,
    argos_notice: Option<String>,
    argos_auto_attempted: bool,
}

impl TranslatorApp {
    pub fn new() -> (Self, Task<Message>) {
        providers::init_crypto();
        let config = crate::config::load();
        let url_editor = text_editor::Content::with_text(&config.ai.base_url);
        let api_key_editor = text_editor::Content::with_text(&config.ai.api_key);
        let model_editor = text_editor::Content::with_text(&config.ai.model);
        let detect_argos_on_start = uses_argos(config.mode);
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
            is_maximized: false,
            context_menu: None,
            cursor_x: 100.0,
            cursor_y: 80.0,
            window_w: 1040.0,
            window_h: 660.0,
            settings_open: false,
            settings_error: None,
            url_editor,
            api_key_editor,
            model_editor,
            settings_menu: None,
            show_api_key: false,
            argos_status: None,
            argos_queue: VecDeque::new(),
            argos_active_job: None,
            argos_installing_languages: Vec::new(),
            argos_removing_language: None,
            argos_notice: None,
            argos_auto_attempted: false,
        };
        // [temporal verificación visual]
        if std::env::var_os("TRADUCTOR_VISUAL_CHECK").is_some() {
            app.left = text_editor::Content::with_text("hola mundo");
            app.right = text_editor::Content::with_text("hello world");
            app.left.perform(text_editor::Action::SelectAll);
            app.context_menu = Some((Side::Left, 300.0, 300.0));
        }
        let focus = iced::widget::operation::focus(Side::Left.editor_id());
        if detect_argos_on_start {
            let detect = Task::perform(argos::detect_status(), Message::ArgosStatusLoaded);
            (app, Task::batch([focus, detect]))
        } else {
            (app, focus)
        }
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
                    TranslationEvent::Started { engine } => {
                        eprintln!("[traductor] usando {}", engine.as_str());
                        self.translated.clear();
                        self.set_display(target, LOADING_HINT, true);
                    }
                    TranslationEvent::ProviderFailed {
                        engine,
                        error,
                        had_output,
                    } => {
                        eprintln!(
                            "[traductor] fallo en {} ({}): {}",
                            engine.as_str(),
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
                    TranslationEvent::Finished { engine } => {
                        eprintln!("[traductor] completado por {}", engine.as_str());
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
                self.show_api_key = false;
                self.reset_settings_fields();
                if self.argos_active_job.is_none() && self.argos_queue.is_empty() {
                    self.argos_auto_attempted = false;
                    self.argos_notice = None;
                }
                self.settings_open = true;
                Task::perform(argos::detect_status(), Message::ArgosStatusLoaded)
            }
            Message::SettingsMode(mode) => {
                let previous = self.settings_draft.mode;
                self.settings_draft.mode = mode;
                self.settings_error = None;
                if uses_argos(mode) {
                    if !uses_argos(previous) {
                        self.argos_auto_attempted = false;
                    }
                    if self.argos_status.is_none() {
                        return Task::perform(argos::detect_status(), Message::ArgosStatusLoaded);
                    }
                    if self.argos_active_job.is_none()
                        && self.argos_queue.is_empty()
                        && self.argos_needs_initial_base()
                    {
                        self.argos_auto_attempted = true;
                        return self.start_initial_base_install();
                    }
                }
                Task::none()
            }
            Message::SettingsFormat(format) => {
                let previous = self.settings_draft.ai.format;
                if previous != format {
                    let old_url = self.settings_draft.ai.base_url.clone();
                    let old_model = self.settings_draft.ai.model.clone();
                    let url = self.settings_draft.ai.base_url.trim();
                    if url.is_empty() || url == previous.default_base_url() {
                        self.settings_draft.ai.base_url = format.default_base_url().to_string();
                    }
                    let model = self.settings_draft.ai.model.trim();
                    if model.is_empty() || model == previous.default_model() {
                        self.settings_draft.ai.model = format.default_model().to_string();
                    }
                    self.settings_draft.ai.format = format;
                    if self.settings_draft.ai.base_url != old_url {
                        self.url_editor =
                            text_editor::Content::with_text(&self.settings_draft.ai.base_url);
                    }
                    if self.settings_draft.ai.model != old_model {
                        self.model_editor =
                            text_editor::Content::with_text(&self.settings_draft.ai.model);
                    }
                }
                self.settings_error = None;
                Task::none()
            }
            Message::SettingsFieldAction { field, action } => {
                self.settings_error = None;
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
                    self.sync_draft_from_field(field);
                }
                Task::none()
            }
            Message::SettingsFieldFocus(field) => {
                iced::widget::operation::focus(field.widget_id())
            }
            Message::SettingsFieldMenu(field) => {
                self.settings_menu = Some((field, self.cursor_x, self.cursor_y));
                iced::widget::operation::focus(field.widget_id())
            }
            Message::CloseSettingsFieldMenu => {
                self.settings_menu = None;
                Task::none()
            }
            Message::SettingsFieldPaste(field) => {
                self.settings_menu = None;
                self.paste_settings_field(field)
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
                Task::none()
            }
            Message::SettingsToggleShowApiKey => {
                self.show_api_key = !self.show_api_key;
                Task::none()
            }
            Message::SettingsSave => {
                let draft = self.settings_draft.normalized();
                if let Err(error) = draft.validate() {
                    self.settings_error = Some(error);
                    return Task::none();
                }
                self.settings_draft = draft.clone();
                match draft.save() {
                    Ok(path) => {
                        eprintln!(
                            "[traductor] configuración guardada en {}",
                            path.display()
                        );
                        self.config = draft;
                        self.settings_open = false;
                        self.settings_menu = None;
                        self.settings_error = None;
                    }
                    Err(error) => {
                        eprintln!(
                            "[traductor] error al guardar la configuración: {:#}",
                            error
                        );
                        self.settings_error = Some(error);
                    }
                }
                Task::none()
            }
            Message::ArgosStatusLoaded(status) => {
                self.argos_status = Some(status);
                if self.argos_active_job.is_none() {
                    if !self.argos_queue.is_empty() {
                        return self.start_next_argos_job();
                    }
                    if self.argos_needs_initial_base() {
                        self.argos_auto_attempted = true;
                        return self.start_initial_base_install();
                    }
                }
                Task::none()
            }
            Message::ArgosToggleLanguage(lang) => {
                self.argos_notice = None;
                if self.argos_installing_languages.contains(&lang) {
                    return self.set_argos_notice("Descargando...");
                }
                if self.argos_removing_language.as_deref() == Some(lang.as_str()) {
                    return self.set_argos_notice("Eliminando...");
                }
                let Some(status) = self.argos_status.clone() else {
                    return self.set_argos_notice("Comprobando...");
                };

                if status.installed_languages.contains(&lang) {
                    if self.argos_active_job.is_some() || !self.argos_queue.is_empty() {
                        return self.set_argos_notice("Espera...");
                    }
                    let removed_pairs = status
                        .installed_pairs
                        .iter()
                        .filter(|pair| pair_involves_language(pair, &lang))
                        .count();
                    if removed_pairs == 0 {
                        return Task::none();
                    }
                    if status.installed_pairs.len() <= removed_pairs {
                        return self.set_argos_notice("Mantén otro idioma");
                    }
                    self.argos_removing_language = Some(lang.clone());
                    self.argos_queue.push_back(ArgosJob::UninstallLanguage(lang));
                    self.start_next_argos_job()
                } else {
                    self.enqueue_install_language(lang)
                }
            }
            Message::ArgosJobFinished { job, result } => {
                self.argos_active_job = None;
                match &job {
                    ArgosJob::InstallBase => {
                        self.argos_installing_languages
                            .retain(|lang| lang != "en" && lang != "es");
                    }
                    ArgosJob::InstallLanguage(lang) => {
                        self.argos_installing_languages.retain(|item| item != lang);
                    }
                    ArgosJob::UninstallLanguage(lang) => {
                        if self.argos_removing_language.as_deref() == Some(lang.as_str()) {
                            self.argos_removing_language = None;
                        }
                    }
                }

                let detect = Task::perform(argos::detect_status(), Message::ArgosStatusLoaded);
                match result {
                    Ok(message) => {
                        eprintln!("[traductor] Argos: {}", message);
                        detect
                    }
                    Err(error) => {
                        eprintln!("[traductor] tarea de Argos fallida: {}", error);
                        let notice = self.set_argos_notice("Error");
                        Task::batch([detect, notice])
                    }
                }
            }
            Message::ArgosClearNotice(text) => {
                if self.argos_notice.as_deref() == Some(text.as_str()) {
                    self.argos_notice = None;
                }
                Task::none()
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
            .padding(10)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(root_container);

        let corners_overlay = self.corners_overlay();

        let gear_button = button(
            container(make_icon(Icon::Settings, TEXT_SECONDARY, 22.0))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .padding(0)
        .width(Length::Fixed(44.0))
        .height(Length::Fixed(44.0))
        .style(round_floating_button)
        .on_press(Message::OpenSettings);

        let gear_layer: Element<'_, Message> = container(
            column![
                Space::new().height(Length::Fill),
                row![Space::new().width(Length::Fill), gear_button],
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: 18.0,
            bottom: 18.0,
            left: 0.0,
        })
        .into();

        let mut root: Element<'_, Message> = stack![content, corners_overlay, gear_layer]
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

        let save_button = button(text("← Guardar").size(14))
            .padding([6, 12])
            .style(bubble_button)
            .on_press(Message::SettingsSave);

        let top_bar = row![save_button, drag_area, self.window_controls()]
            .spacing(10)
            .align_y(Alignment::Center);

        let centered_content = container(self.settings_content())
            .width(Length::Fill)
            .max_width(760.0);

        let settings_scroll = scrollable(
            container(centered_content)
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .padding(Padding {
                    top: 4.0,
                    right: 20.0,
                    bottom: 20.0,
                    left: 20.0,
                }),
        )
        .width(Length::Fill)
        .height(Length::Fill);

        let settings_root = container(
            column![top_bar, settings_scroll]
                .spacing(10)
                .padding(10)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(root_container);

        let mut root: Element<'_, Message> = stack![settings_root, self.corners_overlay()]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();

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

    fn settings_field_widget(&self, field: SettingsField) -> Element<'_, Message> {
        let masked = field == SettingsField::ApiKey && !self.show_api_key;
        let editor = text_editor(self.settings_field_content(field))
            .id(field.widget_id())
            .on_action(move |action| Message::SettingsFieldAction { field, action })
            .style(move |theme, status| settings_editor_style(masked, theme, status))
            .size(14)
            .padding([10, 12])
            .wrapping(iced::widget::text::Wrapping::None)
            .height(Length::Fixed(46.0));

        let field_element: Element<'_, Message> = if masked {
            let stars = "*".repeat(self.settings_draft.ai.api_key.chars().count());
            let overlay = container(text(stars).size(14).color(TEXT_PRIMARY))
                .width(Length::Fill)
                .height(Length::Fixed(46.0))
                .padding([10, 12]);
            stack![editor, overlay]
                .width(Length::Fill)
                .height(Length::Fixed(46.0))
                .into()
        } else {
            editor.into()
        };

        mouse_area(field_element)
            .on_press(Message::SettingsFieldFocus(field))
            .on_right_press(Message::SettingsFieldMenu(field))
            .into()
    }

    fn settings_content(&self) -> Element<'_, Message> {
        let make_option =
            |label: &'static str, selected: bool, message: Message| -> Element<'_, Message> {
                button(text(label).size(14))
                    .width(Length::Fill)
                    .padding([8, 10])
                    .style(option_button(selected))
                    .on_press(message)
                    .into()
            };

        let mode = self.settings_draft.mode;
        let mode_row = row![
            make_option(
                "Solo IA",
                mode == TranslationMode::AiOnly,
                Message::SettingsMode(TranslationMode::AiOnly),
            ),
            make_option(
                "Solo Argos",
                mode == TranslationMode::ArgosOnly,
                Message::SettingsMode(TranslationMode::ArgosOnly),
            ),
            make_option(
                "IA + Argos",
                mode == TranslationMode::AiWithArgosFallback,
                Message::SettingsMode(TranslationMode::AiWithArgosFallback),
            ),
        ]
        .spacing(8)
        .width(Length::Fill);

        let mode_section = column![
            text("Motor").size(13).color(TEXT_SECONDARY),
            mode_row,
        ]
        .spacing(8)
        .width(Length::Fill);

        let format = self.settings_draft.ai.format;
        let provider_grid = column![
            row![
                make_option(
                    ProviderFormat::OpenAi.label(),
                    format == ProviderFormat::OpenAi,
                    Message::SettingsFormat(ProviderFormat::OpenAi),
                ),
                make_option(
                    ProviderFormat::Anthropic.label(),
                    format == ProviderFormat::Anthropic,
                    Message::SettingsFormat(ProviderFormat::Anthropic),
                ),
            ]
            .spacing(8)
            .width(Length::Fill),
            row![
                make_option(
                    ProviderFormat::Gemini.label(),
                    format == ProviderFormat::Gemini,
                    Message::SettingsFormat(ProviderFormat::Gemini),
                ),
                make_option(
                    ProviderFormat::Ollama.label(),
                    format == ProviderFormat::Ollama,
                    Message::SettingsFormat(ProviderFormat::Ollama),
                ),
            ]
            .spacing(8)
            .width(Length::Fill),
            row![
                make_option(
                    ProviderFormat::Custom.label(),
                    format == ProviderFormat::Custom,
                    Message::SettingsFormat(ProviderFormat::Custom),
                ),
                Space::new().width(Length::Fill),
            ]
            .spacing(8)
            .width(Length::Fill),
        ]
        .spacing(8)
        .width(Length::Fill);

        let provider_section = column![
            text("Proveedor").size(13).color(TEXT_SECONDARY),
            provider_grid,
        ]
        .spacing(8)
        .width(Length::Fill);

        let url_field = column![
            text("URL").size(13).color(TEXT_SECONDARY),
            self.settings_field_widget(SettingsField::Url),
        ]
        .spacing(6)
        .width(Length::Fill);

        let api_key_field = column![
            text("API Key").size(13).color(TEXT_SECONDARY),
            row![
                self.settings_field_widget(SettingsField::ApiKey),
                button(text(if self.show_api_key { "Ocultar" } else { "Mostrar" }).size(13))
                    .padding([10, 12])
                    .style(bubble_button)
                    .on_press(Message::SettingsToggleShowApiKey),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(6)
        .width(Length::Fill);

        let model_field = column![
            text("Modelo").size(13).color(TEXT_SECONDARY),
            self.settings_field_widget(SettingsField::Model),
        ]
        .spacing(6)
        .width(Length::Fill);

        let lang_button = |option: argos::LanguageOption| -> Element<'_, Message> {
            let installed = self.argos_status.as_ref().is_some_and(|status| {
                status
                    .installed_languages
                    .iter()
                    .any(|lang| lang == option.code)
            });
            let downloading = self
                .argos_installing_languages
                .iter()
                .any(|lang| lang == option.code);
            let removing = self.argos_removing_language.as_deref() == Some(option.code);
            let indicator = if downloading {
                "Descargando..."
            } else if removing {
                "Eliminando..."
            } else if installed {
                "✓"
            } else {
                ""
            };
            let active = installed || downloading || removing;

            button(
                row![
                    text(option.label).size(14),
                    Space::new().width(Length::Fill),
                    text(indicator).size(12).color(if active {
                        Color::WHITE
                    } else {
                        TEXT_SECONDARY
                    }),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(option_button(active))
            .on_press(Message::ArgosToggleLanguage(option.code.to_string()))
            .into()
        };

        let language_grid = column![
            row![
                lang_button(argos::SUPPORTED_LANGUAGES[0]),
                lang_button(argos::SUPPORTED_LANGUAGES[1]),
            ]
            .spacing(8)
            .width(Length::Fill),
            row![
                lang_button(argos::SUPPORTED_LANGUAGES[2]),
                lang_button(argos::SUPPORTED_LANGUAGES[3]),
            ]
            .spacing(8)
            .width(Length::Fill),
            row![
                lang_button(argos::SUPPORTED_LANGUAGES[4]),
                lang_button(argos::SUPPORTED_LANGUAGES[5]),
            ]
            .spacing(8)
            .width(Length::Fill),
            row![
                lang_button(argos::SUPPORTED_LANGUAGES[6]),
                lang_button(argos::SUPPORTED_LANGUAGES[7]),
            ]
            .spacing(8)
            .width(Length::Fill),
        ]
        .spacing(8)
        .width(Length::Fill);

        let mut argos_column = column![
            text("Respaldo Offline").size(14).color(TEXT_PRIMARY),
            language_grid,
        ]
        .spacing(10)
        .width(Length::Fill);
        if let Some(notice) = &self.argos_notice {
            argos_column = argos_column.push(text(notice).size(12).color(
                if notice == "Error" {
                    ERROR_COLOR
                } else {
                    TEXT_SECONDARY
                },
            ));
        }
        let argos_bubble = bubble(argos_column);

        let mut content = column![
            mode_section,
            provider_section,
            url_field,
            api_key_field,
            model_field,
            argos_bubble,
        ]
        .spacing(14)
        .width(Length::Fill);

        if let Some(error) = &self.settings_error {
            content = content.push(bubble(text(error).size(13).color(ERROR_COLOR)));
        }

        content.into()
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

    fn active_argos_mode(&self) -> TranslationMode {
        if self.settings_open {
            self.settings_draft.mode
        } else {
            self.config.mode
        }
    }

    fn argos_needs_initial_base(&self) -> bool {
        uses_argos(self.active_argos_mode())
            && !self.argos_auto_attempted
            && self.argos_active_job.is_none()
            && self.argos_queue.is_empty()
            && self.argos_installing_languages.is_empty()
            && self
                .argos_status
                .as_ref()
                .is_some_and(|status| status.installed_pairs.is_empty())
    }

    fn argos_installed_languages(&self) -> Vec<String> {
        self.argos_status
            .as_ref()
            .map(|status| status.installed_languages.clone())
            .unwrap_or_default()
    }

    fn start_initial_base_install(&mut self) -> Task<Message> {
        for code in ["en", "es"] {
            if !self
                .argos_installing_languages
                .iter()
                .any(|lang| lang == code)
            {
                self.argos_installing_languages.push(code.to_string());
            }
        }
        self.argos_queue.push_back(ArgosJob::InstallBase);
        self.start_next_argos_job()
    }

    fn enqueue_install_language(&mut self, lang: String) -> Task<Message> {
        let installed = self.argos_installed_languages();
        let base_needed = installed.is_empty()
            && !self
                .argos_installing_languages
                .iter()
                .any(|item| item == "en" || item == "es")
            && !self
                .argos_queue
                .iter()
                .any(|job| matches!(job, ArgosJob::InstallBase));

        if base_needed {
            for code in ["en", "es"] {
                if !self
                    .argos_installing_languages
                    .iter()
                    .any(|item| item == code)
                {
                    self.argos_installing_languages.push(code.to_string());
                }
            }
            self.argos_queue.push_back(ArgosJob::InstallBase);
        }

        let covered_by_base =
            installed.is_empty() && (lang == "en" || lang == "es");
        if !covered_by_base && !self.argos_installing_languages.contains(&lang) {
            self.argos_installing_languages.push(lang.clone());
            self.argos_queue.push_back(ArgosJob::InstallLanguage(lang));
        }

        self.start_next_argos_job()
    }

    fn start_next_argos_job(&mut self) -> Task<Message> {
        if self.argos_active_job.is_some() {
            return Task::none();
        }
        let Some(job) = self.argos_queue.pop_front() else {
            return Task::none();
        };
        self.argos_active_job = Some(job.clone());
        let existing = self.argos_installed_languages();
        let message_job = job.clone();

        match job {
            ArgosJob::InstallBase => Task::perform(
                argos::install_language("es", &[]),
                move |result| Message::ArgosJobFinished {
                    job: message_job,
                    result,
                },
            ),
            ArgosJob::InstallLanguage(lang) => {
                let lang_to_install = lang.clone();
                let existing_languages = existing.clone();
                Task::perform(
                    async move {
                        argos::install_language(&lang_to_install, &existing_languages).await
                    },
                    move |result| Message::ArgosJobFinished {
                        job: message_job,
                        result,
                    },
                )
            }
            ArgosJob::UninstallLanguage(lang) => {
                let lang_to_remove = lang.clone();
                Task::perform(
                    async move { argos::uninstall_language(&lang_to_remove).await },
                    move |result| Message::ArgosJobFinished {
                        job: message_job,
                        result,
                    },
                )
            }
        }
    }

    fn set_argos_notice(&mut self, text: impl Into<String>) -> Task<Message> {
        let text = text.into();
        self.argos_notice = Some(text.clone());
        Task::perform(tokio::time::sleep(Duration::from_secs(3)), move |_| {
            Message::ArgosClearNotice(text)
        })
    }

    fn reset_settings_fields(&mut self) {
        let ai = self.settings_draft.ai.clone();
        self.url_editor = text_editor::Content::with_text(&ai.base_url);
        self.api_key_editor = text_editor::Content::with_text(&ai.api_key);
        self.model_editor = text_editor::Content::with_text(&ai.model);
    }

    fn settings_field_content(&self, field: SettingsField) -> &text_editor::Content {
        match field {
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
            SettingsField::Url => &mut self.url_editor,
            SettingsField::ApiKey => &mut self.api_key_editor,
            SettingsField::Model => &mut self.model_editor,
        }
    }

    fn sync_draft_from_field(&mut self, field: SettingsField) {
        match field {
            SettingsField::Url => self.settings_draft.ai.base_url = self.url_editor.text(),
            SettingsField::ApiKey => self.settings_draft.ai.api_key = self.api_key_editor.text(),
            SettingsField::Model => self.settings_draft.ai.model = self.model_editor.text(),
        }
    }

    fn paste_settings_field(&mut self, field: SettingsField) -> Task<Message> {
        if let Some(clip) = read_wayland_clip(false) {
            self.apply_settings_paste(field, clip);
            Task::none()
        } else {
            clipboard::read().map(move |text| Message::SettingsFieldPasted { field, text })
        }
    }

    fn apply_settings_paste(&mut self, field: SettingsField, text: String) {
        let text = sanitize_single_line(&text);
        self.settings_error = None;
        self.settings_field_content_mut(field)
            .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                Arc::new(text),
            )));
        self.sync_draft_from_field(field);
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

fn uses_argos(mode: TranslationMode) -> bool {
    matches!(
        mode,
        TranslationMode::ArgosOnly | TranslationMode::AiWithArgosFallback
    )
}

fn pair_involves_language(pair: &str, lang: &str) -> bool {
    pair.split_once(':')
        .is_some_and(|(from, to)| from == lang || to == lang)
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
            top: 10.0,
            right: 14.0,
            bottom: 10.0,
            left: 14.0,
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
