<div align="center">

<img src="docs/icon.png" alt="MISERY Launcher" width="128">

# MISERY Launcher

### Менеджер модов и лаунчер для MISERY

Lua-моды UE4SS и пак-моды, их настройки, сборки модов и поиск причин вылетов в одном окне.

[![Скачать](https://img.shields.io/badge/СКАЧАТЬ-MiseryLauncher.exe-8B0000?style=for-the-badge&logo=github&logoColor=white)](../../releases/latest/download/MiseryLauncher.exe)

[![Последняя версия](https://img.shields.io/github/v/release/chevhuichik/MiseryLauncher?style=for-the-badge&label=версия&color=555)](../../releases/latest)
[![Загрузки](https://img.shields.io/github/downloads/chevhuichik/MiseryLauncher/total?style=for-the-badge&label=загрузки&color=555)](../../releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-2ea44f?style=for-the-badge)](LICENSE)
[![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?style=for-the-badge&logo=windows&logoColor=white)](#установка)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-B7410E?style=for-the-badge&logo=rust&logoColor=white)](#сборка-из-исходников)
[![Discord](https://img.shields.io/badge/Discord-вступить-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.gg/XB27nrbFeJ)

[Возможности](#возможности) &nbsp;•&nbsp; [Скриншоты](#скриншоты) &nbsp;•&nbsp; [Установка](#установка) &nbsp;•&nbsp; [Изменения](../../releases) &nbsp;•&nbsp; [Сборка](#сборка-из-исходников) &nbsp;•&nbsp; [Сообщество](#сообщество)

[English version](README.md)

</div>

---

## Скриншоты

<p align="center">
  <img src="docs/screenshots/mods-ru.png" alt="Список модов" width="49%">
  <img src="docs/screenshots/mod-settings.png" alt="Настройки мода" width="49%">
</p>
<p align="center">
  <img src="docs/screenshots/mods-en.png" alt="Список модов, английский интерфейс" width="49%">
  <img src="docs/screenshots/launcher-settings.png" alt="Настройки лаунчера" width="49%">
</p>


## Возможности

<table>
<tr>
<td width="50%" valign="top">
<h3>Моды</h3>
<ul><li>Моды из Мастерской Steam попадают в игру сами: при старте лаунчера и перед запуском игры он копирует подписки в папку игры, включает новые моды и убирает те, от которых вы отписались. Ваши <code>config.ini</code> не перезаписываются.</li><li>Lua-моды UE4SS (<code>mods.txt</code>, <code>enabled.txt</code>) и пак-моды (<code>Paks</code>, <code>~mods</code>, <code>LogicMods</code>) в одном списке, с переключателями и порядком загрузки.</li><li>После каждого запуска лаунчер читает <code>UE4SS.log</code> и отмечает каждый мод: работает, с ошибками или не загрузился.</li><li>Новые моды показываются вместе с источником, а когда мод из Мастерской обновился, приходит уведомление.</li><li>Удалённый мод попадает в корзину, и его можно вернуть.</li><li>Чтобы поставить мод, перетащите <code>.zip</code>, <code>.7z</code> или <code>.pak</code> в окно. Заменённые файлы сохраняются, установку можно откатить.</li><li>Редактор открывает конфиг любого мода (ini, Lua <code>Key = value</code>, плоский json) и нужные ключи <code>GameUserSettings.ini</code>, <code>Engine.ini</code> и <code>UE4SS-settings.ini</code>.</li></ul>
</td>
<td width="50%" valign="top">
<h3>Сборки и обмен</h3>
<ul><li>Можно держать несколько наборов модов и переключаться между ними. Перед переключением лаунчер копирует сохранения, а неудачное переключение откатывает.</li><li>Мод из отложенной сборки можно одним нажатием перенести в текущую.</li><li>Профили запоминают, какие моды включены и их настройки, и возвращают это обратно.</li><li>Код обмена укладывает включённые моды и их настройки в одну строку текста для другого компьютера.</li><li>«Чистая игра» выключает все моды переименованием и ничего не удаляет.</li></ul>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<h3>Диагностика</h3>
<ul><li>Отчёты о вылетах сгруппированы по стеку вызовов, с вероятной причиной.</li><li>В истории запусков видно каждый запуск игры и чем он закончился.</li><li>Чтобы найти сломанный мод, лаунчер делит список пополам, вручную или сам, пока не останется один мод. Плашка на всех вкладках показывает, что поиск идёт.</li></ul>
</td>
<td width="50%" valign="top">
<h3>Настройка</h3>
<ul><li>Лаунчер находит MISERY через Steam (реестр и <code>libraryfolders.vdf</code>). Папку можно указать и вручную.</li><li>Если UE4SS нет, лаунчер ставит его и не трогает существующие файлы.</li><li>Интерфейс на русском и английском. Язык берётся из Windows, сменить его можно в «Настройки → Лаунчер».</li><li>При запуске лаунчер проверяет на GitHub Releases, нет ли новой версии, и предлагает обновиться. Проверку можно выключить или запустить вручную в «Настройки → Лаунчер».</li><li>Клавишу, которая открывает мод-меню в игре, можно выбрать.</li></ul>
</td>
</tr>
</table>

## Установка

<table><tr><td width="33%" valign="top" align="center"><h1>1</h1>Скачайте <code>MiseryLauncher.exe</code> со страницы <a href="../../releases">Releases</a>.</td><td width="33%" valign="top" align="center"><h1>2</h1>Запустите. Это один переносимый файл, установщик не нужен.</td><td width="33%" valign="top" align="center"><h1>3</h1>Лаунчер сам найдёт MISERY. Если не нашёл, укажите папку игры в <b>Настройки → Лаунчер</b>.</td></tr></table>

> [!TIP]
> Нужен WebView2, в Windows 10 и 11 он уже есть. Без него лаунчер откроется в окне Edge или Chrome.

Настройки, профили и сборки хранятся в `%APPDATA%\MiseryLauncher\settings.json`.

## Сборка из исходников

Нужен Rust (stable, тулчейн MSVC) под Windows.

```powershell
cargo build --release
cargo test
```

Готовый файл: `target\release\MiseryLauncher.exe`. Папки `web/` и `ue4ss_base/` встраиваются в exe при сборке.

<details>
<summary><b>Оформление</b></summary>

<a id="оформление"></a>

Интерфейс использует текстуры из MISERY (`web/img/`) и два шрифта, Capture it и Oldtimer (`web/fonts/`). Права на них принадлежат авторам, в репозитории они лежат только для того, чтобы лаунчер выглядел как игра. Если права на что-то из этого ваши и вы хотите, чтобы файлы убрали, напишите в issues или в Discord.

</details>

<details>
<summary><b>Сторонние файлы</b></summary>

- В `ue4ss_base/` лежит [UE4SS](https://github.com/UE4SS-RE/RE-UE4SS) (MIT, лицензия в `ue4ss_base/ue4ss/LICENSE`) со штатными `BPModLoaderMod` и `UEHelpers`.
- `ue4ss_base/ue4ss/Mods/shared/framework.lua` и `ModKit/ModKit.lua`: небольшие заглушки-загрузчики для мода Modding Framework, самого фреймворка здесь нет.
- `MiseryKit.lua` и `MiseryCfg.lua` в той же папке: вспомогательные библиотеки для Lua-модов, под лицензией этого проекта.

</details>

---

<div align="center">

## Сообщество

Вопросы, баги и разговоры про моды на нашем [сервере Discord](https://discord.gg/XB27nrbFeJ).

[![Discord сервер](https://img.shields.io/badge/Discord%20сервер-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.gg/XB27nrbFeJ)

## Авторы

**dramaforever** · **loisov** · **agonia** · **chevhuichik**

## Лицензия

Распространяется по [лицензии MIT](LICENSE).

<sub>MISERY принадлежит её разработчикам. Проект с ними не связан и ими не одобрен.</sub>

</div>
