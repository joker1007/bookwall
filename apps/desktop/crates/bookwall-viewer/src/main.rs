use clap::Parser;
use relm4::gtk::glib;

use bookwall_viewer::{app, cli::Cli};

fn main() -> glib::ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    // Rejects bad arguments and answers --help in the invoking process; the
    // arguments are parsed again by whichever instance ends up handling them.
    Cli::parse();
    app::run()
}
