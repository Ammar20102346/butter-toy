PREFIX ?= $(HOME)/.local
DESTDIR ?=
BIN := target/release/butter-toy
DATADIR := $(PREFIX)/share
DOCDIR := $(DATADIR)/doc/butter-toy
ICONDIR := $(DATADIR)/icons/hicolor/scalable/apps
APPSDIR := $(DATADIR)/applications

.PHONY: build test install uninstall clean preview run

build:
	cargo build --release

test:
	cargo test

# Installs the binary, icon, desktop entry and docs under $(PREFIX).
# It does NOT touch your Hyprland configuration or create a config file.
install: build
	install -d "$(DESTDIR)$(PREFIX)/bin"
	install -m 0755 "$(BIN)" "$(DESTDIR)$(PREFIX)/bin/butter-toy"
	install -d "$(DESTDIR)$(ICONDIR)"
	install -m 0644 assets/butter-toy.svg "$(DESTDIR)$(ICONDIR)/butter-toy.svg"
	install -d "$(DESTDIR)$(APPSDIR)"
	sed 's|^Exec=butter-toy |Exec=$(PREFIX)/bin/butter-toy |' assets/butter-toy.desktop > "$(DESTDIR)$(APPSDIR)/butter-toy.desktop"
	chmod 0644 "$(DESTDIR)$(APPSDIR)/butter-toy.desktop"
	install -d "$(DESTDIR)$(DOCDIR)/examples"
	install -m 0644 README.md "$(DESTDIR)$(DOCDIR)/README.md"
	install -m 0644 examples/hyprland.conf "$(DESTDIR)$(DOCDIR)/examples/hyprland.conf"
	install -m 0644 examples/hyprland.lua "$(DESTDIR)$(DOCDIR)/examples/hyprland.lua"
	install -m 0644 examples/config.toml "$(DESTDIR)$(DOCDIR)/examples/config.toml"
	install -d "$(DESTDIR)$(DOCDIR)/docs"
	install -m 0644 docs/*.png docs/*.gif docs/*.mp4 "$(DESTDIR)$(DOCDIR)/docs/"
	@if command -v gtk-update-icon-cache >/dev/null 2>&1; then gtk-update-icon-cache -q -t -f "$(DESTDIR)$(DATADIR)/icons/hicolor" 2>/dev/null || true; fi
	@echo "Installed butter-toy to $(DESTDIR)$(PREFIX)/bin/butter-toy"
	@echo "Hyprland was NOT modified. See $(DESTDIR)$(DOCDIR)/README.md and examples/."

# Removes installed files. Your config and Hyprland setup are left untouched.
uninstall:
	rm -f "$(DESTDIR)$(PREFIX)/bin/butter-toy"
	rm -f "$(DESTDIR)$(ICONDIR)/butter-toy.svg"
	rm -f "$(DESTDIR)$(APPSDIR)/butter-toy.desktop"
	rm -rf "$(DESTDIR)$(DOCDIR)"
	-rmdir "$(DESTDIR)$(APPSDIR)" "$(DESTDIR)$(ICONDIR)" 2>/dev/null || true
	@echo "Uninstalled butter-toy. Config (~/.config/butter-toy) was kept; remove it manually if you want."

preview: build
	./$(BIN) preview --skin classic --state menu --out butter-toy-preview.png

run: build
	./$(BIN) toggle

clean:
	cargo clean
