//! Lógica de traducción bidireccional Español <-> Inglés con fallback entre
//! proveedores. Independiente de la UI: expone un `Stream` de eventos.

use crate::config::{Config, ProviderKind};
use crate::providers;
use iced::futures::channel::mpsc;
use iced::futures::stream::{self, Stream, StreamExt};
use iced::futures::SinkExt;
use reqwest::Client;
use tokio_util::sync::CancellationToken;

/// Prompt estricto: detección automática y salida exclusivamente con la traducción.
pub const SYSTEM_PROMPT: &str = "You are a precise bidirectional translator between Spanish and English.\n\
Detect the language of the user's input: if it is Spanish, translate it into natural, accurate English; \
if it is English, translate it into natural, accurate Spanish.\n\
Output ONLY the translated text. Do not include explanations, quotation marks, labels, greetings, \
markdown code fences, or any extra commentary. Preserve line breaks.";

#[derive(Debug, Clone)]
pub enum TranslationEvent {
    Started {
        provider: ProviderKind,
    },
    Delta {
        text: String,
    },
    ProviderFailed {
        provider: ProviderKind,
        error: String,
        had_output: bool,
    },
    Finished {
        provider: ProviderKind,
    },
    AllFailed(String),
}

/// Filtra en vivo bloques `<think>...</think>` que algunos modelos (p. ej. Qwen 3
/// vía OpenRouter) incluyen literalmente dentro de `delta.content`, incluso si
/// las etiquetas llegan partidas entre varios fragmentos del streaming.
struct ThinkFilter {
    buf: String,
    inside: bool,
}

impl Default for ThinkFilter {
    fn default() -> Self {
        Self {
            buf: String::new(),
            inside: false,
        }
    }
}

fn trailing_prefix_len(buf: &str, tag: &str) -> usize {
    let max = tag.len().min(buf.len());
    for n in (1..=max).rev() {
        if let Some(tail) = buf.get(buf.len() - n..) {
            if tag.starts_with(tail) {
                return n;
            }
        }
    }
    0
}

impl ThinkFilter {
    fn feed(&mut self, chunk: &str, emit: &mut impl FnMut(&str)) {
        if chunk.is_empty() {
            return;
        }
        self.buf.push_str(chunk);

        loop {
            let tag = if self.inside { "</think>" } else { "<think>" };
            if let Some(pos) = self.buf.find(tag) {
                if !self.inside {
                    emit(&self.buf[..pos]);
                }
                self.buf.drain(..pos + tag.len());
                self.inside = !self.inside;
                continue;
            }

            // Conserva el sufijo que aún podría ser el inicio de una etiqueta.
            let keep = trailing_prefix_len(&self.buf, tag);
            let mut end = self.buf.len() - keep;
            while !self.buf.is_char_boundary(end) {
                end -= 1;
            }
            if end > 0 {
                if !self.inside {
                    emit(&self.buf[..end]);
                }
                self.buf.drain(..end);
            }
            break;
        }
    }

    fn finish(&mut self, emit: &mut impl FnMut(&str)) {
        if !self.inside && !self.buf.is_empty() {
            emit(&self.buf);
        }
        self.buf.clear();
        self.inside = false;
    }
}

/// Crea un stream de eventos de traducción, probando los proveedores activos en
/// orden hasta que uno complete la respuesta.
pub fn translation_stream(
    client: Client,
    config: Config,
    text: String,
    cancel: CancellationToken,
) -> impl Stream<Item = TranslationEvent> {
    let (sender, receiver) = mpsc::channel(32);
    let runner = stream::once(run(client, config, text, cancel, sender))
        .filter_map(|_| async { None });
    stream::select(receiver, runner)
}

async fn run(
    client: Client,
    config: Config,
    text: String,
    cancel: CancellationToken,
    mut sender: mpsc::Sender<TranslationEvent>,
) {
    if text.trim().is_empty() {
        return;
    }

    let providers = config.active_providers();
    if providers.is_empty() {
        let _ = sender
            .send(TranslationEvent::AllFailed(
                "No hay proveedores configurados: completa config.toml".into(),
            ))
            .await;
        return;
    }

    let system_prompt = config.system_prompt.as_deref().unwrap_or(SYSTEM_PROMPT);
    let mut errors: Vec<String> = Vec::new();

    for provider in &providers {
        if cancel.is_cancelled() {
            return;
        }

        let _ = sender
            .send(TranslationEvent::Started {
                provider: provider.kind,
            })
            .await;

        let mut had_output = false;
        let mut think_filter = ThinkFilter::default();
        let result = providers::stream_completion(
            &client,
            provider,
            system_prompt,
            &text,
            &cancel,
            |delta| {
                let mut clean_chunks: Vec<String> = Vec::new();
                think_filter.feed(&delta, &mut |clean| {
                    if !clean.is_empty() {
                        clean_chunks.push(clean.to_string());
                    }
                });
                if !clean_chunks.is_empty() {
                    had_output = true;
                }
                let mut sender = sender.clone();
                async move {
                    for clean in clean_chunks {
                        let _ = sender.send(TranslationEvent::Delta { text: clean }).await;
                    }
                }
            },
        )
        .await;

        if result.is_ok() {
            let mut tail: Vec<String> = Vec::new();
            think_filter.finish(&mut |clean| {
                if !clean.is_empty() {
                    tail.push(clean.to_string());
                }
            });
            for clean in tail {
                let _ = sender.send(TranslationEvent::Delta { text: clean }).await;
            }
        }

        if cancel.is_cancelled() {
            return;
        }

        match result {
            Ok(()) => {
                let _ = sender
                    .send(TranslationEvent::Finished {
                        provider: provider.kind,
                    })
                    .await;
                return;
            }
            Err(e) => {
                let message = format!("{}", e);
                errors.push(message.clone());
                let _ = sender
                    .send(TranslationEvent::ProviderFailed {
                        provider: provider.kind,
                        error: message,
                        had_output,
                    })
                    .await;
            }
        }
    }

    let _ = sender
        .send(TranslationEvent::AllFailed(errors.join(" | ")))
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProviderKind;

    #[test]
    fn config_uses_configured_fallback_order() {
        let raw = r#"
            providers = ["openrouter", "ollama", "groq"]
            [openrouter]
            api_key = "sk-or-test"
            [groq]
            api_key = ""
            [ollama]
            enabled = true
        "#;
        let cfg: Config = toml::from_str(raw).unwrap();
        let active: Vec<ProviderKind> = cfg
            .active_providers()
            .into_iter()
            .map(|p| p.kind)
            .collect();
        assert_eq!(active, vec![ProviderKind::OpenRouter]);
    }

    #[test]
    fn prompt_is_strict_and_bidirectional() {
        assert!(SYSTEM_PROMPT.contains("Spanish"));
        assert!(SYSTEM_PROMPT.contains("English"));
        assert!(SYSTEM_PROMPT.contains("ONLY"));
        assert!(SYSTEM_PROMPT.contains("quotation marks"));
        assert!(SYSTEM_PROMPT.contains("greetings"));
    }

    #[test]
    fn think_filter_drops_tags_split_across_chunks() {
        let mut filter = ThinkFilter::default();
        let mut out = String::new();
        for chunk in [
            "<thi", "nk>razon", "amiento interno</thi", "nk>Hello", ", ", "world!",
        ] {
            filter.feed(chunk, &mut |clean| out.push_str(clean));
        }
        filter.finish(&mut |clean| out.push_str(clean));
        assert_eq!(out, "Hello, world!");
    }

    #[test]
    fn think_filter_keeps_text_without_think_tags() {
        let mut filter = ThinkFilter::default();
        let mut out = String::new();
        for chunk in ["Hola", ", ¿có", "mo estás?"] {
            filter.feed(chunk, &mut |clean| out.push_str(clean));
        }
        filter.finish(&mut |clean| out.push_str(clean));
        assert_eq!(out, "Hola, ¿cómo estás?");
    }

    #[tokio::test]
    #[ignore = "requiere proveedor local configurado"]
    async fn streams_translation_with_ollama() {
        providers::init_crypto();
        let cfg = Config::default();
        let client = providers::http_client().unwrap();
        let cancel = CancellationToken::new();
        let mut translated = String::new();
        let mut chunks = 0usize;

        let mut events = Box::pin(translation_stream(
            client,
            cfg,
            "Hola, ¿cómo estás?".into(),
            cancel,
        ));
        while let Some(event) = events.next().await {
            match event {
                TranslationEvent::Delta { text } => {
                    translated.push_str(&text);
                    chunks += 1;
                }
                TranslationEvent::AllFailed(err) => panic!("traducción fallida: {}", err),
                _ => {}
            }
        }

        assert!(chunks > 1, "la traducción debe llegar en streaming");
        assert_eq!(translated.trim(), "Hello, how are you?");
    }
}
