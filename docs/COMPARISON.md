# DeepVoice vs FluidVoice: memory usage

Measurements were taken on **23 December 2026** on a Mac with Apple M5, 24 GiB RAM, macOS 27.3 (26C62).

- **FluidVoice 1.6.15** (`com.FluidApp.app`), installed in `/Applications/FluidVoice.app`; the selected model is **Parakeet TDT v3 (Multilingual)**, 461 MiB on disk, CoreML/ANE.
- **DeepVoice 0.1.0**, `/Applications/DeepVoice.app`; model — **GigaAM v3 E2E RNN-T INT8**, 225,250,603 bytes (215 MiB / 220 MB) plus the decoder, joiner, and vocabulary; CPU through ONNX Runtime (`gigastt-core`), weight files memory-mapped.

## How we measured

```bash
scripts/measure-memory.sh <pid> "<label>"
```

The script records three values at the same time:

- **RSS** — `ps -o rss` (all resident pages, including file-backed model pages);
- **footprint** — the first field of the `TOTAL` line from `footprint -w` (the main Activity Monitor metric; dirty/compressed pages; does NOT include clean file-backed pages);
- **dirty** — `phys_footprint` from `footprint` (practically identical to footprint).

In addition, `vmmap -summary` ("Physical footprint") and raw logs in `artifacts/memory/` were checked. Before the measurements, both apps were in their normal state (not focused); the DeepVoice Settings window was closed.

## Results

| App and state | RSS, MiB | footprint, MiB | Comment |
| --- | ---: | ---: | --- |
| FluidVoice, model unloaded (after idle) | 177.6 | 202.6 | `vmmap`: Physical footprint 202.6M |
| FluidVoice, model in memory after dictation | 255.3 | 602.8 | up to 718 MiB footprint immediately after a long session; peak 723.8M |
| DeepVoice, launched, model not loaded | 72.2 | 16.2 | no Settings window, status icon only |
| DeepVoice, model loaded and recognition performed | 340.2 | 58.8 | RSS grows because of the 225 MB GigaAM weights |
| DeepVoice, 15 s of idle after dictation (test timeout) | 123.4 | 58.2 | weights unloaded; RSS −216.8 MiB |

### Why the numbers cannot be compared using a single column

FluidVoice runs the Parakeet model on the Neural Engine; about **440–470 MiB** falls under `Owned physical footprint (unmapped) (neural)`. These pages are visible in `footprint` (hence 603–718 MiB) but are almost entirely absent from RSS (255 MiB).

With DeepVoice, the ONNX Runtime weights are **clean file-backed pages** (`vmmap`: mapped file). They are included in RSS (340 MiB) but **not** in footprint (58.8 MiB). Therefore, by "Activity Monitor memory", DeepVoice looks 10 times lighter, while by RSS it is heavier than FluidVoice with the model loaded. The correct conclusion:

- at idle without a model, DeepVoice is noticeably lighter: **72 vs 178 MiB RSS**, **16 vs 203 MiB footprint**;
- with the model loaded, RSS is **340 MiB DeepVoice vs 255 MiB FluidVoice**; footprint is **59 MiB DeepVoice vs 603–718 MiB FluidVoice**. FluidVoice's total pressure on RAM is higher because of the neural pages;
- after idle, DeepVoice releases **≈217 MiB of RSS** (weights and working buffers). About 123 MiB RSS / 58 MiB footprint remains: this is no longer weights, but the ONNX Runtime/allocator environment, which is reused by the next launch. The app's unload threshold is 30 minutes by default; the test used `DEEPVOICE_IDLE_TEST_SECS=15`. After unloading, the next dictation loads the model again (0.3–0.6 s on this Mac, based on load measurements in the test process).

### Disk and model

| | DeepVoice | FluidVoice (currently selected model) |
| --- | ---: | ---: |
| Model on disk | 225 MB GigaAM v3 E2E RNN-T INT8 original files + 215 MB ONNX Runtime cache after first launch (≈420 MiB total) | 461 MiB (Parakeet TDT 0.6B v3 CoreML) |
| Other content in the models folder | — | Pico 154 MiB, Silero VAD 1 MiB (not used by the current model) |
| Path | `~/.deepvoice/models/` | `~/Library/Application Support/FluidAudio/Models/` |

## What was not measured

- Peak consumption during long continuous dictation (in DeepVoice, the audio buffer and decoder window grow in a bounded way; in FluidVoice, the 723.8 MiB peak was recorded after the previous session).
- Power consumption and CPU load at idle (both processes at ~0% idle).
- The Linux version is not included in the table: comparing it with FluidVoice on Mac would be incorrect. On the VM, the Linux build was run for functional verification.

Raw snapshots: `artifacts/memory/` (`deepvoice-*.txt`, `fluidvoice-*.txt`, `fluidvoice-before.txt`).
