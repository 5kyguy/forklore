#!/usr/bin/env bash
# Upload site/dist/data/p/*.json to R2 (forklore-data.skyguy.dev/p/{id}.json).
#
# Uses wrangler + CLOUDFLARE_API_TOKEN (same secret as other deploy jobs).
#
# Usage: scripts/sync-site-details-r2.sh site/dist/data/p
set -euo pipefail

dir="${1:-site/dist/data/p}"
[ -d "$dir" ] || { echo "missing $dir" >&2; exit 1; }
: "${CLOUDFLARE_API_TOKEN:?CLOUDFLARE_API_TOKEN required}"
: "${CLOUDFLARE_ACCOUNT_ID:?CLOUDFLARE_ACCOUNT_ID required}"

export CLOUDFLARE_API_TOKEN CLOUDFLARE_ACCOUNT_ID
WRANGLER=(npx -y wrangler@latest)

upload_one() {
  local f="$1"
  local key="p/$(basename "$f")"
  "${WRANGLER[@]}" r2 object put "forklore/$key" \
    --file "$f" \
    --remote \
    --content-type application/json \
    --cache-control "public, max-age=300" \
    >/dev/null
  echo "→ $key"
}

export -f upload_one
export CLOUDFLARE_API_TOKEN CLOUDFLARE_ACCOUNT_ID
export WRANGLER

count=$(find "$dir" -name '*.json' | wc -l)
echo "uploading $count project JSON files to r2://forklore/p/ (6 workers)"
find "$dir" -name '*.json' -print0 | xargs -0 -P 6 -I{} bash -c 'upload_one "$1"' _ {}
echo "done"