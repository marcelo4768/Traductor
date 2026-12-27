//! Lógica de traducción bidireccional Español <-> Inglés. Independiente de la
//! UI: expone un `Stream` de eventos.

use crate::argos;
use crate::config::{Config, EngineKind, TranslationMode};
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
        engine: EngineKind,
    },
    Delta {
        text: String,
    },
    ProviderFailed {
        engine: EngineKind,
        error: String,
        had_output: bool,
    },
    Finished {
        engine: EngineKind,
    },
    AllFailed(String),
}

/// Filtra en vivo bloques `<think>...</think>` que algunos modelos incluyen
/// literalmente dentro del contenido, incluso si las etiquetas llegan
/// partidas entre varios fragmentos del streaming.
#[derive(Default)]
struct ThinkFilter {
    buf: String,
    inside: bool,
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

/// Crea un stream de eventos de traducción para la configuración actual.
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

    match config.mode {
        TranslationMode::AiOnly => {
            if let Err((error, had_output)) =
                run_ai(&client, &config, &text, &cancel, &mut sender).await
            {
                if cancel.is_cancelled() {
                    return;
                }
                let message = format!("IA: {}", error);
                let _ = sender
                    .send(TranslationEvent::ProviderFailed {
                        engine: EngineKind::Ai,
                        error: message.clone(),
                        had_output,
                    })
                    .await;
                let _ = sender.send(TranslationEvent::AllFailed(message)).await;
            }
        }
        TranslationMode::ArgosOnly => {
            if let Err(error) = run_argos(&text, &cancel, &mut sender).await {
                if cancel.is_cancelled() {
                    return;
                }
                let message = format!("Argos: {}", error);
                let _ = sender
                    .send(TranslationEvent::ProviderFailed {
                        engine: EngineKind::Argos,
                        error: message.clone(),
                        had_output: false,
                    })
                    .await;
                let _ = sender.send(TranslationEvent::AllFailed(message)).await;
            }
        }
        TranslationMode::AiWithArgosFallback => {
            if let Err((ai_error, had_output)) =
                run_ai(&client, &config, &text, &cancel, &mut sender).await
            {
                if cancel.is_cancelled() {
                    return;
                }
                let ai_message = format!("IA: {}", ai_error);
                let _ = sender
                    .send(TranslationEvent::ProviderFailed {
                        engine: EngineKind::Ai,
                        error: ai_message.clone(),
                        had_output,
                    })
                    .await;

                if let Err(argos_error) = run_argos(&text, &cancel, &mut sender).await {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let argos_message = format!("Argos: {}", argos_error);
                    let _ = sender
                        .send(TranslationEvent::ProviderFailed {
                            engine: EngineKind::Argos,
                            error: argos_message.clone(),
                            had_output: false,
                        })
                        .await;
                    let combined = format!("{}\n{}", ai_message, argos_message);
                    let _ = sender.send(TranslationEvent::AllFailed(combined)).await;
                }
            }
        }
    }
}

async fn run_ai(
    client: &Client,
    config: &Config,
    text: &str,
    cancel: &CancellationToken,
    sender: &mut mpsc::Sender<TranslationEvent>,
) -> Result<(), (String, bool)> {
    let _ = sender
        .send(TranslationEvent::Started {
            engine: EngineKind::Ai,
        })
        .await;
    if cancel.is_cancelled() {
        return Err(("traducción cancelada".into(), false));
    }

    let system_prompt = config
        .system_prompt
        .as_deref()
        .map(str::trim)
        .filter(|prompt| !prompt.is_empty())
        .unwrap_or(SYSTEM_PROMPT);

    let mut had_output = false;
    let mut think_filter = ThinkFilter::default();
    let result = providers::stream_completion(
        client,
        &config.ai,
        system_prompt,
        text,
        cancel,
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
                    let _ = sender
                        .send(TranslationEvent::Delta { text: clean })
                        .await;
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
            had_output = true;
            let _ = sender
                .send(TranslationEvent::Delta { text: clean })
                .await;
        }
    }

    if cancel.is_cancelled() {
        return Err(("traducción cancelada".into(), had_output));
    }

    match result {
        Ok(()) if had_output => {
            let _ = sender
                .send(TranslationEvent::Finished {
                    engine: EngineKind::Ai,
                })
                .await;
            Ok(())
        }
        Ok(()) => Err((
            "la respuesta del proveedor no contiene texto utilizable".into(),
            false,
        )),
        Err(error) => Err((format!("{:#}", error), had_output)),
    }
}

async fn run_argos(
    text: &str,
    cancel: &CancellationToken,
    sender: &mut mpsc::Sender<TranslationEvent>,
) -> Result<(), String> {
    let _ = sender
        .send(TranslationEvent::Started {
            engine: EngineKind::Argos,
        })
        .await;
    if cancel.is_cancelled() {
        return Err("traducción cancelada".into());
    }

    let translated = argos::translate(text, cancel).await?;
    if cancel.is_cancelled() {
        return Err("traducción cancelada".into());
    }

    let _ = sender
        .send(TranslationEvent::Delta { text: translated })
        .await;
    let _ = sender
        .send(TranslationEvent::Finished {
            engine: EngineKind::Argos,
        })
        .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    #[ignore = "requiere un proveedor real configurado"]
    async fn streams_translation_with_configured_provider() {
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
