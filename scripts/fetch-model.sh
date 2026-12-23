#!/bin/bash
set -euo pipefail

# GigaAM v3 E2E RNN-T (INT8), exported and quantized for gigastt-core.
# Model weights: MIT. Upstream: https://huggingface.co/ai-sage/GigaAM-v3
RELEASE="https://github.com/ekhodzitsky/gigastt/releases/download/models-v3-2026-06-22"
DEST="${DEEPVOICE_MODEL_DIR:-$HOME/.deepvoice/models/gigaam-v3-e2e-rnnt}"
mkdir -p "$DEST"

FILES=(
  "v3_e2e_rnnt_encoder_int8.onnx"
  "v3_e2e_rnnt_decoder.onnx"
  "v3_e2e_rnnt_joint.onnx"
  "v3_e2e_rnnt_vocab.txt"
)

for file in "${FILES[@]}"; do
  if [ -s "$DEST/$file" ]; then
    echo "already downloaded: $file"
    continue
  fi
  echo "downloading: $file"
  curl -fL --retry 5 --retry-all-errors --continue-at - \
    "$RELEASE/$file" -o "$DEST/$file.part"
  mv "$DEST/$file.part" "$DEST/$file"
done

# Pin the exact revision used by gigastt-core 2.22.0.
echo "verifying SHA-256..."
(
  cd "$DEST"
  shasum -a 256 -c <<'SUMS'
cf51b300af47cea099e17c806f8fecce2c46e9e8deb4709ec203f8970a067389  v3_e2e_rnnt_encoder_int8.onnx
7b0a16d67fd2cb37061decc93c69e364a9ab27afee3c57495d55b1c974cf7231  v3_e2e_rnnt_decoder.onnx
602ff7017a93311aad34df1437c8d7f49911353c13d6eae7a6ee7b041339465c  v3_e2e_rnnt_joint.onnx
39abae20e692998290c574e606f11a9edef2902a1995463fcff63d1490cf22b7  v3_e2e_rnnt_vocab.txt
SUMS
)
echo "GigaAM model is ready at: $DEST"
