mod budget_view;
mod ledger;
mod text_input;
mod theme;

use gpui::{
    App, AppContext as _, Bounds, SharedString, TaskExt as _, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use gpui_platform::application;

use crate::{
    budget_view::{BudgetView, Quit, Storage},
    ledger::Ledger,
};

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

    application().run(move |cx: &mut App| {
        budget_view::bind_keys(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());

        let bounds = Bounds::centered(None, size(px(1040.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(760.), px(560.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Budget Tracker".into()),
                    ..Default::default()
                }),
                app_id: Some("budget_tracker".into()),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| BudgetView::new(ledger, storage, storage_error, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
