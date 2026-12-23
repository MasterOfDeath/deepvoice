# Pilot plan: LoRA for GigaAM v3 E2E RNN-T on Russian IT speech

Date: 24 December 2026. The model in DeepVoice is `v3_e2e_rnnt` from the official
[`salute-developers/GigaAM`](https://github.com/salute-developers/GigaAM) in the ONNX
INT8 build [`ekhodzitsky/gigastt`](https://github.com/ekhodzitsky/gigastt).

## 1. Goal and scope

**Goal:** improve recognition of Russian speech with IT vocabulary: names of services,
tools, commands, and mixed phrases such as "задеплой docker compose в
kubernetes". This is fine-tuning of the acoustic model, not "style training".

**Out of scope:** rewriting text to sound like a techie, removing disfluencies, and handling punctuation and formatting. That is a different layer — a deterministic
dictionary (already exists) or LLM post-processing (FluidVoice has optional AI
Enhancement; we do not have it yet).

**What GigaAM already has:**

- the official `train_utils/train.py` supports **full fine-tuning** of GigaAM models
  (CTC/RNN-T, including the `v3_e2e_*` family); there are parameters `--freeze_encoder_epochs`,
  `--lr`, `--accumulate_grad_batches`, `--activation_checkpointing`;
- **there is no LoRA/PEFT in the official repository** (verified 24 December 2026); so
  LoRA must be added as a separate layer via `peft` or a wrapper in the train module;
- our ONNX INT8 model is only an inference artifact: LoRA cannot be inserted into it
  directly; a PyTorch → merge → ONNX → INT8 cycle is needed.

## 2. What counts as success

Before training, we fix three sets:

1. **train** — recordings for training;
2. **val** — for choosing the step/rank/learning rate (does not overlap with train by voice
   or session);
3. **frozen test** — never participates in training or tuning; we report the final result on it.

Frozen test must contain both general Russian speech and IT phrases and recordings **in a different
voice/microphone**, otherwise there is a risk of learning the speaker rather than the terms.

Metrics:

- WER/CER on general-test — must not degrade noticeably (target: no worse than
  the base model by more than ~0.5 percentage point);
- WER and **term recall** on IT-test: the share of correctly recognized terms from
  the checklist (`Docker`, `Kubernetes`, `PostgreSQL`, `TypeScript`,
  `CI/CD`, `REST API`, …);
- separately — phrases with ru/en code-switching;
- blind listening to 20–30 worst examples;
- speed/memory after quantization: LoRA must not noticeably degrade latency.

Threshold for continuing the pilot: at least a measurable (≥10–15% relative) improvement
in term recall on the frozen test without a noticeable degradation of general WER. Otherwise, do not bring the model into the product.

## 3. Data

**What to collect:** short (0.5–20 s) WAV, 16 kHz, mono, 16-bit PCM; the transcript is
the exact written form of what was said. For the e2e model this is
the `transcription_e2e` column with normal case and punctuation:
«Запусти Docker Compose в кластере Kubernetes и проверь PostgreSQL».

Manifest format — TSV, as required by the official `train_utils`:

```tsv
path	duration	transcription_e2e
audio/0001.wav	3.4	Задеплой Docker Compose в Kubernetes.
audio/0002.wav	2.7	Проверь соединение с PostgreSQL через TypeScript.
```

Paths may be absolute or relative to the manifest directory.
`transcription_raw` is optional for the e2e model.

**Sources for the pilot:**

- 10–50 best real dictations from DeepVoice/FluidVoice — with the person's consent
  and no passwords/secrets in the text; numbers/tokens can be filtered out automatically;
- spoken template phrases: insert the 64 hotwords from
  `resources/styles.json` and the 395 IT replacements into natural sentences;
- several speakers with different microphones: this matters more than many hours of one
  voice;
- TTS (for example, several Russian voices) — only as an addition to train, not
  the only source and not the frozen test.

**Volume:** MVP — 3–10 hours of clean IT speech + 1–2 hours of ordinary Russian speech,
so as not to forget the general language. For production quality — usually tens of hours;
the final number will become clear after the first val run. We check every recording:
it is audible, the transcript matches, and there are no typos in names.

**Split:** by speaker and session, not by individual phrases: 80% train,
10% val, 10% frozen test. One voice must not be in train and frozen test
at the same time.

## 4. LoRA experiment

**Base:** the PyTorch checkpoint `v3_e2e_rnnt` from `gigaam.load_model(...)`.
DeepVoice has the ONNX derivative; we train the original PyTorch variant.

**LoRA scheme (starting point):**

- freeze all base weights;
- adapters `peft.LoraConfig` on the linear projections of Conformer self-attention:
  `linear_q`, `linear_k`, `linear_v`, `linear_out` (regex
  `.*(linear_q|linear_k|linear_v|linear_out)$`); if necessary, add FFN
  `linear1`, `linear2`;
- starting `r=8` (next run `r=16`), `lora_alpha=16–32`,
  `lora_dropout=0.05`;
- **first** train only the LoRA adapters; the decoder/joint RNN-T and the base
  encoder are frozen. If val WER does not move — second run: unfreeze the RNN-T
  head/joint entirely (it is substantially smaller) or add LoRA there as well;
- adapter `lr` 5e-5…1e-4, warmup 10%, cosine decay; the general starting reference
  for the official full fine-tune is `2e-5`, but it is usually higher for LoRA;
- `batch` as large as fits in VRAM; grad accumulation,
  bf16/fp16, `activation_checkpointing`, `rnnt_subbatch_size` 2–4;
- 1–3 epochs, validation every 0.25–0.5 epoch; early stopping on val WER;
- keep SpecAugment; the first run can include it; log val WER and term recall.

**How to integrate into the official loop:** copy `train_utils/` to a separate
branch folder, wrap the model with `get_peft_model` after `gigaam.load_model("v3_e2e_rnnt", ...)`,
and pass only `requires_grad=True` parameters to the optimizer. Save
`adapter_model.safetensors` + the PEFT config; choose the best checkpoint by val WER.
There are no changes to DeepVoice at this stage.

**Hardware — your M5, without NVIDIA:** Apple M5, 10 GPU cores, 24 GB unified memory,
macOS 27.3. Lightning can run with `--accelerator mps --devices 1`;
a separate CUDA GPU is not needed, but training will be slower and requires
compatibility checks. That is why this is not a "full fine-tune" but specifically LoRA:
there are few trainable parameters, the base weights are frozen, and the optimizer state is small.
Before collecting a large dataset, we run a smoke test on one batch (below).

### 4.1. What to check on M5 before training

1. A separate environment: PyTorch + torchaudio for arm64, `pip install -e ".[train]"`
   in the official GigaAM. Immediately check
   `torch.backends.mps.is_available()` and a simple operation on `device="mps"`.
2. Load the model with `gigaam.load_model("v3_e2e_rnnt", device="mps", fp16_encoder=False, use_flash=False)`
   and run one short WAV through it. Flash
   attention is not needed on MPS — PyTorch SDPA remains; SDPA is supported on MPS.
3. **The main bottleneck is the RNN-T loss.** The official `train_utils/module.py`
   calls `torchaudio.functional.rnnt_loss`. In torchaudio it has historically been
   supported on CPU/CUDA, not on MPS. Check on this version; if MPS
   raises `NotImplementedError`, add a fallback in `_rnnt_loss`: move
   `logits`, targets, and lengths to CPU, compute the loss there, and return the result
   (autograd will return gradients back to MPS). For RNN-T this is a normal
   memory-bounded path; the loss for a batch of 1–2 and short phrases should
   compute quickly on the M5 CPU.
4. Check the backward pass on one batch: the LoRA parameters must have
   non-zero `.grad`, and the frozen base must have `requires_grad=False`. Save and
   reload `adapter_model.safetensors`.
5. Measure step time and memory. Starting settings for 24 GB:
   `--accelerator mps --precision 32 --batch_size 1 --accumulate_grad_batches 8 --rnnt_subbatch_size 1 --max_duration 10 --num_workers 0 --activation_checkpointing`,
   LoRA `r=8` on attention only. If it works reliably, try `batch_size 2`, `bf16`,
   and `r=16`; if MPS runs out of memory, reduce phrase length/batch size, not the base model size.
6. In `eval.py`, explicitly pass `--device mps` (by default it chooses CPU
   if CUDA is unavailable).

If `torchaudio` RNNT loss still does not work on MPS, there are two plans:
**CPU fallback loss** (primary, described above) or a training pilot on
`v3_e2e_ctc` (CTC loss works on MPS, but for the product you would have to export the CTC model separately). ONNX export is better done on CPU: in
`gigaam/onnx_utils.py` there is CUDA synchronization, which must be bypassed for CPU/MPS.

**Result evaluation:** `train_utils/eval.py --checkpoint ... --eval_manifest ...`
gives WER; additionally, our own script for term recall and a paired bootstrap
confidence interval over 2–3 runs. We save all configs, seeds, and
manifests.

## 5. Export and integration into DeepVoice

After the LoRA checkpoint wins on the frozen test:

1. merge the adapter into the base (`merge_and_unload()`) to get a regular PyTorch model state dict;
2. export **encoder, decoder, joint** to ONNX using the same scheme that
   `gigastt-core` expects (the official repository has `gigaam/onnx_utils.py`;
   match input/output names and dynamic axes against the current ONNX files);
3. INT8-quantize the encoder (like the current `v3_e2e_rnnt_encoder_int8.onnx`);
   verify that quantization did not eat the LoRA gain; compare float ONNX and INT8;
4. place the new set in a separate folder `~/.deepvoice/models/<id>/` without
   replacing the current model; add an entry to `resources/models.json` with
   size/SHA-256/URL and a name, for example,
   "GigaAM v3 IT LoRA (Russian + IT)";
5. run `deepvoice transcribe <model_dir> /tmp/gv-test.wav` and the GUI self-test;
   the WAV from README should produce the expected text; check the hotkey and
   insertion in real dictation. A second model will appear in Settings — you can select the old one again.

## 6. Stages and gates

| Stage | Result | Gate to proceed |
|---|---|---|
| 0. Baselines | frozen general/IT tests, current WER/term recall | a baseline exists; without it the gain cannot be measured |
| 1. Data | 3–10 h train + 1–2 h general, labeling/splitting | quality check, no voice leakage, frozen test exists |
| 2. LoRA run | 1–3 epochs, 2–3 configs (r=8/16, lr) | val WER better than baseline; otherwise error analysis |
| 3. Frozen test | WER/term recall, blind examples | ≥10–15% relative term recall while general is preserved |
| 4. ONNX/INT8 | ONNX set, comparison with float | divergence from PyTorch within reasonable limits, no regression |
| 5. Product | entry in `models.json`, `transcribe`/GUI test | the model can be selected in Settings; rollback to the base |

The first practical step is **stage 1: collect 20–50 phrases with IT vocabulary and build
a small frozen test**. There is no point starting training before stage 0/1 is complete:
without honest validation you cannot distinguish a real improvement from overfitting
to one speaker.

## 7. Risks and alternatives

- **LoRA will not improve what is not acoustic:** grammatical style and
  phrase rewriting are addressed by the dictionary/LLM post-processing.
- **Overfitting to a speaker/microphone** — hence val/test by voice, not by
  random phrases.
- **Bad ONNX export** — the effort risk is greater than for the training itself;
  hence stage 4 is separate, with gates.
- **INT8 may eat the gain** — comparing float and INT8 is mandatory.
- **Legal constraints:** recordings of colleagues/clients only with their consent;
  transcripts must not contain passwords/secrets.
- **Cheap alternative:** expand the IT-style dictionary and add
  contextual LLM post-processing. It does not improve what GigaAM heard
  incorrectly, but it immediately fixes term spelling and style.

For reference: official fine-tuning — [GigaAM train_utils](https://github.com/salute-developers/GigaAM/blob/main/train_utils/README.md);
architecture sources — [gigaam/encoder.py](https://github.com/salute-developers/GigaAM/blob/main/gigaam/encoder.py),
[gigaam/model.py](https://github.com/salute-developers/GigaAM/blob/main/gigaam/model.py).
