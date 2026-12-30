# Privacy

This page is about Sheen from this repository and about Sheen Desktop in the Microsoft Store. Both are published by UBD Studio.

There is no account, no advertising and no telemetry. UBD Studio receives nothing from Sheen: no personal information, no usage figures and no crash reports.

## What Sheen looks at on your computer

Sheen takes the place of the taskbar, Start, File Explorer and Task Manager, so it works with the same things they do. Only what you use is read:

- your files and folders, to show them, search them and do what you ask with them
- open windows and running programs, to list, preview, switch and close them
- notifications, media playing, sound, network and battery, to show them on the bar
- what you copy, for the list of copied things. Text that looks like a password or a code is hidden there and deleted again after a short time, and you can switch the list off
- the keys you press, to answer shortcuts like the Windows key. If you make text snippets, the last few characters you typed are compared with their triggers. This happens in memory only, and nothing you type is stored or sent
- to-dos, notes and settings you enter
- the limits of AI tools you have installed, if you show that island. They are read from files these tools keep on your computer

All of it stays on your computer, in the folder of the app.

## When Sheen uses the internet

Each of these starts only after you set it up or press it:

| Feature | Connects to | What is sent |
|---|---|---|
| Weather | open-meteo.com | the name of the place you search for, and later its coordinates |
| Finding your place for you, when you press that button | ipwho.is | nothing but the request itself. The site answers with the town your internet address belongs to |
| GitHub activity | github.com | the user name you typed |
| Calendars | the address you entered | the request for that calendar |
| AI limits from a web address | the address you entered | the request for that address |

As with every connection, the other side sees your internet address. Their own privacy policies apply.

Searching the web from Sheen opens your browser with the words you typed.

The version from GitHub also asks this repository whether there is a newer version and downloads it. You can switch that off under *Settings → About*. The version from the Microsoft Store is updated by the Store and never does this.

## Deleting it

You can remove copied things, to-dos, places, calendars and accounts in Sheen itself. The version from the Microsoft Store takes all its data with it when you uninstall it. For the version from GitHub, delete its folder `%LOCALAPPDATA%\Sheen` as well.

## Questions

Ask on [GitHub](https://github.com/Wan0play/sheen/issues). If this page changes, its [history](https://github.com/Wan0play/sheen/commits/main/PRIVACY.md) shows how.

Last changed on 30 December 2026.
