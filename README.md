# DeepVoice

A simple local voice keyboard for macOS (and a basic Linux version) in Rust, powered by **GigaAM v3/v4 E2E RNN-T**. Voice never goes over the network: after a one-time model download, recognition runs on this computer.

Installed macOS instance: [/Applications/DeepVoice.app](/Applications/DeepVoice.app).

## What it does

- **Right Option** (default) — the global dictation key. While it is held, a small HUD is visible; when you release it, the HUD disappears and the finished text is inserted into the application where the cursor was. Text is entered with direct Unicode events into the active application and **does not use the clipboard**; if the direct path is unavailable, it falls back to Cmd+V with restoration of the previous clipboard.
- **HUD** — a separate panel with no frame, buttons, or focus: 720×148 pt, at most three lines, with new text aligned to the bottom. Old lines move completely up and out of the HUD (no half-clipped line), but the **entire** recognized text is inserted. While the model is cold, a spinning loading indicator is shown.
- **Two input modes**: "Hold the key" (default) and "Double-press" (two quick presses start recording, the next single press stops it).
- **Choose your key**: right/left Option, Control, Command, or F9–F20 (on macOS); Ctrl+Alt+Space, Ctrl+Shift+Space, or F9–F20 (on Linux).
- **Models**: the list is in `resources/models.json`; currently it lists GigaAM v3 E2E RNN-T INT8 (~218 MiB, default) and GigaAM v4 E2E RNN-T INT8 (~241 MiB, Russian + English). If the files are missing, Settings has a **Download model** button with progress and a SHA-256 check. The model is stored in the hidden **`~/.deepvoice/models/`** folder (under `$HOME`, not Application Support).
- **Speaking styles**: "Plain" and **"IT / web development"**. The IT style contains a built-in terminology dictionary (`докер → Docker`, `кубернетис → Kubernetes`, `гитхаб → GitHub`, `тайпскрипт → TypeScript`, etc.) and **your dictionary**. User rules take precedence.
- **Dictionary**: one line per rule, `heard phrase = replacement`; matching is case-insensitive and whole-word, and longer phrases are processed first.
- **Microphones**: a priority list. The first available row wins; rows can be dragged with the mouse, and there are **Up**/**Down** buttons. The first row defaults to **System default microphone** (follows the OS choice), followed by all other inputs. Devices connected later are automatically added at the end.
- **Model auto-unload**: by default after **30 minutes** without dictation; in Settings you can choose 15 / 30 / 60 minutes, "never", or **"after every dictation"** — then the model is unloaded immediately after text insertion and loaded again on the next key press.
- **Smart post-processing (optional, off by default)**: a local GGUF language model rewrites the recognized text — adds punctuation and capital letters, removes filler words and self-corrections. The recommended **Qwen3 4B Instruct 2507 (Q4_K_M)** model is downloaded from Hugging Face on demand and runs locally through `llama.cpp`; no transcript leaves the machine. If the model is missing or fails, the raw transcript is inserted and an error is shown.
- **Two interface languages**: Russian and English (`auto` follows the OS language). Languages are JSON files with keys; a third language can be added without rebuilding.
- **Menu bar and Dock icon (macOS)**: a left click on the menu bar icon opens Settings immediately, and a right click opens a menu with **Quit DeepVoice**. You can hide the menu bar icon and/or show DeepVoice in the Dock; if both are hidden, Settings opens on the next launch of the app.

## First launch on macOS

1. **Quit FluidVoice or change its hotkey.** FluidVoice also currently uses right Option; both apps cannot be the sole owner of that key at the same time. DeepVoice deliberately does not change other apps' settings.
2. Open [/Applications/DeepVoice.app](/Applications/DeepVoice.app). The app lives in the menu bar (no Dock by default).
3. In the Settings window:
   - click "Allow…" next to **Microphone** and grant access;
   - click "Open Settings…" next to **Accessibility**. In macOS 27.3 this permission has been renamed to **"Bypass system and app protection"** (Privacy & Security → Security): click **+**, select `/Applications/DeepVoice.app`, enable the switch, and confirm the warning. On older macOS versions, simply enable DeepVoice in the "Accessibility" list;
   - if the model is not there yet, click **Download model** and wait for 100%;
   - optionally select the **IT / web development** style.
4. Put the cursor in any text field and hold right Option while saying a phrase. Release — the text appears in the field.

Only the user grants permissions: the app shows system prompts and opens the right panel, but does not bypass TCC.

## Linux (X11 and Wayland)

The source is built from one codebase; Linux uses an eframe/egui interface.

- **X11:** global hotkey through XGrabKey, insertion through `xdotool type` (the clipboard is not touched). This is the tested path on Debian 13 arm64 / Cinnamon X11.
- **Wayland:** global hotkey through the XDG **GlobalShortcuts** portal, insertion through **RemoteDesktop** (keyboard keysym events). On first launch and after changing the key, the desktop shows a system prompt/dialog to choose a shortcut — it must be confirmed. This works in GNOME and KDE Wayland, where these portals are implemented. In Debian 13 Cinnamon Wayland, the `xdg-desktop-portal-xapp` portal does not provide these interfaces — an X11 session or GNOME/KDE Wayland is needed there.
- **Tray:** StatusNotifierItem with the DeepVoice icon and a menu with "Open DeepVoice…", "Unload from memory", and "Quit DeepVoice". KDE Plasma shows it natively; on GNOME you need the **AppIndicator** extension (`gnome-shell-extension-appindicator`; usually already enabled on Ubuntu). The window close button hides the window to the tray; without a tray, closing quits the app as before. In packages, the extension is listed in `Recommends`.

Build dependencies:

```bash
sudo apt-get install build-essential pkg-config libasound2-dev libssl-dev \
  libx11-dev libxkbcommon-dev libegl1-mesa-dev libgl1-mesa-dev \
  clang libclang-dev cmake xdotool
```

Install for the user:

```bash
./scripts/install-linux.sh        # builds, installs to ~/.local/bin/deepvoice, and creates a .desktop file
deepvoice
```

Ready-made system packages for the current architecture (in this VM — **arm64 / aarch64**):

```bash
sudo apt install ./dist/deepvoice_0.1.0-1_arm64.deb          # Debian / Ubuntu
sudo dnf install ./dist/deepvoice-0.1.0-1.aarch64.rpm        # Fedora-like
```

The package installs `/usr/bin/deepvoice`, an application menu shortcut, and hicolor
icons at 16–1024 px in `/usr/share/icons/hicolor/<size>/apps/deepvoice.png`; the model is still downloaded
with the button on first launch. Dependencies (X11, ALSA, OpenGL, `xdotool`) are listed
in the package metadata. To rebuild both packages on a Linux host:

```bash
sudo apt-get install rpm          # needs rpmbuild; already installed on Fedora
bash scripts/build-linux-packages.sh
```

The script builds a package for the host architecture, puts the results in `dist/`, and writes
`dist/SHA256SUMS`. The RPM uses Fedora dependency names; the .deb was verified by
installing on Debian 13 arm64.

On first launch the Settings window opens with a **Download model** button. On Linux the default hotkey is **Ctrl+Alt+Space**. The model, dictionary, styles, microphone priorities, and auto-unload work the same as on macOS.

**ARM and x86:** `scripts/build-linux-packages.sh` builds packages for the host architecture (`arm64/aarch64` on ARM, `amd64/x86_64` on regular x86_64 Linux) — the same Rust code. Two architectures require two machines/CI matrix jobs; the script does not do cross-compilation itself. The repository has [.github/workflows/linux-packages.yml](.github/workflows/linux-packages.yml): GitHub Actions builds `.deb` and `.rpm` on `ubuntu-24.04` (x86_64) and `ubuntu-24.04-arm` (arm64) and uploads them as workflow run artifacts.

Old **GigaVoice** data (`~/Library/Application Support/GigaVoice` on macOS, `~/.config/gigavoice` on Linux, `~/.gigavoice/models`) is migrated once to the new paths on the first DeepVoice launch. The environment variables are now named `DEEPVOICE_*`. On macOS, `CFBundleIdentifier` changed (`com.deepvoice.app`), so the system treats DeepVoice as a new app: **Microphone** and **"Bypass system and app protection"** must be granted again; the old GigaVoice entry is no longer valid. The model and settings are not lost.

## Where things are

| What | macOS | Linux |
| --- | --- | --- |
| Settings | `~/Library/Application Support/DeepVoice/settings.json` | `~/.config/deepvoice/settings.json` |
| Models | `~/.deepvoice/models/<id>/` | `~/.deepvoice/models/<id>/` |
| Additional languages | `~/Library/Application Support/DeepVoice/i18n/<code>.json` | `~/.config/deepvoice/i18n/<code>.json` |
| Dictionary | inside `settings.json`, field `replacements` | the same |

The model, dictionary, and settings are never sent anywhere. Only the explicitly clicked model download button makes a network request.

## The model, styles, and what GigaAM cannot do

GigaAM is an acoustic model (Conformer + RNN-T), not a chat LLM. **It has no system prompt**: you cannot pass "you are a web developer, write Docker in English" into GigaAM. That is why style selection is implemented honestly and predictably:

1. GigaAM recognizes Russian speech (including Latin letters/terms if the model hears them).
2. The IT style applies a built-in deterministic dictionary to the result, then your dictionary.
3. "Plain" substitutes nothing.

This fixes transliterations such as «докер», «кубернетис», «гитхаб», but does not work miracles: mixed Russian-English speech and unfamiliar terms may be heard incorrectly. Add your own variants to the dictionary. A separate local LLM for literary text cleanup is not part of this version; it could be added later as an optional post-processor.

Built-in model: **GigaAM v3 E2E RNN-T INT8** (`istupakov/gigaam-v3-onnx` → pre-quantized `gigastt` build), ~218 MiB of original files; after the first launch, ONNX Runtime creates an `optimized_cache` next to them (~215 MiB), so the model folder takes ~420 MiB. Files and SHA-256 are listed in `resources/models.json`; the engine is `gigastt-core` (Rust, ONNX Runtime). The optional **GigaAM v4 E2E RNN-T INT8** from `istupakov/gigaam-v4-onnx` uses the same engine via `manifest.toml` and is tested separately (see `docs/TESTING.md`); v3 remains the default. To add a compatible model, put its files in `~/.deepvoice/models/<id>/` and add an entry to `models.json` (or `~/.deepvoice/models/catalog.json`). Detailed instructions for custom GigaAM ONNX models and Hugging Face are in [docs/CUSTOM-MODELS.md](docs/CUSTOM-MODELS.md).

In the model section of Settings you can **download** the model, **delete** it from disk, and
**unload it from memory** (without deleting the files). The adjacent button opens a
GigaAM ONNX search on Hugging Face. Launch at login is a separate
checkbox in Settings (LaunchAgent on macOS, XDG autostart on Linux).
There is also a CLI for deletion and autostart: `deepvoice delete-model [id]`,
`deepvoice autostart on|off`.

## Smart post-processing (optional local LLM)

In the **Smart post-processing** section of Settings, tick **Enable Smart cleanup
(local LLM)**, choose the Smart model, and click **Download Smart model**. The
recommended model is **Qwen3 4B Instruct 2507 (Q4_K_M)** — Apache-2.0, about
2.5 GB, with a 4096-token context. Two smaller Qwen2.5 alternatives are listed
for speed; they obey cleanup instructions less reliably. The model lives in
`~/.deepvoice/models/post-<id>/` and is verified with SHA-256 like the speech
model.

Smart runs after GigaAM and the dictionary, before insertion. On a failure or
empty answer, the original transcript is inserted. Disabling Smart stops using
the LLM and unloads it from RAM; deletion removes its files. The runtime is
`llama-cpp-2` 0.1.161 (llama.cpp, Metal on macOS); the prompt templates live in
`resources/smart_prompts/`.

The list is in `resources/postprocess_models.json`; a user override lives at
`~/.deepvoice/models/postprocess_catalog.json` (same JSON shape, including
`files[].url`, `size_bytes`, `sha256`). Any GGUF instruct model with a built-in
chat template can be added there. Details about the FluidVoice behaviour this
follows are in [docs/FLUIDVOICE-NOTES.md](docs/FLUIDVOICE-NOTES.md). CLI helpers
for testing: `deepvoice download-smart [id]` and
`deepvoice postprocess "your transcript"`.

An analysis of the FluidVoice implementation (direct Unicode input and smart post-processing) is in [docs/FLUIDVOICE-NOTES.md](docs/FLUIDVOICE-NOTES.md).

## How to add a language

1. Copy `resources/i18n/en.json` to `i18n/xx.json` in the data folder (see the table above). Replace `_language_name` and the string values.
2. Restart DeepVoice. The new language will appear in Settings; missing keys are automatically taken from English.

The keys in the `ru.json`/`en.json` files are identical; `cargo test` checks this. You do not need to translate code for a new language.

## Language policy for contributors

English is the working language of this project: source code, comments, commit
messages, scripts, documentation, and English UI strings are written in
English. Russian belongs only in localization resources:
`resources/i18n/ru.json` and `resources/ru.lproj/InfoPlist.strings`. Quoted
Russian speech, ASR transcripts, dictionary terms, test phrases, and the LLM
cleanup prompts in `resources/smart_prompts/` are language data, not interface text.

Add user-visible strings through `i18n::t` / `i18n::tf` and add both `en` and
`ru` entries; do not embed translated prose in Rust or AppKit code. When adding
a macOS permission description, update `Info.plist` (English) and both
`InfoPlist.strings` files.

## Building from source

macOS:

```bash
cargo test
DEEPVOICE_SIGN_IDENTITY=auto ./scripts/build-app.sh   # build/DeepVoice.app
```

Requires Rust 1.100+ (Homebrew `brew install rust`), Xcode, and `cmake` (`brew install cmake`) for llama.cpp. For signing, the script uses an Apple Development identity; without one it signs ad-hoc (`-`).

Linux: see the section above. The .app build script also looks for `libonnxruntime*.dylib`, but the current ONNX Runtime is linked statically, so the `.app` is self-contained.

## Verification and measurements

- `cargo test` — 15 unit tests (dictionary, style, normalization, layout, localization, model format).
- `scripts/measure-memory.sh <pid|name> <label>` — RSS + Activity Monitor-like footprint + dirty.
- `docs/COMPARISON.md` — comparison with installed FluidVoice 1.6.15 and methodology.
- `docs/TESTING.md` — test log, including the no-permissions path (`DEEPVOICE_TEST_WAV`, `DEEPVOICE_PRELOAD`, `DEEPVOICE_IDLE_TEST_SECS`).

The following variables are only for tests: `DEEPVOICE_DATA_DIR` — a separate settings folder, `DEEPVOICE_MODELS_DIR` — a separate models folder, `DEEPVOICE_SHOW_SETTINGS=1` — open Settings, `DEEPVOICE_NO_PERMISSION_PROMPTS=1` — do not show system prompts, `DEEPVOICE_IDLE_TEST_SECS` — a shortened idle timeout, `DEEPVOICE_PRELOAD=1` — preload the model, `DEEPVOICE_TEST_WAV=<wav>` — run a WAV through the GUI process without a microphone/GlobalHotkey and print `SELFTEST_FINAL`.

## Licenses

DeepVoice code is MIT. GigaAM v3/v4 are MIT (Sber / ai-sage); exports and INT8 quantization — `istupakov/gigaam-v3-onnx`, `istupakov/gigaam-v4-onnx` / `gigastt`. ONNX Runtime — MIT.
