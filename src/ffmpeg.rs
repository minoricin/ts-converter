//! Local MPEG transport stream conversion with FFmpeg and FFprobe.

use std::collections::VecDeque;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration as StdDuration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::i18n::{Key, Lang, Translator};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Fast,
    Compatible,
}

impl Mode {
    pub fn key(self) -> Key {
        match self {
            Mode::Fast => Key::Fast,
            Mode::Compatible => Key::Compatible,
        }
    }
}

pub struct OutputFormat {
    pub name: &'static str,
    pub muxer: &'static str,
    pub video: &'static str,
    pub audio: &'static str,
    copy_video: &'static [&'static str],
    copy_audio: &'static [&'static str],
}

impl OutputFormat {
    pub fn suffix(&self) -> String {
        format!(".{}", self.name.to_lowercase())
    }
}

const MP4_VIDEO: &[&str] = &["h264", "hevc", "mpeg4", "av1", "vp9"];
const MP4_AUDIO: &[&str] = &["aac", "mp3", "ac3", "eac3", "opus"];

pub static FORMATS: &[OutputFormat] = &[
    OutputFormat {
        name: "MP4",
        muxer: "mp4",
        video: "H.264",
        audio: "AAC",
        copy_video: MP4_VIDEO,
        copy_audio: MP4_AUDIO,
    },
    OutputFormat {
        name: "MKV",
        muxer: "matroska",
        video: "H.264",
        audio: "AAC",
        copy_video: &[
            "h264", "hevc", "mpeg4", "av1", "vp9", "mpeg1video", "mpeg2video", "vp8", "theora",
            "vc1",
        ],
        copy_audio: &[
            "aac", "mp3", "ac3", "eac3", "opus", "mp2", "dts", "flac", "vorbis", "truehd",
            "pcm_s16le",
        ],
    },
    OutputFormat {
        name: "AVI",
        muxer: "avi",
        video: "MPEG-4 Part 2",
        audio: "MP3",
        copy_video: &["mpeg4", "mjpeg"],
        copy_audio: &["mp3", "mp2", "pcm_s16le"],
    },
    OutputFormat {
        name: "MOV",
        muxer: "mov",
        video: "H.264",
        audio: "AAC",
        copy_video: &["h264", "hevc", "prores", "mpeg4", "mjpeg"],
        copy_audio: &["aac", "mp3", "ac3", "pcm_s16le", "pcm_s24le"],
    },
    OutputFormat {
        name: "WebM",
        muxer: "webm",
        video: "VP9",
        audio: "Vorbis",
        copy_video: &["vp8", "vp9", "av1"],
        copy_audio: &["opus", "vorbis"],
    },
];

pub fn format_for_suffix(suffix: &str) -> Option<&'static OutputFormat> {
    let lower = suffix.to_lowercase();
    FORMATS.iter().find(|fmt| fmt.suffix() == lower)
}

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub path: PathBuf,
    pub file_size: u64,
    pub duration: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_streams: Vec<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub has_video: bool,
    pub has_audio: bool,
}

impl MediaInfo {
    fn empty(path: PathBuf) -> MediaInfo {
        let file_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        MediaInfo {
            path,
            file_size,
            duration: None,
            video_codec: None,
            audio_codec: None,
            audio_streams: Vec::new(),
            width: None,
            height: None,
            fps: None,
            has_video: false,
            has_audio: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProgressUpdate {
    pub percent: Option<f64>,
    pub out_time_sec: Option<f64>,
    pub speed: Option<f64>,
    pub eta_sec: Option<f64>,
    pub phase: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // mode_description and stderr_log are kept for the log panel and diagnostics
pub struct ConversionResult {
    pub success: bool,
    pub cancelled: bool,
    pub output_path: Option<PathBuf>,
    pub elapsed_sec: f64,
    pub used_fallback: bool,
    pub mode_description: String,
    pub error_message: Option<String>,
    pub stderr_log: String,
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

pub fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn which(name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn find_ffmpeg_binaries(exe_dir: &Path, tr: &Translator) -> Result<(PathBuf, PathBuf), String> {
    let ffmpeg_name = exe_name("ffmpeg");
    let ffprobe_name = exe_name("ffprobe");

    let mut ffmpeg = {
        let bundled = exe_dir.join(&ffmpeg_name);
        if bundled.is_file() {
            Some(bundled)
        } else {
            which(&ffmpeg_name)
        }
    };
    let mut ffprobe = {
        let bundled = exe_dir.join(&ffprobe_name);
        if bundled.is_file() {
            Some(bundled)
        } else {
            which(&ffprobe_name)
        }
    };

    let candidate_dirs = [
        exe_dir.to_path_buf(),
        PathBuf::from(r"C:\ffmpeg\bin"),
        PathBuf::from(r"C:\Program Files\ffmpeg\bin"),
        PathBuf::from(r"C:\Program Files (x86)\ffmpeg\bin"),
    ];
    if ffmpeg.is_none() {
        ffmpeg = candidate_dirs
            .iter()
            .map(|d| d.join(&ffmpeg_name))
            .find(|p| p.is_file());
    }
    if ffprobe.is_none() {
        ffprobe = candidate_dirs
            .iter()
            .map(|d| d.join(&ffprobe_name))
            .find(|p| p.is_file());
    }

    let mut missing = Vec::new();
    if ffmpeg.is_none() {
        missing.push("ffmpeg");
    }
    if ffprobe.is_none() {
        missing.push("ffprobe");
    }
    match (ffmpeg, ffprobe) {
        (Some(a), Some(b)) => Ok((a, b)),
        _ => Err(tr.missing(&missing.join(", "))),
    }
}

fn json_text(raw: Option<&Value>) -> Option<String> {
    match raw? {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_duration_value(raw: Option<&Value>) -> Option<f64> {
    let text = json_text(raw)?;
    if text.is_empty() || text.eq_ignore_ascii_case("N/A") {
        return None;
    }
    if let Ok(value) = text.parse::<f64>() {
        return if value > 0.0 { Some(value) } else { None };
    }
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() == 3 {
        let hours = parts[0].parse::<f64>().ok()?;
        let minutes = parts[1].parse::<f64>().ok()?;
        let seconds = parts[2].parse::<f64>().ok()?;
        let total = hours * 3600.0 + minutes * 60.0 + seconds;
        return if total > 0.0 { Some(total) } else { None };
    }
    None
}

fn parse_fps(raw: Option<&Value>) -> Option<f64> {
    let text = json_text(raw)?;
    if text.is_empty() || text == "0/0" || text == "N/A" {
        return None;
    }
    if let Some((num_s, den_s)) = text.split_once('/') {
        if let (Ok(num), Ok(den)) = (num_s.parse::<f64>(), den_s.parse::<f64>()) {
            if den > 0.0 && num > 0.0 {
                return Some(num / den);
            }
        }
        return None;
    }
    match text.parse::<f64>() {
        Ok(value) if value > 0.0 => Some(value),
        _ => None,
    }
}

fn hidden(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run_with_timeout(mut cmd: Command, timeout: StdDuration) -> Option<std::process::Output> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                }
                thread::sleep(StdDuration::from_millis(10));
            }
            Err(_) => break,
        }
    }
    child.wait_with_output().ok()
}

pub fn probe_media(input_path: &Path, ffprobe_path: &Path) -> MediaInfo {
    let mut info = MediaInfo::empty(input_path.to_path_buf());

    let mut cmd = hidden(ffprobe_path);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        "-protocol_whitelist",
        "file",
    ])
    .arg(absolute(input_path).as_os_str());

    let output = match run_with_timeout(cmd, StdDuration::from_secs(20)) {
        Some(output) if output.status.success() && !output.stdout.is_empty() => output,
        _ => return info,
    };
    let data: Value = match serde_json::from_slice(&output.stdout) {
        Ok(data) => data,
        Err(_) => return info,
    };

    let mut duration = parse_duration_value(data.get("format").and_then(|f| f.get("duration")));
    let mut stream_durations: Vec<f64> = Vec::new();
    let mut audio_streams: Vec<String> = Vec::new();

    if let Some(streams) = data.get("streams").and_then(|s| s.as_array()) {
        for stream in streams {
            let codec_type = stream
                .get("codec_type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let codec_name = stream
                .get("codec_name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_lowercase())
                .filter(|s| !s.is_empty());

            let mut stream_duration = parse_duration_value(stream.get("duration"));
            if stream_duration.is_none() {
                stream_duration =
                    parse_duration_value(stream.get("tags").and_then(|t| t.get("DURATION")));
            }
            if let Some(value) = stream_duration {
                stream_durations.push(value);
            }

            if codec_type == "video" && !info.has_video {
                info.has_video = true;
                info.video_codec = codec_name;
                info.width = stream
                    .get("width")
                    .and_then(|v| v.as_f64())
                    .filter(|v| *v > 0.0)
                    .map(|v| v as u32);
                info.height = stream
                    .get("height")
                    .and_then(|v| v.as_f64())
                    .filter(|v| *v > 0.0)
                    .map(|v| v as u32);
                info.fps = parse_fps(stream.get("avg_frame_rate"))
                    .or_else(|| parse_fps(stream.get("r_frame_rate")));
            } else if codec_type == "audio" {
                audio_streams.push(codec_name.unwrap_or_else(|| "unknown".to_string()));
            }
        }
    }

    if duration.is_none() {
        duration = stream_durations.into_iter().reduce(f64::max);
    }

    info.duration = duration;
    info.audio_codec = audio_streams.first().cloned();
    info.has_audio = !audio_streams.is_empty();
    info.audio_streams = audio_streams;
    info
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn video_options(fmt: &OutputFormat) -> Vec<String> {
    // Pad odd dimensions by at most one pixel for 4:2:0 encoders.
    let mut options = vec![
        "-vf".into(),
        "pad=ceil(iw/2)*2:ceil(ih/2)*2".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
    ];
    let extra: &[&str] = match fmt.muxer {
        "avi" => &["-c:v", "mpeg4", "-q:v", "3", "-vtag", "XVID"],
        "webm" => &[
            "-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "32", "-deadline", "good", "-cpu-used",
            "4", "-row-mt", "1",
        ],
        _ => &["-c:v", "libx264", "-preset", "fast", "-crf", "20"],
    };
    options.extend(extra.iter().map(|s| s.to_string()));
    options
}

fn audio_options(fmt: &OutputFormat, index: usize) -> Vec<String> {
    let stream = format!("a:{index}");
    match fmt.muxer {
        "avi" => vec![
            format!("-c:{stream}"),
            "libmp3lame".into(),
            format!("-b:{stream}"),
            "192k".into(),
            format!("-ac:{stream}"),
            "2".into(),
        ],
        "webm" => vec![
            format!("-c:{stream}"),
            "libvorbis".into(),
            format!("-q:{stream}"),
            "5".into(),
        ],
        _ => vec![
            format!("-c:{stream}"),
            "aac".into(),
            format!("-b:{stream}"),
            "192k".into(),
        ],
    }
}

pub fn build_ffmpeg_command(
    ffmpeg: &Path,
    input: &Path,
    temp_output: &Path,
    mode: Mode,
    media: &MediaInfo,
    tr: &Translator,
) -> (Vec<String>, String) {
    let suffix = temp_output
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let fmt = format_for_suffix(&suffix).expect("validated output suffix");

    let mut cmd: Vec<String> = vec![
        ffmpeg.to_string_lossy().into_owned(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-fflags".into(),
        "+genpts+discardcorrupt".into(),
        "-err_detect".into(),
        "ignore_err".into(),
        "-protocol_whitelist".into(),
        "file".into(),
        "-i".into(),
        absolute(input).to_string_lossy().into_owned(),
        "-map".into(),
        "0:v:0?".into(),
        "-map".into(),
        "0:a?".into(),
        "-sn".into(),
        "-dn".into(),
    ];

    let mut descriptions = Vec::new();
    if media.has_video {
        let codec_name = media.video_codec.as_deref().unwrap_or("");
        if mode == Mode::Fast && fmt.copy_video.contains(&codec_name) {
            cmd.extend(["-c:v".into(), "copy".into()]);
            if codec_name == "hevc" && matches!(fmt.muxer, "mp4" | "mov") {
                cmd.extend(["-tag:v".into(), "hvc1".into()]);
            }
            descriptions.push(tr.video(tr.text(Key::Copy)));
        } else {
            cmd.extend(video_options(fmt));
            descriptions.push(tr.video(fmt.video));
        }
    }

    for (index, audio_codec) in media.audio_streams.iter().enumerate() {
        if mode == Mode::Fast && fmt.copy_audio.contains(&audio_codec.as_str()) {
            cmd.extend([format!("-c:a:{index}"), "copy".into()]);
            if audio_codec == "aac" && matches!(fmt.muxer, "mp4" | "mov" | "matroska") {
                cmd.extend([format!("-bsf:a:{index}"), "aac_adtstoasc".into()]);
            }
            descriptions.push(tr.audio(tr.text(Key::Copy)));
        } else {
            cmd.extend(audio_options(fmt, index));
            descriptions.push(tr.audio(fmt.audio));
        }
    }

    if matches!(fmt.muxer, "mp4" | "mov") {
        cmd.extend(["-movflags".into(), "+faststart".into()]);
    }
    cmd.extend([
        "-avoid_negative_ts".into(),
        "make_zero".into(),
        "-max_muxing_queue_size".into(),
        "1024".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-f".into(),
        fmt.muxer.into(),
        temp_output.to_string_lossy().into_owned(),
    ]);

    let description = format!(
        "{} · {} ({})",
        tr.text(mode.key()),
        fmt.name,
        descriptions.join(", ")
    );
    (cmd, description)
}

fn command_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty() || arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
                format!("\"{}\"", arg.replace('"', "\\\""))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn spawn_line_reader<R: Read + Send + 'static>(reader: R) -> (Receiver<String>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buffer)
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    (rx, handle)
}

fn drain(rx: &Receiver<String>) -> Vec<String> {
    let mut lines = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(line) => lines.push(line),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
        }
    }
    lines
}

/// One conversion at a time; the caller owns the worker thread.
pub struct Converter {
    tr: Translator,
    cancel: Arc<AtomicBool>,
}

impl Converter {
    pub fn new(lang: Lang) -> Self {
        Self {
            tr: Translator::new(lang),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    #[allow(dead_code)] // exposed for callers that hold the converter directly
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn run_ffmpeg_once(
        &self,
        cmd: &[String],
        duration: Option<f64>,
        phase: &str,
        progress: &mut dyn FnMut(ProgressUpdate),
        log: &mut dyn FnMut(&str),
    ) -> (i32, String) {
        if self.cancelled() {
            return (-1, String::new());
        }
        let mut command = hidden(Path::new(&cmd[0]));
        command
            .args(&cmd[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(err) => return (-1, err.to_string()),
        };

        let (stdout_rx, _stdout_join) = match child.stdout.take() {
            Some(pipe) => spawn_line_reader(pipe),
            None => return (-1, String::new()),
        };
        let (stderr_rx, stderr_join) = match child.stderr.take() {
            Some(pipe) => spawn_line_reader(pipe),
            None => return (-1, String::new()),
        };

        let mut stderr_lines: VecDeque<String> = VecDeque::with_capacity(250);
        let mut out_time_us: Option<i64> = None;
        let mut speed: Option<f64> = None;

        let take_stderr = |lines: &mut VecDeque<String>, log: &mut dyn FnMut(&str)| {
            for line in drain(&stderr_rx) {
                if !line.trim().is_empty() {
                    if lines.len() == 250 {
                        lines.pop_front();
                    }
                    lines.push_back(line.clone());
                    log(&line);
                }
            }
        };

        loop {
            take_stderr(&mut stderr_lines, log);
            for line in drain(&stdout_rx) {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key {
                    "out_time_us" | "out_time_ms" if out_time_us.is_none() => {
                        if value != "N/A" {
                            if let Ok(parsed) = value.parse::<i64>() {
                                if parsed >= 0 {
                                    out_time_us = Some(parsed);
                                }
                            }
                        }
                    }
                    "speed" => {
                        let cleaned = value.trim().trim_end_matches(['x', 'X']);
                        if !cleaned.is_empty() && cleaned != "N/A" {
                            if let Ok(parsed) = cleaned.parse::<f64>() {
                                if parsed > 0.0 {
                                    speed = Some(parsed);
                                }
                            }
                        }
                    }
                    "progress" => {
                        let out_time_sec = out_time_us.map(|us| us as f64 / 1_000_000.0);
                        let (mut percent, mut eta_sec) = (None, None);
                        if value == "end" {
                            percent = duration.map(|_| 100.0);
                            eta_sec = duration.map(|_| 0.0);
                        } else if let (Some(total), Some(done)) = (duration, out_time_sec) {
                            if total > 0.0 {
                                percent = Some(((done / total) * 100.0).clamp(0.0, 99.9));
                                if let Some(rate) = speed {
                                    if rate > 0.0 {
                                        eta_sec = Some((total - done).max(0.0) / rate);
                                    }
                                }
                            }
                        }
                        progress(ProgressUpdate {
                            percent,
                            out_time_sec,
                            speed,
                            eta_sec,
                            phase: phase.to_string(),
                        });
                        out_time_us = None;
                    }
                    _ => {}
                }
            }

            if self.cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => thread::sleep(StdDuration::from_millis(40)),
                Err(_) => break,
            }
        }

        let code = child.wait().map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
        let _ = stderr_join.join();
        take_stderr(&mut stderr_lines, log);
        (
            code.max(-1),
            stderr_lines.into_iter().collect::<Vec<_>>().join("\n"),
        )
    }

    pub fn convert(
        &self,
        src: &Path,
        dst: &Path,
        mode: Mode,
        media_info: Option<MediaInfo>,
        progress: &mut dyn FnMut(ProgressUpdate),
        log: &mut dyn FnMut(&str),
    ) -> ConversionResult {
        let mut temp: Option<PathBuf> = None;
        let result = self.convert_inner(src, dst, mode, media_info, progress, log, &mut temp);
        self.cancel.store(false, Ordering::SeqCst);
        if let Some(path) = temp {
            let _ = fs::remove_file(path);
        }
        result
    }

    fn convert_inner(
        &self,
        src: &Path,
        dst: &Path,
        mode: Mode,
        media_info: Option<MediaInfo>,
        progress: &mut dyn FnMut(ProgressUpdate),
        log: &mut dyn FnMut(&str),
        temp_slot: &mut Option<PathBuf>,
    ) -> ConversionResult {
        let tr = &self.tr;
        let start = Instant::now();
        let mut output = if dst.extension().is_none() {
            dst.with_extension("mp4")
        } else {
            dst.to_path_buf()
        };
        let mut used_fallback = false;
        let mut mode_description = String::new();
        let mut diagnostics: Vec<String> = Vec::new();

        let suffix = output
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        if format_for_suffix(&suffix).is_none() {
            return finish(tr, &output, false, &mode_description, start, &diagnostics, Some(tr.bad_format(&suffix)), false);
        }
        if !src.is_file() {
            return finish(tr, &output, false, &mode_description, start, &diagnostics, Some(tr.missing_input(src)), false);
        }
        if resolved(src) == resolved(&output) {
            return finish(tr, &output, false, &mode_description, start, &diagnostics, Some(tr.text(Key::SameFile).to_string()), false);
        }
        if self.cancelled() {
            return finish(tr, &output, false, &mode_description, start, &diagnostics, None, true);
        }

        let (ffmpeg, ffprobe) = match find_ffmpeg_binaries(&exe_dir(), tr) {
            Ok(pair) => pair,
            Err(message) => return finish(tr, &output, false, &mode_description, start, &diagnostics, Some(message), false),
        };

        let mut media = media_info;
        let stale = media.as_ref().map_or(true, |m| {
            m.path.as_path() != src
                || !(m.has_video || m.has_audio)
                || m.file_size != fs::metadata(src).map(|x| x.len()).unwrap_or(u64::MAX)
        });
        if stale {
            media = Some(probe_media(src, &ffprobe));
        }
        let media = media.expect("probed media info");
        if self.cancelled() {
            return finish(tr, &output, false, &mode_description, start, &diagnostics, None, true);
        }
        if !(media.has_video || media.has_audio) {
            return finish(tr, &output, false, &mode_description, start, &diagnostics, Some(tr.text(Key::NoStreams).to_string()), false);
        }

        let parent = output.parent().map(Path::to_path_buf).unwrap_or_default();
        if let Err(err) = fs::create_dir_all(&parent) {
            return finish(tr, &output, false, &mode_description, start, &diagnostics, Some(tr.io_error(&err.to_string())), false);
        }
        let temp = match create_temp(&parent, &suffix) {
            Ok(path) => path,
            Err(err) => return finish(tr, &output, false, &mode_description, start, &diagnostics, Some(tr.io_error(&err.to_string())), false),
        };
        *temp_slot = Some(temp.clone());

        let attempts = if mode == Mode::Fast {
            vec![Mode::Fast, Mode::Compatible]
        } else {
            vec![Mode::Compatible]
        };

        for (attempt, current_mode) in attempts.iter().enumerate() {
            used_fallback = attempt > 0;
            if self.cancelled() {
                return finish(tr, &output, used_fallback, &mode_description, start, &diagnostics, None, true);
            }
            if used_fallback {
                log(tr.text(Key::Retrying));
                progress(ProgressUpdate {
                    percent: Some(0.0),
                    out_time_sec: Some(0.0),
                    speed: None,
                    eta_sec: None,
                    phase: tr.text(Key::Retrying).to_string(),
                });
            }
            let (cmd, description) =
                build_ffmpeg_command(&ffmpeg, src, &temp, *current_mode, &media, tr);
            mode_description = description.clone();
            log(&format!(
                "{} ({})\n{}",
                tr.text(Key::Command),
                description,
                command_line(&cmd)
            ));

            let phase = match current_mode {
                Mode::Fast => tr.text(Key::Converting),
                Mode::Compatible => tr.text(Key::Encoding),
            };
            let (code, stderr) = self.run_ffmpeg_once(&cmd, media.duration, phase, progress, log);
            diagnostics.push(stderr.clone());
            if self.cancelled() {
                return finish(tr, &output, used_fallback, &mode_description, start, &diagnostics, None, true);
            }

            let error = if code != 0 {
                let cleaned: Vec<&str> = stderr
                    .split('\n')
                    .filter(|line| !line.trim().is_empty())
                    .collect();
                let tail = cleaned[cleaned.len().saturating_sub(4)..].join("\n");
                let detail = if tail.is_empty() {
                    tr.exit_code(code)
                } else {
                    tail
                };
                format!("{}\n{}", tr.text(Key::Error), detail)
            } else {
                let output_info = probe_media(&temp, &ffprobe);
                if self.cancelled() {
                    return finish(tr, &output, used_fallback, &mode_description, start, &diagnostics, None, true);
                }
                if output_info.file_size > 0
                    && output_info.has_video == media.has_video
                    && output_info.audio_streams.len() == media.audio_streams.len()
                {
                    if let Err(err) = fs::rename(&temp, &output) {
                        return finish(tr, &output, used_fallback, &mode_description, start, &diagnostics, Some(tr.io_error(&err.to_string())), false);
                    }
                    *temp_slot = None;
                    return finish(tr, &output, used_fallback, &mode_description, start, &diagnostics, None, false);
                }
                tr.text(Key::InvalidOutput).to_string()
            };

            if *current_mode != Mode::Fast {
                return finish(tr, &output, used_fallback, &mode_description, start, &diagnostics, Some(error), false);
            }
        }

        output = output.clone();
        finish(tr, &output, used_fallback, &mode_description, start, &diagnostics, Some(tr.text(Key::Error).to_string()), false)
    }
}

#[allow(clippy::too_many_arguments)]
fn finish(
    tr: &Translator,
    output: &Path,
    used_fallback: bool,
    mode_description: &str,
    start: Instant,
    diagnostics: &[String],
    error: Option<String>,
    cancelled: bool,
) -> ConversionResult {
    let success = error.is_none() && !cancelled;
    ConversionResult {
        success,
        cancelled,
        output_path: if success {
            Some(output.to_path_buf())
        } else {
            None
        },
        elapsed_sec: start.elapsed().as_secs_f64(),
        used_fallback,
        mode_description: mode_description.to_string(),
        error_message: if cancelled {
            Some(tr.text(Key::Cancelled).to_string())
        } else {
            error
        },
        stderr_log: diagnostics.join("\n"),
    }
}

fn resolved(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => parent
            .canonicalize()
            .map(|canon| canon.join(name))
            .unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

fn create_temp(dir: &Path, suffix: &str) -> std::io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for attempt in 0..100u32 {
        let candidate = dir.join(format!(".ts-converter-{nanos:x}-{attempt}{suffix}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create a temporary file",
    ))
}

pub fn format_duration(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds.filter(|s| *s >= 0.0) else {
        return "--:--".to_string();
    };
    let total = seconds.round() as u64;
    let (hours, rem) = (total / 3600, total % 3600);
    let (minutes, secs) = (rem / 60, rem % 60);
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

pub fn format_size(num_bytes: Option<u64>) -> String {
    let Some(num_bytes) = num_bytes else {
        return "-".to_string();
    };
    let mut size = num_bytes as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if size < 1024.0 || unit == "TB" {
            if unit == "B" {
                return format!("{} B", size as u64);
            }
            return format!("{size:.1} {unit}");
        }
        size /= 1024.0;
    }
    format!("{num_bytes} B")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(value: &str) -> Value {
        serde_json::from_str(value).unwrap()
    }

    #[test]
    fn duration_parsing_handles_numbers_and_tags() {
        assert_eq!(parse_duration_value(Some(&json("2.5"))), Some(2.5));
        assert_eq!(
            parse_duration_value(Some(&json("\"00:01:02.5\""))),
            Some(62.5)
        );
        assert_eq!(parse_duration_value(Some(&json("\"N/A\""))), None);
        assert_eq!(parse_duration_value(Some(&json("0"))), None);
        assert_eq!(parse_duration_value(None), None);
    }

    #[test]
    fn fps_parsing_handles_fractions() {
        assert_eq!(parse_fps(Some(&json("\"25/1\""))), Some(25.0));
        assert_eq!(
            parse_fps(Some(&json("\"30000/1001\""))),
            Some(30000.0 / 1001.0)
        );
        assert_eq!(parse_fps(Some(&json("\"0/0\""))), None);
        assert_eq!(parse_fps(Some(&json("\"N/A\""))), None);
    }

    #[test]
    fn duration_and_size_formatting() {
        assert_eq!(format_duration(Some(62.0)), "01:02");
        assert_eq!(format_duration(Some(3725.0)), "01:02:05");
        assert_eq!(format_duration(None), "--:--");
        assert_eq!(format_size(Some(512)), "512 B");
        assert_eq!(format_size(Some(1536)), "1.5 KB");
        assert_eq!(format_size(None), "-");
    }

    #[test]
    fn formats_cover_the_five_containers() {
        let suffixes: Vec<String> = FORMATS.iter().map(|f| f.suffix()).collect();
        assert_eq!(suffixes, vec![".mp4", ".mkv", ".avi", ".mov", ".webm"]);
    }
}
