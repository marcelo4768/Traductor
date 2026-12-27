//! Soporte para Argos Translate local/offline.
//!
//! Detecta si `argostranslate` está disponible en un entorno virtual propio
//! (creado en el directorio de configuración del usuario) o en el Python del
//! sistema, gestiona idiomas como paquetes y traduce Español <-> Inglés.

use crate::config::config_dir;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const DETECT_TIMEOUT: Duration = Duration::from_secs(8);
const VENV_TIMEOUT: Duration = Duration::from_secs(180);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(900);
const UNINSTALL_TIMEOUT: Duration = Duration::from_secs(180);
const TRANSLATE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy)]
pub struct LanguageOption {
    pub code: &'static str,
    pub label: &'static str,
}

pub const SUPPORTED_LANGUAGES: &[LanguageOption] = &[
    LanguageOption {
        code: "es",
        label: "Español",
    },
    LanguageOption {
        code: "en",
        label: "Inglés",
    },
    LanguageOption {
        code: "pt",
        label: "Portugués",
    },
    LanguageOption {
        code: "fr",
        label: "Francés",
    },
    LanguageOption {
        code: "de",
        label: "Alemán",
    },
    LanguageOption {
        code: "it",
        label: "Italiano",
    },
    LanguageOption {
        code: "ja",
        label: "Japonés",
    },
    LanguageOption {
        code: "zh",
        label: "Chino",
    },
];

const PROBE_SCRIPT: &str = r#"
import argostranslate.package as pkg
pairs = sorted({f"{p.from_code}:{p.to_code}" for p in pkg.get_installed_packages()})
print("PAIRS=" + ",".join(pairs))
"#;

const TRANSLATE_SCRIPT: &str = r#"
import sys
from argostranslate import translate

text = sys.stdin.read()
result = translate.translate(text, sys.argv[1], sys.argv[2])
sys.stdout.write(result)
"#;

const INSTALL_LANGUAGE_SCRIPT: &str = r#"
import sys
import argostranslate.package as pkg

target = sys.argv[1].strip().lower()
existing = [x.strip().lower() for x in sys.argv[2].split(",") if x.strip()]

pkg.update_package_index()
available = pkg.get_available_packages()
installed = {(p.from_code, p.to_code) for p in pkg.get_installed_packages()}

def ensure_pair(a, b):
    if not a or not b or a == b or (a, b) in installed:
        return
    candidate = next(
        (p for p in available if p.from_code == a and p.to_code == b),
        None,
    )
    if candidate is None:
        print(f"Sin paquete {a}->{b}", flush=True)
        return
    print(f"Descargando {a}->{b}...", flush=True)
    path = candidate.download()
    pkg.install_from_path(path)
    installed.add((a, b))

# Primera activación sin idiomas: base Inglés <-> Español.
if not existing and not installed:
    ensure_pair("es", "en")
    ensure_pair("en", "es")

if target != "en":
    ensure_pair(target, "en")
    ensure_pair("en", target)

for other in existing:
    if other not in ("en", target):
        ensure_pair(target, other)
        ensure_pair(other, target)

print("OK", flush=True)
"#;

const UNINSTALL_LANGUAGE_SCRIPT: &str = r#"
import sys
import argostranslate.package as pkg

lang = sys.argv[1].strip().lower()
removed = []
for package in list(pkg.get_installed_packages()):
    if package.from_code == lang or package.to_code == lang:
        pkg.uninstall(package)
        removed.append(f"{package.from_code}->{package.to_code}")

print("REMOVED=" + ",".join(removed), flush=True)
"#;

#[derive(Debug, Clone)]
pub struct ArgosStatus {
    pub installed_pairs: Vec<String>,
    pub installed_languages: Vec<String>,
}

#[derive(Debug, Clone)]
struct PythonRuntime {
    program: OsString,
    base_args: Vec<String>,
}

impl PythonRuntime {
    fn new(program: impl Into<OsString>, base_args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            base_args,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.base_args);
        hide_console(&mut cmd);
        cmd
    }
}

fn hide_console(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

fn venv_dir() -> PathBuf {
    config_dir().join("venv")
}

fn venv_python() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        venv_dir().join("Scripts").join("python.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        venv_dir().join("bin").join("python")
    }
}

fn system_python_candidates() -> Vec<PythonRuntime> {
    #[cfg(target_os = "windows")]
    {
        vec![
            PythonRuntime::new("python", Vec::new()),
            PythonRuntime::new("py", vec!["-3".to_string()]),
            PythonRuntime::new("python3", Vec::new()),
        ]
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![
            PythonRuntime::new("python3", Vec::new()),
            PythonRuntime::new("python", Vec::new()),
        ]
    }
}

fn app_venv_runtime() -> Option<PythonRuntime> {
    let python = venv_python();
    if python.is_file() {
        Some(PythonRuntime::new(python.into_os_string(), Vec::new()))
    } else {
        None
    }
}

async fn run_output(
    mut cmd: Command,
    timeout: Duration,
    action: &str,
) -> Result<Output, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    match tokio::time::timeout(timeout, cmd.output()).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(err)) => Err(format!("No se pudo ejecutar {}: {:#}", action, err)),
        Err(_) => Err(format!(
            "Tiempo de espera agotado durante {} ({} s).",
            action,
            timeout.as_secs()
        )),
    }
}

async fn probe_python(runtime: &PythonRuntime) -> bool {
    let mut cmd = runtime.command();
    cmd.args([
        "-c",
        "import sys; print(sys.version_info[0]); sys.exit(0 if sys.version_info[0] >= 3 else 1)",
    ]);
    matches!(
        run_output(cmd, DETECT_TIMEOUT, "la comprobación de Python").await,
        Ok(output) if output.status.success()
    )
}

async fn probe_argostranslate(runtime: &PythonRuntime) -> Option<Vec<String>> {
    let mut cmd = runtime.command();
    cmd.args(["-c", PROBE_SCRIPT]);
    let output = run_output(cmd, DETECT_TIMEOUT, "la detección de argostranslate")
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().find_map(|line| line.strip_prefix("PAIRS="))?;
    Some(
        line.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

async fn find_argos_runtime() -> Option<(PythonRuntime, Vec<String>)> {
    if let Some(runtime) = app_venv_runtime() {
        if let Some(pairs) = probe_argostranslate(&runtime).await {
            return Some((runtime, pairs));
        }
    }

    for runtime in system_python_candidates() {
        if let Some(pairs) = probe_argostranslate(&runtime).await {
            return Some((runtime, pairs));
        }
    }

    None
}

async fn system_python_base() -> Option<PythonRuntime> {
    for runtime in system_python_candidates() {
        if probe_python(&runtime).await {
            return Some(runtime);
        }
    }
    None
}

pub async fn detect_status() -> ArgosStatus {
    match find_argos_runtime().await {
        Some((_runtime, pairs)) => {
            let languages: BTreeSet<String> = pairs
                .iter()
                .filter_map(|pair| pair.split_once(':'))
                .flat_map(|(from, to)| [from.to_string(), to.to_string()])
                .collect();
            ArgosStatus {
                installed_pairs: pairs,
                installed_languages: languages.into_iter().collect(),
            }
        }
        None => ArgosStatus {
            installed_pairs: Vec::new(),
            installed_languages: Vec::new(),
        },
    }
}

async fn ensure_venv() -> Result<PathBuf, String> {
    let python = venv_python();
    if python.is_file() {
        return Ok(python);
    }

    let base = system_python_base().await.ok_or_else(|| {
        "No se encontró Python 3 en el sistema. Instala Python 3 para usar Argos Translate."
            .to_string()
    })?;

    let dir = venv_dir();
    if let Some(parent) = dir.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|err| {
            format!(
                "No se pudo crear el directorio de configuración {}: {:#}",
                parent.display(),
                err
            )
        })?;
    }

    let mut cmd = base.command();
    cmd.arg("-m").arg("venv").arg("--clear").arg(&dir);
    let output = run_output(
        cmd,
        VENV_TIMEOUT,
        "la creación del entorno virtual de Python",
    )
    .await?;
    if !output.status.success() {
        return Err(command_failure(
            "La creación del entorno virtual de Python",
            &output,
        ));
    }

    if python.is_file() {
        Ok(python)
    } else {
        Err(format!(
            "Python terminó sin crear el intérprete esperado en {}",
            python.display()
        ))
    }
}

fn command_failure(action: &str, output: &Output) -> String {
    let mut message = format!(
        "{} falló (código {:?}).",
        action,
        output.status.code()
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = stdout.trim();
    let stderr = stderr.trim();
    if !stdout.is_empty() {
        message.push_str("\nSalida:\n");
        message.push_str(stdout);
    }
    if !stderr.is_empty() {
        message.push_str("\nErrores:\n");
        message.push_str(stderr);
    }
    message
}

async fn install_argostranslate(runtime: &PythonRuntime) -> Result<(), String> {
    let mut cmd = runtime.command();
    cmd.args([
        "-m",
        "pip",
        "install",
        "--disable-pip-version-check",
        "--upgrade",
        "argostranslate",
    ]);
    let output = run_output(
        cmd,
        INSTALL_TIMEOUT,
        "la instalación de argostranslate con pip",
    )
    .await?;
    if !output.status.success() {
        return Err(command_failure(
            "La instalación de argostranslate con pip",
            &output,
        ));
    }
    Ok(())
}

/// Instala un idioma y sus paquetes necesarios en segundo plano.
/// Si el entorno virtual o argostranslate no existen, los instala primero.
pub async fn install_language(
    lang: &str,
    existing_languages: &[String],
) -> Result<String, String> {
    let python = ensure_venv().await?;
    let runtime = PythonRuntime::new(python.into_os_string(), Vec::new());

    if probe_argostranslate(&runtime).await.is_none() {
        install_argostranslate(&runtime).await?;
    }

    let existing = existing_languages.join(",");
    let mut cmd = runtime.command();
    cmd.args(["-c", INSTALL_LANGUAGE_SCRIPT, lang, &existing]);
    let output = run_output(
        cmd,
        INSTALL_TIMEOUT,
        "la instalación de los paquetes de idioma de Argos",
    )
    .await?;

    if !output.status.success() {
        return Err(command_failure(
            "La instalación de los paquetes de idioma de Argos",
            &output,
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut summary = stdout.trim().to_string();
    if !stderr.trim().is_empty() {
        summary.push_str("\nAvisos:\n");
        summary.push_str(stderr.trim());
    }
    Ok(summary)
}

/// Desinstala todos los paquetes de idioma que involucran a `lang`.
pub async fn uninstall_language(lang: &str) -> Result<String, String> {
    let (runtime, _pairs) = find_argos_runtime().await.ok_or_else(|| {
        "Argos Translate no está instalado en el entorno local.".to_string()
    })?;

    let mut cmd = runtime.command();
    cmd.args(["-c", UNINSTALL_LANGUAGE_SCRIPT, lang]);
    let output = run_output(
        cmd,
        UNINSTALL_TIMEOUT,
        "la desinstalación de los paquetes de idioma de Argos",
    )
    .await?;

    if !output.status.success() {
        return Err(command_failure(
            "La desinstalación de los paquetes de idioma de Argos",
            &output,
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn detect_language(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let mut es_score = 0i32;
    let mut en_score = 0i32;

    for ch in lower.chars() {
        match ch {
            'ñ' | '¿' | '¡' => es_score += 4,
            'á' | 'é' | 'í' | 'ó' | 'ú' | 'ü' => es_score += 2,
            _ => {}
        }
    }

    for word in lower.split(|ch: char| !ch.is_alphabetic()) {
        if word.is_empty() {
            continue;
        }
        if SPANISH_COMMON.contains(&word) {
            es_score += 2;
        }
        if ENGLISH_COMMON.contains(&word) {
            en_score += 2;
        }
    }

    if es_score == 0 && en_score == 0 {
        "en"
    } else if es_score >= en_score {
        "es"
    } else {
        "en"
    }
}

const SPANISH_COMMON: &[&str] = &[
    "el", "la", "los", "las", "de", "del", "que", "y", "en", "un", "una", "unos", "unas", "es",
    "son", "por", "para", "con", "sin", "sobre", "no", "se", "al", "lo", "como", "más", "pero",
    "sus", "le", "ya", "este", "esta", "estos", "estas", "entre", "cuando", "muy", "también",
    "me", "hasta", "hay", "donde", "quien", "desde", "todo", "todos", "nos", "durante", "uno",
    "les", "ni", "contra", "otros", "ese", "eso", "ante", "ellos", "esto", "mí", "antes",
    "algunos", "qué", "yo", "otro", "otra", "él", "tanto", "esa", "mucho", "quienes", "nada",
    "muchos", "cual", "poco", "ella", "estar", "algunas", "algo", "nosotros", "mi", "mis", "tú",
    "te", "ti", "tu", "tus", "ellas", "nuestro", "nuestra", "hola", "mundo", "gracias", "buenos",
    "buenas", "días", "tardes", "noches", "cómo", "estás", "está", "soy", "eres", "tengo",
    "tiene", "puedo", "puede", "quiero", "hacer", "favor", "adiós", "hoy", "mañana", "ayer",
];

const ENGLISH_COMMON: &[&str] = &[
    "the", "be", "to", "of", "and", "a", "in", "that", "have", "i", "it", "for", "not", "on",
    "with", "he", "as", "you", "do", "at", "this", "but", "his", "by", "from", "they", "we",
    "say", "her", "she", "or", "an", "will", "my", "one", "all", "would", "there", "their",
    "what", "so", "up", "out", "if", "about", "who", "get", "which", "go", "me", "when", "make",
    "can", "like", "time", "no", "just", "him", "know", "take", "people", "into", "year", "your",
    "good", "some", "could", "them", "see", "other", "than", "then", "now", "look", "only", "come",
    "its", "over", "think", "also", "back", "after", "use", "two", "how", "our", "work", "first",
    "well", "way", "even", "new", "want", "because", "any", "these", "give", "day", "most", "us",
    "is", "are", "was", "were", "been", "has", "had", "did", "does", "hello", "world", "thanks",
    "thank", "please", "morning", "afternoon", "evening", "night", "goodbye", "today", "tomorrow",
    "yesterday", "am", "you", "your", "how",
];

/// Traduce texto detectando automáticamente Español <-> Inglés.
pub async fn translate(text: &str, cancel: &CancellationToken) -> Result<String, String> {
    let source = detect_language(text);
    let target = if source == "es" { "en" } else { "es" };
    translate_between(text, source, target, cancel).await
}

async fn translate_between(
    text: &str,
    from: &'static str,
    to: &'static str,
    cancel: &CancellationToken,
) -> Result<String, String> {
    let (runtime, _) = find_argos_runtime().await.ok_or_else(|| {
        "Argos Translate no está instalado. Abre la configuración (⚙) y añade un idioma, o selecciona el motor de IA."
            .to_string()
    })?;

    let mut cmd = runtime.command();
    cmd.args(["-c", TRANSLATE_SCRIPT, from, to])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let owned_text = text.to_string();
    let future = async move {
        let mut child = cmd.spawn().map_err(|err| {
            format!("No se pudo iniciar Python para Argos Translate: {:#}", err)
        })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(owned_text.as_bytes()).await.map_err(|err| {
                format!("No se pudo enviar el texto a Argos Translate: {:#}", err)
            })?;
        }

        let output = child.wait_with_output().await.map_err(|err| {
            format!("Error esperando la salida de Argos Translate: {:#}", err)
        })?;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

        if !output.status.success() {
            let detail = if stderr.is_empty() {
                "sin detalle de error".to_string()
            } else {
                stderr
            };
            return Err(format!(
                "Argos Translate falló (código {:?}): {}",
                output.status.code(),
                detail
            ));
        }

        if stdout.trim().is_empty() {
            let extra = if stderr.is_empty() {
                String::new()
            } else {
                format!(" Detalle: {}", stderr)
            };
            return Err(format!(
                "Argos Translate devolvió una traducción vacía.{}",
                extra
            ));
        }

        Ok(stdout)
    };

    tokio::select! {
        _ = cancel.cancelled() => Err("traducción Argos cancelada".to_string()),
        result = tokio::time::timeout(TRANSLATE_TIMEOUT, future) => match result {
            Ok(result) => result,
            Err(_) => Err(format!(
                "Argos Translate agotó el tiempo de espera ({} s).",
                TRANSLATE_TIMEOUT.as_secs()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_spanish_and_english_without_accents() {
        assert_eq!(detect_language("hola mundo"), "es");
        assert_eq!(detect_language("hello world"), "en");
        assert_eq!(detect_language("Hola, ¿cómo estás?"), "es");
        assert_eq!(detect_language("How are you today?"), "en");
    }

    #[test]
    fn translates_between_es_and_en_directions() {
        assert_eq!(
            if detect_language("Buenos días, gracias") == "es" {
                "en"
            } else {
                "es"
            },
            "en"
        );
        assert_eq!(
            if detect_language("Good morning, thanks") == "es" {
                "en"
            } else {
                "es"
            },
            "es"
        );
    }

    #[test]
    fn venv_path_is_inside_app_config_dir() {
        let path = venv_python();
        assert!(path.starts_with(config_dir()));
        assert!(path.starts_with(config_dir().join("venv")));
    }

    #[test]
    fn supported_languages_include_base_and_extras() {
        let codes: Vec<&str> = SUPPORTED_LANGUAGES.iter().map(|l| l.code).collect();
        assert!(codes.contains(&"es"));
        assert!(codes.contains(&"en"));
        assert!(codes.contains(&"pt"));
        assert!(codes.contains(&"fr"));
        assert!(codes.contains(&"de"));
        assert!(codes.contains(&"it"));
        assert!(codes.contains(&"ja"));
        assert!(codes.contains(&"zh"));
    }
}
