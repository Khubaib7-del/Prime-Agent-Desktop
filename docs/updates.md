# In-app updates

`src/update.rs`, the title bar's Update pill (`Shell::update_pill`) and Settings › General ›
About (`SettingsView::updates_row`).

## Flow

1. **Check**: 5 s after start-up, then every 6 h, while `checkUpdates` (app.json, default `true`)
   is on; or Settings' **Check for updates**. `GET
   https://api.github.com/repos/Khubaib7-del/Prime-Agent-Desktop/releases/latest` through the
   system `curl` (no token) over HTTPS only, using conditional `If-None-Match` requests backed by
   a validated atomic cache at `%LOCALAPPDATA%\Prime Agent Desktop\update-cache.json` (schema v1).
   The tag is compared with `CARGO_PKG_VERSION` as semver (`v1.10.0 > v1.9.0`; a pre-release is
   older than its release). Drafts, pre-releases, releases without `PrimeAgentDesktop-Setup-x64.exe`,
   and assets outside allowlisted HTTPS GitHub hosts are rejected. HTTP `403` responses are
   classified from sanitized response headers and body evidence: quota/abuse evidence is reported
   as rate limiting with bounded backoff (`Retry-After` / `X-RateLimit-Reset`, clamped to
   60 s–60 min), while plain `403`/`401` responses are reported as access denied. Raw `curl`
   stderr is never shown in Settings. A failed check is silent: no pill; Settings shows the
   sanitized reason.
2. **Update** (pill): curl downloads the installer to
   `%TEMP%\PrimeAgentDesktop-update\<tag>\PrimeAgentDesktop-Setup-x64.exe.part`. The pill's
   percentage and bar are the bytes on disk against the asset's `size` from the API (no size:
   megabytes only, no bar). Nothing is estimated.
3. **Verify**: `SHA256SUMS.txt` from the same release; its line for the installer must equal the
   file's SHA-256, or the download is deleted and the pill says **Update failed · Retry** (reason
   in the tooltip). A release without `SHA256SUMS.txt` is never installed.
4. **Restart to update** (pill): runs the verified installer with
   `/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /RELAUNCH=1` and quits. Inno Setup
   shows only its progress window, installs over the previous install (same AppId, previous
   folder and install mode), and its `[Run]` entry checked by `RelaunchRequested` starts the new
   version. The installer that runs is always the new release's own, so it knows `/RELAUNCH`.

States (`update::Status`, unit-tested): `Idle → UpToDate | CheckFailed | Available →
Downloading → Ready | Failed (→ Downloading on Retry)`. A check never interrupts a download or
replaces a verified installer, and a failed re-check never hides an offer already shown.

## Screenshots

`PRIME_DESKTOP_SCREENSHOT_UPDATE=available|downloading|ready|failed` (`ci-screenshot.ps1
-Update <state>`) puts a made-up v9.9.9 in that state. Debug builds only (`cfg!(debug_assertions)`),
so a released exe ignores it; in that mode nothing is fetched, downloaded or run.
