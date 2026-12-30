# Changing Sheen

Start with [docs/DESIGN.md](docs/DESIGN.md). It says how the parts fit together and which rules must hold.

## Building

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```
cargo build -p sheen-shell --profile fast     builds in seconds, runs like the release
target\fast\sheen.exe --try                   beside your taskbar, no keys taken
```

Please use `--try` while working. If you do hide the taskbar and something goes wrong, `sheen --restore` brings it back.

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- Logic belongs in `core` or `apps`, with a test. A bug that can be tested gets a test that failed before the fix.
- [The picture check](.github/workflows/pictures.yml) draws every panel and window before and after your change. Look at each one it lists: all of them
  should be meant.
- A change to a view comes with a picture: `sheen --render home out.png`, dark and light, and once with `pl`, since Polish texts are longer.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("...")` (or `tr_ctx("key|ctx", "...")` in `crates/core/src/i18n.rs` when the same English text needs distinct translations). English is the key. Polish is in `crates/core/src/pl.txt`, one line each, with unique keys, and another language is
  one more such file.
- New dependencies need a reason. There are few on purpose.

## Making a release

1. Write a section `## x.y.z` at the top of [CHANGELOG.md](CHANGELOG.md). It is the text of the release and what people read before they update.
   Use headings, lists and plain sentences, since the program shows nothing else.
2. Set the same version in `Cargo.toml` and run `cargo check` so that `Cargo.lock` follows.
3. Push to `main`.

[The workflow](.github/workflows/release.yml) sees that this version has no release yet, compares the numbers, tests, builds and publishes. A push that
doesn't change the version publishes nothing. Every copy of Sheen finds the new version within two hours and says so. Copies with *Install updates by itself*
on put it in place once their PC is idle, so try the build before you push.

Gather changes and publish about once a week, sooner only for something that is broken. Windows knows an unsigned file by its sum alone, so every release
starts as a file nobody has seen, and several in one day look odd to a virus scanner. Builds to try are under *Actions*, in each run of `ci`.

To take a release back, delete it on GitHub and publish a higher number: nobody goes back to a lower one.

## Reporting a problem

Say which build of Windows you have (`winver`), how many screens and at what scaling, and whether it also happens with `--try`. If Sheen ended by itself,
add `crash.txt` from its data folder (`%LOCALAPPDATA%\Sheen`, or `data` beside the program).

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them. Everything else is under GPL-3.0.
