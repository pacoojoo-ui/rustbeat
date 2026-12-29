# RustBeat — Reproductor de Música Online y Local en Rust

Reproductor de música de escritorio construido en **Rust** (`eframe`/`egui` + `rodio` + `reqwest`) que te permite buscar y reproducir música directamente desde internet además de tu biblioteca local.

## Obtener el ejecutable (.exe) sin instalar Rust (GitHub Actions)

1. Crea una cuenta gratuita en [github.com](https://github.com) y crea un **repositorio nuevo** (puede ser privado o público).
2. Descomprime este ZIP y sube **todos los archivos y carpetas** que están dentro de `rustbeat` (incluyendo la carpeta oculta `.github`, `Cargo.toml` y `src`) a la raíz de ese repositorio.
3. Abre la pestaña **Actions** en tu repositorio de GitHub y espera 3–5 minutos a que termine el flujo **Compilar RustBeat** (marca verde ✓).
4. Haz clic en esa ejecución, baja hasta la sección **Artifacts** y descarga **rustbeat-windows** (contiene `rustbeat.exe` listo para abrir con doble clic), **rustbeat-macos** o **rustbeat-linux**.

## Fuentes de música

1. **Audius (Streaming directo):** funciona nada más abrir el programa, sin claves API ni programas extra. Busca y reproduce canciones completas por HTTP.
2. **YouTube (vía `yt-dlp`):** permite buscar y reproducir prácticamente cualquier canción del mundo. Guarda caché temporal para que volver a escuchar una canción sea instantáneo.
   - *(Opcional, solo para YouTube)* instala `yt-dlp` y `ffmpeg`:
     - **Windows:** `winget install yt-dlp.yt-dlp` y `winget install Gyan.FFmpeg`
     - **macOS:** `brew install yt-dlp ffmpeg`
     - **Linux:** `sudo apt install yt-dlp ffmpeg`
3. **Mi Biblioteca (Local):** abre carpetas completas o archivos individuales en MP3, FLAC, WAV, OGG, M4A y AAC.

## Compilar en tu PC (opcional)

Si prefieres compilarlo localmente con Rust ([rustup.rs](https://rustup.rs)):

```bash
cd rustbeat
cargo run --release
```

*(En Linux Ubuntu/Debian instala antes: `sudo apt install libasound2-dev pkg-config libgtk-3-dev`)*
