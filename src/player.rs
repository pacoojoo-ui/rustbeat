use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RepeatMode::Off => "Repetir: No",
            RepeatMode::All => "Repetir: Lista",
            RepeatMode::One => "Repetir: Una",
        }
    }
}

pub struct AudioPlayer {
    // Mantener `_stream` vivo mientras exista el reproductor para no cortar el audio.
    _stream: OutputStream,
    stream_handle: OutputStreamHandle,
    sink: Option<Sink>,
    volume: f32,
    muted: bool,
    duration: Option<Duration>,
}

impl AudioPlayer {
    pub fn new() -> Result<Self, String> {
        let (stream, stream_handle) = OutputStream::try_default()
            .map_err(|e| format!("No se pudo inicializar la salida de audio: {e}"))?;

        Ok(Self {
            _stream: stream,
            stream_handle,
            sink: None,
            volume: 0.8,
            muted: false,
            duration: None,
        })
    }

    pub fn play_file(&mut self, path: &Path, fallback_duration: Option<Duration>) -> Result<(), String> {
        self.stop();

        let file =
            File::open(path).map_err(|e| format!("No se pudo abrir el archivo: {e}"))?;
        let source = Decoder::new(BufReader::new(file))
            .map_err(|e| format!("No se pudo decodificar el audio: {e}"))?;

        self.duration = source.total_duration().or(fallback_duration);

        let sink = Sink::try_new(&self.stream_handle)
            .map_err(|e| format!("No se pudo crear el canal de reproducción: {e}"))?;

        sink.set_volume(self.effective_volume());
        sink.append(source);
        sink.play();

        self.sink = Some(sink);
        Ok(())
    }

    pub fn play_bytes(&mut self, bytes: Vec<u8>, fallback_duration: Option<Duration>) -> Result<(), String> {
        self.stop();

        let cursor = Cursor::new(bytes);
        let source = Decoder::new(cursor)
            .map_err(|e| format!("No se pudo decodificar el audio descargado: {e}"))?;

        self.duration = source.total_duration().or(fallback_duration);

        let sink = Sink::try_new(&self.stream_handle)
            .map_err(|e| format!("No se pudo crear el canal de reproducción: {e}"))?;

        sink.set_volume(self.effective_volume());
        sink.append(source);
        sink.play();

        self.sink = Some(sink);
        Ok(())
    }

    pub fn toggle_pause(&self) {
        if let Some(sink) = &self.sink {
            if sink.is_paused() {
                sink.play();
            } else {
                sink.pause();
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.duration = None;
    }

    pub fn is_playing(&self) -> bool {
        self.sink
            .as_ref()
            .map(|s| !s.is_paused() && !s.empty())
            .unwrap_or(false)
    }

    pub fn has_active_track(&self) -> bool {
        self.sink.is_some()
    }

    pub fn is_finished(&self) -> bool {
        self.sink.as_ref().map(|s| s.empty()).unwrap_or(false)
    }

    pub fn position(&self) -> Duration {
        self.sink
            .as_ref()
            .map(|s| s.get_pos())
            .unwrap_or(Duration::ZERO)
    }

    pub fn duration(&self) -> Option<Duration> {
        self.duration
    }

    pub fn seek(&self, position: Duration) -> Result<(), String> {
        if let Some(sink) = &self.sink {
            sink.try_seek(position)
                .map_err(|e| format!("No se pudo adelantar/retroceder esta pista: {e:?}"))?;
        }
        Ok(())
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if self.volume > 0.0 && self.muted {
            self.muted = false;
        }
        self.apply_volume();
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.apply_volume();
    }

    fn effective_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume
        }
    }

    fn apply_volume(&self) {
        if let Some(sink) = &self.sink {
            sink.set_volume(self.effective_volume());
        }
    }
}

pub fn format_duration(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}
