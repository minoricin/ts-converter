//! English and Turkish messages shared by the window and the conversion engine.

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Tr,
}

pub const LANGUAGES: [(Lang, &str); 2] = [(Lang::En, "English"), (Lang::Tr, "Türkçe")];

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Tr => "tr",
        }
    }

    pub fn from_code(code: &str) -> Lang {
        match code.trim() {
            "tr" => Lang::Tr,
            _ => Lang::En,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Translator {
    pub lang: Lang,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    RailHint,
    NavConvert,
    NavLog,
    Language,
    ToolsReady,
    ToolsMissing,
    ToolsError,
    Source,
    MetaHint,
    InputHint,
    OutputHint,
    Browse,
    InputDialog,
    InputType,
    AllFiles,
    Reading,
    ProbeError,
    NoAudio,
    Output,
    Save,
    DefaultFilename,
    InvalidTarget,
    SameFile,
    OverwriteTitle,
    Mode,
    Fast,
    Compatible,
    FastLabel,
    CompatLabel,
    ModeHint,
    Cancel,
    Folder,
    Open,
    Ready,
    Starting,
    Converting,
    Encoding,
    Retrying,
    Cancelling,
    Cancelled,
    Retried,
    Error,
    OpenError,
    CloseTitle,
    ClosePrompt,
    NoStreams,
    Copy,
    Command,
    InvalidOutput,
    Replace,
    Quit,
}

#[cfg_attr(not(test), allow(dead_code))]
pub const ALL_KEYS: &[Key] = &[
    Key::RailHint,
    Key::NavConvert,
    Key::NavLog,
    Key::Language,
    Key::ToolsReady,
    Key::ToolsMissing,
    Key::ToolsError,
    Key::Source,
    Key::MetaHint,
    Key::InputHint,
    Key::OutputHint,
    Key::Browse,
    Key::InputDialog,
    Key::InputType,
    Key::AllFiles,
    Key::Reading,
    Key::ProbeError,
    Key::NoAudio,
    Key::Output,
    Key::Save,
    Key::DefaultFilename,
    Key::InvalidTarget,
    Key::SameFile,
    Key::OverwriteTitle,
    Key::Mode,
    Key::Fast,
    Key::Compatible,
    Key::FastLabel,
    Key::CompatLabel,
    Key::ModeHint,
    Key::Cancel,
    Key::Folder,
    Key::Open,
    Key::Ready,
    Key::Starting,
    Key::Converting,
    Key::Encoding,
    Key::Retrying,
    Key::Cancelling,
    Key::Cancelled,
    Key::Retried,
    Key::Error,
    Key::OpenError,
    Key::CloseTitle,
    Key::ClosePrompt,
    Key::NoStreams,
    Key::Copy,
    Key::Command,
    Key::InvalidOutput,
    Key::Replace,
    Key::Quit,
];

impl Translator {
    pub fn new(lang: Lang) -> Self {
        Self { lang }
    }

    pub fn text(&self, key: Key) -> &'static str {
        let pair = match key {
            Key::RailHint => ("MPEG-TS to MP4, MKV, AVI, MOV, WebM", "MPEG-TS → MP4, MKV, AVI, MOV, WebM"),
            Key::NavConvert => ("Convert", "Dönüştür"),
            Key::NavLog => ("Log", "Günlük"),
            Key::Language => ("Language", "Dil"),
            Key::ToolsReady => ("FFmpeg ready", "FFmpeg hazır"),
            Key::ToolsMissing => ("FFmpeg not found", "FFmpeg bulunamadı"),
            Key::ToolsError => ("FFmpeg unavailable", "FFmpeg kullanılamıyor"),
            Key::Source => ("Source", "Kaynak"),
            Key::MetaHint => (
                "Select a .ts, .m2ts or .mts recording.",
                "Bir .ts, .m2ts veya .mts kaydı seçin.",
            ),
            Key::InputHint => ("No file selected", "Dosya seçilmedi"),
            Key::OutputHint => ("Same folder as the source", "Kaynakla aynı klasör"),
            Key::Browse => ("Browse...", "Gözat..."),
            Key::InputDialog => ("Choose a recording", "Kaynak videoyu seçin"),
            Key::InputType => ("MPEG-TS recordings", "MPEG-TS kayıtları"),
            Key::AllFiles => ("All files", "Tüm dosyalar"),
            Key::Reading => ("Reading file details…", "Dosya bilgileri okunuyor…"),
            Key::ProbeError => ("Could not read file details.", "Dosya bilgileri okunamadı."),
            Key::NoAudio => ("No audio", "Ses yok"),
            Key::Output => ("Output", "Çıktı"),
            Key::Save => ("Save as...", "Farklı kaydet..."),
            Key::DefaultFilename => ("output", "cikti"),
            Key::InvalidTarget => ("Invalid destination", "Geçersiz kayıt yeri"),
            Key::SameFile => ("Choose a different file for the output.", "Giriş ve çıkış dosyası aynı olamaz."),
            Key::OverwriteTitle => ("Replace file?", "Dosya değiştirilsin mi?"),
            Key::Mode => ("Mode", "Mod"),
            Key::Fast => ("Fast", "Hızlı"),
            Key::Compatible => ("Re-encode", "Yeniden kodla"),
            Key::FastLabel => ("Copy compatible streams", "Uyumlu akışları kopyala"),
            Key::CompatLabel => ("Re-encode everything", "Her şeyi yeniden kodla"),
            Key::ModeHint => (
                "Fast copies streams that already match the format and encodes only the rest.",
                "Hızlı mod, biçime uyan akışları kopyalar ve yalnızca kalanları kodlar.",
            ),
            Key::Cancel => ("Cancel", "İptal et"),
            Key::Folder => ("Show in folder", "Klasörde göster"),
            Key::Open => ("Open video", "Videoyu aç"),
            Key::Ready => ("Ready", "Hazır"),
            Key::Starting => ("Starting conversion…", "Dönüştürme başlatılıyor…"),
            Key::Converting => ("Converting…", "Dönüştürülüyor…"),
            Key::Encoding => ("Re-encoding…", "Yeniden kodlanıyor…"),
            Key::Retrying => ("Retrying with re-encoding…", "Yeniden kodlama ile tekrar deneniyor…"),
            Key::Cancelling => ("Cancelling…", "İptal ediliyor…"),
            Key::Cancelled => ("Conversion cancelled.", "Dönüştürme iptal edildi."),
            Key::Retried => (" (re-encoded)", " (yeniden kodlandı)"),
            Key::Error => ("Conversion failed", "Dönüştürme başarısız oldu"),
            Key::OpenError => ("Could not open the file or folder.", "Dosya veya klasör açılamadı."),
            Key::CloseTitle => ("Conversion in progress", "Dönüştürme sürüyor"),
            Key::ClosePrompt => ("Cancel the conversion and quit?", "Dönüştürmeyi iptal edip çıkmak ister misiniz?"),
            Key::NoStreams => (
                "No readable video or audio streams were found. Check the recording.",
                "Okunabilir video veya ses akışı bulunamadı. Kaydı kontrol edin.",
            ),
            Key::Copy => ("copy", "kopyala"),
            Key::Command => ("Command", "Komut"),
            Key::InvalidOutput => (
                "The output is empty or missing an expected stream.",
                "Çıkış dosyası boş veya beklenen akışlardan biri eksik.",
            ),
            Key::Replace => ("Replace", "Değiştir"),
            Key::Quit => ("Quit", "Çık"),
        };
        pick(self.lang, pair)
    }

    pub fn missing(&self, tools: &str) -> String {
        pickf(
            self.lang,
            "Could not find {tools}. Install FFmpeg and add its bin folder to PATH.",
            "{tools} bulunamadı. FFmpeg'i kurun ve bin klasörünü PATH'e ekleyin.",
            &[("tools", tools.to_string())],
        )
    }

    pub fn duration(&self, value: &str) -> String {
        prefixed(self.lang, "Duration ", "Süre ", value)
    }

    pub fn video(&self, value: &str) -> String {
        prefixed(self.lang, "Video ", "Video ", value)
    }

    pub fn audio(&self, value: &str) -> String {
        prefixed(self.lang, "Audio ", "Ses ", value)
    }

    pub fn size(&self, value: &str) -> String {
        prefixed(self.lang, "Size ", "Boyut ", value)
    }

    pub fn output_dialog(&self, fmt: &str) -> String {
        pickf(
            self.lang,
            "Save {fmt} video",
            "{fmt} videosunu kaydet",
            &[("fmt", fmt.to_string())],
        )
    }

    pub fn output_type(&self, fmt: &str) -> String {
        pickf(
            self.lang,
            "{fmt} video",
            "{fmt} videosu",
            &[("fmt", fmt.to_string())],
        )
    }

    pub fn overwrite(&self, path: &Path) -> String {
        pickf(
            self.lang,
            "{path} already exists. Replace it?",
            "{path} zaten var. Üzerine yazılsın mı?",
            &[("path", path.display().to_string())],
        )
    }

    pub fn convert(&self, fmt: &str) -> String {
        pickf(
            self.lang,
            "Convert to {fmt}",
            "{fmt} biçimine çevir",
            &[("fmt", fmt.to_string())],
        )
    }

    pub fn percent(&self, value: f64) -> String {
        match self.lang {
            Lang::En => format!("{value:.0}%"),
            Lang::Tr => format!("%{value:.0}"),
        }
    }

    pub fn processed(&self, value: &str) -> String {
        prefixed(self.lang, "Processed ", "İşlenen ", value)
    }

    pub fn speed(&self, value: f64) -> String {
        format!("{value:.1}×")
    }

    pub fn remaining(&self, value: &str) -> String {
        match self.lang {
            Lang::En => format!("{value} left"),
            Lang::Tr => format!("Kalan {value}"),
        }
    }

    pub fn done(&self, seconds: f64) -> String {
        match self.lang {
            Lang::En => format!("Completed in {seconds:.1} s"),
            Lang::Tr => format!("{seconds:.1} sn içinde tamamlandı"),
        }
    }

    pub fn saved(&self, path: &Path) -> String {
        pickf(
            self.lang,
            "Saved {path}",
            "{path} kaydedildi",
            &[("path", path.display().to_string())],
        )
    }

    pub fn missing_input(&self, path: &Path) -> String {
        pickf(
            self.lang,
            "Input file not found: {path}",
            "Giriş dosyası bulunamadı: {path}",
            &[("path", path.display().to_string())],
        )
    }

    pub fn bad_format(&self, suffix: &str) -> String {
        pickf(
            self.lang,
            "Unsupported output format: {suffix}",
            "Desteklenmeyen çıkış biçimi: {suffix}",
            &[("suffix", suffix.to_string())],
        )
    }

    pub fn exit_code(&self, code: i32) -> String {
        pickf(
            self.lang,
            "FFmpeg exited with code {code}.",
            "FFmpeg hata kodu {code}.",
            &[("code", code.to_string())],
        )
    }

    pub fn io_error(&self, detail: &str) -> String {
        pickf(
            self.lang,
            "File operation failed: {detail}",
            "Dosya işlemi başarısız oldu: {detail}",
            &[("detail", detail.to_string())],
        )
    }
}

fn pick(lang: Lang, pair: (&'static str, &'static str)) -> &'static str {
    match lang {
        Lang::En => pair.0,
        Lang::Tr => pair.1,
    }
}

fn prefixed(lang: Lang, en: &str, tr: &str, value: &str) -> String {
    let prefix = match lang {
        Lang::En => en,
        Lang::Tr => tr,
    };
    format!("{prefix}{value}")
}

/// Fill a message template; the templates keep the same `{name}` markers as the source strings.
fn pickf(lang: Lang, en: &str, tr: &str, values: &[(&str, String)]) -> String {
    let template = match lang {
        Lang::En => en,
        Lang::Tr => tr,
    };
    let mut out = template.to_string();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

use crate::settings::preference_path;
use std::fs;

pub fn load_language(path: &Path) -> Lang {
    match fs::read_to_string(path) {
        Ok(code) => Lang::from_code(&code),
        Err(_) => Lang::En,
    }
}

pub fn save_language(path: &Path, lang: Lang) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, format!("{}\n", lang.code()))
}

pub fn load_saved_language() -> Lang {
    load_language(&preference_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_has_both_languages() {
        for key in ALL_KEYS {
            for lang in [Lang::En, Lang::Tr] {
                let text = Translator::new(lang).text(*key);
                assert!(!text.trim().is_empty(), "{key:?} missing for {lang:?}");
            }
        }
    }

    #[test]
    fn parameterized_messages_replace_placeholders() {
        let tr = Translator::new(Lang::Tr);
        assert_eq!(tr.duration("00:02"), "Süre 00:02");
        assert!(!tr.missing("ffmpeg").contains('{'));
        assert!(!tr.io_error("locked").contains('{'));
        assert_eq!(tr.percent(45.4), "%45");
        assert_eq!(tr.speed(1.25), "1.2×");
    }

    #[test]
    fn language_codes_round_trip() {
        for (lang, _) in LANGUAGES {
            assert_eq!(Lang::from_code(lang.code()), lang);
        }
        assert_eq!(Lang::from_code("de"), Lang::En);
    }
}
