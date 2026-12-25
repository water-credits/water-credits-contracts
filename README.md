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

## 🌍 Why Stellar

Water ecosystems and watershed restoration projects need transparent, auditable, non-double-counted accounting for **Volumetric Water Benefit Credits** (`1.0000000 VWBC = 1 m³ = 1,000 L` of verified *additional* water benefit):

- **Strict SEP-41 Composability:** Every registered watershed project deploys a standard SEP-41 (`soroban_sdk::token::TokenInterface`) token with 7 decimals, natively recognized by Freighter, LOBSTR, xBull, Soroswap, Aquarius, and Stellar Expert.
- **Native Stellar Liquidity & Payouts:** Rather than fragmenting liquidity in a custom orderbook or bespoke bridge, credits settle against **Stellar USDC** on Stellar's native DEX/AMM ecosystem so local stewards and cooperatives can off-ramp via **SEP-24/SEP-31 anchors**.
- **Credible Additionality (WRI VWBA v2.0):** Raw river flow never mints credits. Issuance requires an off-chain deterministic VWBA v2.0 MRV Evidence Bundle pinned to IPFS, ecological quality pass/fail gates, M-of-N commit-reveal verifier consensus, and a public dispute window before minting.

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

| Contract | Role | Optimized WASM |
|---|---|---|
| `credit_token` | Strict **SEP-41** per-project Water Benefit Credit + `mint_verified()` + non-custodial `retire()` | ~17.4 KB |
| `project_registry` | Unified watershed registry & atomic SEP-41 `credit_token` deployer | ~14.9 KB |
| `mrv_oracle` | Commit-reveal M-of-N VWBA attestation oracle, dispute window, staking & slashing | ~34.5 KB |
| `retirement_registry` | Global immutable retirement ledger indexed by retiree, project, and HydroBASINS ID | ~10.4 KB |
| `governance` | Timelocked Protocol Council multisig with atomic/best-effort emergency pause | ~12.1 KB |
| `shared` | Network-safe TTL clamping (`e.storage().max_ttl()`), deterministic project IDs, VWBA methodology validation | library |

Full specifications:
- [doc/SPEC.md](doc/SPEC.md) — Formal contract architecture, invariants, and typed `#[contractevent]` schemas.
- [doc/MATH.md](doc/MATH.md) — WRI VWBA v2.0 accounting methodologies (`VWBA-2.0-WETLAND`, `VWBA-2.0-AGRI-DRIP`, `VWBA-2.0-TREATMENT`, `VWBA-2.0-RECHARGE`) and ecological quality gates.

---

## 🌐 Live Stellar Testnet Deployment (Protocol 30)

Canonical deployment manifest: [deployments/testnet.json](deployments/testnet.json)

| Component | Stellar Testnet Contract ID | Explorer |
|---|---|---|
| `project_registry` | `CBX5IXMOAV535OLJ66QZCCX6KYA2WK4WFA4K67XURQMJP753SRO5Z4YX` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CBX5IXMOAV535OLJ66QZCCX6KYA2WK4WFA4K67XURQMJP753SRO5Z4YX) |
| `mrv_oracle` | `CAIK5VBCEZWMAXQNPID75XPBTWKTUMIFD5664I2LRJDCX4QSRFFQLTEP` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CAIK5VBCEZWMAXQNPID75XPBTWKTUMIFD5664I2LRJDCX4QSRFFQLTEP) |
| `retirement_registry` | `CA3RE47ONAU2JBL4YKIEPQCMSXZEETBY2DGRXREGP4B6LHCVQK4CYFN4` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CA3RE47ONAU2JBL4YKIEPQCMSXZEETBY2DGRXREGP4B6LHCVQK4CYFN4) |
| `governance` | `CDBGDYJT2GHTGDBZEKYU6BL3KXKBEEH7A3ITPBPSYV3KNBZ4TKOJPUHN` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CDBGDYJT2GHTGDBZEKYU6BL3KXKBEEH7A3ITPBPSYV3KNBZ4TKOJPUHN) |
| Pilot SEP-41 Token (`VWBC-TANA26`) | `CD3HQKO3N34UN6EAPNBDK45ILACB7M4GUQ7MHBB3MKWHEMJDCSAHVXN7` | [Stellar Expert](https://stellar.expert/explorer/testnet/contract/CD3HQKO3N34UN6EAPNBDK45ILACB7M4GUQ7MHBB3MKWHEMJDCSAHVXN7) |

### Verified End-to-End Testnet Pilot Proof (`Tana Basin Wetland Restoration 2026`)
- **Project Registration & Atomic SEP-41 Token Deployment:** [`b814d071...`](https://stellar.expert/explorer/testnet/tx/b814d0712122f89478db1c0acb099286958c51667b0b7c3b1cfff20cb13a1526) (`HydroBASINS: HB06-1060000010`, `VWBA-2.0-WETLAND`)
- **MRV Commit → Reveal → Challenge Window → Auto-Mint:** `125.0000000 VWBC-TANA26` (`125 m³` + `46 kg` N / `3.5 kg` P co-benefits, IPFS CID `bafybeivwbatanabasin2026q1evidence`)
- **Non-Custodial Retirement & Watershed Certificate (#1):** [`4b307c89...`](https://stellar.expert/explorer/testnet/tx/4b307c892f381c2b87b797b23c7ba9971d3653ac82438293d53743a44b6a019e) (`25.0000000 VWBC-TANA26` retired for `"Pilot ESG Buyer - Global Cloud Corp"`)

---

## 🛠️ Build, Test & Deploy

### Prerequisites
- Rust toolchain with `wasm32v1-none` target (`rustup target add wasm32v1-none`)
- Stellar CLI `v30.0.0+` (`stellar --version`)

### Commands

```bash
# Build all 5 optimized release WASMs into target/wasms/
make build

# Run full unit + real-WASM end-to-end integration test suite
make test

# Lint workspace with zero warnings
make lint

# Deploy & wire all contracts to Stellar Testnet
./scripts/deploy.sh --network testnet --source <identity>

# Run the live end-to-end pilot watershed lifecycle on Testnet
./scripts/pilot_demo_testnet.sh
```

---

## 🔒 Security & Core Invariants

1. **Supply Conservation:** `total_supply() + total_retired() + total_burned() == ever_minted()`
2. **Cumulative Vintage Cap:** `ever_minted() <= max_supply()` — retiring or burning never allows over-minting beyond a project's audited hydrologic ceiling.
3. **Commit-Reveal Exclusivity:** No plaintext oracle submission entry point exists; every claim traverses `commit_claim` → `begin_reveal` → `reveal_claim` → `PendingChallenge` → `finalize_round`.
4. **Dispute & Slashing Safety:** Any party can challenge a `PendingChallenge` round with an IPFS fraud-proof CID; upheld disputes reject issuance (`0` minted) and proportionally slash dishonest verifier stakes.
5. **Non-Custodial Retirement:** `credit_token::retire` strictly requires `holder.require_auth()` and atomically logs an immutable record in `retirement_registry`.

See [SECURITY.md](SECURITY.md) for responsible disclosure.

## 📄 License

MIT — see [LICENSE](LICENSE).
