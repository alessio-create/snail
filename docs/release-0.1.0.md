# Snail 0.1.0

The first public version: dictation for Windows that runs on your own computer.

- Press Ctrl+Win (or your own shortcut), speak, press again: the words are pasted where you are typing and stay on the clipboard.
- A floating bar shows what is happening: listening, writing, pasted (and how long it took), or the problem.
- One window with every dictation by day: search, copy, delete. Settings for the microphone, the language, the shortcut and start at login.
- The speech model runs locally through whisper.cpp. `get-engine.ps1` downloads the engine and the models and checks them.
- A command line program, `snail.exe`, for dictating without the window, transcribing a WAV file, checking the microphone and importing another history.

Known limits

- Tested on one PC: Windows 11 with an NVIDIA card, with the graphics card engine and with the processor engine. Windows 10 is untested.
- Windows only. English and Italian clean-up.
- The speech engine needs the Microsoft Visual C++ Redistributable 2015-2022 (x64).
- No text while you speak: the words arrive after you stop.
- The program is not signed, so Windows SmartScreen asks before the first start.
- No installer yet: unzip, run `get-engine.ps1`, start `snail-app.exe`.
