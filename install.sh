#!/usr/bin/env bash
# ==============================================================================
# Universal Linux Installer for LegionSpace4Linux (v1.7.1)
#
# Supports:
#   - Prebuilt universal binary package (auto-detected when ./bin/legiond exists)
#   - Standalone source repository builds (requires Rust/Cargo + GUI dev libs)
#   - Security model: privileged `legiond` D-Bus/Polkit daemon (zero 0666 udev rules)
#
# Supported package managers for automatic dependency installation:
#   Arch (pacman), Debian/Ubuntu (apt-get), Fedora (dnf),
#   openSUSE (zypper), Void (xbps-install), Alpine (apk)
#
# Flags:
#   --check-deps        Verify required dependencies and exit
#   --no-install-deps   Fail immediately if any dependency is missing
#   --user              Install unprivileged CLI/GUI only to ~/.local/bin
#   --prefix <path>     Install prefix (default: /usr/local; e.g. /usr)
# ==============================================================================
set -euo pipefail

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
CYAN='\033[0;36m'
BOLD='\033[1m'
NC='\033[0m'

CHECK_DEPS_ONLY=false
AUTO_INSTALL_DEPS=true
FORCE_USER=false
PREFIX="${PREFIX:-/usr/local}"

while [ $# -gt 0 ]; do
    case "$1" in
        --check-deps)
            CHECK_DEPS_ONLY=true
            ;;
        --no-install-deps)
            AUTO_INSTALL_DEPS=false
            ;;
        --user)
            FORCE_USER=true
            ;;
        --prefix)
            shift
            [ $# -gt 0 ] || { echo "Error: --prefix requires a path" >&2; exit 1; }
            PREFIX="$1"
            ;;
        -h|--help)
            sed -n '2,19p' "${BASH_SOURCE[0]}"
            exit 0
            ;;
        *)
            echo "Unknown option: $1 (see --help)" >&2
            exit 1
            ;;
    esac
    shift
done

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Detect whether this is a prebuilt universal binary package or a source repo
PREBUILT=false
if [ -x "${REPO_DIR}/bin/legion-cli" ] && [ -x "${REPO_DIR}/bin/legionctl" ] \
   && [ -x "${REPO_DIR}/bin/legionspace" ] && [ -x "${REPO_DIR}/bin/legiond" ]; then
    PREBUILT=true
fi

IS_ROOT=false
if [ "$(id -u)" -eq 0 ] && [ "$FORCE_USER" = false ]; then
    IS_ROOT=true
fi

REAL_USER="${SUDO_USER:-$USER}"
REAL_HOME=$(getent passwd "$REAL_USER" | cut -d: -f6 || echo "/home/$REAL_USER")

echo -e "${CYAN}${BOLD}========================================================================${NC}"
echo -e "${CYAN}${BOLD}   LegionSpace4Linux Universal Installer (v1.7.1)                       ${NC}"
echo -e "${CYAN}${BOLD}========================================================================${NC}"
echo -e "  ${BLUE}Mode:${NC}            $( [ "$PREBUILT" = true ] && echo 'Prebuilt binary bundle' || echo 'Build from source' )"
echo -e "  ${BLUE}Target User:${NC}     ${BOLD}${REAL_USER}${NC} (${REAL_HOME})"
echo -e "  ${BLUE}Install Prefix:${NC}  ${BOLD}${PREFIX}${NC}"
echo -e "  ${BLUE}Privilege:${NC}       $( [ "$IS_ROOT" = true ] && echo "${GREEN}${BOLD}Root (System + legiond daemon)${NC}" || echo "${YELLOW}${BOLD}User (~/.local/bin only)${NC}" )"
echo ""

# ------------------------------------------------------------------------------
# Distro & Dependency Management
# ------------------------------------------------------------------------------
detect_distro() {
    if command -v pacman &>/dev/null; then
        echo "arch"
    elif command -v apt-get &>/dev/null; then
        echo "debian"
    elif command -v dnf &>/dev/null; then
        echo "fedora"
    elif command -v zypper &>/dev/null; then
        echo "suse"
    elif command -v xbps-install &>/dev/null; then
        echo "void"
    elif command -v apk &>/dev/null; then
        echo "alpine"
    else
        echo "unknown"
    fi
}

DISTRO="$(detect_distro)"

has_lib() {
    local pc_name="$1"
    local so_pattern="$2"
    if [ "$PREBUILT" = false ] && command -v pkg-config &>/dev/null && pkg-config --exists "$pc_name" 2>/dev/null; then
        return 0
    fi
    if [ "$PREBUILT" = true ] && command -v ldconfig &>/dev/null && ldconfig -p 2>/dev/null | grep -qE "$so_pattern"; then
        return 0
    fi
    if command -v pkg-config &>/dev/null && pkg-config --exists "$pc_name" 2>/dev/null; then
        return 0
    fi
    if [ "$PREBUILT" = true ]; then
        for dir in /usr/lib /usr/lib64 /lib /lib64 /usr/lib/x86_64-linux-gnu /usr/lib/aarch64-linux-gnu; do
            if compgen -G "${dir}/${so_pattern%%|*}*" >/dev/null 2>&1; then
                return 0
            fi
        done
    fi
    return 1
}

MISSING_CMDS=()
MISSING_PKGS=()
OPTIONAL_MISSING=()

collect_missing_deps() {
    MISSING_CMDS=()
    MISSING_PKGS=()
    OPTIONAL_MISSING=()

    add_pkg() {
        local arch="$1" deb="$2" fed="$3" suse="$4" void="$5" alpine="$6"
        local p=""
        case "$DISTRO" in
            arch)   p="$arch" ;;
            debian) p="$deb" ;;
            fedora) p="$fed" ;;
            suse)   p="$suse" ;;
            void)   p="$void" ;;
            alpine) p="$alpine" ;;
        esac
        if [ -n "$p" ]; then
            for word in $p; do
                local seen=false
                for existing in "${MISSING_PKGS[@]:-}"; do
                    [ "$existing" = "$word" ] && seen=true && break
                done
                [ "$seen" = false ] && MISSING_PKGS+=("$word")
            done
        fi
    }

    # Build-only toolchain (skipped for prebuilt universal binary bundle)
    if [ "$PREBUILT" = false ]; then
        if ! command -v cargo &>/dev/null || ! command -v rustc &>/dev/null; then
            MISSING_CMDS+=("cargo/rustc")
            add_pkg "rust" "cargo rustc" "cargo rust" "cargo rust" "rust cargo" "rust cargo"
        fi
        if ! command -v pkg-config &>/dev/null; then
            MISSING_CMDS+=("pkg-config")
            add_pkg "pkgconf" "pkg-config" "pkgconf-pkg-config" "pkgconf-pkg-config" "pkg-config" "pkgconf"
        fi
    fi

    # Required GUI libraries (dev headers when building from source, shared libs when prebuilt)
    if ! has_lib "wayland-client" "libwayland-client\.so"; then
        MISSING_CMDS+=("wayland-client")
        add_pkg "wayland" "libwayland-dev" "wayland-devel" "wayland-devel" "wayland-devel" "wayland-dev"
    fi
    if ! has_lib "xkbcommon" "libxkbcommon\.so"; then
        MISSING_CMDS+=("libxkbcommon")
        add_pkg "libxkbcommon" "libxkbcommon-dev" "libxkbcommon-devel" "libxkbcommon-devel" "libxkbcommon-devel" "libxkbcommon-dev"
    fi
    if ! has_lib "egl" "libEGL\.so"; then
        MISSING_CMDS+=("libEGL/libglvnd")
        add_pkg "libglvnd" "libegl-dev" "libglvnd-devel" "Mesa-libEGL-devel" "libglvnd-devel" "mesa-dev"
    fi
    if ! has_lib "vulkan" "libvulkan\.so"; then
        MISSING_CMDS+=("vulkan-loader")
        add_pkg "vulkan-icd-loader" "libvulkan-dev" "vulkan-loader-devel" "vulkan-devel" "vulkan-loader-devel" "vulkan-loader-dev"
    fi
    if ! has_lib "x11" "libX11\.so"; then
        MISSING_CMDS+=("libX11")
        add_pkg "libx11" "libx11-dev" "libX11-devel" "libX11-devel" "libX11-devel" "libx11-dev"
    fi
    if ! has_lib "xcursor" "libXcursor\.so"; then
        MISSING_CMDS+=("libXcursor")
        add_pkg "libxcursor" "libxcursor-dev" "libXcursor-devel" "libXcursor-devel" "libXcursor-devel" "libxcursor-dev"
    fi
    if ! has_lib "xrandr" "libXrandr\.so"; then
        MISSING_CMDS+=("libXrandr")
        add_pkg "libxrandr" "libxrandr-dev" "libXrandr-devel" "libXrandr-devel" "libXrandr-devel" "libxrandr-dev"
    fi
    if ! has_lib "xi" "libXi\.so"; then
        MISSING_CMDS+=("libXi")
        add_pkg "libxi" "libxi-dev" "libXi-devel" "libXi-devel" "libXi-devel" "libxi-dev"
    fi

    # Required daemon & desktop runtime tools
    if ! command -v pkcheck &>/dev/null; then
        MISSING_CMDS+=("polkit")
        add_pkg "polkit" "polkitd" "polkit" "polkit" "polkit" "polkit"
    fi
    if ! command -v busctl &>/dev/null; then
        MISSING_CMDS+=("dbus/systemd")
        add_pkg "systemd" "systemd" "systemd" "systemd" "dbus" "dbus"
    fi
    if ! command -v gsettings &>/dev/null; then
        MISSING_CMDS+=("gsettings")
        add_pkg "glib2" "libglib2.0-bin" "glib2" "glib2-tools" "glib" "glib"
    fi
    if ! command -v update-desktop-database &>/dev/null; then
        MISSING_CMDS+=("update-desktop-database")
        add_pkg "desktop-file-utils" "desktop-file-utils" "desktop-file-utils" "desktop-file-utils" "desktop-file-utils" "desktop-file-utils"
    fi
    if ! command -v gtk-update-icon-cache &>/dev/null; then
        MISSING_CMDS+=("gtk-update-icon-cache")
        add_pkg "gtk-update-icon-cache" "gtk-update-icon-cache" "gtk-update-icon-cache" "gtk3-tools" "gtk-update-icon-cache" "gtk-update-icon-cache"
    fi

    # NVIDIA runtime tools (required when an NVIDIA GPU is present)
    if grep -qsi "0x10de" /sys/bus/pci/devices/*/vendor 2>/dev/null; then
        if ! command -v nvidia-smi &>/dev/null; then
            MISSING_CMDS+=("nvidia-smi")
            add_pkg "nvidia-utils" "nvidia-utils" "xorg-x11-drv-nvidia" "" "nvidia" ""
        fi
        if ! command -v nvidia-settings &>/dev/null; then
            MISSING_CMDS+=("nvidia-settings")
            add_pkg "nvidia-settings" "nvidia-settings" "nvidia-settings" "" "nvidia-settings" ""
        fi
    fi

    if ! command -v powerprofilesctl &>/dev/null; then
        OPTIONAL_MISSING+=("power-profiles-daemon")
    fi
}

install_missing_deps() {
    [ "${#MISSING_PKGS[@]}" -eq 0 ] && return 0

    local pkg_list="${MISSING_PKGS[*]}"
    echo -e "      ${YELLOW}Missing required packages for ${DISTRO}:${NC} ${BOLD}${pkg_list}${NC}"

    if [ "$AUTO_INSTALL_DEPS" = false ]; then
        echo -e "      ${RED}[FAIL] --no-install-deps set; refusing to install with missing dependencies.${NC}" >&2
        return 1
    fi

    local cmd=()
    case "$DISTRO" in
        arch)   cmd=(pacman -S --needed --noconfirm "${MISSING_PKGS[@]}") ;;
        debian) cmd=(apt-get install -y "${MISSING_PKGS[@]}") ;;
        fedora) cmd=(dnf install -y "${MISSING_PKGS[@]}") ;;
        suse)   cmd=(zypper --non-interactive install "${MISSING_PKGS[@]}") ;;
        void)   cmd=(xbps-install -Sy "${MISSING_PKGS[@]}") ;;
        alpine) cmd=(apk add --no-cache "${MISSING_PKGS[@]}") ;;
        *)
            echo -e "      ${RED}[FAIL] Unknown package manager. Install manually: ${MISSING_CMDS[*]}${NC}" >&2
            return 1
            ;;
    esac

    if [ "$(id -u)" -eq 0 ]; then
        echo -e "      Running: ${BOLD}${cmd[*]}${NC}"
        [ "$DISTRO" = "debian" ] && apt-get update
        "${cmd[@]}"
    else
        echo -e "      ${RED}[FAIL] Missing dependencies require root privileges to install.${NC}" >&2
        echo -e "      Re-run with sudo, or install them manually:" >&2
        echo -e "        ${YELLOW}sudo ${cmd[*]}${NC}" >&2
        return 1
    fi
}

# ------------------------------------------------------------------------------
# 0. Dependency Gate (Mandatory)
# ------------------------------------------------------------------------------
echo -e "${CYAN}${BOLD}[0/4] Checking required dependencies (${DISTRO})...${NC}"
collect_missing_deps
if [ "${#MISSING_CMDS[@]}" -gt 0 ]; then
    echo -e "      ${YELLOW}Missing required dependencies:${NC} ${MISSING_CMDS[*]}"
    if [ "$CHECK_DEPS_ONLY" = true ]; then
        echo -e "      ${RED}[FAIL] Install missing packages: ${MISSING_PKGS[*]}${NC}" >&2
        exit 1
    fi
    install_missing_deps || exit 1
    collect_missing_deps
    if [ "${#MISSING_CMDS[@]}" -gt 0 ]; then
        echo -e "      ${RED}[FAIL] Dependencies still missing: ${MISSING_CMDS[*]}${NC}" >&2
        echo -e "      ${RED}Installation aborted — refusing to install without required dependencies.${NC}" >&2
        exit 1
    fi
fi
echo -e "      ${GREEN}[OK] All required dependencies verified.${NC}"
if [ "${#OPTIONAL_MISSING[@]}" -gt 0 ]; then
    echo -e "      ${BLUE}[INFO] Optional recommended packages: ${OPTIONAL_MISSING[*]}${NC}"
fi

[ "$CHECK_DEPS_ONLY" = true ] && exit 0

# ------------------------------------------------------------------------------
# 1. Obtain Binaries (Prebuilt or Build From Source)
# ------------------------------------------------------------------------------
echo -e "${CYAN}${BOLD}[1/4] Preparing release binaries...${NC}"
if [ "$PREBUILT" = true ]; then
    BIN_SRC="${REPO_DIR}/bin"
    echo -e "      ${GREEN}[OK] Using prebuilt standalone binaries from ${BIN_SRC}.${NC}"
else
    cd "${REPO_DIR}"
    if [ "$IS_ROOT" = true ] && [ "$REAL_USER" != "root" ] && command -v sudo &>/dev/null; then
        sudo -u "$REAL_USER" cargo build --release --locked
    else
        cargo build --release --locked
    fi
    BIN_SRC="${REPO_DIR}/target/release"
    echo -e "      ${GREEN}[OK] Release binaries compiled cleanly.${NC}"
fi

CLI_BIN="${BIN_SRC}/legion-cli"
CTL_BIN="${BIN_SRC}/legionctl"
GUI_BIN="${BIN_SRC}/legionspace"
DAEMON_BIN="${BIN_SRC}/legiond"

# ------------------------------------------------------------------------------
# 2. Install Binaries & Desktop Entry (Single Source of Truth)
# ------------------------------------------------------------------------------
echo -e "${CYAN}${BOLD}[2/4] Installing binaries and desktop launcher...${NC}"
if [ "$IS_ROOT" = true ]; then
    BIN_DEST="${PREFIX}/bin"
    APP_DEST="${PREFIX}/share/applications"
    ICON_DEST="${PREFIX}/share/icons/hicolor/scalable/apps"

    install -d -m 755 "$BIN_DEST" "$APP_DEST" "$ICON_DEST"
    install -m 755 "$CLI_BIN" "${BIN_DEST}/legion-cli"
    install -m 755 "$CTL_BIN" "${BIN_DEST}/legionctl"
    install -m 755 "$GUI_BIN" "${BIN_DEST}/legionspace"
    ln -sf legionspace "${BIN_DEST}/legion-gui"
    install -m 755 "$DAEMON_BIN" "${BIN_DEST}/legiond"

    rm -f "${BIN_DEST}/.legionspace-unwrapped"

    install -m 644 "${REPO_DIR}/desktop/legion-space.desktop" "${APP_DEST}/legion-space.desktop"
    install -m 644 "${REPO_DIR}/desktop/legion-space.svg" "${ICON_DEST}/legion-space.svg"

    # Remove stale duplicate user-level copies if present
    if [ -d "${REAL_HOME}" ] && [ "$REAL_USER" != "root" ]; then
        rm -f "${REAL_HOME}/.local/bin/legion-cli" \
              "${REAL_HOME}/.local/bin/legionctl" \
              "${REAL_HOME}/.local/bin/legionspace" \
              "${REAL_HOME}/.local/bin/legion-gui" \
              "${REAL_HOME}/.local/bin/.legionspace-unwrapped" \
              "${REAL_HOME}/.local/share/applications/legion-space.desktop" \
              "${REAL_HOME}/.local/share/icons/hicolor/scalable/apps/legion-space.svg"
        [ -d "${REAL_HOME}/.local/share/applications" ] && update-desktop-database "${REAL_HOME}/.local/share/applications" 2>/dev/null || true
        [ -d "${REAL_HOME}/.local/share/icons/hicolor" ] && gtk-update-icon-cache -f -t "${REAL_HOME}/.local/share/icons/hicolor" 2>/dev/null || true
    fi

    update-desktop-database "$APP_DEST" 2>/dev/null || true
    gtk-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" 2>/dev/null || true
    echo -e "      ${GREEN}[OK] Installed to ${BIN_DEST} and ${APP_DEST}${NC}"
else
    BIN_DEST="${REAL_HOME}/.local/bin"
    APP_DEST="${REAL_HOME}/.local/share/applications"
    ICON_DEST="${REAL_HOME}/.local/share/icons/hicolor/scalable/apps"

    install -d -m 755 "$BIN_DEST" "$APP_DEST" "$ICON_DEST"
    install -m 755 "$CLI_BIN" "${BIN_DEST}/legion-cli"
    install -m 755 "$CTL_BIN" "${BIN_DEST}/legionctl"
    install -m 755 "$GUI_BIN" "${BIN_DEST}/legionspace"
    ln -sf legionspace "${BIN_DEST}/legion-gui"
    rm -f "${BIN_DEST}/.legionspace-unwrapped"
    install -m 644 "${REPO_DIR}/desktop/legion-space.desktop" "${APP_DEST}/legion-space.desktop"
    install -m 644 "${REPO_DIR}/desktop/legion-space.svg" "${ICON_DEST}/legion-space.svg"
    update-desktop-database "$APP_DEST" 2>/dev/null || true
    gtk-update-icon-cache -f -t "${REAL_HOME}/.local/share/icons/hicolor" 2>/dev/null || true
    echo -e "      ${GREEN}[OK] Installed user CLI/GUI to ${BIN_DEST} (run with sudo for legiond daemon)${NC}"
fi

# ------------------------------------------------------------------------------
# 3. Install D-Bus, Polkit, systemd legiond & Ensure Safe Permissions
# ------------------------------------------------------------------------------
echo -e "${CYAN}${BOLD}[3/4] Installing legiond (D-Bus + Polkit + systemd)...${NC}"
if [ "$IS_ROOT" = true ]; then
    install -d -m 755 /usr/share/dbus-1/system.d /usr/share/dbus-1/system-services /usr/share/polkit-1/actions /usr/lib/systemd/system
    install -m 644 "${REPO_DIR}/data/org.legionspace.Legion1.conf" /usr/share/dbus-1/system.d/org.legionspace.Legion1.conf
    install -m 644 "${REPO_DIR}/data/org.legionspace.Legion1.service" /usr/share/dbus-1/system-services/org.legionspace.Legion1.service
    install -m 644 "${REPO_DIR}/data/org.legionspace.legion.policy" /usr/share/polkit-1/actions/org.legionspace.legion.policy

    # Rewrite ExecStart to match chosen PREFIX
    sed "s|^ExecStart=.*|ExecStart=${PREFIX}/bin/legiond|" "${REPO_DIR}/data/legiond.service" \
        > /usr/lib/systemd/system/legiond.service
    chmod 644 /usr/lib/systemd/system/legiond.service

    # Remove legacy unsafe 0666 udev rule if upgrading from an older version
    if [ -f /etc/udev/rules.d/99-lenovo-legion.rules ]; then
        rm -f /etc/udev/rules.d/99-lenovo-legion.rules
        command -v udevadm &>/dev/null && {
            udevadm control --reload-rules 2>/dev/null || true
            udevadm trigger --subsystem-match=video4linux 2>/dev/null || true
            udevadm trigger --subsystem-match=hidraw --attr-match=idVendor=048d --attr-match=idProduct=c195 2>/dev/null || true
            udevadm settle 2>/dev/null || true
        }
        echo -e "      ${GREEN}[OK] Removed legacy world-writable /etc/udev/rules.d/99-lenovo-legion.rules${NC}"
    fi

    if command -v systemctl &>/dev/null; then
        systemctl reload dbus.service 2>/dev/null || systemctl reload dbus-broker.service 2>/dev/null || true
        systemctl daemon-reload
        systemctl enable --now legiond.service
        systemctl restart legiond.service
        echo -e "      ${GREEN}[OK] legiond.service enabled & started${NC}"

        if [ -d /sys/devices/platform/NVDA0820:00 ] && systemctl list-unit-files nvidia-powerd.service &>/dev/null; then
            systemctl enable --now nvidia-powerd.service 2>/dev/null && \
                echo -e "      ${GREEN}[OK] nvidia-powerd.service enabled & started (Dynamic Boost unlocked)${NC}" || \
                echo -e "      ${YELLOW}[WARN] Could not start nvidia-powerd.service; check journalctl -u nvidia-powerd${NC}"
        fi
    fi
else
    echo -e "      ${BLUE}[INFO] Run 'sudo ./install.sh' to install and start legiond.service.${NC}"
fi

# ------------------------------------------------------------------------------
# 4. Enforce Strict Kernel Defaults on Legion Hardware Nodes
# ------------------------------------------------------------------------------
echo -e "${CYAN}${BOLD}[4/4] Verifying strict default permissions on Legion nodes...${NC}"
if [ "$IS_ROOT" = true ]; then
    chmod 0644 /sys/firmware/acpi/platform_profile 2>/dev/null || true
    chmod 0444 /sys/firmware/acpi/platform_profile_choices 2>/dev/null || true
    chmod 0644 /sys/class/platform-profile/platform-profile-*/profile 2>/dev/null || true
    chmod 0644 /sys/class/hwmon/hwmon*/fan*_target 2>/dev/null || true
    for attr in conservation_mode usb_charging camera_power fn_lock fan_mode leds/platform::kbd_backlight/brightness; do
        chmod 0644 /sys/devices/pci*/*/PNP0C09:00/VPC2004:00/"$attr" 2>/dev/null || true
    done
    chmod 0644 /sys/class/firmware-attributes/lenovo-wmi-other-0/attributes/*/current_value 2>/dev/null || true
    chmod 0644 /sys/class/power_supply/BAT*/charge_types 2>/dev/null || true
    for d in /sys/bus/pci/devices/*; do
        if grep -qsi "0x10de" "$d/vendor" 2>/dev/null && grep -qsi "^0x03" "$d/class" 2>/dev/null; then
            chmod 0644 "$d/power/control" "$d/d3cold_allowed" 2>/dev/null || true
        fi
    done
    for h in /sys/class/hidraw/hidraw*; do
        if readlink -f "$h/device" 2>/dev/null | grep -qi "048D:C195"; then
            chmod 0600 "/dev/$(basename "$h")" 2>/dev/null || true
        fi
    done
    for u in /sys/bus/usb/devices/*; do
        if [ "$(cat "$u/idVendor" 2>/dev/null || true)" = "174f" ] && [ "$(cat "$u/idProduct" 2>/dev/null || true)" = "11b5" ]; then
            chmod 0644 "$u/authorized" 2>/dev/null || true
        fi
    done
    chmod 0660 /dev/video* 2>/dev/null || true
    echo -e "      ${GREEN}[OK] Hardware nodes locked to safe defaults (0644/0600; /dev/video* 0660 + uaccess)${NC}"
else
    echo -e "      ${GREEN}[OK] Skipping system permission check in user mode.${NC}"
fi

echo ""
echo -e "${GREEN}${BOLD}========================================================================${NC}"
echo -e "${GREEN}${BOLD}   Installation Complete!                                               ${NC}"
echo -e "${GREEN}${BOLD}========================================================================${NC}"
echo -e "  ${BOLD}legionspace${NC}                          # Launch Material You desktop GUI"
echo -e "  ${BOLD}legionctl status${NC}                     # Show live hardware dashboard"
echo -e "  ${BOLD}legionctl state${NC}                      # Inspect persistent state & sync"
echo -e "  ${BOLD}legionctl profile set custom${NC}         # Unlock custom firmware tuning"
echo -e "  ${BOLD}legionctl gpu set --power-limit 115${NC}  # Enable max TGP + Dynamic Boost"
echo -e "  ${BOLD}legionctl fan set --both 4000${NC}        # Set manual fan speed"
echo -e "  ${BOLD}legionctl fan auto${NC}                   # Restore auto fan curve"
echo -e "  ${BOLD}legionctl battery conservation on${NC}    # Cap charge at 80%"
echo -e "  ${BOLD}legionctl battery rapid-charge on${NC}    # Enable Fast charge"
echo -e "  ${BOLD}legionctl lighting preset cyberpunk${NC}  # 4-Zone RGB lighting"
echo -e "${GREEN}${BOLD}========================================================================${NC}"
