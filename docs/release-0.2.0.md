# Snail 0.2.0

An installer, and the speech engine one click away.

- **Installer.** `Snail_0.2.0_x64-setup.exe` installs Snail for your user, with a Start menu entry and an uninstaller. No administrator rights.
- **Get the speech engine from the window.** A fresh install says the engine is not found and offers a button: it downloads whisper.cpp and the models, checks them, and Snail starts again by itself.
- Uninstalling leaves your dictations and settings in `%USERPROFILE%\.snail`.
- Snail no longer looks at the running programs when it starts.

Known limits

- Tested on one PC: Windows 11 with an NVIDIA card. Windows 10 is untested.
- Windows only. English and Italian clean-up.
- The speech engine needs the Microsoft Visual C++ Redistributable 2015-2022 (x64).
- No text while you speak: the words arrive after you stop.
- Neither the installer nor the program is signed, so Windows SmartScreen asks before the first start.
