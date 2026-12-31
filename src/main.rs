#![allow(dead_code, unused_imports)]
use eframe::egui;
mod model;
mod vars;
mod http;
mod store;
mod postman;
mod execute;
mod snippets;
mod script_tests;
mod graphql;
mod import_curl;
mod import_postman;
mod import_bruno;
mod import_openapi;
mod app;
mod ui;
mod cli;

#[cfg(test)]
mod tests;

pub use model::*;
pub use vars::*;
pub use http::*;
pub use store::*;
pub use postman::*;
pub use execute::*;
pub use snippets::*;
pub use script_tests::*;
pub use graphql::*;
pub use import_curl::*;
pub use import_postman::*;
pub use import_bruno::*;
pub use import_openapi::*;
pub use app::*;
pub use ui::*;
pub use cli::*;

fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--run") {
        std::process::exit(run_cli());
    }
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Brutus",
        native_options,
        Box::new(|cc| {
            apply_theme(cc);
            Ok(Box::new(App::new()))
        }),
    )
}

