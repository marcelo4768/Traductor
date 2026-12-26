use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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

    fn env_var_name(self) -> Option<&'static str> {
        match self {
            ProviderKind::Groq => Some("GROQ_API_KEY"),
            ProviderKind::Nvidia => Some("NVIDIA_API_KEY"),
            ProviderKind::OpenRouter => Some("OPENROUTER_API_KEY"),
            ProviderKind::Argoss => None,
        }
    }

    fn defaults(self) -> (&'static str, &'static str, bool) {
        match self {
            ProviderKind::Groq => ("llama-3.3-70b-versatile", "https://groq.com", true),
            ProviderKind::Nvidia => (
                "meta/llama-4-maverick-17b-128e-instruct",
                "https://nvidia.com",
                true,
            ),
            ProviderKind::OpenRouter => (
                "meta-llama/llama-3.3-70b-instruct:free",
                "https://openrouter.ai",
                true,
            ),
            ProviderKind::Argoss => ("", "", false),
        }
    }
}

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
    #[serde(alias = "argos")]
    pub argoss: ProviderOverrides,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            providers: vec![
                ProviderKind::Groq.as_str().into(),
                ProviderKind::Nvidia.as_str().into(),
                ProviderKind::OpenRouter.as_str().into(),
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
    let key = key.trim().trim_matches('"').trim_matches('\'');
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

/// Lee variables clave=valor desde `.env.local` (junto al ejecutable o en el directorio actual)
fn load_env_local() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut candidates = Vec::new();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(".env.local"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(".env.local"));
    }

    for path in candidates {
        if let Ok(content) = std::fs::read_to_string(&path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim().to_string();
                    let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    if !val.is_empty() {
                        map.insert(key, val);
                    }
                }
            }
            break;
        }
    }
    map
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
        let env_local = load_env_local();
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

            // 1. Busca en config.toml -> 2. Busca en .env.local -> 3. Busca en variables del sistema
            let mut api_key = clean_key(ov.api_key.as_deref().unwrap_or(""));
            if api_key.is_empty() {
                if let Some(var_name) = kind.env_var_name() {
                    if let Some(val) = env_local.get(var_name) {
                        api_key = clean_key(val);
                    } else if let Ok(val) = std::env::var(var_name) {
                        api_key = clean_key(&val);
                    }
                }
            }

            if needs_key && api_key.is_empty() {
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
