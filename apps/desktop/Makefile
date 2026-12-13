# Installs the viewer with its desktop entry and icon.
#   make install                  # into ~/.local
#   make install PREFIX=/usr/local
PREFIX ?= $(HOME)/.local
DESTDIR ?=
APP_ID := net.joker1007.bookwall.Viewer

bindir := $(DESTDIR)$(PREFIX)/bin
appdir := $(DESTDIR)$(PREFIX)/share/applications
hicolor := $(DESTDIR)$(PREFIX)/share/icons/hicolor
icondir := $(hicolor)/scalable/apps

# Only a theme directory with an index, such as /usr/share/icons/hicolor, has
# an icon cache. Icons under ~/.local are found without one.
define update-icon-cache
	-if [ -f $(hicolor)/index.theme ]; then \
		gtk4-update-icon-cache -q -f $(hicolor) 2>/dev/null || gtk-update-icon-cache -q -f $(hicolor); \
	fi
endef

.PHONY: build install uninstall

build:
	cargo build --release --locked

install: build
	install -Dm755 target/release/bookwall-viewer $(bindir)/bookwall-viewer
	install -Dm644 data/$(APP_ID).desktop $(appdir)/$(APP_ID).desktop
	install -Dm644 data/$(APP_ID).svg $(icondir)/$(APP_ID).svg
	-update-desktop-database $(appdir)
	$(update-icon-cache)

uninstall:
	rm -f $(bindir)/bookwall-viewer $(appdir)/$(APP_ID).desktop $(icondir)/$(APP_ID).svg
	-update-desktop-database $(appdir)
	$(update-icon-cache)
