//! The desktop window: a rail, three cards and a collapsible log.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};

use crate::ffmpeg::{
    self, format_duration, format_size, Converter, MediaInfo, Mode, ProgressUpdate, FORMATS,
};
use crate::i18n::{self, Key, Lang, Translator, LANGUAGES};

const BG: Color32 = Color32::from_rgb(0xf4, 0xf4, 0xf5);
const SURFACE: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
const BORDER: Color32 = Color32::from_rgb(0xe4, 0xe4, 0xe7);
const TEXT: Color32 = Color32::from_rgb(0x09, 0x09, 0x0b);
const MUTED: Color32 = Color32::from_rgb(0x71, 0x71, 0x7a);
const HOVER: Color32 = Color32::from_rgb(0xf4, 0xf4, 0xf5);
const PRIMARY: Color32 = Color32::from_rgb(0x18, 0x18, 0x1b);
const PRIMARY_FG: Color32 = Color32::from_rgb(0xfa, 0xfa, 0xfa);
const DISABLED: Color32 = Color32::from_rgb(0xa1, 0xa1, 0xaa);
const OK: Color32 = Color32::from_rgb(0x15, 0x80, 0x3d);
const ERROR: Color32 = Color32::from_rgb(0xb9, 0x1c, 0x1c);

enum Event {
    Probe(u64, MediaInfo),
    Progress(ProgressUpdate),
    Log(String),
    Done(ffmpeg::ConversionResult),
}

pub struct App {
    lang: Lang,
    tr: Translator,
    tx: Sender<Event>,
    rx: Receiver<Event>,

    tools: Option<(PathBuf, PathBuf)>,
    tools_error: Option<String>,

    input: Option<PathBuf>,
    output: Option<PathBuf>,
    media: Option<MediaInfo>,
    probe_seq: u64,
    probing: bool,
    meta_text: String,
    meta_error: bool,

    format_index: usize,
    mode_fast: bool,
    progress: f32,
    status_phase: Option<String>,
    stats: String,
    log_lines: Vec<String>,
    log_visible: bool,

    converting: bool,
    cancel: Option<Arc<AtomicBool>>,
    last_result: Option<ffmpeg::ConversionResult>,
    pending_overwrite: Option<PathBuf>,
    close_prompt: bool,
    closing: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let lang = i18n::load_saved_language();
        let tr = Translator::new(lang);
        let (tx, rx) = mpsc::channel();
        let mut app = App {
            lang,
            tr,
            tx,
            rx,
            tools: None,
            tools_error: None,
            input: None,
            output: None,
            media: None,
            probe_seq: 0,
            probing: false,
            meta_text: String::new(),
            meta_error: false,
            format_index: 0,
            mode_fast: true,
            progress: 0.0,
            status_phase: None,
            stats: String::new(),
            log_lines: Vec::new(),
            log_visible: false,
            converting: false,
            cancel: None,
            last_result: None,
            pending_overwrite: None,
            close_prompt: false,
            closing: false,
        };
        app.check_tools();
        app.meta_text = app.tr.text(Key::MetaHint).to_string();
        cc.egui_ctx.set_visuals(egui::Visuals::light());
        cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Title("TS Converter".into()));
        cc.egui_ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.button_padding = egui::vec2(12.0, 5.0);
            style.spacing.interact_size.y = 26.0;
            style.visuals.window_fill = SURFACE;
            style.visuals.panel_fill = BG;
            style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        });
        app
    }

    fn check_tools(&mut self) {
        let tr = Translator::new(self.lang);
        match ffmpeg::find_ffmpeg_binaries(&ffmpeg::exe_dir(), &tr) {
            Ok((ffmpeg, ffprobe)) => {
                self.tools = Some((ffmpeg, ffprobe));
                self.tools_error = None;
            }
            Err(message) => {
                self.tools = None;
                self.tools_error = Some(message);
            }
        }
    }

    fn fmt(&self) -> &'static ffmpeg::OutputFormat {
        &FORMATS[self.format_index]
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        let mut close_now = false;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Probe(seq, info) => {
                    if seq == self.probe_seq {
                        self.probing = false;
                        self.update_meta(&info);
                        self.media = Some(info);
                    }
                }
                Event::Progress(update) => {
                    if !self.converting {
                        continue;
                    }
                    self.status_phase = Some(update.phase.clone());
                    let mut parts = Vec::new();
                    if let Some(percent) = update.percent {
                        self.progress = (percent / 100.0) as f32;
                        parts.push(self.tr.percent(percent));
                    } else if let Some(done) = update.out_time_sec {
                        parts.push(self.tr.processed(&format_duration(Some(done))));
                    }
                    if let Some(speed) = update.speed {
                        parts.push(self.tr.speed(speed));
                    }
                    if let Some(eta) = update.eta_sec {
                        parts.push(self.tr.remaining(&format_duration(Some(eta))));
                    }
                    self.stats = parts.join("  •  ");
                }
                Event::Log(line) => self.push_log(&line),
                Event::Done(result) => {
                    self.finish_conversion(result);
                    if self.closing {
                        close_now = true;
                    }
                }
            }
        }
        if close_now {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn finish_conversion(&mut self, result: ffmpeg::ConversionResult) {
        self.converting = false;
        self.cancel = None;
        self.status_phase = None;
        self.progress = if result.success { 1.0 } else { 0.0 };
        if result.success {
            self.push_log(&self.tr.saved(result.output_path.as_deref().unwrap_or(Path::new(""))));
        } else if result.cancelled {
            self.push_log(self.tr.text(Key::Cancelled));
        } else {
            let detail = result
                .error_message
                .clone()
                .unwrap_or_else(|| self.tr.text(Key::Error).to_string());
            self.push_log(&detail);
            self.log_visible = true;
        }
        self.last_result = Some(result);
        self.stats.clear();
    }

    fn status(&self) -> (String, Color32) {
        if self.converting {
            let text = self
                .status_phase
                .clone()
                .unwrap_or_else(|| self.tr.text(Key::Starting).to_string());
            return (text, TEXT);
        }
        match &self.last_result {
            Some(result) if result.success => {
                let mut text = self.tr.done(result.elapsed_sec);
                if result.used_fallback {
                    text.push_str(self.tr.text(Key::Retried));
                }
                (text, OK)
            }
            Some(result) if result.cancelled => (self.tr.text(Key::Cancelled).to_string(), MUTED),
            Some(_) => (self.tr.text(Key::Error).to_string(), ERROR),
            None if self.tools.is_none() => (self.tr.text(Key::ToolsError).to_string(), ERROR),
            None => (self.tr.text(Key::Ready).to_string(), TEXT),
        }
    }

    fn stats_text(&self) -> String {
        if let Some(result) = &self.last_result {
            if result.success {
                if let Some(path) = &result.output_path {
                    let size = std::fs::metadata(path).ok().map(|m| m.len());
                    return self.tr.size(&format_size(size));
                }
            }
        }
        self.stats.clone()
    }

    fn push_log(&mut self, line: &str) {
        for part in line.lines() {
            self.log_lines.push(part.to_string());
        }
        if self.log_lines.len() > 1000 {
            let extra = self.log_lines.len() - 1000;
            self.log_lines.drain(..extra);
        }
    }

    fn update_meta(&mut self, info: &MediaInfo) {
        if !(info.has_video || info.has_audio) {
            self.meta_text = self.tr.text(Key::ProbeError).to_string();
            self.meta_error = true;
            return;
        }
        self.meta_error = false;
        let mut parts = Vec::new();
        if let Some(duration) = info.duration {
            parts.push(self.tr.duration(&format_duration(Some(duration))));
        }
        if info.has_video {
            let mut video = info.video_codec.clone().unwrap_or_else(|| "?".into()).to_uppercase();
            if let (Some(width), Some(height)) = (info.width, info.height) {
                video.push_str(&format!(" ({width}×{height})"));
            }
            parts.push(self.tr.video(&video));
        }
        if info.has_audio {
            let audio = info.audio_codec.clone().unwrap_or_else(|| "?".into()).to_uppercase();
            parts.push(self.tr.audio(&audio));
        } else {
            parts.push(self.tr.text(Key::NoAudio).to_string());
        }
        parts.push(self.tr.size(&format_size(Some(info.file_size))));
        self.meta_text = parts.join("  •  ");
    }

    fn set_language(&mut self, ctx: &egui::Context, lang: Lang) {
        if lang == self.lang {
            return;
        }
        self.lang = lang;
        self.tr = Translator::new(lang);
        if let Err(err) = i18n::save_language(&crate::settings::preference_path(), lang) {
            self.push_log(&self.tr.io_error(&err.to_string()));
        }
        self.check_tools();
        let media = self.media.clone();
        match media {
            Some(info) => self.update_meta(&info),
            None => {
                self.meta_text = self.tr.text(Key::MetaHint).to_string();
                self.meta_error = false;
            }
        }
        ctx.request_repaint();
    }

    fn browse_input(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(self.tr.text(Key::InputDialog))
            .add_filter(self.tr.text(Key::InputType), &["ts", "m2ts", "mts"])
            .add_filter(self.tr.text(Key::AllFiles), &["*"])
            .pick_file()
        else {
            return;
        };
        self.input = Some(path.clone());
        self.output = Some(path.with_extension(self.fmt().suffix().trim_start_matches('.')));
        self.media = None;
        self.last_result = None;
        self.progress = 0.0;
        self.stats.clear();
        self.start_probe(ctx, &path);
    }

    fn browse_output(&mut self) {
        let fmt = self.fmt();
        let stem = self
            .input
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.tr.text(Key::DefaultFilename).to_string());
        let mut dialog = rfd::FileDialog::new()
            .set_title(self.tr.output_dialog(fmt.name))
            .set_file_name(format!("{stem}{}", fmt.suffix()))
            .add_filter(self.tr.output_type(fmt.name), &[fmt.suffix().trim_start_matches('.')]);
        if let Some(parent) = self.output.as_ref().and_then(|p| p.parent()) {
            dialog = dialog.set_directory(parent);
        }
        if let Some(path) = dialog.save_file() {
            self.output = Some(path);
        }
    }

    fn start_probe(&mut self, ctx: &egui::Context, path: &Path) {
        self.probe_seq += 1;
        let seq = self.probe_seq;
        self.probing = true;
        self.meta_text = self.tr.text(Key::Reading).to_string();
        self.meta_error = false;
        let Some((_, ffprobe)) = self.tools.clone() else {
            self.probing = false;
            self.meta_text = self.tr.text(Key::ProbeError).to_string();
            self.meta_error = true;
            return;
        };
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let path = path.to_path_buf();
        thread::spawn(move || {
            let info = ffmpeg::probe_media(&path, &ffprobe);
            let _ = tx.send(Event::Probe(seq, info));
            ctx.request_repaint();
        });
    }

    fn on_format_change(&mut self) {
        if let Some(output) = &self.output {
            self.output = Some(output.with_extension(self.fmt().suffix().trim_start_matches('.')));
        }
    }

    fn start_conversion(&mut self, ctx: &egui::Context) {
        if self.converting {
            return;
        }
        let Some(input) = self.input.clone() else {
            self.fail(self.tr.text(Key::InvalidTarget).to_string());
            return;
        };
        if !input.is_file() {
            let message = self.tr.missing_input(&input);
            self.fail(message);
            return;
        }
        let suffix = self.fmt().suffix();
        let output = self
            .output
            .clone()
            .map(|p| {
                if p.extension().is_none() {
                    p.with_extension(suffix.trim_start_matches('.'))
                } else {
                    p
                }
            })
            .unwrap_or_else(|| input.with_extension(suffix.trim_start_matches('.')));
        self.output = Some(output.clone());

        if output.exists() && !same_path(&input, &output) {
            self.pending_overwrite = Some(output);
            return;
        }
        self.launch_conversion(ctx, input, output);
    }

    fn launch_conversion(&mut self, ctx: &egui::Context, input: PathBuf, output: PathBuf) {
        self.pending_overwrite = None;
        self.converting = true;
        self.last_result = None;
        self.status_phase = Some(self.tr.text(Key::Starting).to_string());
        self.progress = 0.0;
        self.stats.clear();

        let converter = Converter::new(self.lang);
        self.cancel = Some(converter.cancel_flag());
        let mode = if self.mode_fast { Mode::Fast } else { Mode::Compatible };
        let media = self.media.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let mut progress = |update: ProgressUpdate| {
                let _ = tx.send(Event::Progress(update));
                ctx.request_repaint();
            };
            let mut log = |line: &str| {
                let _ = tx.send(Event::Log(line.to_string()));
                ctx.request_repaint();
            };
            let result = converter.convert(&input, &output, mode, media, &mut progress, &mut log);
            let _ = tx.send(Event::Done(result));
            ctx.request_repaint();
        });
    }

    fn fail(&mut self, message: String) {
        self.push_log(&message);
        self.log_visible = true;
        self.last_result = Some(ffmpeg::ConversionResult {
            success: false,
            cancelled: false,
            output_path: None,
            elapsed_sec: 0.0,
            used_fallback: false,
            mode_description: String::new(),
            error_message: Some(message),
            stderr_log: String::new(),
        });
    }

    fn cancel_conversion(&mut self) {
        if let Some(flag) = &self.cancel {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.status_phase = Some(self.tr.text(Key::Cancelling).to_string());
    }

    fn open_output(&mut self, folder: bool) {
        let Some(path) = self.last_result.as_ref().and_then(|r| r.output_path.clone()) else {
            return;
        };
        let result = if folder {
            std::process::Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn()
        } else {
            std::process::Command::new("cmd")
                .args(["/C", "start", "", &path.to_string_lossy()])
                .spawn()
        };
        if let Err(err) = result {
            self.push_log(&format!("{}\n{err}", self.tr.text(Key::OpenError)));
            self.log_visible = true;
        }
    }

    fn draw_rail(&mut self, ui: &mut egui::Ui) {
        let mut show_log: Option<bool> = None;
        let mut new_lang = None;

        egui::Panel::left("rail")
            .exact_size(180.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(SURFACE)
                    .inner_margin(Margin {
                        left: 16,
                        right: 16,
                        top: 16,
                        bottom: 14,
                    }),
            )
            .show(ui, |ui| {
                ui.label(RichText::new("TS Converter").size(15.0).strong().color(TEXT));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(self.tr.text(Key::RailHint))
                        .size(10.5)
                        .color(MUTED),
                );
                ui.add_space(18.0);

                for (key, active, toggle) in [
                    (Key::NavConvert, !self.log_visible, false),
                    (Key::NavLog, self.log_visible, true),
                ] {
                    let response = ui.add(
                        egui::Button::new(
                            RichText::new(self.tr.text(key))
                                .size(12.0)
                                .strong()
                                .color(TEXT),
                        )
                        .fill(if active { HOVER } else { SURFACE })
                        .stroke(Stroke::NONE)
                        .min_size(egui::vec2(ui.available_width(), 30.0)),
                    );
                    if response.clicked() {
                        show_log = Some(toggle);
                    }
                    ui.add_space(2.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    egui::ComboBox::from_id_salt("language")
                        .width(ui.available_width() - 8.0)
                        .selected_text(self.current_language_name())
                        .show_ui(ui, |ui| {
                            for (lang, name) in LANGUAGES {
                                if ui
                                    .selectable_label(self.lang == lang, name)
                                    .clicked()
                                    && lang != self.lang
                                {
                                    new_lang = Some(lang);
                                }
                            }
                        });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(self.tr.text(Key::Language))
                            .size(10.5)
                            .color(MUTED),
                    );
                    ui.add_space(12.0);
                    let (badge, color) = match (&self.tools, self.tools_error.as_ref()) {
                        (Some(_), _) => (self.tr.text(Key::ToolsReady), MUTED),
                        (None, Some(_)) => (self.tr.text(Key::ToolsMissing), ERROR),
                        (None, None) => (self.tr.text(Key::ToolsError), ERROR),
                    };
                    ui.label(RichText::new(badge).size(10.5).color(color));
                });
            });

        if let Some(show) = show_log {
            self.log_visible = show;
        }
        if let Some(lang) = new_lang {
            self.set_language(ui.ctx(), lang);
        }
    }

    fn current_language_name(&self) -> &'static str {
        LANGUAGES
            .iter()
            .find(|(lang, _)| *lang == self.lang)
            .map(|(_, name)| *name)
            .unwrap_or("English")
    }

    fn draw_body(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin {
                left: 18,
                right: 18,
                top: 16,
                bottom: 16,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let ctx = ui.ctx().clone();
                    self.source_card(ui, &ctx);
                    ui.add_space(10.0);
                    self.output_card(ui);
                    ui.add_space(10.0);
                    self.mode_card(ui);
                    ui.add_space(12.0);
                    self.progress_row(ui);
                    self.status_row(ui);
                    ui.add_space(6.0);
                    self.action_row(ui);
                    if self.log_visible {
                        ui.add_space(10.0);
                        self.log_card(ui);
                    }
                });
            });
    }

    fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::NONE
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, add)
            .inner
    }

    fn section(&self, ui: &mut egui::Ui, key: Key) {
        ui.label(RichText::new(self.tr.text(key)).size(11.0).strong().color(MUTED));
        ui.add_space(2.0);
    }

    fn source_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        Self::card(ui, |ui| {
            self.section(ui, Key::Source);
            let mut browse = false;
            ui.horizontal(|ui| {
                let width = ui.available_width() - 96.0;
                let text = self
                    .input
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| self.tr.text(Key::InputHint).to_string());
                self.field(ui, width, &text, self.input.is_none());
                if secondary_button(ui, self.tr.text(Key::Browse), !self.converting) {
                    browse = true;
                }
            });
            ui.add_space(2.0);
            let color = if self.meta_error { ERROR } else { MUTED };
            ui.label(RichText::new(&self.meta_text).size(10.5).color(color));
            if browse {
                self.browse_input(ctx);
            }
        });
    }

    fn output_card(&mut self, ui: &mut egui::Ui) {
        Self::card(ui, |ui| {
            self.section(ui, Key::Output);
            let mut save = false;
            let mut changed = false;
            let mut selected = self.format_index;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("format")
                    .width(76.0)
                    .selected_text(self.fmt().name)
                    .show_ui(ui, |ui| {
                        for (index, fmt) in FORMATS.iter().enumerate() {
                            ui.selectable_value(&mut selected, index, fmt.name);
                        }
                    });
                let width = ui.available_width() - 96.0;
                let text = self
                    .output
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| self.tr.text(Key::OutputHint).to_string());
                self.field(ui, width, &text, self.output.is_none());
                if secondary_button(ui, self.tr.text(Key::Save), !self.converting) {
                    save = true;
                }
            });
            if selected != self.format_index {
                self.format_index = selected;
                changed = true;
            }
            if changed {
                self.on_format_change();
            }
            if save {
                self.browse_output();
            }
        });
    }

    fn mode_card(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        Self::card(ui, |ui| {
            ui.set_width(width - 28.0);
            self.section(ui, Key::Mode);
            let fast_label = RichText::new(self.tr.text(Key::FastLabel)).size(12.0);
            let compat_label = RichText::new(self.tr.text(Key::CompatLabel)).size(12.0);
            ui.add_enabled_ui(!self.converting, |ui| {
                ui.radio_value(&mut self.mode_fast, true, fast_label);
                ui.radio_value(&mut self.mode_fast, false, compat_label);
            });
            ui.add_space(2.0);
            ui.label(
                RichText::new(self.tr.text(Key::ModeHint))
                    .size(10.5)
                    .color(MUTED),
            );
        });
    }

    fn field(&self, ui: &mut egui::Ui, width: f32, text: &str, muted: bool) {
        egui::Frame::NONE
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_width(width.max(80.0));
                let color = if muted { MUTED } else { TEXT };
                ui.add(
                    egui::Label::new(RichText::new(text).size(12.0).color(color))
                        .truncate()
                        .selectable(true),
                );
            });
    }

    fn progress_row(&self, ui: &mut egui::Ui) {
        let fraction = if self.converting {
            self.progress
        } else if self.last_result.as_ref().is_some_and(|r| r.success) {
            1.0
        } else {
            0.0
        };
        ui.add(
            egui::ProgressBar::new(fraction)
                .desired_height(6.0)
                .fill(PRIMARY)
                .corner_radius(CornerRadius::same(3)),
        );
        ui.add_space(6.0);
    }

    fn status_row(&self, ui: &mut egui::Ui) {
        let (status, color) = self.status();
        ui.horizontal(|ui| {
            ui.label(RichText::new(status).size(12.0).color(color));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let stats = self.stats_text();
                ui.label(RichText::new(stats).size(10.5).color(MUTED));
            });
        });
    }

    fn action_row(&mut self, ui: &mut egui::Ui) {
        let has_output = self
            .last_result
            .as_ref()
            .is_some_and(|r| r.success && r.output_path.is_some());
        let mut start = false;
        let mut cancel = false;
        let mut folder = false;
        let mut open = false;

        ui.horizontal(|ui| {
            if secondary_button(ui, self.tr.text(Key::Folder), has_output) {
                folder = true;
            }
            if secondary_button(ui, self.tr.text(Key::Open), has_output) {
                open = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(
                    ui,
                    &self.tr.convert(self.fmt().name),
                    !self.converting && self.tools.is_some(),
                ) {
                    start = true;
                }
                if secondary_button(ui, self.tr.text(Key::Cancel), self.converting) {
                    cancel = true;
                }
            });
        });

        if start {
            let ctx = ui.ctx().clone();
            self.start_conversion(&ctx);
        }
        if cancel {
            self.cancel_conversion();
        }
        if folder {
            self.open_output(true);
        }
        if open {
            self.open_output(false);
        }
    }

    fn log_card(&self, ui: &mut egui::Ui) {
        Self::card(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(self.log_lines.join("\n"))
                            .monospace()
                            .size(10.0)
                            .color(TEXT),
                    );
                });
        });
    }

    fn draw_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(target) = self.pending_overwrite.clone() {
            let mut choice = None;
            egui::Window::new(self.tr.text(Key::OverwriteTitle))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(self.tr.overwrite(&target));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if secondary_button(ui, self.tr.text(Key::Cancel), true) {
                            choice = Some(false);
                        }
                        if primary_button(ui, self.tr.text(Key::Replace), true) {
                            choice = Some(true);
                        }
                    });
                });
            match choice {
                Some(true) => {
                    if let (Some(input), target) = (self.input.clone(), target) {
                        self.launch_conversion(ctx, input, target);
                    }
                }
                Some(false) => self.pending_overwrite = None,
                None => {}
            }
        }

        if self.close_prompt {
            let mut choice = None;
            egui::Window::new(self.tr.text(Key::CloseTitle))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(self.tr.text(Key::ClosePrompt));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if secondary_button(ui, self.tr.text(Key::Cancel), true) {
                            choice = Some(false);
                        }
                        if primary_button(ui, self.tr.text(Key::Quit), true) {
                            choice = Some(true);
                        }
                    });
                });
            match choice {
                Some(true) => {
                    self.close_prompt = false;
                    self.closing = true;
                    self.cancel_conversion();
                }
                Some(false) => self.close_prompt = false,
                None => {}
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_events(&ctx);

        if ctx.input(|i| i.viewport().close_requested()) && self.converting && !self.closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_prompt = true;
        }

        self.draw_rail(ui);
        self.draw_body(ui);
        self.draw_dialogs(&ctx);
    }
}

fn secondary_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    let color = if enabled { TEXT } else { DISABLED };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).size(12.0).color(color))
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(4))
            .min_size(egui::vec2(0.0, 28.0)),
    )
    .clicked()
}

fn primary_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    let color = if enabled { PRIMARY_FG } else { DISABLED };
    let fill = if enabled { PRIMARY } else { BORDER };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).size(12.0).color(color))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(4))
            .min_size(egui::vec2(120.0, 28.0)),
    )
    .clicked()
}

fn same_path(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    canon(a) == canon(b)
}
