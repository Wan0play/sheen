# Sheen

Sheen is a new front end for Windows 11. It replaces the taskbar, Start, Alt+Tab, quick settings, File Explorer and Task Manager, and draws all of them on the same dark smoked glass.

It is one native program written in Rust, about 6 MB, with no browser engine inside and no account.

[![The opening title of the launch film, with the bar underneath](docs/images/film.jpg)](https://www.youtube.com/watch?v=EflXzayzy1U)

[Watch the launch film on YouTube](https://www.youtube.com/watch?v=EflXzayzy1U) (one minute, with sound).

![Files, with a folder as a list and as pictures](docs/images/files.jpg)

![Task Manager, with the list of processes and the processor graph](docs/images/tasks.jpg)

The two pictures above are drawn by the program's own code over a made-up desktop, with made-up files and numbers.

## The bar

The bar floats at the bottom or top of every screen and is made of separate islands: your apps, date and weather, memory, processor, graphics card, disks, network. Drag them into the order you want, or switch off the ones you don't need. Hovering over an app shows its windows live. Rest on one of them and it shows at full size, in its place.

One island, the pill, shows whatever matters at the moment: music, a running timer, a notification, the volume. Click it for the player, a to-do list, your calendar and the things you copied last.

The Windows key opens Start and search, which finds apps, Steam games, settings and files, and does sums. <kbd>Alt</kbd>+<kbd>Tab</kbd> shows live windows that you can filter by typing. <kbd>Win</kbd>+<kbd>V</kbd> lists what you copied, pictures included, and <kbd>Win</kbd>+<kbd>A</kbd> opens quick settings. Any of these keys can be given back to Windows in the settings.

If you use AI tools with a plan limit, the bar can show how much is left for Claude Code, Antigravity, Gemini, T3 Code or Codex.

## Files

Files opens with <kbd>Win</kbd>+<kbd>E</kbd>. It has tabs, a path bar you can type into, pinned folders, and drives with their free space. A folder can be shown as details, tiles or icons in four sizes, and <kbd>Alt</kbd>+<kbd>P</kbd> opens a pane with a preview of the selected file.

Copying, moving, renaming and deleting can all be undone with <kbd>Ctrl</kbd>+<kbd>Z</kbd>. Permanent deletion is the exception, and it asks first. ZIP files can be made and unpacked from the right-click menu. *Show more options* opens the menu Windows would have shown, so the entries of 7-Zip, Git and the like are still there. Most of the shortcuts from File Explorer work the same way here.

While Sheen runs, folders opened from other programs go to Files as well, including "Show in folder" in a browser. Quit it and File Explorer takes over again. The switch for this is *Settings → General → Open all folders in Files*.

## Task Manager

<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> opens it. To have it open from <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Del</kbd> and other programs as well, switch on *Settings → Shortcuts → Our Task Manager everywhere*. That needs an administrator once. Switch it off again before you delete Sheen, because Windows would keep looking for it. There are four pages:

- Processes, grouped by app, with processor, memory, disk and graphics use. You can end a task or its whole tree, change its priority, or put it in efficiency mode.
- Performance, with a minute of history for the processor (whole or per core), memory, graphics card, disks and network.
- Startup apps, which you can switch on and off.
- Services, which you can start and stop.

Some of this needs administrator rights, and there is a button for that in the corner.

## The look

The glass is neutral and dark. Light follows the pointer along its edges, and every graph uses one accent colour, which you can choose or take from Windows. It stays see-through when transparency is switched off in Windows. There is a light theme too, and a calmer style without the bouncing.

## Installing

You need Windows 11 on x64.

1. Download `sheen.exe` from [Releases](https://github.com/Wan0play/sheen/releases) and put it in a folder of its own.
2. Run `sheen.exe --try`. It appears next to your normal taskbar and takes none of your keys.
3. If you like it, close it from its settings and run `sheen.exe` without `--try`.

Sheen isn't signed with a certificate yet. That is why Windows may say *Windows protected your PC* the first time: it hasn't seen this file often enough to know it. Before you go on, you can check that the file is the one built here:

- `Get-FileHash sheen.exe` in PowerShell has to show the sum in the `SHA256SUMS.txt` of the same release.
- From 2.7.1 on, `gh attestation verify sheen.exe -R Wan0play/sheen` says that GitHub built it from this source.

If your antivirus names a threat, leave the file alone and please [open an issue](https://github.com/Wan0play/sheen/issues) with the exact name it gives and the version of Sheen. With Microsoft Defender the name is under *Windows Security → Virus & threat protection → Protection history*. Only with that name can a false alarm be reported to those who make the antivirus.

## Uninstalling

Sheen is a portable single-file executable and writes no system files outside its own data folder (unless you opt into autostart or system-wide Task Manager replacement).

1. **Undo optional Windows integrations** (if you turned them on):
   - Open *Settings → Shortcuts* and turn off **Our Task Manager everywhere** and **Run as administrator** (this removes the `taskmgr.exe` debugger entry and the elevated scheduled task).
   - Open *Settings → General* and turn off **Start with Windows**.
2. **Quit Sheen cleanly:** Click **Quit** under *Settings → About* (or right-click the bar → **Quit**, or run `sheen.exe --quit`). The Windows taskbar returns immediately.
3. **Delete the program and its data:**
   - Delete `sheen.exe`.
   - Delete the portable `data` folder next to `sheen.exe` (if you created one) or `%LOCALAPPDATA%\Sheen` to remove saved settings, clipboard history, notes, and logs.

If the Windows taskbar ever fails to reappear after a forced termination, run `sheen.exe --restore` before deleting it, or restart `explorer.exe` from Task Manager (`Ctrl+Shift+Esc` / `Ctrl+Alt+Del`).

## Updates

Sheen looks for a new version every two hours and installs it once you have left the PC alone for a minute, then shows what is new. If you'd rather decide each time, turn off **Install updates by itself**, in the window that tells about a new version or under *Settings → About*. The previous copy (`sheen.old.exe`) is kept beside `sheen.exe` as an automatic rollback backup if a new version ever fails to start or gets blocked. The notes for each version are in the [changelog](CHANGELOG.md).

`sheen.exe --quit` ends it and brings the taskbar back. If something ever leaves you without one, run `sheen.exe --restore`. If you also have no desktop, press Ctrl+Alt+Del, open Task Manager, choose *Run new task* and type `explorer.exe`.

`sheen.exe --files` and `sheen.exe --tasks` open the two new windows on their own.

## Coming from WinRust

Both programs replace the same parts of Windows, so remove WinRust first. Its own uninstaller is the right way: *Settings → Apps → Installed apps → WinRust*.

That uninstaller can go missing. On the PC this was made for, `WinRust.exe` had disappeared, and the entry in Installed apps depends on that file. [`tools/remove-winrust`](tools/remove-winrust) is for that case. It makes a backup, puts back the values WinRust saved, brings Explorer back as the shell and removes the programs. It has been run on one PC so far, where every step succeeded.

## How well it is tested

It runs on one computer: Windows 11, a Radeon RX 9060 XT, and two screens at 3440×1440 and 1920×1080. There, a self-check of Files and Task Manager passed 45 of 45 tests. They cover copying, undo, ZIP files, the Recycle Bin, processes, graphs and window handling.

If your Windows taskbar is at the top or a side of the screen, set its position to Bottom first (*Settings → Personalization → Taskbar → Taskbar behaviors*). Windows 11 can't hide it in the other positions, so it would keep an empty strip there.

These parts are written but have had little or no testing on a real desktop:

- drag and drop between Files and other programs
- pasting files that were copied in another program
- the *Show more options* menu
- touch screens, laptop batteries and brightness, joining a Wi-Fi network, ARM64

Keep a backup of files you care about, as you would with any young file manager.

## Privacy

There is no telemetry and no account. These parts use the network:

- The check for new versions asks this repository on GitHub, and downloads the new one from there. You can switch it off under *Settings → About*.
- Weather, GitHub activity, calendars and AI limits from a web address only connect once you set them up.
- *Search online* in Task Manager opens your browser with the name of the process.

What you copy, your settings and your to-dos stay in a folder on your computer. To keep that folder beside the program, put an empty folder named `data` next to `sheen.exe`.

## Code signing

The releases are not signed yet. [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md) says how they are built and who approves them, and [docs/RELEASE_SIGNING.md](docs/RELEASE_SIGNING.md) what is ready for the day there is a certificate.

## Building it

Install [Rust](https://rustup.rs) and the Visual Studio C++ build tools, then:

```
cargo build --release -p sheen-shell
```

The program is `target\release\sheen.exe`. On Linux, `--target x86_64-pc-windows-gnu` works with MinGW installed.

| | |
|---|---|
| `crates/apps` | what Files and Task Manager are and how they look, without any Windows in it, with tests |
| `crates/shell/src/apps` | the same two on Windows: file operations, measuring, windows |
| `crates/core/src/room.rs` | the space of the hidden taskbar |

The other crates are described in [docs/DESIGN.md](docs/DESIGN.md).

## Credits

Sheen grew out of [Smooth](https://github.com/fursonek/smooth) 0.5.0 by [fursonek](https://github.com/fursonek), and about 70% of the code is still from there: the bar, the pill, Start, search and the settings. Files, Task Manager, the glass and the changes around them were added in December 2026.

These people wrote changes for Smooth that are included here: BlackSoul1337, Swetank Pritam, x1ndi, Bilal Tahir, Gleb, uqruu8, David Dimitriev, DanielXPJ, VitorAf0nso and LucasDECEBAL.

The additions were written with Claude.

## Licence

GNU GPL version 3: see [LICENSE](LICENSE). The crates `motion`, `shapes` and `compose` are under MIT or Apache 2.0.

Sheen is an independent project. It is not affiliated with Microsoft or with the author of Smooth.
