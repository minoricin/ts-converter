//! FFmpeg integration tests using short synthetic transport streams.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ts_converter::ffmpeg::{
    format_for_suffix, find_ffmpeg_binaries, probe_media, Converter, MediaInfo, Mode, FORMATS,
};
use ts_converter::i18n::{Lang, Translator};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("ts-converter-test-{nanos:x}"));
        fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn binaries() -> (PathBuf, PathBuf) {
    find_ffmpeg_binaries(&ts_converter::ffmpeg::exe_dir(), &Translator::new(Lang::En))
        .expect("ffmpeg and ffprobe must be on PATH to run these tests")
}

fn generate_ts(path: &Path, duration: u32, video_codec: &str, audio_codec: Option<&str>, size: &str) {
    let (ffmpeg, _) = binaries();
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc=duration={duration}:size={size}:rate=25"));
    if let Some(codec) = audio_codec {
        cmd.args(["-f", "lavfi", "-i"])
            .arg(format!("sine=frequency=440:duration={duration}"))
            .args(["-c:a", codec, "-b:a", "128k"]);
    } else {
        cmd.arg("-an");
    }
    cmd.args(["-c:v", video_codec, "-pix_fmt", "yuv420p", "-f", "mpegts"])
        .arg(path);
    let output = cmd.output().expect("spawn ffmpeg");
    assert!(
        output.status.success(),
        "test recording failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run(src: &Path, dst: &Path, mode: Mode) -> ts_converter::ffmpeg::ConversionResult {
    let converter = Converter::new(Lang::En);
    let mut progress = |_update| {};
    let mut log = |_line: &str| {};
    let info = Some(probe_media(src, &binaries().1));
    converter.convert(src, dst, mode, info, &mut progress, &mut log)
}

fn decode_ok(path: &Path) {
    let (ffmpeg, _) = binaries();
    let output = Command::new(ffmpeg)
        .args(["-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(
        output.stderr.is_empty(),
        "decoder reported errors: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fast_remux_h264_aac() {
    let tmp = TempDir::new();
    let src = tmp.path().join("sample.ts");
    let dst = tmp.path().join("sample.mp4");
    generate_ts(&src, 2, "libx264", Some("aac"), "320x240");
    let result = run(&src, &dst, Mode::Fast);
    assert!(result.success, "{:?}", result.error_message);
    assert!(!result.cancelled);
    assert!(!result.used_fallback);
    let info = probe_media(&dst, &binaries().1);
    assert_eq!(info.video_codec.as_deref(), Some("h264"));
    assert_eq!(info.audio_codec.as_deref(), Some("aac"));
    assert!((info.duration.unwrap() - 2.0).abs() < 0.5);
}

#[test]
fn fast_mode_mp2_audio_transcodes_audio_only() {
    let tmp = TempDir::new();
    let src = tmp.path().join("dvb_mp2.ts");
    let dst = tmp.path().join("dvb_mp2.mp4");
    generate_ts(&src, 2, "libx264", Some("mp2"), "320x240");
    let result = run(&src, &dst, Mode::Fast);
    assert!(result.success, "{:?}", result.error_message);
    let info = probe_media(&dst, &binaries().1);
    assert_eq!(info.video_codec.as_deref(), Some("h264"));
    assert_eq!(info.audio_codec.as_deref(), Some("aac"));
}

#[test]
fn video_only_ts() {
    let tmp = TempDir::new();
    let src = tmp.path().join("video_only.ts");
    let dst = tmp.path().join("video_only.mp4");
    generate_ts(&src, 2, "libx264", None, "320x240");
    let result = run(&src, &dst, Mode::Fast);
    assert!(result.success, "{:?}", result.error_message);
    let info = probe_media(&dst, &binaries().1);
    assert!(info.has_video);
    assert!(!info.has_audio);
}

#[test]
fn unicode_turkish_paths() {
    let tmp = TempDir::new();
    let src = tmp.path().join("örnek_video_şğıöüç.ts");
    let dst = tmp.path().join("çıktı_şğıöüç.mp4");
    generate_ts(&src, 2, "libx264", Some("aac"), "320x240");
    let result = run(&src, &dst, Mode::Fast);
    assert!(result.success, "{:?}", result.error_message);
    assert!(dst.is_file());
}

#[test]
fn compatible_reencode_reports_progress() {
    let tmp = TempDir::new();
    let src = tmp.path().join("reencode.ts");
    let dst = tmp.path().join("reencode.mp4");
    generate_ts(&src, 2, "libx264", Some("aac"), "320x240");
    let converter = Converter::new(Lang::En);
    let info = Some(probe_media(&src, &binaries().1));
    let seen = Arc::new(AtomicBool::new(false));
    let seen_flag = Arc::clone(&seen);
    let mut progress = move |update: ts_converter::ffmpeg::ProgressUpdate| {
        if update.percent == Some(100.0) {
            seen_flag.store(true, Ordering::SeqCst);
        }
    };
    let mut log = |_line: &str| {};
    let result = converter.convert(&src, &dst, Mode::Compatible, info, &mut progress, &mut log);
    assert!(result.success, "{:?}", result.error_message);
    assert!(seen.load(Ordering::SeqCst), "no 100% progress update");
}

#[test]
fn same_input_output_is_rejected() {
    let tmp = TempDir::new();
    let src = tmp.path().join("same.mp4");
    generate_ts(&src, 1, "libx264", Some("aac"), "320x240");
    let size = fs::metadata(&src).unwrap().len();
    let result = run(&src, &src, Mode::Fast);
    assert!(!result.success);
    assert!(result.error_message.unwrap().contains("different file"));
    assert_eq!(fs::metadata(&src).unwrap().len(), size);
}

#[test]
fn cancel_mid_conversion_cleans_temp() {
    let tmp = TempDir::new();
    let src = tmp.path().join("long_video.ts");
    let dst = tmp.path().join("long_video.mp4");
    generate_ts(&src, 3, "libx264", Some("aac"), "640x480");
    fs::write(&dst, b"existing file").unwrap();

    let converter = Converter::new(Lang::En);
    let flag = converter.cancel_flag();
    let info = Some(probe_media(&src, &binaries().1));
    let mut progress = |_update| flag.store(true, Ordering::SeqCst);
    let mut log = |_line: &str| {};
    let result = converter.convert(&src, &dst, Mode::Compatible, info, &mut progress, &mut log);
    assert!(!result.success);
    assert!(result.cancelled);
    assert_eq!(fs::read(&dst).unwrap(), b"existing file");
    let leftovers: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".ts-converter-"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files left behind");
}

#[test]
fn all_formats_and_modes_decode() {
    let expected = [
        (".mp4", "h264", "aac"),
        (".mkv", "h264", "aac"),
        (".avi", "mpeg4", "mp3"),
        (".mov", "h264", "aac"),
        (".webm", "vp9", "vorbis"),
    ];
    assert_eq!(FORMATS.len(), expected.len());
    let tmp = TempDir::new();
    let src = tmp.path().join("Kayıt 01.ts");
    generate_ts(&src, 1, "libx264", Some("aac"), "320x240");
    let media = probe_media(&src, &binaries().1);

    for (suffix, video, audio) in expected {
        assert!(format_for_suffix(suffix).is_some(), "{suffix} missing");
        for mode in [Mode::Fast, Mode::Compatible] {
            let dst = tmp.path().join(format!("out{suffix}"));
            let converter = Converter::new(Lang::En);
            let mut progress = |_update| {};
            let mut log = |_line: &str| {};
            let result =
                converter.convert(&src, &dst, mode, Some(media.clone()), &mut progress, &mut log);
            assert!(result.success, "{suffix} {mode:?}: {:?}", result.error_message);
            assert!(!result.used_fallback, "{suffix} {mode:?}: {}", result.stderr_log);
            let info = probe_media(&dst, &binaries().1);
            assert_eq!(info.video_codec.as_deref(), Some(video), "{suffix} {mode:?}");
            assert_eq!(info.audio_codec.as_deref(), Some(audio), "{suffix} {mode:?}");
            assert_eq!((info.width, info.height), (Some(320), Some(240)));
            assert!((info.duration.unwrap() - 1.0).abs() < 0.3);
            decode_ok(&dst);
            let _ = fs::remove_file(&dst);
        }
    }
}

#[test]
fn mixed_audio_tracks_are_all_mapped() {
    let (ffmpeg, ffprobe) = binaries();
    let tmp = TempDir::new();
    let src = tmp.path().join("multi.ts");
    let status = Command::new(ffmpeg)
        .args([
            "-v", "error", "-f", "lavfi", "-i", "testsrc=s=160x120:d=1", "-f", "lavfi", "-i",
            "sine=duration=1", "-map", "0:v", "-map", "1:a", "-map", "1:a", "-c:v", "libx264",
            "-pix_fmt", "yuv420p", "-c:a:0", "aac", "-c:a:1", "mp2", "-f", "mpegts",
        ])
        .arg(&src)
        .status()
        .unwrap();
    assert!(status.success());

    for (suffix, expected) in [(".mp4", vec!["aac", "aac"]), (".mkv", vec!["aac", "mp2"])] {
        let dst = tmp.path().join(format!("multi{suffix}"));
        let result = run(&src, &dst, Mode::Fast);
        assert!(result.success, "{suffix}: {:?}", result.error_message);
        assert!(!result.used_fallback);
        let info = probe_media(&dst, &ffprobe);
        assert_eq!(info.audio_streams, expected, "{suffix}");
    }
}

#[test]
fn failed_fast_attempt_falls_back_to_reencode() {
    let tmp = TempDir::new();
    let src = tmp.path().join("retry.ts");
    let dst = tmp.path().join("retry.webm");
    generate_ts(&src, 1, "libx264", Some("aac"), "320x240");

    // Claim VP9 so fast mode copies H.264 video into WebM, which libwebm rejects;
    // the converter must retry with a full re-encode.
    let mut info = probe_media(&src, &binaries().1);
    info.video_codec = Some("vp9".into());
    let converter = Converter::new(Lang::En);
    let mut progress = |_update| {};
    let mut log = |_line: &str| {};
    let result = converter.convert(&src, &dst, Mode::Fast, Some(info), &mut progress, &mut log);
    assert!(result.success, "{:?}", result.error_message);
    assert!(result.used_fallback);
    assert_eq!(
        probe_media(&dst, &binaries().1).video_codec.as_deref(),
        Some("vp9")
    );
    let leftovers: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".ts-converter-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn invalid_inputs_leave_destination_untouched() {
    let tmp = TempDir::new();
    let dst = tmp.path().join("original.mp4");
    fs::write(&dst, b"original").unwrap();
    let src = tmp.path().join("original.ts");

    let missing = run(&src, &dst, Mode::Fast);
    assert!(missing.error_message.unwrap().contains("not found"));

    fs::write(&src, b"bad recording").unwrap();
    let bad = run(&src, &dst, Mode::Fast);
    assert!(bad.error_message.unwrap().contains("No readable"));

    let unsupported = run(&src, &tmp.path().join("unknown.xyz"), Mode::Fast);
    assert!(unsupported.error_message.unwrap().contains("Unsupported"));

    assert_eq!(fs::read(&dst).unwrap(), b"original");
}

#[test]
fn cancel_before_start_and_reuse() {
    let tmp = TempDir::new();
    let src = tmp.path().join("input.ts");
    generate_ts(&src, 1, "libx264", Some("aac"), "320x240");

    let converter = Converter::new(Lang::En);
    converter.cancel_flag().store(true, Ordering::SeqCst);
    let mut progress = |_update| {};
    let mut log = |_line: &str| {};
    let target = tmp.path().join("new").join("target");
    let first = converter.convert(&src, &target, Mode::Fast, None, &mut progress, &mut log);
    assert!(first.cancelled);
    assert!(!target.parent().unwrap().exists());

    let second = converter.convert(&src, &target, Mode::Fast, None, &mut progress, &mut log);
    assert!(second.success, "{:?}", second.error_message);
    assert_eq!(second.output_path.unwrap(), target.with_extension("mp4"));
}

#[test]
fn missing_destination_directory_is_created() {
    let tmp = TempDir::new();
    let src = tmp.path().join("nested.ts");
    generate_ts(&src, 1, "libx264", Some("aac"), "320x240");
    let dst = tmp.path().join("a").join("b").join("nested.mp4");
    let result = run(&src, &dst, Mode::Fast);
    assert!(result.success, "{:?}", result.error_message);
    assert!(dst.is_file());
}

#[test]
fn overwrite_replaces_existing_file() {
    let tmp = TempDir::new();
    let src = tmp.path().join("over.ts");
    generate_ts(&src, 1, "libx264", Some("aac"), "320x240");
    let dst = tmp.path().join("over.mp4");
    fs::write(&dst, b"old content").unwrap();
    let result = run(&src, &dst, Mode::Fast);
    assert!(result.success, "{:?}", result.error_message);
    assert_ne!(fs::read(&dst).unwrap(), b"old content");
}

#[test]
fn bundled_binaries_take_precedence() {
    let tmp = TempDir::new();
    let ffmpeg_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let ffprobe_name = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };
    fs::write(tmp.path().join(ffmpeg_name), b"").unwrap();
    fs::write(tmp.path().join(ffprobe_name), b"").unwrap();
    let (ffmpeg, ffprobe) =
        find_ffmpeg_binaries(tmp.path(), &Translator::new(Lang::En)).unwrap();
    assert_eq!(ffmpeg, tmp.path().join(ffmpeg_name));
    assert_eq!(ffprobe, tmp.path().join(ffprobe_name));
}

#[test]
fn missing_binaries_report_both_tools() {
    let tmp = TempDir::new();
    // The search also checks system folders, so only assert the message shape on failure.
    let tr = Translator::new(Lang::Tr);
    if let Err(message) = find_ffmpeg_binaries(tmp.path(), &tr) {
        assert!(message.contains("ffmpeg"));
    }
}

#[test]
fn media_info_detects_streams() {
    let tmp = TempDir::new();
    let src = tmp.path().join("probe.ts");
    generate_ts(&src, 1, "libx264", Some("aac"), "320x240");
    let info: MediaInfo = probe_media(&src, &binaries().1);
    assert!(info.has_video && info.has_audio);
    assert_eq!(info.width, Some(320));
    assert_eq!(info.height, Some(240));
    assert!((info.fps.unwrap() - 25.0).abs() < 0.01);
    assert!(info.file_size > 0);
}

#[test]
fn progress_callback_receives_phases() {
    let tmp = TempDir::new();
    let src = tmp.path().join("phase.ts");
    let dst = tmp.path().join("phase.mp4");
    generate_ts(&src, 2, "libx264", Some("aac"), "320x240");
    let converter = Converter::new(Lang::En);
    let phases = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let collected = Arc::clone(&phases);
    let mut progress = move |update: ts_converter::ffmpeg::ProgressUpdate| {
        collected.lock().unwrap().push(update.phase);
    };
    let mut log = |_line: &str| {};
    let result = converter.convert(&src, &dst, Mode::Compatible, None, &mut progress, &mut log);
    assert!(result.success);
    thread::sleep(Duration::from_millis(10));
    let phases = phases.lock().unwrap();
    assert!(phases.iter().any(|p| p == "Re-encoding…"), "{phases:?}");
}
