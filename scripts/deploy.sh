#!/usr/bin/env bash
# deploy.sh — Build, deploy, and wire the Water Credits v2.0 Soroban contracts
# using Stellar CLI 30.x (Protocol 30, wasm32v1-none).
#
# Usage:
#   ./scripts/deploy.sh [--network testnet|local|mainnet] [--source <identity>] [--staking-token <contract-id>]
#
# Outputs:
#   - deployments/<network>.json   (canonical manifest for backend/frontend)
#   - .env.deployed                (dotenv convenience export)

set -euo pipefail

NETWORK="testnet"
SOURCE_KEY="water-credits-admin"
STAKING_TOKEN=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --network) NETWORK="$2"; shift 2 ;;
    --source) SOURCE_KEY="$2"; shift 2 ;;
    --staking-token) STAKING_TOKEN="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 1 ;;
  esac
done

log()  { echo "[deploy] $*"; }
fail() { echo "[deploy] ERROR: $*" >&2; exit 1; }

command -v stellar >/dev/null 2>&1 || fail "stellar CLI not found"
command -v cargo   >/dev/null 2>&1 || fail "cargo not found"

ADMIN_ADDR=$(stellar keys address "$SOURCE_KEY")
log "Network : $NETWORK"
log "Admin   : $ADMIN_ADDR ($SOURCE_KEY)"

# Default staking token on testnet = Native XLM Stellar Asset Contract (SAC)
if [[ -z "$STAKING_TOKEN" ]]; then
  STAKING_TOKEN=$(stellar contract id asset --asset native --network "$NETWORK")
fi
log "Staking : $STAKING_TOKEN"

# 1. Build release WASMs via Stellar CLI 30.x (Protocol 30)
log "Building release WASMs via stellar contract build..."
WASM_DIR="target/wasms"
stellar contract build --out-dir "$WASM_DIR"

# 2. Upload credit_token WASM for factory deployment
log "Installing credit_token WASM..."
CREDIT_TOKEN_WASM_HASH=$(stellar contract upload \
  --wasm "$WASM_DIR/credit_token.wasm" \
  --network "$NETWORK" \
  --source "$SOURCE_KEY" | tail -n 1)
log "  credit_token wasm hash -> $CREDIT_TOKEN_WASM_HASH"

deploy() {
  stellar contract deploy \
    --wasm "$1" \
    --network "$NETWORK" \
    --source "$SOURCE_KEY" | tail -n 1
}

log "Deploying core contracts..."
GOVERNANCE_ID=$(deploy "$WASM_DIR/governance.wasm")
log "  governance          -> $GOVERNANCE_ID"

RETIREMENT_REGISTRY_ID=$(deploy "$WASM_DIR/retirement_registry.wasm")
log "  retirement_registry -> $RETIREMENT_REGISTRY_ID"

PROJECT_REGISTRY_ID=$(deploy "$WASM_DIR/project_registry.wasm")
log "  project_registry    -> $PROJECT_REGISTRY_ID"

MRV_ORACLE_ID=$(deploy "$WASM_DIR/mrv_oracle.wasm")
log "  mrv_oracle          -> $MRV_ORACLE_ID"

# 3. Initialize & wire contracts atomically
log "Initializing governance..."
stellar contract invoke --id "$GOVERNANCE_ID" --network "$NETWORK" --source "$SOURCE_KEY" -- \
  initialize \
  --admin "$ADMIN_ADDR" \
  --members "[\"$ADMIN_ADDR\"]" \
  --config '{"voting_period_secs":600,"timelock_secs":60,"quorum_bps":5000,"approval_threshold_bps":5000}'

log "Initializing retirement_registry & authorizing project_registry as registrar..."
stellar contract invoke --id "$RETIREMENT_REGISTRY_ID" --network "$NETWORK" --source "$SOURCE_KEY" -- \
  initialize --admin "$ADMIN_ADDR"
stellar contract invoke --id "$RETIREMENT_REGISTRY_ID" --network "$NETWORK" --source "$SOURCE_KEY" -- \
  set_registrar --admin "$ADMIN_ADDR" --registrar "$PROJECT_REGISTRY_ID"

log "Initializing project_registry..."
stellar contract invoke --id "$PROJECT_REGISTRY_ID" --network "$NETWORK" --source "$SOURCE_KEY" -- \
  initialize \
  --admin "$ADMIN_ADDR" \
  --credit_token_wasm_hash "$CREDIT_TOKEN_WASM_HASH" \
  --mrv_oracle "$MRV_ORACLE_ID" \
  --retirement_registry "$RETIREMENT_REGISTRY_ID" \
  --pause_guardian "\"$GOVERNANCE_ID\""

log "Initializing mrv_oracle..."
stellar contract invoke --id "$MRV_ORACLE_ID" --network "$NETWORK" --source "$SOURCE_KEY" -- \
  initialize \
  --admin "$ADMIN_ADDR" \
  --project_registry "$PROJECT_REGISTRY_ID" \
  --staking_token "$STAKING_TOKEN" \
  --treasury "$ADMIN_ADDR" \
  --pause_guardian "\"$GOVERNANCE_ID\""

log "Registering mrv_oracle under governance emergency pause..."
stellar contract invoke --id "$GOVERNANCE_ID" --network "$NETWORK" --source "$SOURCE_KEY" -- \
  register_protected_contract --admin "$ADMIN_ADDR" --contract_addr "$MRV_ORACLE_ID"

# 4. Write deployment manifests
mkdir -p deployments
DEPLOYED_AT=$(date -u +"%Y-%m-%dT%H:%M:%SZ")
cat > "deployments/${NETWORK}.json" <<EOF
{
  "network": "$NETWORK",
  "deployedAt": "$DEPLOYED_AT",
  "admin": "$ADMIN_ADDR",
  "stakingToken": "$STAKING_TOKEN",
  "creditTokenWasmHash": "$CREDIT_TOKEN_WASM_HASH",
  "contracts": {
    "governance": "$GOVERNANCE_ID",
    "retirementRegistry": "$RETIREMENT_REGISTRY_ID",
    "projectRegistry": "$PROJECT_REGISTRY_ID",
    "mrvOracle": "$MRV_ORACLE_ID"
  }
}
EOF

cat > .env.deployed <<EOF
NETWORK=$NETWORK
ADMIN_ADDRESS=$ADMIN_ADDR
STAKING_TOKEN_ID=$STAKING_TOKEN
CREDIT_TOKEN_WASM_HASH=$CREDIT_TOKEN_WASM_HASH
GOVERNANCE_ID=$GOVERNANCE_ID
RETIREMENT_REGISTRY_ID=$RETIREMENT_REGISTRY_ID
PROJECT_REGISTRY_ID=$PROJECT_REGISTRY_ID
MRV_ORACLE_ID=$MRV_ORACLE_ID
EOF

log "Deployment manifest written to deployments/${NETWORK}.json"
