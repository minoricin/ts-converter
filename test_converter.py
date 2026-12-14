"""FFmpeg integration tests using short, synthetic transport streams."""

from __future__ import annotations

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from unittest.mock import patch

from converter import (
    FORMATS,
    ProgressUpdate,
    TSConverter,
    find_ffmpeg_binaries,
    probe_media,
)


def _generate_ts(
    output_path: Path,
    duration: int = 2,
    video_codec: str = "libx264",
    audio_codec: str | None = "aac",
    size: str = "320x240",
) -> None:
    ffmpeg_path, _ = find_ffmpeg_binaries()
    cmd = [
        ffmpeg_path,
        "-hide_banner",
        "-y",
        "-f",
        "lavfi",
        "-i",
        f"testsrc=duration={duration}:size={size}:rate=25",
    ]
    if audio_codec is not None:
        cmd.extend(
            [
                "-f",
                "lavfi",
                "-i",
                f"sine=frequency=440:duration={duration}",
            ]
        )
    cmd.extend(["-c:v", video_codec, "-pix_fmt", "yuv420p"])
    if audio_codec is not None:
        cmd.extend(["-c:a", audio_codec, "-b:a", "128k"])
    else:
        cmd.append("-an")
    cmd.extend(["-f", "mpegts", str(output_path)])

    proc = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"Could not generate a test recording. {proc.stderr}")


class TestTSConverter(unittest.TestCase):
    def test_fast_remux_h264_aac(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "sample.ts"
            dst = tmp_dir / "sample.mp4"
            _generate_ts(src, duration=2, audio_codec="aac")

            converter = TSConverter()
            res = converter.convert(src, dst, mode="fast")

            self.assertTrue(res.success, msg=res.error_message)
            self.assertFalse(res.cancelled)
            self.assertFalse(res.used_fallback)
            self.assertTrue(dst.is_file())

            info = probe_media(dst)
            self.assertEqual(info.video_codec, "h264")
            self.assertEqual(info.audio_codec, "aac")
            self.assertIsNotNone(info.duration)
            assert info.duration is not None
            self.assertAlmostEqual(info.duration, 2.0, delta=0.5)

    def test_fast_mode_mp2_audio_auto_transcodes_audio(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "dvb_mp2.ts"
            dst = tmp_dir / "dvb_mp2.mp4"
            _generate_ts(src, duration=2, audio_codec="mp2")

            converter = TSConverter()
            res = converter.convert(src, dst, mode="fast")

            self.assertTrue(res.success, msg=res.error_message)
            info = probe_media(dst)
            self.assertEqual(info.video_codec, "h264")
            self.assertEqual(info.audio_codec, "aac")

    def test_video_only_ts(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "video_only.ts"
            dst = tmp_dir / "video_only.mp4"
            _generate_ts(src, duration=2, audio_codec=None)

            converter = TSConverter()
            res = converter.convert(src, dst, mode="fast")

            self.assertTrue(res.success, msg=res.error_message)
            info = probe_media(dst)
            self.assertTrue(info.has_video)
            self.assertFalse(info.has_audio)
            self.assertEqual(info.video_codec, "h264")

    def test_unicode_turkish_paths(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "örnek_video_şğıöüç.ts"
            dst = tmp_dir / "çıktı_şğıöüç.mp4"
            _generate_ts(src, duration=2, audio_codec="aac")

            converter = TSConverter()
            res = converter.convert(src, dst, mode="fast")

            self.assertTrue(res.success, msg=res.error_message)
            self.assertTrue(dst.is_file())
            info = probe_media(dst)
            self.assertEqual(info.video_codec, "h264")

    def test_compatible_reencode_and_progress(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "reencode.ts"
            dst = tmp_dir / "reencode.mp4"
            _generate_ts(src, duration=2, audio_codec="aac")

            updates: list[ProgressUpdate] = []
            converter = TSConverter()
            res = converter.convert(
                src,
                dst,
                mode="compatible",
                progress_callback=updates.append,
            )

            self.assertTrue(res.success, msg=res.error_message)
            self.assertTrue(len(updates) > 0)
            self.assertTrue(any(u.percent == 100.0 for u in updates))
            info = probe_media(dst)
            self.assertEqual(info.video_codec, "h264")
            self.assertEqual(info.audio_codec, "aac")

    def test_same_input_output_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "same.mp4"
            _generate_ts(src, duration=1, audio_codec="aac")
            original_size = src.stat().st_size

            converter = TSConverter("tr")
            res = converter.convert(src, src, mode="fast")

            self.assertFalse(res.success)
            self.assertIn("aynı olamaz", res.error_message or "")
            self.assertEqual(src.stat().st_size, original_size)

    def test_cancel_mid_conversion_cleans_temp(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "long_video.ts"
            dst = tmp_dir / "long_video.mp4"
            _generate_ts(src, duration=3, audio_codec="aac", size="640x480")
            dst.write_bytes(b"existing file")
            converter = TSConverter()
            result = converter.convert(
                src, dst, mode="compatible", progress_callback=lambda update: converter.cancel()
            )
            self.assertFalse(result.success)
            self.assertTrue(result.cancelled)
            self.assertEqual(dst.read_bytes(), b"existing file")
            self.assertEqual(list(tmp_dir.glob(".ts-converter-*")), [])

    def test_all_formats_and_modes_decode(self) -> None:
        expected = {
            ".mp4": ("h264", "aac"),
            ".mkv": ("h264", "aac"),
            ".avi": ("mpeg4", "mp3"),
            ".mov": ("h264", "aac"),
            ".webm": ("vp9", "vorbis"),
        }
        self.assertEqual(set(expected), set(FORMATS))
        ffmpeg, _ = find_ffmpeg_binaries()
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "Kayıt 01.ts"
            _generate_ts(src, duration=1)
            for suffix, codecs in expected.items():
                for mode in ("fast", "compatible"):
                    with self.subTest(suffix=suffix, mode=mode):
                        dst = src.with_suffix(suffix)
                        res = TSConverter().convert(src, dst, mode=mode)
                        self.assertTrue(res.success, res.error_message)
                        self.assertFalse(res.used_fallback, res.stderr_log)
                        self.assertEqual(res.output_path, dst)
                        info = probe_media(dst)
                        self.assertEqual((info.video_codec, info.audio_codec), codecs)
                        self.assertEqual((info.width, info.height), (320, 240))
                        self.assertAlmostEqual(info.duration, 1, delta=0.3)
                        decoded = subprocess.run(
                            [ffmpeg, "-v", "error", "-xerror", "-i", str(dst),
                             "-map", "0:v", "-map", "0:a", "-f", "null", "-"],
                            capture_output=True, timeout=30,
                        )
                        self.assertEqual(decoded.returncode, 0, decoded.stderr)
                        self.assertEqual(decoded.stderr, b"")

    def test_mixed_audio_tracks(self) -> None:
        ffmpeg, _ = find_ffmpeg_binaries()
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "multi.ts"
            subprocess.run(
                [ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc=s=160x120:d=1",
                 "-f", "lavfi", "-i", "sine=duration=1", "-map", "0:v", "-map", "1:a",
                 "-map", "1:a", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a:0", "aac",
                 "-c:a:1", "mp2", "-f", "mpegts", str(src)],
                check=True, timeout=30,
            )
            for ext, codecs in ((".mp4", ["aac", "aac"]), (".mkv", ["aac", "mp2"])):
                with self.subTest(ext=ext):
                    dst = src.with_suffix(ext)
                    result = TSConverter().convert(src, dst)
                    self.assertTrue(result.success, result.error_message)
                    self.assertFalse(result.used_fallback)
                    self.assertEqual(probe_media(dst).audio_streams, codecs)
                    self.assertIn("Audio copy", result.mode_description)

    def test_fallback_reencodes_after_failed_fast_attempt(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "retry.ts"
            _generate_ts(src, duration=1)
            converter = TSConverter()
            real_run = converter._run_ffmpeg_once
            attempts = []

            def fail_first(cmd, *args):
                attempts.append(cmd)
                if len(attempts) == 1:
                    Path(cmd[-1]).write_bytes(b"partial output")
                    return 1, "Simulated copy failure"
                return real_run(cmd, *args)

            with patch.object(converter, "_run_ffmpeg_once", side_effect=fail_first):
                result = converter.convert(src, src.with_suffix(".mov"))
            self.assertTrue(result.success, result.error_message)
            self.assertTrue(result.used_fallback)
            self.assertIn("copy", attempts[0])
            self.assertIn("libx264", attempts[1])
            self.assertEqual(probe_media(result.output_path).video_codec, "h264")
            self.assertFalse(list(Path(tmp).glob(".ts-converter-*")))

    def test_invalid_recording_and_missing_input_leave_destination_untouched(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            dst = Path(tmp) / "original.mp4"
            dst.write_bytes(b"original")
            src = dst.with_suffix(".ts")
            self.assertIn("not found", TSConverter().convert(src, dst).error_message)
            src.write_bytes(b"bad recording")
            self.assertIn("No readable", TSConverter().convert(src, dst).error_message)
            self.assertIn("Unsupported", TSConverter().convert(src, "unknown.xyz").error_message)
            self.assertEqual(dst.read_bytes(), b"original")

    def test_unwritable_destination_and_empty_output(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "recording.ts"
            _generate_ts(src, duration=1)
            dst = Path(tmp) / "existing.mkv"
            dst.write_bytes(b"original")
            converter = TSConverter()
            with patch("converter.os.replace", side_effect=PermissionError("locked")):
                result = converter.convert(src, dst)
            self.assertFalse(result.success)
            self.assertIn("locked", result.error_message)
            with patch.object(converter, "_run_ffmpeg_once", return_value=(0, "")):
                result = converter.convert(src, dst)
            self.assertFalse(result.success)
            self.assertIn("empty", result.error_message)
            self.assertEqual(dst.read_bytes(), b"original")
            self.assertFalse(list(Path(tmp).glob(".ts-converter-*")))

    def test_cancel_before_worker_start_and_reuse(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "input.ts"
            _generate_ts(src, duration=1)
            converter = TSConverter()
            converter.cancel()
            dst = Path(tmp) / "new" / "target"
            self.assertTrue(converter.convert(src, dst).cancelled)
            self.assertFalse(dst.parent.exists())
            result = converter.convert(src, dst)
            self.assertTrue(result.success, result.error_message)
            self.assertEqual(result.output_path, dst.with_suffix(".mp4"))

    def test_frozen_prefers_bundled_binaries_over_path(self) -> None:
        ffmpeg_name = "ffmpeg.exe" if sys.platform == "win32" else "ffmpeg"
        ffprobe_name = "ffprobe.exe" if sys.platform == "win32" else "ffprobe"
        with tempfile.TemporaryDirectory() as tmp:
            exe_dir = Path(tmp).resolve()
            fake_exe = exe_dir / "TS Converter.exe"
            fake_exe.write_bytes(b"")
            bundled_ffmpeg = exe_dir / ffmpeg_name
            bundled_ffprobe = exe_dir / ffprobe_name
            bundled_ffmpeg.write_bytes(b"")
            bundled_ffprobe.write_bytes(b"")

            with (
                patch.object(sys, "frozen", True, create=True),
                patch.object(sys, "executable", str(fake_exe)),
                patch("converter.shutil.which", side_effect=lambda name: f"/path/{name}"),
            ):
                self.assertEqual(
                    find_ffmpeg_binaries(),
                    (str(bundled_ffmpeg), str(bundled_ffprobe)),
                )

            with (
                patch.object(sys, "frozen", False, create=True),
                patch.object(sys, "executable", str(fake_exe)),
                patch("converter.shutil.which", side_effect=lambda name: f"/path/{name}"),
            ):
                self.assertEqual(
                    find_ffmpeg_binaries(),
                    ("/path/ffmpeg", "/path/ffprobe"),
                )


if __name__ == "__main__":
    unittest.main()
