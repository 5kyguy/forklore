#!/usr/bin/env bash
# Upload site/dist/data/p/*.json to R2 (forklore-data.skyguy.dev/p/{id}.json).
#
# Uses the S3-compatible API with credentials derived from CLOUDFLARE_API_TOKEN
# (Access Key ID = token id from /user/tokens/verify; Secret = SHA-256 of value).
#
# Requires: CLOUDFLARE_API_TOKEN, CLOUDFLARE_ACCOUNT_ID, aws CLI, site/dist/data/p/
set -euo pipefail

dir="${1:-site/dist/data/p}"
[ -d "$dir" ] || { echo "missing $dir — run forklore build --site site/dist first" >&2; exit 1; }

: "${CLOUDFLARE_API_TOKEN:?CLOUDFLARE_API_TOKEN required}"
: "${CLOUDFLARE_ACCOUNT_ID:?CLOUDFLARE_ACCOUNT_ID required}"

if ! command -v aws >/dev/null; then
  echo "aws CLI required for bulk R2 sync (pacman -S aws-cli)" >&2
  exit 1
fi

token_id=$(curl -fsS -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
  https://api.cloudflare.com/client/v4/user/tokens/verify \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["id"])')
secret_key=$(printf '%s' "$CLOUDFLARE_API_TOKEN" | sha256sum | awk '{print $1}')

export AWS_ACCESS_KEY_ID=$token_id
export AWS_SECRET_ACCESS_KEY=$secret_key
export AWS_DEFAULT_REGION=auto

endpoint="https://${CLOUDFLARE_ACCOUNT_ID}.r2.cloudflarestorage.com"
echo "syncing $(find "$dir" -name '*.json' | wc -l) project JSON files → r2://forklore/p/"
aws s3 sync "$dir" "s3://forklore/p" \
  --endpoint-url "$endpoint" \
  --cache-control "public, max-age=300" \
  --content-type application/json \
  --only-show-errors