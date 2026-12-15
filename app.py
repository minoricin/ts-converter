"""Tkinter desktop interface for TS Converter."""

from __future__ import annotations

import ctypes
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading
import tkinter as tk
from tkinter import filedialog, messagebox, scrolledtext, ttk

from converter import (
    FORMATS,
    ConversionMode,
    ConversionResult,
    FFmpegNotFoundError,
    MediaInfo,
    OutputFormat,
    ProgressUpdate,
    TSConverter,
    find_ffmpeg_binaries,
    format_duration,
    format_size,
    probe_media,
)
from i18n import LANGUAGES, Translator, load_language, preference_path, save_language


BG = "#f4f4f5"
SURFACE = "#ffffff"
BORDER = "#e4e4e7"
TEXT = "#09090b"
MUTED = "#71717a"
HOVER = "#f4f4f5"
PRIMARY = "#18181b"
PRIMARY_HOVER = "#2f2f33"
PRIMARY_FG = "#fafafa"
DISABLED = "#a1a1aa"
OK = "#15803d"
ERROR = "#b91c1c"

FONT = "Segoe UI"
LOG_FONT = ("Consolas", 8)


def _enable_high_dpi() -> None:
    if sys.platform == "win32":
        try:
            ctypes.windll.shcore.SetProcessDpiAwareness(1)
        except Exception:
            pass




class Card(tk.Frame):
    """Bordered white panel; widgets go into `body`."""

    def __init__(self, parent: tk.Widget, *, pad: int = 14) -> None:
        super().__init__(
            parent, bg=SURFACE, highlightbackground=BORDER, highlightthickness=1,
            padx=pad, pady=pad,
        )
        self.body = self


class TSConverterApp:
    """Desktop interface for TS Converter."""

    def __init__(self, root: tk.Tk | None = None, *, settings_path: Path | None = None) -> None:
        self.root = root if root is not None else tk.Tk()
        self.root.title("TS Converter")
        self.root.configure(bg=BG)
        self.settings_path = settings_path or preference_path()
        self.tr = Translator(load_language(self.settings_path))

        self._queue: queue.Queue[tuple[str, object]] = queue.Queue()
        self._converter = TSConverter(self.tr.language)
        self._worker_thread: threading.Thread | None = None
        self._probe_seq = 0
        self._is_converting = False
        self._is_indeterminate = False
        self._log_visible = False
        self._closing = False
        self._last_result: ConversionResult | None = None
        self._labels: dict[str, tk.StringVar] = {}

        self.input_path: Path | None = None
        self.output_path: Path | None = None
        self.last_output_path: Path | None = None
        self.media_info: MediaInfo | None = None
        self.ffmpeg_ready = False
        self.ffmpeg_error: str | None = None

        self.input_var = tk.StringVar(self.root)
        self.output_var = tk.StringVar(self.root)
        self.meta_var = tk.StringVar(self.root)
        self.mode_var = tk.StringVar(self.root, "fast")
        self.format_var = tk.StringVar(self.root, "MP4")
        self.language_var = tk.StringVar(self.root, LANGUAGES[self.tr.language])
        self.status_var = tk.StringVar(self.root)
        self.stats_var = tk.StringVar(self.root)

        self._scale = self.root.winfo_fpixels("1i") / 96
        self._setup_styles()
        self._build_ui()
        self._refresh_language()
        self.root.update_idletasks()
        width = max(round(660 * self._scale), self.root.winfo_reqwidth() + 4)
        height = self.root.winfo_reqheight()
        self.root.minsize(width, min(height, self.root.winfo_screenheight() - 100))
        self._center_window(width, height)
        self.root.protocol("WM_DELETE_WINDOW", self._on_close)
        self._after_id = self.root.after(50, self._poll_queue)

    @property
    def output_format(self) -> OutputFormat:
        return FORMATS["." + self.format_var.get().lower()]

    def _label(self, key: str) -> tk.StringVar:
        if key not in self._labels:
            self._labels[key] = tk.StringVar(self.root)
        return self._labels[key]

    def _change_language(self, _event: tk.Event | None = None) -> None:
        if self._is_converting:
            return
        code = next(key for key, name in LANGUAGES.items() if name == self.language_var.get())
        self.tr = Translator(code)
        self._refresh_language()
        try:
            save_language(self.settings_path, code)
        except OSError:
            self._append_log(self.tr("prefs_error"))

    def _refresh_language(self) -> None:
        for key, variable in self._labels.items():
            if key != "convert":
                variable.set(self.tr(key))
        self._update_format_labels()
        if self.input_path and self.media_info is None:
            self.meta_var.set(self.tr("reading"))
        elif self.media_info is not None:
            self._update_media_label(self.media_info)
        else:
            self.meta_var.set(self.tr("meta_hint"))
        if not self.input_path:
            self.input_var.set(self.tr("input_hint"))
        if not self.output_path:
            self.output_var.set(self.tr("output_hint"))
        self._check_ffmpeg()
        self.ffmpeg_badge.configure(
            text=self.tr("tools_ready" if self.ffmpeg_ready else "tools_missing"),
            fg=MUTED if self.ffmpeg_ready else ERROR,
        )
        if self.ffmpeg_error:
            self._append_log(self.ffmpeg_error)
        self._render_status()

    def _update_format_labels(self) -> None:
        self._label("convert").set(self.tr("convert", fmt=self.output_format.name))

    def _change_format(self, _event: tk.Event | None = None) -> None:
        if self._is_converting:
            return
        self._update_format_labels()
        if self.output_path is not None:
            self.output_path = self.output_path.with_suffix(self.output_format.suffix)
            self.output_var.set(str(self.output_path))
        self._reset_result()

    def _reset_result(self) -> None:
        self._last_result = None
        self.last_output_path = None
        self._set_progress(0.0, indeterminate=False)
        self._render_status()

    def _center_window(self, width: int, height: int) -> None:
        self.root.update_idletasks()
        screen_w = self.root.winfo_screenwidth()
        screen_h = self.root.winfo_screenheight()
        height = min(height, screen_h - 100)
        width = min(width, screen_w)
        x = max(0, (screen_w - width) // 2)
        y = max(0, (screen_h - height) // 2)
        self.root.geometry(f"{width}x{height}+{x}+{y}")

    def _setup_styles(self) -> None:
        style = ttk.Style(self.root)
        try:
            style.theme_use("clam")
        except tk.TclError:
            pass

        style.configure(
            "TEntry", fieldbackground=SURFACE, foreground=TEXT, insertcolor=TEXT,
            bordercolor=BORDER, lightcolor=BORDER, darkcolor=BORDER, padding=(7, 5),
        )
        style.map(
            "TEntry",
            fieldbackground=[("disabled", BG), ("readonly", SURFACE)],
            foreground=[("disabled", MUTED), ("readonly", TEXT)],
            bordercolor=[("focus", MUTED)],
        )
        style.configure(
            "TCombobox", fieldbackground=SURFACE, background=SURFACE, foreground=TEXT,
            arrowcolor=MUTED, bordercolor=BORDER, lightcolor=BORDER, darkcolor=BORDER,
            padding=(7, 4),
        )
        style.map(
            "TCombobox",
            fieldbackground=[("readonly", SURFACE), ("disabled", BG)],
            foreground=[("disabled", MUTED), ("readonly", TEXT)],
            background=[("active", HOVER), ("!active", SURFACE)],
            arrowcolor=[("disabled", DISABLED)],
            selectbackground=[("readonly", SURFACE)],
            selectforeground=[("readonly", TEXT)],
        )
        self.root.option_add("*TCombobox*Listbox.background", SURFACE)
        self.root.option_add("*TCombobox*Listbox.foreground", TEXT)
        self.root.option_add("*TCombobox*Listbox.selectBackground", HOVER)
        self.root.option_add("*TCombobox*Listbox.selectForeground", TEXT)
        self.root.option_add("*TCombobox*Listbox.font", (FONT, 9))
        style.configure(
            "TRadiobutton", background=SURFACE, foreground=TEXT, font=(FONT, 9), focuscolor=SURFACE,
        )
        style.map(
            "TRadiobutton",
            background=[("active", SURFACE)],
            foreground=[("disabled", DISABLED)],
            indicatorcolor=[("selected", PRIMARY), ("!selected", SURFACE)],
        )
        style.configure(
            "TProgressbar", troughcolor=BORDER, background=PRIMARY,
            bordercolor=BG, lightcolor=PRIMARY, darkcolor=PRIMARY, thickness=6,
        )

    def _check_ffmpeg(self) -> None:
        try:
            find_ffmpeg_binaries(self.tr.language)
            self.ffmpeg_ready = True
            self.ffmpeg_error = None
        except FFmpegNotFoundError as exc:
            self.ffmpeg_ready = False
            self.ffmpeg_error = str(exc)

    def _make_button(
        self, parent: tk.Widget, text: str, command, *, primary: bool = False,
    ) -> tk.Button:
        bg, fg, hover = (PRIMARY, PRIMARY_FG, PRIMARY_HOVER) if primary else (SURFACE, TEXT, HOVER)
        btn = tk.Button(
            parent,
            textvariable=self._label(text),
            command=command,
            bg=bg,
            fg=fg,
            activebackground=hover,
            activeforeground=fg,
            disabledforeground=DISABLED,
            relief="flat",
            bd=0,
            cursor="hand2",
            highlightthickness=0 if primary else 1,
            highlightbackground=BORDER,
            highlightcolor=BORDER,
            font=(FONT, 9),
            padx=12,
            pady=5,
        )

        def _on_enter(_e: tk.Event) -> None:
            if str(btn["state"]) != "disabled":
                btn.configure(bg=hover)

        def _on_leave(_e: tk.Event) -> None:
            if str(btn["state"]) != "disabled":
                btn.configure(bg=bg)

        btn.bind("<Enter>", _on_enter)
        btn.bind("<Leave>", _on_leave)
        return btn

    def _card_title(self, card: Card, key: str) -> None:
        tk.Label(
            card.body, textvariable=self._label(key), bg=SURFACE, fg=MUTED,
            font=(FONT, 8, "bold"), anchor="w",
        ).pack(fill="x", pady=(0, 8))

    def _build_ui(self) -> None:
        rail = tk.Frame(self.root, bg=SURFACE, width=round(180 * self._scale))
        rail.pack(side="left", fill="y")
        rail.pack_propagate(False)
        tk.Frame(self.root, width=1, bg=BORDER).pack(side="left", fill="y")

        brand = tk.Frame(rail, bg=SURFACE, padx=16, pady=16)
        brand.pack(fill="x")
        tk.Label(
            brand, text="TS Converter", bg=SURFACE, fg=TEXT, font=(FONT, 9, "bold"),
            anchor="w", justify="left", wraplength=round(140 * self._scale),
        ).pack(fill="x")
        tk.Label(
            brand, textvariable=self._label("rail_hint"), bg=SURFACE, fg=MUTED,
            font=(FONT, 8), anchor="w", justify="left", wraplength=round(140 * self._scale),
        ).pack(fill="x", pady=(3, 0))

        nav = tk.Frame(rail, bg=SURFACE, padx=8)
        nav.pack(fill="x", pady=(6, 0))
        self.nav_convert = tk.Label(
            nav, textvariable=self._label("nav_convert"), bg=HOVER, fg=TEXT,
            font=(FONT, 9, "bold"), anchor="w", padx=10, pady=6,
        )
        self.nav_convert.pack(fill="x")
        self.log_toggle_btn = tk.Label(
            nav, textvariable=self._label("nav_log"), bg=SURFACE, fg=TEXT,
            font=(FONT, 9), anchor="w", padx=10, pady=6, cursor="hand2",
        )
        self.log_toggle_btn.pack(fill="x")
        self.log_toggle_btn.bind("<Button-1>", lambda _e: self._toggle_log())

        rail_bottom = tk.Frame(rail, bg=SURFACE, padx=16, pady=14)
        rail_bottom.pack(side="bottom", fill="x")
        self.ffmpeg_badge = tk.Label(
            rail_bottom, bg=SURFACE, fg=MUTED, font=(FONT, 8), anchor="w",
        )
        self.ffmpeg_badge.pack(fill="x", pady=(0, 10))
        tk.Label(
            rail_bottom, textvariable=self._label("language"), bg=SURFACE, fg=MUTED,
            font=(FONT, 8), anchor="w",
        ).pack(fill="x", pady=(0, 3))
        self.language_box = ttk.Combobox(
            rail_bottom, state="readonly", width=9,
            textvariable=self.language_var, values=list(LANGUAGES.values()),
        )
        self.language_box.pack(fill="x")
        self.language_box.bind("<<ComboboxSelected>>", self._change_language)

        body = tk.Frame(self.root, bg=BG, padx=18, pady=16)
        body.pack(side="left", fill="both", expand=True)

        source = Card(body)
        source.pack(fill="x")
        self._card_title(source, "source")
        source_row = tk.Frame(source.body, bg=SURFACE)
        source_row.pack(fill="x")
        self.input_entry = ttk.Entry(source_row, textvariable=self.input_var, state="readonly")
        self.input_entry.pack(side="left", fill="x", expand=True, padx=(0, 8))
        self.select_input_btn = self._make_button(source_row, "browse", self.select_input_file)
        self.select_input_btn.pack(side="right")
        self.meta_label = tk.Label(
            source.body, textvariable=self.meta_var, bg=SURFACE, fg=MUTED,
            font=(FONT, 8), anchor="w",
        )
        self.meta_label.pack(fill="x", pady=(7, 0))
        self._meta_fg = self.meta_label.cget("fg")

        output = Card(body)
        output.pack(fill="x", pady=(12, 0))
        self._card_title(output, "output")
        output_row = tk.Frame(output.body, bg=SURFACE)
        output_row.pack(fill="x")
        self.format_box = ttk.Combobox(
            output_row, textvariable=self.format_var, state="readonly", width=6,
            values=[fmt.name for fmt in FORMATS.values()],
        )
        self.format_box.pack(side="left", padx=(0, 8))
        self.format_box.bind("<<ComboboxSelected>>", self._change_format)
        self.output_entry = ttk.Entry(output_row, textvariable=self.output_var, state="readonly")
        self.output_entry.pack(side="left", fill="x", expand=True, padx=(0, 8))
        self.select_output_btn = self._make_button(output_row, "save", self.select_output_file)
        self.select_output_btn.pack(side="right")

        mode = Card(body)
        mode.pack(fill="x", pady=(12, 0))
        self._card_title(mode, "mode")
        self.fast_radio = ttk.Radiobutton(
            mode.body, textvariable=self._label("fast_label"), variable=self.mode_var, value="fast",
        )
        self.fast_radio.pack(anchor="w")
        self.compat_radio = ttk.Radiobutton(
            mode.body, textvariable=self._label("compat_label"),
            variable=self.mode_var, value="compatible",
        )
        self.compat_radio.pack(anchor="w", pady=(4, 0))
        tk.Label(
            mode.body, textvariable=self._label("mode_hint"), bg=SURFACE, fg=MUTED,
            font=(FONT, 8), anchor="w", justify="left", wraplength=round(400 * self._scale),
        ).pack(fill="x", pady=(7, 0))

        self.progress_bar = ttk.Progressbar(body, mode="determinate", maximum=100.0, value=0.0)
        self.progress_bar.pack(fill="x", pady=(16, 7))
        info_row = tk.Frame(body, bg=BG)
        info_row.pack(fill="x")
        self.status_label = tk.Label(
            info_row, textvariable=self.status_var, bg=BG, fg=TEXT, font=(FONT, 8), anchor="w",
        )
        self.status_label.pack(side="left", fill="x", expand=True)
        self.stats_label = tk.Label(
            info_row, textvariable=self.stats_var, bg=BG, fg=MUTED, font=(FONT, 8), anchor="e",
        )
        self.stats_label.pack(side="right")
        self._status_fg = self.status_label.cget("fg")

        action_row = tk.Frame(body, bg=BG)
        action_row.pack(fill="x", pady=(12, 0))
        self.convert_btn = self._make_button(action_row, "convert", self.start_conversion, primary=True)
        self.convert_btn.pack(side="right")
        self.cancel_btn = self._make_button(action_row, "cancel", self.cancel_conversion)
        self.cancel_btn.configure(state="disabled")
        self.cancel_btn.pack(side="right", padx=(0, 8))
        self.show_folder_btn = self._make_button(action_row, "folder", self.open_output_folder)
        self.show_folder_btn.configure(state="disabled")
        self.show_folder_btn.pack(side="left", padx=(8, 0))
        self.open_video_btn = self._make_button(action_row, "open", self.open_output_video)
        self.open_video_btn.configure(state="disabled")
        self.open_video_btn.pack(side="left")

        self.log_frame = Card(body, pad=6)
        self.log_text = scrolledtext.ScrolledText(
            self.log_frame.body, height=8, font=LOG_FONT, state="disabled", wrap="word",
            bg=SURFACE, fg="#3f3f46", insertbackground=TEXT, relief="flat",
            highlightthickness=0, borderwidth=0, padx=4, pady=2,
        )
        self.log_text.pack(fill="both", expand=True)

    def _toggle_log(self) -> None:
        self._show_log(not self._log_visible)

    def _show_log(self, visible: bool) -> None:
        self._log_visible = visible
        for widget, active in ((self.log_toggle_btn, visible), (self.nav_convert, not visible)):
            widget.configure(bg=HOVER if active else SURFACE, font=(FONT, 9, "bold" if active else "normal"))
        if visible:
            self.log_frame.pack(fill="x", pady=(12, 0))
        else:
            self.log_frame.pack_forget()
        self.root.update_idletasks()
        height = min(self.root.winfo_reqheight(), self.root.winfo_screenheight() - 90)
        y = min(self.root.winfo_y(), self.root.winfo_screenheight() - height - 60)
        self.root.geometry(f"{self.root.winfo_width()}x{height}+{self.root.winfo_x()}+{max(0, y)}")

    def _append_log(self, line: str) -> None:
        self.log_text.configure(state="normal")
        self.log_text.insert("end", line + "\n")
        self.log_text.see("end")
        self.log_text.configure(state="disabled")

    def _clear_log(self) -> None:
        self.log_text.configure(state="normal")
        self.log_text.delete("1.0", "end")
        self.log_text.configure(state="disabled")

    def select_input_file(self) -> Path | None:
        if self._is_converting:
            return None
        parent = self.input_path.parent if self.input_path else Path.home()
        chosen = filedialog.askopenfilename(
            parent=self.root, title=self.tr("input_dialog"), initialdir=str(parent),
            filetypes=[
                (self.tr("input_type"), "*.ts *.m2ts *.mts"),
                (self.tr("all_files"), "*.*"),
            ],
        )
        if not chosen:
            return None
        path = Path(chosen)
        self.input_path = path
        self.input_var.set(str(path))
        self.output_path = path.with_suffix(self.output_format.suffix)
        self.output_var.set(str(self.output_path))
        self._reset_result()
        self.media_info = None
        self.meta_var.set(self.tr("reading"))
        self._probe_seq += 1
        threading.Thread(
            target=self._probe_worker, args=(self._probe_seq, path), daemon=True
        ).start()
        return path

    def _probe_worker(self, seq: int, path: Path) -> None:
        try:
            info = probe_media(path)
        except (FFmpegNotFoundError, OSError):
            info = MediaInfo(path, 0, None, None, None)
        self._queue.put(("probe_done", (seq, info)))

    def select_output_file(self) -> Path | None:
        if self._is_converting:
            return None
        fmt = self.output_format
        if self.output_path:
            initial = self.output_path
        elif self.input_path:
            initial = self.input_path.with_suffix(fmt.suffix)
        else:
            initial = Path.home() / (self.tr("default_filename") + fmt.suffix)
        chosen = filedialog.asksaveasfilename(
            parent=self.root, title=self.tr("output_dialog", fmt=fmt.name),
            initialdir=str(initial.parent), initialfile=initial.name,
            defaultextension=fmt.suffix,
            filetypes=[(self.tr("output_type", fmt=fmt.name), "*" + fmt.suffix)],
            # Check the final normalized path immediately before converting.
            confirmoverwrite=False,
        )
        if not chosen:
            return None
        out = Path(chosen)
        if out.suffix.lower() != fmt.suffix:
            out = out.with_suffix(fmt.suffix)
        self.output_path = out
        self.output_var.set(str(out))
        self._reset_result()
        return out

    def start_conversion(self) -> None:
        if self._is_converting:
            return
        self._check_ffmpeg()
        if not self.ffmpeg_ready:
            messagebox.showerror(self.tr("tools_error"), self.ffmpeg_error, parent=self.root)
            return
        if self.input_path is None or not self.input_path.is_file():
            if self.select_input_file() is None:
                return
        if self.output_path is None and self.select_output_file() is None:
            return
        assert self.input_path is not None and self.output_path is not None
        src, dst = self.input_path, self.output_path
        try:
            if src.resolve() == dst.resolve() or (dst.exists() and src.samefile(dst)):
                messagebox.showwarning(self.tr("invalid_target"), self.tr("same_file"), parent=self.root)
                return
            if dst.exists() and not messagebox.askyesno(
                self.tr("overwrite_title"), self.tr("overwrite", path=dst), parent=self.root
            ):
                return
        except OSError as exc:
            messagebox.showerror(
                self.tr("invalid_target"), self.tr("io_error", detail=exc), parent=self.root
            )
            return

        self._clear_log()
        self._reset_result()
        self._set_busy_state(True)
        self.status_var.set(self.tr("starting"))
        self._set_progress(0.0, indeterminate=not (self.media_info and self.media_info.duration))
        mode: ConversionMode = "compatible" if self.mode_var.get() == "compatible" else "fast"
        self._converter = TSConverter(self.tr.language)
        self._worker_thread = threading.Thread(
            target=self._convert_worker, args=(src, dst, mode, self.media_info), daemon=True
        )
        self._worker_thread.start()

    def _convert_worker(
        self, src: Path, dst: Path, mode: ConversionMode, info: MediaInfo | None,
    ) -> None:
        try:
            result = self._converter.convert(
                input_path=src,
                output_path=dst,
                mode=mode,
                media_info=info,
                progress_callback=lambda upd: self._queue.put(("progress", upd)),
                log_callback=lambda line: self._queue.put(("log", line)),
            )
        except Exception as exc:
            # Even an unexpected worker error must restore the GUI controls.
            result = ConversionResult(False, False, None, 0, False, "", f"{self.tr('error')}\n{exc}")
        self._queue.put(("convert_done", result))

    def cancel_conversion(self) -> None:
        if self._is_converting:
            self.status_var.set(self.tr("cancelling"))
            self.cancel_btn.configure(state="disabled")
            self._converter.cancel()

    def _set_busy_state(self, busy: bool) -> None:
        self._is_converting = busy
        for widget in (
            self.select_input_btn, self.select_output_btn,
            self.fast_radio, self.compat_radio, self.convert_btn,
        ):
            widget.configure(state="disabled" if busy else "normal")
        for box in (self.language_box, self.format_box):
            box.configure(state="disabled" if busy else "readonly")
        self.cancel_btn.configure(state="normal" if busy else "disabled")

    def _set_progress(self, value: float, indeterminate: bool) -> None:
        if indeterminate:
            if not self._is_indeterminate:
                self.progress_bar.configure(mode="indeterminate")
                self.progress_bar.start(12)
                self._is_indeterminate = True
        else:
            if self._is_indeterminate:
                self.progress_bar.stop()
                self.progress_bar.configure(mode="determinate")
                self._is_indeterminate = False
            self.progress_bar["value"] = max(0.0, min(100.0, value))

    def _poll_queue(self) -> None:
        try:
            while True:
                kind, payload = self._queue.get_nowait()
                if kind == "probe_done":
                    seq, info = payload  # type: ignore[misc]
                    if seq == self._probe_seq and isinstance(info, MediaInfo):
                        self.media_info = info
                        self._update_media_label(info)
                elif kind == "progress" and isinstance(payload, ProgressUpdate):
                    self._handle_progress(payload)
                elif kind == "log" and isinstance(payload, str):
                    self._append_log(payload)
                elif kind == "convert_done" and isinstance(payload, ConversionResult):
                    self._handle_conversion_done(payload)
        except queue.Empty:
            pass
        finally:
            if self._closing and not self._is_converting:
                self.root.destroy()
            else:
                self._after_id = self.root.after(50, self._poll_queue)

    def _update_media_label(self, info: MediaInfo) -> None:
        self.meta_label.configure(fg=self._meta_fg)
        if not (info.has_video or info.has_audio):
            self.meta_label.configure(fg=ERROR)
            self.meta_var.set(self.tr("probe_error"))
            return
        parts = []
        if info.duration:
            parts.append(self.tr("duration", value=format_duration(info.duration)))
        if info.has_video:
            video = (info.video_codec or "?").upper()
            if info.width and info.height:
                video += f" ({info.width}×{info.height})"
            parts.append(self.tr("video", value=video))
        if info.has_audio:
            parts.append(self.tr("audio", value=(info.audio_codec or "?").upper()))
        else:
            parts.append(self.tr("no_audio"))
        parts.append(self.tr("size", value=format_size(info.file_size)))
        self.meta_var.set("  •  ".join(parts))

    def _handle_progress(self, upd: ProgressUpdate) -> None:
        if str(self.cancel_btn["state"]) == "disabled":
            return
        self.status_var.set(upd.phase)
        parts = []
        self._set_progress(upd.percent or 0.0, indeterminate=upd.percent is None)
        if upd.percent is not None:
            parts.append(self.tr("percent", value=upd.percent))
        elif upd.out_time_sec is not None:
            parts.append(self.tr("processed", value=format_duration(upd.out_time_sec)))
        if upd.speed is not None:
            parts.append(self.tr("speed", value=upd.speed))
        if upd.eta_sec is not None:
            parts.append(self.tr("remaining", value=format_duration(upd.eta_sec)))
        self.stats_var.set("  •  ".join(parts))

    def _render_status(self) -> None:
        res = self._last_result
        self.stats_var.set("")
        status, color = self.tr("ready"), self._status_fg
        if res and res.success and res.output_path is not None:
            status, color = self.tr("done", seconds=res.elapsed_sec), OK
            if res.used_fallback:
                status += self.tr("retried")
            try:
                size = res.output_path.stat().st_size
            except OSError:
                size = None
            self.stats_var.set(self.tr("size", value=format_size(size)))
        elif res and res.cancelled:
            status, color = self.tr("cancelled"), MUTED
        elif res:
            status, color = self.tr("error"), ERROR
        elif not self.ffmpeg_ready:
            status, color = self.tr("tools_error"), ERROR
        self.status_label.configure(fg=color)
        self.status_var.set(status)
        state = "normal" if self.last_output_path else "disabled"
        self.show_folder_btn.configure(state=state)
        self.open_video_btn.configure(state=state)

    def _handle_conversion_done(self, res: ConversionResult) -> None:
        self._set_busy_state(False)
        self._last_result = res
        self.last_output_path = res.output_path if res.success else None
        self._set_progress(100.0 if res.success else 0.0, indeterminate=False)
        self._render_status()
        if self._closing:
            return
        if res.success:
            self._append_log(self.tr("saved", path=res.output_path))
        elif res.cancelled:
            self._append_log(self.tr("cancelled"))
        else:
            detail = res.error_message or self.tr("error")
            self._append_log(detail)
            if not self._log_visible:
                self._show_log(True)
            messagebox.showerror(self.tr("error"), detail, parent=self.root)

    def open_output_folder(self) -> None:
        self._open_output(folder=True)

    def open_output_video(self) -> None:
        self._open_output(folder=False)

    def _open_output(self, *, folder: bool) -> None:
        path = self.last_output_path
        if not path:
            return
        try:
            if sys.platform == "win32":
                if folder:
                    subprocess.Popen(["explorer", "/select,", str(path)])
                else:
                    os.startfile(str(path))
            else:
                opener = "open" if sys.platform == "darwin" else "xdg-open"
                subprocess.Popen([opener, str(path.parent if folder else path)])
        except OSError as exc:
            messagebox.showerror(self.tr("open_error"), str(exc), parent=self.root)

    def _on_close(self) -> None:
        if self._is_converting:
            if self._closing or not messagebox.askyesno(
                self.tr("close_title"), self.tr("close_prompt"), parent=self.root
            ):
                return
            self._closing = True
            self.cancel_conversion()
            # Keep processing events until the worker has removed its temporary file.
            if self._is_converting:
                return
        self.root.after_cancel(self._after_id)
        self.root.destroy()

    def run(self) -> None:
        self.root.mainloop()


def main() -> None:
    _enable_high_dpi()
    TSConverterApp().run()


if __name__ == "__main__":
    main()
