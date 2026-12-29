# LegionSpace4Linux

Universal native Linux hardware control suite for **Lenovo Legion** laptops (developed and verified on **Legion Pro 5 16ADR10**, Product `83LT`, BIOS `RLCN33WW`).

Provides a privileged D-Bus + Polkit hardware daemon (`legiond`), CLI (`legion-cli` / `legionctl`), and zero-tint **Liquid Glass** Rust desktop GUI (`legionspace` / `legion-gui`) with **no world-writable udev rules**, **instanced OpenGL 3.3 optical rendering**, **zero idle repainting**, and **persistent state + external/Windows change synchronization**.

---

## Capabilities

| Subsystem | Backend | Capabilities |
| :--- | :--- | :--- |
| **Thermal Profiles** | `lenovo_wmi_gamezone` (`platform-profile-0`) | Quiet (`low-power`), Balanced, Performance, Extreme (`max-power`), Custom (unlocks writable tuning knobs). |
| **Cooling Fans** | `lenovo_wmi_other` HWMON | Independent CPU (`fan1`) & GPU (`fan2`) RPM telemetry, manual target speeds, full turbo, and automatic curve restore. |
| **Battery & Charging** | `VPC2004:00` + `BAT0/charge_types` | Conservation Mode (80% / `Long_Life`), Rapid Charge (`Fast` / `Standard`), Always-On USB charging, health & cycles. |
| **Custom Mode Tuning** | `lenovo-wmi-other-0` firmware attributes | PL1/PL2/PL3/CL, CPU/GPU temperature ceilings, GPU AC offset, read-only attribute detection, strict allowlist validation. |
| **NVIDIA GPU Control** | `nvidia-smi` + `nvidia-powerd` + PCI PM | Accurate telemetry (`enforced.power.limit`, float temps), Dynamic Boost envelope (`100 W + 15 W = 115 W` on 83LT), clock lock/reset, Hybrid/dGPU/iGPU/Hybrid-Auto PM modes, `pmon` app list, PowerMizer. |
| **4-Zone RGB & Keys** | ITE 8258 (`048d:c195`) + ACPI LED | 4-zone static/breath/wave effects, speed & brightness (`0..=3`), presets, white ACPI keyboard backlight (`0..=2`), Fn-Lock. |
| **Camera E-Shutter** | USB Video class / `174f:11b5` + V4L2 privacy | Camera privacy state monitoring and authorized power toggle. |
| **OLED & Display Care** | GNOME `gsettings` + local tracker | System dark mode sync, software preferences, and 4-hour pixel clean reminder timer. |

---

## Security Architecture (`legiond`)

All privileged hardware writes run inside **`legiond`**, a small root-owned systemd daemon exposed on D-Bus (`org.legionspace.Legion1`) with **Polkit** authorization (`allow_active=yes`, `allow_inactive=no`, `allow_any=auth_admin`).

- **Zero `MODE="0666"` udev rules**, **zero `RUN+="/bin/sh -c"`**, and **no `/dev/video*` overrides**.
- Strict server-side allowlists, bounds checks, enum validation, `O_NOFOLLOW` atomic state writes (`/var/lib/legiond/state.json`, `0600 root:root`), and systemd sandboxing (`ProtectSystem=strict`, `ProtectHome=yes`, `PrivateNetwork=yes`, `NoNewPrivileges=yes`, `MemoryDenyWriteExecute=yes`).
- CLI and GUI run 100% unprivileged; GNOME `gsettings` and `nvidia-settings` stay inside the user's own session.

---

## Persistent State & External/Windows Sync

- **Coming from Windows / BIOS:** EC-persistent settings (`thermal_profile`, `conservation_mode`, `rapid_charge`, `usb_charging`, `fn_lock`, `kbd_backlight`, `camera_power`) that changed across reboot sync automatically to match hardware. If the profile changed externally, saved `custom` tuning values are kept (never forgotten) for when you switch back.
- **Same Linux setup across reboot:** Volatile cold-boot resets (PCI runtime PM, custom attributes reset to factory default while still in `custom`, manual fan target reset to `0`, and write-only RGB profile) are re-applied automatically.
- **Runtime changes by other tools (`Fn+Q`, `powerprofilesctl`, sysfs):** A 2s watcher detects external changes and syncs state instead of fighting you.

```bash
legionctl state           # Inspect persisted desired vs live hardware values
legionctl state reapply   # Re-apply saved desired settings on demand
```

---

## Installation

### Option 1: Universal Installer (Source or Prebuilt Binary Bundle)

Automatically detects, checks, and (with `sudo`) installs missing dependencies across **Arch (`pacman`), Debian/Ubuntu (`apt-get`), Fedora (`dnf`), openSUSE (`zypper`), Void (`xbps-install`), and Alpine (`apk`)**. Refuses to install if required dependencies remain missing.

```bash
# Check dependencies only
./install.sh --check-deps

# Full system install (builds if run from source, installs legiond + desktop launcher)
sudo ./install.sh

# Custom prefix (e.g. /usr instead of /usr/local)
sudo ./install.sh --prefix /usr

# User-only CLI/GUI install (~/.local/bin, without legiond)
./install.sh --user

# Uninstall
sudo ./uninstall.sh
```

### Option 2: Arch Linux Package (`.pkg.tar.zst`)

```bash
# Build source tarball, universal binary bundle, and Arch package into dist/
make packages

# Install the generated Arch package
sudo pacman -U dist/legionspace-1.7.1-1-x86_64.pkg.tar.zst
sudo systemctl enable --now legiond.service
sudo systemctl enable --now nvidia-powerd.service   # on NVIDIA laptops
```

### Option 3: Build Manually

```bash
make build
sudo make install
```

---

## CLI Quick Reference

```bash
legionctl status                        # Full hardware dashboard (add --json for scripts)
legionctl probe                         # Hardware capability probe
legionctl state                         # Persistent state & external sync status
legionctl profile set custom            # quiet | balanced | performance | max-power | custom
legionctl gpu status                    # GPU telemetry & Dynamic Boost / powerd status
legionctl gpu set --power-limit 115     # Activate full cTGP + Dynamic Boost envelope
legionctl gpu lock-clocks 180 2500      # Lock clocks unprivileged via legiond
legionctl gpu reset-clocks              # Reset clocks to auto
legionctl gpu mode hybrid               # hybrid | dgpu | igpu | auto
legionctl fan status                    # Fan RPM & target mode
legionctl fan set --both 4000           # Manual target RPM
legionctl fan auto                      # Restore automatic curve
legionctl battery conservation on       # Cap charging at ~80%
legionctl battery rapid-charge on       # Enable Fast charging (clears conservation)
legionctl lighting preset cyberpunk     # legion-blue | cyberpunk | crimson | spectrum | stealth
legionctl lighting kbd-backlight 2      # White ACPI backlight (0=off, 1=low, 2=high)
legionctl fn-lock on                    # F1-F12 direct mode
legionctl camera off                    # Camera USB authorization / shutter toggle
```

Launch the desktop GUI via **`legionspace`** (or search **Legion Space** in your application launcher).

---

## Reverse Engineering Notes

See [docs/REVERSE_ENGINEERING.md](docs/REVERSE_ENGINEERING.md) for WMI GUIDs, EC methods, and USB HID packet layouts.

## License

MIT License.
