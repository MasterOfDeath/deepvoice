# Свои модели и Hugging Face

DeepVoice запускает модели через `gigastt-core` (ONNX Runtime). Поэтому
подходит не любой ASR-репозиторий с Hugging Face, а **совместимый набор
GigaAM ONNX** с encoder/decoder(joint)/vocab. Whisper, Parakeet, NeMo и
другие семейства потребуют отдельного движка и сюда напрямую не подключаются.

## Что уже поддерживается

1. В настройках есть кнопка **«Искать модели на Hugging Face…»** — она открывает
   поиск `gigaam onnx` на huggingface.co (`library=onnx`). Это ссылка на каталог,
   а не встроенная выдача: автоматически скачивать произвольный репозиторий
   DeepVoice пока не умеет.
2. Свою модель можно описать в пользовательском каталоге
   `~/.deepvoice/models/catalog.json`. Это тот же JSON-формат, что и
   `resources/models.json`:

```json
{
  "models": [
    {
      "id": "my-gigaam",
      "name": "Моя GigaAM",
      "summary": "русский · ONNX",
      "directory": "my-gigaam",
      "size_mb": 230,
      "files": [
        {
          "name": "v3_e2e_rnnt_encoder_int8.onnx",
          "size_bytes": 224570477,
          "sha256": "<sha256>",
          "url": "https://huggingface.co/<repo>/resolve/main/<file>"
        }
      ]
    }
  ]
}
```

   Файлы скачиваются кнопкой **«Скачать модель»** в папку
   `~/.deepvoice/models/<directory>/` с проверкой размера и SHA-256.
   `catalog.json` полностью заменяет встроенный каталог: если он создан,
   встроенную модель нужно оставить в нём отдельной записью. Удобнее взять
   копию `resources/models.json` и добавить свою запись.

3. Если имена файлов не совпадают со стандартными, рядом кладётся
   `manifest.toml` (поддерживается `gigastt-core` 2.22):

```toml
architecture = "e2e_rnnt"

[files]
encoder = "v3_e2e_rnnt_encoder.onnx"
encoder_int8 = "v3_e2e_rnnt_encoder.int8.onnx"
decoder = "v3_e2e_rnnt_decoder.onnx"
joint = "v3_e2e_rnnt_joint.onnx"
vocab = "v3_e2e_rnnt_vocab.txt"
```

   Поддерживаемые `architecture`: `rnnt`, `e2e_rnnt`, `ml_ctc`, `ml_ctc_large`.
   Для CTC нужны только encoder и vocab; для RNN-T — encoder, decoder, joint,
   vocab. Приоритет — INT8-encoder; FP32-only набор движок не загрузит.

## Пример: GigaAM v3 из Hugging Face

На Hugging Face есть, например,
[`istupakov/gigaam-v3-onnx`](https://huggingface.co/istupakov/gigaam-v3-onnx).
В нём лежат несколько архитектур; для варианта E2E RNN-T нужны:

- `v3_e2e_rnnt_encoder.int8.onnx`
- `v3_e2e_rnnt_decoder.onnx`
- `v3_e2e_rnnt_joint.onnx`
- `v3_e2e_rnnt_vocab.txt`

Имена файлов в HF отличаются точкой (`encoder.int8.onnx`), поэтому добавьте
`manifest.toml` из примера выше и пропишите эти имена в `[files]`. SHA-256
можно взять из HF API (`lfs.oid` в
`https://huggingface.co/api/models/<repo>/tree/main?recursive=true`) или
посчитать `shasum -a 256` после скачивания. Точная совместимость конкретного
HF-экспорта с `gigastt-core` не гарантирована: после установки проверьте
распознавание тестовым WAV.

## Что нужно для полноценного встроенного импорта

Автоматический сценарий «ввёл `owner/repo` → приложение нашло manifest,
проверило совместимость, скачало и добавило в каталог» можно добавить
отдельно. Для этого нужны: запросы к HF API, разбор имён/вариантов файлов,
проверка SHA-256, запись в `catalog.json` и скачивание в фоне. Это отдельная
задача с сетевыми запросами и обработкой больших файлов; базовый ручной путь
выше уже работает без изменений движка.
