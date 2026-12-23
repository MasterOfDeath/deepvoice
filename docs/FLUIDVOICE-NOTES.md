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
fix grammar. A Smart / Fluid Intelligence analog would require a separate
local LLM (or external API), an enable toggle, a prompt, Cleanup Styles, and
noticeably more memory/time. This has not been added to the current version of DeepVoice.
