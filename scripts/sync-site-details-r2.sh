#!/usr/bin/env bash
# Upload site/dist/data/p/*.json to R2 (forklore-data.skyguy.dev/p/{id}.json).
#
# Uses wrangler + CLOUDFLARE_API_TOKEN (same secret as other deploy jobs).
# Set SKIP_EXISTING=0 to force re-upload. Install wrangler globally in CI so each
# object upload does not spawn npx.
#
# Usage: scripts/sync-site-details-r2.sh site/dist/data/p
set -euo pipefail

dir="${1:-site/dist/data/p}"
[ -d "$dir" ] || { echo "missing $dir" >&2; exit 1; }
: "${CLOUDFLARE_API_TOKEN:?CLOUDFLARE_API_TOKEN required}"
: "${CLOUDFLARE_ACCOUNT_ID:?CLOUDFLARE_ACCOUNT_ID required}"

export CLOUDFLARE_API_TOKEN CLOUDFLARE_ACCOUNT_ID

wrangler_put() {
  if command -v wrangler >/dev/null 2>&1; then
    wrangler r2 object put "$@"
  else
    npx -y wrangler@latest r2 object put "$@"
  fi
}

export -f wrangler_put

upload_one() {
  local f="$1"
  local key="p/$(basename "$f")"
  local url="https://forklore-data.skyguy.dev/$key"
  if [ "${SKIP_EXISTING:-1}" = "1" ] && curl -sf -o /dev/null -I "$url"; then
    return 0
  fi
  wrangler_put "forklore/$key" \
    --file "$f" \
    --remote \
    --content-type application/json \
    --cache-control "public, max-age=300" \
    >/dev/null
  echo "→ $key"
}

export -f upload_one

workers="${R2_UPLOAD_WORKERS:-12}"
count=$(find "$dir" -name '*.json' | wc -l)
echo "uploading $count project JSON files to r2://forklore/p/ ($workers workers, skip_existing=${SKIP_EXISTING:-1})"
find "$dir" -name '*.json' -print0 | xargs -0 -P "$workers" -I{} bash -c 'upload_one "$1"' _ {}
echo "done"