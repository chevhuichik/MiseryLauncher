<div align="center">

<h1><img src="docs/art/header-ru.png" alt="MISERY Launcher" width="100%"></h1>

[![Release](https://img.shields.io/github/v/release/chevhuichik/MiseryLauncher?style=flat-square&color=3a3a3a&label=версия)](../../releases/latest)
[![Downloads](https://img.shields.io/github/downloads/chevhuichik/MiseryLauncher/total?style=flat-square&color=3a3a3a&label=загрузки)](../../releases)
[![License](https://img.shields.io/github/license/chevhuichik/MiseryLauncher?style=flat-square&color=3a3a3a&label=лицензия)](LICENSE)

**[Скачать MiseryLauncher.exe](../../releases/latest/download/MiseryLauncher.exe)** · [Изменения](../../releases) · [Discord](https://discord.gg/XB27nrbFeJ) · [English](README.md)

<br>

<img src="docs/screenshots/mods-ru.png" alt="Список модов" width="88%">

</div>

<br>

MISERY Launcher держит Lua-моды UE4SS и пак-моды в одном месте: ставит их, включает и выключает, правит их настройки, хранит отдельные наборы модов и подсказывает, какой мод сломал игру. Это один переносимый `.exe` для Windows 10 и 11.

<h2><img src="docs/art/sec-mody.png" alt="Моды" width="100%"></h2>


- **Синхронизация с Мастерской Steam.** Подписки копируются в игру при запуске лаунчера и перед запуском игры. Новые моды включаются, моды после отписки удаляются, ваши `config.ini` не перезаписываются. Когда мод обновился, приходит уведомление.
- **Один список для всего.** Lua-моды (`mods.txt`, `enabled.txt`) и паки (`Paks`, `~mods`, `LogicMods`) стоят рядом, с переключателями и порядком загрузки. У каждого мода видно, откуда он.
- **Статус после каждого запуска.** Лаунчер читает `UE4SS.log` и отмечает каждый мод: работает, с ошибками или не загрузился.
- **Установка и откат.** Перетащите `.zip`, `.7z` или `.pak` в окно. Заменённые файлы сохраняются, удалённые моды попадают в корзину.
- **Редактор настроек.** Конфиг любого мода (ini, Lua `Key = value`, плоский json) и нужные ключи `GameUserSettings.ini`, `Engine.ini` и `UE4SS-settings.ini`. При наведении на настройку видно, что она делает.

<h2><img src="docs/art/sec-sborki-i-obmen.png" alt="Сборки и обмен" width="100%"></h2>


- **Сборки** — отдельные наборы модов. Перед переключением сохранения копируются, неудачное переключение откатывается. Мод из отложенной сборки можно перенести в текущую.
- **Профили** запоминают, какие моды включены и их настройки.
- **Коды обмена** укладывают моды и настройки в одну строку текста для компьютера друга. Библиотеки, нужные другим модам, они никогда не выключают.
- **Чистая игра** выключает все моды переименованием и ничего не удаляет.

<h2><img src="docs/art/sec-diagnostika.png" alt="Диагностика" width="100%"></h2>


- Отчёты о вылетах сгруппированы по стеку вызовов, с вероятной причиной.
- В истории запусков видно каждый запуск игры и чем он закончился.
- **Поиск виновника** делит список модов пополам, вручную или сам, пока не останется один мод. Пока поиск идёт, на всех вкладках висит плашка.

<p align="center">
  <img src="docs/screenshots/mod-settings.png" alt="Настройки мода" width="49%">
  <img src="docs/screenshots/launcher-settings.png" alt="Настройки лаунчера" width="49%">
</p>

<h2><img src="docs/art/sec-ustanovka.png" alt="Установка" width="100%"></h2>


1. Скачайте `MiseryLauncher.exe` со страницы [релизов](../../releases/latest).
2. Запустите. Установщика нет.
3. Лаунчер сам находит MISERY через Steam. Если не нашёл, укажите папку игры в **Настройки → Лаунчер**.

Если UE4SS нет, лаунчер ставит его и не трогает существующие файлы. При запуске он проверяет, нет ли новой версии на GitHub; это можно выключить в **Настройки → Лаунчер**, там же выбираются язык (русский или английский) и клавиша мод-меню в игре.

> [!NOTE]
> Лаунчеру нужен WebView2, он уже есть в Windows 10 и 11. Без него лаунчер откроется в окне Edge или Chrome.

Настройки, профили и сборки хранятся в `%APPDATA%\MiseryLauncher\settings.json`.

<h2><img src="docs/art/sec-sborka-iz-ishodnikov.png" alt="Сборка из исходников" width="100%"></h2>


Нужен Rust (stable, MSVC) на Windows.

```powershell
cargo build --release
cargo test --release
```

Готовый файл: `target\release\MiseryLauncher.exe`. Папки `web/` и `ue4ss_base/` встраиваются при сборке.

<details>
<summary>Оформление и сторонние файлы</summary>

<br>

Интерфейс использует текстуры из MISERY (`web/img/`) и два шрифта, Capture it и Oldtimer (`web/fonts/`). Они принадлежат своим авторам и лежат здесь только для того, чтобы лаунчер выглядел как игра. Если вы правообладатель и хотите их убрать, откройте issue или напишите в Discord.

- `ue4ss_base/` содержит [UE4SS](https://github.com/UE4SS-RE/RE-UE4SS) (MIT, лицензия в `ue4ss_base/ue4ss/LICENSE`) со стандартными `BPModLoaderMod` и `UEHelpers`.
- `ue4ss_base/ue4ss/Mods/shared/framework.lua` и `ModKit/ModKit.lua` — небольшие заглушки для мода Modding Framework, сам он не входит.
- `MiseryKit.lua` и `MiseryCfg.lua` в той же папке — вспомогательные библиотеки для Lua-модов под лицензией этого проекта.

</details>

<h2><img src="docs/art/sec-soobschestvo.png" alt="Сообщество" width="100%"></h2>


Вопросы, баги и обсуждение модов — в [Discord](https://discord.gg/XB27nrbFeJ).

Авторы: **dramaforever**, **loisov**, **agonia** и **chevhuichik**. Распространяется по [лицензии MIT](LICENSE).

<sub>MISERY принадлежит её разработчикам. Проект с ними не связан и ими не одобрен.</sub>
