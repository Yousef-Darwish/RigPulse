# Changelog

All notable changes to RigPulse. Versions follow the `version` in `Cargo.toml`; each release is tagged `v<version>`.

## 0.3.0 (2026-12-15)

First release with an installer.

### Added
- **RigPulse Setup** (`RigPulse-Setup-0.3.0.exe`): installs for your account only with no admin prompt, adds RigPulse to the Start menu and to Installed apps, can start the collector at sign-in, add a desktop shortcut and allow FPS capture. Uninstalling asks before deleting your recordings and settings. It replaces an older self-install in `%USERPROFILE%\RigPulse\bin` and keeps your data.
- **Update check:** once a day the window asks GitHub for a newer release, downloads its Setup, checks its SHA-256 and signature, and offers **Update to <version>**. Turn it off in Settings.
- **RigPulse icon** in the window, the Start menu and Installed apps.
- **Add-ons page** with the optional Wi-Fi auto-reset (turns Wi-Fi off and on when neither the router nor the internet answers for 1.5 seconds).
- Performance and System pages, ratings that follow your PC's hardware, chart lines coloured by level, and **Copy** / **Download** for reports.
- `rigpulse-agent.exe --stop`.

### Changed
- The report's "RAM nearly full" warning now uses the same limit as the window: less than 8% of your RAM (or 1 GB) left free, instead of a fixed 90%.
- The Live page shows the whole session from the game's start.
- The collector keeps the game's thread handles open instead of listing every thread on the PC each second, and keeps process handles open between samples.

### Fixed
- The collector no longer writes a burst of rows when its loop falls behind.
- **Install & start** always restarts the collector, even when copying a file fails.
- The collector's status file can no longer be read half-written (which briefly showed "Collector off").
- The report page no longer recalculates its statistics on every frame.
- The Performance page counts programs rather than processes, and measures a program again when Windows reuses its process ID.
