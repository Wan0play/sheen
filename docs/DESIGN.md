# How Sheen works

This is the map: what the parts are, which rules hold them together, and the reasons that cannot be read from the code.

## Rules

1. **The taskbar can always be brought back.** Everything that touches it is written so that the program may die on the next line.
2. **Nothing runs when nothing happens.** The program sleeps in `GetMessageW`. There are no frames, no polling for things that can
   announce themselves, and what must be polled (processor load, for example) is polled only while it is on screen.
3. **What moves is moved by the compositor.** The program says where things should end up; Windows' own compositor gets them
   there, on its own thread and at the refresh rate of each screen. A busy program does not make a movement stutter.
4. **What can be decided without Windows is decided in `core`** and has tests.
5. **No guest code in other programs.** No injection, no hooks inside other processes, no changed system files.

## Crates

```
motion   springs; no dependencies            ┐
shapes   colours, palettes, rectangles       ├ MIT or Apache-2.0, usable on their own
compose  glass, text, small moving parts     ┘
core     settings, dates, search, parsers, which button belongs to which window
platform windows, keys, sound, media, network, notifications, taskbar, tray
apps     Files and Task Manager: what they are and how they look, no Windows in it
shell    state, views, input, and the loop that ties them together; the Windows side of the two apps is in `src/apps`
```

`compose` knows nothing about the shell, `platform` draws nothing, and `core` has no Windows in it.

## One screen

Each monitor has a pair of windows covering all of it:

- the **showing** window has no redirection bitmap, holds the tree of visuals and lets every click through;
- the **input** window is invisible and has a region cut to the islands and panels, so clicks elsewhere reach whatever is below.

One pair per screen, however many islands there are, is what makes a pill able to grow into a panel without any window being
resized. With *Floating panels* enabled, the same pair draws the panel separately and leaves the islands in place.
Neither window ever takes part in Alt+Tab, Win+Tab or “show desktop”.

Above the painted content come live window pictures from the window manager (`compose/thumbs.rs`).

## Glass

A `Glass` is a backdrop, a tint, a rim, a shadow and content. All of them are tied by expressions to **five numbers in one property
set**: x, y, width, height, corner radius. The springs run on those numbers. The parts cannot drift apart while the shape
changes, because none of them has a size of its own.

Four backdrops: *live* (blurred windows behind, from the host backdrop brush), *wallpaper* (a blurred picture painted once, the
cheapest that still looks like glass), *mixed* and *solid* (also used when Windows is told to show no transparency).

With *Liquid Glass edges* on, the rim is brighter and faintly tinted. It does not bend what is behind: `glass::displace_supported` asks once, and the
compositor takes no displacement map in its effects.

A single visible piece of live glass costs dwm.exe work with every frame of the screen, whatever is behind it. *Mixed* is live, but an
island has the picture of the wallpaper in its place (`Glass::calm`) as long as no window reaches the strip the bar is in
(`wins::behind`). The live brush is taken off then, because only that saves anything. What opens from the bar stays live. When Windows does not
fill the screen with the wallpaper, the picture would differ from it, so there is none and everything stays live.

Files and Task Manager cover far more of the screen than the bar, so live glass costs most there. They lie on the still picture of the wallpaper
(`Host::place` keeps it in line with the desktop), and *See through Files and Task Manager* brings the live one back.

The live backdrop shows what is behind the *window*, never the glass below in the same window. So a menu, which opens over panels, has a second
blur between backdrop and tint that takes care of those (`Glass::over`).

## Movement

`motion` describes springs by angular frequency and damping, and keeps an exact model of each one that runs. When a movement is
interrupted, the model supplies the position and the velocity at that moment and the next spring starts from there. This avoids asking
the compositor, whose answer would be a frame old.

Measured, because the documentation says otherwise: what the Windows spring animation calls `Period` is `1/ω`, not the time of one
oscillation.

Three things move on layers of their own, so that they never have to know about each other:

- An island sits in a *carrier* (`compose/play.rs`) that takes it over the edge of the screen and back. All islands set out from the pointer: the delay grows
  with the distance to it, and what is close starts smaller and is damped less, so it swings further. That is why the bar looks fullest where the
  pointer is. A carrier that is called back halfway turns around where it is.
- An app icon is two visuals. The outer one glides along the bar and grows under the pointer, by an expression; the inner one is squashed by a click
  and hops.
- The highlight of a button is squeezed, and a round light clipped to the button spreads from the click. It is thrown away afterwards.

To put a moving value somewhere *at once*, start an animation of a millisecond (`glass::put`). Stopping the old one and setting the value looks right
and is wrong now and then: the compositor skips a value it believes to be there already, and does not know where an animation has left it.
For the same reason a spring from a value to the same value is not started at all.

If Windows is set to show no animations, values jump and only short fades remain.

## Painting

A view is a function `fn(&mut Ui)`. It draws itself and, in the same pass, records what it is made of: clickable spots with their action and
accessible name, and things that must move (progress, wave, caret, running text). The record is then used for hit
testing, keyboard focus, hover frames and screen readers. There is no tree of widgets that could disagree with the picture.

Everything that changes has a topic (a bit). A message sets bits, and a surface repaints if it cares about one of them. Icons are the exception: a page remembers which were missing when it was painted, and only those bring it back, many at a time. Long lists are
painted in strips, only near what is visible.

Direct2D draws into composition surfaces. The device is WARP, Windows' software rasteriser: the pictures are small and
rarely change, and on the computer this was written on the driver of a hardware device alone took the program from 31 to 110 MB. The blur, the springs and the blending are done by
the compositor on the graphics card either way. The device can be lost at any time, so everything on it can be rebuilt.

Icons are taken straight from the files they are in. The usual way, `IShellItemImageFactory`, leaves every icon it has touched in a list of the shell's, at
256×256 and for as long as the process lives, which made 48 MB for some 230 apps.

## The loop

```
wait → window procedures write events into a queue → events and messages from
threads change the state and set topics → repaint what cares → publish names
for screen readers → wait
```

A window procedure only writes down what happened. Nothing re-enters the program halfway through a change, which is what makes one
mutable `App` possible without locks.

Four things learned the hard way:

- wait in `GetMessageW` with a timer, not in `MsgWaitForMultipleObjects`: the compositor sends out changes from inside `GetMessageW`;
- `GetMessageW` handles *sent* messages without returning, so an event written down there is followed by a posted one;
- the dispatcher queue controller must live as long as its thread;
- do not touch the compositor in a tick that changes nothing, because every touch makes it draw a frame.

Slow work (files, network, icons, sound, media) lives on other threads and answers with messages.

## Keys

The low-level keyboard hook has a thread to itself and only runs a small state machine (`platform/keys.rs`, tested key by key). If the hook did
not return within the time Windows allows, it would be removed without notice, so nothing else may happen there. The machine also compares
its idea of the held keys with the real one, since key releases disappear behind the lock screen and administrator prompts. And a release always
goes where its press went: if Windows saw Ctrl go down and not come up, it would stay down for every program.

## Handing on the keyboard

Start needs the keyboard, so its window is the one in front when something is launched from it. Windows lets a program we start take over from there,
but takes that right back at the next key, and the release of Enter is one. A browser that is running already never had it. The new window would then
lie on top without the keyboard. So whoever starts something says so (`App::expect`), and the first window that is new, or that flashes because it may
not come forward, is brought to the front by us. If the keyboard has moved on in the meantime, nothing happens. If no window comes, the keyboard
goes back to where it was before Start.

## What was copied

`core/stash.rs` keeps the list, `shell/clips.rs` does everything with it. Pictures are saved the way they were copied, each in a folder
of its own, so that the file can have a name that says something wherever it is dragged to. The folder is named after the
picture, so the same one is never there twice. There is room for 60 pictures and 150 other things; what is kept for good does not count.

Pasting is a short wait rather than an action. The thing goes on the clipboard, the window from before gets the keyboard back, and Ctrl+V is only
pressed once that window has had it for a moment and *every key is up*. An Enter still held down would repeat in the other window, and in a chat that
sends the message. If the window does not come, or runs as administrator, it stays with copying, and the pill says so.

A picture counts as a screenshot if it comes from a program that takes them, or right after the keys for one. It then flies from
the pointer to its place in the pill. While the editor of the Snipping Tool is in front, each stroke copies the picture again;
only the last version is worth keeping, so it replaces the one before.

Windows runs a drag in a loop of its own until the button is let go. That loop has a thread for itself (`shell/take.rs`), which borrows the state of the
mouse from ours, or the bar would stand still for as long. Only copying is offered, so no program can take the file out of the list.
The picture on the pointer is ours: Windows draws one only over programs that ask for it, and none on the way there. It leans back from the way it
goes, and a screenshot that nobody took flies back into the pill.

## Taskbar

1. `hide` writes the current state of the taskbar to `taskbar.txt`, then sets it to hide itself and hides its windows. While the file
   exists there is something to put back.
2. The guard process waits for the main one to end, for whatever reason, and puts it back. It is started by an intermediate process that ends at once,
   so it does not belong to the process tree of the main one and “End process tree” does not reach it.
   If Explorer is down at that moment, the guard keeps trying for ten minutes.
3. If both die, the next start (or `sheen --restore`) finds the file.
4. If Explorer restarts, it broadcasts `TaskbarCreated`. The new taskbar is hidden again.

Whoever asks Explorer for something waits for its answer. That is what the thread `taskbar` is for: the interface only ever leaves a
request there and goes on, even if Explorer never answers. On the way out it waits two seconds, and leaves the rest to the guard.

The bar reserves its strip as an ordinary app bar, so maximised windows end above it. A bar that hides by itself reserves nothing.
A second copy of the program (`--strip`, gone at once) says where the strip is: Windows hands the rectangle over in shared memory, but only
between two processes, and the first `Shell_TrayWnd` it finds is our own.

## Hiding

What a screen shows of the bar is one of four things (`Side` in `shell/overlay.rs`): all of it, only the pill, only a panel in the middle
of the screen, or nothing. A pure function decides, from whether the bar is unwanted there (a full-screen window, the setting, a window that
reaches it), whether the pointer called it back, whether something of it is open, and whether the pill has something to say.

- The islands are one row in the middle of the screen. A pill that comes out alone takes the middle itself, and slides to its place in the row
  if the rest of the bar follows.
- With nothing to show, the window is hidden too, so the system can hand the screen to a video or a game directly.
- The input window keeps a thread of two pixels along the edge. Touching it lights up the place at once, and 30 ms later the bar comes out
  from there. It leaves once the pointer is 80 units away.
- What is full screen has the edge to itself, without the thread. A video has buttons down there, and in many games the pointer wanders about
  unseen while the mouse turns the view.
- The space between an island and the edge belongs to the island. The pointer that called the bar is right there, so it already points at something,
  and the edge is easy to hit.
- To notice windows that come close, Sheen listens to the end of every move, and to changes of place only from the thread of the window in
  front: listened to globally, they are reported for everything that moves, the pointer included. A look every two seconds catches the rest.

## Moving windows

A preview dragged out of the bar becomes a card of its own (`Overlay::haul`). It follows the pointer without a spring, on every
screen it touches, so between two screens each shows its part. The outline is where the window will go; no outline means that
letting go changes nothing: over the bar, over the place the preview came from, or on the same screen for a maximised window.

`wins::landing` works that out from the window as it is now, and `wins::move_to` does it. An ordinary window keeps its size,
corrected for the scale of the other screen, and its invisible edges do not count. A maximised one has to be restored first:
Windows keeps it on its screen otherwise. Everything is posted, never sent, so a program that hangs cannot take the bar with it.

The live picture is moved, not registered again, or it would blink with every step of the mouse.

`wins::glide_to` is an experiment (`trying.glide`). A live picture of the window that travels while the window waits would look the same, but nobody
can hide a window of another program: Windows answers *access denied*, and what is left (making it transparent, or parking it off the screen) leaves it
lost if we die on the next line. So the window itself is carried. It gets its new size once, before it starts, because each size makes the program
paint itself again, while a place is only a number for the compositor. Whoever does not keep up is put there at once.

## Full-size previews

`platform/peek.rs` asks the window manager for what the taskbar of Windows shows when the pointer rests on a preview: export 113 of `dwmapi.dll`,
which is not documented. It hides the other windows and shows the one, also when that is minimised, and nothing of ours is drawn or runs meanwhile.
A larger live picture of our own would lie above everything. Our windows are excluded from it
(`DWMWA_EXCLUDED_FROM_PEEK`), so the bar and the previews stay. The first one comes after 400 ms, the next at once, and it goes 150 ms after the
pointer has left, so the gap between two previews does not show the desktop for a moment. Whatever closes the preview ends it at once
(`App::stop_peek`), and the guard ends it when Sheen is gone: Windows does not, and would leave
the other windows hidden. Windows refuses all of it while *Enable Peek* is off in
its performance options, as on servers. That choice is left alone, and the settings say so.

## Notification-area icons

Programs send their icons to the window of class `Shell_TrayWnd`. Sheen has one of the same name in front of Explorer's, reads each request, and
passes it on unchanged, so Explorer stays up to date and takes over without a gap when Sheen ends. The layout of those requests is
not documented by Microsoft; the notes of the [ManagedShell](https://github.com/cairoshell/ManagedShell) project (Apache-2.0) were the source.
The parser accepts any bytes without panicking.

## Badges and progress

`ITaskbarList` finds the property `TaskbandHWND` on the first `Shell_TrayWnd` and sends everything to the window in it. That is a small window of
ours (`platform/band.rs`), which reads progress and badges and hands each message on to Explorer's. The numbers of the messages are not documented
either; they were found out by calling every method of `ITaskbarList4` with a window of our own in place, and `platform/tests/band.rs` does so again
from a second program. Some come with memory that only the owner of the window can read, so it is copied for Explorer. Copying a file reports
thousands of steps; only those that move the bar by what can be seen reach the interface. Nothing on the bar keeps moving while an app is busy
for an unknown time, because that alone would keep the graphics card awake.

What an app opened last comes from `IApplicationDocumentLists`, which lets a program ask for the list of another one. An app without a name of its
own goes by its path there, with the number of a known folder in place of its beginning.

## Films in Files

`platform/film.rs` uses what Windows has: the property system for length and size, Media Foundation for a few pictures out of a film, and
`MediaPlayer` for the preview. Editions without media parts have no `mfplat.dll`, so its functions are looked up when they are needed and Sheen starts
without them. Sixteen small pictures are taken out of a film once the pointer has rested on it, the place under the pointer first, on the graphics card
where it can. At most three films are kept, for twenty seconds. The player shows its picture through the compositor, on a layer above the window, so
nothing of ours is drawn for a frame of film; only its time line is, as often as it gets longer by a pixel. Nothing of it exists while no preview is open.

## Formatting a drive

Sheen erases nothing itself. `SHFormatDrive` opens the window Explorer opens, and that one knows the sizes and file systems, refuses the disk with
Windows on it, warns, and sees to the rights. Code of our own for this would be a second place to get it wrong, in a program that virus scanners do not
know yet. What Sheen adds comes before (`Files::draw_format`): which device it is, how full, and what is in the way.

- A letter is not a disk. `platform/volume.rs` has the name Windows gives a volume and its serial number, and if that has changed since it was drawn,
  nothing opens. Without such a name (`subst`, the network, made-up disks) nothing is offered.
- A page file is asked for with `EnumPageFiles`, as Windows never lets go of one before a restart. Programs in the way are those that run from
  the disk or have a folder at its top open; who has a file further down open is only known with administrator rights, so the list may be short.
- Windows formats no disk that is in use, and would offer to tear it away from whoever uses it. So every window of Files leaves it first
  (`window::tell_disk`), since watching a folder keeps it open, and the index over whole disks is dropped until the window is closed (`Call::Leave`).

## Things that change places

`apps/flow.rs` remembers where each row was drawn. When the order changes, rows go from there to their new place, what is gone fades where it was, and
what is new fades in. It takes a fifth of a second and not a frame when nothing moved. Where most of a list is gone at once, as with a filter, it just
switches, and so do the results of a search, which would never come to rest.

## What slowed the PC

An experiment (`trying.slow`). A thread of its own looks every 30 seconds (`stats::Census`). Windows counts processor time and bytes by itself, so each
look covers all of the time since the last one and nothing in between is missed, only thinned out. `core/slow.rs` keeps nothing of it but the stretches
when something was full, with the three programs that took most of it, in `slow.json`. Bytes to and from disks include what came out of the cache, so
for disks the names are a hint and not a proof.

## For everyone

`uia.rs` answers screen readers from a copy of what is on screen. For the bar and its panels it is made after every repaint. Files and Task Manager
only make one once somebody has asked for it (`WM_GETOBJECT`) and is still listening: `Ui::part` gets a closure for the name, which is not called
otherwise, so for everyone else it costs a comparison. What such a program wants comes back as `Input::poke` and goes the same way as a click. Choosing
a file and opening it are different wishes there: `Select` puts the keyboard on it, `Invoke` opens it.

The text size of Windows makes everything larger and not only the letters, since what surrounds them was measured for them. On the bar and in panels
it stops where the largest panel would no longer fit on the screen. A contrast theme gives four colours, and `Palette::of_contrast` makes the rest
out of them; nothing softens them for what is behind the glass, because there is no glass.

Texts are written in English in the code and go through `tr`, or `trf!` when something is put into them. A test looks for texts of the two apps
that are missing in `pl.txt`.

## Limits and faces

Plan limits are read, never asked for. `core/usage.rs` turns each source into the same accounts: the files T3 Code refreshes in
`~/.t3/caches` (only the limits; the rest of those files is left alone), the sessions Codex writes down, what Claude Code hands to its status
line, and files or addresses in a format of our own. The same account from two sources is one account, with the newer numbers. An
account T3 Code has not refreshed for a day longer than the others is a leftover and is not shown. Numbers, bars and rings say what is left, unless the settings ask for what is used.

The agents of T3 Code come from its database, `userdata/statev2.sqlite`. It is opened read-only and only for the length of one query (3 ms on a
database of 1.2 GB), because T3 Code replaces the file when it tidies up, and only after its write-ahead log has changed. The query asks for
titles and states, never for messages. `core/agents.rs` decides what they mean, by the rules T3 Code applies itself. A database this does not
understand is the same as none.

Windows gives other programs the words of a notification but not its picture. That is in the original text, which Windows keeps in
`wpndatabase.db`. Sheen reads the first bytes of the index of its write-ahead log every 1.5 seconds. Watching the folder instead does not work:
Windows says that a file changed when the writes reach the disk, which for this one can take dozens of notifications. After a write the
database is opened read-only, with the SQLite that comes with Windows, and only when the notifications themselves changed are their words read.

Windows itself is asked for the list only when the database cannot be read. It would name the same ones, but the question costs several calls
into another process for every notification, and Windows 11 26H2 answers it by writing down the settings of every app that ever sent one: 121 MB
for 16 notifications, measured by Refedev in #17. That write looks like news again, so without the comparison Sheen would never stop asking. Where it does
have to ask, looks that find nothing new get rarer, up to 6 seconds apart (`platform/notify.rs`). If reading ever stops working, the icon of the app
is shown instead.

The same text can say where a click leads. An address that anybody can open is opened; what only the sender understands is not guessed at, and the app
comes forward instead. A message never puts a window away, as a click on the icon does.

During a game the hook stays, but only for the keys with the Windows key. A program that runs as administrator keeps its keys to itself, so
there Windows opens its own Start menu. Sheen sees that menu come to the front, closes it and opens its own (`App::instead_of_start`).

## Files for other programs

When a program asks for a file, Windows opens a dialog inside that program. Rule 5 forbids changing it there, so it stays, and a hand types
into it (`platform/asking.rs`):

1. The dialog is made invisible as soon as it is shown, and `sheen --files --ask <window>` opens over the program.
2. What is chosen is written into the line for the name, and the dialog is told that *Open* was pressed. So the program gets its files from
   Windows as always, and Windows checks them. It has to be written the way typing does it (`EM_REPLACESEL`): the Save dialog of Windows 11
   shows what `WM_SETTEXT` puts there, but saves under the name and in the folder it had. A suggested name that was kept is not written at
   all, because the dialog may show it without its ending; then only the folder is.
3. If our window ends in any other way, the bar makes the dialog visible again. If the bar has ended too, its next start does it.

A dialog with switches or lists of the program's own is left alone, because those would be lost.

## Uninstalling

Windows has a list of apps and a list of uninstallers, and nothing that ties one to the other. `core/removal.rs` does, by the name without its
version, the program the entry shows as its icon, and the folder. A folder that holds several entries proves nothing, and two entries that fit equally
well are none. Then, and for everything without an entry, the menu leads to *Installed apps* in the settings of Windows.

Packages are removed by Windows directly, games by Steam, and the rest by their own uninstaller. Quite a few of those ask nothing, so Sheen does, and
names what the entry says: “Git”, not the “Git Bash” that was clicked. As uninstallers copy themselves elsewhere and end at once, the end of the
process means nothing. An app counts as gone when its entry is, and only then do its pins go.

## Updating

`shell/update.rs` does it, `core/release.rs` reads what GitHub says. Sheen looks 40 seconds after it starts and every two hours, and tells about each
version once.

With "Install updates by itself" on, as it is unless somebody turned it off, the new version goes in at a quiet moment: nobody has touched the PC
for a minute, no panel is open, no game or full screen app runs and no timer counts. Until then it tries again every 20 seconds.
Opening a panel while it downloads or checks calls it off, up to the moment the files change names. A version that did not
start is remembered as `skip` in `update.json` and is not tried again; the next number is.

A release counts if it is neither a draft nor a preview, its number is higher, and it has a file `sheen.exe` in this repository with a
SHA-256 sum. The sum is the one GitHub works out for every uploaded file, and nothing is run before it matches. It guards against a broken download, not
against somebody who can publish releases here; that would take a signature.

A running program cannot be overwritten, but it can be renamed. So:

1. The download goes next to the program as `sheen.new.exe`, and has to answer `--version` with `Sheen x.y.z`, the version it was announced as.
   A file for another processor, or one that a virus scanner took away, fails here, while nothing has changed yet.
2. The program is renamed to `sheen.old.exe`, the new one to `sheen.exe`.
3. `sheen.old.exe --handover` waits for the running copy to end, starts the new one and watches it for 20 seconds. If it ends badly or has no
   windows by then, the names are changed back, the old version starts, and says what happened.
4. `sheen.old.exe` stays until the next update. Should a virus scanner take `sheen.exe` away later, the guard process brings the
   taskbar back and asks whether the old one should return. It never does that by itself: the scanner may be right.

So two things have to stay as they are, because older versions rely on them: the name of the file in a release, and the answer to `--version`.

GitHub answers “not found” for a repository that is not public. In that case Sheen asks `gh`, GitHub's own command line tool, if it is installed;
it signs in by itself, and Sheen never sees a token.

## Files

In `%LOCALAPPDATA%\Sheen` (or the folder in `SHEEN_HOME`):

| | |
|---|---|
| `config.toml` | settings; a wrong value falls back alone, an unreadable file is kept as `config.broken.toml` |
| `todos.json`, `events.json`, `stash.json`, `screen.json` | your data |
| `habits.json` | what you open from Start, and the letters you type for it |
| `slow.json` | only if you switched it on: when something was full in the last three days, and by which programs |
| `files.json`, `tabs.json` | how Files looks, and the tabs it was closed with |
| `stash` | the pictures that were copied |
| `taskbar.txt` | there only while the taskbar is hidden |
| `timer.json` | there only during an update: the timer that was running |
| `update.json` | which version ran last, and which one you have been told about |
| `claude.json` | the last plan limits Claude Code reported |
| `crash.txt` | the last panic, if there was one; it is not sent anywhere |

Every file is written next to the old one and then swapped in, so a power cut leaves either the old or the new version.

## Trying things

- `sheen --try` starts beside the taskbar and takes no keys.
- `sheen --render <view> out.png [light] [pl] [scale=1.5] [wall=picture.jpg]` paints one view with made-up data and no window: `bar`, `home`,
  `month`, `notes`, `start`, `search`, `clips`, `clips-pictures`, `shot`, `quick`, `wifi`, `sound`, `weather`, `switcher`, `settings-look`, `widget-ai`, `pill-timer`, `update`, `updating`, `files`, `tasks`…
- `sheen --render every <folder>` paints them all, dark, light and in Polish. That is what the picture check on GitHub compares.
- `sheen --render layers <folder> <view>…` takes views apart: the content without the glass, icons on their own, and `layers.json` with where it all goes.
  Views can have a value there, such as `pill-volume:0.4` or `search:timer 10`.
- `SHEEN_HOME` is the data folder. Two copies with different folders can run at once.
- `SHEEN_SCREEN=1` uses that monitor only, counted from 0; `1,2` uses both. `SHEEN_TEST=1` is for automatic checks: the program takes neither the focus nor the clipboard.
- `cargo run -p sheen-platform --example probe -- <part>` prints what the platform layer sees.

## Left out on purpose

- An assistant to chat with: it needs keys, a renderer for answers, and a good reason to be in a shell.
- Updates that restart mid-work: automatic updates wait until the PC has been idle for a minute with no open panel, timer, or full-screen app.
- Replacing Win+Tab and virtual desktops: Windows has no public interface for them.
