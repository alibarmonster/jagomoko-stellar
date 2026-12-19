# Shared helpers for deploy.sh / seed.sh / extend-ttl.sh (sourced, not executed).
# Testnet only. Secret keys live in the Stellar CLI keystore (~/.config/stellar), never in the repo.
NETWORK="${1:-testnet}"
if [ "$NETWORK" != "testnet" ]; then echo "only 'testnet' is supported" >&2; exit 1; fi

STELLAR="${STELLAR:-$(command -v stellar || echo "$HOME/.local/bin/stellar")}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DEPLOY_FILE="$ROOT/deployments/testnet.json"
RPC_URL="https://soroban-testnet.stellar.org"
PASSPHRASE="Test SDF Network ; September 2015"
EXPLORER="https://stellar.expert/explorer/testnet"
ADMIN_KEY="${ADMIN_KEY:-jago-deployer}"
# Network max entry TTL is 3_110_400 ledgers (about 180 days); extend_to must be at most max-1.
TTL_LEDGERS="${TTL_LEDGERS:-3110399}"
export STELLAR_NETWORK=testnet
export STELLAR_RPC_URL="$RPC_URL"
export STELLAR_NETWORK_PASSPHRASE="$PASSPHRASE"

command -v jq >/dev/null || { echo "jq is required" >&2; exit 1; }

# addr <key>: public address of a CLI identity.
addr() { "$STELLAR" keys address "$1"; }

# ensure_key <name>: create + friendbot-fund an identity if it does not exist yet.
ensure_key() {
  if ! "$STELLAR" keys address "$1" >/dev/null 2>&1; then
    "$STELLAR" keys generate "$1" --network testnet --fund >/dev/null
  fi
}

# cid <Name>: contract id from deployments/testnet.json.
cid() { jq -er ".contracts.\"$1\"" "$DEPLOY_FILE"; }

# inv <source> <contract> <fn> [args...]: invoke and print the result (sends when it writes).
inv() {
  local src="$1" id="$2"; shift 2
  "$STELLAR" contract invoke --id "$id" --source "$src" --network testnet -- "$@"
}

# view <contract> <fn> [args...]: read-only call as the admin key.
view() {
  local id="$1"; shift
  "$STELLAR" contract invoke --id "$id" --source "$ADMIN_KEY" --network testnet --send=no -- "$@" 2>/dev/null
}
