# Water Credits Protocol — Soroban Formal Specification (v2.0)

## 1. Architecture Overview

Five lean, Stellar-native Soroban smart contracts (`soroban-sdk 30.1.0`, Protocol 30)
implement the on-chain layer for **Volumetric Water Benefit Credits (VWBCs)** aligned
with **WRI Volumetric Water Benefit Accounting (VWBA v2.0)**.

| Contract | Role | Key Standards |
|---|---|---|
| `credit_token` | Per-project fungible Water Benefit Credit | **Strict SEP-41** (`soroban_sdk::token::TokenInterface`) + RWA `retire()` & `mint_verified()` |
| `project_registry` | Unified watershed project directory & SEP-41 token factory | Deterministic SHA-256 project IDs, HydroBASINS indexing, atomic token deployment & wiring |
| `mrv_oracle` | VWBA v2.0 Commit-Reveal M-of-N Attestation & Dispute Oracle | SHA-256 commit-reveal, median consensus, configurable challenge window, SEP-41 staking & slashing |
| `retirement_registry` | Global immutable anti-double-counting retirement ledger | Indexed by retiree, project, and HydroBASINS watershed basin |
| `governance` | Protocol Council Multisig & Timelock | Quorum/approval voting, timelocked execution, atomic/best-effort Emergency Pause |

### Why This Design Is Composable on Stellar

- **SEP-41 native interoperability:** Every deployed `credit_token` implements `soroban_sdk::token::TokenInterface` with 7 decimals (`10_000_000` stroops = `1.0000000` VWBC = `1 m³` / `1,000 L` of verified additional water benefit) and emits standard SEP-41 `transfer`, `approve`, and `burn` events. Wallets (Freighter, LOBSTR, xBull), Soroswap, Aquarius, and Stellar Expert recognize every project token natively.
- **No siloed orderbook or bespoke bridge:** Secondary liquidity and corporate USDC acquisition happen on Stellar's native DEX/AMM ecosystem rather than an isolated custom orderbook, and project stewards can off-ramp Stellar USDC to local currency through SEP-24/SEP-31 anchors.
- **Network-safe Soroban TTLs:** All storage extensions pass through `shared::safe_ttl_bounds`, clamping TTL bumps to `env.storage().max_ttl()` so contracts never trap on local, testnet, or mainnet.

---

## 2. Core Invariants

1. **Supply Conservation (`credit_token`):**
   `total_supply() + total_retired() + total_burned() == ever_minted()`
2. **Vintage / Annual Cap Enforcement:**
   `ever_minted() <= max_supply()` (checked against cumulative `ever_minted()`, so retiring or burning credits never lets an issuer over-mint past a project's audited hydrologic ceiling).
3. **Commit-Reveal Exclusivity (`mrv_oracle`):**
   There is no plaintext submission entry point. Every verifier assessment goes through `commit_claim` → `begin_reveal` → `reveal_claim` → `PendingChallenge` → `finalize_round`.
4. **Challenge / Fraud-Proof Safety:**
   Credits cannot mint until `challenge_window_secs` elapses without an open dispute. Upheld disputes reject the round (`0` credits minted) and proportionally slash dishonest verifier stakes to the treasury.
5. **Non-Custodial Retirement & Anti-Double-Counting:**
   `credit_token::retire` requires `holder.require_auth()`, reduces circulating supply permanently, and atomically records the retirement in `retirement_registry` (enforced by `require_registry = true`).
6. **Non-Overlapping MRV Reporting Periods (`mrv_oracle`):**
   `DataKey::ActiveRound(project_id)` prevents concurrent open rounds per project and is cleared on every terminal transition (`Finalized` or `Rejected`). `DataKey::LastFinalizedPeriodEnd(project_id)` rejects any new `open_round` whose `period_start < last_finalized_period_end` while allowing contiguous periods and retries after a rejected round.
7. **Outlier Detection & Slashing (`mrv_oracle`):**
   When `config.max_deviation_bps > 0` and the raw median `net_additional_m3 > 0`, reveals deviating beyond `max_deviation_bps` are classified as outliers, emit `outlier_detected`, and are proportionally slashed (`apply_proportional_slash`). Consensus is computed strictly from inliers once at least `min_verifiers` inliers reveal; if the reveal window expires without inlier quorum, outliers are slashed and the round transitions to `Rejected`.
8. **Admin-Gated Contract Upgrades (all 5 contracts):**
   Each contract exposes `upgrade(admin, new_wasm_hash)` calling `e.deployer().update_current_contract(ContractExecutable::Wasm(new_wasm_hash))` and emitting `contract_upgraded`.

---

## 3. Typed Events (`#[contractevent]`)

| Contract | Event Topic | Key Fields |
|---|---|---|
| All 5 contracts | `contract_upgraded` | `admin`, `new_wasm_hash` |
| `credit_token` | `transfer`, `approve`, `burn` | Standard SEP-41 topics & data |
| `credit_token` | `mint` | `to`, `amount`, `claim_id`, `evidence_cid` |
| `credit_token` | `retire` | `holder`, `amount`, `beneficiary`, `purpose`, `metadata_uri`, `certificate_index`, `registry_record_id` |
| `project_registry` | `project_registered` | `project_id`, `owner`, `hydrobasins_id`, `methodology_id`, `credit_token`, `vintage_year`, `annual_cap_m3` |
| `mrv_oracle` | `round_opened`, `claim_committed`, `claim_revealed`, `outlier_detected`, `round_pending_challenge`, `round_disputed`, `round_finalized`, `round_rejected`, `verifier_slashed` | Full MRV audit trail |
| `retirement_registry` | `retirement_recorded` | `retiree`, `project_id`, `record_id`, `beneficiary`, `hydrobasins_id`, `vintage_year`, `amount` |
| `governance` | `proposal_created`, `vote_cast`, `proposal_executed`, `proposal_cancelled` | Council audit trail |
