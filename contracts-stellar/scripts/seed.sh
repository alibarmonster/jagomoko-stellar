#!/usr/bin/env bash
# Seeds the testnet deployment in deployments/testnet.json with demo data: two creators, viewers
# with characters, tips (USDC + XLM), an open quest, an open battle, a clip bounty, 12 level-5
# Judges in the jury pool, and one quest dispute (resource usage is printed).
# Throwaway identities live in the Stellar CLI keystore and are friendbot-funded.
# Usage: scripts/seed.sh testnet
#
# Re-running: seeding is meant to run ONCE per deployment. Only these steps are safe to repeat:
# identity creation, creator registration (a handle that already exists is skipped) and character
# minting (skipped when the account already has one). Everything after that (faucet claims, tips,
# quest, battle, bounty, judge XP/enlist, dispute probes) is NOT safe to repeat: the faucet has a
# 1 hour cooldown, judges would be enlisted twice, and quests/battles/bounties would be duplicated.
# If the script fails after the creator/character steps, run a fresh scripts/deploy.sh testnet and
# seed again from scratch. Ids of created quests and battles are read from the invoke results.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
[ -f "$DEPLOY_FILE" ] || { echo "run deploy.sh first" >&2; exit 1; }
ensure_key "$ADMIN_KEY"
ADMIN=$(addr "$ADMIN_KEY")

REG=$(cid CreatorRegistry); CHR=$(cid Character); VAULT=$(cid SplitVault); JURY=$(cid Jury)
QUEST=$(cid QuestEscrow); BATTLE=$(cid PredictionBattle); CLIPS=$(cid ClipBoard)
USDC=$(cid MockUSDC); FAUCET=$(cid PracticeFaucet); XLM=$(cid XLM)
SIM_DIR="${SIM_DIR:-$(mktemp -d)}"
USD=1000000
STROOPS=10000000

now() { date +%s; }
log() { echo "== $*"; }
s() { printf '"%s"' "$1"; }   # JSON string for String args
mk() { for k in "$@"; do ensure_key "$k"; done; }

# role numbers: Knight 0, Seer 1, Judge 2, Bard 3. XpKind: Tip = 4.
mint_char() {
  [ "$(view "$CHR" has_character --player "$(addr "$1")")" = true ] && return 0
  inv "$1" "$CHR" mint --player "$(addr "$1")" --role "$2" --name "$(s "$3")" >/dev/null
}
claim()     { inv "$1" "$FAUCET" claim --to "$(addr "$1")" >/dev/null; }
tip_usdc()  { inv "$1" "$VAULT" deposit --from "$(addr "$1")" --creator_id "$2" --amount "$3" --memo "$(s "$4")" >/dev/null; }

log "identities"
CREATORS=(neonblade pixelpriya)
VIEWERS=(viewer-knight viewer-seer viewer-judge viewer-bard)
JUDGES=(); for i in $(seq 1 12); do JUDGES+=("juror-$i"); done
mk "${CREATORS[@]/#/seed-}" "${VIEWERS[@]/#/seed-}" "${JUDGES[@]/#/seed-}"

log "creators (split 90/5/5)"
SPLIT='{"creator_bps":9000,"treasury_bps":500,"community_bps":500}'
for h in "${CREATORS[@]}"; do
  [ "$(view "$REG" id_of_handle --handle "$(s "$h")" 2>/dev/null | tr -d '"')" -gt 0 ] 2>/dev/null && { echo "creator $h exists, skipping"; continue; }
  inv "seed-$h" "$REG" register --owner "$(addr "seed-$h")" --handle "$(s "$h")" --split "$SPLIT" >/dev/null
done
NEON=$(view "$REG" id_of_handle --handle '"neonblade"' | tr -d '"')
PIXEL=$(view "$REG" id_of_handle --handle '"pixelpriya"' | tr -d '"')
echo "neonblade=$NEON pixelpriya=$PIXEL"

log "viewers: characters (all four roles), faucet, USDC tips, one XLM tip"
roles=(0 1 2 3); names=(Aria Bex Cato Dune)
for i in 0 1 2 3; do
  v="seed-${VIEWERS[$i]}"
  mint_char "$v" "${roles[$i]}" "${names[$i]}"
  claim "$v"
done
tip_usdc seed-viewer-knight "$NEON" $((10*USD)) "gm neon"
tip_usdc seed-viewer-seer   "$NEON" $((5*USD))  "love the stream"
tip_usdc seed-viewer-judge  "$PIXEL" $((8*USD)) "pixel power"
tip_usdc seed-viewer-bard   "$PIXEL" $((3*USD)) "nice art"
# 20 XLM (about 2 USD at the oracle price)
inv seed-viewer-bard "$VAULT" tip_xlm --from "$(addr seed-viewer-bard)" --creator_id "$NEON" \
  --amount $((20*STROOPS)) --memo '"xlm tip"' >/dev/null

log "creators claim faucet USDC (bounty reward)"
claim seed-neonblade; claim seed-pixelpriya

log "open quest with backers"
T=$(now)
OPEN_QUEST=$(inv seed-neonblade "$QUEST" create_quest --caller "$(addr seed-neonblade)" --creator_id "$NEON" \
  --title '"Hit Diamond rank this week"' --goal_deadline $((T+7*86400)) | tr -d '"')
echo "quest $OPEN_QUEST"
inv seed-viewer-knight "$QUEST" back --backer "$(addr seed-viewer-knight)" --quest_id "$OPEN_QUEST" --amount $((20*USD)) >/dev/null
inv seed-viewer-seer   "$QUEST" back --backer "$(addr seed-viewer-seer)"   --quest_id "$OPEN_QUEST" --amount $((15*USD)) >/dev/null

log "open battle with players"
T=$(now)
OPEN_BATTLE=$(inv seed-pixelpriya "$BATTLE" create_battle --caller "$(addr seed-pixelpriya)" --creator_id "$PIXEL" \
  --question '"Does the speedrun finish under 30 minutes?"' --side_a '"Yes"' --side_b '"No"' \
  --close_time $((T+7*86400)) --points_mode false | tr -d '"')
echo "battle $OPEN_BATTLE"
inv seed-viewer-knight "$BATTLE" join --player "$(addr seed-viewer-knight)" --battle_id "$OPEN_BATTLE" --side 0 --amount $((10*USD)) >/dev/null
inv seed-viewer-bard   "$BATTLE" join --player "$(addr seed-viewer-bard)"   --battle_id "$OPEN_BATTLE" --side 1 --amount $((10*USD)) >/dev/null

log "clip bounty"
T=$(now)
inv seed-neonblade "$CLIPS" create_bounty --caller "$(addr seed-neonblade)" --creator_id "$NEON" \
  --title '"Best clutch of the week"' --reward $((50*USD)) --submit_end $((T+3*86400)) --vote_end $((T+6*86400)) \
  | sed 's/^/bounty /' 

log "12 Judges: character, admin XP (1600 = level 5), enlist"
enlist_judge() {
  local j="seed-${JUDGES[$1]}"
  mint_char "$j" 2 "Judge $(($1+1))"
  inv "$ADMIN_KEY" "$CHR" grant_xp --caller "$ADMIN" --player "$(addr "$j")" --amount 1600 --kind 4 >/dev/null
  inv "$j" "$JURY" enlist --juror "$(addr "$j")" >/dev/null
}
for i in 0 1 2 3 4 5; do enlist_judge "$i"; done
echo "pool_size=$(view "$JURY" pool_size) level_of(juror-1)=$(view "$CHR" level_of --player "$(addr seed-juror-1)")"

# simulate <source> <contract> <fn> [args]: simulateTransaction over RPC, saved to $SIM_OUT.
simulate() {
  local src="$1" id="$2"; shift 2
  local xdr
  xdr=$("$STELLAR" contract invoke --id "$id" --source "$src" --network testnet --build-only -- "$@")
  curl -s "$RPC_URL" -H 'content-type: application/json' \
    -d "$(jq -nc --arg x "$xdr" '{jsonrpc:"2.0",id:1,method:"simulateTransaction",params:{transaction:$x}}')" > "$SIM_OUT"
}
# resources <sim.json>: CPU instructions and footprint entries the simulation asked for.
resources() {
  jq -r '.result.transactionData' "$1" \
    | "$STELLAR" xdr decode --type SorobanTransactionData --input single-base64 --output json \
    | jq -c '{instructions: .resources.instructions,
              read_only_entries: (.resources.footprint.read_only|length),
              read_write_entries: (.resources.footprint.read_write|length)}'
}
new_quest() { # title -> quest id
  local T; T=$(now)
  inv seed-neonblade "$QUEST" create_quest --caller "$(addr seed-neonblade)" --creator_id "$NEON" \
    --title "\"$1\"" --goal_deadline $((T+86400)) | tr -d '"'
}
proposed_quest() { # title -> quest id, backed by two viewers and with a success proposal
  local q; q=$(new_quest "$1")
  inv seed-viewer-knight "$QUEST" back --backer "$(addr seed-viewer-knight)" --quest_id "$q" --amount $((10*USD)) >/dev/null
  inv seed-viewer-seer   "$QUEST" back --backer "$(addr seed-viewer-seer)"   --quest_id "$q" --amount $((10*USD)) >/dev/null
  inv seed-neonblade "$QUEST" propose_outcome --caller "$(addr seed-neonblade)" --quest_id "$q" \
    --success true --proof_uri '"https://example.com/proof"' >/dev/null
  echo "$q"
}

log "dispute resource probe, pool of 6 (simulation only)"
Q2=$(proposed_quest "Dispute probe (6 jurors)")
SIM_OUT="$SIM_DIR/sim6.json" simulate seed-viewer-knight "$QUEST" dispute --disputer "$(addr seed-viewer-knight)" --quest_id "$Q2"
echo "pool 6: $(resources "$SIM_DIR/sim6.json")"

for i in 6 7 8 9 10 11; do enlist_judge "$i"; done
echo "pool_size=$(view "$JURY" pool_size)"

log "quest dispute against the pool of 12 (up to ${DISPUTE_ATTEMPTS:-3} attempts)"
ok=
for n in $(seq 1 "${DISPUTE_ATTEMPTS:-3}"); do
  Q3=$(proposed_quest "Disputed quest $n")
  SIM_OUT="$SIM_DIR/sim12.json" simulate seed-viewer-knight "$QUEST" dispute --disputer "$(addr seed-viewer-knight)" --quest_id "$Q3"
  echo "pool 12: $(resources "$SIM_DIR/sim12.json")"
  if out=$(inv seed-viewer-knight "$QUEST" dispute --disputer "$(addr seed-viewer-knight)" --quest_id "$Q3" 2>&1); then
    echo "$out" | tail -5
    DISPUTE_TX=$(grep -o 'tx/[0-9a-f]\{64\}' <<<"$out" | tail -1 | cut -c4-)
    ok=1; break
  fi
  echo "$out" | tail -5 >&2
  echo "dispute attempt $n failed" >&2
done
echo "simulation output kept in $SIM_DIR"
[ -n "$ok" ] || { echo "seed finished, but the quest dispute never landed" >&2; exit 2; }
echo "dispute tx: $DISPUTE_TX"
# Actual resource usage: the host's core_metrics diagnostic events in the transaction meta.
curl -s "$RPC_URL" -H 'content-type: application/json' \
  -d "$(jq -nc --arg h "$DISPUTE_TX" '{jsonrpc:"2.0",id:1,method:"getTransaction",params:{hash:$h}}')" > "$SIM_DIR/dispute-tx.json"
jq -r '.result.resultMetaXdr' "$SIM_DIR/dispute-tx.json" \
  | "$STELLAR" xdr decode --type TransactionMeta --input single-base64 --output json \
  | jq -c '[.. | objects | select(.topics? and (.topics[0].symbol? == "core_metrics")) | {(.topics[1].symbol): .data}] | add' \
  | tee "$ROOT/deployments/dispute-metrics.txt"
echo "dispute metrics written to deployments/dispute-metrics.txt (tx $DISPUTE_TX)"
echo "done"
