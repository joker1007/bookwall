//! Command line of the viewer.

use std::num::NonZeroU32;
use std::path::PathBuf;

use clap::Parser;

/// Bookwall desktop viewer.
#[derive(Debug, Clone, Parser)]
#[command(name = "bookwall-viewer", version)]
pub struct Cli {
    /// Books to open: zip, cbz, epub or pdf files, an image, or a directory of images.
    /// Opens the library when omitted.
    pub paths: Vec<PathBuf>,

    /// Page to start on, counted from 1.
    #[arg(long, value_name = "N")]
    pub page: Option<NonZeroU32>,

    /// Open the reader fullscreen.
    #[arg(long)]
    pub fullscreen: bool,
}
