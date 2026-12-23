# FluidVoice: clipboard-free insertion and "smart" post-processing

An analysis of the FluidVoice source (repository [`altic-dev/FluidVoice`](https://github.com/altic-dev/FluidVoice),
commit `683edfa`, 23 December 2026). These are notes on someone else's implementation, not our settings.

## How FluidVoice inserts text

The main path in `Sources/Fluid/Services/TypingService.swift` — **not the clipboard**:

- `insertTextBulkInstant(text:targetPID:)` takes the active app's PID and sends synthetic
  Unicode keystrokes via `CGEventKeyboardSetUnicodeString` + `CGEvent.postToPid`.
- Text is split into chunks of 200 UTF-16 code units (surrogate pairs are not split).
- If the direct path is unavailable, there are fallbacks: through the Accessibility API
  (`AXUIElement`), HID events, and clipboard insertion with Cmd+V.
- The clipboard path in `PasteDeliveryCoordinator.swift` takes its own snapshot of all clipboard
  types/data, writes the text, waits about 500 ms, and restores the snapshot, checking `changeCount`
  and the content after writing. There is a separate `preserveTranscriptOnClipboard` parameter —
  if desired, you can leave the dictation text on the clipboard.

Conclusion: the absence of dictation text in FluidVoice's clipboard is a consequence of the primary
direct Unicode input, not some kind of clipboard cleanup. DeepVoice now does the same: direct
Unicode input into the active app's PID, while Cmd+V with clipboard restoration remains
only as a fallback path.

## Smart mode (Fluid Intelligence): how it actually works

In FluidVoice's overlay mode menu there are two main items: **Basic** ("Without Fluid
Intelligence", text stays as recognized) and **Smart** ("With Fluid Intelligence",
"Removes rambling, fixes mistakes, and formats your text"). In the interface, Smart may be
labeled `Smart · Fluid-1` / `Smart — Fluid-1`. This is not the name of a separate
prompt but a **post-ASR post-processing route**:

```text
audio → Fluid Speech (ASR) → raw text
        ├─ Basic: as recognized → insertion
        └─ Smart: LLM cleanup → applyGAAVFormatting → insertion
```

### Routing in the code

- `SettingsStore.DictationPromptSelection` has `.off` (Basic), `.privateAI`
  (Smart, local Fluid-1), `.default`/`.profile` (external provider and custom
  prompt profiles). The choice is stored separately for the main and secondary shortcuts;
  on a clean install with no provider/model configured, the Smart item is unavailable.
- `DictationPostProcessingService.process(_:)` receives the already-produced ASR text and
  resolves the route (`DictationProviderRoute.resolveForPostProcessing`). For
  `.privateAI`, `PrivateAIIntegrationService.shared.enhanceDictation(...)` is called with:
  `RuntimeConfiguration` (model, local path, `usesFluid1Boost`,
  `usesStablePromptPrefixKVCache`, context limit — on this machine 4096 tokens)
  and `AppContext.dictationStyle`, taken from the current app's Cleanup Style.
- After the LLM response, the text goes through `ASRService.applyGAAVFormatting` and only then
  is passed to `TypingService` for insertion.
- If an external provider is selected (OpenAI, Groq, custom), instead of local Fluid-1
  it uses `effectiveDictationSystemPrompt`, `DictationPromptRequest(promptText: transcript:)`,
  and `LLMClient.call(...)` with a temperature of about 0.2. You can assign
  your own prompt profile and a per-application route.

### What exactly makes the text "smart"

- The built-in prompt (it lives in `SettingsStore.defaultDictationPromptBodyText()`)
  tells the model to read only the `transcript` field from the JSON and preserve intent, language, names,
  polite words, and intentional repetitions; remove "um/uh/you know", stutters,
  accidental duplicates, and false starts; replace an explicitly corrected phrase with its
  final version; add punctuation/capitalization; understand spoken
  "new line", "bullet point", "period"; do not answer questions or carry out requests,
  only edit the text. The output is only text, without a heading,
  explanations, quotes, or a JSON wrapper.
- **Cleanup Styles** (`SettingsStore+CleanupModes.swift`) set the level and tone:
  `none` / `prose` (fewer lists) / `balanced` / `structured` (more lists and
  paragraphs), `formal` / `casual` / `veryCasual`; for Email — greeting, paragraphs, and
  signature. There are Work / Personal / Email / Everything else modes and custom ones, with
  binding to applications and websites. `DictationTextStyle.apply` also deterministically
  removes a final period in casual, changes case/punctuation
  in veryCasual, etc.
- Local model: in the installed FluidVoice 1.6.15 there is the MLX helper
  `fluid-intelligence-mlx` and the artifacts `fluid-1-nvfp4-mlx` / Mini / Pico;
  the public README names Fluid 1.1 Ripple (~600 MB) and Splash (~750 MB).
  On this Mac, `~/Library/Application Support/FluidIntelligence/Models` holds
  ~4.1 GB of Fluid-1 models. The local model uses `usesFluid1Boost` (acceleration with
  a small drafter) and prefix-KV-cache. The public OSS build's
  `PrivateAIIntegrationService` is a stub; the real local implementation is in the
  private build, so its internal prompts are not visible from the public repository.
  The external LLM path is fully visible.
- Smart is optional and can change meaning/hallucinate; the README itself
  calls Ripple/Splash "research previews" and asks you to check the result.
  In your FluidVoice settings, **Basic** is currently selected
  (`DictationPromptOff = 1`), while the Fluid-1 models are downloaded — to enable Smart,
  choose it in the mode menu or in AI Enhancement.

## What this means for DeepVoice

Our **IT / web development** is a deterministic terminology dictionary, without an LLM. It is fast,
offline, and predictable, but it cannot rewrite phrases, remove disfluencies, or
fix grammar. Smart is implemented separately as an optional local-LLM layer:

## Smart implemented in DeepVoice (24 December 2026)

DeepVoice now has an optional **Smart post-processing** mode. It is **off by
default** and does not replace the deterministic dictionary.

- **Settings:** `smart_enabled: bool` and `smart_model_id: String` in
  `AppSettings` (`src/settings.rs`). The default is
  `smart_enabled = false`, `smart_model_id = "qwen3-4b-instruct-2507-q4_k_m"`.
  The UI section is **Smart post-processing** in `src/settings_ui.rs`
  (macOS/AppKit) and `src/linux_app.rs` (Linux/egui): enable checkbox, model
  picker, **Download Smart model**, **Delete Smart model**, and a link to GGUF
  instruct models on Hugging Face. Disabling Smart sends `Unload` to the LLM
  thread, dropping it from RAM; deleting removes the model folder.
- **Model catalog:** `resources/postprocess_models.json` — a JSON list in the
  same shape as the speech-model catalog. Users can override it with
  `~/.deepvoice/models/postprocess_catalog.json`. Each entry has a single GGUF
  file URL and SHA-256; downloads use the existing `src/model_download.rs`
  checksum/part-file logic and write to `~/.deepvoice/models/post-<id>/`.
  Any GGUF instruct model whose embedded chat template is understood by
  llama.cpp can be added to the override list.

### Recommended model

**Qwen3 4B Instruct 2507 (Q4_K_M)** — Apache-2.0, about 2.5 GB:
[`unsloth/Qwen3-4B-Instruct-2507-GGUF`](https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/blob/main/Qwen3-4B-Instruct-2507-Q4_K_M.gguf)
· file `Qwen3-4B-Instruct-2507-Q4_K_M.gguf` · 2,497,281,120 bytes ·
SHA-256 `3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597`.
It is an instruct model (not a reasoning-only one), handles Russian and English
instructions, and fits in the explicit 4096-token context used here.

The catalog also lists two smaller alternatives, useful on low-memory machines:

- [`Qwen/Qwen2.5-1.5B-Instruct-GGUF`](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF)
  — `qwen2.5-1.5b-instruct-q4_k_m.gguf`, 1,117,320,736 bytes, SHA-256
  `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e`.
- [`Qwen/Qwen2.5-0.5B-Instruct-GGUF`](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF)
  — `qwen2.5-0.5b-instruct-q4_k_m.gguf`, 491,400,032 bytes, SHA-256
  `74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db`.

  These follow instructions noticeably less reliably; they were tested and are
  labelled as speed/low-RAM options, not the default.

### Runtime and prompt

- Dependency: `llama-cpp-2 = "0.1.161"` in `Cargo.toml` (llama.cpp built
  from source, Metal enabled on Apple silicon by the crate's target setup).
  Linux build dependencies now include `clang`, `libclang-dev`, and `cmake`;
  macOS needs `cmake` and Xcode.
- `src/smart.rs` owns a dedicated `deepvoice-smart` thread. It lazily loads the
  chosen GGUF model, keeps it cached while selected, and releases it on
  unload/model change. Requests and results are sent over channels
  (`SmartEngine::postprocess`, `SmartEvent`); the UI/ASR threads never block on
  inference.
- Chat uses the model's built-in template via
  `LlamaModel::chat_template` + `apply_chat_template`, a 4096-token context and
  Russian system/user prompt templates in `resources/smart_prompts/` (they
  handle English transcripts without translating them in testing). The prompts
  treat the transcript as data, not a request. Sampling: top-k 20, top-p 0.8,
  temperature 0.2, fixed seed 42, at most 384 generated tokens.
- Flow: GigaAM result → deterministic dictionary → if `smart_enabled` and the
  Smart model is installed → LLM cleanup → insert. On an LLM error, empty
  output, or missing model, the **original raw transcript is inserted** and a
  status/error message is shown; Smart never silently blocks dictation. While
  Smart is running, the phase stays `Finishing`, so a new hotkey press cannot
  overtake it. `deliver_dictation_text` / `finish_dictation_text` (macOS and
  Linux respectively) contain the insertion fallback.
- Manual commands:
  `deepvoice download-smart [id]`, `deepvoice postprocess "<transcript>"`.

### Verification on this machine (macOS arm64)

- The 0.5B model was downloaded to a temporary `DEEPVOICE_MODELS_DIR` and ran
  (returns text within a few seconds), but after prompt iteration it still did
  weak cleanup; it is not recommended.
- Qwen2.5 3B and Qwen3 4B were tried with the same transcript:
  `«ну короче задеплой это... docker compose в kubernetes, нет точнее в кластере. и проверь постгрес.»`.
  Qwen3 4B (current prompt) returned:
  `«Задеплой это Docker Compose в кластере и проверь Postgres.»` — filler words
  removed, self-correction resolved, punctuation added, language preserved.
  A plain English input kept English and did not treat its question as a
  request: `«Can you check the logs in Kubernetes, no, actually in prod, and
  reply with yes.»` (not perfect, but no answer/hallucination).
- CLI run including model load took about 2.3 s on this Mac (Metal). Linux
  compilation (`cargo check`) passed after installing the `llama.cpp` build
  dependencies; full Linux inference was not run because the VM has no model
  downloaded and is much slower on CPU.

This implementation covers the optional local-LLM layer, its toggle, model
pick/download/delete, custom catalog, fallback and prompt. FluidVoice's broader
per-application cleanup-style routing and external-provider profiles are not
replicated; DeepVoice uses one built-in prompt and a local model only.
