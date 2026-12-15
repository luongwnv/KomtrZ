# KomtrZ

A cross-platform port of [Komtr](https://github.com/luongwnv/Komtr), the macOS system monitor, for Windows, macOS and Ubuntu. It keeps the same look (monochrome surfaces, accent color, tick charts, mono labels), the same logo and the same icon set, and runs as a single native binary.

## Stack

- **Rust + egui/eframe 0.38**. It gives immediate-mode drawing, so the custom charts from the SwiftUI version (tick meters, share timeline, hex cloud, dot matrix) port almost line for line. It produces one small native binary with no runtime to install.
- **sysinfo 0.40** for processes, CPU, memory, disks and network on every platform.
- **windows 0.101** (behind `cfg(windows)`) for the data sysinfo does not have:
  - `GetSystemTimes` for the user/kernel split.
  - PDH (`PdhAddEnglishCounterW`, locale independent) for standby, modified and free pages and the processor queue length.
  - `GetPerformanceInfo` for commit, pools, handles and threads.
  - Toolhelp32 for per-process thread counts.
  - `GetExtendedTcpTable` for TCP connections with their owning PID.
  - SMBIOS through `GetSystemFirmwareTable` for the chassis type (laptop, desktop, mini, tablet...).
  - DWM for dark title bars, caption colors and rounded corners.
  - `SHDefExtractIconW` for each process's real `.exe` icon.
- **tray-icon** for the notification area icon (live CPU bars, like the macOS menu bar item).
- **egui-phosphor** for icons. SF Symbols can only ship on Apple platforms under Apple's license, so both builds use Phosphor, the closest compliant match.

## Build

```bash
cargo run
```

Every platform uses live data by default (sysinfo on macOS and Linux, sysinfo plus Win32 APIs on Windows). Pages that need Windows-only APIs (Activity, Apps, Bandwidth, Cleanup, Storage Map) show demo data elsewhere, marked with a DEMO DATA tag in the header. Force mock data with:

```bash
KOMTR_SOURCE=mock cargo run
```

### Packages

macOS app bundle, written to `dist/macos/KomtrZ.app`:

```bash
scripts/package-macos.sh
```

Windows `.exe` and zip, cross-compiled in Docker with mingw-w64, written to `dist/windows/`:

```bash
scripts/build-windows.sh
```

Ubuntu `.deb` and tar.gz (x86_64, built on Ubuntu 22.04 in Docker), written to `dist/ubuntu/`:

```bash
scripts/build-ubuntu.sh
```

Type-check the MSVC Windows target from a Mac:

```bash
cargo check --target x86_64-pc-windows-msvc
```

On Linux there is no tray icon yet; closing the window quits the app.

### Machine photo

- macOS: the product picture of the exact model comes from the system's CoreTypes bundle, with the marketing name and chip from `system_profiler`.
- Windows: off by default. With "Product photo from manufacturer" on in Settings (or the button on This PC), Lenovo and ASUS machines fetch their product photo from the vendor site by model name or machine type, never the serial number, and cache it in `%APPDATA%\KomtrZ`. Other machines get a drawing that matches the chassis type.
- Linux: a drawing that matches the chassis type from `/sys/class/dmi/id`.

Screenshot hook for design checks: set `KOMTR_SHOT=out.png`, `KOMTR_PAGE=Overview` (the page title without spaces) and `KOMTR_APPEARANCE=light|dark`. The app saves a frame and exits.

## What is in this version

| Page | Status |
| --- | --- |
| Overview | Hero load, User/Kernel/Idle share timeline, CPU/Memory/GPU/Disk/Power tiles, memory gauge, network activity with latency, disk, graphics and power cards, top apps |
| CPU | Load history, per logical processor bars and heatmap, processes/threads/handles/uptime/queue length, CPU by app |
| Memory | In use/Modified/Standby/Free composition, memory by app, load history, commit and pools |
| Disk | Read/write activity, totals since launch, volumes, top I/O processes |
| Network | Download/upload, latency tag, activity, interfaces, TCP connections with owning process |
| Graphics | PDH GPU engine counters (3D, copy, video, compute), dedicated and shared memory, DXGI adapter, displays |
| Power | Battery draw while unplugged, power over time, battery health/cycles/capacity/temperature, power mode, wake requests (`powercfg /requests`, needs admin), energy by app |
| Activity | Screen time tracked from the foreground window and idle time, 12-month heatmap, by hour and by app, stored in `%APPDATA%\KomtrZ\activity.json` |
| Processes | Sortable list and per-app view, search, Mine/All, inspector, End task with confirmation |
| Apps | Registry and Store apps with size, architecture and last opened, uninstall, winget updates |
| Bandwidth | Per-app upload limits (QoS policies) and access blocking (firewall rules), applied through an elevated PowerShell after a UAC prompt; download limits are not available on Windows |
| Cleanup | Browser, app, shader and package caches, logs, temp files, Windows Update cache, installers, Recycle Bin; nothing is deleted without confirmation |
| Storage Map | Parallel allocated-size scan, Voronoi treemap with drill-down, safe-to-clean list, Recycle Bin |
| This PC | Manufacturer, model, form factor illustration, OS, hardware |
| Settings | Theme, accent color, colorful mode, update interval, tray icon, keep running when closed |

Window: the same custom chrome as the macOS app (borderless, 14 px transparent margin, 24 px rounded card with a border and shadow, the Komtr-style traffic lights with the yellow bean for minimize, red close and small green zoom, Alt+zoom for full screen, sidebar toggle, drag and double-click on the header, resize from any edge with the accent edge highlight). On Windows it renders with the glow (OpenGL) backend, which supports transparent windows reliably.

Also: tray icon with live bars and a tooltip, close to tray, settings saved to `%APPDATA%\KomtrZ\settings.json`, real app icons in every process list.

## Verified so far

- `cargo build`, `cargo test`, `cargo clippy` on macOS, with live data and screenshots of every page in light and dark.
- `cargo check` and `cargo clippy` for `x86_64-pc-windows-msvc`.
- The Windows (mingw) and Ubuntu packages build in Docker.

Not yet run on a real Windows or Ubuntu machine: the Windows live data (PDH, GetSystemTimes, Toolhelp, TCP table, SMBIOS), `.exe` icon extraction, the tray, the transparent borderless window, edge resizing, the WinHTTP photo lookup, and the Linux desktop session.

## Roadmap to full parity with macOS

| macOS feature | Windows mechanism | Notes |
| --- | --- | --- |
| Temperatures | LibreHardwareMonitor (ring-0 driver) or WMI `MSAcpi_ThermalZoneTemperature` | Windows has no public sensor API; the driver needs admin rights |
| Per-component power | EMI (`IOCTL_EMI_*`) | Only some machines expose it |
| Download limits | WFP callout driver | Needs a signed driver |
| Bluetooth panel | `Windows.Devices.Bluetooth` | |
| Menu bar measures | Several tray icons, one per measure | |
| 11 languages | Port the macOS string tables | |
| Launch at login | `HKCU\...\Run` value | |
| Updates | GitHub Releases check, same as the macOS app | |
| Linux tray | AppIndicator / StatusNotifierItem | Linux has no tray yet |
