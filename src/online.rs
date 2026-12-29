use serde::Deserialize;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlineSource {
    Audius,
    YouTube,
}

impl OnlineSource {
    pub fn label(self) -> &'static str {
        match self {
            OnlineSource::Audius => "Audius (Streaming directo)",
            OnlineSource::YouTube => "YouTube (vía yt-dlp)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OnlineTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_secs: Option<u64>,
    pub source: OnlineSource,
    pub stream_url: String,
}

#[derive(Deserialize)]
struct AudiusHostsResponse {
    data: Vec<String>,
}

#[derive(Deserialize)]
struct AudiusSearchResponse {
    data: Vec<AudiusTrackItem>,
}

#[derive(Deserialize)]
struct AudiusTrackItem {
    id: String,
    title: String,
    duration: Option<u64>,
    user: Option<AudiusUser>,
}

#[derive(Deserialize)]
struct AudiusUser {
    name: String,
}

#[derive(Deserialize)]
struct YtDlpEntry {
    id: Option<String>,
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    duration: Option<f64>,
}

fn build_http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent("RustBeat/0.2")
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|e| format!("Error al crear cliente HTTP: {e}"))
}

fn resolve_audius_host(client: &reqwest::blocking::Client) -> String {
    let fallback = "https://discoveryprovider.audius.co".to_string();
    let Ok(resp) = client.get("https://api.audius.co").send() else {
        return fallback;
    };
    let Ok(parsed) = resp.json::<AudiusHostsResponse>() else {
        return fallback;
    };
    parsed
        .data
        .into_iter()
        .next()
        .unwrap_or(fallback)
        .trim_end_matches('/')
        .to_string()
}

pub fn search_online(source: OnlineSource, query: &str) -> Result<Vec<OnlineTrack>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    match source {
        OnlineSource::Audius => search_audius(trimmed),
        OnlineSource::YouTube => search_youtube(trimmed),
    }
}

fn search_audius(query: &str) -> Result<Vec<OnlineTrack>, String> {
    let client = build_http_client()?;
    let host = resolve_audius_host(&client);
    let encoded = urlencoding::encode(query);
    let url = format!("{host}/v1/tracks/search?query={encoded}&app_name=RustBeat");

    let response = client
        .get(&url)
        .send()
        .map_err(|e| format!("Error de conexión con Audius: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Audius devolvió un error: {e}"))?;

    let payload: AudiusSearchResponse = response
        .json()
        .map_err(|e| format!("No se pudo leer la respuesta de Audius: {e}"))?;

    let tracks = payload
        .data
        .into_iter()
        .take(30)
        .map(|item| {
            let stream_url = format!("{host}/v1/tracks/{}/stream?app_name=RustBeat", item.id);
            OnlineTrack {
                id: item.id,
                title: item.title,
                artist: item
                    .user
                    .map(|u| u.name)
                    .unwrap_or_else(|| "Artista desconocido".to_string()),
                duration_secs: item.duration,
                source: OnlineSource::Audius,
                stream_url,
            }
        })
        .collect();

    Ok(tracks)
}

fn search_youtube(query: &str) -> Result<Vec<OnlineTrack>, String> {
    let search_arg = format!("ytsearch15:{query}");
    let output = Command::new("yt-dlp")
        .args([
            "--flat-playlist",
            "--dump-json",
            "--no-warnings",
            "--skip-download",
            &search_arg,
        ])
        .output()
        .map_err(|_| {
            "No se encontró `yt-dlp` en tu sistema. Instálalo (ej. `winget install yt-dlp.yt-dlp` o `brew install yt-dlp`) o usa la fuente Audius.".to_string()
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("yt-dlp falló al buscar: {}", stderr.trim()));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut results = Vec::new();

    for line in stdout.lines() {
        if let Ok(entry) = serde_json::from_str::<YtDlpEntry>(line) {
            let Some(id) = entry.id else {
                continue;
            };
            let title = entry.title.unwrap_or_else(|| "Sin título".to_string());
            let artist = entry
                .uploader
                .or(entry.channel)
                .unwrap_or_else(|| "YouTube".to_string());
            let duration_secs = entry.duration.map(|d| d.max(0.0).round() as u64);

            results.push(OnlineTrack {
                stream_url: format!("https://www.youtube.com/watch?v={id}"),
                id,
                title,
                artist,
                duration_secs,
                source: OnlineSource::YouTube,
            });
        }
    }

    Ok(results)
}

pub enum DownloadedAudio {
    Bytes(Vec<u8>),
    LocalFile(PathBuf),
}

pub fn fetch_online_audio(track: &OnlineTrack) -> Result<DownloadedAudio, String> {
    match track.source {
        OnlineSource::Audius => {
            let client = build_http_client()?;
            let bytes = client
                .get(&track.stream_url)
                .send()
                .map_err(|e| format!("No se pudo descargar el audio: {e}"))?
                .error_for_status()
                .map_err(|e| format!("Error al obtener el stream: {e}"))?
                .bytes()
                .map_err(|e| format!("Error leyendo los datos de audio: {e}"))?
                .to_vec();
            Ok(DownloadedAudio::Bytes(bytes))
        }
        OnlineSource::YouTube => download_youtube_audio(track),
    }
}

fn download_youtube_audio(track: &OnlineTrack) -> Result<DownloadedAudio, String> {
    let cache_dir = std::env::temp_dir().join("rustbeat_cache");
    fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("No se pudo crear la carpeta temporal: {e}"))?;

    let safe_id: String = track
        .id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();

    let target_mp3 = cache_dir.join(format!("{safe_id}.mp3"));
    if target_mp3.exists() {
        return Ok(DownloadedAudio::LocalFile(target_mp3));
    }

    let output_template = cache_dir
        .join(format!("{safe_id}.%(ext)s"))
        .to_string_lossy()
        .to_string();

    let output = Command::new("yt-dlp")
        .args([
            "-x",
            "--audio-format",
            "mp3",
            "--audio-quality",
            "0",
            "--no-playlist",
            "--no-warnings",
            "-o",
            &output_template,
            &track.stream_url,
        ])
        .output()
        .map_err(|_| {
            "No se encontró `yt-dlp` (necesario junto con `ffmpeg` para reproducir desde YouTube)."
                .to_string()
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "No se pudo obtener el audio de YouTube (verifica que `ffmpeg` esté instalado): {}",
            stderr.trim()
        ));
    }

    if target_mp3.exists() {
        Ok(DownloadedAudio::LocalFile(target_mp3))
    } else {
        Err("yt-dlp terminó pero no generó el archivo MP3 esperado.".to_string())
    }
}
