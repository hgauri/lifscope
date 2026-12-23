#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    if std::env::args_os().nth(1).is_some_and(|a| a == "--check") {
        let r = lifscope::check();
        if let Err(e) = &r {
            eprintln!("{e}");
        }
        std::process::exit(i32::from(r.is_err()));
    }
    let settings = std::env::var_os("LIFSCOPE_SETTINGS").map(PathBuf::from);
    if settings.is_none() {
        keep_old_settings();
    }
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("LifScope ", env!("CARGO_PKG_VERSION")))
            .with_inner_size([1500.0, 920.0])
            .with_min_inner_size([820.0, 480.0])
            // a Mac shows the icon of the app bundle
            .with_icon(if cfg!(target_os = "macos") { egui::IconData::default() } else { lifscope::icon() })
            .with_drag_and_drop(true),
        // for checks that must not touch the settings of whoever uses this computer
        persistence_path: settings,
        ..Default::default()
    };
    let run = eframe::run_native("LifScope", options, Box::new(|cc| Ok(Box::new(lifscope::app::App::new(cc, paths)?))));
    if let Err(e) = &run {
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("LifScope").set_description(format!("The window could not be opened: {e}")).show();
    }
    run
}

/// Before 0.61 the program had another name, and its settings a folder of that name.
fn keep_old_settings() {
    if let (Some(old), Some(new)) = (eframe::storage_dir("Lambda Scan Viewer"), eframe::storage_dir("LifScope"))
        && !new.join("app.ron").exists()
        && old.join("app.ron").exists()
        && std::fs::create_dir_all(&new).is_ok()
    {
        // without them the program starts with its defaults
        let _ = std::fs::copy(old.join("app.ron"), new.join("app.ron"));
    }
}
