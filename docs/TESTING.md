# Test log

Date: 23 December 2026. Mac: Apple M5, 24 GiB RAM, macOS 27.3; Debian 13.8 arm64 in UTM.

## Automated tests

```bash
cargo test
```

14 tests: dictionary (case, whole words, longer-phrase priority, `$`/`\\` in a replacement), IT style, defaults (right Option, hold, 30 minutes), key code uniqueness, resampler 48k/44.1k → 16k, downmix, localization (matching RU/EN keys, fallback), model catalog integrity.

## Recognition without a microphone or Accessibility

GigaAM v3 E2E RNN-T INT8, 16 kHz mono WAV (TTS Milena, 4.9 s):

```bash
DEEPVOICE_DATA_DIR=/tmp/gv-final-measure \
  /Applications/DeepVoice.app/Contents/MacOS/DeepVoice transcribe \
  ~/.deepvoice/models/gigaam-v3-e2e-rnnt /tmp/gv-test.wav
```

The result: `Привет. Это проверка голосового ввода. Гигам должна распознавать русскую речь.`; partial hypotheses arrive after ~0.8 s, and the final result arrives 1.6 s after release (excluding GUI typing).

The same WAV through the **GUI process** (without AX or a microphone):

```bash
DEEPVOICE_TEST_WAV=/tmp/gv-test.wav DEEPVOICE_IDLE_TEST_SECS=15 \
  DEEPVOICE_DATA_DIR=/tmp/gv-final-measure \
  /Applications/DeepVoice.app/Contents/MacOS/DeepVoice
```

In the log: `SELFTEST_FINAL: Привет. Это проверка голосового ввода. ГИГАМ должна распознавать русскую речь.`; then after 15 s `RSS 340.2 → 123.4 MiB` (model unloaded).

### Unload after each dictation (24 December 2026)

The new option **When to unload the model → after every dictation** (`unload_after_each: true`, `idle_minutes: 0`) was verified with the same GUI selftest:

- immediately after `SELFTEST_FINAL` (2 s later): **RSS 126.6 MiB / footprint 58.9 MiB** — the model is already unloaded (the regular idle threshold would not have had time to fire: it is 0);
- control with the previous 30-minute setting: **RSS 339.7 MiB / footprint 58.5 MiB** — the model stayed loaded.

The next `Start` goes through the normal `ensure_engine` and loads the model from disk — this path is already used by the first launch after any unload. On Linux the same mode is included in the Settings ComboBox; in the menu it is visible in the screenshots `artifacts/screenshots/linux-after-each.png` and `linux-after-each-menu.png`. On Mac the item is selected in `artifacts/screenshots/macos-after-each.webp`.

## Direct input without a clipboard and HUD scrolling (24 December 2026)

The user noticed that after dictation, text stays in or disappears from the clipboard, while FluidVoice does not touch the clipboard. An analysis of FluidVoice and testing showed:

- **DeepVoice now inserts via direct Unicode events** `CGEventKeyboardSetUnicodeString` + `CGEvent.postToPid` into the active app's PID (chunks of 200 UTF-16, as in FluidVoice's `TypingService`). The clipboard is neither read nor written. Verified in TextEdit: `НАЧАЛО: ПРЯМОЙ ВВОД БЕЗ БУФЕРА 789` was inserted, and the control line in the clipboard `ORIGINAL-CLIPBOARD-TEST-4242` remained untouched (log: `DeepVoice insert: direct Unicode posted`).
- **The Cmd+V fallback path was also fixed.** `writeObjects` with old `NSPasteboardItem`s hung after `clearContents` (in the test the process stopped ticking and the clipboard remained empty). Now the clipboard snapshot is copied beforehand into its own `type → NSData` pairs, and after insertion it is recreated through new `NSPasteboardItem`s. Check with `DEEPVOICE_FORCE_CLIPBOARD_INSERT=1`: the text was inserted, after 0.8 s the clipboard returned to `ORIGINAL-CLIPBOARD-TEST-4242`, and the log showed `clipboard restored`.
- **HUD:** previously, when text was longer than three lines, the top line was clipped by a pixel (a quarter of it could be visible). Now only the suffix of full lines that fit into three lines is displayed; old lines move completely up and new lines stay at the bottom. Verified with a long-paragraph preview: in the screenshot at 720×148 there are exactly three full lines, the beginning of the paragraph («Первая…») is hidden, and the end («…должна быть видна.») is visible. The string in `Worker`/insertion does not change — everything is inserted.
- FluidVoice notes: [docs/FLUIDVOICE-NOTES.md](FLUIDVOICE-NOTES.md). It also covers its "Smart" post-processing (LLM, cleanup styles, prompts).

## Linux packages (24 December 2026)

Added `packaging/linux/deepvoice.spec.in` and `scripts/build-linux-packages.sh`.
The script builds a package for the host architecture, puts it in `dist/`, and generates
`SHA256SUMS`.

- **DEB:** `deepvoice_0.1.0-1_arm64.deb` was installed on Debian 13 arm64 via
  `apt-get install`; `dpkg -s` shows `install ok installed`. The package includes
  `/usr/bin/deepvoice`, a `.desktop` file, a full set of hicolor icons (16–1024 px), README, and LICENSE.
  `/usr/bin/deepvoice transcribe ~/.deepvoice/models/gigaam-v3-e2e-rnnt /tmp/gv-test.wav`
  returned the correct Russian text. The Settings window launches from `/usr/bin/deepvoice`.
  The old user copy in `~/.local/bin/deepvoice` and its `.desktop` were removed
  so there would not be two shortcuts.
- **RPM:** `deepvoice-0.1.0-1.aarch64.rpm` was built with `rpmbuild` on the same host
  (the `rpm` package was installed on Debian). Checked `rpm -qip`, `rpm -qlp`, `rpm -qpR`;
  the binary unpacked via `rpm2cpio` was launched and successfully recognized the same WAV.
  Installation on a Fedora system was not tested (no Fedora was at hand); the dependencies
  are specified using Fedora names. The RPM build runs its own strip pass, so the
  hash of `/usr/bin/deepvoice` inside the RPM differs from the DEB, but the binary works.

## Microphone

`record-test` (the same `audio.rs` + `worker.rs` as in the GUI; system default microphone — USB PnP Sound Device):

```bash
( sleep 1; say -v Milena -r 175 'Проверка микрофона. Привет, это DeepVoice.' ) &
DEEPVOICE_DATA_DIR=/tmp/gv-measure /Applications/DeepVoice.app/Contents/MacOS/DeepVoice record-test 5
```

Obtained: `MIC: USB PnP Sound Device`, partial phrases, final result `Проверка микрофона. Привет. Это Джегвос.` (the TTS pronounced the product name indistinctly). This confirms the chain CoreAudio → downmix → 16 kHz → worker → final result.

## macOS UI (Computer Use)

- Settings opened and captured via CUA: heading, permissions, model, style, key, mode, microphones, dictionary, language, menu bar and Dock checkboxes.
- Style switch "Plain → IT / web development": the hint changed to a list of terms, and the settings were saved.
- Language switch "Same as the system → English": the window rebuilt, all labels and hints translated; the old window instance was hidden.
- HUD shown without focus (preview): 720×148, dark panel, three lines of text; the text is bottom-aligned, the top is clipped on overflow, and the full text remains in the string.
- I closed the Settings window with the close button and clicked the DeepVoice menu bar icon (available via AX `AXMenuExtra`): the Settings window appeared on screen again. Right-click opens a context menu "Settings… / Quit DeepVoice" (implemented; not tested separately with a right-click).
- **Accessibility** was not granted automatically: the system prompt requires user action. Therefore the global right Option press and actual insertion into another app were not tested via CUA; the insertion code — clipboard restore + Cmd+V — was not run in isolation without AX. The user needs to enable DeepVoice once in "Privacy & Security → Accessibility". The code and event handler are ready.

### Insertion fix after the first live test (macOS 27.3)

After the user granted permission (in macOS 27.3 this is **"Bypass system and app protection"**), live dictation worked, but the text was not inserted. An analysis via `DEEPVOICE_PASTE_TEST` and TextEdit showed the cause: `insert::paste_text` ran on the main thread and slept 220–700 ms after sending Cmd+V. Our session-level event tap is served by the same main run loop, so the synthetic Cmd+V reached it only **after** the sleep and after restoring the old clipboard — the app received the empty/old clipboard. (In the log the event tap saw two Cmd+V events already after `PASTE_TEST done`.)

Fixed:
- Cmd+V is created with `CombinedSessionState`, flags `maskCommand | NX_DEVICELCMDKEYMASK`, and sent to `SessionEventTap` (as in FluidVoice's working code).
- `paste_text` no longer sleeps and returns immediately to the run loop; the clipboard is restored lazily in `tick` after 800 ms (`insert::poll_restore`), only if changeCount is still ours.
- Verified: with the event tap **active** and TextEdit in focus, the line `ПРОВЕРКА ВСТАВКИ С TAP 456` was inserted at the end of the document; `preflightPostEventAccess=true`. Without the event tap, the previous variant also inserted text — this confirmed the diagnosis. The previously used `HIDSystemState`/HID tap was replaced.

## Model download

```bash
DEEPVOICE_MODELS_DIR=/tmp/gv-download-test \
  /Applications/DeepVoice.app/Contents/MacOS/DeepVoice download
```

A real HTTPS request to the gigastt release assets, 225 MB INT8 encoder, SHA-256 check of each file; progress is printed in 5% steps. The download ended with `MODEL_READY …` (all 4 files, exit 0). The **Download model** button in Settings calls the same `model_download::start`.

## Linux (Debian 13.8 arm64, UTM, Cinnamon X11)

- `cargo build --release` on the VM (Rust 1.100.1; eframe/egui 0.31.1, cpal 0.18.2/ALSA).
- Settings window launched in an X11 session: `DeepVoice — Settings` (820×~723, Cinnamon constrains height); the title and text were in Russian with `LANG=ru_RU.UTF-8`.
- Microphone priority list: system default, PulseAudio (default), HDA Intel sysdefault; extra ALSA PCM plugins are filtered out.
- The **Download model** button was clicked with the mouse via `xdotool` directly in the VM's Settings window. The HTTPS request started, progress appeared; all four files (225,250,603 + 4,599,910 + 2,712,896 + 13,354 bytes) downloaded and passed SHA-256. Then `deepvoice transcribe ~/.deepvoice/models/gigaam-v3-e2e-rnnt /tmp/gv-test.wav` produced the same Russian text as on the Mac (1.77 s).
- **Full E2E on Linux:** the PulseAudio source was temporarily switched to the output monitor, `cat > /tmp/gv-linux-typed.txt` was started in xterm, and the active window was `gv-target`. Ctrl+Alt+Space was held via `xdotool` → a separate window **DeepVoice HUD 720×148** appeared at position 280,552 (bottom center of the 1280×800 screen) → `/tmp/gv-test.wav` was played → the keys were released. The active window remained `gv-target`; after release, xterm received the full text: `Привет. Это проверка голосового ввода. Гигам должна распознавать русскую речь.` The log showed: `dictation finished in 6678 ms (78 chars)`. Focus before/after — `gv-target`. Screenshots: `artifacts/screenshots/linux-settings-installed.png`, `linux-hud.png`.
- The Linux interface was checked over X11 (screenshots and xdotool inside the VM), because Computer Use access to the UTM window on the Mac expired after the approval request timed out. The Linux UI itself is eframe/egui, not a web page.

## DeepVoice: rename, icon, Linux tray, and Wayland (24 December 2026)

- The product was renamed to **DeepVoice** throughout the repository: Cargo package and binary `deepvoice`, macOS bundle `/Applications/DeepVoice.app`, `CFBundleIdentifier=com.deepvoice.app`, Linux package/desktop/icon, i18n, README, scripts, and `DEEPVOICE_*` variables. The old `/Applications/GigaVoice.app` was removed.
- **Migration:** on first launch, old `~/Library/Application Support/GigaVoice` (macOS), `~/.config/gigavoice`, and `~/.gigavoice/models` (Linux) are moved to the new paths; verified on Mac and Debian VM. On Linux both directories were migrated. macOS permissions are not migrated automatically: the new bundle ID requires granting Microphone and "Bypass system and app protection" again — this was visible in the DeepVoice window ("Not allowed").
- **Icon:** `scripts/make-icon.py` now draws a dark teal D with a voice wave (Pillow), produces a 1024 PNG, 32/64/128 PNGs for the window/tray, and `resources/AppIcon.icns`; the application icon and Linux tray icon were replaced with it. For the macOS menu bar, the old system `mic.fill` was replaced with `resources/TrayIconTemplate.png` (D + wave as an 18×18 pt template image from 36px). Verified by a menu bar screenshot: the new D icon is shown in the status bar.
- **Linux tray (StatusNotifierItem):** in the Cinnamon X11 VM, `org.kde.StatusNotifierItem-<pid>-1` was registered; `GetLayout` returned the items "Open DeepVoice…", "Unload from memory", separator, "Quit DeepVoice". The window close button hid the window to the tray (Map State `IsUnMapped`), and the process stayed alive; calling `StatusNotifierItem.Activate` brought the window back (`IsViewable`). The package now adds `Recommends: gnome-shell-extension-appindicator` (GNOME will not show the tray without the extension; KDE supports SNI natively).
- **Wayland:** eframe is enabled with the `wayland` feature; added `linux_wayland.rs` (GlobalShortcuts portal for the hotkey, taking into account Activated/Deactivated; RemoteDesktop portal for Unicode keysym input) and X11/Wayland switching via `WAYLAND_DISPLAY`/`XDG_SESSION_TYPE`. The code compiles (`cargo check` in the VM). **Wayland was not tested live:** in the Debian VM the only Wayland session is Cinnamon, and its `xdg-desktop-portal-xapp` does not provide GlobalShortcuts/RemoteDesktop (these interfaces are absent in the X11 session too). GNOME/KDE Wayland with working portals is needed; there the first launch will show system permission prompts.
- **ARM/x86:** the `build-linux-packages.sh` script determines `arm64/aarch64` or `amd64/x86_64` from the host; the arm64 .deb and aarch64 .rpm were rebuilt and verified by installing/extracting. The GitHub Actions workflow `linux-packages.yml` on run `51427701364` (commit `5d10d8e`) successfully built **both** jobs, `arm64` and `x86_64`, and uploaded the `.deb`/`.rpm` artifacts.

## Models, autostart, and Hugging Face (24 December 2026)

- Settings now includes **Delete model** (deletes `~/.deepvoice/models/<id>/` in full, including `optimized_cache`; unavailable during dictation or download) and **Search models on Hugging Face…** (opens `huggingface.co/models?search=gigaam%20onnx&library=onnx`). The `unload` button is now called **Unload from memory**, and the status is **"Model unloaded from memory"**.
- CLI deletion check on a temporary folder: `DEEPVOICE_MODELS_DIR=/tmp/dv-delete-test deepvoice delete-model gigaam-v3-e2e-rnnt` → `DELETED …`, the directory was removed. Then the same binary was tested with `DEEPVOICE_DATA_DIR` in `/tmp`.
- **Autostart:** the macOS checkbox "Launch DeepVoice at login" creates `~/Library/LaunchAgents/com.deepvoice.app.plist` (`RunAtLoad`, `LimitLoadToSessionType Aqua`) and removes it when unchecked; verified by toggling the checkbox via AX and CLI (`autostart on|off`) with a temporary HOME. Linux — XDG autostart `$XDG_CONFIG_HOME/autostart/deepvoice.desktop` with `Exec="/usr/bin/deepvoice"`, `X-GNOME-Autostart-enabled=true`; verified via CLI with a temporary `XDG_CONFIG_HOME` in the VM.
- Details on custom ONNX models and manual import from Hugging Face: `docs/CUSTOM-MODELS.md`. There is no automatic "entered repo → downloaded" yet; the search button only opens the HF catalog, and a compatible GigaAM model can be added via `catalog.json`/`manifest.toml` (see the document).

## English-only developer surface (24 December 2026)

- README, all six docs, code comments, user-visible Rust strings, and macOS privacy descriptions were translated to English. `CFBundleDevelopmentRegion` is now `en`; `Info.plist` has English defaults, with Russian strings in `resources/ru.lproj/InfoPlist.strings` and English in `resources/en.lproj/InfoPlist.strings`. `build-app.sh` copies both `.lproj` directories.
- Runtime strings that were previously hardcoded (settings load errors, input-mode titles/hints, Wayland shortcut description, dictionary editor placeholder) now go through `resources/i18n/{en,ru}.json`.
- A `rg '[А-Яа-яЁё]'` scan outside `resources/i18n/` and `resources/ru.lproj/` leaves only Russian-language fixture data: dictionary/hotword entries, test speech, quoted ASR output, and a quoted UI status. These are not developer-facing interface text. `resources/styles.json` keeps its Russian `from` dictionary entries because they are matching input.
- `cargo test` passed (14 tests at that point) on macOS; `cargo check` passed for macOS and Debian Linux; Mac app and Linux `.deb` were rebuilt and started after the localization change. GitHub Actions run `51430720332` (commit `f2b570a`) completed successfully for both the ARM64 and x86_64 Linux jobs.

## Linux dock/taskbar icon fix (24 December 2026)

- Reported from the Linux VM: the DeepVoice window had no visible icon in the Cinnamon grouped-window-list, although the tray icon was present. The grouped-window-list group existed (`deepvoice.desktop`, one window), but its actor was 6 px wide and its `St.Icon` child was 0×0.
- Root cause: the `.deb`/`.rpm` installed only a 1024×1024 hicolor icon. `Gtk.IconTheme.lookup_icon("deepvoice", 32, 0)` returned `null`, so Cinnamon's 32 px dock icon had no pixbuf and collapsed.
- Fix: `scripts/make-icon.py` now also emits 16/24/48/256/512 px (32/64/128 already existed), and Linux packaging plus `install-linux.sh` install all sizes 16–1024 into `hicolor/<size>/apps/deepvoice.png`; `gtk-update-icon-cache` is run by the package trigger. Verified after reinstalling the rebuilt `.deb`: `lookup_icon("deepvoice", 32, 0)` resolves to `/usr/share/icons/hicolor/32x32/apps/deepvoice.png`; the Cinnamon group actor is 38 px wide with a 32×32 icon child. Screenshot: `artifacts/screenshots/linux-dock-icon-fixed.png`.

## Smart post-processing (optional local LLM, 24 December 2026)

- Added `src/smart.rs` on top of `llama-cpp-2` 0.1.161 and optional settings `smart_enabled` (default `false`), `smart_model_id` (default `qwen3-4b-instruct-2507-q4_k_m`). The Smart UI block has an enable checkbox, model picker, download/delete, and a Hugging Face GGUF search button; model data is in `resources/postprocess_models.json` (user override `~/.deepvoice/models/postprocess_catalog.json`). The model is downloaded with the same SHA-256/part-file code and lives in `~/.deepvoice/models/post-<id>/`.
- The first Smart request lazily initialises llama.cpp inside a dedicated thread; `LlamaBackend` is not created at normal app startup (checked `/tmp/deepvoice-mac.log` is empty after the app starts). On macOS the Metal backend is used; Linux compiles with `clang`, `libclang-dev`, `cmake` installed in the VM.
- Downloaded the recommended Qwen3 4B Instruct 2507 Q4_K_M (2,497,281,120 bytes, SHA-256 verified by `download-smart`) and two Qwen2.5 alternatives into a temporary model directory. `DEEPVOICE_DATA_DIR=/tmp/dv-smart-test/data DEEPVOICE_MODELS_DIR=/tmp/dv-smart-test/models deepvoice postprocess "..."`:
  - Qwen3 4B, Russian input `ну короче задеплой это... docker compose в kubernetes, нет точнее в кластере. и проверь постгрес.` → `Задеплой это Docker Compose в кластере и проверь Postgres.` (fillers removed, self-correction resolved, punctuation added, original language kept).
  - Qwen3 4B, English input with an embedded question → `Can you check the logs in Kubernetes, no, actually in prod, and reply with yes.` (kept English and did not answer).
  - Qwen2.5 1.5B translated the Russian input into English and dropped content; Qwen2.5 3B only added punctuation. Both are not the default; the catalog lists 1.5B/0.5B only as light/low-quality alternatives.
  - CLI wall time including model load was about 2.3 s for Qwen3 4B on this Mac.
- `cargo test` passes 15 tests (added a code-fence cleanup test). macOS `cargo check`/release build passed. Linux `cargo check` and `build-linux-packages.sh` passed (new package at 02:24); the rebuilt `.deb` was installed and the app started. The VM screen was locked during the final visual check, so the Smart block was not inspected with a screenshot there; full Linux LLM inference was not run (model not downloaded in the VM).
- Prompts are in `resources/smart_prompts/ru_{system,request}.txt` and are used for any transcript (tested with Russian and English input; the output keeps the input language). The prompts explicitly treat the transcript as data (not a request) and say to preserve language; prompt files are kept as language data.
- CLI fallback behaviour is implemented in `deliver_dictation_text` (macOS) and `finish_dictation_text` (Linux): if the model is missing, returns empty text, or errors, the raw transcript is inserted and an error message is shown.

## macOS Settings redesign (24 December 2026)

- Reworked the AppKit Settings window to follow the supplied mock: 200 px lavender sidebar (`Settings / Microphone / Keyboard / About`), top header and `General / Voice / Interface` tab buttons, white rounded cards for permissions/model/Smart/input/microphone/dictionary/interface, and a footer with green "Ready" status plus an **Apply** button. The palette is soft purple/white; the sidebar and header stay fixed while the main content scrolls.
- Cards are NSBox backgrounds layered behind the existing native controls (`make_card` / `addSubview_positioned_relativeTo`). The existing controls keep their actions and state. Sidebar/tab buttons scroll to section anchors and update the tab highlight; **Apply** saves settings (`apply_settings` in `src/app.rs`).
- New localization keys: `nav.settings`, `nav.microphone`, `nav.keyboard`, `nav.about`, `tab.general`, `tab.voice`, `tab.interface`, `status.ready`, `action.apply` (en/ru).
- After the user unlocked the Mac, the first pass was reworked for closer fidelity to the mock: fixed header/tabs outside the scroll view, default General view starting at Microphones (then Dictionary, Interface), 16 px gaps and bordered white cards, exact sampled lavender palette, SF Symbol icons in the sidebar and card headings, a waveform logo, and a moving NSBox highlight behind the selected tab. The sidebar and tabs use scroll anchors (not separate pages). Verified via CUA screenshots: new window is 980×932; General/Voice/Interface switch both highlight and scroll position; sidebar items scroll as expected. Screenshot: `artifacts/screenshots/macos-settings-redesign.png`.
## GigaAM v4 check (24 December 2026)

- Checked [`istupakov/gigaam-v4-onnx`](https://huggingface.co/istupakov/gigaam-v4-onnx) with `onnx-asr` 0.13.0 / `onnxruntime` 1.32.0 (CPUExecutionProvider). Installed it in `/tmp/dv-v4-venv14` using Homebrew Python 3.14; the bundled Python 3.12 venv could not import the PyPI onnxruntime `.so` (macOS Team ID code-signature mismatch). `onnx_asr.load_model("gigaam-v4-e2e-rnnt", quantization="int8")` fetched 5 files (about 506 s including network) and `recognize("/tmp/gv-test.wav")` took 0.47 s → `Привет, это проверка голосового ввода. Гига должна распознавать русскую речь.`
- Tried the same INT8 files in our Rust `gigastt-core` 2.22 via a temporary `manifest.toml` with `architecture = "e2e_rnnt"`: encoder 249,687,548 B, E2E decoder 2,156,695 B, E2E joint 704,031 B, vocab 9,982 B; load 797 ms, transcribe ~1.0 s on the same WAV. Output: `Привет, это проверка голосового ввода. должна распознавать русскую речь.` — the streaming path missed the word «Гига» in that phrase, while onnx-asr recovered it. A second synthesized phrase (`Сегодня хорошая погода. Давайте проверим новую модель распознавания речи.`) matched exactly in both engines.
- Conclusion: v4 **loads and runs** through our engine with a manifest, but the one missed word means it should stay **optional** until more streaming tests; the default remains GigaAM v3. Added catalog entry `gigaam-v4-e2e-rnnt` (241 MB) in `resources/models.json` and manifest `resources/manifests/gigaam-v4-e2e-rnnt.toml` (served from the repo's raw URL and SHA-256 checked). `deepvoice download gigaam-v4-e2e-rnnt` with a pre-populated `DEEPVOICE_MODELS_DIR=/tmp/gv-v4-test` accepted all 5 files and printed `MODEL_READY`; `deepvoice transcribe … /tmp/dv-v4-say.wav` matched the second phrase. The built-in Windows/other model catalog behavior and UI model picker automatically show v4 because it is the same `ModelDefinition` format.
## What remains for the user to check

1. Grant DeepVoice **Accessibility** (after that, the event tap installs automatically within ~0.6 s).
2. Quit FluidVoice or reassign its key: both use right Option by default.
3. Hold right Option and say a phrase; check that the HUD appears, disappears on release, and inserts text into the target app.
4. Test "Double-press" mode: two quick presses → recording, a single press → insertion.
5. If desired — unload/download the model in Settings, change the key, languages, or microphone order.
