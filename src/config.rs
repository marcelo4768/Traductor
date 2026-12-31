use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_DIR_NAME: &str = "traductor";

/// Formato/API soportado por los perfiles de proveedor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ProviderFormat {
    #[default]
    #[serde(rename = "openai", alias = "open_ai")]
    OpenAi,
    #[serde(rename = "anthropic")]
    Anthropic,
    #[serde(rename = "google_translate", alias = "google_translate_v2")]
    GoogleTranslate,
}

impl ProviderFormat {
    pub const ALL: [ProviderFormat; 3] = [
        ProviderFormat::OpenAi,
        ProviderFormat::Anthropic,
        ProviderFormat::GoogleTranslate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ProviderFormat::OpenAi => "OpenAI Compatible",
            ProviderFormat::Anthropic => "Anthropic",
            ProviderFormat::GoogleTranslate => "Google Translate v2",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            ProviderFormat::OpenAi => "https://api.openai.com/v1",
            ProviderFormat::Anthropic => "https://api.anthropic.com/v1",
            ProviderFormat::GoogleTranslate => {
                "https://translation.googleapis.com/language/translate/v2"
            }
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            ProviderFormat::OpenAi => "gpt-4o-mini",
            ProviderFormat::Anthropic => "claude-3-5-haiku-latest",
            ProviderFormat::GoogleTranslate => "",
        }
    }
}

/// Perfil de proveedor IA / API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderProfile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub format: ProviderFormat,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
}

impl Default for ProviderProfile {
    fn default() -> Self {
        Self::with_format("OpenAI", ProviderFormat::default())
    }
}

impl ProviderProfile {
    pub fn with_format(name: impl Into<String>, format: ProviderFormat) -> Self {
        Self {
            name: name.into(),
            format,
            base_url: format.default_base_url().to_string(),
            api_key: String::new(),
            model: format.default_model().to_string(),
        }
    }

    pub fn normalized(&self) -> Self {
        Self {
            name: self.name.trim().to_string(),
            format: self.format,
            base_url: self.base_url.trim().trim_end_matches('/').to_string(),
            api_key: self.api_key.trim().to_string(),
            model: if self.format == ProviderFormat::GoogleTranslate {
                String::new()
            } else {
                self.model.trim().to_string()
            },
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("El nombre del perfil no puede estar vacío".into());
        }
        let url = self.base_url.trim();
        if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("URL inválida (debe empezar con http:// o https://)".into());
        }
        if self.format != ProviderFormat::GoogleTranslate && self.model.trim().is_empty() {
            return Err("El modelo no puede estar vacío".into());
        }
        Ok(())
    }
}

/// Lista de perfiles preconfigurados listos para usar.
pub fn default_providers() -> Vec<ProviderProfile> {
    let mut groq = ProviderProfile::with_format("Groq", ProviderFormat::OpenAi);
    groq.base_url = "https://api.groq.com/openai/v1".into();
    groq.model = "llama-3.3-70b-versatile".into();

    let openai = ProviderProfile::with_format("OpenAI", ProviderFormat::OpenAi);
    let anthropic = ProviderProfile::with_format("Anthropic", ProviderFormat::Anthropic);

    let mut gemini = ProviderProfile::with_format("Google Gemini", ProviderFormat::OpenAi);
    gemini.base_url = "https://generativelanguage.googleapis.com/v1beta/openai".into();
    gemini.model = "gemini-3.8-flash".into();

    let translate = ProviderProfile::with_format("Google Translate", ProviderFormat::GoogleTranslate);

    let mut ollama = ProviderProfile::with_format("Ollama", ProviderFormat::OpenAi);
    ollama.base_url = "http://localhost:11434/v1".into();
    ollama.model = "llama3.2".into();

    vec![groq, openai, anthropic, gemini, translate, ollama]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub active_provider: String,
    pub providers: Vec<ProviderProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            active_provider: "Groq".to_string(),
            providers: default_providers(),
            system_prompt: None,
        }
    }
}

impl Config {
    pub fn normalized(&self) -> Self {
        let mut providers: Vec<ProviderProfile> =
            self.providers.iter().map(ProviderProfile::normalized).collect();
        // Garantiza nombres únicos para que `active_provider` no sea ambiguo.
        for index in 0..providers.len() {
            let base = if providers[index].name.is_empty() {
                "Proveedor".to_string()
            } else {
                providers[index].name.clone()
            };
            let mut candidate = base.clone();
            let mut counter = 2;
            while providers[..index].iter().any(|p| p.name == candidate) {
                candidate = format!("{} ({})", base, counter);
                counter += 1;
            }
            providers[index].name = candidate;
        }

        let active_provider = if self.providers.is_empty() {
            String::new()
        } else if providers.iter().any(|p| p.name == self.active_provider) {
            self.active_provider.clone()
        } else {
            providers.first().map(|p| p.name.clone()).unwrap_or_default()
        };

        Self {
            active_provider,
            providers,
            system_prompt: self.system_prompt.clone(),
        }
    }

    /// Perfil activo usado para traducir.
    pub fn active_profile(&self) -> Option<&ProviderProfile> {
        self.providers
            .iter()
            .find(|p| p.name == self.active_provider)
            .or_else(|| self.providers.first())
    }

    /// Perfil activo con claves de `.env.local` / entorno resueltas si faltan.
    pub fn resolved_active_profile(&self) -> Option<ProviderProfile> {
        let mut profile = self.active_profile()?.clone();
        fill_profile_env_key(&mut profile);
        Some(profile)
    }

    /// Persiste la configuración en `config.toml` respetando rutas portables.
    pub fn save(&self) -> Result<PathBuf, String> {
        let path = config_path();
        save_to_path(self, &path)?;
        Ok(path)
    }
}

fn save_to_path(config: &Config, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "No se pudo crear el directorio de configuración {}: {:#}",
                parent.display(),
                err
            )
        })?;
    }

    let normalized = config.normalized();
    let body = toml::to_string_pretty(&normalized)
        .map_err(|err| format!("No se pudo serializar la configuración: {:#}", err))?;
    let content = format!(
        "# Configuración de Traductor (proveedores IA / API).\n\
         # Editable también desde la configuración de la aplicación.\n\n{}",
        body
    );

    fs::write(path, content).map_err(|err| {
        format!(
            "No se pudo escribir el archivo de configuración {}: {:#}",
            path.display(),
            err
        )
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

/// Directorio de configuración estándar del sistema operativo.
/// Linux: ~/.config/traductor
/// Windows: %APPDATA%\traductor
pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .map(|dir| dir.join(APP_DIR_NAME))
        .unwrap_or_else(|| std::env::temp_dir().join(APP_DIR_NAME))
}

/// Ruta de `config.toml` con manejo portable:
/// 1. Junto al ejecutable (`<exe_dir>/config.toml`), si existe.
/// 2. En el directorio de trabajo actual (`<cwd>/config.toml`), si existe.
/// 3. En el directorio estándar (`~/.config/traductor/config.toml`), si existe.
///
/// Si ninguno existe todavía, se usa la ruta estándar de la aplicación.
pub fn config_path() -> PathBuf {
    for candidate in portable_config_candidates() {
        if candidate.is_file() {
            return candidate;
        }
    }
    config_dir().join("config.toml")
}

fn portable_config_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("config.toml"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("config.toml"));
    }
    candidates.push(config_dir().join("config.toml"));
    candidates
}

pub fn load() -> Config {
    load_from(&config_path())
}

fn load_from(path: &Path) -> Config {
    match fs::read_to_string(path) {
        Ok(raw) => {
            if let Some(cfg) = parse_current_toml(&raw) {
                eprintln!("[traductor] configuración cargada desde {}", path.display());
                return cfg;
            }
            if let Ok(value) = toml::from_str::<toml::Value>(&raw) {
                eprintln!(
                    "[traductor] migrando formato antiguo de {}",
                    path.display()
                );
                let mut cfg = migrate_legacy_toml(&value);
                if let Some(json_value) = read_legacy_json_value() {
                    apply_legacy_json_ai(&mut cfg, &json_value);
                }
                for profile in &mut cfg.providers {
                    fill_profile_env_key(profile);
                }
                return cfg.normalized();
            }
            eprintln!(
                "[traductor] configuración inválida en {}; usando valores por defecto",
                path.display()
            );
            Config::default()
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if let Some(cfg) = migrate_from_legacy_json_files() {
                eprintln!(
                    "[traductor] configuración migrada desde config.json a {}",
                    path.display()
                );
                return cfg;
            }
            eprintln!(
                "[traductor] sin configuración en {}; usando perfiles preconfigurados",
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

/// Interpreta el formato TOML actual (`active_provider` y `[[providers]]`).
fn parse_current_toml(raw: &str) -> Option<Config> {
    let value: toml::Value = toml::from_str(raw).ok()?;
    let is_current_schema = value.get("active_provider").is_some()
        || value
            .get("providers")
            .and_then(toml::Value::as_array)
            .is_some_and(|items| items.iter().any(toml::Value::is_table));

    if is_current_schema {
        if let Ok(cfg) = toml::from_str::<Config>(raw) {
            return Some(cfg.normalized());
        }
    }
    None
}

fn migrate_legacy_toml(value: &toml::Value) -> Config {
    let mut ordered: Vec<ProviderProfile> = Vec::new();

    let mut keys: Vec<String> = Vec::new();
    if let Some(names) = value.get("providers").and_then(toml::Value::as_array) {
        for name in names.iter().filter_map(toml::Value::as_str) {
            keys.push(name.trim().to_ascii_lowercase());
        }
    }
    if let Some(table) = value.as_table() {
        for key in table.keys() {
            if key == "providers" || key == "system_prompt" || key == "mode" || key == "active_provider"
            {
                continue;
            }
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }

    for key in keys {
        // Argos se elimina por completo: nunca forma parte de los perfiles.
        if key == "argos" || key == "argoss" {
            continue;
        }
        let section = value.get(&key);
        if section
            .and_then(|t| t.get("enabled"))
            .and_then(toml::Value::as_bool)
            == Some(false)
        {
            continue;
        }

        let profile = profile_from_legacy_section(&key, section);
        if !ordered.iter().any(|p| p.name == profile.name) {
            ordered.push(profile);
        }
    }

    for preset in default_providers() {
        if !ordered.iter().any(|p| p.name == preset.name) {
            ordered.push(preset);
        }
    }

    Config {
        active_provider: ordered
            .first()
            .map(|p| p.name.clone())
            .unwrap_or_default(),
        providers: ordered,
        system_prompt: value
            .get("system_prompt")
            .and_then(toml::Value::as_str)
            .map(str::to_string),
    }
    .normalized()
}

fn profile_from_legacy_section(key: &str, section: Option<&toml::Value>) -> ProviderProfile {
    let presets = default_providers();
    let mut profile = match key {
        "groq" => presets[0].clone(),
        "openai" => presets[1].clone(),
        "anthropic" | "claude" => presets[2].clone(),
        "gemini" | "google_gemini" => presets[3].clone(),
        "google_translate" | "translate" => presets[4].clone(),
        "ollama" => presets[5].clone(),
        "openrouter" => ProviderProfile {
            name: "OpenRouter".into(),
            format: ProviderFormat::OpenAi,
            base_url: "https://openrouter.ai/api/v1".into(),
            api_key: String::new(),
            model: "meta-llama/llama-3.3-70b-instruct:free".into(),
        },
        "nvidia" | "nvidia_nim" => ProviderProfile {
            name: "NVIDIA".into(),
            format: ProviderFormat::OpenAi,
            base_url: "https://integrate.api.nvidia.com/v1".into(),
            api_key: String::new(),
            model: "meta/llama-3.3-70b-instruct".into(),
        },
        other => {
            let label = pretty_name(other);
            ProviderProfile::with_format(label, ProviderFormat::OpenAi)
        }
    };

    if let Some(section) = section {
        if let Some(url) = section.get("base_url").and_then(toml::Value::as_str) {
            if !url.trim().is_empty() {
                profile.base_url = url.trim().to_string();
            }
        }
        if let Some(model) = section.get("model").and_then(toml::Value::as_str) {
            profile.model = model.trim().to_string();
        }
        if let Some(key) = section.get("api_key").and_then(toml::Value::as_str) {
            profile.api_key = clean_key(key);
        }
    }

    profile.normalized()
}

fn pretty_name(key: &str) -> String {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Custom".to_string(),
    }
}

fn clean_key(key: &str) -> String {
    let key = key.trim().trim_matches('"').trim_matches('\'').trim();
    if key.is_empty()
        || key.starts_with("TU_")
        || key.starts_with("YOUR_")
        || key.starts_with('<')
        || key.eq_ignore_ascii_case("none")
    {
        String::new()
    } else {
        key.to_string()
    }
}

fn legacy_json_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("config.json"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("config.json"));
    }
    candidates.push(config_dir().join("config.json"));
    candidates
}

fn read_legacy_json_value() -> Option<serde_json::Value> {
    for path in legacy_json_candidates() {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                return Some(value);
            }
        }
    }
    None
}

fn migrate_from_legacy_json_files() -> Option<Config> {
    let value = read_legacy_json_value()?;
    let mut cfg = Config::default();
    apply_legacy_json_ai(&mut cfg, &value);
    for profile in &mut cfg.providers {
        fill_profile_env_key(profile);
    }
    Some(cfg.normalized())
}

fn apply_legacy_json_ai(cfg: &mut Config, value: &serde_json::Value) {
    if let Some(prompt) = value.get("system_prompt").and_then(serde_json::Value::as_str) {
        cfg.system_prompt = Some(prompt.to_string());
    }

    let Some(ai) = value.get("ai") else {
        return;
    };
    let base_url = ai
        .get("base_url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_string();
    let api_key = clean_key(
        ai.get("api_key")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(""),
    );
    let model = ai
        .get("model")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let format = match ai.get("format").and_then(serde_json::Value::as_str) {
        Some("anthropic") => ProviderFormat::Anthropic,
        Some("google_translate") => ProviderFormat::GoogleTranslate,
        _ => ProviderFormat::OpenAi,
    };

    if base_url.is_empty() && api_key.is_empty() && model.is_empty() {
        return;
    }

    let target_index = cfg
        .providers
        .iter()
        .position(|p| !base_url.is_empty() && same_host(&p.base_url, &base_url))
        .or_else(|| {
            if format == ProviderFormat::Anthropic {
                cfg.providers
                    .iter()
                    .position(|p| p.format == ProviderFormat::Anthropic)
            } else {
                None
            }
        });

    let index = match target_index {
        Some(i) => i,
        None => {
            let name = unique_profile_name(&cfg.providers, &pretty_name("custom"));
            cfg.providers.insert(
                0,
                ProviderProfile::with_format(name, format).normalized(),
            );
            0
        }
    };

    if !base_url.is_empty() {
        cfg.providers[index].base_url = base_url;
    }
    if !api_key.is_empty() && cfg.providers[index].api_key.is_empty() {
        cfg.providers[index].api_key = api_key;
    }
    if !model.is_empty() && format != ProviderFormat::GoogleTranslate {
        cfg.providers[index].model = model;
    }
    cfg.providers[index].format = format;
    cfg.active_provider = cfg.providers[index].name.clone();
}

fn same_host(a: &str, b: &str) -> bool {
    fn host(url: &str) -> &str {
        let without_scheme = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .unwrap_or(url);
        without_scheme.split('/').next().unwrap_or(without_scheme)
    }
    let ha = host(a);
    !ha.is_empty() && ha.eq_ignore_ascii_case(host(b))
}

fn unique_profile_name(existing: &[ProviderProfile], base: &str) -> String {
    let base = if base.trim().is_empty() { "Custom" } else { base.trim() };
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

/// Variables de entorno típicas asociadas a un perfil conocido.
fn env_var_candidates(profile: &ProviderProfile) -> Vec<&'static str> {
    let name = profile.name.to_ascii_lowercase();
    let url = profile.base_url.to_ascii_lowercase();

    if profile.format == ProviderFormat::GoogleTranslate {
        return vec!["GOOGLE_TRANSLATE_API_KEY", "GOOGLE_API_KEY"];
    }
    if url.contains("groq.com") || name == "groq" {
        vec!["GROQ_API_KEY"]
    } else if url.contains("openrouter.ai") || name.contains("openrouter") {
        vec!["OPENROUTER_API_KEY"]
    } else if url.contains("anthropic.com") || profile.format == ProviderFormat::Anthropic {
        vec!["ANTHROPIC_API_KEY"]
    } else if url.contains("generativelanguage.googleapis.com") || name.contains("gemini") {
        vec!["GEMINI_API_KEY", "GOOGLE_API_KEY"]
    } else if url.contains("nvidia.com") || name.contains("nvidia") {
        vec!["NVIDIA_API_KEY"]
    } else if url.contains("openai.com") || name == "openai" {
        vec!["OPENAI_API_KEY"]
    } else {
        Vec::new()
    }
}

fn fill_profile_env_key(profile: &mut ProviderProfile) {
    if !profile.api_key.trim().is_empty() {
        return;
    }
    let env_local = load_env_local();
    for var in env_var_candidates(profile) {
        if let Some(val) = env_local.get(var) {
            let cleaned = clean_key(val);
            if !cleaned.is_empty() {
                profile.api_key = cleaned;
                return;
            }
        }
        if let Ok(val) = std::env::var(var) {
            let cleaned = clean_key(&val);
            if !cleaned.is_empty() {
                profile.api_key = cleaned;
                return;
            }
        }
    }
}

/// Lee variables `clave=valor` desde `.env.local` (junto al ejecutable o en el cwd).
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
        if let Ok(content) = fs::read_to_string(&path) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid_and_uses_preconfigured_profiles() {
        let cfg = Config::default();
        assert_eq!(cfg.active_provider, "Groq");
        assert!(cfg.active_profile().is_some());
        let names: Vec<&str> = cfg.providers.iter().map(|p| p.name.as_str()).collect();
        for expected in [
            "Groq",
            "OpenAI",
            "Anthropic",
            "Google Gemini",
            "Google Translate",
            "Ollama",
        ] {
            assert!(names.contains(&expected), "falta proveedor {}", expected);
        }
        let gemini = cfg
            .providers
            .iter()
            .find(|p| p.name == "Google Gemini")
            .expect("Google Gemini preconfigurado");
        assert_eq!(gemini.model, "gemini-3.8-flash");
        for profile in &cfg.providers {
            assert!(profile.validate().is_ok(), "perfil inválido: {:?}", profile);
            assert_ne!(profile.name.to_ascii_lowercase(), "argos");
        }
        let gemini = cfg.providers.iter().find(|p| p.name == "Google Gemini").unwrap();
        assert_eq!(gemini.format, ProviderFormat::OpenAi);
        assert!(gemini.base_url.contains("/openai"));
    }

    #[test]
    fn config_example_toml_is_valid_and_uses_gemini_3_8_flash() {
        let raw = include_str!("../config.example.toml");
        let cfg = parse_current_toml(raw).expect("config.example.toml válido");
        let normalized = cfg.normalized();
        assert!(normalized.providers.iter().all(|p| p.validate().is_ok()));
        let gemini = cfg
            .providers
            .iter()
            .find(|p| p.name == "Google Gemini")
            .expect("Google Gemini en config.example.toml");
        assert_eq!(gemini.model, "gemini-3.8-flash");
    }

    #[test]
    fn toml_roundtrip_preserves_profiles_and_persists_toml() {
        let dir = std::env::temp_dir().join(format!(
            "traductor-test-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("t")
        ));
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.providers[0].api_key = "sk-test".into();
        cfg.active_provider = "Ollama".into();
        save_to_path(&cfg, &path).unwrap();

        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("[[providers]]"));
        let parsed = parse_current_toml(&raw).unwrap();
        assert_eq!(parsed.active_provider, "Ollama");
        assert_eq!(parsed.providers, cfg.normalized().providers);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn google_translate_does_not_require_model_and_hides_it_in_toml() {
        let profile = ProviderProfile::with_format("GT", ProviderFormat::GoogleTranslate);
        assert!(profile.validate().is_ok());
        assert!(profile.normalized().model.is_empty());

        let mut cfg = Config {
            active_provider: "GT".into(),
            providers: vec![profile],
            system_prompt: None,
        };
        let raw = toml::to_string_pretty(&cfg).unwrap();
        assert!(!raw.contains("model"));
        cfg.providers[0].model = "  ignored  ".into();
        assert_eq!(cfg.normalized().providers[0].model, "");
    }

    #[test]
    fn validation_rejects_bad_url_or_missing_model_or_empty_name() {
        let profile = ProviderProfile {
            name: "  ".into(),
            ..Default::default()
        };
        assert!(profile.validate().is_err());

        let profile = ProviderProfile {
            base_url: "ftp://example.com".into(),
            ..Default::default()
        };
        assert!(profile.validate().is_err());

        let profile = ProviderProfile {
            model: " ".into(),
            ..Default::default()
        };
        assert!(profile.validate().is_err());
    }

    #[test]
    fn legacy_toml_without_argos_is_migrated() {
        let legacy = r#"
providers = ["groq", "argos"]

[groq]
enabled = true
api_key = "gsk_legacy"
model = "openai/gpt-oss-120b"
base_url = "https://api.groq.com/openai/v1"

[argos]
enabled = true
"#;
        let value: toml::Value = toml::from_str(legacy).unwrap();
        let cfg = migrate_legacy_toml(&value);
        assert!(cfg.providers.iter().all(|p| !p.name.eq_ignore_ascii_case("argos")));
        assert_eq!(cfg.active_provider, "Groq");
        let groq = cfg.active_profile().unwrap();
        assert_eq!(groq.model, "openai/gpt-oss-120b");
        assert_eq!(groq.api_key, "gsk_legacy");
        assert_eq!(groq.format, ProviderFormat::OpenAi);
    }

    #[test]
    fn legacy_json_ai_updates_matching_profile() {
        let value = serde_json::json!({
            "mode": "ai_only",
            "ai": {
                "format": "open_ai",
                "base_url": "https://api.groq.com/openai/v1",
                "api_key": "gsk_from_json",
                "model": "openai/gpt-oss-120b"
            }
        });
        let mut cfg = Config::default();
        apply_legacy_json_ai(&mut cfg, &value);
        assert_eq!(cfg.active_provider, "Groq");
        let groq = cfg.active_profile().unwrap();
        assert_eq!(groq.api_key, "gsk_from_json");
        assert_eq!(groq.model, "openai/gpt-oss-120b");
    }

    #[test]
    fn config_path_is_portable_toml() {
        let path = config_path();
        assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("config.toml"));
    }
}
