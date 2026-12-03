mod cli;
mod cursors;
mod desktop;
mod settings;
mod store;
mod themes;
mod ui;

use adw::prelude::*;

pub const APP_ID: &str = "dev.lookbook.Lookbook";

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = cli::run(&args[1..]) {
        return code;
    }
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(ui::window::build);
    // Arguments were handled above, so GTK doesn't need to see them.
    if app.run_with_args(&args[..1]) == gtk::glib::ExitCode::SUCCESS {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
