#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod library;
mod online;
mod player;

use eframe::egui;
use library::{load_files, scan_folder, Track, SUPPORTED_EXTENSIONS};
use online::{fetch_online_audio, search_online, DownloadedAudio, OnlineSource, OnlineTrack};
use player::{format_duration, AudioPlayer, RepeatMode};
use rand::Rng;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1020.0, 660.0])
            .with_min_inner_size([740.0, 500.0])
            .with_title("RustBeat — Música Online y Local"),
        ..Default::default()
    };

    eframe::run_native(
        "RustBeat",
        options,
        Box::new(|cc| Ok(Box::new(MusicApp::new(cc)))),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppTab {
    Online,
    Local,
}

#[derive(Debug, Clone)]
enum NowPlaying {
    Local(usize),
    Online(usize),
}

enum BackgroundEvent {
    SearchFinished {
        request_id: u64,
        result: Result<Vec<OnlineTrack>, String>,
    },
    AudioLoaded {
        request_id: u64,
        index: usize,
        track: OnlineTrack,
        result: Result<DownloadedAudio, String>,
    },
}

struct MusicApp {
    player: Option<AudioPlayer>,
    active_tab: AppTab,

    // Biblioteca local
    local_tracks: Vec<Track>,
    local_search_query: String,
    format_filter: Option<String>,

    // Búsqueda online
    online_source: OnlineSource,
    online_query: String,
    online_tracks: Vec<OnlineTrack>,
    is_searching: bool,
    is_buffering: bool,
    search_request_id: u64,
    audio_request_id: u64,

    // Estado de reproducción
    now_playing: Option<NowPlaying>,
    now_playing_label: String,
    shuffle: bool,
    repeat: RepeatMode,
    status_message: Option<String>,

    // Canal para tareas en segundo plano (HTTP / yt-dlp)
    bg_tx: Sender<BackgroundEvent>,
    bg_rx: Receiver<BackgroundEvent>,
}

impl MusicApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_theme(&cc.egui_ctx);

        let (player, status_message) = match AudioPlayer::new() {
            Ok(p) => (Some(p), None),
            Err(err) => (None, Some(err)),
        };

        let (bg_tx, bg_rx) = mpsc::channel();

        Self {
            player,
            active_tab: AppTab::Online,
            local_tracks: Vec::new(),
            local_search_query: String::new(),
            format_filter: None,
            online_source: OnlineSource::Audius,
            online_query: String::new(),
            online_tracks: Vec::new(),
            is_searching: false,
            is_buffering: false,
            search_request_id: 0,
            audio_request_id: 0,
            now_playing: None,
            now_playing_label: "Ninguna canción seleccionada".to_string(),
            shuffle: false,
            repeat: RepeatMode::Off,
            status_message,
            bg_tx,
            bg_rx,
        }
    }

    fn trigger_online_search(&mut self) {
        let query = self.online_query.trim().to_string();
        if query.is_empty() {
            return;
        }

        self.search_request_id += 1;
        let req_id = self.search_request_id;
        let source = self.online_source;
        let tx = self.bg_tx.clone();

        self.is_searching = true;
        self.status_message = Some(format!("Buscando \"{query}\" en {}...", source.label()));

        thread::spawn(move || {
            let result = search_online(source, &query);
            let _ = tx.send(BackgroundEvent::SearchFinished {
                request_id: req_id,
                result,
            });
        });
    }

    fn play_online_index(&mut self, index: usize) {
        let Some(track) = self.online_tracks.get(index).cloned() else {
            return;
        };

        self.audio_request_id += 1;
        let req_id = self.audio_request_id;
        let tx = self.bg_tx.clone();

        self.is_buffering = true;
        self.now_playing = Some(NowPlaying::Online(index));
        self.now_playing_label = format!("{}  —  {}", track.title, track.artist);
        self.status_message = Some(format!("Cargando \"{}\"...", track.title));

        thread::spawn(move || {
            let result = fetch_online_audio(&track);
            let _ = tx.send(BackgroundEvent::AudioLoaded {
                request_id: req_id,
                index,
                track,
                result,
            });
        });
    }

    fn play_local_index(&mut self, index: usize) {
        let Some(track) = self.local_tracks.get(index) else {
            return;
        };
        let path = track.path.clone();
        let title = track.title.clone();
        let folder = track.folder.clone();

        self.audio_request_id += 1;
        self.is_buffering = false;

        if let Some(player) = &mut self.player {
            match player.play_file(&path, None) {
                Ok(()) => {
                    self.now_playing = Some(NowPlaying::Local(index));
                    self.now_playing_label = format!("{title}  —  {folder}");
                    self.status_message = None;
                }
                Err(err) => {
                    self.status_message = Some(format!("Error al reproducir \"{title}\": {err}"));
                }
            }
        } else {
            self.status_message = Some("No hay dispositivo de audio disponible.".to_string());
        }
    }

    fn poll_background_events(&mut self) {
        while let Ok(event) = self.bg_rx.try_recv() {
            match event {
                BackgroundEvent::SearchFinished { request_id, result } => {
                    if request_id != self.search_request_id {
                        continue;
                    }
                    self.is_searching = false;
                    match result {
                        Ok(tracks) => {
                            let count = tracks.len();
                            self.online_tracks = tracks;
                            self.status_message = if count == 0 {
                                Some("No se encontraron resultados para esa búsqueda.".to_string())
                            } else {
                                Some(format!("Se encontraron {count} canción(es)."))
                            };
                        }
                        Err(err) => {
                            self.status_message = Some(err);
                        }
                    }
                }
                BackgroundEvent::AudioLoaded {
                    request_id,
                    index,
                    track,
                    result,
                } => {
                    if request_id != self.audio_request_id {
                        continue;
                    }
                    self.is_buffering = false;
                    let fallback_dur = track.duration_secs.map(Duration::from_secs);

                    match result {
                        Ok(DownloadedAudio::Bytes(bytes)) => {
                            if let Some(player) = &mut self.player {
                                match player.play_bytes(bytes, fallback_dur) {
                                    Ok(()) => {
                                        self.now_playing = Some(NowPlaying::Online(index));
                                        self.now_playing_label =
                                            format!("{}  —  {}", track.title, track.artist);
                                        self.status_message = None;
                                    }
                                    Err(err) => {
                                        self.status_message = Some(err);
                                    }
                                }
                            }
                        }
                        Ok(DownloadedAudio::LocalFile(path)) => {
                            if let Some(player) = &mut self.player {
                                match player.play_file(&path, fallback_dur) {
                                    Ok(()) => {
                                        self.now_playing = Some(NowPlaying::Online(index));
                                        self.now_playing_label =
                                            format!("{}  —  {}", track.title, track.artist);
                                        self.status_message = None;
                                    }
                                    Err(err) => {
                                        self.status_message = Some(err);
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            self.status_message = Some(err);
                        }
                    }
                }
            }
        }
    }

    fn add_local_tracks(&mut self, incoming: Vec<Track>) {
        let existing: HashSet<PathBuf> = self.local_tracks.iter().map(|t| t.path.clone()).collect();
        let mut added = 0usize;

        for track in incoming {
            if !existing.contains(&track.path) {
                self.local_tracks.push(track);
                added += 1;
            }
        }

        if added > 0 {
            self.status_message = Some(format!("Se agregaron {added} canción(es) a tu biblioteca."));
        } else {
            self.status_message =
                Some("No se encontraron canciones nuevas en la selección.".to_string());
        }
    }

    fn open_folder_dialog(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            let found = scan_folder(&folder);
            self.add_local_tracks(found);
        }
    }

    fn open_files_dialog(&mut self) {
        if let Some(files) = rfd::FileDialog::new()
            .add_filter("Archivos de audio", SUPPORTED_EXTENSIONS)
            .pick_files()
        {
            let found = load_files(files);
            self.add_local_tracks(found);
        }
    }

    fn play_next(&mut self, auto_triggered: bool) {
        match self.now_playing.clone() {
            Some(NowPlaying::Online(current)) => {
                if self.online_tracks.is_empty() {
                    return;
                }
                if auto_triggered && self.repeat == RepeatMode::One {
                    self.play_online_index(current);
                    return;
                }
                if let Some(next_idx) = self.compute_next_index(
                    Some(current),
                    self.online_tracks.len(),
                    auto_triggered,
                ) {
                    self.play_online_index(next_idx);
                } else if let Some(player) = &mut self.player {
                    player.stop();
                }
            }
            Some(NowPlaying::Local(current)) => {
                if self.local_tracks.is_empty() {
                    return;
                }
                if auto_triggered && self.repeat == RepeatMode::One {
                    self.play_local_index(current);
                    return;
                }
                if let Some(next_idx) = self.compute_next_index(
                    Some(current),
                    self.local_tracks.len(),
                    auto_triggered,
                ) {
                    self.play_local_index(next_idx);
                } else if let Some(player) = &mut self.player {
                    player.stop();
                }
            }
            None => match self.active_tab {
                AppTab::Online if !self.online_tracks.is_empty() => self.play_online_index(0),
                AppTab::Local if !self.local_tracks.is_empty() => self.play_local_index(0),
                _ => {}
            },
        }
    }

    fn play_previous(&mut self) {
        match self.now_playing.clone() {
            Some(NowPlaying::Online(current)) if !self.online_tracks.is_empty() => {
                let prev = if current == 0 {
                    self.online_tracks.len() - 1
                } else {
                    current - 1
                };
                self.play_online_index(prev);
            }
            Some(NowPlaying::Local(current)) if !self.local_tracks.is_empty() => {
                let prev = if current == 0 {
                    self.local_tracks.len() - 1
                } else {
                    current - 1
                };
                self.play_local_index(prev);
            }
            _ => {}
        }
    }

    fn compute_next_index(
        &self,
        current: Option<usize>,
        len: usize,
        auto_triggered: bool,
    ) -> Option<usize> {
        if len == 0 {
            return None;
        }
        if self.shuffle && len > 1 {
            let mut rng = rand::thread_rng();
            loop {
                let candidate = rng.gen_range(0..len);
                if Some(candidate) != current {
                    return Some(candidate);
                }
            }
        }
        match current {
            Some(idx) if idx + 1 < len => Some(idx + 1),
            Some(_) if self.repeat == RepeatMode::All || !auto_triggered => Some(0),
            None => Some(0),
            _ => None,
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            if let Some(player) = &self.player {
                if player.has_active_track() {
                    player.toggle_pause();
                } else {
                    self.play_next(false);
                }
            }
        }

        if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            self.play_next(false);
        }

        if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            self.play_previous();
        }
    }
}

impl eframe::App for MusicApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events();
        self.handle_shortcuts(ctx);

        // Avanzar automáticamente cuando termina la canción actual.
        let should_advance = !self.is_buffering
            && self
                .player
                .as_ref()
                .map(|p| p.has_active_track() && p.is_finished())
                .unwrap_or(false);

        if should_advance {
            self.play_next(true);
        }

        if self.is_searching
            || self.is_buffering
            || self.player.as_ref().map(|p| p.is_playing()).unwrap_or(false)
        {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        // Panel lateral izquierdo
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .default_width(225.0)
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.heading(
                    egui::RichText::new("RustBeat")
                        .size(22.0)
                        .strong()
                        .color(egui::Color32::from_rgb(129, 230, 217)),
                );
                ui.label(
                    egui::RichText::new("Online + Biblioteca local")
                        .size(12.0)
                        .color(egui::Color32::GRAY),
                );
                ui.add_space(14.0);

                if ui
                    .add_sized(
                        [200.0, 34.0],
                        egui::SelectableLabel::new(
                            self.active_tab == AppTab::Online,
                            "🌐  Explorar Online",
                        ),
                    )
                    .clicked()
                {
                    self.active_tab = AppTab::Online;
                }
                ui.add_space(4.0);
                if ui
                    .add_sized(
                        [200.0, 34.0],
                        egui::SelectableLabel::new(
                            self.active_tab == AppTab::Local,
                            "📁  Mi Biblioteca",
                        ),
                    )
                    .clicked()
                {
                    self.active_tab = AppTab::Local;
                }

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(8.0);

                match self.active_tab {
                    AppTab::Online => {
                        ui.label(egui::RichText::new("Fuente de búsqueda").strong());
                        ui.add_space(6.0);
                        ui.radio_value(
                            &mut self.online_source,
                            OnlineSource::Audius,
                            OnlineSource::Audius.label(),
                        );
                        ui.add_space(4.0);
                        ui.radio_value(
                            &mut self.online_source,
                            OnlineSource::YouTube,
                            OnlineSource::YouTube.label(),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(
                                "• Audius funciona directo sin instalar nada.\n• YouTube busca cualquier canción del mundo si tienes `yt-dlp` y `ffmpeg` instalados.",
                            )
                            .size(11.0)
                            .color(egui::Color32::GRAY),
                        );
                    }
                    AppTab::Local => {
                        if ui
                            .add_sized([200.0, 32.0], egui::Button::new("Abrir carpeta..."))
                            .clicked()
                        {
                            self.open_folder_dialog();
                        }
                        ui.add_space(6.0);
                        if ui
                            .add_sized([200.0, 32.0], egui::Button::new("Agregar canciones..."))
                            .clicked()
                        {
                            self.open_files_dialog();
                        }
                        ui.add_space(6.0);
                        if ui
                            .add_sized([200.0, 28.0], egui::Button::new("Limpiar lista"))
                            .clicked()
                        {
                            if matches!(self.now_playing, Some(NowPlaying::Local(_))) {
                                if let Some(player) = &mut self.player {
                                    player.stop();
                                }
                                self.now_playing = None;
                                self.now_playing_label = "Ninguna canción seleccionada".to_string();
                            }
                            self.local_tracks.clear();
                            self.status_message = Some("Biblioteca local vaciada.".to_string());
                        }

                        ui.add_space(12.0);
                        ui.label(egui::RichText::new("Filtrar por formato").strong());
                        ui.add_space(4.0);
                        let formats = ["Todos", "MP3", "FLAC", "WAV", "OGG", "M4A", "AAC"];
                        for fmt in formats {
                            let selected = match (&self.format_filter, fmt) {
                                (None, "Todos") => true,
                                (Some(f), other) => f == other,
                                _ => false,
                            };
                            if ui.selectable_label(selected, fmt).clicked() {
                                self.format_filter = if fmt == "Todos" {
                                    None
                                } else {
                                    Some(fmt.to_string())
                                };
                            }
                        }
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Espacio: Play/Pausa  |  ← / →: Cambiar")
                            .size(11.0)
                            .color(egui::Color32::GRAY),
                    );
                });
            });

        // Barra inferior: reproductor
        egui::TopBottomPanel::bottom("player_bar")
            .exact_height(106.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&self.now_playing_label)
                            .strong()
                            .size(14.0)
                            .color(egui::Color32::WHITE),
                    );
                    if self.is_buffering {
                        ui.add_space(8.0);
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("Cargando audio...")
                                .size(12.0)
                                .color(egui::Color32::from_rgb(129, 230, 217)),
                        );
                    }
                });

                let (pos, dur) = self
                    .player
                    .as_ref()
                    .map(|p| (p.position(), p.duration()))
                    .unwrap_or((Duration::ZERO, None));

                ui.horizontal(|ui| {
                    ui.label(format_duration(pos));

                    if let Some(total) = dur {
                        let total_secs = total.as_secs_f32().max(0.1);
                        let mut current_secs = pos.as_secs_f32().min(total_secs);
                        let slider = egui::Slider::new(&mut current_secs, 0.0..=total_secs)
                            .show_value(false);

                        let response = ui.add_sized([ui.available_width() - 60.0, 18.0], slider);
                        if response.drag_stopped() || (response.changed() && !response.dragged()) {
                            if let Some(player) = &self.player {
                                if let Err(err) =
                                    player.seek(Duration::from_secs_f32(current_secs))
                                {
                                    self.status_message = Some(err);
                                }
                            }
                        }
                        ui.label(format_duration(total));
                    } else {
                        let bar =
                            egui::ProgressBar::new(0.0).desired_width(ui.available_width() - 60.0);
                        ui.add(bar);
                        ui.label("--:--");
                    }
                });

                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    if ui.button("⏮ Anterior").clicked() {
                        self.play_previous();
                    }

                    let is_playing = self
                        .player
                        .as_ref()
                        .map(|p| p.is_playing())
                        .unwrap_or(false);
                    let play_label = if is_playing {
                        "⏸ Pausar"
                    } else {
                        "▶ Reproducir"
                    };

                    if ui.button(play_label).clicked() {
                        let active = self
                            .player
                            .as_ref()
                            .map(|p| p.has_active_track())
                            .unwrap_or(false);
                        if active {
                            if let Some(player) = &self.player {
                                player.toggle_pause();
                            }
                        } else {
                            self.play_next(false);
                        }
                    }

                    if ui.button("⏭ Siguiente").clicked() {
                        self.play_next(false);
                    }

                    if ui.button("⏹ Detener").clicked() {
                        if let Some(player) = &mut self.player {
                            player.stop();
                        }
                    }

                    ui.separator();

                    let shuffle_text = if self.shuffle {
                        "🔀 Aleatorio: Sí"
                    } else {
                        "🔀 Aleatorio: No"
                    };
                    if ui.selectable_label(self.shuffle, shuffle_text).clicked() {
                        self.shuffle = !self.shuffle;
                    }

                    if ui
                        .selectable_label(self.repeat != RepeatMode::Off, self.repeat.label())
                        .clicked()
                    {
                        self.repeat = self.repeat.next();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(player) = &mut self.player {
                            let mut vol = player.volume();
                            let pct = (vol * 100.0).round() as u32;
                            ui.label(format!("{pct}%"));
                            if ui
                                .add(egui::Slider::new(&mut vol, 0.0..=1.0).show_value(false))
                                .changed()
                            {
                                player.set_volume(vol);
                            }
                            let mute_icon = if player.is_muted() || vol == 0.0 {
                                "🔇"
                            } else {
                                "🔊"
                            };
                            if ui.button(mute_icon).clicked() {
                                player.toggle_mute();
                            }
                        }
                    });
                });
            });

        // Panel central
        egui::CentralPanel::default().show(ctx, |ui| match self.active_tab {
            AppTab::Online => self.render_online_panel(ui),
            AppTab::Local => self.render_local_panel(ui),
        });
    }
}

impl MusicApp {
    fn render_online_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Buscar música:");
            let response = ui.add_sized(
                [ui.available_width() - 105.0, 28.0],
                egui::TextEdit::singleline(&mut self.online_query)
                    .hint_text("Escribe el nombre de una canción, artista o género..."),
            );

            let enter_pressed =
                response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            if ui
                .add_enabled(
                    !self.is_searching && !self.online_query.trim().is_empty(),
                    egui::Button::new("Buscar"),
                )
                .clicked()
                || enter_pressed
            {
                self.trigger_online_search();
            }

            if self.is_searching {
                ui.spinner();
            }
        });

        if let Some(msg) = &self.status_message {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(msg)
                    .size(12.0)
                    .color(egui::Color32::from_rgb(250, 204, 21)),
            );
        }

        ui.add_space(8.0);
        ui.separator();

        if self.online_tracks.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(
                        "Escribe cualquier canción o artista arriba y presiona Enter para buscar en internet.",
                    )
                    .size(15.0)
                    .color(egui::Color32::GRAY),
                );
            });
            return;
        }

        let mut track_to_play: Option<usize> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, track) in self.online_tracks.iter().enumerate() {
                    let is_current = matches!(self.now_playing, Some(NowPlaying::Online(i)) if i == idx);
                    let row_bg = if is_current {
                        egui::Color32::from_rgb(30, 58, 70)
                    } else if idx % 2 == 0 {
                        egui::Color32::from_rgb(24, 26, 32)
                    } else {
                        egui::Color32::from_rgb(20, 22, 27)
                    };

                    egui::Frame::none()
                        .fill(row_bg)
                        .rounding(egui::Rounding::same(5.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let prefix = if is_current { "▶" } else { " " };
                                ui.label(
                                    egui::RichText::new(format!("{prefix} {:02}", idx + 1))
                                        .monospace()
                                        .color(egui::Color32::GRAY),
                                );

                                let title_color = if is_current {
                                    egui::Color32::from_rgb(129, 230, 217)
                                } else {
                                    egui::Color32::WHITE
                                };

                                let response = ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&track.title)
                                            .strong()
                                            .color(title_color),
                                    )
                                    .sense(egui::Sense::click()),
                                );

                                if response.clicked() {
                                    track_to_play = Some(idx);
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let dur_text = track
                                            .duration_secs
                                            .map(|s| format_duration(Duration::from_secs(s)))
                                            .unwrap_or_else(|| "--:--".to_string());
                                        ui.label(
                                            egui::RichText::new(dur_text)
                                                .monospace()
                                                .size(11.0)
                                                .color(egui::Color32::from_rgb(148, 163, 184)),
                                        );
                                        ui.add_space(14.0);
                                        ui.label(
                                            egui::RichText::new(&track.artist)
                                                .size(12.0)
                                                .color(egui::Color32::GRAY),
                                        );
                                    },
                                );
                            });
                        });
                    ui.add_space(3.0);
                }
            });

        if let Some(idx) = track_to_play {
            self.play_online_index(idx);
        }
    }

    fn render_local_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Filtrar:");
            ui.add_sized(
                [ui.available_width() - 80.0, 26.0],
                egui::TextEdit::singleline(&mut self.local_search_query)
                    .hint_text("Nombre de canción, carpeta o formato..."),
            );
            if !self.local_search_query.is_empty() && ui.button("Limpiar").clicked() {
                self.local_search_query.clear();
            }
        });

        if let Some(msg) = &self.status_message {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(msg)
                    .size(12.0)
                    .color(egui::Color32::from_rgb(250, 204, 21)),
            );
        }

        ui.add_space(8.0);
        ui.separator();

        if self.local_tracks.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(
                        "Tu biblioteca local está vacía.\nUsa \"Abrir carpeta...\" o \"Agregar canciones...\" en el panel izquierdo.",
                    )
                    .size(15.0)
                    .color(egui::Color32::GRAY),
                );
            });
            return;
        }

        let mut track_to_play: Option<usize> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, track) in self.local_tracks.iter().enumerate() {
                    if !track.matches_query(&self.local_search_query) {
                        continue;
                    }
                    if let Some(fmt) = &self.format_filter {
                        if &track.format != fmt {
                            continue;
                        }
                    }

                    let is_current = matches!(self.now_playing, Some(NowPlaying::Local(i)) if i == idx);
                    let row_bg = if is_current {
                        egui::Color32::from_rgb(30, 58, 70)
                    } else if idx % 2 == 0 {
                        egui::Color32::from_rgb(24, 26, 32)
                    } else {
                        egui::Color32::from_rgb(20, 22, 27)
                    };

                    egui::Frame::none()
                        .fill(row_bg)
                        .rounding(egui::Rounding::same(5.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let prefix = if is_current { "▶" } else { " " };
                                ui.label(
                                    egui::RichText::new(format!("{prefix} {:02}", idx + 1))
                                        .monospace()
                                        .color(egui::Color32::GRAY),
                                );

                                let title_color = if is_current {
                                    egui::Color32::from_rgb(129, 230, 217)
                                } else {
                                    egui::Color32::WHITE
                                };

                                let response = ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&track.title)
                                            .strong()
                                            .color(title_color),
                                    )
                                    .sense(egui::Sense::click()),
                                );

                                if response.clicked() {
                                    track_to_play = Some(idx);
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(&track.format)
                                                .size(11.0)
                                                .color(egui::Color32::from_rgb(148, 163, 184)),
                                        );
                                        ui.add_space(12.0);
                                        ui.label(
                                            egui::RichText::new(&track.folder)
                                                .size(12.0)
                                                .color(egui::Color32::GRAY),
                                        );
                                    },
                                );
                            });
                        });
                    ui.add_space(3.0);
                }
            });

        if let Some(idx) = track_to_play {
            self.play_local_index(idx);
        }
    }
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = egui::Color32::from_rgb(17, 19, 24);
    visuals.panel_fill = egui::Color32::from_rgb(17, 19, 24);
    visuals.selection.bg_fill = egui::Color32::from_rgb(45, 110, 120);
    ctx.set_visuals(visuals);
}
