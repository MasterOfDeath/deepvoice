# Custom models and Hugging Face

DeepVoice runs models through `gigastt-core` (ONNX Runtime). Therefore, not just any ASR repository on Hugging Face will work: you need a **compatible GigaAM ONNX set** with encoder/decoder(joint)/vocab. Whisper, Parakeet, NeMo, and other families would require a separate engine and are not directly supported here.

## What is already supported

1. Settings has a **Search models on Hugging Face…** button — it opens a
   search for `gigaam onnx` on huggingface.co (`library=onnx`). This is a link to the catalog,
   not built-in results: DeepVoice cannot yet automatically download an arbitrary repository.
2. You can describe your own model in the user catalog
   `~/.deepvoice/models/catalog.json`. It uses the same JSON format as
   `resources/models.json`:

```json
{
  "models": [
    {
      "id": "my-gigaam",
      "name": "My GigaAM",
      "summary": "Russian · ONNX",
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

   The files are downloaded with the **Download model** button to the folder
   `~/.deepvoice/models/<directory>/`, with size and SHA-256 verification.
   `catalog.json` completely replaces the built-in catalog: if you create it,
   you must leave the built-in model in it as a separate entry. It is easier to take a
   copy of `resources/models.json` and add your own entry.

3. If the file names do not match the standard ones, a `manifest.toml` is placed alongside
   (supported by `gigastt-core` 2.22):

```toml
architecture = "e2e_rnnt"

[files]
encoder = "v3_e2e_rnnt_encoder.onnx"
encoder_int8 = "v3_e2e_rnnt_encoder.int8.onnx"
decoder = "v3_e2e_rnnt_decoder.onnx"
joint = "v3_e2e_rnnt_joint.onnx"
vocab = "v3_e2e_rnnt_vocab.txt"
```

   Supported `architecture` values: `rnnt`, `e2e_rnnt`, `ml_ctc`, `ml_ctc_large`.
   CTC needs only encoder and vocab; RNN-T needs encoder, decoder, joint,
   vocab. The INT8 encoder is preferred; the engine will not load an FP32-only set.

## Example: GigaAM v3 from Hugging Face

On Hugging Face there is, for example,
[`istupakov/gigaam-v3-onnx`](https://huggingface.co/istupakov/gigaam-v3-onnx).
It contains several architectures; for the E2E RNN-T variant you need:

- `v3_e2e_rnnt_encoder.int8.onnx`
- `v3_e2e_rnnt_decoder.onnx`
- `v3_e2e_rnnt_joint.onnx`
- `v3_e2e_rnnt_vocab.txt`

The filenames in HF differ by a dot (`encoder.int8.onnx`), so add the
`manifest.toml` from the example above and list these names in `[files]`. You can take SHA-256
from the HF API (`lfs.oid` at
`https://huggingface.co/api/models/<repo>/tree/main?recursive=true`) or
compute it with `shasum -a 256` after downloading. Exact compatibility of a particular
HF export with `gigastt-core` is not guaranteed: after installation, test
recognition with a test WAV.

## What is needed for full built-in import

The automatic flow "entered `owner/repo` → the app found a manifest,
checked compatibility, downloaded it, and added it to the catalog" can be added
separately. It would need: requests to the HF API, parsing of filenames/variants,
SHA-256 verification, writing to `catalog.json`, and background downloading. This is a separate
task involving network requests and handling large files; the basic manual path
above already works without engine changes.

## Smart post-processing models (GGUF / llama.cpp)

Smart is a separate optional pipeline after GigaAM: a local LLM rewrites the
recognized text (punctuation, filler removal, self-corrections). Its catalog is
`resources/postprocess_models.json`, overridden by
`~/.deepvoice/models/postprocess_catalog.json`. The schema is the same as for
speech models, but `files` should contain one `.gguf` file:

```json
{
  "models": [{
    "id": "my-cleanup-model",
    "name": "My cleanup model",
    "summary": "Smart cleanup",
    "directory": "post-my-cleanup-model",
    "size_mb": 1000,
    "files": [{
      "name": "model-q4_k_m.gguf",
      "size_bytes": 1000000000,
      "sha256": "<sha256>",
      "url": "https://huggingface.co/<repo>/resolve/main/model-q4_k_m.gguf"
    }]
  }]
}
```

Download it from Settings (**Download Smart model**) or with
`deepvoice download-smart my-cleanup-model`. The file must be a GGUF instruct
model with an embedded chat template llama.cpp can apply; a plain base model or
a model without a template will fail and DeepVoice will fall back to the raw
transcript. The default is **Qwen3 4B Instruct 2507 (Q4_K_M)**. See
[FLUIDVOICE-NOTES.md](FLUIDVOICE-NOTES.md) for links, hashes, runtime details,
prompt files and measured results. Use the **Search GGUF models on Hugging
Face…** button as a starting point; the app does not yet auto-import an
arbitrary HF repository.

## GigaAM v4 from Hugging Face (built-in optional entry)

`resources/models.json` also contains `gigaam-v4-e2e-rnnt` — **GigaAM v4 E2E RNN-T
INT8** from [`istupakov/gigaam-v4-onnx`](https://huggingface.co/istupakov/gigaam-v4-onnx),
about 241 MiB (5 files, including a manifest). Select it in Settings; the default
remains GigaAM v3. Because `gigastt-core` 2.22 only hard-codes v3 file names, the
catalog downloads `resources/manifests/gigaam-v4-e2e-rnnt.toml` from this
repository and places it next to the HF files. Its important fields:

```toml
architecture = "e2e_rnnt"
[files]
encoder = "v4_rnnt_encoder.int8.onnx"
encoder_int8 = "v4_rnnt_encoder.int8.onnx"
decoder = "v4_rnnt_e2e_decoder.int8.onnx"
joint = "v4_rnnt_e2e_joint.int8.onnx"
vocab = "v4_rnnt_e2e_vocab.txt"
```

The plain `gigastt` v3 model is not affected. The v4 ONNX export can also be
loaded directly by the Python `onnx-asr` package
(`load_model("gigaam-v4-e2e-rnnt", quantization="int8")`); see
`docs/TESTING.md` for the head-to-head check and the one phrase where our
streaming engine was less accurate than `onnx-asr`.
