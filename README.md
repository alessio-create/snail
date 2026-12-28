# Snail

Dictation for Windows that runs on your own computer. Press a shortcut, speak, press it again: the words land where you are typing.

![Snail's window: every dictation, by day](docs/window.png)

Snail is free and open source. The speech model runs on your machine through [whisper.cpp](https://github.com/ggml-org/whisper.cpp), so nothing you say leaves it. It is small on purpose: one shortcut, one window, one bar.

![The bar while you speak](docs/bar.png)

## What it does

- **Dictates in any program.** Ctrl+Win, or the shortcut you choose, starts and stops a dictation wherever the cursor is. Press twice, or hold to talk.
- **Pastes, and keeps the words.** The text is pasted where you were typing and stays on the clipboard: if a paste misses, Ctrl+V still has it. Every dictation is saved before it is pasted, so a crash or a busy program does not lose it.
- **A bar that says what is happening.** While you speak (with your voice level and a timer), while Snail writes, when it has pasted and how long that took, and what went wrong when something did. It never takes the keyboard from the program you are in.
- **Every dictation, searchable.** One window with all of them by day: search by words in any order, copy, delete.
- **Spoken line breaks.** Say "new line" (or "a capo", "nuova riga") and you get one.
- **Clean-up.** Filler sounds and stray punctuation are removed. English and Italian today, or automatic between the two.
- **Your own words.** A list of names and terms the model should know, with corrections (`heard = meant`), in the settings file.
- **Out of the way.** It lives in the tray and can start with Windows.

## Requirements

- Windows 10 or 11, 64-bit. The window uses WebView2, which Windows 11 includes and Windows 10 gets with Microsoft Edge.
- The [Microsoft Visual C++ Redistributable 2015-2022 (x64)](https://aka.ms/vs/17/release/vc_redist.x64.exe). Many PCs already have it; the speech engine does not start without it.
- An NVIDIA graphics card for fast dictation. Without one Snail runs on the processor and takes longer.

How fast: on the author's laptop (NVIDIA RTX 4060) a 20-second dictation takes one to two seconds to write down. On that laptop's processor alone, a 19-second recording took 27 seconds. Other heavy work on the graphics card at the same time slows it.

## Install

1. Download `Snail_0.2.0_x64-setup.exe` from the [Releases page](https://github.com/alessio-create/snail/releases) and run it. It installs for your user only, with no administrator rights.
2. Start Snail. The first time it says the speech engine is not found: press **Get the speech engine**. A window opens and downloads whisper.cpp and two models into `%USERPROFILE%\.snail` (about 1.3 GB to download and 1.8 GB on disk with an NVIDIA card, 0.6 GB without), checks each file against its publisher's checksum, and Snail starts again by itself.
3. Press Ctrl+Win, speak, press Ctrl+Win again.

If the engine does not start on your graphics card, delete `%USERPROFILE%\.snail\engine` and run `get-engine.ps1 -Cpu` from Snail's folder for the processor build.

Without the installer: download `Snail-0.2.0-windows-x64.zip`, unzip it where you want Snail to live, and start `snail-app.exe`. The zip also holds `snail.exe`, the command line program.

The program is not signed, so Windows SmartScreen asks before the first start: choose "More info", then "Run anyway".

Only one dictation app should hold a shortcut at a time. Two of them on the same keys can leave a key stuck down.

## The keyboard hook

To see the shortcut in every program, Snail installs a low-level keyboard hook. It compares each key with one shortcut and nothing else: it never keeps, logs or sends what you type. The code is in [src/hotkey.rs](src/hotkey.rs), about 260 lines.

## Where things are

Everything Snail keeps is in `%USERPROFILE%\.snail` (or the folder in `SNAIL_HOME`):

| File | What it is |
|---|---|
| `settings.json` | Shortcut, mode, microphone, language, clean-up, your own words, engine paths |
| `history.ndjson` | Every dictation, one line each: time, text, what the model heard, seconds spoken, seconds waited |
| `engine/`, `models/` | whisper.cpp and the models, from `get-engine.ps1` |
| `engine.log` | What the speech engine said when it started |

## Command line

`snail.exe` does the same dictation without the window, plus a few tools:

```text
snail                     dictate: press the shortcut, speak, press it again
snail transcribe <wav>    write down a 16 kHz WAV file
snail microphones         list the microphones
snail check               open the microphone for a second and say how it sounds (nothing is kept)
snail import <file>       add the dictations of another history file that are not here yet
```

## Build it

Rust (stable, 1.89 or newer). No Node, no bundler: the window is plain HTML, CSS and JavaScript in `ui/`, inside a [Tauri 2](https://tauri.app) shell.

```bash
cargo test                       # the library's tests
cargo build --release            # target/release/snail-app.exe and snail.exe
```

The library (`src/`) is the dictation itself: shortcut, microphone, engine, clean-up, paste, history. The app (`src-tauri/`, `ui/`) is the window, the tray and the bar on top of it.

## Uninstall

Open Windows Settings, Apps, Installed apps, find Snail and choose Uninstall. That removes the program, its shortcuts and its start at login. With the zip version, quit Snail from the tray and delete its folder.

Your dictations, your settings and the speech engine stay in `%USERPROFILE%\.snail`. Delete that folder too if you want them gone.

## Code signing policy

Signed releases, once available: Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Committers and reviewers: [alessio-create](https://github.com/alessio-create)
- Approvers: [alessio-create](https://github.com/alessio-create)

From the release after 0.2.0 on, the release files are built by GitHub Actions from this repository, with [this workflow](.github/workflows/build.yml). Releases 0.1.0 and 0.2.0 were built on the author's computer and are not signed.

### Privacy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

On request it downloads the speech engine from GitHub and the models from Hugging Face: that is the "Get the speech engine" button, or `get-engine.ps1`. The installer downloads Microsoft's WebView2 runtime when the computer does not have it.

## Thanks

- [whisper.cpp](https://github.com/ggml-org/whisper.cpp) (MIT) writes down the speech.
- [Tauri](https://tauri.app) (MIT or Apache 2.0) is the window.
- [Handy](https://github.com/cjpais/Handy) (MIT): the floating bar takes its shape from Handy's.
- [Inter](https://rsms.me/inter/) and [JetBrains Mono](https://www.jetbrains.com/lp/mono/) (SIL Open Font License), in `ui/fonts/` with their licences.

## Licence

[AGPL-3.0](LICENSE).
