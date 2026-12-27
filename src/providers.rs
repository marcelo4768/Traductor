use crate::config::{AiConfig, ProviderFormat};
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Client, Response};
use serde_json::{json, Value};
use std::fmt;
use std::future::Future;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct ProviderError {
    pub message: String,
}

impl ProviderError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProviderError {}

pub fn init_crypto() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

pub fn http_client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
}

fn auth_header_value(value: &str, label: &str) -> Result<HeaderValue, ProviderError> {
    HeaderValue::from_str(value)
        .map_err(|err| ProviderError::new(format!("{} inválido: {:#}", label, err)))
}

fn endpoint_url(ai: &AiConfig) -> Result<String, ProviderError> {
    let base = ai.base_url.trim().trim_end_matches('/');
    let model = ai.model.trim();

    if base.is_empty() {
        return Err(ProviderError::new("URL vacía"));
    }
    if model.is_empty() {
        return Err(ProviderError::new("Modelo vacío"));
    }

    let url = match ai.format {
        ProviderFormat::OpenAi => {
            if base.ends_with("/chat/completions") {
                base.to_string()
            } else {
                format!("{}/chat/completions", base)
            }
        }
        ProviderFormat::Anthropic => {
            if base.ends_with("/messages") {
                base.to_string()
            } else if base.ends_with("/v1") {
                format!("{}/messages", base)
            } else {
                format!("{}/v1/messages", base)
            }
        }
        ProviderFormat::Gemini => {
            if base.contains(":streamGenerateContent") {
                base.to_string()
            } else if let Some(prefix) = base.strip_suffix(":generateContent") {
                format!("{}:streamGenerateContent?alt=sse", prefix)
            } else {
                let model = model.trim_start_matches("models/");
                format!("{}/models/{}:streamGenerateContent?alt=sse", base, model)
            }
        }
        ProviderFormat::Ollama => {
            if base.ends_with("/api/chat") {
                base.to_string()
            } else {
                let root = base.strip_suffix("/v1").unwrap_or(base);
                format!("{}/api/chat", root)
            }
        }
        ProviderFormat::Custom => base.to_string(),
    };

    Ok(url)
}

fn build_headers(ai: &AiConfig) -> Result<HeaderMap, ProviderError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(
        header::ACCEPT,
        HeaderValue::from_static("text/event-stream, application/x-ndjson, application/json"),
    );
    headers.insert(header::USER_AGENT, HeaderValue::from_static("traductor/0.1"));

    let key = ai.api_key.trim();
    match ai.format {
        ProviderFormat::OpenAi | ProviderFormat::Custom | ProviderFormat::Ollama => {
            if !key.is_empty() {
                headers.insert(
                    header::AUTHORIZATION,
                    auth_header_value(&format!("Bearer {}", key), "API Key")?,
                );
            }
        }
        ProviderFormat::Anthropic => {
            headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
            if !key.is_empty() {
                headers.insert("x-api-key", auth_header_value(key, "API Key")?);
            }
        }
        ProviderFormat::Gemini => {
            if !key.is_empty() {
                headers.insert("x-goog-api-key", auth_header_value(key, "API Key")?);
            }
        }
    }

    Ok(headers)
}

fn build_body(ai: &AiConfig, system_prompt: &str, user_text: &str) -> Value {
    let model = ai.model.trim();
    match ai.format {
        ProviderFormat::OpenAi | ProviderFormat::Custom => json!({
            "model": model,
            "stream": true,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_text }
            ]
        }),
        ProviderFormat::Anthropic => json!({
            "model": model,
            "max_tokens": 4096,
            "temperature": 0.2,
            "stream": true,
            "system": system_prompt,
            "messages": [
                { "role": "user", "content": user_text }
            ]
        }),
        ProviderFormat::Gemini => json!({
            "system_instruction": {
                "parts": [{ "text": system_prompt }]
            },
            "contents": [
                { "role": "user", "parts": [{ "text": user_text }] }
            ],
            "generationConfig": {
                "temperature": 0.2
            }
        }),
        ProviderFormat::Ollama => json!({
            "model": model,
            "stream": true,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_text }
            ],
            "options": {
                "temperature": 0.2
            }
        }),
    }
}

fn extract_content(value: &Value) -> Result<Option<&str>, String> {
    if let Some(error) = value.get("error") {
        let msg = error
            .get("message")
            .and_then(|m| m.as_str())
            .or_else(|| error.as_str())
            .unwrap_or("error del proveedor");
        return Err(msg.to_string());
    }

    Ok(value
        .pointer("/choices/0/delta/content")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/choices/0/message/content").and_then(Value::as_str))
        .or_else(|| value.pointer("/choices/0/text").and_then(Value::as_str))
        .or_else(|| value.pointer("/message/content").and_then(Value::as_str))
        .or_else(|| value.pointer("/response").and_then(Value::as_str))
        .or_else(|| value.pointer("/delta/text").and_then(Value::as_str))
        .or_else(|| value.pointer("/content/0/text").and_then(Value::as_str))
        .or_else(|| value.pointer("/content_block/text").and_then(Value::as_str))
        .or_else(|| {
            value
                .pointer("/candidates/0/content/parts/0/text")
                .and_then(Value::as_str)
        }))
}

fn content_from_value(value: &Value) -> Result<Option<String>, String> {
    if let Value::Array(items) = value {
        let mut output = String::new();
        for item in items {
            if let Some(text) = extract_content(item)? {
                output.push_str(text);
            }
        }
        if output.is_empty() {
            Ok(None)
        } else {
            Ok(Some(output))
        }
    } else {
        Ok(extract_content(value)?.map(str::to_string))
    }
}

fn cancelled() -> ProviderError {
    ProviderError::new("traducción cancelada")
}

pub async fn stream_completion<F, Fut>(
    client: &Client,
    ai: &AiConfig,
    system_prompt: &str,
    user_text: &str,
    cancel: &CancellationToken,
    mut on_delta: F,
) -> Result<(), ProviderError>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = ()>,
{
    let url = endpoint_url(ai)?;
    let headers = build_headers(ai)?;
    let body = build_body(ai, system_prompt, user_text);

    let req = client
        .post(&url)
        .headers(headers)
        .json(&body)
        .build()
        .map_err(|err| {
            ProviderError::new(format!(
                "no se pudo construir la petición HTTP para {}: {:#}",
                url, err
            ))
        })?;

    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(cancelled()),
        res = client.execute(req) => res.map_err(|err| ProviderError::new(format!(
            "error de red al conectar con {}: {:#}",
            url, err
        )))?,
    };

    let status = response.status();
    if !status.is_success() {
        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled()),
            text = response.text() => text.unwrap_or_default(),
        };
        let detail = body_text.trim();
        let message = if detail.is_empty() {
            format!("HTTP {} desde {}", status, url)
        } else {
            format!("HTTP {} desde {}: {}", status, url, detail)
        };
        return Err(ProviderError::new(message));
    }

    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let is_streaming = ai.format == ProviderFormat::Ollama
        || content_type.contains("text/event-stream")
        || content_type.contains("ndjson");

    if !is_streaming {
        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled()),
            text = response.text() => text.map_err(|err| ProviderError::new(format!(
                "error leyendo la respuesta de {}: {:#}",
                url, err
            )))?,
        };
        let value: Value = serde_json::from_str(&body_text).map_err(|err| ProviderError {
            message: format!(
                "respuesta JSON inválida de {}: {:#}. Cuerpo recibido: {}",
                url, err, body_text
            ),
        })?;
        match content_from_value(&value) {
            Ok(Some(content)) if !content.is_empty() => {
                on_delta(content).await;
                Ok(())
            }
            Ok(_) => Err(ProviderError::new(format!(
                "la respuesta de {} no contiene texto",
                url
            ))),
            Err(message) => Err(ProviderError::new(message)),
        }
    } else {
        consume_stream(response, &url, cancel, on_delta).await
    }
}

enum StreamLine {
    Ignore,
    Done,
    Delta(String),
    Failed(String),
}

fn parse_stream_line(raw: &str) -> StreamLine {
    let line = raw.trim();
    if line.is_empty() || line.starts_with(':') {
        return StreamLine::Ignore;
    }

    let payload = if let Some(rest) = line.strip_prefix("data:") {
        rest.trim()
    } else if line.starts_with('{') {
        line
    } else {
        return StreamLine::Ignore;
    };

    if payload.is_empty() {
        return StreamLine::Ignore;
    }
    if payload == "[DONE]" {
        return StreamLine::Done;
    }

    match serde_json::from_str::<Value>(payload) {
        Ok(value) => match extract_content(&value) {
            Ok(Some(content)) if !content.is_empty() => StreamLine::Delta(content.to_string()),
            Ok(_) => StreamLine::Ignore,
            Err(message) => StreamLine::Failed(message),
        },
        Err(err) => {
            eprintln!("[traductor] fragmento de stream ignorado ({}): {}", err, payload);
            StreamLine::Ignore
        }
    }
}

fn finish_stream(url: &str, emitted: bool) -> Result<(), ProviderError> {
    if emitted {
        Ok(())
    } else {
        Err(ProviderError::new(format!(
            "la respuesta en streaming de {} no contiene texto",
            url
        )))
    }
}

async fn consume_stream<F, Fut>(
    mut response: Response,
    url: &str,
    cancel: &CancellationToken,
    mut on_delta: F,
) -> Result<(), ProviderError>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut carry_bytes: Vec<u8> = Vec::new();
    let mut carry_line = String::new();
    let mut emitted = false;

    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled()),
            next = response.chunk() => next.map_err(|err| ProviderError::new(format!(
                "error leyendo el stream de {}: {:#}",
                url, err
            )))?,
        };
        let Some(chunk) = chunk else { break };
        if chunk.is_empty() {
            continue;
        }

        carry_bytes.extend_from_slice(&chunk);
        let valid = match std::str::from_utf8(&carry_bytes) {
            Ok(_) => carry_bytes.len(),
            Err(err) => err.valid_up_to(),
        };
        let text = String::from_utf8_lossy(&carry_bytes[..valid]).into_owned();
        carry_bytes.drain(..valid);
        carry_line.push_str(&text);

        while let Some(pos) = carry_line.find('\n') {
            let line: String = carry_line.drain(..=pos).collect();
            match parse_stream_line(&line) {
                StreamLine::Ignore => {}
                StreamLine::Done => return finish_stream(url, emitted),
                StreamLine::Delta(text) => {
                    emitted = true;
                    on_delta(text).await;
                }
                StreamLine::Failed(message) => {
                    return Err(ProviderError::new(message));
                }
            }
        }
    }

    // Algunos proveedores cierran el stream sin salto de línea final.
    if !carry_bytes.is_empty() {
        carry_line.push_str(&String::from_utf8_lossy(&carry_bytes));
    }
    if !carry_line.is_empty() {
        match parse_stream_line(&carry_line) {
            StreamLine::Ignore | StreamLine::Done => {}
            StreamLine::Delta(text) => {
                emitted = true;
                on_delta(text).await;
            }
            StreamLine::Failed(message) => {
                return Err(ProviderError::new(message));
            }
        }
    }

    finish_stream(url, emitted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_line_parser_handles_openai_anthropic_gemini_and_ollama() {
        assert!(matches!(
            parse_stream_line("data: [DONE]\n"),
            StreamLine::Done
        ));
        assert!(matches!(
            parse_stream_line(": keep-alive"),
            StreamLine::Ignore
        ));
        assert!(matches!(
            parse_stream_line("event: content_block_delta"),
            StreamLine::Ignore
        ));

        match parse_stream_line("data: {\"choices\":[{\"delta\":{\"content\":\"hola\"}}]}") {
            StreamLine::Delta(text) => assert_eq!(text, "hola"),
            _ => panic!("esperaba contenido OpenAI"),
        }
        match parse_stream_line(
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"claude\"}}",
        ) {
            StreamLine::Delta(text) => assert_eq!(text, "claude"),
            _ => panic!("esperaba contenido Anthropic"),
        }
        match parse_stream_line(
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"gemini\"}]}}]}",
        ) {
            StreamLine::Delta(text) => assert_eq!(text, "gemini"),
            _ => panic!("esperaba contenido Gemini"),
        }
        match parse_stream_line("{\"message\":{\"content\":\"ollama\"},\"done\":false}") {
            StreamLine::Delta(text) => assert_eq!(text, "ollama"),
            _ => panic!("esperaba contenido Ollama"),
        }
        match parse_stream_line("data: {\"error\":{\"message\":\"cuota agotada\"}}") {
            StreamLine::Failed(message) => assert_eq!(message, "cuota agotada"),
            _ => panic!("esperaba error del proveedor"),
        }
    }

    #[test]
    fn endpoint_url_adapts_to_provider_format() {
        let mut ai = AiConfig::default();
        assert_eq!(
            endpoint_url(&ai).unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );

        ai.format = ProviderFormat::Anthropic;
        ai.base_url = "https://api.anthropic.com/v1".into();
        assert_eq!(
            endpoint_url(&ai).unwrap(),
            "https://api.anthropic.com/v1/messages"
        );

        ai.format = ProviderFormat::Gemini;
        ai.base_url = "https://generativelanguage.googleapis.com/v1beta".into();
        ai.model = "gemini-2.0-flash".into();
        assert_eq!(
            endpoint_url(&ai).unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:streamGenerateContent?alt=sse"
        );

        ai.format = ProviderFormat::Ollama;
        ai.base_url = "http://localhost:11434".into();
        ai.model = "llama3.2".into();
        assert_eq!(endpoint_url(&ai).unwrap(), "http://localhost:11434/api/chat");

        ai.format = ProviderFormat::Custom;
        ai.base_url = "https://example.com/custom/translate".into();
        assert_eq!(
            endpoint_url(&ai).unwrap(),
            "https://example.com/custom/translate"
        );
    }
}
