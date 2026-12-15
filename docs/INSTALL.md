# Install RigPulse

## 1. Download Setup

From the project's [GitHub Releases page](https://github.com/Yousef-Darwish/RigPulse/releases), download
`RigPulse-Setup-<version>.exe`. The same page lists `SHA256SUMS.txt` if you want to check the download:

```powershell
Get-FileHash .\RigPulse-Setup-0.3.0.exe -Algorithm SHA256
```

Until releases are code-signed, Windows SmartScreen shows a warning ("Windows protected your PC").
Only continue if you downloaded Setup from the official Releases page. Smart App Control may block
unsigned releases outright; don't turn it off to run RigPulse.

## 2. Run Setup

Double-click Setup. It installs RigPulse for your Windows account only, so there's no administrator
prompt. You choose:

- **Install location:** `%LOCALAPPDATA%\Programs\RigPulse` by default, or a folder of your choice.
- **Start the collector when I sign in to Windows** (on by default): RigPulse records games
  automatically.
- **Create a desktop shortcut** (off by default).
- **Allow FPS capture** (off by default): see step 3.

Setup adds RigPulse to the Start menu and to **Settings › Apps › Installed apps**, starts the
collector, and opens the window when you click **Finish**.

If you used an older RigPulse that installed itself into `%USERPROFILE%\RigPulse\bin`, Setup replaces
that copy and keeps all your recordings and settings.

## 3. Allow frame-time capture (optional)

To record FPS and frame-time data, Windows must let your account read frame-time events. Tick
**Allow FPS capture** in Setup, or click **Allow FPS capture** in RigPulse later, and approve the
Windows administrator prompt once. Then sign out of Windows and sign back in. RigPulse itself never
runs as administrator.

## 4. Play a game

RigPulse detects supported games automatically. While a game is running, the window shows that it is
recording. Open **Sessions** after the game closes to see its report.

## Updates

Once a day, while the RigPulse window is open, it asks GitHub whether a newer version is out (turn
this off in **Settings › Check for RigPulse updates**). Nothing about you or your PC is sent. When an
update is found, RigPulse downloads its Setup, checks it against the release's `SHA256SUMS.txt` and
its signature, and shows **Update to <version>** at the bottom of the sidebar. Clicking it closes the
window, installs the update silently and opens RigPulse again. Your data is not touched.

## Your data

Settings and recordings are stored under `%USERPROFILE%\RigPulse`, separate from the program files.
See the [data format guide](DATA_FORMAT.md) for the files and what they contain.

## Uninstall

Open **Settings › Apps › Installed apps**, find **RigPulse** and choose **Uninstall**. It stops the
collector, reopens any apps it closed for a game, and removes the program files and shortcuts. It then
asks whether to delete your recordings and settings too; the default is **No**, which keeps
`%USERPROFILE%\RigPulse`.

## Without Setup (from source)

If you build RigPulse yourself (see the README), keep `rigpulse.exe` and `rigpulse-agent.exe` in the
same folder, run `rigpulse.exe` and click **Install & start**. That copies both programs to
`%USERPROFILE%\RigPulse\bin`, adds Start menu and Startup shortcuts, and starts the collector. In that
case remove it with **Settings › Remove**. Copies installed this way don't check for updates.

## Licences

RigPulse is released under the MIT License. The window includes the Inter font, which is under the
SIL Open Font License 1.1. Setup installs both licence texts next to the program
(`LICENSE.txt` and `Inter-font-license.txt`).
