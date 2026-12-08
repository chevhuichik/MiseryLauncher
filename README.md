<div align="center">

<h1><img src="docs/art/header-en.png" alt="MISERY Launcher" width="100%"></h1>

[![Release](https://img.shields.io/github/v/release/chevhuichik/MiseryLauncher?style=flat-square&color=3a3a3a&label=release)](../../releases/latest)
[![Downloads](https://img.shields.io/github/downloads/chevhuichik/MiseryLauncher/total?style=flat-square&color=3a3a3a)](../../releases)
[![License](https://img.shields.io/github/license/chevhuichik/MiseryLauncher?style=flat-square&color=3a3a3a)](LICENSE)

**[Download MiseryLauncher.exe](../../releases/latest/download/MiseryLauncher.exe)** · [Changelog](../../releases) · [Discord](https://discord.gg/XB27nrbFeJ) · [Русский](README.ru.md)

<br>

<img src="docs/screenshots/mods-en.png" alt="The mod list" width="88%">

</div>

<br>

MISERY Launcher keeps UE4SS Lua mods and pak mods in one place. It installs them, switches them on and off, edits their settings, keeps whole mod sets apart, and tells you which mod broke the game when something goes wrong. It is a single portable `.exe` for Windows 10 and 11.

<h2><img src="docs/art/sec-mods.png" alt="Mods" width="100%"></h2>


- **Steam Workshop sync.** Subscriptions are copied into the game when the launcher starts and before the game starts. New mods are switched on, unsubscribed ones removed, and your `config.ini` files are never overwritten. You get a notice when a mod you use is updated.
- **One list for everything.** Lua mods (`mods.txt`, `enabled.txt`) and paks (`Paks`, `~mods`, `LogicMods`) sit side by side with switches and load order. Each mod shows where it came from.
- **Status after every run.** The launcher reads `UE4SS.log` and marks each mod as working, failing or not loaded.
- **Install and undo.** Drop a `.zip`, `.7z` or `.pak` on the window. Replaced files are kept, and deleted mods go to a trash folder.
- **Settings editor.** Any mod config (ini, Lua `Key = value`, flat json), plus selected keys of `GameUserSettings.ini`, `Engine.ini` and `UE4SS-settings.ini`. Hover a setting to see what it does.

<h2><img src="docs/art/sec-builds-and-sharing.png" alt="Builds and sharing" width="100%"></h2>


- **Builds** are separate mod sets. Saves are backed up before a switch, and a failed switch is rolled back. A mod from a stored build can be copied into the current one.
- **Profiles** remember which mods are on and their settings.
- **Share codes** pack your mods and settings into one line of text for a friend's PC. They never switch off the libraries other mods need.
- **Clean game** turns every mod off by renaming files and deletes nothing.

<h2><img src="docs/art/sec-diagnostics.png" alt="Diagnostics" width="100%"></h2>


- Crash reports are grouped by call stack, with the likely cause.
- The run history lists every game start and how it ended.
- **Culprit search** halves the mod list, by hand or automatically, until one mod is left. A banner on every tab shows while it runs.

<p align="center">
  <img src="docs/screenshots/mod-settings.png" alt="Mod settings" width="49%">
  <img src="docs/screenshots/launcher-settings.png" alt="Launcher settings" width="49%">
</p>

<h2><img src="docs/art/sec-installation.png" alt="Installation" width="100%"></h2>


1. Download `MiseryLauncher.exe` from [Releases](../../releases/latest).
2. Run it. There is no installer.
3. The launcher finds MISERY through Steam. If it does not, set the game folder in **Settings → Launcher**.

If UE4SS is missing, the launcher installs it and leaves existing files alone. It checks GitHub for a newer version on start; you can turn that off in **Settings → Launcher**, where you also pick the language (English or Russian) and the key for the in-game mod menu.

> [!NOTE]
> The launcher uses WebView2, which Windows 10 and 11 already include. Without it the launcher opens in an Edge or Chrome app window.

Settings, profiles and builds are stored in `%APPDATA%\MiseryLauncher\settings.json`.

<h2><img src="docs/art/sec-building-from-source.png" alt="Building from source" width="100%"></h2>


Requires Rust (stable, MSVC toolchain) on Windows.

```powershell
cargo build --release
cargo test --release
```

The binary is `target\release\MiseryLauncher.exe`. The `web/` and `ue4ss_base/` folders are embedded at build time.

<details>
<summary>UI art and third-party files</summary>

<br>

The interface uses textures from MISERY (`web/img/`) and two fonts, Capture it and Oldtimer (`web/fonts/`). They belong to their authors and are included only so the launcher matches the game. If you hold rights to any of them and want them removed, open an issue or write in Discord.

- `ue4ss_base/` contains [UE4SS](https://github.com/UE4SS-RE/RE-UE4SS) (MIT, licence in `ue4ss_base/ue4ss/LICENSE`) with its stock `BPModLoaderMod` and `UEHelpers`.
- `ue4ss_base/ue4ss/Mods/shared/framework.lua` and `ModKit/ModKit.lua` are small loader stubs for the community Modding Framework mod, which is not included.
- `MiseryKit.lua` and `MiseryCfg.lua` in the same folder are helper libraries for Lua mods, under this project's licence.

</details>

<h2><img src="docs/art/sec-community.png" alt="Community" width="100%"></h2>


Questions, bug reports and mod talk are on [Discord](https://discord.gg/XB27nrbFeJ).

Made by **dramaforever**, **loisov**, **agonia** and **chevhuichik**. Released under the [MIT License](LICENSE).

<sub>MISERY belongs to its developers. This project is not affiliated with or endorsed by them.</sub>
