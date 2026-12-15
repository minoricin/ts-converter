#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ts_converter::app;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([660.0, 560.0])
            .with_min_inner_size([660.0, 520.0])
            .with_title("TS Converter"),
        ..Default::default()
    };
    eframe::run_native(
        "TS Converter",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
