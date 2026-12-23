# FluidVoice: вставка без буфера и «умная» постобработка

Разбор исходников FluidVoice (репозиторий [`altic-dev/FluidVoice`](https://github.com/altic-dev/FluidVoice),
коммит `683edfa`, 23.12.2026). Это заметки по чужой реализации, не наши настройки.

## Как FluidVoice вставляет текст

Основной путь в `Sources/Fluid/Services/TypingService.swift` — **не буфер обмена**:

- `insertTextBulkInstant(text:targetPID:)` берёт PID активного приложения и отправляет синтетические
  Unicode-клавиши через `CGEventKeyboardSetUnicodeString` + `CGEvent.postToPid`.
- Текст режется на чанки по 200 UTF-16 code units (суррогатные пары не разрываются).
- Если прямой путь недоступен, есть запасные варианты: через Accessibility API
  (`AXUIElement`), HID-события и clipboard-вставка Cmd+V.
- Clipboard-путь в `PasteDeliveryCoordinator.swift` делает собственный снимок всех типов/данных
  буфера, пишет текст, ждёт около 500 мс и восстанавливает снимок, проверяя `changeCount`
  и содержимое после записи. Есть отдельный параметр `preserveTranscriptOnClipboard` —
  при желании можно оставить текст диктовки в буфере.

Вывод: отсутствие текста диктовки в буфере у FluidVoice — следствие основного прямого
Unicode-ввода, а не какой-то очистки буфера. DeepVoice теперь делает так же: прямой
Unicode-ввод в PID активного приложения, а Cmd+V с восстановлением буфера остался
только резервным путём.

## Режим Smart (Fluid Intelligence): как он на самом деле устроен

В меню режимов оверлея у FluidVoice два основных пункта: **Basic** («Without Fluid
Intelligence», текст остаётся как распознан) и **Smart** («With Fluid Intelligence»,
«Removes rambling, fixes mistakes, and formats your text»). В интерфейсе Smart может
подписываться `Smart · Fluid-1` / `Smart — Fluid-1`. Это не название отдельного
промпта, а **маршрут постобработки после ASR**:

```text
аудио → Fluid Speech (ASR) → сырой текст
        ├─ Basic: как распознано → вставка
        └─ Smart: LLM-очистка → applyGAAVFormatting → вставка
```

### Маршрутизация в коде

- В `SettingsStore.DictationPromptSelection` есть `.off` (Basic), `.privateAI`
  (Smart, локальная Fluid-1), `.default`/`.profile` (внешний провайдер и свои
  промпт-профили). Выбор хранится отдельно для основного и второго шортката;
  у чистой установки без настроенного провайдера/модели пункт Smart недоступен.
- `DictationPostProcessingService.process(_:)` получает уже готовый текст ASR и
  разрешает маршрут (`DictationProviderRoute.resolveForPostProcessing`). Для
  `.privateAI` вызывается
  `PrivateAIIntegrationService.shared.enhanceDictation(...)` с:
  `RuntimeConfiguration` (модель, локальный путь, `usesFluid1Boost`,
  `usesStablePromptPrefixKVCache`, лимит контекста — на этой машине 4096 токенов)
  и `AppContext.dictationStyle`, взятым из Cleanup Style текущего приложения.
- После ответа LLM текст проходит `ASRService.applyGAAVFormatting` и только потом
  отдаётся в `TypingService` для вставки.
- Если выбран внешний провайдер (OpenAI, Groq, custom), вместо локальной Fluid-1
  берётся `effectiveDictationSystemPrompt`, `DictationPromptRequest(promptText:
  transcript:)` и `LLMClient.call(...)` с температурой около 0.2. Можно назначить
  свой промпт-профиль и маршрут по приложению.

### Что именно делает текст «умным»

- Встроенный промпт (он лежит в `SettingsStore.defaultDictationPromptBodyText()`)
  велит читать только поле `transcript` из JSON, сохранить намерение, язык, имена,
  вежливые слова и намеренные повторы; удалить «um/uh/you know», заикания,
  случайные дубли и неудачные начала; заменить явно исправленную фразу на её
  финальную версию; расставить пунктуацию/регистр; понимать произнесённые
  «new line», «bullet point», «period»; не отвечать на вопросы и не выполнять
  просьбы, а только редактировать текст. На выходе — только текст без заголовка,
  объяснений, кавычек и JSON-обёртки.
- **Cleanup Styles** (`SettingsStore+CleanupModes.swift`) задают уровень и тон:
  `none` / `prose` (меньше списков) / `balanced` / `structured` (больше списков и
  абзацев), `formal` / `casual` / `veryCasual`; для Email — приветствие, абзацы и
  подпись. Есть режимы Work / Personal / Email / Everything else и свои, с
  привязкой к приложениям и сайтам. `DictationTextStyle.apply` дополнительно
  детерминированно убирает финальную точку в casual, меняет регистр/пунктуацию
  в veryCasual и т. п.
- Локальная модель: в установленном FluidVoice 1.6.15 есть MLX-хелпер
  `fluid-intelligence-mlx` и артефакты `fluid-1-nvfp4-mlx` / Mini / Pico;
  публичный README называет Fluid 1.1 Ripple (~600 МБ) и Splash (~750 МБ).
  На этом Mac в `~/Library/Application Support/FluidIntelligence/Models` лежит
  ~4.1 ГБ моделей Fluid-1. У локали используются `usesFluid1Boost` (ускорение с
  небольшим drafter-ом) и prefix-KV-cache. Публичная OSS-сборка
  `PrivateAIIntegrationService` — заглушка; реальная локальная реализация в
  приватной сборке, поэтому её внутренние промпты из открытого репозитория не
  видны. Внешний LLM-путь виден полностью.
- Smart — это опционально и может менять смысл/галлюцинировать; README сам
  называет Ripple/Splash «research previews» и просит проверять результат.
  У тебя сейчас в настройках FluidVoice стоит именно **Basic**
  (`DictationPromptOff = 1`), а модели Fluid-1 скачаны — чтобы включить Smart,
  выбери его в меню режима или в AI Enhancement.

## Что это значит для DeepVoice

Наш «IT / веб-разработка» — детерминированный словарь терминов, без LLM. Он быстрый,
офлайновый и предсказуемый, но не умеет переписывать фразы, убирать оговорки и
исправлять грамматику. Аналог Smart / Fluid Intelligence потребовал бы отдельной
локальной LLM (или внешнего API), тумблера включения, промпта, Cleanup Styles и
заметно больше памяти/времени. В текущую версию DeepVoice это не добавлялось.
