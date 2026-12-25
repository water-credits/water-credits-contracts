#!/usr/bin/env bash
# pilot_demo_testnet.sh — Run a real end-to-end VWBA v2.0 + SEP-41 pilot lifecycle
# on live Stellar Testnet (Protocol 30) and record verifiable contract IDs & results
# into deployments/testnet.json.

set -euo pipefail

NETWORK="testnet"
SOURCE="water-credits-admin"
ADMIN=$(stellar keys address "$SOURCE")
STAKING="CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC"
WASM_HASH="df59978689980bbb786c4734dfa32d41fc8ae15c745327558ed03cc0d9328d2e"
GOV="CDBGDYJT2GHTGDBZEKYU6BL3KXKBEEH7A3ITPBPSYV3KNBZ4TKOJPUHN"
RET="CA3RE47ONAU2JBL4YKIEPQCMSXZEETBY2DGRXREGP4B6LHCVQK4CYFN4"
REG="CBX5IXMOAV535OLJ66QZCCX6KYA2WK4WFA4K67XURQMJP753SRO5Z4YX"
ORC="CAIK5VBCEZWMAXQNPID75XPBTWKTUMIFD5664I2LRJDCX4QSRFFQLTEP"

echo "[pilot] 1. Registering Tana Basin Wetland Restoration 2026 (deploys SEP-41 credit_token)..."
PROJ_JSON=$(stellar contract invoke --id "$REG" --network "$NETWORK" --source "$SOURCE" -- \
  register_project \
  --admin "$ADMIN" \
  --name "Tana Basin Wetland Restoration 2026" \
  --token_symbol "VWBC-TANA26" \
  --hydrobasins_id "HB06-1060000010" \
  --latitude -1292100 \
  --longitude 36821900 \
  --methodology_id "VWBA-2.0-WETLAND" \
  --baseline_spec_cid "bafybeibaselinetanawetland2026" \
  --owner "$ADMIN" \
  --area_hectares 250 \
  --vintage_year 2026 \
  --annual_cap_m3 100000000000 | tail -n 1)

echo "[pilot] Project registered: $PROJ_JSON"
PROJECT_ID=$(node -e "console.log(JSON.parse(process.argv[1]).id)" "$PROJ_JSON")
CREDIT_TOKEN=$(node -e "console.log(JSON.parse(process.argv[1]).credit_token)" "$PROJ_JSON")
echo "[pilot]   PROJECT_ID   = $PROJECT_ID"
echo "[pilot]   CREDIT_TOKEN = $CREDIT_TOKEN"

echo "[pilot] 2. Activating project & registering token under governance emergency pause..."
stellar contract invoke --id "$REG" --network "$NETWORK" --source "$SOURCE" -- \
  update_status --admin "$ADMIN" --project_id "$PROJECT_ID" --new_status "active"
stellar contract invoke --id "$GOV" --network "$NETWORK" --source "$SOURCE" -- \
  register_protected_contract --admin "$ADMIN" --contract_addr "$CREDIT_TOKEN"

echo "[pilot] 3. Configuring mrv_oracle testnet timing & accrediting verifier..."
stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  update_config --admin "$ADMIN" --config '{"challenge_window_secs":5,"commit_phase_secs":5,"max_deviation_bps":1000,"max_reveal_ledgers":500,"max_slash_amount":"1000000000000","max_verifiers":10,"min_reveal_ledgers":1,"min_slash_amount":"0","min_stake":"0","min_verifiers":1,"slash_pct_bps":1000,"unstake_cooldown_secs":60}'
stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  add_verifier --admin "$ADMIN" --verifier "$ADMIN"

echo "[pilot] 4. Opening VWBA v2.0 MRV Round 1..."
METH_HASH="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
NOW=$(date +%s)
START=$((NOW - 3600))
ROUND_ID=$(stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  open_round --caller "$ADMIN" --project_id "$PROJECT_ID" --period_start "$START" --period_end "$NOW" --methodology_hash "$METH_HASH" | tail -n 1 | tr -d '"')
echo "[pilot]   ROUND_ID = $ROUND_ID"

EVIDENCE_CID="bafybeivwbatanabasin2026q1evidence"
SALT="1111111111111111111111111111111111111111111111111111111111111111"
NET_M3="1250000000" # 125.0000000 VWBC = 125 m³ additional water benefit
N_G="46000"
P_G="3500"

echo "[pilot] 5. Computing on-chain commitment hash & submitting Commit..."
COMMITMENT=$(stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  commitment_hash \
  --project_id "$PROJECT_ID" \
  --round_id "$ROUND_ID" \
  --nonce 1 \
  --net_additional_m3 "$NET_M3" \
  --nitrogen_removed_g "$N_G" \
  --phosphorus_removed_g "$P_G" \
  --evidence_cid "$EVIDENCE_CID" \
  --salt "$SALT" | tail -n 1 | tr -d '"')
echo "[pilot]   COMMITMENT = $COMMITMENT"

stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  commit_claim --verifier "$ADMIN" --project_id "$PROJECT_ID" --round_id "$ROUND_ID" --nonce 1 --commitment "$COMMITMENT"

echo "[pilot] 6. Waiting 7s for commit phase -> begin_reveal..."
sleep 7
stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  begin_reveal --project_id "$PROJECT_ID" --round_id "$ROUND_ID"

echo "[pilot] 7. Waiting 6s (min_reveal_ledgers=1) -> reveal_claim..."
sleep 6
stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  reveal_claim --verifier "$ADMIN" --project_id "$PROJECT_ID" --round_id "$ROUND_ID" \
  --params "{\"evidence_cid\":\"$EVIDENCE_CID\",\"net_additional_m3\":\"$NET_M3\",\"nitrogen_removed_g\":\"$N_G\",\"nonce\":1,\"phosphorus_removed_g\":\"$P_G\",\"salt\":\"$SALT\"}"

echo "[pilot] 8. Waiting 7s for challenge window -> finalize_round (mints 125 SEP-41 VWBCs)..."
sleep 7
stellar contract invoke --id "$ORC" --network "$NETWORK" --source "$SOURCE" -- \
  finalize_round --project_id "$PROJECT_ID" --round_id "$ROUND_ID"

echo "[pilot] 9. Executing non-custodial SEP-41 retire() for 25.0000000 VWBC (25 m³)..."
stellar contract invoke --id "$CREDIT_TOKEN" --network "$NETWORK" --source "$SOURCE" -- \
  retire \
  --holder "$ADMIN" \
  --amount 250000000 \
  --beneficiary "Pilot ESG Buyer - Global Cloud Corp" \
  --purpose "FY2026 Water Positive Replenishment" \
  --metadata_uri "ipfs://$EVIDENCE_CID"

echo "[pilot] 10. Verifying on-chain supply conservation & HydroBASINS watershed totals..."
SUPPLY=$(stellar contract invoke --id "$CREDIT_TOKEN" --network "$NETWORK" --source "$SOURCE" -- total_supply | tail -n 1 | tr -d '"')
RETIRED=$(stellar contract invoke --id "$CREDIT_TOKEN" --network "$NETWORK" --source "$SOURCE" -- total_retired | tail -n 1 | tr -d '"')
EVER=$(stellar contract invoke --id "$CREDIT_TOKEN" --network "$NETWORK" --source "$SOURCE" -- ever_minted | tail -n 1 | tr -d '"')
BASIN_RET=$(stellar contract invoke --id "$RET" --network "$NETWORK" --source "$SOURCE" -- basin_total_retired --hydrobasins_id "HB06-1060000010" | tail -n 1 | tr -d '"')

echo "[pilot]   total_supply        = $SUPPLY (expected 1000000000 = 100 m³)"
echo "[pilot]   total_retired       = $RETIRED (expected 250000000 = 25 m³)"
echo "[pilot]   ever_minted         = $EVER (expected 1250000000 = 125 m³)"
echo "[pilot]   basin_total_retired = $BASIN_RET (expected 250000000 = 25 m³)"

mkdir -p deployments
DEPLOYED_AT=$(date -u +"%Y-%m-%dT%H:%M:%SZ")
cat > deployments/testnet.json <<EOF
{
  "network": "testnet",
  "protocolVersion": 30,
  "deployedAt": "$DEPLOYED_AT",
  "admin": "$ADMIN",
  "stakingToken": "$STAKING",
  "creditTokenWasmHash": "$WASM_HASH",
  "contracts": {
    "governance": "$GOV",
    "retirementRegistry": "$RET",
    "projectRegistry": "$REG",
    "mrvOracle": "$ORC"
  },
  "pilotProject": {
    "name": "Tana Basin Wetland Restoration 2026",
    "projectId": "$PROJECT_ID",
    "hydrobasinsId": "HB06-1060000010",
    "methodologyId": "VWBA-2.0-WETLAND",
    "creditToken": "$CREDIT_TOKEN",
    "symbol": "VWBC-TANA26",
    "verifiedMintedStroops": "$EVER",
    "circulatingSupplyStroops": "$SUPPLY",
    "retiredStroops": "$RETIRED",
    "basinTotalRetiredStroops": "$BASIN_RET",
    "evidenceCid": "$EVIDENCE_CID"
  }
}
EOF
cat deployments/testnet.json
