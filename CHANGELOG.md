# Changes

What is under a version here becomes the text of its release, and what the program shows before it updates. So it is written for
those who use Sheen: what they will notice, in plain words.

## 2.7.4

### New

- **This PC is one click away.** It is in the side of Files, above your drives, and Start finds it when you type *this pc*. When something opens This PC in Windows, such as the icon on the desktop, Files shows it instead, if folders open in Files.
- **Format a drive.** Right-click a drive in This PC or in the side of Files and choose *Format…*. Sheen shows which drive it is, how much is on it and which programs are in the way. Then the format window of Windows opens, and nothing is erased before you press *Start* there and confirm.
- **Drives have a menu**, also with their properties and everything Windows offers for them.
- **Drives that were never formatted say so**, and a click on one offers to do it.

### Fixed

- **Sheen lets go of a drive before it is formatted.** An open folder, or the instant search when Sheen runs as administrator, could keep Windows from doing it.
- **Drives show up when you plug them in** and go when you take them out. Until now, Files only noticed after a refresh.

If Windows keeps its page file on a drive, or runs from it, Sheen says so instead of letting you try.

## 2.7.3

### Fixed

- **Save saves where you say.** When another program asked where to save a file, Sheen's window opened, but Windows ignored the folder and the name chosen there. The file went to the folder and name the program had suggested, or the Save window of Windows came up as well. It happened with every program, since 2.0.0. If a saved file seems to be missing, look in the folder where that Save window first opened.
- **Choosing a folder works in one go.** When a program asked for a folder, the one chosen in Sheen never reached it, and the window of Windows came up instead.
- **The type of file you choose reaches the program too**, so an image editor hears it when you choose JPEG instead of PNG.
- **Start with Windows survives a move.** If you moved or renamed `sheen.exe` after switching it on, Windows looked for it in the old place and started nothing, while the switch still said on. Opening Sheen once in its new place now puts that right. The same goes for *Run as administrator*.
- **Run as administrator switches over fully again.** Since 2.7.1 the part of Sheen that turns it on or off ended halfway, so Sheen did not restart with its new rights, and Windows could start it twice when you signed in. Removing Sheen could stop halfway for the same reason.

## 2.7.2

### Fixed

- **Notifications show within a few seconds.** Sheen could miss them until Windows had written dozens to the disk, since 1.1.0.
- **Far fewer writes to the disk.** On some versions of Windows 11, asking for the list of notifications makes Windows write more than 100 MB, and Sheen could ask again and again. It now reads the list without asking, and saves its own at most once a minute.
- **Clearing all notifications clears them in Windows too.** They could come back with the next one.

## 2.7.1

### Fewer false virus warnings

Some people were told that Sheen is a trojan. It is not, but a few things in it looked like what bad programs do. Those are gone.

- **Task Manager no longer makes dump files.** The part of Windows behind it is the one password thieves use, so a scanner is right to be wary of it. The Task Manager of Windows can still make one.
- **Sheen no longer starts hidden commands** to remove itself, or to start with administrator rights when you sign in. It asks Windows directly.
- **If an antivirus takes Sheen away, Sheen asks you first.** Before, the version before it came back by itself. Your Windows taskbar returns at once, as always.
- **Every release is scanned with Microsoft Defender** before it goes out, and is not published if Defender names a threat.
- **You can check where your download was made.** GitHub now keeps a record that `sheen.exe` was built there, from the source everyone can read.

Windows can still say *Windows protected your PC* for a new version. That is a different message: it means that few people have this file yet.

## 2.7.0

### New

- **Previews at full size.** Rest on the preview of a window, on the bar or in `Alt+Tab`, and the window shows in its place while the others step back, as on the taskbar of Windows. Move to the next preview to see that one, or move away and everything is as it was. *Settings → Bar → Full-size previews* turns it off.
- **Previews of minimised windows** show what the window last looked like. Until now they showed its icon.

### Fixed

- **A window comes back the way it was.** One that was maximised or snapped and then minimised came back small, since 2.0.7.

## 2.6.0

### To try out

Both are off. *Settings → General → Still being tried out* turns them on.

- **Windows glide into place** when you snap them with keys or a menu, or drag them out of the bar. They take their new size at once and are then carried there in about a fifth of a second.
- **What slowed my PC?** Sheen looks every 30 seconds whether the processor, the memory or a disk was full, and by which programs. Task Manager gets a page with the last three days. It all stays on your PC.

## 2.5.0

### New

- **Settings open on the choices of every day.** Fifteen of them on one page, in plain words. Everything else is one click further, under *More*.
- **Files and Task Manager can be used with a screen reader.** Narrator and others say what is there, which file is chosen and what went wrong, and can press, choose and type.
- **Larger text.** The *Text size* in the accessibility settings of Windows now counts for the bar, the panels, Files and Task Manager. Everything grows with the text, so nothing is cut off.
- **Contrast themes.** With one of those of Windows switched on, Sheen takes its colours, and the glass becomes solid.
- **Files and Task Manager speak Polish** when the rest of Sheen does.

## 2.4.0

### New

- **Look through a film by moving across it.** In the icon view and in the details pane, the pointer goes through a clip from left to right, with the time in the corner.
- **Films and sounds play in the preview.** `Space` on a file opens it and plays it. `K` stops and goes on, `J` and `L` go five seconds back and on, `M` turns the sound off, and the arrow keys go to the next file. That is handy for going through a folder of sound effects.
- **Length and size of films** are in the list, such as `MP4 · 3:12 · 4K`. The details pane adds the frame rate.
- **File icons that belong together.** Films, sounds, projects, documents, code and archives have icons in the look of Sheen, and in larger views a small mark of the app that opens them. *View → Sheen's file icons* brings back those of each app.

### Changed

- **Previews grow out of the file** they belong to and shrink back into it when you close them.
- **Files glide to their new places** when you sort, delete, rename or add something, in about a fifth of a second.
- **Files and Task Manager keep still when Windows does:** with *Animation effects* turned off in the settings of Windows, nothing in them glides or fades any more.
- **Large films open faster in the detailed list,** because their small icons are no longer made out of the film itself.

## 2.3.0

### New

- **Badges and progress on the bar.** Unread messages, a download, a copy or a render show on the icon of their app, as they do on the taskbar of Windows. The dot under the icon grows into a small bar: in your accent colour while it goes, yellow when it is paused, red when it failed. An app that is open while you update may need to be opened again once. *Settings → Bar → Badges and progress* turns it off.
- **Recent files with a right-click.** On the bar and in Start, a right-click on an app lists the files you had open in it last, and for Explorer the folders you use most. It is the list Windows keeps anyway. *Settings → Start and search → Show recent files* turns it off everywhere.

## 2.2.0

### New

- **Start learns what you open.** What you pick for a few letters comes first the next time, and what you open often moves up by itself. Typing `res` brings DaVinci Resolve first once you have chosen it, not Resource Monitor. Old habits fade within weeks. It is all in one small file on your PC: *Settings → Start and search → Learn what I open* turns it off, and *Settings → Privacy* forgets it.
- **Start forgives slips.** `chorme` finds Chrome and `phtosop` finds Photoshop, when nothing matches properly.
- **Start finds Sheen's own settings**, such as `magnify` or `tint`.
- **Files opens where you left off.** Its tabs come back the next time you open it, and `Ctrl+Shift+T` brings back a tab you closed. A right-click on a tab has the switch for it.
- **Files stored online are treated with care.** A small cloud marks what OneDrive and others keep online. Looking at such a file, or searching for duplicates, no longer downloads it. The preview shows how large it is and has a button that downloads it.

### Changed

- **Files and Task Manager lie on calmer glass:** a still, frosted picture of your wallpaper, blurred once. Before, Windows blurred whatever moved behind them with every frame. If you liked that, turn on *Settings → Appearance → See through Files and Task Manager*.
- **Rows in Task Manager stay put while your pointer is on them**, so you don't end the wrong app. The numbers go on. What ends meanwhile says so and keeps its place, and the list sorts itself again once the pointer leaves.
- **Updates install by themselves** on new installs, once you have left the PC alone for a minute and nothing is open. The switch is in the window that tells about a new version, and under *Settings → About*. If yours was off, it stays off.

### For those who work on Sheen

- Each change is drawn and compared on GitHub: every panel and window, before and after.

## 2.1.1

### Fixed

- **Files and Task Manager draw changes at once again.** Since 2.1.0 a window at rest could keep its old picture until you moved the mouse over it, for example after `Alt+Tab` to another window or after switching between dark and light.
- **No more lost clicks after window previews.** If a preview was about to close just as you clicked something else on the bar, the click did nothing. The preview now waits until you have let go.
- **An app icon no longer gets stuck beside the bar** when something opens or closes while you drag it.
- **Volume, brightness and other sliders give at their ends** when you pull past them. 2.1.0 announced this, but it was never connected.
- **Rolling numbers move one way.** Going from `09:59` to `10:00`, some digits rolled up and others down. Now they all go up when a number grows and down when it shrinks.
- **The text cursor jumps to a new line** instead of sweeping across the text after `Enter`.
- **A touchpad scrolls the list of settings pages exactly as far as your fingers move.** It sped up like a fast mouse wheel before.
- **A quiet update stops if you come back in time.** Opening a panel calls it off until the moment the files are swapped, also while a virus scanner still looks at the new version.
- *Liquid Glass edge refraction* is now called **Liquid Glass edges**, and its text says what it does: a brighter, faintly tinted rim. Windows does not let programs bend what is behind the glass.

## 2.1.0

### Added & Improved

- **Next-generation 2026 Motion & Fluidity Engine (zero idle CPU):**
  - **Four curated Motion Schemes** under *Settings → Look → Motion*: **Calm** (zero overshoot), **Crisp** (tight magnetic snap), **Springy** (balanced default), and **Expressive** (lush tactile bounce), powered by dual-track physics that keep opacity and color transitions critically damped while letting spatial movement breathe.
  - **Frequency-aware Reflex tier:** High-frequency overlays (`Alt+Tab` switcher and context menus) open with crisp ~75 ms reflex timing while docked panels and Start expand smoothly out of the pill.
  - **Compositor-animated interactive controls:** Toggles now glide with elastic stretch-on-travel, segmented controls slide a raised glass pill seamlessly above the well, and volume/brightness sliders breathe on press with zero-dead-zone tracking and rubber-band edge stretch—all fading cleanly into scrolled soft edges.
  - **Rolling tabular telemetry numbers:** Changing digits in the bar clock, countdown timer, system stat islands, and Performance Micro-HUD roll vertically on GPU springs while remaining completely dormant between updates (*Rolling telemetry numbers*, toggleable in *Settings → Look → Motion*).
  - **Kinetic scroll & rubber-band overscroll:** Fast mouse-wheel scrolling builds smooth momentum and cushions elastically against list boundaries without unnecessary repaints, while precision touchpads stay crisp and predictable.
  - **Fluid everyday micro-interactions:** Zero-latency 1:1 taskbar icon magnification and glass light tracking, magnetic morphing hover highlights across adjacent buttons, 0 ms warm-up tooltip ribbon gliding (with safe-corridor protection for window previews), smooth spring-gliding breathing text caret, directional drill-down and tab page slides, pointer release velocity handoff for dragged icons and stash items, tilt-reactive sheen on dragged cards, studio-style asymmetric audio wave physics, hover-to-pause scrolling titles, and physics-synced tactile sound cues.
  - **Continuous morphing Snap Zones & VBlank-paced native apps:** Dragging a window across snap zones now spring-morphs a single smoked-glass preview smoothly across monitors and mixed DPIs, while Files and Task Manager pace active frames to Windows' compositor clock (`DCompositionWaitForCompositorClock`) and drop cleanly to 0% idle CPU when still.
  - **Vestibular-safe reduced motion & Motion Lab QA:** When Windows animations are off, Sheen now uses gentle opacity crossfades instead of jarring 0 ms jump-cuts (with an opt-in *Instant reduced motion* toggle in Settings). Type `> motion slow` in Start search anytime to preview every transition at 0.25× slow motion.
  - **Opt-in GPU optics & Adaptive Battery/Game Governor:** Added opt-in **Liquid Glass edge refraction** (prismatic Fresnel rim) and **Optical blur transitions** (off by default to keep GPU usage minimal), backed by an **Adaptive battery & game motion** governor (on by default) that automatically steps down heavy effects during Windows Battery Saver or fullscreen games.

### Fixed

- Fixed a fullscreen game-exit deadlock in `Tick::Look` that could leave the taskbar hidden and the motion governor throttled after leaving a game via windowed/borderless mode or a second monitor.
- Fixed Settings motion/sound/optics clicks triggering unnecessary surface rebuilds 25 ms later and fixed narrow-width Polish Settings picker clipping.

## 2.0.7

### Fixed

- **Fixed mouse freezing after `Alt+Tab` out of fullscreen games and windows:**
  - Opening the `Alt+Tab` switcher now immediately releases any cursor confinement (`ClipCursor(None)`), raises the overlay, and takes foreground focus (with `SwitchToThisWindow` fallback) so fullscreen games like Counter-Strike 2 immediately deactivate and unlock the mouse — and pressing `Esc` returns focus cleanly back to the previous window.
  - `wins::activate()` now releases `ClipCursor(None)` and falls back to Windows' native `SwitchToThisWindow(..., true)` Alt+Tab activation path whenever `SetForegroundWindow` cannot pull focus away from a fullscreen game (fixing quick `< 90 ms` `Alt+Tab` taps as well).
  - Released held `SetCapture` mouse grabs (`cancel_grab()`) and synchronously shrank the Switcher's center input mask (`clear_sheet_mask()`) before activating the target window, preventing stuck capture or stale click-blocking regions on GPU/fullscreen switches.
  - Stopped swallowing physical `Alt` key-up in `WH_KEYBOARD_LL` (moving the `0xE8` menu-bar mask off the hook thread) and added a 60 ms `Alt`-release watchdog so `Alt` and the Switcher can never get stuck over elevated windows or games.

## 2.0.6

### Fixed

- **Prevented Sheen from disappearing during or after updates (Issue #3):**
  - Fixed rollback in `--handover` when antivirus quarantines or deletes the newly swapped `sheen.exe` (`restore_from_old` no longer aborts when `sheen.exe` is already missing, retries transient file locks, and falls back to copying `sheen.old.exe` back into place).
  - Kept `sheen.old.exe` on disk as a live rollback backup instead of deleting it 40 seconds after startup, and taught the `--watch` watchdog to automatically restore `sheen.old.exe → sheen.exe`, mark the quarantined version as failed in `update.json`, and relaunch the previous working Sheen if `sheen.exe` ever vanishes while running.
  - Cancelled in-flight quiet background updates immediately if you open the release notes or interact with Sheen, verified the staged binary still exists right before and after swapping, and made silent background installation (*Install them by itself*) opt-in by default so updates never interrupt reading release notes.
  - Removed the legacy Windows 10 `VirtualAllocEx` / `ReadProcessMemory` Explorer-memory tray reader in favor of Windows 11 UIA/MSAA + `Shell_TrayWnd` notifications, eliminating the #1 cross-process injection import that triggered Windows Defender false-positive quarantines.

## 2.0.5

### Added

- **Windows key taskbar-only mode (Issue #1):** Added **Windows key shows taskbar only** under *Settings → Shortcuts* so pressing `Win` suppresses Windows' Start menu and simply reveals the taskbar (holding auto-hide open briefly and toggling off on a second press) without opening Start & Search automatically. Clicking the Start icon or pressing `Win+S` still opens Start & Search on demand.
- **Memory Island RAM trim & automatic threshold (Issue #2):** Added **Trim RAM** to the Memory Island right-click menu, the Memory Island popup footer, and Start/Search commands (`> trim ram`) to free standby working-set memory on demand with live feedback. Added **Auto-trim RAM** and a configurable **Auto-trim threshold** (`75%`, `80%`, `85%`, `90%`) under *Settings → Notifications → System guard* to trim automatically in the background with a 5-minute cooldown while skipping fullscreen games.

## 2.0.4

### Improved & Fixed

- **Deactivatable File Explorer alternative:** Turning off `Win+E` in *Settings → Shortcuts* or the new **Use Files instead of File Explorer** toggle in *Settings → General* now immediately stops intercepting `Win+E`, Explorer folders, *"Show in folder"*, and Open/Save file dialogs without restarting Sheen or flickering the taskbar.
- **Unbind any shortcut to `None`:** Under *Settings → Shortcuts → All shortcuts*, pressing `Esc` (or `Backspace` / `Delete`) while recording clears a shortcut to `None`, every bound shortcut also has a one-click clear (`×`) button and right-click clear, and unbound *Start* / *Switch windows* / *Files* slots pass straight through to Windows cleanly.
- **Drag apps from the extended list & Start onto the taskbar:** Apps in the taskbar **"More apps"** overflow popup and the **Start** menu can now be dragged directly onto any taskbar slot, sliding smoothly into place and persisting the updated bar order.

## 2.0.3

### Fixed

- **Reliable `Alt+Tab` interception:** Honored the Windows kernel `LLKHF_ALTDOWN` flag inside `WH_KEYBOARD_LL` so fast `Alt+Tab` presses or `Alt` keydowns started in elevated windows never leak through to Windows' built-in Task Switcher, tracked left/right `Alt` and `Shift` independently, kept `Alt+Tab` enabled during fullscreen/game mode (matching the Windows key), added an Explorer Task Switcher foreground handoff for administrator windows blocked by UIPI (without affecting `Win+Tab` Task View), and refreshed the keyboard hook on wake from sleep/hibernate.

## 2.0.2

### Fixed

- **Reliable auto-updates across all PCs:** Replaced Windows CNG `BCryptHash` with an infallible pure-Rust FIPS 180-4 SHA-256 implementation, added explicit `Accept-Encoding: identity` / `Cache-Control: no-cache` headers and strict `Content-Length` truncation checking with 3 automatic retries and a GitHub API asset endpoint fallback, added transient AV-lock retries and PE Certificate Table inspection so antivirus scanning never causes false `"What arrived is not what was published"` rejections on unsigned releases, and added diagnostic details to update errors and `update.log`.
- **Consistent tactile feedback sounds:** Rebuilt the tactile audio engine from legacy `waveOut` onto a native WASAPI shared-mode event-driven polyphonic mixer that matches the endpoint's native sample rate, keeps the audio stream warm with an inaudible `-96 dBFS` keep-alive for 60 seconds so Windows AudioDG / DAC silence-gates never swallow clicks between interactions (stopping cleanly to 0% CPU when idle), follows default output device switches automatically, and wired remaining UI feedback triggers across sliders, menus (`Cancel` and dismiss clicks), keyboard/hotkey actions, and Sheen Files rows.

## 2.0.1

### Fixed

- **Save As & file picker in Files:** Fixed the Save button staying permanently greyed out and `Enter` not submitting (the active filename field was being read from a moved-out state buffer), enabled creating and renaming new folders during Save As and picker flows (`New folder` button, context menu, and `Ctrl+Shift+N`), fixed opening and navigating folders in picker mode, and improved Windows 11 Save As initial folder breadcrumb resolution and filename sanitization.
- **Full 7-crate stability & edge-case audit:**
  - Masked `AltGr` (`Ctrl+Alt`) across Files, Task Manager, text fields, and Shell shortcuts so international characters never trigger shortcuts or steal focus.
  - Fixed Unicode case-expansion slice panics when renaming archive entries, rejected Windows reserved device names (`CON`, `NUL`, `PRN`, `COM1..9`, `LPT1..9`) in batch rename, and added `\\?\` long-path support for folder size scanning.
  - Fixed Task Manager file-lock refresh after ending a process, cleared stuck loading state on failure, cleared search filters when jumping to a locking process, and scaled HiDPI specular sheens accurately.
  - Hardened geometry, color conversion (`OKLab`/`OKLCH`/`HSL`), spring physics (overdamped cancellation), compositor rendering, Win32 path/image buffer bounds, JWT decoding, sensitive-clip TTL refresh, calculator/timezone separators, AI usage tail bounds, and Settings/Clips Escape & Calendar URL error feedback.

## 2.0.0

### Master UI Engine 2.0

- **APCA adaptive contrast & optical polish:** Live glass surfaces automatically protect legibility over bright or dark wallpapers via
  an optional APCA contrast guard, nested cards compute concentric corner radii, tabular figures keep live clocks/counters/telemetry
  rock-steady with zero horizontal jitter, diagonal safe-triangle hover corridors keep preview popovers open as you glide into them,
  and Compact / Normal / Spacious density modes adapt spacing across Settings and panels.
- **Opt-in tactile sound cues:** Subtle, procedurally synthesized 4–8 ms micro-clicks on clicks, toggles, snaps, and alerts across
  Sheen Shell, Files, and Task Manager, with a live draggable volume slider (off by default; background alerts auto-suppress during
  Do Not Disturb and fullscreen games).

### Built-in ZIP & Universal Archive Manager

- **First-class archives in Files:** Open `.zip` archives natively and browse/extract `.7z`, `.tar`, `.tar.gz`/`.tgz`, `.tar.bz2`,
  `.tar.xz`, `.tar.zst`, and `.rar` via Windows' native `tar.exe` with zero third-party DLLs, drag-and-drop extraction, Zip-slip path
  traversal protection, and seamless Explorer interception.
- **Native Windows 11 Save As interception:** When **Choose files in Files** is enabled, Windows 11 `IFileSaveDialog` Save As dialogs
  now open in Sheen Files with the app's pre-filled filename, initial folder, and overwrite confirmation support.

### Polish & Fixes

- **Stuck downloads & pill cleanup:** Browser partial renames (`Unconfirmed *.crdownload`) and cancelled downloads now track and clear
  reliably in the Dynamic Pill, with an inline dismiss button.
- **Clean, non-overlapping layouts:** Fixed segmented picker, button, row, and shortcut conflict layouts across all 11 Settings pages,
  Quick Settings, Home, Widgets, Clips, Switcher, Customize Bar, and Task Manager.
- **Actionable AI provider status:** Claude Code and T3 Code rows in **Settings → AI limits** show accurate status (*Waiting for data*
  when the hook is already installed, *Off* when toggled off) with working click actions.

### 20 Standout Power Features

- **Speed & Capture:** Instant NTFS MFT file search when elevated (with automatic Windows Search fallback), one-shortcut Screen OCR
  (`Win+Shift+T`) and Clipboard Image OCR via built-in WinRT OCR, a 12× magnified Screen Eyedropper (`Win+Shift+C`) with HEX/RGB/OKLCH
  readouts, and Global Plain-Text Paste (`Ctrl+Shift+V`).
- **Command & Workflow:** Universal Contextual Action Palette (`Tab` / `Ctrl+K`) in Start Search and Clipboard History, expanded
  clipboard transforms (Minify JSON, Decode JWT, Base64 Decode, Clean URL Tracking, Case Cycle), Active Drop Shelf pipelines (Zip All,
  PNG/JPG conversion, Resize 50%, Strip EXIF, Copy Paths), and Global Text Snippets (`;trigger` expansion anywhere with `{date}`,
  `{time}`, `{iso}`, `{clip}`, and `{cursor}` tokens).
- **Window & Focus Mastery:** Shift+Drag Smoked-Glass Snap Zones (adaptive halves/quarters or ultrawide thirds with multi-zone border
  spanning), Hybrid Auto-Tiling (`Win+Alt+T` cycling Floating, Master-Stack, and `niri`-style Scrollable Strip with `Win+Alt+Left/Right`),
  Workspace Sessions (snapshot and restore app layouts across monitors), Always-on-Top window pinning (`Win+Ctrl+T`), Floating Live Glass
  Picture-in-Picture (`Win+Shift+P`), Focus Spotlight Dimmer, and an anti-cheat-safe click-through Smoked-Glass Performance Micro-HUD
  (`Win+Shift+O`, 0% CPU when hidden).
- **System Intelligence & Extensions:** Live browser download progress in the Dynamic Pill, passive Claude Code / Codex / custom hook AI
  agent status indicators, Runaway Process Guard (with Eco / Inspect / Dismiss / safe End actions) & Foreground Balance Advisor with
  persistent `process_rules.json`, Notification Stacking + Keyword VIP/Mute Rules + Snooze + searchable 24-hour Notification Archive,
  Quick Look PDF / SVG / Markdown / CSV / JSON / EXIF previews in Files, and a zero-SDK declarative `.toml` Extension System for custom
  Start search prefixes and bar widgets.

## 1.2.1

### Fixed

- **Settings & Looks Gallery clicks restored:** Fixed multi-strip scroll painting dropping hit targets and text-field carets in the upper
  480 px of Settings pages, restoring all 6 Looks Gallery presets, segmented pickers, sliders, accent swatches, profile actions, and hotkey
  recording.
- **No more faint box around taskbar widgets:** Matched the drop-shadow geometry to the circular pill corners, removed hazy dark-mode
  shadow tinting, and kept NineGrid stretch seams and outer shadow tails clean.
- **Cleaner Windows key in elevated games:** Added an opt-in **Settings → Shortcuts → Run as administrator** mode (with safe non-elevated
  app launching through Explorer COM) so the Windows key is intercepted with zero Start flash in elevated games and admin apps, and cut the
  non-elevated fallback delay by catching Windows Start immediately on uncloak/foreground.

## 1.2.0

### Better Looks (Zero Extra Overhead)

- **OKLab / OKLCH colour harmonies & crisp glass lighting:** Accent colours and dark/light glass tints are now derived perceptually so
  blues stay rich and yellows stay clean. Shadows use continuous-curvature squircles, smooth Gaussian falloff, subtle ambient tinting,
  and static blue-noise dithering to eliminate gradient banding.
- **Sharper edges, text & icons:** Hairline dividers and strokes snap cleanly to physical pixels at 125%–175% DPI, DirectWrite text uses
  tuned dark/light glass contrast parameters, interior cards carry a subtle 1 px top specular rim, bar lighting adapts when docked to the
  top edge, icons are optically balanced on load, and highlight corners & active-app indicators morph smoothly on GPU springs.

### New

- **Smarter Start launcher:** Convert units (`180 cm in ft`), currencies (`120 usd to eur`), timezones (`3pm est in warsaw`), and colour
  codes (`#3b82f6` with live swatch), search with `!yt` / `!gh` / `!w` / `!maps` bangs, and run `>` system commands (`> keep awake`,
  `> toggle hdr`, `> sleep in 30m`, `> empty recycle bin`, `> kill <app>`).
- **Window snapping & Virtual Desktops:** Snap windows into 14 layouts (halves, quarters, and ultrawide thirds) and switch, create, or
  move windows across Virtual Desktops directly from the Switcher.
- **Files & Task Manager power tools:** Dual-pane split view (`F3`), Batch Rename with live preview and undo, inline SHA-256/512
  checksums, on-demand folder size analysis, a Restart Manager file-lock finder (callable right from Files when a file is in use),
  per-process open TCP/UDP ports, and process Suspend/Resume.
- **Audio, hardware & calendar upgrades:** Per-app audio output routing, global Mic Mute (`Win+Shift+M`) with a status indicator, timed
  Keep Awake (Caffeine), Night Light colour warmth, linked multi-monitor brightness, quick display/refresh switching, one-click meeting
  Join buttons in the Pill and Home, Focus Sessions with automatic Do Not Disturb, preferred media player pinning with hover scrubbing
  and inline Pill playback buttons, and named Bar Profiles with automatic context switching.

### Easier to Use

- **Customize Bar mode & Looks Gallery:** Rearrange, add, or remove bar islands visually with drag handles and a live drawer, or pick
  from 6 curated one-click appearance presets.
- **Settings search, Shortcut Cheat Sheet & Safe Revert:** Search across all 11 settings pages with per-page Reset buttons, press `Win+/`
  for the visual shortcut cheat sheet, click-to-rebind custom hotkeys with conflict detection, export/import settings backups, and get a
  10-second auto-revert confirmation on big layout changes.
- **Everyday speedups:** Scroll-wheel and middle-click gestures directly on bar islands (volume, brightness, play/pause, DND), a Pill
  Drop Shelf for temporarily parking dragged files/images/text, natural-language timers/alarms/reminders (`timer 15m pasta`, `remind me at
  16:30 call Alex`) with `+5m`/`+10m` Pill snooze, one-click city detection & setup status badges for Weather/Calendars/AI limits, and
  dismissable single-use discovery tips.

## 1.1.2

### Fixed

- "Keep space for windows" reserves space at the edge of every screen again so maximised windows stop above the bar instead of going
  underneath it. Restored synchronous Explorer forwarding for Windows AppBar messages and cross-process `ABM_SETPOS` placement.

## 1.1.1

### Fixed

- Pressing the Windows key during fullscreen games or fullscreen videos no longer opens both the old Windows Start menu and Sheen's Start
  menu together or glitches the bar. The Windows key release is now masked atomically, leaving game mode no longer triggers a delayed bar
  rebuild, and elevated-game Start handoffs dismiss Windows Start cleanly before opening Sheen's Start.

## 1.1.0

### New

- **Files file-picker parity & long paths:** Save dialogs, folder pickers, and customized file dialogs now work with Files, destructive
  actions stay safely disabled while picking, and paths longer than 260 characters (`\\?\` and `\\?\UNC\`) work end to end.
- **File operations queue, conflict prompts & redo:** Background copies, moves, deletes, and ZIP archives now show live progress with
  cancellation, ask Skip / Replace / Keep both on conflicts, support both Undo and Redo, and undo cross-volume folder moves cleanly.
- **Task Manager power features:** Added a Command Line column, CPU affinity editor, crash-dump creation, Service startup-type switching
  (Automatic / Manual / Disabled), a multi-GPU selector, and saved sort, grouping, and expansion preferences.
- **International typing & scrollable popups:** Added IME composition and candidate positioning, double-click word selection, `Ctrl+Z` /
  `Ctrl+Y` undo in text fields, path-aware word navigation, scrollable context menus, and scrollable Glance text previews.
- **Modern Wi-Fi & accessibility:** Added WPA3-SAE, WPA, and Open Wi-Fi profiles plus multi-adapter support, interactive keyboard and
  accessibility targets for paired Bluetooth devices and top CPU/Memory/GPU processes, and scrollable high-DPI panels across every view.
- **Stronger update verification:** Added Authenticode and Ed25519 release signature checks and a deterministic readiness handshake between
  updating copies.

### Faster

- **Lower idle CPU & zero-polling telemetry:** Background loops pause automatically when the bar is hidden, the display is off, or a game
  is full screen. Audio capture uses event-driven WASAPI with precomputed FFT tables; notifications use filesystem change watches and a
  single batched query; Files enumerates folders with `FindFirstFileExW`; and search, clipboard stash, and Direct2D brushes/text/shadows
  use pre-folded matching and bounded LRU caches.
- **Non-blocking tray, keyboard & storage:** Keyboard hooks dispatch through a lock-free ring buffer, Explorer tray forwarding runs off the
  UI thread with existing-icon hydration, taskbar placement runs in-process without helper subprocesses, and config/log reads no longer
  stall the UI thread.

### Fixed

- Fixed dozens of edge-case bugs across every crate and helper script, including taskbar restore guards with `--try`, `Win+L` and
  `Ctrl+Alt+Tab` keyboard handling, AltGr text input, unclickable Task Manager startup toggles, ZIP self-packing and bomb limits, junction
  search cycles, Polish translation key collisions, calendar recurrence and IANA/Windows timezones without `VTIMEZONE`, GPU device-loss
  recovery, and high-DPI panel clipping.

## 1.0.4

### Faster

- Task Manager needs about a quarter less of the processor while it is open. It draws a graph again only when the line has moved far
  enough to be seen, and works at half the pace while you use another window.
- Start opens with less work the first time. Icons that arrive one after another are now painted together, and only where they are shown.

## 1.0.3

### Fixed

- The Windows key works in full-screen games. It opened the old Start menu of Windows, with no way to the bar. Now it brings Sheen's Start
  and the bar, and the same key or Esc takes you back to the game.

### New

- When a browser or another program asks for a file, for example for an upload, you choose it in Files. It begins in the folder you used the
  last time. The button beside Cancel opens the window of Windows instead, and the switch for all of it is "Choose files in Files" under
  Settings → General. Saving a file and choosing a whole folder still use the windows of Windows, and so do programs that add options of their own.

## 1.0.2

### Fixed

- "Show in folder" in a browser no longer makes the browser wait. Windows held it up for 20 seconds because it was looking for a window
  of Explorer that never came. Files now opens at once, with the file selected.
- Task Manager opens ours from the pins on the bar, from Start and from search. A pin of the one from Windows turns into ours.
- Files no longer draws every picture in a folder again when one file there changes, which made it slow during downloads.

### New

- "Our Task Manager everywhere" under Settings → Shortcuts. With it on, Ctrl+Alt+Del and other programs open ours too. Windows asks for an
  administrator once. Turn it off again before you delete Sheen.

## 1.0.1

The first public version. It starts from Smooth 0.5.0 by fursonek.

### New

- Files, a file explorer with tabs, tiles, previews, undo and ZIP files. It opens with Win+E, and folders opened from other programs go
  there too.
- Task Manager, with processes, performance graphs, startup apps and services. It opens with Ctrl+Shift+Esc.
- One look for everything: neutral smoked glass, light that follows the pointer along the edges, and one accent colour.
- Sheen updates itself. It looks for a new version every two hours and installs it when you have been away for a minute and nothing is
  playing full screen. The switch is under Settings → About.
- Limits of Antigravity and Gemini on the bar, beside those of Claude Code, and only for the tools you use.
- A tool that removes WinRust when its own uninstaller is missing.

### Better

- Changes that other people had written for Smooth are included. Their names are in the README.
- When the Windows taskbar is at the top or a side, Sheen tells you once how to move it to the bottom, where Windows can hide it.

# Changes in Smooth, before Sheen

## 0.5.0

### New

- Icons of programs in the background can be pinned to the bar. Choose "Pin icons" in quick settings, or go to Settings → Bar → Tray
  icons.
- With a bar on every screen, each can show only the apps that have a window there. It is "Open apps" under Settings → Bar.
- Panels can float beside the bar, so nothing on it moves when they open. Turn on "Floating panels" under Settings → Bar.
- The preview of a player has buttons for previous, pause and next, and they reach that player and no other.
- The volume of each app is one click away: the arrow next to the volume in quick settings.
- The size of the app icons on the bar can be chosen, from 16 to 32 pixels.
- A middle click can close an app instead of opening a new window. There is a switch for it under Settings → Bar.
- The disk island can show how busy the disk is instead of the free space.
- The accent can be the one of Windows. That also follows programs with moving wallpapers when they set it.
- The brightness of a screen that shows HDR can be changed.

### Better

- Search finds files on all disks when Windows is set to index them.
- New programs show up in Start within seconds, and uninstalled ones leave it.
- A click on a notification opens what it is about when the program says where that is.
- The bar steps aside for more games, not only those from Steam.
- Another tab or another page of the settings changes only what is new, and the rest no longer blinks. Changing a colour or a size no
  longer takes you back to the top of the page.
- Icons in the notification area are sharp.
- A picture of the wallpaper stands in for the glass on Windows 10, and the icons there are no longer empty boxes. Smooth is still made
  for Windows 11.

### Fixed

- SourceTree and other programs that show their progress on the taskbar no longer crash at their start.
- Menus of icons in the background stay open, and the bar no longer covers their last entries.
- Pinned profiles of Chrome and Brave have their own icon, open, and keep their windows to themselves.
- The bar comes back over maximized windows that draw their own title bar.
- Programs that dim the screen or draw on it no longer make the bar go away.
- Alt+Tab goes to the previous window even when the pointer lies over another one.
- Turning off the bar on other screens no longer crashes Smooth when the settings are open on one of them.
- A laptop beside a bigger screen has its brightness back, and a screen that cannot be dimmed no longer dims another one.
- Events made in other time zones show at the right time. Events on weekdays stay away from the weekend, and those that give their length
  have one.
- "timer 1.5h" runs for an hour and a half, not for fifteen hours.
- A screenshot flies into the pill once, not twice.
- The preview of a colour stays in sight while you pick it.

Most of this was made by people who joined in since the last version. Thank you @yanexx01, @W4L0KI, @marotherwise, @ardakrt, @till-tus,
@AetherLapse, @usopp-sama, @VitorAf0nso, @desmonub, @juminai, @MihCWats, @samu-el, @Kukzze, @yrCodem, @uqruu8, @arex6240,
@Jnyananjan, @dlndaii, @n3vzery, @electr0x0 and everyone who wrote down what went wrong!

## 0.4.1

### Fixed

- Maximized windows end where the bar begins. The space for the bar was not kept before, so it covered their edge.
- Pinned programs like Steam and Proton VPN have their icon back, and open with a click.
- Icons of programs in the background stay in the list. Some of them, Proton VPN for one, were gone after a moment.
- Windows of programs that run as administrator come back when you click them on the bar.
- Pins keep the order they have on the Windows taskbar, also when some of the programs are open already.
- Smooth no longer closes right after its start on some versions of Windows when there are a few notifications.
- The bar no longer waits for the Windows taskbar to answer. That could make it hang, most of all on older versions of Windows 11.
- Events that repeat every month show all their dates, and "the second Tuesday" or "the last working day" are understood.

### Better

- Win+B goes to the icons of programs in the background. The arrow keys move between them, and Shift+F10 or the menu key opens their
  menu.

Most of this comes from people who found the cause or sent the fix. Thank you @sakazux, @sh-ayu, @pyrosensei, @pabloescobar-reborn,
@sivasaiboggu and @MortezaFp!

## 0.4.0

### New

- Win+V opens what you copied: texts, links, colours, files, and pictures large enough to see. Type to search, and Enter puts it
  right where you were typing. What you need often can be kept for good.
- A screenshot flies into the pill and waits there for a few seconds. Drag it into a chat or a folder, or point at it for a closer
  look and draw on it. It goes away by itself and stays in the list. If you would rather not see it, there is a switch under
  *Settings → Notifications*.
- Everything in the list can be dragged out into any program.

### Better

- The bar no longer comes out over a game or a video in full screen when the pointer gets to the edge of the screen.

## 0.3.1

### Better

- A program started from Start, from search or from the bar has the keyboard at once. Before, you often had to click into it first,
  most of all with browsers.

## 0.3.0

### New

- The menu of an app in Start and in search opens the location of its file, and uninstalls it after a question. Apps from the Store
  also have a way to their settings there.
- The menu of an app on the bar opens the location of its file too.

### Better

- Menus over a panel are frosted, so that the text under them no longer shines through.

## 0.2.0

The first version to download, and the first that can replace itself with the next one.

### New

- Smooth looks for new versions. The pill says when there is one, a click shows what is new, and one more click brings it. If the
  new version does not start, the old one takes its place again.
- Windows can be moved by dragging their preview out of the bar, also to another screen.
- The agents of T3 Code can speak up in the pill when they need an answer. It is off until you switch it on under Notifications.
- Apps found by searching can be pinned to Start.

### Better

- Alt+Tab lays windows out wider than tall, so two or three of them are next to each other.
- A bar that hides comes back faster, and spreads out from where the pointer is.
- AI limits take less room: small rings on the bar, everything else after a click.
