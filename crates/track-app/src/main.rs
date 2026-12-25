// Release builds on Windows run without a console window behind the app (debug builds keep it for logs).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod app;
mod calendar;
mod candidates;
mod core;
mod data;
#[cfg(any(target_family = "wasm", test))]
mod demo;
mod naming;
mod pending;
mod persist;
mod reports;
mod settings;
#[cfg(windows)]
mod single_instance;
mod ui;
#[cfg(target_family = "wasm")]
mod web;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod calendar_tests;
#[cfg(test)]
mod edit_dialog_tests;
#[cfg(test)]
mod candidates_tests;
#[cfg(test)]
mod naming_tests;
#[cfg(test)]
mod reports_tests;
#[cfg(test)]
mod settings_tests;

use gpui::{App, AppContext};
use gpui_component::Root;

fn main() {
    // Windows starts a second copy when asked; bring the running one forward instead. Only for a
    // folder the guard allows (otherwise the app opens to its error page and writes nothing).
    #[cfg(windows)]
    let _instance = {
        let dir = track_core::guard::data_dir_from_env();
        if track_core::guard::dev_guard(&dir).is_ok() {
            match single_instance::acquire(&dir) {
                single_instance::Instance::AlreadyRunning => {
                    single_instance::bring_forward_running();
                    return;
                }
                instance => Some(instance),
            }
        } else {
            None
        }
    };
    #[cfg(not(target_family = "wasm"))]
    let application = gpui_platform::application().with_assets(crate::ui::icons::AppAssets(gpui_kit_assets::Assets::new("")));
    #[cfg(target_family = "wasm")]
    let application = web::application();
    // Clicking the Dock icon with the main window closed opens it again.
    application.on_reopen(|cx| app::show_main_window(None, cx));
    // A finished update leaves the old app and its staging folder beside Track.app; clear them
    // before any window opens (nothing happens outside a real Track.app).
    #[cfg(target_os = "macos")]
    if let Some(app) = track_core::update::current_app_bundle() {
        track_core::self_update::clean_up(&app);
    }
    application.run(|cx: &mut App| {
        gpui_component::init(cx);
        #[cfg(target_family = "wasm")]
        {
            web::mark("track:graphics");
            web::add_fonts(cx);
        }
        let setting = track_core::config::load_config(&track_core::guard::data_dir_from_env()).appearance;
        crate::ui::theme::apply_setting(setting, crate::ui::theme::is_dark(cx.window_appearance()), cx);
        actions::bind_keys(cx);
        actions::set_menus(cx);
        #[cfg(target_os = "macos")]
        actions::register_system_menus();
        cx.on_action(|_: &actions::Quit, cx| cx.quit());
        // From the Track menu even while another window (settings, about) is in front.
        cx.on_action(|_: &actions::ShowAbout, cx| crate::ui::about::open_about(cx));
        cx.on_action(|_: &actions::CheckForUpdates, cx| crate::ui::update::open_update(cx));
        let options = app::main_window_options(cx);
        let opened = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| app::TrackApp::new(window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                // For example started from an SSH session, which has no desktop to show windows on.
                eprintln!("Track のウインドウを開けません: {e:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        // Windows has no Dock or menu bar to bring the main window back: closing it quits.
        if !cfg!(any(target_os = "macos", target_family = "wasm")) {
            cx.on_window_closed(|cx, _| {
                if app::main_window(cx).is_none() {
                    cx.quit();
                }
            })
            .detach();
        }
        cx.activate(true);
    });
}
