RigPulse - lightweight game performance monitor for Windows 10/11
==================================================================

No ads, no account, no telemetry. Everything stays on your PC.
Works with any Intel or AMD CPU and any GPU (NVIDIA shows the most detail).

INSTALL (2 minutes)
1. Extract this zip somewhere (for example your Downloads folder). Don't run it from inside the zip.
2. Double-click rigpulse.exe.
   - If Windows shows "Windows protected your PC": click "More info", then "Run anyway".
     (RigPulse isn't code-signed yet, so Windows doesn't recognise it.)
   - If Windows says "Smart App Control blocked" it, see TROUBLESHOOTING below.
3. Click "Install & start". RigPulse copies itself to C:\Users\<you>\RigPulse, adds itself to
   the Start menu and starts the small background collector (it starts with Windows from now on).
4. If you see "FPS isn't recorded on this account yet", click "Allow FPS capture", accept the
   admin prompt, then sign out of Windows and back in once. This lets RigPulse read the frame-time
   events Windows already logs. RigPulse itself never runs as admin.
5. Play a game. It's detected automatically (Steam, Riot, Epic, EA, Ubisoft, Battle.net, GOG, Xbox).
   Alt-tab to RigPulse to see live data, or open Sessions afterwards for a report.

WHAT IT RECORDS (switch any of these off in Settings > What to track)
- FPS, 1% and 0.1% lows, stutters (from every frame)
- CPU: usage, busiest core, the game's busiest thread, clock speed, power
- GPU: usage on any card; temperature, clocks, power and throttling on NVIDIA
- RAM, ping to your router (local network) and to the internet
- Background apps using CPU

RESOURCE USE
- No game running: about 7 MB RAM, one check every 2 seconds.
- Recording: about 0.2% CPU. Nothing is injected into games (anti-cheat safe).
- Storage: about 0.3 MB per hour of play. Old sessions are deleted after 90 days or 500 MB (adjustable).

YOUR DATA
C:\Users\<you>\RigPulse\sessions\ - one folder per game session (CSV + JSON).
DATA_FORMAT.md explains every file and column; give it to an AI along with a session folder
to get an analysis.

UNINSTALL
Settings > Remove, then delete C:\Users\<you>\RigPulse.

TROUBLESHOOTING
- Smart App Control (Windows 11) can block new, unsigned apps outright, with no "Run anyway".
  There's no safe way around it for an unsigned app; a code-signed RigPulse build is needed.
- No FPS on some games: OpenGL/Vulkan games (e.g. Minecraft Java) don't produce the frame
  events RigPulse reads. Everything else is still recorded and analysed.
- A game isn't detected: Settings > Game library > Rescan now, or add its .exe under "Extra games".
- Logs: C:\Users\<you>\RigPulse\agent.log

Font: RigPulse uses Inter (c) The Inter Project Authors, under the SIL Open Font License 1.1. It is built into rigpulse.exe, so nothing needs installing. The licence is in Inter-font-license.txt.
