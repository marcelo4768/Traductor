use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Proveedores compatibles con la API de chat completions (OpenAI-compatible).
/// El orden de `providers` define el orden de fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    Groq,
    Nvidia,
    OpenRouter,
    Argoss,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Groq => "groq",
            ProviderKind::Nvidia => "nvidia",
            ProviderKind::OpenRouter => "openrouter",
            ProviderKind::Argoss => "argos",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "groq" => Some(ProviderKind::Groq),
            "nvidia" | "nvidia_nim" | "nim" => Some(ProviderKind::Nvidia),
            "openrouter" => Some(ProviderKind::OpenRouter),
            "argos" => Some(ProviderKind::Argoss),
            _ => None,
        }
    }

    fn defaults(self) -> (&'static str, &'static str, bool) {
        match self {
            ProviderKind::Groq => (
                "llama-3.3-70b-versatile",
                "https://api.groq.com/openai/v1",
                true,
            ),
            ProviderKind::Nvidia => (
                "meta/llama-3.3-70b-instruct",
                "https://integrate.api.nvidia.com/v1",
                true,
            ),
            ProviderKind::OpenRouter => (
                "meta-llama/llama-3.3-70b-instruct",
                "https://openrouter.ai/api/v1",
                true,
            ),
            ProviderKind::Argoss => ("", "", false),
        }
    }
}

/// Campos opcionales para que el usuario pueda especificar sólo lo que quiera
/// sobrescribir en `config.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderOverrides {
    pub enabled: Option<bool>,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub providers: Vec<String>,
    pub system_prompt: Option<String>,
    pub groq: ProviderOverrides,
    pub nvidia: ProviderOverrides,
    pub openrouter: ProviderOverrides,
    pub argoss: ProviderOverrides,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            providers: vec![
                ProviderKind::Groq.as_str().into(),
                ProviderKind::Nvidia.as_str().into(),
                ProviderKind::OpenRouter.as_str().into(),
                ProviderKind::Argoss.as_str().into(),
            ],
            system_prompt: None,
            groq: ProviderOverrides::default(),
            nvidia: ProviderOverrides::default(),
            openrouter: ProviderOverrides::default(),
            argoss: ProviderOverrides::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedProvider {
    pub kind: ProviderKind,
    pub api_key: String,
    pub model: String,
    pub base_url: String,
}

fn clean_key(key: &str) -> String {
    let key = key.trim();
    if key.is_empty()
        || key.starts_with("TU_")
        || key.starts_with("YOUR_")
        || key.starts_with('<')
        || key.contains("...")
        || key.eq_ignore_ascii_case("none")
    {
        String::new()
    } else {
        key.to_string()
    }
}

impl Config {
    fn overrides_for(&self, kind: ProviderKind) -> &ProviderOverrides {
        match kind {
            ProviderKind::Groq => &self.groq,
            ProviderKind::Nvidia => &self.nvidia,
            ProviderKind::OpenRouter => &self.openrouter,
            ProviderKind::Argoss => &self.argoss,
        }
    }

    /// Devuelve los proveedores habilitados y listos para usar, en orden de fallback.
    pub fn active_providers(&self) -> Vec<ResolvedProvider> {
        let mut out = Vec::new();
        for name in &self.providers {
            let Some(kind) = ProviderKind::from_name(name) else {
                eprintln!(
                    "[traductor] proveedor desconocido en config.toml: '{}' (se omite)",
                    name
                );
                continue;
            };
            if out.iter().any(|p: &ResolvedProvider| p.kind == kind) {
                continue;
            }

            let ov = self.overrides_for(kind);
            if ov.enabled == Some(false) {
                continue;
            }

            let (model, base_url, needs_key) = kind.defaults();
            let api_key = clean_key(ov.api_key.as_deref().unwrap_or(""));
            if needs_key && api_key.is_empty() {
                // Si el proveedor necesita clave y no hay, saltamos a siguiente.
                // Para Argoss, needs_key es false, así que siempre entra aquí.
                continue;
            }

            out.push(ResolvedProvider {
                kind,
                api_key,
                model: ov.model.as_deref().unwrap_or(model).trim().to_string(),
                base_url: ov
                    .base_url
                    .as_deref()
                    .unwrap_or(base_url)
                    .trim()
                    .trim_end_matches('/')
                    .to_string(),
            });
        }
        out
    }
}

/// Busca `config.toml` junto al ejecutable, en el directorio de trabajo o en
/// la carpeta de configuración del usuario.
pub fn config_path() -> PathBuf {
    let mut candidates = Vec::new();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("config.toml"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("config.toml"));
    }
    if let Some(config_dir) = dirs::config_dir() {
        candidates.push(config_dir.join("traductor").join("config.toml"));
    }

    for path in candidates {
        if path.is_file() {
            return path;
        }
    }

    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("config.toml")
}

pub fn load() -> Config {
    let path = config_path();
    if !path.is_file() {
        eprintln!(
            "[traductor] no se encontró config.toml ({}); usando valores por defecto",
            path.display()
        );
        return Config::default();
    }

    match std::fs::read_to_string(&path) {
        Ok(raw) => match toml::from_str::<Config>(&raw) {
            Ok(cfg) => {
                eprintln!("[traductor] configuración cargada desde {}", path.display());
                cfg
            }
            Err(err) => {
                eprintln!("[traductor] error al leer {}: {}", path.display(), err);
                Config::default()
            }
        },
        Err(err) => {
            eprintln!("[traductor] no se pudo leer {}: {}", path.display(), err);
            Config::default()
        }
    }
}