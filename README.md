# TS Converter

[![Tests](https://github.com/minoricin/ts-converter/actions/workflows/tests.yml/badge.svg)](https://github.com/minoricin/ts-converter/actions/workflows/tests.yml)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Convert local MPEG transport stream recordings (`.ts`, `.mts`, `.m2ts`) to **MP4, MKV, AVI, MOV or WebM**. TS Converter is a Rust desktop app with an English and Turkish interface. Your files stay on your computer.

## Download

Windows users can download the ready-to-run ZIP from the [latest release](https://github.com/minoricin/ts-converter/releases/latest), unzip it, and double-click **ts-converter.exe**. No Rust or FFmpeg installation is needed.

Windows SmartScreen may show a warning because the executable is unsigned. Click **More info** and then **Run anyway**.

The Windows download bundles FFmpeg under the GPL license. See `FFMPEG-LICENSE.txt` and `FFMPEG-SOURCE.txt` inside the extracted folder for license and source details.

![TS Converter in English](docs/ts-converter.png)

## Build from source

1. Install [Rust](https://rustup.rs) 1.85 or newer. On Windows the GNU or MSVC toolchain both work.
2. Install [FFmpeg](https://ffmpeg.org/download.html) with both `ffmpeg` and `ffprobe`. Put the executables on your PATH or next to the app. On Windows the app also checks `C:\ffmpeg\bin`.
3. Clone the repository and build.

```sh
cargo build --release
```

The window executable is `target/release/ts-converter.exe` on Windows and `target/release/ts-converter` elsewhere. On Linux you need the usual window system development packages (`libxkbcommon`, `libwayland` or X11) for the windowing library.

## Convert a recording

1. Click **Browse** and select a recording. Check its duration, resolution and audio format.
2. The video is saved next to the source with the chosen format and extension. Use **Save as** to write it somewhere else, or to change the file name.
3. Keep **Copy compatible streams** to copy video and audio that the format already accepts. For example, converting H.264 video and MP2 audio to MP4 keeps the original video and encodes the audio as AAC.
4. Pick **Re-encode everything** if a player struggles with the original codec. Click **Convert** and use **Open video** or **Show in folder** when it finishes.

Use the **Language** list at the bottom left to switch between English and Türkçe. English is the default. The app remembers your choice in `%APPDATA%\ts-converter\language.txt` and reloads it on the next start. FFmpeg diagnostics retain their original wording.

## Output formats

The table shows the encoders used by **Re-encode everything** and for incompatible streams in **Copy compatible streams**.

| Container | Video | Audio | FFmpeg encoders |
| --- | --- | --- | --- |
| MP4 | H.264 | AAC | `libx264`, `aac` |
| MKV | H.264 | AAC | `libx264`, `aac` |
| AVI | MPEG-4 Part 2 | MP3 stereo | `mpeg4`, `libmp3lame` |
| MOV | H.264 | AAC | `libx264`, `aac` |
| WebM | VP9 | Vorbis | `libvpx-vp9`, `libvorbis` |

- Fast mode copies compatible streams without re-encoding. If the first attempt fails, the app retries with full re-encoding. Re-encoding takes longer and may reduce quality.
- The first video stream and all audio tracks are selected. Subtitles, data streams and additional video streams are omitted. Video-only recordings stay silent.
- The app writes to a temporary file in the destination folder. It checks the resulting streams with FFprobe before replacing the destination. Cancelling or failing a conversion leaves an existing destination intact.
- The progress panel shows speed and remaining time when available. If FFprobe cannot determine the duration, the app shows elapsed media time instead.

## Troubleshooting

- **FFmpeg unavailable:** Run `ffmpeg -version` and `ffprobe -version` in a new terminal. If you changed PATH, restart the app.
- **Unknown encoder:** Run `ffmpeg -encoders` and check that the build includes the encoders listed above.
- **Conversion failed:** Click **Log** in the left rail to review FFmpeg's output. Check free space, file permissions and whether another program has locked the destination. Logs may contain local file paths.

## Tests

The tests generate short video and audio samples locally with FFmpeg. They cover all five formats in both modes, decoding with error detection, mixed audio tracks, the fast to re-encode fallback, cancellation, existing files, Unicode paths, missing or broken inputs and bundled binary discovery.

```sh
cargo test
```

The suite needs FFmpeg and FFprobe with the encoders listed above on PATH.

## License

TS Converter is available under the [MIT License](LICENSE). The Windows download bundles FFmpeg under the GPL license (see `FFMPEG-LICENSE.txt` and `FFMPEG-SOURCE.txt` in the ZIP). When running from source, FFmpeg is installed separately and has its own [licensing terms](https://ffmpeg.org/legal.html).
