<div align="center">

# 📜 water-credits-contracts

### *Stellar Soroban smart contracts (Protocol 30) for WRI VWBA v2.0 Volumetric Water Benefit Credits*

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.85+-DEA584)](https://rust-lang.org)
[![Soroban SDK](https://img.shields.io/badge/soroban--sdk-30.1.0-7B2FBE)](https://developers.stellar.org)
[![Standard](https://img.shields.io/badge/Token-SEP--41-0EA5E9)](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0041.md)
[![Network](https://img.shields.io/badge/Stellar%20Testnet-Live%20(Protocol%2030)-10B981)](deployments/testnet.json)

**Five lean, composable Soroban smart contracts powering verified Volumetric Water Benefit Credit (VWBC) issuance, commit-reveal MRV verification with dispute slashing, and immutable non-custodial retirement on Stellar.**

</div>

---

## 📋 Table of Contents

- [Why This Exists & Why Stellar](#-why-this-exists--why-stellar)
- [Contract Architecture](#-contract-architecture)
- [Contract Specifications](#-contract-specifications)
  - [1. `credit_token` (SEP-41)](#1-credit_token-strict-sep-41)
  - [2. `project_registry` (Registry & Factory)](#2-project_registry-unified-registry--factory)
  - [3. `mrv_oracle` (VWBA v2.0 Attestation & Dispute Oracle)](#3-mrv_oracle-vwba-v20-commit-reveal--dispute-oracle)
  - [4. `retirement_registry` (Global Watershed Ledger)](#4-retirement_registry-global-watershed-ledger)
  - [5. `governance` (Protocol Council Multisig)](#5-governance-protocol-council-multisig)
  - [6. `shared` (TTL & Deterministic Helpers)](#6-shared-library)
- [Verification Math (WRI VWBA v2.0)](#-verification-math-wri-vwba-v20)
- [Security Model & Invariants](#-security-model--invariants)
- [Live Stellar Testnet Deployment (Protocol 30)](#-live-stellar-testnet-deployment-protocol-30)
- [Build, Test & Deploy](#-build-test--deploy)
- [Events & Indexing](#-events--indexing)
- [Roadmap](#-roadmap)
- [Contributing](#-contributing)
- [Contact & Community](#-contact--community)
- [License](#-license)

---

## 🌍 Why This Exists & Why Stellar

Water ecosystems — wetlands, rivers, and aquifers — provide services worth trillions of dollars annually, yet watershed restoration goes largely uncompensated. The Water Credits protocol turns **verified, additional volumetric water benefits** into tradeable **SEP-41** on-chain credits (`1.0000000 VWBC = 1 m³ = 1,000 L`).

### Why Stellar
- **Strict SEP-41 Composability:** Every registered watershed project deploys a standard SEP-41 (`soroban_sdk::token::TokenInterface`) token with 7 decimals, natively recognized by Freighter, LOBSTR, xBull, Soroswap, Aquarius, and Stellar Expert.
- **Native Stellar Liquidity & Anchor Payouts:** Credits settle against **Stellar USDC** on Stellar's native DEX/AMM ecosystem instead of a siloed orderbook or custom bridge, allowing local watershed stewards and cooperatives to off-ramp via **SEP-24 / SEP-31 anchors**.
- **Credible Additionality (WRI VWBA v2.0):** Raw river flow never mints credits on its own. Issuance requires a deterministic VWBA v2.0 MRV Evidence Bundle pinned to IPFS, pass/fail ecological water-quality gates, M-of-N commit-reveal verifier consensus, and a public dispute window before minting.

---

## 🏗️ Contract Architecture

```
                     ┌──────────────────────────────────────┐
                     │             governance               │
                     │  (Protocol Council Multisig,         │
                     │   Timelock, Emergency Pause)         │
                     └──────────┬──────────────┬────────────┘
                                │ pause/config │
                                ▼              ▼
┌─────────────────────────────────────┐  ┌────────────────────────────────────┐
│             mrv_oracle              │  │         project_registry           │
│  Commit-Reveal M-of-N Verifiers     │──│  Unified Project Directory +       │
│  Median Consensus + Dispute Window  │  │  HydroBASINS + VWBA Methodologies  │
│  SEP-41 Staking & Proportional Slash│  │  Atomic SEP-41 Token Factory       │
└──────────────────┬──────────────────┘  └─────────────────┬──────────────────┘
                   │ mint_verified(evidence_cid)           │ deploys & wires
                   ▼                                       ▼
        ┌────────────────────────────────────────────────────────────────┐
        │                  credit_token (Strict SEP-41)                  │
        │  Per-Project Fungible VWBC (7 decimals, 10^7 stroops = 1 m³)   │
        │  transfer / approve / burn / non-custodial retire()            │
        └──────────────────────────────┬─────────────────────────────────┘
                                       │ atomic record_retirement()
                                       ▼
        ┌────────────────────────────────────────────────────────────────┐
        │                     retirement_registry                        │
        │  Immutable Anti-Double-Counting Ledger                         │
        │  Indexed by Retiree, Project, and HydroBASINS Watershed Basin  │
        └────────────────────────────────────────────────────────────────┘
```

### Workspace Structure

```
water-credits-contracts/
├── Cargo.toml                         # Workspace manifest (soroban-sdk 30.1.0)
├── Makefile                           # build, test, lint, fmt targets
├── deployments/
│   └── testnet.json                   # Live Protocol 30 Testnet manifest
├── contracts/
│   ├── credit_token/src/lib.rs        # Strict SEP-41 token + retire() & mint_verified()
│   ├── project_registry/src/lib.rs    # Unified project registry & SEP-41 token deployer
│   ├── mrv_oracle/src/lib.rs          # Commit-reveal MRV attestation + dispute + slashing
│   ├── retirement_registry/src/lib.rs # Global retirement ledger (retiree, project, basin)
│   ├── governance/src/lib.rs          # Timelocked Protocol Council multisig
│   └── shared/src/lib.rs              # Safe TTL clamping, ProjectInfo, VWBA methodology checks
├── tests/
│   ├── build.rs                       # Compiles credit_token WASM for real-WASM integration tests
│   └── tests/full_protocol_lifecycle.rs
├── scripts/
│   ├── deploy.sh                      # Builds, deploys, initializes, and wires all contracts
│   └── pilot_demo_testnet.sh          # End-to-end Testnet pilot simulation
└── doc/
    ├── SPEC.md                        # Formal contract specification & invariants
    └── MATH.md                        # WRI VWBA v2.0 MRV formulas & quality gates
```

---

## 📐 Contract Specifications

### 1. `credit_token` (Strict SEP-41)

**File:** `contracts/credit_token/src/lib.rs` (~17.4 KB optimized WASM)

Implements `soroban_sdk::token::TokenInterface` (7 decimals, `10_000_000` stroops = `1.0000000` VWBC = `1 m³`) plus RWA issuance and retirement extensions:

- **SEP-41 Standard Interface:** `allowance`, `approve`, `balance`, `transfer` (`MuxedAddress`), `transfer_from`, `burn`, `burn_from`, `decimals`, `name`, `symbol`.
- **RWA Extensions:**
  - `initialize(admin, name, symbol, project_id, hydrobasins_id, methodology_id, vintage_year, max_supply)`
  - `mint_verified(minter, to, amount, claim_id, evidence_cid)` — oracle-only, enforces `ever_minted <= max_supply`
  - `retire(holder, amount, beneficiary, purpose, metadata_uri) -> RetirementCertificate` — requires `holder.require_auth()`, burns supply, and cross-calls `retirement_registry::record_retirement`
  - `propose_admin` / `accept_admin` / `cancel_admin_proposal` (timelocked admin rotation)
  - `pause` / `unpause` (admin or `PauseGuardian` governance contract)
  - `total_supply()`, `total_retired()`, `total_burned()`, `ever_minted()`, `metadata()`, `get_certificate(index)`

### 2. `project_registry` (Unified Registry & Factory)

**File:** `contracts/project_registry/src/lib.rs` (~14.9 KB optimized WASM)

Single source of truth for watershed projects and deterministic SEP-41 token deployment:

- `initialize(admin, credit_token_wasm_hash, mrv_oracle, retirement_registry, pause_guardian)`
- `register_project(...) -> ProjectInfo` — validates VWBA v2.0 methodology, computes deterministic `project_id` via `shared::generate_project_id`, deploys `credit_token` via `deploy_contract`, configures minter/registry/pause guardian, and atomically authorizes the new token on `retirement_registry`.
- `update_status(admin, project_id, new_status)` — enforces `registered → active → completed | suspended`, `completed → active`, `suspended → registered`.
- `update_owner`, `update_annual_cap`, `get_project`, `list_projects(offset, limit)`, `list_projects_by_basin(hydrobasins_id, offset, limit)`.

### 3. `mrv_oracle` (VWBA v2.0 Commit-Reveal & Dispute Oracle)

**File:** `contracts/mrv_oracle/src/lib.rs` (~34.5 KB optimized WASM)

- **Accreditation & Staking:** `stake`, `request_unstake`, `claim_unstake`, `add_verifier`, `remove_verifier`, `is_verifier_active`, `get_stake`.
- **Commit-Reveal Lifecycle (No Plaintext Path):**
  1. `open_round(caller, project_id, period_start, period_end, methodology_hash)`
  2. `commit_claim(verifier, project_id, round_id, nonce, commitment)` using `commitment_hash(...)`
  3. `begin_reveal(project_id, round_id)` after `commit_phase_secs`
  4. `reveal_claim(verifier, project_id, round_id, RevealParams)` within `[min_reveal_ledgers, max_reveal_ledgers]`
  5. Once `min_verifiers` reveal, enters `PendingChallenge` for `challenge_window_secs`
  6. `dispute_round(challenger, project_id, round_id, reason_cid)` / `resolve_dispute(...)`
  7. `finalize_round(project_id, round_id)` — penalizes missed reveals, enforces `annual_cap_m3`, and mints `net_additional_m3` SEP-41 credits to `project.owner`.

### 4. `retirement_registry` (Global Watershed Ledger)

**File:** `contracts/retirement_registry/src/lib.rs` (~10.4 KB optimized WASM)

- `record_retirement(caller, retiree, beneficiary, project_id, hydrobasins_id, vintage_year, amount, purpose, metadata_uri) -> u64`
- Paginated queries: `get_record(id)`, `get_retirements_by_retiree`, `get_retirements_by_project`, `get_retirements_by_basin`, `project_total_retired`, `basin_total_retired`, `total_retired`.

### 5. `governance` (Protocol Council Multisig)

**File:** `contracts/governance/src/lib.rs` (~12.1 KB optimized WASM)

- `initialize(admin, members, GovernanceConfig)`
- `propose`, `vote`, `finalize_voting`, `execute` (atomic or best-effort `ProtocolAction::EmergencyPause` / `EmergencyUnpause`), `cancel_proposal`, `add_member`, `remove_member`.

### 6. `shared` Library

**File:** `contracts/shared/src/lib.rs`

- Network-safe Soroban TTL helpers (`safe_ttl_bounds`, `extend_instance_ttl`, `extend_persistent_ttl`) clamped to `e.storage().max_ttl()`
- Canonical `ProjectInfo`, `is_valid_methodology`, `is_valid_status`, `is_valid_status_transition`, `generate_project_id`.

---

## ➗ Verification Math (WRI VWBA v2.0)

See [doc/MATH.md](doc/MATH.md) for full derivations. Supported methodologies:
- `VWBA-2.0-WETLAND` — Wetland & riparian retention above counterfactual baseline
- `VWBA-2.0-AGRI-DRIP` — Precision drip irrigation savings adjusted for return flows
- `VWBA-2.0-TREATMENT` — Wastewater/stormwater treatment & reuse meeting discharge limits
- `VWBA-2.0-RECHARGE` — Managed Aquifer Recharge (MAR) net of evaporation & baseline

If ecological water-quality gates (pH, DO, turbidity, temperature) fail, **0 credits** are issued. Nutrient reductions (`nitrogen_removed_g`, `phosphorus_removed_g`) are anchored on-chain as co-benefit metadata.

---

## 🔒 Security Model & Invariants

1. **Supply Conservation:** `total_supply() + total_retired() + total_burned() == ever_minted()`
2. **Cumulative Vintage Cap:** `ever_minted() <= max_supply()`
3. **Commit-Reveal Exclusivity:** No plaintext oracle submission entry point exists.
4. **Dispute & Slashing Safety:** Upheld disputes reject issuance (`0` minted) and proportionally slash dishonest verifier stakes (`slash_pct_bps <= 5000`).
5. **Non-Custodial Retirement:** `credit_token::retire` strictly requires `holder.require_auth()` and atomically logs an immutable record in `retirement_registry`.

See [SECURITY.md](SECURITY.md) for responsible disclosure.

---

## 🌐 Live Stellar Testnet Deployment (Protocol 30)

Canonical manifest: [deployments/testnet.json](deployments/testnet.json)

| Component | Stellar Testnet Contract ID | Explorer |
|---|---|---|
| `project_registry` | `CDFP677Y43UZOPAWTLY5CDR7X44PITJESAAIQRV3MUH3C4HPIRODWQ6I` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CDFP677Y43UZOPAWTLY5CDR7X44PITJESAAIQRV3MUH3C4HPIRODWQ6I) |
| `mrv_oracle` | `CDY2Q4I27MHWWN4754KILYKTEJWKIVOOZPIYLOX6KFFVWQJP722BFTEX` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CDY2Q4I27MHWWN4754KILYKTEJWKIVOOZPIYLOX6KFFVWQJP722BFTEX) |
| `retirement_registry` | `CDDQB2KQ5DH455FNLIR3BK35A244JDK5DWO2RQCNU5H5Q4PJDSCXP2GO` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CDDQB2KQ5DH455FNLIR3BK35A244JDK5DWO2RQCNU5H5Q4PJDSCXP2GO) |
| `governance` | `CAOLTCDKPCTZCIHCHGVOPPFKL3KBBIOTSYVWZTOYRAYCSXKPSOJZXO63` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CAOLTCDKPCTZCIHCHGVOPPFKL3KBBIOTSYVWZTOYRAYCSXKPSOJZXO63) |
| Pilot SEP-41 Token (`VWBC-TANA26`, v2.0.0 pilot) | `CD3HQKO3N34UN6EAPNBDK45ILACB7M4GUQ7MHBB3MKWHEMJDCSAHVXN7` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CD3HQKO3N34UN6EAPNBDK45ILACB7M4GUQ7MHBB3MKWHEMJDCSAHVXN7) |

### Verified End-to-End Testnet Pilot Proof (`Tana Basin Wetland Restoration 2026`, initial v2.0.0 deployment)
- **Project Registration & Atomic SEP-41 Token Deployment:** [`b814d071...`](https://stellar.expert/explorer/testnet/tx/b814d0712122f89478db1c0acb099286958c51667b0b7c3b1cfff20cb13a1526) (`HydroBASINS: HB06-1060000010`, `VWBA-2.0-WETLAND`)
- **MRV Commit → Reveal → Challenge Window → Auto-Mint:** `125.0000000 VWBC-TANA26` (`125 m³` + `46 kg` N / `3.5 kg` P co-benefits, IPFS CID `bafybeivwbatanabasin2026q1evidence`)
- **Non-Custodial Retirement & Watershed Certificate (#1):** [`4b307c89...`](https://stellar.expert/explorer/testnet/tx/4b307c892f381c2b87b797b23c7ba9971d3653ac82438293d53743a44b6a019e) (`25.0000000 VWBC-TANA26` retired for `"Pilot ESG Buyer - Global Cloud Corp"`)

---

## 🛠️ Build, Test & Deploy

### Prerequisites
- Rust toolchain with `wasm32v1-none` (`rustup target add wasm32v1-none`)
- Stellar CLI `v30.0.0+` (`stellar --version`)

```bash
# Build all 5 optimized release WASMs into target/wasms/
make build

# Run full unit + real-WASM end-to-end integration test suite
make test

# Lint & format check
make lint
make fmt

# Deploy & wire all contracts to Stellar Testnet
./scripts/deploy.sh --network testnet --source <identity>

# Run the live end-to-end pilot watershed lifecycle on Testnet
./scripts/pilot_demo_testnet.sh
```

---

## 📡 Events & Indexing

All contracts emit typed `#[contractevent]` structs:
- `credit_token`: SEP-41 `transfer`, `approve`, `burn`, plus `mint`, `retire`, `paused`
- `project_registry`: `project_registered`, `project_status_changed`, `project_owner_changed`, `project_cap_updated`
- `mrv_oracle`: `round_opened`, `claim_committed`, `claim_revealed`, `round_pending_challenge`, `round_disputed`, `round_finalized`, `round_rejected`, `verifier_slashed`, `verifier_staked`
- `retirement_registry`: `retirement_recorded`, `caller_authorized`
- `governance`: `proposal_created`, `vote_cast`, `proposal_executed`, `proposal_cancelled`, `member_changed`

---

## 🗺️ Roadmap

- [x] Protocol 30 (`soroban-sdk 30.1.0`) upgrade & `wasm32v1-none` build pipeline
- [x] Strict SEP-41 `credit_token` + unified `project_registry`
- [x] WRI VWBA v2.0 `mrv_oracle` with commit-reveal, dispute window & slashing
- [x] Live Stellar Testnet deployment & end-to-end pilot proof
- [ ] External Soroban security audit & Stellar Mainnet deployment
- [ ] Real-world watershed pilot onboarding & Soroswap USDC liquidity seeding

---

## 🤝 Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), and [SECURITY.md](SECURITY.md).

---

## 💬 Contact & Community

| Channel | Link |
|---|---|
| **GitHub** | [github.com/water-credits](https://github.com/water-credits) |
| **Telegram** | [@Escelit](https://t.me/Escelit) |
| **Email** | [ogazipromise81@gmail.com](mailto:ogazipromise81@gmail.com) |
| **Security reports** | See [SECURITY.md](SECURITY.md) — do not use public issues |

---

## 📄 License

MIT — see [LICENSE](LICENSE).
