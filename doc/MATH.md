# VWBA v2.0 MRV Methodology & Credit Accounting Specification

## 1. Accounting Unit & Additionality Principle

Every credit minted by the Water Credits Protocol is a **Volumetric Water Benefit Credit (VWBC)**:

- **Unit:** `1.0000000 VWBC` (`10_000_000` stroops, 7 SEP-41 decimals) = **`1 m³` (`1,000 liters`)** of **verified, additional** volumetric water benefit delivered within a specific `HydroBASINS` watershed basin and vintage year.
- **Strict Additionality Rule:** Raw river or stream flow NEVER mints credits on its own. Credits are only awarded for the **net additional** water replenished, conserved, or treated to ecological specification relative to a pre-project counterfactual baseline (`baseline_spec_cid` pinned to IPFS).
- **Ecological Quality Gate (Pass/Fail):** If measured outflow fails minimum ecological water-quality thresholds (pH, dissolved oxygen, turbidity, or temperature ceiling), **0 credits** are issued for that reporting interval. Polluted water never generates fractional credits.
- **Co-Benefit Accounting:** Verified nutrient load reductions (`nitrogen_removed_g`, `phosphorus_removed_g`) are computed deterministically and anchored on-chain alongside each `VerifiedClaim` as auditable co-benefit metadata rather than conflated into volumetric credits.

---

## 2. Supported WRI VWBA v2.0 Methodologies

### 2.1 `VWBA-2.0-WETLAND` — Wetland & Riparian Restoration
For restored wetlands, floodplains, and retention basins that slow runoff and recharge groundwater:

```
V_retained_m3   = max(0, Q_inflow_avg - Q_outflow_avg) * Δt / 1000   (with Q in L/s, Δt in s)
V_baseline_m3   = baseline_retention_rate_lps * Δt / 1000
V_additional_m3 = max(0, V_retained_m3 - V_baseline_m3)

Ecological Gate:
  pH in [6.5, 8.5]  AND  DO >= 5.0 mg/L  AND  Turbidity <= 25.0 NTU  AND  Temp <= T_max

If Ecological Gate FAILS:
  net_additional_m3 = 0

Co-Benefits (when inflow & outflow concentrations measured):
  nitrogen_removed_g   = max(0, N_in_mgL - N_out_mgL) * V_treated_m3
  phosphorus_removed_g = max(0, P_in_mgL - P_out_mgL) * V_treated_m3
```

### 2.2 `VWBA-2.0-AGRI-DRIP` — Precision / Drip Irrigation Efficiency
For smallholder farms & cooperatives converting flood/furrow irrigation to metered drip irrigation:

```
V_baseline_m3   = baseline_irrigation_m3_per_ha_day * area_hectares * (Δt / 86400)
V_actual_m3     = metered_irrigation_flow_m3
V_additional_m3 = max(0, (V_baseline_m3 - V_actual_m3) * return_flow_adjustment_factor)
```
Where `return_flow_adjustment_factor ∈ (0, 1]` accounts for non-consumed return flows per WRI VWBA v2.0 guidance so savings are never over-credited.

### 2.3 `VWBA-2.0-TREATMENT` — Wastewater / Stormwater Treatment & Reuse
```
If outflow meets all regulatory discharge/reuse limits (pH, DO, Turbidity, N, P):
  net_additional_m3 = V_treated_metered_m3
Else:
  net_additional_m3 = 0
```

### 2.4 `VWBA-2.0-RECHARGE` — Managed Aquifer Recharge (MAR)
```
V_additional_m3 = max(0, V_infiltrated_m3 - V_evaporation_loss_m3 - V_baseline_recharge_m3)
```
Gated by source-water quality thresholds to prevent aquifer contamination.

---

## 3. Two-Tier Verification Architecture

1. **Off-Chain Deterministic MRV Engine:**
   - Ingests Ed25519-signed IoT telemetry batches for `[period_start, period_end]`.
   - Applies the project's registered VWBA v2.0 methodology and `baseline_spec_cid`.
   - Emits a canonical **MRV Evidence Bundle JSON** (raw signed readings, device keys, baseline parameters, quality-gate results, exact calculation trace) and pins it to IPFS (`evidence_cid`).
2. **On-Chain `mrv_oracle` Commit-Reveal Consensus & Dispute Window:**
   - Accredited verifiers independently verify the IPFS Evidence Bundle and commit `SHA-256(project_id || round_id || nonce || net_additional_m3 || nitrogen_removed_g || phosphorus_removed_g || sha256(evidence_cid) || salt)`.
   - After commit phase ends, verifiers reveal within `[min_reveal_ledgers, max_reveal_ledgers]`.
   - Once `min_verifiers` reveal, the contract computes overflow-safe medians and consensus `evidence_cid` and opens the `PendingChallenge` dispute window.
   - If unchallenged after `challenge_window_secs`, `finalize_round()` verifies the project is `"active"`, enforces `annual_cap_m3`, and mints `net_additional_m3` SEP-41 credits to `project.owner`.
