# Install RigPulse

## 1. Download the release

From the project's GitHub Releases page, download the Windows release files:

- `rigpulse.exe` - the app window
- `rigpulse-agent.exe` - the background collector

Keep both files in the same folder. RigPulse needs both to install and record game sessions.

## 2. Start the app

Double-click `rigpulse.exe`.

Windows may show a SmartScreen warning because the release is not code-signed. Only continue if
you downloaded the files from the project's official GitHub Releases page. Smart App Control may
block unsigned releases outright; don't disable it to run RigPulse.

## 3. Install and start the collector

In RigPulse, click **Install & start**. It copies both programs to `%USERPROFILE%\RigPulse\bin`,
adds a Start menu shortcut and starts the collector when you sign in to Windows. This step does
not require administrator access.

## 4. Allow frame-time capture (optional)

To record FPS and frame-time data, click **Allow FPS capture** in RigPulse and approve the Windows
administrator prompt. Then sign out of Windows and sign back in. RigPulse itself does not run as
administrator.

## 5. Play a game

RigPulse detects supported games automatically. While a game is running, the app shows that it is
recording. Open **Sessions** after the game closes to view its report.

## Your data

Settings and recordings are stored locally under `%USERPROFILE%\RigPulse`. See the
[data format guide](DATA_FORMAT.md) for details about recorded session files.

## Uninstall

In RigPulse, open **Settings** and choose **Remove**. This stops and removes the collector's
shortcuts but keeps your data. To delete the data too, remove `%USERPROFILE%\RigPulse` after
uninstalling.
