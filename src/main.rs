// A release build is a GUI app: no console window behind it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(feature = "e2e")]
mod e2e;
mod tasks;
mod ui;

use r6fixer::APP_TITLE;
use r6fixer::system::admin;

fn main() -> eframe::Result {
    #[cfg(feature = "e2e")]
    if let Some(code) = e2e::run() {
        std::process::exit(code);
    }

    // Windows tuning needs elevation. Other platforms are only for development (the actions
    // that need Windows report that themselves), so they skip the gate.
    if cfg!(windows) && !admin::ensure_admin_or_relaunch() {
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_TITLE)
            .with_icon(window_icon())
            .with_inner_size([1160.0, 820.0])
            .with_min_inner_size([940.0, 680.0]),
        ..Default::default()
    };
    let startup = ui::Startup { updated_from: arg_value("--updated-from") };
    eframe::run_native(APP_TITLE, options, Box::new(|cc| Ok(Box::new(ui::App::new(cc, startup)))))
}

/// The value following `flag` on the command line, if present.
fn arg_value(flag: &str) -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == flag {
            return args.next();
        }
    }
    None
}

/// The window/taskbar icon (the exe's own icon is embedded by build.rs).
fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png"))
        .expect("assets/icon-256.png is a valid PNG")
}
