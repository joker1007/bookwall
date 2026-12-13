# Installs the viewer with its desktop entry and icon.
#   make install                  # into ~/.local
#   make install PREFIX=/usr/local
PREFIX ?= $(HOME)/.local
DESTDIR ?=
APP_ID := net.joker1007.bookwall.Viewer

bindir := $(DESTDIR)$(PREFIX)/bin
appdir := $(DESTDIR)$(PREFIX)/share/applications
icondir := $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps

.PHONY: build install uninstall

build:
	cargo build --release --locked

install: build
	install -Dm755 target/release/bookwall-viewer $(bindir)/bookwall-viewer
	install -Dm644 data/$(APP_ID).desktop $(appdir)/$(APP_ID).desktop
	install -Dm644 data/$(APP_ID).svg $(icondir)/$(APP_ID).svg
	-update-desktop-database $(appdir)
	-gtk4-update-icon-cache -q -t -f $(DESTDIR)$(PREFIX)/share/icons/hicolor 2>/dev/null \
		|| gtk-update-icon-cache -q -t -f $(DESTDIR)$(PREFIX)/share/icons/hicolor

uninstall:
	rm -f $(bindir)/bookwall-viewer $(appdir)/$(APP_ID).desktop $(icondir)/$(APP_ID).svg
	-update-desktop-database $(appdir)
