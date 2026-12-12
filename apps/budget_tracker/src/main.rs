#![cfg_attr(target_family = "wasm", no_main)]

mod budget_view;
mod ledger;
mod text_input;
mod theme;
#[cfg(target_family = "wasm")]
mod web_storage;

use gpui::{
    App, AppContext as _, Bounds, SharedString, TaskExt as _, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};

use crate::{
    budget_view::{BudgetView, Quit, Storage},
    ledger::Ledger,
};

fn open_budget_window(
    ledger: Ledger,
    storage: Storage,
    storage_error: Option<SharedString>,
    cx: &mut App,
) {
    budget_view::bind_keys(cx);
    cx.on_action(|_: &Quit, cx| cx.quit());

    let bounds = Bounds::centered(None, size(px(1040.), px(720.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(320.), px(480.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Budget Tracker".into()),
                ..Default::default()
            }),
            app_id: Some("budget_tracker".into()),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| BudgetView::new(ledger, storage, storage_error, window, cx)),
    )
    .detach_and_log_err(cx);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    cx.activate(true);
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    env_logger::init();

    let (ledger, storage, storage_error) = match ledger::default_data_path() {
        Some(path) => match Ledger::load(&path) {
            Ok(ledger) => (ledger, Storage::File(path), None),
            Err(error) => {
                log::error!("{error:#}");
                let message = format!(
                    "{error:#}. Changes won't be saved until the file is fixed or removed."
                );
                (
                    Ledger::default(),
                    Storage::Memory,
                    Some(SharedString::from(message)),
                )
            }
        },
        None => (
            Ledger::default(),
            Storage::Memory,
            Some("No data folder was found, so changes won't be saved.".into()),
        ),
    };

    gpui_platform::application()
        .run(move |cx: &mut App| open_budget_window(ledger, storage, storage_error, cx));
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    use std::borrow::Cow;

    gpui_platform::web_init();
    gpui_platform::single_threaded_web().run(|cx: &mut App| {
        let fonts = vec![
            Cow::Borrowed(
                include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf")
                    .as_slice(),
            ),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            log::error!("failed to load fonts: {error:#}");
        }
        cx.spawn(async move |cx| {
            let (ledger, storage, storage_error) = web_storage::load().await;
            cx.update(|cx| open_budget_window(ledger, storage, storage_error, cx));
        })
        .detach();
    });
}
