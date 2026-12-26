use crate::config::{ProviderKind, ResolvedProvider};
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Client, Response};
use std::fmt;
use std::future::Future;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct ProviderError {
    pub provider: ProviderKind,
    pub message: String,
}
impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.provider.as_str(), self.message)
    }
}

#[allow(deprecated)]
pub fn init_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub fn http_client() -> Result<Client, reqwest::Error> {
    Client::builder().connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(30)).build()
}

fn build_headers(provider: &ResolvedProvider) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(header::ACCEPT, HeaderValue::from_static("text/event-stream, application/json"));
    if !provider.api_key.is_empty() {
        if let Ok(value) = HeaderValue::from_str(&format!("Bearer {}", provider.api_key)) {
            headers.insert(header::AUTHORIZATION, value);
        }
    }
    if provider.kind == ProviderKind::OpenRouter {
        headers.insert("X-Title", HeaderValue::from_static("Traductor"));
    }
    headers
}

fn extract_content(value: &serde_json::Value) -> Option<&str> {
    if let Some(error) = value.get("error") {
        let msg = error.get("message").and_then(|m| m.as_str()).unwrap_or("error del proveedor");
        eprintln!("[traductor] error en la respuesta del proveedor: {}", msg);
        return None;
    }
    value
        .pointer("/choices/0/delta/content")
        .and_then(|v| v.as_str())
        .or_else(|| value.pointer("/choices/0/message/content").and_then(|v| v.as_str()))
}

fn cancelled(provider: ProviderKind) -> ProviderError {
    ProviderError { provider, message: "cancelado".into() }
}

/// Traducción offline con Argos (fallback cuando no hay claves API).
/// Paso 1 (HTTP local): POST a http://127.0.0.1:5000/translate con timeout 500 ms.
/// Paso 2 (CLI): argos-translate --from-lang <origen> --to-lang <destino> <texto>.
/// Por ahora, señalamos error para que la cadena de fallback continúe.
fn translate_argos_offline(_client: &Client, _user_text: &str, _on_delta: &mut dyn FnMut(String)) {
    // TODO: Paso 1 - petición HTTP local con timeout 500 ms
    // TODO: Paso 2 - CLI argos-translate
    eprintln!("[traductor] Argos Translate offline - sin implementar HTTP/CLI actualmenté");
}

fn detect_lang(text: &str) -> &str {
    if text.trim().is_empty() { return "en"; }
    let has_spanish = text.chars().any(|c| matches!(c, 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ñ' | 'Á' | 'É' | 'Í' | 'Ó' | 'Ú' | 'Ñ'));
    if has_spanish { "es" } else { "en" }
}

fn opposite_lang(lang: &str) -> &str {
    match lang { "es" => "en", "en" => "es", _ => "en" }
}

async fn run_argos_cli(_text: &str, _origen: &str, _destino: &str) -> Option<String> {
    // TODO: TokioCommand::new("argos-translate")...output().await.ok()
    None
}

/// Traduce usando Argos (fallback offline).
/// Por ahora, solo registra y devuelve error para que la cadena de fallback continue.
pub async fn translate_argos(_client: &Client, _provider: &ResolvedProvider, _user_text: &str, _on_delta: &mut dyn FnMut(String)) {
    translate_argos_offline(_client, _user_text, _on_delta);
}

/// Determina si un proveedor necesita clave API.
fn needs_key(kind: ProviderKind) -> bool { !matches!(kind, ProviderKind::Argoss) }

pub async fn stream_completion<F, Fut>(
    client: &Client,
    provider: &ResolvedProvider,
    system_prompt: &str,
    user_text: &str,
    cancel: &CancellationToken,
    mut on_delta: F,
) -> Result<(), ProviderError>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = ()>,
{
    // Proveedor Argoss (offline): intentar traducción fallback.
    // TODO: Implementar translate_argos_offline con HTTP local + CLI argos-translate.
    // Por ahora, devolvemos error para que la cadena de fallback continúe
    // y muestre mensaje adecuado en lugar de quedarse pegado en `...`.
    if provider.kind == ProviderKind::Argoss {
        return Err(ProviderError {
            provider: ProviderKind::Argoss,
            message: "Argos Translate offline: activado pero sin implementar HTTP local ni CLI argos-translate".into(),
        });
    }

    let url = format!("{}/chat/completions", provider.base_url);
    let mut body = serde_json::json!({
        "model": provider.model,
        "stream": true,
        "temperature": 0.2,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_text }
        ]
    });

    let req = client
        .post(&url)
        .headers(build_headers(provider))
        .json(&body)
        .build()
        .map_err(|e| ProviderError {
            provider: provider.kind,
            message: format!("no se pudo construir la petición: {}", e),
        })?;

    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(cancelled(provider.kind)),
        res = client.execute(req) => res.map_err(|e| ProviderError {
            provider: provider.kind,
            message: format!("error de red: {}", e),
        })?,
    };

    let status = response.status();
    if !status.is_success() {
        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled(provider.kind)),
            text = response.text() => text.unwrap_or_default(),
        };
        let snippet: String = body_text.chars().take(300).collect();
        return Err(ProviderError {
            provider: provider.kind,
            message: format!("HTTP {}: {}", status, snippet.trim()),
        });
    }

    let is_sse = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.contains("text/event-stream"))
        .unwrap_or(false);

    if !is_sse {
        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled(provider.kind)),
            text = response.text() => text.map_err(|e| ProviderError {
                provider: provider.kind,
                message: format!("error leyendo respuesta: {}", e),
            })?,
        };
        let value: serde_json::Value = serde_json::from_str(&body_text).map_err(|e| {
            ProviderError {
                provider: provider.kind,
                message: format!("respuesta JSON inválida: {}", e),
            }
        })?;
        if let Some(content) = extract_content(&value) {
            if !content.is_empty() {
                on_delta(content.to_string()).await;
            }
        } else {
            return Err(ProviderError {
                provider: provider.kind,
                message: "la respuesta no contiene texto".into(),
            });
        }
        return Ok(());
    }

    consume_sse(response, provider.kind, cancel, on_delta).await
}

async fn consume_sse<F, Fut>(
    mut response: Response,
    kind: ProviderKind,
    cancel: &CancellationToken,
    mut on_delta: F,
) -> Result<(), ProviderError>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut carry_bytes: Vec<u8> = Vec::new();
    let mut carry_line = String::new();

    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled(kind)),
            next = response.chunk() => next.map_err(|e| ProviderError {
                provider: kind,
                message: format!("error leyendo el stream: {}, e", e),
            })?,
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
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let Some(payload) = line.strip_prefix("data:") else {
                continue;
            };
            let payload = payload.trim();
            if payload == "[DONE]" {
                return Ok(());
            }
            match serde_json::from_str::<serde_json::Value>(payload) {
                Ok(value) => {
                    if let Some(content) = extract_content(&value) {
                        if !content.is_empty() {
                            on_delta(content.to_string()).await;
                        }
                    }
                }
                Err(err) => {
                    eprintln!("[traductor] fragmento SSE ignorado ({}): {}", err, payload);
                }
            }
        }
    }

    Ok(())
}
