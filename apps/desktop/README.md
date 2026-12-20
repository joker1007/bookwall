# Bookwall Desktop

[日本語版 README はこちら / Japanese README](./README-ja.md)

A native viewer for Linux (Wayland). It browses the OPDS feeds of Bookwall servers and opens local zip / cbz / epub / pdf files and image directories directly.

## Stack

- Rust + GTK4 / libadwaita (`relm4`)
- `crates/bookwall-core`: the core, independent of GTK (format detection, page sources, reader logic, OPDS, persistence)
- `crates/bookwall-pdf-poppler`: PDF rendering with Poppler (implements the core's `PdfRenderer`)
- `crates/bookwall-viewer`: the GTK application
- `crates/bookwall-test-support`: an HTTP / HTTPS server for tests
- EPUB runs the foliate-js reader shared with the Android app (`apps/shared/foliate`) on WebKitGTK. The core's `epub` module holds its protocol and state

## Build requirements

- Rust 1.93 or later
- Development packages of GTK 4.14 or later and libadwaita 1.5 or later
- Development package of poppler-glib (PDF support, feature `poppler`)
- Development package of WebKitGTK 6.0 (EPUB support, feature `webkit`)

Server passwords are stored in the Secret Service (GNOME Keyring, KWallet and the like; feature `keyring`).

These features are on by default and can be left out one by one, as in `--no-default-features --features webkit`.

Poppler is licensed under the GPL, so a binary built with the default features is distributed under the GPL.

```sh
cargo build --release
cargo test       # UI tests need a Wayland display (no window is shown)
cargo test -p bookwall-viewer --test keyring -- --ignored   # writes to the real keyring
cargo clippy --all-targets -- -D warnings
```

## Install

```sh
make install                    # binary, desktop entry and icon into ~/.local
make install PREFIX=/usr/local
make uninstall
```

The desktop entry is associated with cbz / zip / epub / pdf files, images and directories, so they can be opened from the file manager's "Open With".

## Usage

```sh
bookwall-viewer                          # the library window
bookwall-viewer book.cbz other.epub      # open each path in a reader
bookwall-viewer --page 12 --fullscreen book.pdf
bookwall-viewer scans/003.png            # open the image's directory, starting at 003.png
bookwall-viewer scans/                   # open the images of a directory as pages
```

When an instance is already running, new windows open in that process.

EPUBs can be read with another color scheme, font, text size or writing direction. The preferences (Ctrl+,) set the reader settings books start with and how EPUB text is shown.

## Servers

OPDS servers are registered from the library window. Basic authentication and API tokens (Bearer) are supported, and self-signed certificates can be allowed per server. The allowance and the credentials apply only to that server's host and port, never to other hosts a feed links to. A server can be set to connect automatically, which opens its catalog when the library starts.

Opening a registered server browses its catalog, in a grid or a list, with a sidebar (shown or hidden with F9) that leads to the sections of the catalog and the server's libraries, as in the web client, with sorting and the filters the feed offers. Books streamed page by page (OPDS-PSE) are read as their pages are fetched; EPUBs are downloaded first. A streamed CBZ is downloaded whole in the background, and its pages are read from the file once it arrives. Fetched pages, covers and book files are cached on disk, and the oldest are removed once the cache exceeds its limit (10 GiB by default, set in the configuration file). The header bar shows how much the cache holds, and books whose files are kept carry a check mark.

Reading positions (the page, or the CFI of an EPUB) sync with a Bookwall server. A book resumes from wherever it was read furthest, on this machine or on the server, and the position is sent to the server as you read. A click selects a book, and a double-click or Enter opens it. Several books can be selected and added to the favorites or to a collection at once. The details page of a book shows its metadata and the other volumes of its series, and leads to the feeds of its authors and its series. The details of the selected book can also be shown in a pane beside the feed.

Going on past the last page opens the next book: the next volume of its series for a server's book in a series, the next one in the feed's order for another server's book, the next one in the same directory for a local book.

## Where data is kept

- Reading positions, per-book settings, EPUB display settings and registered servers: `$XDG_DATA_HOME/bookwall/bookwall.db` (SQLite)
- The cache of pages, covers and EPUBs fetched from servers: `$XDG_CACHE_HOME/bookwall/remote`
- Server passwords and tokens: the desktop keyring. Where no keyring is available they are kept only while the viewer runs
- Click zones, key bindings and the cache size: `$XDG_CONFIG_HOME/bookwall/config.toml`

## Configuration file

```toml
# What the left and right click zones do, written for left-to-right reading;
# the sides swap for right-to-left reading.
# none / toggle-menu / previous / next / previous-single / next-single /
# previous-continuous / next-continuous
[click_zones]
left = "previous"
right = "next"

# Keys per action (GTK accelerator syntax). Only the actions listed replace their defaults.
[keys]
next-page = ["space", "j"]
toggle-fullscreen = "F11"
show-thumbnails = []          # no key

# Disk space for pages, covers and books fetched from servers, in GiB (10 by default).
[cache]
size_gib = 10
```

Click zones can also be changed in the reader's settings panel. The keyboard button in the header bars, or Ctrl+?, lists the shortcuts in use. The actions that take keys and their defaults are listed in `DEFAULT_ACCELS` in `crates/bookwall-viewer/src/app.rs`.

## Testing

The core is covered by unit tests and the UI by tests in the Robot pattern (`crates/bookwall-viewer/tests/robot`). The robot drives the application through GActions and component state, without putting a window on screen.
