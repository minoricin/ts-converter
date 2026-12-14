"""Local MPEG transport stream conversion with FFmpeg and FFprobe."""

from __future__ import annotations

import collections
from dataclasses import dataclass, field
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from typing import Callable, Literal

from i18n import DEFAULT_LANGUAGE, Translator


ConversionMode = Literal["fast", "compatible"]


@dataclass(frozen=True, slots=True)
class OutputFormat:
    name: str
    muxer: str
    video: str
    audio: str
    copy_video: frozenset[str]
    copy_audio: frozenset[str]

    @property
    def suffix(self) -> str:
        return "." + self.name.lower()


_MP4_VIDEO = frozenset({"h264", "hevc", "mpeg4", "av1", "vp9"})
_MP4_AUDIO = frozenset({"aac", "mp3", "ac3", "eac3", "opus"})
FORMATS = {
    fmt.suffix: fmt for fmt in (
        OutputFormat("MP4", "mp4", "H.264", "AAC", _MP4_VIDEO, _MP4_AUDIO),
        OutputFormat(
            "MKV", "matroska", "H.264", "AAC",
            _MP4_VIDEO | {"mpeg1video", "mpeg2video", "vp8", "theora", "vc1"},
            _MP4_AUDIO | {"mp2", "dts", "flac", "vorbis", "truehd", "pcm_s16le"},
        ),
        OutputFormat(
            "AVI", "avi", "MPEG-4 Part 2", "MP3",
            frozenset({"mpeg4", "mjpeg"}), frozenset({"mp3", "mp2", "pcm_s16le"}),
        ),
        OutputFormat(
            "MOV", "mov", "H.264", "AAC",
            frozenset({"h264", "hevc", "prores", "mpeg4", "mjpeg"}),
            frozenset({"aac", "mp3", "ac3", "pcm_s16le", "pcm_s24le"}),
        ),
        OutputFormat(
            "WebM", "webm", "VP9", "Vorbis",
            frozenset({"vp8", "vp9", "av1"}), frozenset({"opus", "vorbis"}),
        ),
    )
}


class FFmpegNotFoundError(RuntimeError):
    """A required FFmpeg executable could not be located."""


@dataclass(slots=True)
class MediaInfo:
    path: Path
    file_size: int
    duration: float | None
    video_codec: str | None
    audio_codec: str | None
    audio_streams: list[str] = field(default_factory=list)
    width: int | None = None
    height: int | None = None
    fps: float | None = None
    has_video: bool = False
    has_audio: bool = False


@dataclass(slots=True)
class ProgressUpdate:
    percent: float | None
    out_time_sec: float | None
    speed: float | None
    eta_sec: float | None
    phase: str


@dataclass(slots=True)
class ConversionResult:
    success: bool
    cancelled: bool
    output_path: Path | None
    elapsed_sec: float
    used_fallback: bool
    mode_description: str
    error_message: str | None = None
    stderr_log: str = ""


def _subprocess_kwargs() -> dict:
    """Keep background subprocesses hidden on Windows."""
    if sys.platform == "win32":
        return {"creationflags": subprocess.CREATE_NO_WINDOW}
    return {}


def find_ffmpeg_binaries(language: str = DEFAULT_LANGUAGE) -> tuple[str, str]:
    """Find the FFmpeg and FFprobe executables."""
    ffmpeg_name = "ffmpeg.exe" if sys.platform == "win32" else "ffmpeg"
    ffprobe_name = "ffprobe.exe" if sys.platform == "win32" else "ffprobe"
    ffmpeg_path: str | None = None
    ffprobe_path: str | None = None

    if getattr(sys, "frozen", False):
        exe_dir = Path(sys.executable).resolve().parent
        bundled_ffmpeg = exe_dir / ffmpeg_name
        bundled_ffprobe = exe_dir / ffprobe_name
        if bundled_ffmpeg.is_file():
            ffmpeg_path = str(bundled_ffmpeg)
        if bundled_ffprobe.is_file():
            ffprobe_path = str(bundled_ffprobe)

    if not ffmpeg_path:
        ffmpeg_path = shutil.which("ffmpeg")
    if not ffprobe_path:
        ffprobe_path = shutil.which("ffprobe")

    candidate_dirs = [
        Path(__file__).resolve().parent,
        Path(r"C:\ffmpeg\bin"),
        Path(r"C:\Program Files\ffmpeg\bin"),
        Path(r"C:\Program Files (x86)\ffmpeg\bin"),
    ]

    if not ffmpeg_path:
        for directory in candidate_dirs:
            candidate = directory / ffmpeg_name
            if candidate.is_file():
                ffmpeg_path = str(candidate)
                break

    if not ffprobe_path:
        for directory in candidate_dirs:
            candidate = directory / ffprobe_name
            if candidate.is_file():
                ffprobe_path = str(candidate)
                break

    if not ffmpeg_path or not ffprobe_path:
        missing = []
        if not ffmpeg_path:
            missing.append("ffmpeg")
        if not ffprobe_path:
            missing.append("ffprobe")
        raise FFmpegNotFoundError(Translator(language)("missing", tools=", ".join(missing)))

    return ffmpeg_path, ffprobe_path


def _parse_duration_value(raw: object) -> float | None:
    if raw is None:
        return None
    text = str(raw).strip()
    if not text or text.upper() == "N/A":
        return None
    try:
        val = float(text)
        return val if val > 0 else None
    except ValueError:
        pass

    # HH:MM:SS(.ms) format, e.g. tags.DURATION
    parts = text.split(":")
    if len(parts) == 3:
        try:
            hours = float(parts[0])
            minutes = float(parts[1])
            seconds = float(parts[2])
            total = hours * 3600.0 + minutes * 60.0 + seconds
            return total if total > 0 else None
        except ValueError:
            return None
    return None


def _parse_fps(raw: object) -> float | None:
    if not raw:
        return None
    text = str(raw).strip()
    if not text or text in {"0/0", "N/A"}:
        return None
    if "/" in text:
        num_s, den_s = text.split("/", 1)
        try:
            num = float(num_s)
            den = float(den_s)
            if den > 0 and num > 0:
                return num / den
        except ValueError:
            return None
    try:
        val = float(text)
        return val if val > 0 else None
    except ValueError:
        return None


def probe_media(input_path: Path | str, ffprobe_path: str | None = None) -> MediaInfo:
    """Read stream details and duration using FFprobe."""
    path = Path(input_path)
    file_size = path.stat().st_size if path.is_file() else 0

    if ffprobe_path is None:
        _, ffprobe_path = find_ffmpeg_binaries()

    cmd = [
        ffprobe_path,
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        "-protocol_whitelist", "file",
        str(path.absolute()),
    ]
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=20,
            **_subprocess_kwargs(),
        )
    except (OSError, subprocess.SubprocessError):
        return MediaInfo(
            path=path,
            file_size=file_size,
            duration=None,
            video_codec=None,
            audio_codec=None,
        )

    if proc.returncode != 0 or not proc.stdout.strip():
        return MediaInfo(
            path=path,
            file_size=file_size,
            duration=None,
            video_codec=None,
            audio_codec=None,
        )

    try:
        data = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return MediaInfo(
            path=path,
            file_size=file_size,
            duration=None,
            video_codec=None,
            audio_codec=None,
        )

    fmt = data.get("format") or {}
    streams = data.get("streams") or []

    duration = _parse_duration_value(fmt.get("duration"))
    stream_durations: list[float] = []

    video_codec: str | None = None
    width: int | None = None
    height: int | None = None
    fps: float | None = None
    has_video = False
    audio_streams: list[str] = []

    for stream in streams:
        codec_type = (stream.get("codec_type") or "").lower()
        codec_name = (stream.get("codec_name") or "").lower() or None

        s_dur = _parse_duration_value(stream.get("duration"))
        if s_dur is None:
            tags = stream.get("tags") or {}
            s_dur = _parse_duration_value(tags.get("DURATION"))
        if s_dur is not None:
            stream_durations.append(s_dur)

        if codec_type == "video" and not has_video:
            has_video = True
            video_codec = codec_name
            w = stream.get("width")
            h = stream.get("height")
            width = int(w) if isinstance(w, (int, float)) and w > 0 else None
            height = int(h) if isinstance(h, (int, float)) and h > 0 else None
            fps = _parse_fps(stream.get("avg_frame_rate")) or _parse_fps(stream.get("r_frame_rate"))
        elif codec_type == "audio":
            audio_streams.append(codec_name or "unknown")

    if duration is None and stream_durations:
        duration = max(stream_durations)

    return MediaInfo(
        path=path,
        file_size=file_size,
        duration=duration,
        video_codec=video_codec,
        audio_codec=audio_streams[0] if audio_streams else None,
        audio_streams=audio_streams,
        width=width,
        height=height,
        fps=fps,
        has_video=has_video,
        has_audio=bool(audio_streams),
    )


def _video_options(fmt: OutputFormat) -> list[str]:
    # Pad odd dimensions by at most one pixel for 4:2:0 encoders.
    options = ["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2", "-pix_fmt", "yuv420p"]
    if fmt.muxer == "avi":
        options += ["-c:v", "mpeg4", "-q:v", "3", "-vtag", "XVID"]
    elif fmt.muxer == "webm":
        options += [
            "-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "32",
            "-deadline", "good", "-cpu-used", "4", "-row-mt", "1",
        ]
    else:
        options += ["-c:v", "libx264", "-preset", "fast", "-crf", "20"]
    return options


def _audio_options(fmt: OutputFormat, index: int) -> list[str]:
    stream = f"a:{index}"
    if fmt.muxer == "avi":
        return [f"-c:{stream}", "libmp3lame", f"-b:{stream}", "192k", f"-ac:{stream}", "2"]
    if fmt.muxer == "webm":
        return [f"-c:{stream}", "libvorbis", f"-q:{stream}", "5"]
    return [f"-c:{stream}", "aac", f"-b:{stream}", "192k"]


def build_ffmpeg_command(
    ffmpeg_path: str,
    input_path: Path,
    temp_output_path: Path,
    mode: ConversionMode,
    media_info: MediaInfo,
    language: str = DEFAULT_LANGUAGE,
) -> tuple[list[str], str]:
    """Map the first video stream and all audio tracks to the chosen container."""
    tr = Translator(language)
    fmt = FORMATS[temp_output_path.suffix.lower()]
    cmd = [
        ffmpeg_path, "-hide_banner", "-nostdin", "-y",
        "-fflags", "+genpts+discardcorrupt", "-err_detect", "ignore_err",
        "-protocol_whitelist", "file", "-i", str(input_path.absolute()),
        "-map", "0:v:0?", "-map", "0:a?", "-sn", "-dn",
    ]
    descriptions = []
    if media_info.has_video:
        if mode == "fast" and media_info.video_codec in fmt.copy_video:
            cmd += ["-c:v", "copy"]
            if media_info.video_codec == "hevc" and fmt.muxer in {"mp4", "mov"}:
                cmd += ["-tag:v", "hvc1"]
            codec = tr("copy")
        else:
            cmd += _video_options(fmt)
            codec = fmt.video
        descriptions.append(tr("video", value=codec))

    for index, audio_codec in enumerate(media_info.audio_streams):
        if mode == "fast" and audio_codec in fmt.copy_audio:
            cmd += [f"-c:a:{index}", "copy"]
            if audio_codec == "aac" and fmt.muxer in {"mp4", "mov", "matroska"}:
                cmd += [f"-bsf:a:{index}", "aac_adtstoasc"]
            codec = tr("copy")
        else:
            cmd += _audio_options(fmt, index)
            codec = fmt.audio
        descriptions.append(tr("audio", value=codec))

    if fmt.muxer in {"mp4", "mov"}:
        cmd += ["-movflags", "+faststart"]
    cmd += [
        "-avoid_negative_ts", "make_zero", "-max_muxing_queue_size", "1024",
        "-progress", "pipe:1", "-nostats", "-f", fmt.muxer, str(temp_output_path),
    ]
    description = f"{tr(mode)} · {fmt.name} ({', '.join(descriptions)})"
    return cmd, description


class TSConverter:
    """Run one conversion at a time and report progress to the caller."""

    def __init__(self, language: str = DEFAULT_LANGUAGE) -> None:
        self.tr = Translator(language)
        self._lock = threading.Lock()
        self._cancel_event = threading.Event()
        self._active_proc: subprocess.Popen[str] | None = None

    def cancel(self) -> None:
        """Request cancellation and interrupt a running FFmpeg process."""
        self._cancel_event.set()
        with self._lock:
            proc = self._active_proc
        if proc is not None and proc.poll() is None:
            try:
                proc.terminate()
            except OSError:
                pass

    def _run_ffmpeg_once(
        self,
        cmd: list[str],
        duration: float | None,
        phase: str,
        progress_callback: Callable[[ProgressUpdate], None] | None,
        log_callback: Callable[[str], None] | None,
    ) -> tuple[int, str]:
        stderr_lines: collections.deque[str] = collections.deque(maxlen=250)

        if self._cancel_event.is_set():
            return -1, ""
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            stdin=subprocess.DEVNULL,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
            **_subprocess_kwargs(),
        )
        with self._lock:
            self._active_proc = proc
        if self._cancel_event.is_set():
            self.cancel()

        def _read_stderr() -> None:
            assert proc.stderr is not None
            try:
                for line in proc.stderr:
                    stripped = line.rstrip("\r\n")
                    if stripped:
                        stderr_lines.append(stripped)
                        if log_callback is not None:
                            log_callback(stripped)
            except ValueError:
                pass

        stderr_thread = threading.Thread(target=_read_stderr, daemon=True)
        stderr_thread.start()

        out_time_us: int | None = None
        speed: float | None = None

        try:
            assert proc.stdout is not None
            for raw_line in proc.stdout:
                if self._cancel_event.is_set():
                    break

                line = raw_line.strip()
                if "=" not in line:
                    continue
                key, value = line.split("=", 1)

                if key == "out_time_us":
                    if value != "N/A":
                        try:
                            val = int(value)
                            if val >= 0:
                                out_time_us = val
                        except ValueError:
                            pass
                elif key == "out_time_ms" and out_time_us is None:
                    # FFmpeg also reports out_time_ms in microseconds.
                    if value != "N/A":
                        try:
                            val = int(value)
                            if val >= 0:
                                out_time_us = val
                        except ValueError:
                            pass
                elif key == "speed":
                    cleaned = value.strip().rstrip("xX")
                    if cleaned and cleaned != "N/A":
                        try:
                            spd = float(cleaned)
                            if spd > 0:
                                speed = spd
                        except ValueError:
                            pass
                elif key == "progress":
                    out_time_sec = (out_time_us / 1_000_000.0) if out_time_us is not None else None
                    percent: float | None = None
                    eta_sec: float | None = None

                    if value == "end":
                        percent = 100.0 if duration else None
                        eta_sec = 0.0 if duration else None
                    elif duration and duration > 0 and out_time_sec is not None:
                        percent = max(0.0, min(99.9, (out_time_sec / duration) * 100.0))
                        if speed and speed > 0:
                            remaining = max(0.0, duration - out_time_sec)
                            eta_sec = remaining / speed

                    if progress_callback is not None:
                        progress_callback(
                            ProgressUpdate(
                                percent=percent,
                                out_time_sec=out_time_sec,
                                speed=speed,
                                eta_sec=eta_sec,
                                phase=phase,
                            )
                        )
                    out_time_us = None
        finally:
            if self._cancel_event.is_set() and proc.poll() is None:
                try:
                    proc.terminate()
                    proc.wait(timeout=2.0)
                except subprocess.TimeoutExpired:
                    try:
                        proc.kill()
                    except OSError:
                        pass
                except OSError:
                    pass

            returncode = proc.wait()
            stderr_thread.join(timeout=2.0)
            for stream in (proc.stdout, proc.stderr):
                if stream is not None:
                    try:
                        stream.close()
                    except OSError:
                        pass
            with self._lock:
                if self._active_proc is proc:
                    self._active_proc = None

        return returncode, "\n".join(stderr_lines)

    def convert(
        self,
        input_path: Path | str,
        output_path: Path | str,
        mode: ConversionMode = "fast",
        media_info: MediaInfo | None = None,
        progress_callback: Callable[[ProgressUpdate], None] | None = None,
        log_callback: Callable[[str], None] | None = None,
    ) -> ConversionResult:
        """Stage output beside its destination, then replace it after validation."""
        start_time = time.monotonic()
        src, dst = Path(input_path), Path(output_path)
        tr = self.tr
        used_fallback = False
        mode_description = ""
        diagnostics: list[str] = []
        temp_path: Path | None = None

        def result(error: str | None = None, *, cancelled: bool = False) -> ConversionResult:
            success = error is None and not cancelled
            return ConversionResult(
                success=success,
                cancelled=cancelled,
                output_path=dst if success else None,
                elapsed_sec=time.monotonic() - start_time,
                used_fallback=used_fallback,
                mode_description=mode_description,
                error_message=tr("cancelled") if cancelled else error,
                stderr_log="\n".join(diagnostics),
            )

        try:
            if not dst.suffix:
                dst = dst.with_suffix(".mp4")
            if dst.suffix.lower() not in FORMATS:
                return result(tr("bad_format", suffix=dst.suffix))
            if not src.is_file():
                return result(tr("missing_input", path=src))
            if src.resolve() == dst.resolve() or (dst.exists() and src.samefile(dst)):
                return result(tr("same_file"))
            if self._cancel_event.is_set():
                return result(cancelled=True)

            ffmpeg, ffprobe = find_ffmpeg_binaries(tr.language)
            if (
                media_info is None
                or media_info.path != src
                or not (media_info.has_video or media_info.has_audio)
                or media_info.file_size != src.stat().st_size
            ):
                media_info = probe_media(src, ffprobe)
            if self._cancel_event.is_set():
                return result(cancelled=True)
            if not (media_info.has_video or media_info.has_audio):
                return result(tr("no_streams"))

            dst.parent.mkdir(parents=True, exist_ok=True)
            fd, temp_name = tempfile.mkstemp(
                dir=dst.parent, prefix=".ts-converter-", suffix=dst.suffix.lower()
            )
            temp_path = Path(temp_name)
            os.close(fd)
            attempts: tuple[ConversionMode, ...] = (
                ("fast", "compatible") if mode == "fast" else ("compatible",)
            )
            for attempt, current_mode in enumerate(attempts):
                used_fallback = attempt > 0
                if self._cancel_event.is_set():
                    return result(cancelled=True)
                if used_fallback:
                    if log_callback:
                        log_callback(tr("retrying"))
                    if progress_callback:
                        progress_callback(ProgressUpdate(0.0, 0.0, None, None, tr("retrying")))
                cmd, mode_description = build_ffmpeg_command(
                    ffmpeg, src, temp_path, current_mode, media_info, tr.language
                )
                if log_callback:
                    log_callback(f"{tr('command')} ({mode_description})\n{subprocess.list2cmdline(cmd)}")
                returncode, stderr = self._run_ffmpeg_once(
                    cmd, media_info.duration,
                    tr("converting" if current_mode == "fast" else "encoding"),
                    progress_callback, log_callback,
                )
                diagnostics.append(stderr)
                if self._cancel_event.is_set():
                    return result(cancelled=True)
                if returncode:
                    detail = "\n".join(stderr.splitlines()[-4:]) or tr("exit_code", code=returncode)
                    error = f"{tr('error')}\n{detail}"
                else:
                    output = probe_media(temp_path, ffprobe)
                    if self._cancel_event.is_set():
                        return result(cancelled=True)
                    if (
                        output.file_size > 0
                        and output.has_video == media_info.has_video
                        and len(output.audio_streams) == len(media_info.audio_streams)
                    ):
                        os.replace(temp_path, dst)
                        return result()
                    error = tr("invalid_output")
                if current_mode != "fast":
                    return result(error)
            raise AssertionError("No conversion attempt was made")
        except FFmpegNotFoundError as exc:
            return result(str(exc))
        except OSError as exc:
            return result(tr("io_error", detail=exc))
        finally:
            self._cancel_event.clear()
            if temp_path is not None:
                try:
                    temp_path.unlink(missing_ok=True)
                except OSError as exc:
                    if log_callback:
                        log_callback(tr("io_error", detail=exc))


def format_duration(seconds: float | None) -> str:
    """Format a duration as HH:MM:SS or MM:SS."""
    if seconds is None or seconds < 0:
        return "--:--"
    total = int(round(seconds))
    hours, rem = divmod(total, 3600)
    minutes, secs = divmod(rem, 60)
    if hours > 0:
        return f"{hours:02d}:{minutes:02d}:{secs:02d}"
    return f"{minutes:02d}:{secs:02d}"


def format_size(num_bytes: int | None) -> str:
    """Format a file size in human-readable units."""
    if num_bytes is None or num_bytes < 0:
        return "-"
    size = float(num_bytes)
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if size < 1024.0 or unit == "TB":
            if unit == "B":
                return f"{int(size)} B"
            return f"{size:.1f} {unit}"
        size /= 1024.0
    return f"{num_bytes} B"
