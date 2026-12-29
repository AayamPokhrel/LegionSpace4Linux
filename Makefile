PREFIX ?= /usr/local
BINDIR ?= $(PREFIX)/bin
DATADIR ?= $(PREFIX)/share
SYSTEMDDIR ?= /usr/lib/systemd/system
DBUSCONFDIR ?= /usr/share/dbus-1/system.d
DBUSSERVICEDIR ?= /usr/share/dbus-1/system-services
POLKITDIR ?= /usr/share/polkit-1/actions

TARGET_DIR = target/release

.PHONY: all build build-cli build-gui build-daemon check-deps test clean install install-user uninstall package-arch package-universal packages

all: build

check-deps:
	@./install.sh --check-deps

build: check-deps
	@echo "==> Building LegionSpace4Linux (CLI, GUI, legiond) in release mode..."
	cargo build --release --locked
	@echo "==> Binaries built successfully in $(TARGET_DIR)"

build-cli:
	cargo build --release --locked -p legion-cli

build-gui:
	cargo build --release --locked -p legionspace-gui

build-daemon:
	cargo build --release --locked -p legiond

test:
	cargo test --locked

clean:
	cargo clean
	rm -rf dist

install:
	@PREFIX=$(PREFIX) ./install.sh

install-user: build
	@echo "==> Installing unprivileged CLI & GUI to $(HOME)/.local/bin..."
	install -d -m 755 $(HOME)/.local/bin $(HOME)/.local/share/applications $(HOME)/.local/share/icons/hicolor/scalable/apps
	install -m 755 $(TARGET_DIR)/legion-cli $(HOME)/.local/bin/legion-cli
	install -m 755 $(TARGET_DIR)/legionctl $(HOME)/.local/bin/legionctl
	install -m 755 $(TARGET_DIR)/legionspace $(HOME)/.local/bin/legionspace
	ln -sf legionspace $(HOME)/.local/bin/legion-gui
	install -m 644 desktop/legion-space.desktop $(HOME)/.local/share/applications/legion-space.desktop
	install -m 644 desktop/legion-space.svg $(HOME)/.local/share/icons/hicolor/scalable/apps/legion-space.svg
	@command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database $(HOME)/.local/share/applications 2>/dev/null || true
	@command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t $(HOME)/.local/share/icons/hicolor 2>/dev/null || true
	@echo "==> Note: run 'sudo ./install.sh' to install legiond (D-Bus/Polkit daemon) and system launcher."

uninstall:
	@PREFIX=$(PREFIX) ./uninstall.sh

package-universal:
	@./scripts/build-packages.sh --universal-only

package-arch:
	@./scripts/build-packages.sh --arch-only

packages:
	@./scripts/build-packages.sh
