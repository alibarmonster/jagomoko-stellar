#!/usr/bin/env bash
# Extends the jagomoko testnet deployment's ledger entries to the network's maximum TTL
# (TTL_LEDGERS, about 180 days): every contract instance, every uploaded wasm, and the persistent
# storage entries (role grants, creators and their handle/owner indexes, buckets, characters, jury
# pool slots and cases, quests, battles, proposals, bounties, clips, balances, ...).
#
# The contracts only extend a persistent entry (to ~30 days) when it is read or written, so seeded
# data nobody touches would otherwise be archived about 30 days after its last use.
#
# How the persistent keys are found: they are built from the storage key enums in
# contracts/*/src (DataKey, common::roles, common::resolver) and probed with getLedgerEntries.
#   - numbered entities (Creator, Profile, Quest, Battle, Proposal, Bounty, Clip, Case, PoolAt) are
#     probed from id 1 (slot 0) in windows of 50 until a window holds none;
#   - per-entity keys (buckets, handle index, resolutions, clip lists, ...) follow from those ids;
#   - per-address keys are tried for every known address: the deployer, the deployment's contracts,
#     the CLI identities named seed-*, every address in the committed indexer snapshot,
#     EXTRA_ADDRESSES (space separated), and every address found inside an entry already probed
#     (repeated until no new address turns up).
# Only entries that exist are extended, so a missing key costs nothing.
#
# Idempotent and resumable: an entry whose TTL is already within TTL_SLACK ledgers (default about a
# day) of the maximum is skipped, so a re-run after a failure only extends what is left. Re-run it
# any time; it must run again before ~170 days have passed.
#
# Usage: scripts/extend-ttl.sh testnet
#   DRY_RUN=1      probe and report only, send nothing
#   TTL_BATCH=25   storage keys per extend transaction
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
ensure_key "$ADMIN_KEY"
ADMIN=$(addr "$ADMIN_KEY")

TTL_SLACK="${TTL_SLACK:-17280}"
TTL_BATCH="${TTL_BATCH:-25}"
SNAPSHOT="$ROOT/../indexer-stellar/snapshot/snapshot.sql.gz"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
: >"$WORK/cand"; : >"$WORK/seen"; : >"$WORK/found"; : >"$WORK/addrs"

# Extending is idempotent, so retry on the occasional testnet submission timeout.
retry() { local i; for i in 1 2 3 4; do "$@" && return 0; sleep 3; done; return 1; }
rpc() { curl -sf --retry 3 "$RPC_URL" -H 'content-type: application/json' -d @-; }

LATEST=$(echo '{"jsonrpc":"2.0","id":1,"method":"getLatestLedger"}' | rpc | jq -er .result.sequence)
SKIP_ABOVE=$((LATEST + TTL_LEDGERS - TTL_SLACK))
echo "latest ledger $LATEST, target live-until ~$((LATEST + TTL_LEDGERS)), skipping entries already above $SKIP_ABOVE"

REG=$(cid CreatorRegistry); CHR=$(cid Character); VAULT=$(cid SplitVault); JURY=$(cid Jury)
QUEST=$(cid QuestEscrow); BATTLE=$(cid PredictionBattle); TREASURY=$(cid CommunityTreasury)
CLIPS=$(cid ClipBoard); USDC=$(cid MockUSDC); FAUCET=$(cid PracticeFaucet); YIELD=$(cid MockYieldVault)
LST=$(cid MockLstLeg); POOL=$(cid PoolVault); XLM=$(cid XLM)

# ---- ScVal JSON for storage keys: key Variant [field ...]
u64() { printf '{"u64":"%s"}' "$1"; }
u32() { printf '{"u32":%s}' "$1"; }
ad() { printf '{"address":"%s"}' "$1"; }
sy() { printf '{"symbol":"%s"}' "$1"; }
key() {
  local out="{\"vec\":[$(sy "$1")" f
  shift
  for f in "$@"; do out+=",$f"; done
  printf '%s]}' "$out"
}

# Candidates are lines "<kind>\t<contract id or wasm hash>\t<ScVal JSON key>", kind data|instance|wasm.
data() { printf 'data\t%s\t%s\n' "$1" "$2" >>"$WORK/cand"; }

# probe: looks up every new candidate with getLedgerEntries (200 per request) and appends the ones
# that exist to $WORK/found as "<kind>\t<id>\t<key>\t<ledger key b64>\t<live until>\t<entry b64>".
probe() {
  sort -u "$WORK/cand" | comm -23 - "$WORK/seen" >"$WORK/todo"
  : >"$WORK/cand"
  [ -s "$WORK/todo" ] || return 0
  sort -u "$WORK/seen" "$WORK/todo" -o "$WORK/seen"
  awk -F'\t' '{
    if ($1 == "wasm") printf "{\"contract_code\":{\"hash\":\"%s\"}}\n", $2;
    else if ($1 == "instance") printf "{\"contract_data\":{\"contract\":\"%s\",\"key\":\"ledger_key_contract_instance\",\"durability\":\"persistent\"}}\n", $2;
    else printf "{\"contract_data\":{\"contract\":\"%s\",\"key\":%s,\"durability\":\"persistent\"}}\n", $2, $3;
  }' "$WORK/todo" | tr '\n' '\0' | xargs -0 -n 400 "$STELLAR" xdr encode --type LedgerKey >"$WORK/todo.b64"
  [ "$(wc -l <"$WORK/todo")" -eq "$(wc -l <"$WORK/todo.b64")" ] || { echo "key encoding mismatch" >&2; exit 1; }
  paste "$WORK/todo" "$WORK/todo.b64" >"$WORK/todo.k"
  rm -f "$WORK"/chunk.*
  split -l 200 "$WORK/todo.k" "$WORK/chunk."
  local c
  for c in "$WORK"/chunk.*; do
    cut -f4 "$c" | jq -Rsc '{jsonrpc:"2.0",id:1,method:"getLedgerEntries",params:{keys:(split("\n")|map(select(.!="")))}}' \
      | rpc >"$WORK/resp.json"
    jq -e '.result' "$WORK/resp.json" >/dev/null || { echo "getLedgerEntries failed: $(head -c 300 "$WORK/resp.json")" >&2; exit 1; }
    jq -r '.result.entries // [] | .[] | [.key, (.liveUntilLedgerSeq|tostring), .xdr] | @tsv' "$WORK/resp.json" >"$WORK/resp"
    awk -F'\t' 'NR==FNR { live[$1] = $2; x[$1] = $3; next }
      ($4 in live) { print $1 "\t" $2 "\t" $3 "\t" $4 "\t" live[$4] "\t" x[$4] }' "$WORK/resp" "$c" >>"$WORK/found"
  done
}

# found_ids <contract> <Variant>: the numeric id of every probed entry of that variant.
found_ids() {
  awk -F'\t' -v c="$1" -v v="{\"symbol\":\"$2\"}," '$1 == "data" && $2 == c && index($3, v) { print $3 }' "$WORK/found" \
    | sed -E 's/.*"u(64|32)":"?([0-9]+)"?.*/\2/' | sort -n -u
}

# probe_numbered <contract> <Variant> <u64|u32> <first id>: ids upwards until a window of 50 is empty.
probe_numbered() {
  local c="$1" v="$2" t="$3" from="$4" before after i
  while :; do
    before=$(found_ids "$c" "$v" | wc -l)
    for ((i = from; i < from + 50; i++)); do data "$c" "$(key "$v" "$("$t" "$i")")"; done
    probe
    after=$(found_ids "$c" "$v" | wc -l)
    [ "$after" -gt "$before" ] || break
    from=$((from + 50))
  done
}

# decode_found [contract [Variant]]: JSON (LedgerEntryData) of the storage entries found so far,
# optionally only one contract's, or only one variant's.
decode_found() {
  local v=""
  [ -z "${2:-}" ] || v="{\"symbol\":\"$2\"},"
  awk -F'\t' -v c="${1:-}" -v v="$v" \
    '$1 == "data" && (c == "" || $2 == c) && (v == "" || index($3, v)) { print $6 }' "$WORK/found" \
    | xargs -r -n 200 "$STELLAR" xdr decode --type LedgerEntryData --input single-base64 --output json
}

echo "== instances and wasm"
for name in $(jq -r '.contracts | keys[] | select(. != "XLM" and . != "Reflector")' "$DEPLOY_FILE"); do
  printf 'instance\t%s\t-\n' "$(cid "$name")" >>"$WORK/cand"
done
for h in $(jq -r '.wasmHashes[]' "$DEPLOY_FILE"); do printf 'wasm\t%s\t-\n' "$h" >>"$WORK/cand"; done
probe

echo "== numbered entities"
probe_numbered "$REG" Creator u64 1
probe_numbered "$CHR" Profile u64 1
probe_numbered "$QUEST" Quest u64 1
probe_numbered "$BATTLE" Battle u64 1
probe_numbered "$TREASURY" Proposal u64 1
probe_numbered "$CLIPS" Bounty u64 1
probe_numbered "$CLIPS" Clip u64 1
probe_numbered "$JURY" Case u64 1
probe_numbered "$JURY" PoolAt u32 0

CREATORS=$(found_ids "$REG" Creator); QUESTS=$(found_ids "$QUEST" Quest); BATTLES=$(found_ids "$BATTLE" Battle)
PROPOSALS=$(found_ids "$TREASURY" Proposal); BOUNTIES=$(found_ids "$CLIPS" Bounty); CASES=$(found_ids "$JURY" Case)
echo "creators $(echo $CREATORS) | quests $(echo $QUESTS) | battles $(echo $BATTLES) | proposals $(echo $PROPOSALS) | bounties $(echo $BOUNTIES) | cases $(echo $CASES)"

echo "== per-entity keys"
for c in $CREATORS; do
  data "$VAULT" "$(key Bal "$(u64 "$c")" "$(ad "$USDC")")"
  data "$VAULT" "$(key Bal "$(u64 "$c")" "$(ad "$XLM")")"
  data "$VAULT" "$(key TShares "$(u64 "$c")")"
  data "$VAULT" "$(key Target "$(u64 "$c")")"
done
# Handle(sha256(handle bytes)) for every creator's handle
decode_found "$REG" Creator \
  | jq -r '.contract_data.val.map[] | select(.key.symbol == "handle") | .val.string' \
  | while IFS= read -r h; do
      data "$REG" "$(key Handle "{\"bytes\":\"$(printf '%s' "$h" | sha256sum | cut -d' ' -f1)\"}")"
    done
for q in $QUESTS; do data "$QUEST" "$(key ResolverRes "$(u64 "$q")")"; done
for b in $BATTLES; do data "$BATTLE" "$(key ResolverRes "$(u64 "$b")")"; done
for p in $PROPOSALS; do data "$CLIPS" "$(key Used "$(u64 "$p")")"; done
for b in $BOUNTIES; do data "$CLIPS" "$(key ClipsOf "$(u64 "$b")")"; done
for k in $CASES; do data "$JURY" "$(key Candidates "$(u64 "$k")")"; done
probe

# the XLM our own contracts hold (native SAC balances of contract addresses live in its storage)
for name in $(jq -r '.contracts | keys[] | select(. != "XLM" and . != "Reflector")' "$DEPLOY_FILE"); do
  data "$XLM" "$(key Balance "$(ad "$(cid "$name")")")"
done
probe

echo "== per-address keys"
{
  echo "$ADMIN"
  jq -r '.contracts[]' "$DEPLOY_FILE"
  for name in $("$STELLAR" keys ls 2>/dev/null | grep '^seed-' || true); do addr "$name"; done
  [ -f "$SNAPSHOT" ] && gzip -dc "$SNAPSHOT" | grep -oE '\b[GC][A-Z2-7]{55}\b' || true
  for a in ${EXTRA_ADDRESSES:-}; do echo "$a"; done
} | sort -u >"$WORK/new-addrs"
ROLES=(XP_GRANTER CLIENT TSPEND CSPEND minter CURATOR)
while [ -s "$WORK/new-addrs" ]; do
  echo "trying $(wc -l <"$WORK/new-addrs") new addresses"
  while read -r a; do
    A=$(ad "$a")
    for r in "${ROLES[@]}"; do
      for c in "$CHR" "$JURY" "$VAULT" "$USDC" "$POOL"; do data "$c" "$(key Role "$(sy "$r")" "$A")"; done
    done
    data "$REG" "$(key Owner "$A")"
    data "$CHR" "$(key CharacterOf "$A")"
    data "$JURY" "$(key PoolIndex "$A")"
    data "$USDC" "$(key Balance "$A")"
    data "$YIELD" "$(key Shares "$A")"
    data "$POOL" "$(key Shares "$A")"
    data "$FAUCET" "$(key LastClaim "$A")"
    for c in $CREATORS; do data "$REG" "$(key Moderator "$(u64 "$c")" "$A")"; done
    for q in $QUESTS; do data "$QUEST" "$(key Backed "$(u64 "$q")" "$A")"; data "$QUEST" "$(key Claimed "$(u64 "$q")" "$A")"; done
    for b in $BATTLES; do data "$BATTLE" "$(key Position "$(u64 "$b")" "$A")"; done
    for p in $PROPOSALS; do data "$TREASURY" "$(key Voted "$(u64 "$p")" "$A")"; done
    for b in $BOUNTIES; do data "$CLIPS" "$(key Submitted "$(u64 "$b")" "$A")"; data "$CLIPS" "$(key Voted "$(u64 "$b")" "$A")"; done
    for k in $CASES; do data "$JURY" "$(key IsJuror "$(u64 "$k")" "$A")"; data "$JURY" "$(key Vote "$(u64 "$k")" "$A")"; done
  done <"$WORK/new-addrs"
  sort -u "$WORK/addrs" "$WORK/new-addrs" -o "$WORK/addrs"
  probe
  # every address inside the entries found so far that has not been tried yet
  decode_found | jq -r '.. | .address? // empty' | sort -u | comm -23 - "$WORK/addrs" >"$WORK/new-addrs"
done

total=$(wc -l <"$WORK/found")
# already archived (TTL ran out): restored first, then extended with the rest
awk -F'\t' -v l="$LATEST" '$5 < l' "$WORK/found" >"$WORK/archived"
awk -F'\t' -v s="$SKIP_ABOVE" '$5 < s' "$WORK/found" >"$WORK/need"
echo "found $total entries ($(grep -c '^data' "$WORK/found") persistent storage entries), $(wc -l <"$WORK/need") below the target, $(wc -l <"$WORK/archived") archived"
awk -F'\t' '{ n[$1 " " $2]++ } END { for (k in n) print "  " k ": " n[k] }' "$WORK/found" | sort
if [ -n "${DRY_RUN:-}" ]; then echo "DRY_RUN: nothing sent"; exit 0; fi

echo "== extend"
while IFS=$'\t' read -r kind id k _ _ _; do
  case "$kind" in
    instance) retry "$STELLAR" contract restore --id "$id" --ledgers-to-extend "$TTL_LEDGERS" --source "$ADMIN_KEY" --network testnet >/dev/null ;;
    wasm) retry "$STELLAR" contract restore --wasm-hash "$id" --ledgers-to-extend "$TTL_LEDGERS" --source "$ADMIN_KEY" --network testnet >/dev/null ;;
    data) retry "$STELLAR" contract restore --id "$id" --key-xdr "$("$STELLAR" xdr encode --type ScVal "$k")" --durability persistent \
            --ledgers-to-extend "$TTL_LEDGERS" --source "$ADMIN_KEY" --network testnet >/dev/null ;;
  esac
  echo "restored $kind $id $k"
done <"$WORK/archived"
while IFS=$'\t' read -r kind id _ _ live _; do
  case "$kind" in
    instance) new=$(retry "$STELLAR" contract extend --id "$id" --durability persistent \
                --ledgers-to-extend "$TTL_LEDGERS" --ttl-ledger-only --source "$ADMIN_KEY" --network testnet)
              echo "instance $id: $live -> $new" ;;
    wasm) new=$(retry "$STELLAR" contract extend --wasm-hash "$id" --durability persistent \
            --ledgers-to-extend "$TTL_LEDGERS" --ttl-ledger-only --source "$ADMIN_KEY" --network testnet)
          echo "wasm $id: $live -> $new" ;;
  esac
done <"$WORK/need"
for c in $(awk -F'\t' '$1 == "data" { print $2 }' "$WORK/need" | sort -u); do
  awk -F'\t' -v c="$c" '$1 == "data" && $2 == c { print $3 }' "$WORK/need" | tr '\n' '\0' \
    | xargs -0 -n 400 "$STELLAR" xdr encode --type ScVal >"$WORK/keys.b64"
  rm -f "$WORK"/batch.*
  split -l "$TTL_BATCH" "$WORK/keys.b64" "$WORK/batch."
  for b in "$WORK"/batch.*; do
    args=()
    while read -r k; do args+=(--key-xdr "$k"); done <"$b"
    retry "$STELLAR" contract extend --id "$c" "${args[@]}" --durability persistent \
      --ledgers-to-extend "$TTL_LEDGERS" --source "$ADMIN_KEY" --network testnet >/dev/null
    echo "storage $c: extended $(wc -l <"$b") entries"
  done
done

echo "== verify"
LATEST=$(echo '{"jsonrpc":"2.0","id":1,"method":"getLatestLedger"}' | rpc | jq -er .result.sequence)
cut -f1-3 "$WORK/found" >"$WORK/cand"
: >"$WORK/seen"; mv "$WORK/found" "$WORK/found.before"; : >"$WORK/found"
probe
min=$(cut -f5 "$WORK/found" | sort -n | head -1)
max=$(cut -f5 "$WORK/found" | sort -n | tail -1)
low=$(awk -F'\t' -v s="$((LATEST + TTL_LEDGERS - TTL_SLACK))" '$5 < s' "$WORK/found" | wc -l)
echo "latest ledger $LATEST: $(wc -l <"$WORK/found") entries live until ledger $min..$max ($low below target)"
[ "$low" -eq 0 ] || { echo "some entries were not extended; re-run to retry them" >&2; exit 1; }
