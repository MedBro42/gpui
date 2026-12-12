//! Loads and saves the ledger through `window.budgetStore`, which the host page defines.

use gpui::SharedString;
use serde::Deserialize;
use wasm_bindgen::prelude::*;

use crate::{budget_view::Storage, ledger::Ledger};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = budgetStore, js_name = load)]
    async fn js_load() -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_namespace = budgetStore, js_name = save)]
    async fn js_save(json: String) -> Result<JsValue, JsValue>;
}

#[derive(Deserialize)]
struct Loaded {
    ledger: Option<String>,
    warning: Option<String>,
}

pub async fn load() -> (Ledger, Storage, Option<SharedString>) {
    let loaded = match js_load().await {
        Ok(value) => value
            .as_string()
            .ok_or_else(|| "the page returned no data".to_string())
            .and_then(|text| serde_json::from_str::<Loaded>(&text).map_err(|e| e.to_string())),
        Err(error) => Err(format!("{error:?}")),
    };
    let loaded = match loaded {
        Ok(loaded) => loaded,
        Err(error) => {
            log::error!("could not reach budget storage: {error}");
            return (
                Ledger::default(),
                Storage::Memory,
                Some("Storage isn't available here, so changes won't be saved.".into()),
            );
        }
    };
    let warning = loaded.warning.map(SharedString::from);
    match loaded.ledger.as_deref().map(Ledger::from_json) {
        None => (Ledger::default(), Storage::Browser, warning),
        Some(Ok(ledger)) => (ledger, Storage::Browser, warning),
        Some(Err(error)) => {
            log::error!("saved budget is not valid: {error}");
            (
                Ledger::default(),
                Storage::Memory,
                Some(
                    "Your saved budget couldn't be read, so changes won't be saved over it.".into(),
                ),
            )
        }
    }
}

pub async fn save(json: String) -> Result<(), String> {
    js_save(json).await.map(|_| ()).map_err(|error| {
        format!(
            "Could not save: {}",
            error.as_string().unwrap_or_else(|| format!("{error:?}"))
        )
    })
}
