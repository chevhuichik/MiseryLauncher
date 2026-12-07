<div align="center">

<img src="docs/icon.png" alt="MISERY Launcher" width="128">

# MISERY Launcher

### A mod manager and launcher for MISERY

Manage UE4SS Lua mods and pak mods, tune their settings, switch between mod sets and track down crashes, all from one window.

[![Download](https://img.shields.io/badge/DOWNLOAD-MiseryLauncher.exe-8B0000?style=for-the-badge&logo=github&logoColor=white)](../../releases/latest/download/MiseryLauncher.exe)

[![Latest release](https://img.shields.io/github/v/release/chevhuichik/MiseryLauncher?style=for-the-badge&label=release&color=555)](../../releases/latest)
[![Downloads](https://img.shields.io/github/downloads/chevhuichik/MiseryLauncher/total?style=for-the-badge&color=555)](../../releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-2ea44f?style=for-the-badge)](LICENSE)
[![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?style=for-the-badge&logo=windows&logoColor=white)](#installation)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-B7410E?style=for-the-badge&logo=rust&logoColor=white)](#building-from-source)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.gg/XB27nrbFeJ)

[Features](#features) &nbsp;•&nbsp; [Screenshots](#screenshots) &nbsp;•&nbsp; [Installation](#installation) &nbsp;•&nbsp; [Changelog](../../releases) &nbsp;•&nbsp; [Building](#building-from-source) &nbsp;•&nbsp; [Community](#community)

[Русская версия](README.ru.md)

</div>

---

## Screenshots

<p align="center">
  <img src="docs/screenshots/mods-en.png" alt="Mod list" width="49%">
  <img src="docs/screenshots/mod-settings.png" alt="Mod settings" width="49%">
</p>
<p align="center">
  <img src="docs/screenshots/mods-ru.png" alt="Mod list, Russian UI" width="49%">
  <img src="docs/screenshots/launcher-settings.png" alt="Launcher settings" width="49%">
</p>


## Features

<table>
<tr>
<td width="50%" valign="top">
<h3>Mods</h3>
<ul><li>Steam Workshop mods reach the game on their own: when the launcher starts and before the game starts, it copies your subscriptions into the game folder, enables new mods and removes the ones you unsubscribed from. Your <code>config.ini</code> files are never overwritten.</li><li>UE4SS Lua mods (<code>mods.txt</code>, <code>enabled.txt</code>) and pak mods (<code>Paks</code>, <code>~mods</code>, <code>LogicMods</code>) sit in one list, with switches and load order.</li><li>After each run the launcher reads <code>UE4SS.log</code> and marks every mod as working, failing or not loaded.</li><li>New mods are listed with their source, and you get a notice when a Workshop mod you use is updated.</li><li>Delete a mod and it goes to a trash folder, so you can bring it back.</li><li>Drop a <code>.zip</code>, <code>.7z</code> or <code>.pak</code> on the window to install it. Replaced files are kept, so you can undo any install.</li><li>The settings editor opens any mod config (ini, Lua <code>Key = value</code>, flat json) and selected keys of <code>GameUserSettings.ini</code>, <code>Engine.ini</code> and <code>UE4SS-settings.ini</code>.</li></ul>
</td>
<td width="50%" valign="top">
<h3>Builds and sharing</h3>
<ul><li>Keep several mod sets and switch between them. The launcher backs up your saves first and rolls back a switch that fails.</li><li>Copy a mod from a stored build into the current one in one click.</li><li>Profiles save which mods are on and their settings, and load them back later.</li><li>Share codes pack your enabled mods and their settings into one line of text for another PC.</li><li>Clean game turns every mod off by renaming files and deletes nothing.</li></ul>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<h3>Diagnostics</h3>
<ul><li>Crash reports are grouped by call stack, with the likely cause.</li><li>The run history lists every game start and how it ended.</li><li>To find a broken mod, the launcher halves the mod list, by hand or automatically, until one mod is left. A banner on every tab shows the search is running.</li></ul>
</td>
<td width="50%" valign="top">
<h3>Setup</h3>
<ul><li>The launcher finds MISERY through Steam (registry and <code>libraryfolders.vdf</code>). You can also set the folder yourself.</li><li>If UE4SS is missing, the launcher installs it and leaves existing files alone.</li><li>The interface is in English and Russian. It follows the Windows language; change it in Settings → Launcher.</li><li>The launcher checks GitHub Releases for a newer version on start and offers to update. You can switch this off or check by hand in Settings → Launcher.</li><li>Choose the key that opens the in-game mod menu.</li></ul>
</td>
</tr>
</table>

## Installation

<table><tr><td width="33%" valign="top" align="center"><h1>1</h1>Download <code>MiseryLauncher.exe</code> from <a href="../../releases">Releases</a>.</td><td width="33%" valign="top" align="center"><h1>2</h1>Run it. It is a single portable file, no installer.</td><td width="33%" valign="top" align="center"><h1>3</h1>The launcher finds MISERY on its own. If it does not, set the game folder in <b>Settings → Launcher</b>.</td></tr></table>

> [!TIP]
> The launcher needs the WebView2 runtime, which Windows 10 and 11 already include. Without it the launcher opens in an Edge or Chrome app window.

Settings, profiles and builds are stored in `%APPDATA%\MiseryLauncher\settings.json`.

## Building from source

Requires Rust (stable, MSVC toolchain) on Windows.

```powershell
cargo build --release
cargo test
```

The binary is `target\release\MiseryLauncher.exe`. The `web/` and `ue4ss_base/` folders are embedded at build time.

<details>
<summary><b>UI art</b></summary>

<a id="ui-art"></a>

The interface uses textures from MISERY (`web/img/`) and two fonts, Capture it and Oldtimer (`web/fonts/`). They belong to their authors and are included only so the launcher matches the game. If you hold rights to any of them and want them removed, open an issue or write in Discord.

</details>

<details>
<summary><b>Third-party files</b></summary>

- `ue4ss_base/` contains [UE4SS](https://github.com/UE4SS-RE/RE-UE4SS) (MIT, licence in `ue4ss_base/ue4ss/LICENSE`) with its stock `BPModLoaderMod` and `UEHelpers`.
- `ue4ss_base/ue4ss/Mods/shared/framework.lua` and `ModKit/ModKit.lua` are small loader stubs for the community Modding Framework mod, which is not included.
- `MiseryKit.lua` and `MiseryCfg.lua` in the same folder are helper libraries for Lua mods, under this project's licence.

</details>

---

<div align="center">

## Community

Questions, bug reports and mod talk on our [Discord server](https://discord.gg/XB27nrbFeJ).

[![Join the Discord](https://img.shields.io/badge/Join%20the%20Discord-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.gg/XB27nrbFeJ)

## Authors

**dramaforever** · **loisov** · **agonia** · **chevhuichik**

## License

Released under the [MIT License](LICENSE).

<sub>MISERY belongs to its developers. This project is not affiliated with or endorsed by them.</sub>

</div>
