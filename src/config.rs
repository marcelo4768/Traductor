use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const APP_DIR_NAME: &str = "traductor";

/// Motor usado para cada traducción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    Ai,
    Argos,
}

impl EngineKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EngineKind::Ai => "ia",
            EngineKind::Argos => "argos",
        }
    }
}

/// Modo de ejecución elegido por el usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TranslationMode {
    AiOnly,
    ArgosOnly,
    #[default]
    AiWithArgosFallback,
}

/// Formato/API del proveedor de IA seleccionado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderFormat {
    #[default]
    OpenAi,
    Anthropic,
    Gemini,
    Ollama,
    Custom,
}

impl ProviderFormat {
    pub fn label(self) -> &'static str {
        match self {
            ProviderFormat::OpenAi => "OpenAI / Compatible",
            ProviderFormat::Anthropic => "Anthropic (Claude)",
            ProviderFormat::Gemini => "Google Gemini",
            ProviderFormat::Ollama => "Ollama",
            ProviderFormat::Custom => "Custom",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            ProviderFormat::OpenAi => "https://api.openai.com/v1",
            ProviderFormat::Anthropic => "https://api.anthropic.com/v1",
            ProviderFormat::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            ProviderFormat::Ollama => "http://localhost:11434",
            ProviderFormat::Custom => "https://example.com/v1/chat/completions",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            ProviderFormat::OpenAi => "gpt-4o-mini",
            ProviderFormat::Anthropic => "claude-3-5-haiku-latest",
            ProviderFormat::Gemini => "gemini-2.0-flash",
            ProviderFormat::Ollama => "llama3.2",
            ProviderFormat::Custom => "model",
        }
    }
}

/// Configuración de un proveedor de IA.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub format: ProviderFormat,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        let format = ProviderFormat::default();
        Self {
            format,
            base_url: format.default_base_url().into(),
            api_key: String::new(),
            model: format.default_model().into(),
        }
    }
}

impl AiConfig {
    fn normalized(&self) -> Self {
        Self {
            format: self.format,
            base_url: self.base_url.trim().trim_end_matches('/').to_string(),
            api_key: self.api_key.trim().to_string(),
            model: self.model.trim().to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: TranslationMode,
    pub ai: AiConfig,
    pub system_prompt: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: TranslationMode::AiWithArgosFallback,
            ai: AiConfig::default(),
            system_prompt: None,
        }
    }
}

impl Config {
    pub fn normalized(&self) -> Self {
        Self {
            mode: self.mode,
            ai: self.ai.normalized(),
            system_prompt: self.system_prompt.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if matches!(
            self.mode,
            TranslationMode::AiOnly | TranslationMode::AiWithArgosFallback
        ) {
            let url = self.ai.base_url.trim();
            if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("URL inválida".into());
            }
            if self.ai.model.trim().is_empty() {
                return Err("Modelo vacío".into());
            }
        }
        Ok(())
    }

    /// Persiste la configuración en el directorio estándar del sistema operativo.
    pub fn save(&self) -> Result<PathBuf, String> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                format!(
                    "No se pudo crear el directorio de configuración {}: {:#}",
                    parent.display(),
                    err
                )
            })?;
        }

        let normalized = self.normalized();
        let json = serde_json::to_string_pretty(&normalized)
            .map_err(|err| format!("No se pudo serializar la configuración: {:#}", err))?;

        fs::write(&path, json).map_err(|err| {
            format!(
                "No se pudo escribir el archivo de configuración {}: {:#}",
                path.display(),
                err
            )
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }

        Ok(path)
    }
}

/// Directorio de configuración de la aplicación.
/// Linux: ~/.config/traductor
/// Windows: %APPDATA%\traductor
pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .map(|dir| dir.join(APP_DIR_NAME))
        .unwrap_or_else(|| std::env::temp_dir().join(APP_DIR_NAME))
}

/// Ruta del archivo de configuración persistente.
pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn load() -> Config {
    let path = config_path();
    match fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str::<Config>(&raw) {
            Ok(cfg) => {
                eprintln!("[traductor] configuración cargada desde {}", path.display());
                cfg.normalized()
            }
            Err(err) => {
                eprintln!(
                    "[traductor] configuración inválida en {}: {:#}; usando valores por defecto",
                    path.display(),
                    err
                );
                Config::default()
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!(
                "[traductor] sin configuración guardada en {}; usando valores por defecto",
                path.display()
            );
            Config::default()
        }
        Err(err) => {
            eprintln!(
                "[traductor] no se pudo leer {}: {:#}; usando valores por defecto",
                path.display(),
                err
            );
            Config::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ai_config_is_valid() {
        let cfg = Config::default();
        assert_eq!(cfg.mode, TranslationMode::AiWithArgosFallback);
        assert_eq!(cfg.ai.format, ProviderFormat::OpenAi);
        assert_eq!(cfg.ai.base_url, "https://api.openai.com/v1");
        assert_eq!(cfg.ai.model, "gpt-4o-mini");
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn config_json_roundtrip_and_normalization() {
        let cfg = Config {
            mode: TranslationMode::ArgosOnly,
            ai: AiConfig {
                format: ProviderFormat::Anthropic,
                base_url: " https://example.com/v1/ ".into(),
                api_key: " sk-test ".into(),
                model: " claude-test ".into(),
            },
            system_prompt: None,
        };

        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: Config = serde_json::from_str(&json).unwrap();
        let normalized = parsed.normalized();

        assert_eq!(normalized.mode, TranslationMode::ArgosOnly);
        assert_eq!(normalized.ai.format, ProviderFormat::Anthropic);
        assert_eq!(normalized.ai.base_url, "https://example.com/v1");
        assert_eq!(normalized.ai.api_key, "sk-test");
        assert_eq!(normalized.ai.model, "claude-test");
    }

    #[test]
    fn ai_validation_rejects_empty_url_or_model() {
        let mut cfg = Config::default();
        cfg.ai.base_url = "   ".into();
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.ai.base_url = "ftp://example.com".into();
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.ai.model = " ".into();
        assert!(cfg.validate().is_err());

        let cfg = Config {
            mode: TranslationMode::ArgosOnly,
            ai: AiConfig {
                base_url: String::new(),
                model: String::new(),
                ..AiConfig::default()
            },
            ..Config::default()
        };
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn provider_defaults_are_distinct_and_usable() {
        assert!(ProviderFormat::OpenAi.default_base_url().starts_with("https://"));
        assert!(ProviderFormat::Anthropic.default_base_url().starts_with("https://"));
        assert!(ProviderFormat::Gemini.default_base_url().starts_with("https://"));
        assert!(ProviderFormat::Ollama.default_base_url().starts_with("http://"));
        assert!(!ProviderFormat::Custom.default_base_url().is_empty());
        assert!(!ProviderFormat::Custom.default_model().is_empty());
    }

    #[test]
    fn config_path_uses_standard_app_directory() {
        let path = config_path();
        assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("config.json"));
        assert_eq!(
            path.parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some(APP_DIR_NAME)
        );
    }
}
