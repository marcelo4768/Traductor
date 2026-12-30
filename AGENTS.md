# Normas del repositorio

Estas normas son de cumplimiento permanente para cualquier agente o colaborador que modifique este repositorio.

## 1. Compilación en macOS (GitHub Actions)

- Usar exclusivamente el runner oficial Apple Silicon vigente `macos-15` (`macos-14` fue retirado por GitHub).
- Nunca usar etiquetas no soportadas como `macos-14-arm64-us-default` ni runners Intel (`macos-13`, `macos-15-intel`, etc.).
- Compilar únicamente para el target `aarch64-apple-darwin`.
- Está prohibido generar binarios universales (`lipo`) o compilar para `x86_64-apple-darwin`.

## 2. Seguridad en Git

- Verificar siempre `git status` antes de hacer commit.
- Nunca incluir en el repositorio ni en los commits archivos sensibles, en particular:
  - `config.toml`
  - `.env.local`
  - `crash.log`
  - cualquier archivo con claves API, secretos, credenciales o certificados privados.
- Agregar únicamente al staging los archivos relacionados con el cambio solicitado; no usar `git add -A` ni `git add .` de forma indiscriminada.

## 3. Releases automatizadas

- Al actualizar el repositorio y las releases, hacer push a la rama principal (`main` o `master`).
- Crear y subir el siguiente tag `v*` correlativo, incrementando la versión patch sobre el último tag existente (por ejemplo, `v1.0.2` -> `v1.0.3`), para disparar GitHub Actions y publicar la nueva Release.
- El job de macOS (`macos-15` / `aarch64-apple-darwin`) debe tener `continue-on-error: true` y no bloquear la publicación: la Release debe depender solo de Linux/Windows y publicar los artefactos disponibles (glob), de modo que una falta temporal de capacidad del runner macOS arm64 no impida publicar y luego se pueda reintentar solo macOS con `Re-run failed jobs`.
