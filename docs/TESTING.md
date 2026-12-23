# Журнал проверок

Дата: 23 декабря 2026. Mac: Apple M5, 24 ГиБ RAM, macOS 27.3; Debian 13.8 arm64 в UTM.

## Автотесты

```bash
cargo test
```

14 тестов: словарь (регистр, целые слова, приоритет длинных фраз, `$`/`\\` в замене), IT-стиль, дефолты (правая Option, удержание, 30 минут), уникальность key code, ресемплер 48k/44.1k → 16k, downmix, локализация (одинаковые ключи RU/EN, fallback), целостность каталога модели.

## Распознавание без микрофона и Accessibility

GigaAM v3 E2E RNN-T INT8, WAV 16 кГц моно (TTS Milena, 4.9 с):

```bash
DEEPVOICE_DATA_DIR=/tmp/gv-final-measure \
  /Applications/DeepVoice.app/Contents/MacOS/DeepVoice transcribe \
  ~/.deepvoice/models/gigaam-v3-e2e-rnnt /tmp/gv-test.wav
```

Результат: `Привет. Это проверка голосового ввода. Гигам должна распознавать русскую речь.`; частичные гипотезы приходят после ~0.8 с, финал — через 1.6 с после отпускания (без учёта печати в GUI).

Тот же WAV через **GUI-процесс** (без AX и микрофона):

```bash
DEEPVOICE_TEST_WAV=/tmp/gv-test.wav DEEPVOICE_IDLE_TEST_SECS=15 \
  DEEPVOICE_DATA_DIR=/tmp/gv-final-measure \
  /Applications/DeepVoice.app/Contents/MacOS/DeepVoice
```

В логе: `SELFTEST_FINAL: Привет. Это проверка голосового ввода. ГИГАМ должна распознавать русскую речь.`; затем через 15 с `RSS 340.2 → 123.4 МиБ` (модель выгружена).

### Выгрузка после каждой диктовки (24 декабря 2026)

Новый пункт «Когда выгружать модель → после каждой диктовки» (`unload_after_each: true`, `idle_minutes: 0`) проверен тем же GUI selftest:

- сразу после `SELFTEST_FINAL` (через 2 с): **RSS 126.6 МиБ / footprint 58.9 МиБ** — модель уже выгружена (обычный idle-порог не успел бы сработать: он 0);
- контроль с прежней настройкой 30 минут: **RSS 339.7 МиБ / footprint 58.5 МиБ** — модель осталась загруженной.

Следующий `Start` проходит обычный `ensure_engine` и загружает модель с диска — путь уже используется первым запуском после любого unload. На Linux тот же режим включён в ComboBox настроек; в меню он виден на скриншотах `artifacts/screenshots/linux-after-each.png` и `linux-after-each-menu.png`. На Mac пункт выбран на `artifacts/screenshots/macos-after-each.webp`.

## Прямой ввод без буфера обмена и прокрутка HUD (24 декабря 2026)

Пользователь заметил, что после диктовки текст остаётся/пропадает в буфере, а FluidVoice буфер не трогает. Разбор FluidVoice и проверка дали:

- **DeepVoice теперь вставляет прямыми Unicode-событиями** `CGEventKeyboardSetUnicodeString` + `CGEvent.postToPid` в PID активного приложения (чанки по 200 UTF-16, как в FluidVoice `TypingService`). Буфер обмена при этом не читается и не пишется. Проверено в TextEdit: `НАЧАЛО: ПРЯМОЙ ВВОД БЕЗ БУФЕРА 789` вставилось, контрольная строка в буфере `ORIGINAL-CLIPBOARD-TEST-4242` осталась нетронутой (в логе `DeepVoice insert: direct Unicode posted`).
- **Резервный путь Cmd+V тоже исправлен.** `writeObjects` старыми `NSPasteboardItem` после `clearContents` зависал (в тесте процесс переставал тикать, буфер оставался пустым). Теперь снимок буфера заранее копируется в собственные пары `тип → NSData`, а после вставки пересоздаётся через новые `NSPasteboardItem`. Проверка с `DEEPVOICE_FORCE_CLIPBOARD_INSERT=1`: текст вставился, через 0.8 с буфер вернулся к `ORIGINAL-CLIPBOARD-TEST-4242`, в логе `clipboard restored`.
- **HUD:** раньше при тексте больше трёх строк верхняя строка обрезалась по пикселю (могла быть видна на четверть). Теперь отображается только суффикс из полных строк, которые помещаются в три строки; старые строки полностью уходят вверх, новые остаются внизу. Проверено preview длинного абзаца: на скриншоте 720×148 ровно три полные строки, начало абзаца («Первая…») скрыто, конец («…должна быть видна.») виден. Строка в `Worker`/вставке не меняется — вставляется всё.
- Заметки по FluidVoice: [docs/FLUIDVOICE-NOTES.md](FLUIDVOICE-NOTES.md). Там же — разбор его «Smart» постобработки (LLM, cleanup styles, промпты).

## Linux-пакеты (24 декабря 2026)

Добавлены `packaging/linux/deepvoice.spec.in` и `scripts/build-linux-packages.sh`.
Скрипт собирает пакет под архитектуру хоста, кладёт в `dist/` и генерирует
`SHA256SUMS`.

- **DEB:** `deepvoice_0.1.0-1_arm64.deb` установлен в Debian 13 arm64 через
  `apt-get install`; `dpkg -s` показывает `install ok installed`. В пакете
  `/usr/bin/deepvoice`, `.desktop`, иконка hicolor 1024×1024, README и LICENSE.
  `/usr/bin/deepvoice transcribe ~/.deepvoice/models/gigaam-v3-e2e-rnnt /tmp/gv-test.wav`
  вернул правильный русский текст. Окно настроек запускается из `/usr/bin/deepvoice`.
  Старая пользовательская копия в `~/.local/bin/deepvoice` и её `.desktop` удалены,
  чтобы не было двух ярлыков.
- **RPM:** `deepvoice-0.1.0-1.aarch64.rpm` собран `rpmbuild` на этом же хосте
  (в Debian поставлен пакет `rpm`). Проверены `rpm -qip`, `rpm -qlp`, `rpm -qpR`;
  распакованный через `rpm2cpio` бинарник запущен и успешно распознал тот же WAV.
  Установку на Fedora-системе не проверял (Fedora под рукой нет); зависимости
  прописаны под Fedora-имена. RPM-сборка выполняет свою полосу strip, поэтому
  хэш `/usr/bin/deepvoice` внутри RPM отличается от DEB, но бинарник рабочий.

## Микрофон

`record-test` (тот же `audio.rs` + `worker.rs`, что в GUI; системный микрофон по умолчанию — USB PnP Sound Device):

```bash
( sleep 1; say -v Milena -r 175 'Проверка микрофона. Привет, это DeepVoice.' ) &
DEEPVOICE_DATA_DIR=/tmp/gv-measure /Applications/DeepVoice.app/Contents/MacOS/DeepVoice record-test 5
```

Получено: `MIC: USB PnP Sound Device`, частичные фразы, финал `Проверка микрофона. Привет. Это Джегвос.` (имя продукта TTS произнёс нечётко). Это подтверждает цепочку CoreAudio → downmix → 16 kHz → worker → финал.

## Интерфейс macOS (Computer Use)

- Настройки открыты и сняты через CUA: заголовок, разрешения, модель, стиль, клавиша, режим, микрофоны, словарь, язык, чекбоксы строки меню и Dock.
- Переключение стиля «Обычный → IT / веб-разработка»: подсказка сменилась на список терминов, настройки сохранились.
- Переключение языка «Как в системе → English»: окно перестроилось, все подписи и подсказки переведены; старый экземпляр окна скрыт.
- HUD показан без фокуса (preview): 720×148, тёмная панель, три строки текста; текст прижат к низу, верх обрезается при переполнении, полный текст остаётся в строке.
- Закрыл окно настроек крестиком и нажал значок DeepVoice в строке меню (доступно через AX `AXMenuExtra`): окно настроек снова появилось на экране. Правый клик открывает контекстное меню «Настройки… / Завершить» (реализовано; отдельно правым кликом не проверялось).
- **Универсальный доступ** не выдавался автоматически: системный запрос требует действия пользователя. Поэтому глобальное нажатие правой Option и фактическая вставка в чужое приложение через CUA не проверялись; код вставки — восстановление буфера + Cmd+V — изолированно не запускался без AX. Пользователю нужно один раз включить DeepVoice в «Конфиденциальность и безопасность → Универсальный доступ». Код и обработчик события готовы.

### Исправление вставки после первого живого теста (macOS 27.3)

После того как пользователь выдал разрешение (в macOS 27.3 это **«Обход защиты системы и приложений»**), живая диктовка заработала, но текст не вставлялся. Разбор через `DEEPVOICE_PASTE_TEST` и TextEdit показал причину: `insert::paste_text` выполнялся на главном потоке и спал 220–700 мс после отправки Cmd+V. Наш session-level event tap обслуживается тем же главным run loop, поэтому синтетический Cmd+V доходил до него только **после** сна и после восстановления старого буфера обмена — приложение получало пустой/старый clipboard. (В логе event tap видел два события Cmd+V уже после `PASTE_TEST done`.)

Исправлено:
- Cmd+V создаётся с `CombinedSessionState`, флагами `maskCommand | NX_DEVICELCMDKEYMASK` и отправляется в `SessionEventTap` (как в рабочем коде FluidVoice).
- `paste_text` больше не спит и сразу возвращается в run loop; буфер обмена восстанавливается отложенно в `tick` через 800 мс (`insert::poll_restore`), только если changeCount всё ещё наш.
- Проверено: при **активном** event tap и TextEdit в фокусе строка `ПРОВЕРКА ВСТАВКИ С TAP 456` вставилась в конец документа; `preflightPostEventAccess=true`. Без event tap предыдущий вариант тоже вставлял — это подтвердило diagnosis. Ранее использованный `HIDSystemState`/HID-tap заменён.

## Скачивание модели

```bash
DEEPVOICE_MODELS_DIR=/tmp/gv-download-test \
  /Applications/DeepVoice.app/Contents/MacOS/DeepVoice download
```

Реальный HTTPS-запрос к release-ассетам gigastt, INT8-энкодер 225 МБ, проверка SHA-256 каждого файла; прогресс выводится шагами 5%. Загрузка завершилась `MODEL_READY …` (все 4 файла, exit 0). Кнопка «Скачать модель» в настройках вызывает тот же `model_download::start`.

## Linux (Debian 13.8 arm64, UTM, Cinnamon X11)

- `cargo build --release` на VM (Rust 1.100.1; eframe/egui 0.31.1, cpal 0.18.2/ALSA).
- Окно настроек запущено в X11-сессии: `DeepVoice — Settings` (820×~723, Cinnamon constrain height); заголовок/текст на русском при `LANG=ru_RU.UTF-8`.
- В списке приоритетов микрофонов: системный по умолчанию, PulseAudio (default), HDA Intel sysdefault; лишние ALSA PCM-плагины отфильтрованы.
- Кнопка **«Скачать модель»** нажата мышью через `xdotool` прямо в окне настроек VM. Начался HTTPS-запрос, появился прогресс; все четыре файла (225 250 603 + 4 599 910 + 2 712 896 + 13 354 байт) скачались и прошли SHA-256. Затем `deepvoice transcribe ~/.deepvoice/models/gigaam-v3-e2e-rnnt /tmp/gv-test.wav` выдал тот же русский текст, что и на Mac (1.77 с).
- **Полный E2E на Linux:** источник PulseAudio временно переключён на monitor вывода, в xterm запущен `cat > /tmp/gv-linux-typed.txt`, активным окном был `gv-target`. Через `xdotool` зажаты Ctrl+Alt+Space → появилось отдельное окно **DeepVoice HUD 720×148** в позиции 280,552 (низ по центру экрана 1280×800) → проигран `/tmp/gv-test.wav` → клавиши отпущены. Активное окно осталось `gv-target`; после отпускания xterm получил весь текст: `Привет. Это проверка голосового ввода. Гигам должна распознавать русскую речь.` В логе: `dictation finished in 6678 ms (78 chars)`. Фокус до/после — `gv-target`. Скриншоты: `artifacts/screenshots/linux-settings-installed.png`, `linux-hud.png`.
- Проверка интерфейса Linux велась по X11 (скриншоты и xdotool внутри VM), поскольку доступ Computer Use к окну UTM на Mac истёк по таймауту approval-запроса. Сам интерфейс Linux-версии — eframe/egui, а не веб-страница.

## DeepVoice: переименование, иконка, Linux-трей и Wayland (24 декабря 2026)

- Продукт переименован в **DeepVoice** по всему репозиторию: Cargo-пакет и бинарник `deepvoice`, macOS-бандл `/Applications/DeepVoice.app`, `CFBundleIdentifier=com.deepvoice.app`, Linux-пакет/desktop/иконка, i18n, README, скрипты и переменные `DEEPVOICE_*`. Старый `/Applications/GigaVoice.app` удалён.
- **Миграция:** при первом запуске старые `~/Library/Application Support/GigaVoice` (macOS), `~/.config/gigavoice` и `~/.gigavoice/models` (Linux) переносятся в новые пути; проверено в Mac и Debian VM. На Linux забраны оба каталога. Разрешения macOS не переносятся автоматически: новый bundle id требует заново выдать микрофон и «Обход защиты…» — в окне DeepVoice это было видно (`Не разрешено`).
- **Иконка:** `scripts/make-icon.py` теперь рисует тёмно-бирюзовый D с голосовой волной (Pillow), создаёт 1024 PNG, 32/64/128 PNG для окна/трея и `resources/AppIcon.icns`; ею заменены иконка приложения и Linux-трей. Для macOS-меню-бара старая системная `mic.fill` заменена на `resources/TrayIconTemplate.png` (D + волна как template-изображение 18×18 pt из 36px). Проверено скриншотом меню-бара: в строке состояния отображается новая D-иконка.
- **Linux-трей (StatusNotifierItem):** в Cinnamon X11 VM зарегистрирован `org.kde.StatusNotifierItem-<pid>-1`; `GetLayout` вернул пункты «Open DeepVoice…», «Unload model», separator, «Quit DeepVoice». Крестик окна скрыл окно в трей (Map State `IsUnMapped`), процесс остался жив; вызов `StatusNotifierItem.Activate` вернул окно (`IsViewable`). В пакет добавлен `Recommends: gnome-shell-extension-appindicator` (GNOME без расширения трей не покажет; KDE поддерживает SNI нативно).
- **Wayland:** eframe включён с feature `wayland`; добавлены `linux_wayland.rs` (GlobalShortcuts portal для горячей клавиши с учетом Activated/Deactivated; RemoteDesktop portal для Unicode-keysym ввода) и переключение X11/Wayland по `WAYLAND_DISPLAY`/`XDG_SESSION_TYPE`. Код компилируется (`cargo check` в VM). **Вживую Wayland не проверен:** в Debian VM единственный Wayland-сеанс — Cinnamon, а его `xdg-desktop-portal-xapp` не предоставляет GlobalShortcuts/RemoteDesktop (в X11-сеансе этих интерфейсов тоже нет). Нужен GNOME/KDE Wayland с работающими порталами; там первый запуск покажет системные запросы разрешений.
- **ARM/x86:** скрипт `build-linux-packages.sh` определяет `arm64/aarch64` или `amd64/x86_64` по хосту; arm64 .deb и aarch64 .rpm пересобраны и проверены установкой/извлечением. GitHub Actions workflow `linux-packages.yml` на run `51427701364` (коммит `5d10d8e`) успешно собрал **обе** джобы, `arm64` и `x86_64`, и загрузил артефакты `.deb`/`.rpm`.

## Модели, автозапуск и Hugging Face (24 декабря 2026)

- В настройках добавлены **«Удалить модель»** (удаляет `~/.deepvoice/models/<id>/` целиком, включая `optimized_cache`; недоступна во время диктовки или скачивания) и **«Искать модели на Hugging Face…»** (открывает `huggingface.co/models?search=gigaam%20onnx&library=onnx`). Кнопка `unload` теперь называется **«Выгрузить из памяти»**, статус — «Модель выгружена из памяти».
- CLI-проверка удаления на временной папке: `DEEPVOICE_MODELS_DIR=/tmp/dv-delete-test deepvoice delete-model gigaam-v3-e2e-rnnt` → `DELETED …`, каталог удалён. Затем этот же бинарник проверен с `DEEPVOICE_DATA_DIR` в `/tmp`.
- **Автозапуск:** macOS — чекбокс «Запускать DeepVoice при входе в систему» создаёт `~/Library/LaunchAgents/com.deepvoice.app.plist` (`RunAtLoad`, `LimitLoadToSessionType Aqua`) и удаляет его при выключении; проверено включением/выключением чекбокса через AX и CLI (`autostart on|off`) с временным HOME. Linux — XDG autostart `$XDG_CONFIG_HOME/autostart/deepvoice.desktop` с `Exec="/usr/bin/deepvoice"`, `X-GNOME-Autostart-enabled=true`; проверено CLI с временным `XDG_CONFIG_HOME` в VM.
- Подробности про свои ONNX-модели и ручной импорт с Hugging Face: `docs/CUSTOM-MODELS.md`. Автоматического «ввёл repo → скачалось» пока нет; кнопка поиска только открывает каталог HF, а совместимую GigaAM-модель можно добавить через `catalog.json`/`manifest.toml` (см. документ).

## Что осталось проверить пользователю

1. Выдать DeepVoice «Универсальный доступ» (после этого event tap установится автоматически в течение ~0.6 с).
2. Закрыть FluidVoice или переназначить его клавишу: оба по умолчанию используют правую Option.
3. Удерживая правую Option, сказать фразу; проверить появление HUD, исчезновение при отпускании и вставку в целевое приложение.
4. Проверить режим «Двойное нажатие»: два быстрых нажатия → запись, одиночное → вставка.
5. При желании — выгрузить/скачать модель в настройках, поменять клавишу, языки, порядок микрофонов.
