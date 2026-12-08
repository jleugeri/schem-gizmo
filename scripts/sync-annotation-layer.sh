#!/usr/bin/env bash
# Vendor the annotation overlay renderer from the gizmos repo (the section of
# web/gizmo-host.js between the `>>> gizmo-annotations` / `<<< gizmo-annotations` markers),
# so the schem editor draws annotations exactly like exported gizmos.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="${1:-$ROOT/../gizmos/web/gizmo-host.js}"
OUT="$ROOT/web/annotation-layer.js"
{
  echo "// Vendored from gizmos/web/gizmo-host.js by scripts/sync-annotation-layer.sh; do not edit here."
  sed -n '/^\/\/ >>> gizmo-annotations/,/^\/\/ <<< gizmo-annotations/p' "$SRC"
} > "$OUT"
grep -q 'createAnnotationLayer' "$OUT" || { echo "no annotation section found in $SRC" >&2; exit 1; }
echo "wrote $OUT ($(wc -l < "$OUT") lines)"
