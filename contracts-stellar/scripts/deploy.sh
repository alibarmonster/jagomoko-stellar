#!/usr/bin/env bash
# Deploys a fresh set of jagomoko contracts to Stellar testnet and writes deployments/testnet.json.
# Mirrors tests/integration/src/setup.rs (deploy_all + Config::demo(), demo_xp_granter = true).
# Re-runnable: every run deploys a NEW set and overwrites the json.   Usage: scripts/deploy.sh testnet
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

# Real Reflector testnet oracle (external CEX/DEX feed), prices XLM as {"Other":"XLM"}, 14 decimals.
REFLECTOR_ID="${REFLECTOR_ID:-CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63}"
REFLECTOR_ASSET='{"Other":"XLM"}'
# Config::demo()
JURY_MIN_LEVEL=5; JURORS_PER_CASE=3; VOTE_WINDOW=300; JUROR_FEE=500000
QUEST_WINDOW=120; BATTLE_WINDOW=120; TREASURY_VOTING=86400; TREASURY_QUORUM=10
YIELD_APR=800; LST_APR=1000; LST_FEE=20; POOL_LST_BPS=3000

WASM_DIR="$ROOT/target/wasm32v1-none/release"
ensure_key "$ADMIN_KEY"
ADMIN=$(addr "$ADMIN_KEY")
echo "deployer: $ADMIN"

echo "== build"
(cd "$ROOT" && "$STELLAR" contract build >/dev/null)

echo "== oracle check"
XLM=$("$STELLAR" contract id asset --asset native --network testnet)
dec=$(view "$REFLECTOR_ID" decimals)
price=$(view "$REFLECTOR_ID" lastprice --asset "$REFLECTOR_ASSET")
ts=$(jq -er '.timestamp' <<<"$price")
age=$(( $(date +%s) - ts ))
echo "reflector $REFLECTOR_ID decimals=$dec price=$(jq -r .price <<<"$price") age=${age}s"
[ "$age" -lt 900 ] || { echo "Reflector price is stale (${age}s)" >&2; exit 1; }

START_LEDGER=$(curl -s "$RPC_URL" -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"getLatestLedger"}' | jq -er '.result.sequence')
echo "startLedger: $START_LEDGER"

declare -A WASM
upload() { # name -> wasm hash
  local n="$1"
  WASM[$n]=$("$STELLAR" contract upload --wasm "$WASM_DIR/$n.wasm" --source "$ADMIN_KEY" --network testnet | tail -1)
}
deploy() { # name, then constructor args -> contract id
  local n="$1"; shift
  "$STELLAR" contract deploy --wasm-hash "${WASM[$n]}" --source "$ADMIN_KEY" --network testnet -- "$@" | tail -1
}

echo "== upload wasm"
for n in mock_usdc creator_registry character split_vault jury quest_escrow prediction_battle \
         community_treasury clip_board practice_faucet mock_yield_vault mock_lst_leg pool_vault; do
  upload "$n"; echo "$n ${WASM[$n]}"
done

echo "== deploy (constructor order of setup::deploy_all)"
USDC=$(deploy mock_usdc --admin "$ADMIN");                                        echo "MockUSDC $USDC"
REG=$(deploy creator_registry);                                                   echo "CreatorRegistry $REG"
CHR=$(deploy character --admin "$ADMIN");                                         echo "Character $CHR"
VAULT=$(deploy split_vault --admin "$ADMIN" --usdc "$USDC" --xlm "$XLM" --registry "$REG" \
  --character "$CHR" --oracle "$REFLECTOR_ID" --oracle_asset "$REFLECTOR_ASSET");  echo "SplitVault $VAULT"
JURY=$(deploy jury --admin "$ADMIN" --character "$CHR" --vault "$VAULT" --min_level "$JURY_MIN_LEVEL" \
  --jurors_per_case "$JURORS_PER_CASE" --vote_window "$VOTE_WINDOW" --juror_fee "$JUROR_FEE"); echo "Jury $JURY"
QUEST=$(deploy quest_escrow --token "$USDC" --registry "$REG" --character "$CHR" --vault "$VAULT" \
  --jury "$JURY" --challenge_window "$QUEST_WINDOW");                              echo "QuestEscrow $QUEST"
BATTLE=$(deploy prediction_battle --token "$USDC" --registry "$REG" --character "$CHR" --vault "$VAULT" \
  --jury "$JURY" --challenge_window "$BATTLE_WINDOW");                             echo "PredictionBattle $BATTLE"
TREASURY=$(deploy community_treasury --registry "$REG" --character "$CHR" --vault "$VAULT" \
  --voting_period "$TREASURY_VOTING" --quorum "$TREASURY_QUORUM");                 echo "CommunityTreasury $TREASURY"
CLIPS=$(deploy clip_board --token "$USDC" --registry "$REG" --character "$CHR" --vault "$VAULT" \
  --treasury "$TREASURY");                                                         echo "ClipBoard $CLIPS"
FAUCET=$(deploy practice_faucet --token "$USDC");                                 echo "PracticeFaucet $FAUCET"
YIELD=$(deploy mock_yield_vault --admin "$ADMIN" --usdc "$USDC" --apr_bps "$YIELD_APR"); echo "MockYieldVault $YIELD"
LST=$(deploy mock_lst_leg --admin "$ADMIN" --usdc "$USDC" --apr_bps "$LST_APR" --instant_fee_bps "$LST_FEE"); echo "MockLstLeg $LST"
POOL=$(deploy pool_vault --admin "$ADMIN" --usdc "$USDC" --stable "$YIELD" --lst_leg "$LST" \
  --depositor "$VAULT" --lst_bps "$POOL_LST_BPS");                                 echo "PoolVault $POOL"

echo "== wiring"
a() { inv "$ADMIN_KEY" "$@" >/dev/null; }
# 1. XP_GRANTER on character (+ demo admin)
for who in "$VAULT" "$QUEST" "$BATTLE" "$JURY" "$TREASURY" "$CLIPS" "$ADMIN"; do
  a "$CHR" grant_role --admin "$ADMIN" --role XP_GRANTER --who "$who"
done
# 2. CLIENT on jury
a "$JURY" grant_role --admin "$ADMIN" --role CLIENT --who "$QUEST"
a "$JURY" grant_role --admin "$ADMIN" --role CLIENT --who "$BATTLE"
# 3. TSPEND and 4. CSPEND on split_vault
a "$VAULT" grant_role --admin "$ADMIN" --role TSPEND --who "$TREASURY"
a "$VAULT" grant_role --admin "$ADMIN" --role CSPEND --who "$JURY"
# 5. mUSDC minters
for who in "$FAUCET" "$YIELD" "$LST"; do
  a "$USDC" set_minter --admin "$ADMIN" --minter "$who" --allowed true
done
# 6. bind LST leg, 7. strategy
a "$LST" bind --admin "$ADMIN" --pool "$POOL"
a "$VAULT" set_strategy --admin "$ADMIN" --strategy "\"$POOL\""

echo "== assertions"
fail() { echo "ASSERTION FAILED: $*" >&2; exit 1; }
[ "$(view "$USDC" is_minter --who "$YIELD")" = true ] || fail "yield vault is not a mUSDC minter"
[ "$(view "$USDC" is_minter --who "$LST")" = true ] || fail "lst leg is not a mUSDC minter"
[ "$(view "$USDC" is_minter --who "$FAUCET")" = true ] || fail "faucet is not a mUSDC minter"
[ "$(view "$VAULT" strategy | tr -d '"')" = "$POOL" ] || fail "split_vault strategy is not pool_vault"
# jury has no has_role view: read the persistent Role(CLIENT, who) entry directly.
has_client() {
  local key
  key=$("$STELLAR" xdr encode --type ScVal --input json \
    <<<"{\"vec\":[{\"symbol\":\"Role\"},{\"symbol\":\"CLIENT\"},{\"address\":\"$1\"}]}")
  local out
  out=$("$STELLAR" contract read --id "$JURY" --durability persistent --key-xdr "$key" \
    --network testnet --output json 2>/dev/null) || return 1
  grep -q true <<<"$out"
}
has_client "$QUEST" || fail "jury CLIENT not granted to quest_escrow"
has_client "$BATTLE" || fail "jury CLIENT not granted to prediction_battle"
echo "ok"

echo "== write $DEPLOY_FILE"
mkdir -p "$(dirname "$DEPLOY_FILE")"
wasm_json=$(for n in "${!WASM[@]}"; do jq -n --arg k "$n" --arg v "${WASM[$n]}" '{($k):$v}'; done | jq -s add)
jq -n --argjson start "$START_LEDGER" --arg admin "$ADMIN" --argjson dec "$dec" \
  --argjson asset "$REFLECTOR_ASSET" --argjson wasm "$wasm_json" \
  --arg reg "$REG" --arg chr "$CHR" --arg vault "$VAULT" --arg jury "$JURY" --arg quest "$QUEST" \
  --arg battle "$BATTLE" --arg treasury "$TREASURY" --arg clips "$CLIPS" --arg usdc "$USDC" \
  --arg faucet "$FAUCET" --arg yield "$YIELD" --arg lst "$LST" --arg pool "$POOL" \
  --arg xlm "$XLM" --arg refl "$REFLECTOR_ID" '{
  network: "testnet", startLedger: $start, admin: $admin,
  contracts: { CreatorRegistry: $reg, Character: $chr, SplitVault: $vault, Jury: $jury,
    QuestEscrow: $quest, PredictionBattle: $battle, CommunityTreasury: $treasury, ClipBoard: $clips,
    MockUSDC: $usdc, PracticeFaucet: $faucet, MockYieldVault: $yield, MockLstLeg: $lst,
    PoolVault: $pool, XLM: $xlm, Reflector: $refl },
  reflectorAsset: $asset, reflectorDecimals: $dec, reflectorMock: false, wasmHashes: $wasm }' > "$DEPLOY_FILE"

# Extend every instance, wasm and persistent entry (the role grants just made) of the json we just wrote.
"$(dirname "${BASH_SOURCE[0]}")/extend-ttl.sh" testnet
echo "done: $DEPLOY_FILE"
