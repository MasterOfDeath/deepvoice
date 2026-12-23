#!/bin/bash
# Snapshot one process using the same two metrics as docs/COMPARISON.md:
#   * RSS        — resident set size from `ps` (libc/allocator view)
#   * footprint  — total column from `footprint -w` (dirty + clean + reclaimable;
#                  this is what Activity Monitor shows for VM-backed model weights)
#   * dirty      — physical footprint without clean/reclaimable pages
# Usage: scripts/measure-memory.sh <pid|process-name> [label]
set -euo pipefail
target="${1:?usage: measure-memory.sh <pid|process-name> [label]}"
label="${2:-$target}"
if [[ "$target" =~ ^[0-9]+$ ]]; then pid="$target"; else pid="$(pgrep -x "$target" | head -1)"; fi
[ -n "$pid" ] || { echo "process not found: $target" >&2; exit 1; }

rss_bytes=$(( $(ps -p "$pid" -o rss= | tr -d ' ') * 1024 ))
wide_bytes=$(footprint -w -f bytes "$pid" 2>/dev/null | awk '$NF=="TOTAL"{print $1; exit}')
dirty_bytes=$(footprint -f bytes "$pid" 2>/dev/null | awk '/phys_footprint:/{print $2; exit}')
cpu=$(ps -p "$pid" -o %cpu= | tr -d ' ')
ts=$(date '+%Y-%m-%d %H:%M:%S %Z')
printf '%-28s pid=%-7s RSS=%6.1f MiB  footprint=%6.1f MiB  dirty=%6.1f MiB  CPU=%5s%%  %s\n' \
  "$label" "$pid" "$(awk -v b="$rss_bytes" 'BEGIN{print b/1048576}')" \
  "$(awk -v b="$wide_bytes" 'BEGIN{print b/1048576}')" \
  "$(awk -v b="$dirty_bytes" 'BEGIN{print b/1048576}')" "$cpu" "$ts"
