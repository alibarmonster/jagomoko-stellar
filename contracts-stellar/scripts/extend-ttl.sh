#!/usr/bin/env bash
# Extends every jagomoko contract instance and every uploaded wasm to the testnet maximum TTL.
# Re-run it any time (at least every ~170 days).   Usage: scripts/extend-ttl.sh testnet
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
ensure_key "$ADMIN_KEY"

# Extending is idempotent, so retry on the occasional testnet submission timeout.
retry() { local i; for i in 1 2 3 4; do "$@" && return 0; sleep 3; done; return 1; }

# Not ours to extend: the real Reflector oracle and the native XLM SAC.
for name in $(jq -r '.contracts | keys[] | select(. != "XLM" and . != "Reflector")' "$DEPLOY_FILE"); do
  id=$(cid "$name")
  new=$(retry "$STELLAR" contract extend --id "$id" --durability persistent \
    --ledgers-to-extend "$TTL_LEDGERS" --ttl-ledger-only --source "$ADMIN_KEY" --network testnet)
  echo "instance $name $id -> live until ledger $new"
done
for name in $(jq -r '.wasmHashes | keys[]' "$DEPLOY_FILE"); do
  h=$(jq -er ".wasmHashes.\"$name\"" "$DEPLOY_FILE")
  new=$(retry "$STELLAR" contract extend --wasm-hash "$h" --durability persistent \
    --ledgers-to-extend "$TTL_LEDGERS" --ttl-ledger-only --source "$ADMIN_KEY" --network testnet)
  echo "wasm $name $h -> live until ledger $new"
done
