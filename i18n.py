"""English and Turkish messages shared by the desktop UI and converter."""

from __future__ import annotations

import os
from pathlib import Path
import sys


LANGUAGES = {"en": "English", "tr": "Türkçe"}
DEFAULT_LANGUAGE = "en"

# Each pair is (English, Turkish). Keep file paths and FFmpeg diagnostics intact.
MESSAGES = {
    "subtitle": (
        "Save TS recordings as MP4, MKV, AVI, MOV or WebM.",
        "TS kayıtlarını MP4, MKV, AVI, MOV veya WebM olarak kaydedin.",
    ),
    "language": ("Language", "Dil"),
    "tools_ready": ("● FFmpeg ready", "● FFmpeg hazır"),
    "tools_missing": ("● FFmpeg missing", "● FFmpeg bulunamadı"),
    "tools_error": ("FFmpeg unavailable", "FFmpeg kullanılamıyor"),
    "missing": (
        "Could not find {tools}. Install FFmpeg and add its bin folder to PATH.",
        "{tools} bulunamadı. FFmpeg'i kurun ve bin klasörünü PATH'e ekleyin.",
    ),
    "input": ("1. Source recording", "1. Kaynak video"),
    "input_hint": ("Choose a .ts, .m2ts or .mts file", "Bir .ts, .m2ts veya .mts dosyası seçin"),
    "browse": ("Choose video…", "Video seç…"),
    "input_dialog": ("Choose a recording", "Kaynak videoyu seçin"),
    "input_type": ("MPEG-TS recordings", "MPEG-TS kayıtları"),
    "all_files": ("All files", "Tüm dosyalar"),
    "meta_hint": ("Video and audio details will appear here.", "Video ve ses bilgileri burada görünecek."),
    "reading": ("Reading file details…", "Dosya bilgileri okunuyor…"),
    "probe_error": ("Could not read file details.", "Dosya bilgileri okunamadı."),
    "duration": ("Duration {value}", "Süre {value}"),
    "video": ("Video {value}", "Video {value}"),
    "audio": ("Audio {value}", "Ses {value}"),
    "no_audio": ("No audio", "Ses yok"),
    "size": ("Size {value}", "Boyut {value}"),
    "output": ("2. Output format and location", "2. Çıkış biçimi ve kayıt yeri"),
    "output_hint": ("Choose where to save the video", "Kaydedilecek konumu seçin"),
    "save": ("Save as…", "Farklı kaydet…"),
    "output_dialog": ("Save {fmt} video", "{fmt} videosunu kaydet"),
    "output_type": ("{fmt} video", "{fmt} videosu"),
    "default_filename": ("output", "cikti"),
    "invalid_target": ("Invalid destination", "Geçersiz kayıt yeri"),
    "same_file": ("Choose a different file for the output.", "Giriş ve çıkış dosyası aynı olamaz."),
    "overwrite_title": ("Replace file?", "Dosya değiştirilsin mi?"),
    "overwrite": ("{path} already exists. Replace it?", "{path} zaten var. Üzerine yazılsın mı?"),
    "mode": ("3. Conversion mode", "3. Dönüştürme modu"),
    "fast": ("Fast", "Hızlı"),
    "fast_hint": (
        "Copy streams that work with {fmt} and convert the rest.",
        "{fmt} ile uyumlu akışları kopyala, yalnızca uyumsuz olanları dönüştür.",
    ),
    "compatible": ("Re-encode", "Yeniden kodla"),
    "compat_hint": (
        "Encode video as {video} and audio as {audio}. This can take longer.",
        "Videoyu {video}, sesi {audio} olarak kodla. Bu işlem daha uzun sürebilir.",
    ),
    "convert": ("Convert to {fmt}", "{fmt} biçimine çevir"),
    "cancel": ("Cancel", "İptal et"),
    "folder": ("Show in folder", "Klasörde göster"),
    "open": ("Open video", "Videoyu aç"),
    "show_log": ("▸ Show log", "▸ Günlüğü göster"),
    "hide_log": ("▾ Hide log", "▾ Günlüğü gizle"),
    "ready": ("Ready", "Hazır"),
    "starting": ("Starting conversion…", "Dönüştürme başlatılıyor…"),
    "converting": ("Converting…", "Dönüştürülüyor…"),
    "encoding": ("Re-encoding…", "Yeniden kodlanıyor…"),
    "retrying": ("Retrying with re-encoding…", "Yeniden kodlama ile tekrar deneniyor…"),
    "cancelling": ("Cancelling…", "İptal ediliyor…"),
    "cancelled": ("Conversion cancelled.", "Dönüştürme iptal edildi."),
    "percent": ("{value:.0f}%", "%{value:.0f}"),
    "processed": ("Processed {value}", "İşlenen {value}"),
    "speed": ("Speed {value:.1f}×", "Hız {value:.1f}×"),
    "remaining": ("{value} left", "Kalan {value}"),
    "done": ("Completed in {seconds:.1f} s", "{seconds:.1f} sn içinde tamamlandı"),
    "retried": (" (re-encoded)", " (yeniden kodlandı)"),
    "saved": ("Saved {path}", "{path} kaydedildi"),
    "error": ("Conversion failed", "Dönüştürme başarısız oldu"),
    "open_error": ("Could not open the file or folder.", "Dosya veya klasör açılamadı."),
    "close_title": ("Conversion in progress", "Dönüştürme sürüyor"),
    "close_prompt": ("Cancel the conversion and quit?", "Dönüştürmeyi iptal edip çıkmak istiyor musunuz?"),
    "prefs_error": ("Could not save the language preference.", "Dil tercihi kaydedilemedi."),
    "missing_input": ("Input file not found — {path}", "Giriş dosyası bulunamadı — {path}"),
    "bad_format": ("Unsupported output format — {suffix}", "Desteklenmeyen çıkış biçimi — {suffix}"),
    "no_streams": (
        "No readable video or audio streams were found. Check the recording.",
        "Okunabilir video veya ses akışı bulunamadı. Kaydı kontrol edin.",
    ),
    "copy": ("copy", "kopyala"),
    "command": ("Command", "Komut"),
    "exit_code": ("FFmpeg exited with code {code}.", "FFmpeg hata kodu {code}."),
    "invalid_output": (
        "The output is empty or missing an expected stream.",
        "Çıkış dosyası boş veya beklenen akışlardan biri eksik.",
    ),
    "io_error": ("File operation failed — {detail}", "Dosya işlemi başarısız oldu — {detail}"),
}


class Translator:
    def __init__(self, language: str = DEFAULT_LANGUAGE) -> None:
        self.language = language if language in LANGUAGES else DEFAULT_LANGUAGE

    def __call__(self, key: str, **values: object) -> str:
        english, turkish = MESSAGES[key]
        return (turkish if self.language == "tr" else english).format(**values)


def preference_path() -> Path:
    if sys.platform == "win32":
        base = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
    else:
        base = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    return base / "ts-converter" / "language.txt"


def load_language(path: Path) -> str:
    try:
        code = path.read_text(encoding="utf-8").strip()
    except (OSError, UnicodeError):
        return DEFAULT_LANGUAGE
    return code if code in LANGUAGES else DEFAULT_LANGUAGE


def save_language(path: Path, language: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(language + "\n", encoding="utf-8")
