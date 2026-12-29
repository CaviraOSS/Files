mod icons;
mod style;
mod ui;

use cavira_files_core::{compat::AppHandle, places, quickshare, state::AppState};
use gtk::prelude::*;
use std::sync::Arc;

fn main() {
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to initialize async runtime"),
    );

    let data_dir = dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("app.cavira.files");
    let cache_dir = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("app.cavira.files");

    let app_handle = AppHandle::new();
    let state = AppState::new(data_dir, cache_dir).expect("Failed to initialize app state");

    {
        let _guard = rt.enter();
        quickshare::boot(app_handle.clone(), &state);
        places::boot_watch(app_handle.clone());
    }

    let gtk_app = gtk::Application::builder()
        .application_id("app.cavira.files.native")
        .build();

    let handle_c = app_handle.clone();
    let state_c = state.clone();
    let rt_c = Arc::clone(&rt);
    gtk_app.connect_activate(move |app| {
        if let Some(display) = gdk::Display::default() {
            let screen = display.default_screen();
            let provider = gtk::CssProvider::new();
            let _ = provider.load_from_data(style::APP_CSS.as_bytes());
            gtk::StyleContext::add_provider_for_screen(
                &screen,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        let win = ui::build_window(app, handle_c.clone(), state_c.clone(), Arc::clone(&rt_c));
        win.present();
    });

    gtk_app.run();
}
