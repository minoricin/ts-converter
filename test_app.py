"""End-to-end Tkinter tests with real FFmpeg and scripted file selections."""

from pathlib import Path
from string import Formatter
import gc
import tempfile
import threading
import time
import tkinter as tk
import unittest
from unittest.mock import patch

from app import TSConverterApp
from converter import FORMATS, FFmpegNotFoundError, ProgressUpdate, probe_media
from i18n import LANGUAGES, MESSAGES, Translator, load_language
from test_converter import _generate_ts


class TestLanguage(unittest.TestCase):
    def test_messages_have_matching_placeholders(self):
        for key, pair in MESSAGES.items():
            with self.subTest(key=key):
                fields = [
                    {field for _, field, _, _ in Formatter().parse(text) if field}
                    for text in pair
                ]
                self.assertEqual(fields[0], fields[1])
                self.assertTrue(all(text.strip() for text in pair))

    def test_invalid_preference_falls_back_to_english(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "language.txt"
            for value in (b"unknown", b"\xff", b""):
                path.write_bytes(value)
                self.assertEqual(load_language(path), "en")


class TestDesktop(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.directory = Path(folder.name)
        self.settings = self.directory / "config" / "language.txt"
        self.root = tk.Tk()
        self.root.withdraw()
        self.app = TSConverterApp(self.root, settings_path=self.settings)
        self.addCleanup(self.close_app)
        self.root.update()

    def close_app(self):
        if self.app._is_converting:
            self.app.cancel_conversion()
            self.wait_until(lambda: not self.app._is_converting)
        for thread in threading.enumerate():
            if thread is not threading.main_thread() and thread.daemon:
                thread.join(timeout=30)
        self.app._on_close()
        gc.collect()

    def wait_until(self, condition):
        deadline = time.monotonic() + 30
        while not condition():
            if time.monotonic() >= deadline:
                self.fail(f"GUI timeout. Last status was {self.app.status_var.get()}")
            self.root.update()
            time.sleep(0.01)

    def choose(self, box, name):
        box.set(name)
        box.event_generate("<<ComboboxSelected>>")
        self.root.update()

    def choose_recording(self):
        src = self.directory / "Çekim 01.ts"
        _generate_ts(src, duration=1)
        with patch("app.filedialog.askopenfilename", return_value=str(src)):
            self.app.select_input_btn.invoke()
        self.wait_until(lambda: self.app.media_info is not None)
        self.assertTrue(self.app.media_info.has_audio)
        return src

    def test_switch_language_preserves_paths_mode_and_progress(self):
        app = self.app
        self.assertEqual(app.tr.language, "en")
        self.assertEqual(str(app.convert_btn["text"]), "Convert to MP4")
        self.assertTrue(app.ffmpeg_ready)
        self.assertEqual(app.mode_var.get(), "fast")
        self.assertEqual(str(app.cancel_btn["state"]), "disabled")
        src = self.choose_recording()
        dst = self.directory / "new.mp4"
        with patch("app.filedialog.asksaveasfilename", return_value=str(dst)):
            app.select_output_btn.invoke()
        app.compat_radio.invoke()
        self.choose(app.format_box, "MKV")
        self.choose(app.language_box, "Türkçe")
        self.assertEqual(load_language(self.settings), "tr")
        self.assertEqual(app.input_path, src)
        self.assertEqual(app.output_path, dst.with_suffix(".mkv"))
        self.assertEqual(app.mode_var.get(), "compatible")
        self.assertIn("Süre", app.meta_var.get())
        self.assertIn("çevir", app.convert_btn["text"])
        app._set_busy_state(True)
        app._handle_progress(ProgressUpdate(45, 1.5, 2.5, 0.7, app.tr("encoding")))
        self.assertIn("%45", app.stats_var.get())
        self.assertIn("Kalan", app.stats_var.get())
        app._set_busy_state(False)
        self.choose(app.language_box, "English")
        self.assertEqual(load_language(self.settings), "en")
        self.assertIn("Duration", app.meta_var.get())
        self.assertEqual(str(app.convert_btn["text"]), "Convert to MKV")

    def test_convert_every_format_using_widgets(self):
        app = self.app
        src = self.choose_recording()
        with patch("app.messagebox.showerror") as error:
            for index, (suffix, fmt) in enumerate(FORMATS.items()):
                with self.subTest(format=fmt.name):
                    self.choose(app.format_box, fmt.name)
                    self.choose(app.language_box, "Türkçe" if index % 2 else "English")
                    self.assertIn(fmt.name, app.convert_btn["text"])
                    dst = self.directory / ("çıktı" + suffix)
                    with patch("app.filedialog.asksaveasfilename", return_value=str(dst)) as save:
                        app.select_output_btn.invoke()
                    self.assertEqual(save.call_args.kwargs["defaultextension"], suffix)
                    self.assertEqual(save.call_args.kwargs["initialfile"].split(".")[-1], suffix[1:])
                    app.convert_btn.invoke()
                    self.assertTrue(app._is_converting)
                    self.assertEqual(str(app.language_box["state"]), "disabled")
                    self.assertEqual(str(app.format_box["state"]), "disabled")
                    self.wait_until(lambda: not app._is_converting)
                    error.assert_not_called()
                    self.assertEqual(app.last_output_path, dst)
                    self.assertEqual(app.input_path, src)
                    self.assertEqual(float(app.progress_bar["value"]), 100)
                    self.assertEqual(str(app.open_video_btn["state"]), "normal")
                    self.assertEqual(str(app.show_folder_btn["state"]), "normal")
                    self.assertEqual(str(app.format_box["state"]), "readonly")
                    self.assertTrue(probe_media(dst).has_video)
            self.choose(app.language_box, "Türkçe")
            self.assertIn("tamamlandı", app.status_var.get())
            self.assertEqual(app.last_output_path, dst)
            self.assertIn(str(dst), app.log_text.get("1.0", "end"))

    def test_declined_overwrite_after_format_change(self):
        app = self.app
        self.choose_recording()
        dst = self.directory / "original.avi"
        dst.write_bytes(b"preserve")
        with patch("app.filedialog.asksaveasfilename", return_value=str(dst.with_suffix(".mp4"))):
            app.select_output_btn.invoke()
        self.choose(app.format_box, "AVI")
        with patch("app.messagebox.askyesno", return_value=False) as prompt:
            app.convert_btn.invoke()
        prompt.assert_called_once()
        self.assertFalse(app._is_converting)
        self.assertEqual(dst.read_bytes(), b"preserve")

    def test_cancel_from_gui_leaves_no_output(self):
        app = self.app
        self.choose_recording()
        self.choose(app.format_box, "WebM")
        dst = self.directory / "video.webm"
        with (
            patch("app.filedialog.asksaveasfilename", return_value=str(dst)),
            patch("app.messagebox.showerror") as error,
        ):
            app.convert_btn.invoke()
            app.cancel_btn.invoke()
            self.wait_until(lambda: not app._is_converting)
            error.assert_not_called()
        self.assertEqual(app.status_var.get(), "Conversion cancelled.")
        self.assertEqual(str(app.cancel_btn["state"]), "disabled")
        self.assertEqual(str(app.convert_btn["state"]), "normal")
        self.assertFalse(dst.exists())
        self.assertFalse(list(self.directory.glob(".ts-converter-*")))

    def test_missing_ffmpeg_is_localized(self):
        app = self.app

        def unavailable(language):
            raise FFmpegNotFoundError(Translator(language)("missing", tools="ffprobe"))

        with patch("app.find_ffmpeg_binaries", side_effect=unavailable):
            for code in LANGUAGES:
                self.choose(app.language_box, LANGUAGES[code])
                self.assertFalse(app.ffmpeg_ready)
                with patch("app.messagebox.showerror") as dialog:
                    app.convert_btn.invoke()
                dialog.assert_called_once_with(
                    app.tr("tools_error"), app.tr("missing", tools="ffprobe"), parent=self.root
                )

    def test_worker_exception_restores_controls(self):
        app = self.app
        self.choose_recording()
        dst = self.directory / "video.mp4"
        with (
            patch("app.filedialog.asksaveasfilename", return_value=str(dst)),
            patch("app.TSConverter.convert", side_effect=RuntimeError("test error")),
            patch("app.messagebox.showerror") as error,
        ):
            app.convert_btn.invoke()
            self.wait_until(lambda: not app._is_converting)
            error.assert_called_once()
        self.assertEqual(str(app.convert_btn["state"]), "normal")
        self.assertTrue(app._log_visible)
        self.assertIn("test error", app.log_text.get("1.0", "end"))


if __name__ == "__main__":
    unittest.main()
