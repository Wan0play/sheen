# Removing WinRust without its uninstaller

Use this only if *Settings → Apps → Installed apps → WinRust → Uninstall* fails because `WinRust.exe` is gone.

1. Copy `Replace WinRust.cmd` and `remove-winrust.ps1` into the folder that has `sheen.exe`.
2. Double-click `Replace WinRust.cmd`. Don't start it as administrator: it asks for those rights itself when it needs them.

The script follows the steps of [WinRust's own removal code](https://github.com/HuhDept/WinRust). It writes a backup and a log into the `data` folder first. Then it puts back the values WinRust had saved, removes its tasks, services, shortcuts and programs, and makes Explorer the shell again. Sheen starts at the end and with Windows from then on.

It was tested against a pretend PC in 8 situations and has been run on one real PC.
