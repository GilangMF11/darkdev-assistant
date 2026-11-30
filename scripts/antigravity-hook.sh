#!/usr/bin/env bash
# Antigravity lifecycle hook -> Darkdev local server (127.0.0.1:49152).
# Thin wrapper kept for backward compatibility; the implementation lives in
# antigravity-hook.mjs so hook payloads (stdin JSON) can be parsed safely.
#
# Pemakaian:
#   ./scripts/antigravity-hook.sh working
#   ./scripts/antigravity-hook.sh idle
#   ./scripts/antigravity-hook.sh activity "Mengedit main.ts"
#   ./scripts/antigravity-hook.sh attention "Menunggu persetujuan"
#   ./scripts/antigravity-hook.sh result success "Semua test hijau"
#   ./scripts/antigravity-hook.sh say "Kode selesai diperbarui!"
#   ./scripts/antigravity-hook.sh notify "Menunggu persetujuan..."
#   ./scripts/antigravity-hook.sh tool        # PreToolUse (stdin JSON)
#   ./scripts/antigravity-hook.sh tool-done   # PostToolUse (stdin JSON)
#   ./scripts/antigravity-hook.sh stop        # Stop (stdin JSON)

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec node "${SCRIPT_DIR}/antigravity-hook.mjs" "$@"
