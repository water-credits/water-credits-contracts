#![no_std]
#![allow(clippy::too_many_arguments)]

use shared::{extend_instance_ttl, extend_persistent_ttl, ProjectInfo};
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, token::TokenClient, vec, Address, Bytes,
    BytesN, Env, IntoVal, String, Symbol, Val, Vec,
};

#[cfg(test)]
extern crate std;

/// Hard upper bound on active verifiers (bounds stack median buffer and iteration).
pub const MAX_VERIFIERS_HARD_LIMIT: u32 = 15;
pub const BPS_DENOMINATOR: i128 = 10_000;
pub const MAX_SLASH_BPS: u32 = 5_000;

// ── Events ──

#[contractevent(topics = ["round_opened"])]
#[derive(Clone, Debug, PartialEq)]
pub struct RoundOpenedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub round_id: u64,
    pub period_start: u64,
    pub period_end: u64,
    pub methodology_hash: BytesN<32>,
}

#[contractevent(topics = ["claim_committed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ClaimCommittedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub verifier: Address,
    pub round_id: u64,
    pub nonce: u64,
    pub commitment: BytesN<32>,
}

#[contractevent(topics = ["claim_revealed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ClaimRevealedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub verifier: Address,
    pub round_id: u64,
    pub net_additional_m3: i128,
    pub evidence_cid: String,
}

#[contractevent(topics = ["round_pending_challenge"])]
#[derive(Clone, Debug, PartialEq)]
pub struct RoundPendingChallengeEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub round_id: u64,
    pub median_additional_m3: i128,
    pub evidence_cid: String,
    pub challenge_ends_at: u64,
}

#[contractevent(topics = ["round_disputed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct RoundDisputedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub round_id: u64,
    pub challenger: Address,
    pub reason_cid: String,
}

#[contractevent(topics = ["round_finalized"])]
#[derive(Clone, Debug, PartialEq)]
pub struct RoundFinalizedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub round_id: u64,
    pub credits_minted: i128,
    pub nitrogen_removed_g: i128,
    pub phosphorus_removed_g: i128,
    pub evidence_cid: String,
    pub finalized_at: u64,
}

#[contractevent(topics = ["round_rejected"])]
#[derive(Clone, Debug, PartialEq)]
pub struct RoundRejectedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub round_id: u64,
    pub slashed_verifiers: u32,
}

#[contractevent(topics = ["verifier_slashed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct VerifierSlashedEvent {
    #[topic]
    pub verifier: Address,
    pub amount: i128,
    pub reason: u32,
}

#[contractevent(topics = ["verifier_staked"])]
#[derive(Clone, Debug, PartialEq)]
pub struct VerifierStakedEvent {
    #[topic]
    pub verifier: Address,
    pub amount: i128,
}

#[contractevent(topics = ["outlier_detected"])]
#[derive(Clone, Debug, PartialEq)]
pub struct OutlierDetectedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub verifier: Address,
    pub round_id: u64,
    pub reported_m3: i128,
    pub median_m3: i128,
    pub deviation_bps: u32,
}

#[contractevent(topics = ["contract_upgraded"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ContractUpgradedEvent {
    pub admin: Address,
    pub new_wasm_hash: BytesN<32>,
}

// ── Data Types ──

#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum RoundPhase {
    Commit = 0,
    Reveal = 1,
    PendingChallenge = 2,
    Disputed = 3,
    Finalized = 4,
    Rejected = 5,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct OracleConfig {
    pub min_verifiers: u32,
    pub max_verifiers: u32,
    pub commit_phase_secs: u64,
    pub min_reveal_ledgers: u32,
    pub max_reveal_ledgers: u32,
    /// Duration (seconds) after consensus during which anyone can dispute a claim before minting.
    pub challenge_window_secs: u64,
    /// Maximum allowed deviation (in bps) of an individual reveal from the median for
    /// informational auditing / future tightening (default 1000 = 10%).
    pub max_deviation_bps: u32,
    /// Minimum SEP-41 staking token collateral required per active verifier (0 = disabled).
    pub min_stake: i128,
    pub unstake_cooldown_secs: u64,
    /// Slash percentage in bps for missed reveals / upheld disputes (max 5000 = 50%).
    pub slash_pct_bps: u32,
    pub min_slash_amount: i128,
    pub max_slash_amount: i128,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RevealParams {
    pub nonce: u64,
    /// Net additional volumetric water benefit in 7-decimal stroops (`10_000_000` = 1 m³).
    /// Must be `>= 0`. When ecological quality gates fail off-chain, verifiers submit `0`.
    pub net_additional_m3: i128,
    /// Verified co-benefit nitrogen load reduction in grams (non-negative metadata).
    pub nitrogen_removed_g: i128,
    /// Verified co-benefit phosphorus load reduction in grams (non-negative metadata).
    pub phosphorus_removed_g: i128,
    /// IPFS CIDv1 pointing to the deterministic VWBA v2.0 MRV Evidence Bundle.
    pub evidence_cid: String,
    /// 32-byte secret salt chosen by the verifier at commit time.
    pub salt: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RevealedEntry {
    pub verifier: Address,
    pub net_additional_m3: i128,
    pub nitrogen_removed_g: i128,
    pub phosphorus_removed_g: i128,
    pub evidence_cid: String,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CommitRecord {
    pub commitment: BytesN<32>,
    pub nonce: u64,
    pub committed_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RoundState {
    pub round_id: u64,
    pub project_id: BytesN<32>,
    pub period_start: u64,
    pub period_end: u64,
    pub methodology_hash: BytesN<32>,
    pub phase: RoundPhase,
    pub opened_at: u64,
    pub reveal_opened_ledger: u32,
    pub challenge_ends_at: u64,
    pub reveals: Vec<RevealedEntry>,
    pub proposed_additional_m3: i128,
    pub proposed_nitrogen_g: i128,
    pub proposed_phosphorus_g: i128,
    pub proposed_evidence_cid: String,
    pub dispute_challenger: Option<Address>,
    pub dispute_reason_cid: String,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct VerifiedClaim {
    pub round_id: u64,
    pub project_id: BytesN<32>,
    pub period_start: u64,
    pub period_end: u64,
    pub methodology_hash: BytesN<32>,
    pub credits_minted: i128,
    pub nitrogen_removed_g: i128,
    pub phosphorus_removed_g: i128,
    pub evidence_cid: String,
    pub verifier_count: u32,
    pub finalized_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct StakeInfo {
    pub amount: i128,
    pub unstake_amount: i128,
    pub unstake_available_at: u64,
}

#[contracttype]
pub enum DataKey {
    // Instance
    Admin,
    PauseGuardian,
    ProjectRegistry,
    StakingToken,
    Treasury,
    Config,
    Paused,
    VerifierList,
    // Persistent
    VerifierActive(Address),
    VerifierStake(Address),
    VerifierNonce(BytesN<32>, Address),
    VerifierMissedReveals(Address),
    VerifierFinalizedCount(Address),
    ProjectRoundCount(BytesN<32>),
    ActiveRound(BytesN<32>),
    LastFinalizedPeriodEnd(BytesN<32>),
    Round(BytesN<32>, u64),
    Commitment(BytesN<32>, u64, Address),
    RevealedFlag(BytesN<32>, u64, Address),
    ClaimHistoryCount(BytesN<32>),
    ClaimAt(BytesN<32>, u64),
}

// ── Deterministic Commitment & Median Helpers ──

/// Canonical SHA-256 commitment preimage used by both on-chain verification and
/// off-chain verifier nodes:
/// `SHA-256(project_id || round_id_be8 || nonce_be8 || net_additional_m3_be16 ||
///          nitrogen_removed_g_be16 || phosphorus_removed_g_be16 ||
///          sha256(evidence_cid) || salt)`
pub fn compute_commitment(
    e: &Env,
    project_id: &BytesN<32>,
    round_id: u64,
    nonce: u64,
    net_additional_m3: i128,
    nitrogen_removed_g: i128,
    phosphorus_removed_g: i128,
    evidence_cid: &String,
    salt: &BytesN<32>,
) -> BytesN<32> {
    let cid_len = evidence_cid.len() as usize;
    if cid_len == 0 || cid_len > 128 {
        panic!("invalid evidence_cid length");
    }
    let mut cid_buf = [0u8; 128];
    evidence_cid.copy_into_slice(&mut cid_buf[..cid_len]);
    let cid_hash: BytesN<32> = e
        .crypto()
        .sha256(&Bytes::from_slice(e, &cid_buf[..cid_len]))
        .into();

    let mut data = Bytes::new(e);
    data.append(&Bytes::from_slice(e, &project_id.to_array()));
    data.append(&Bytes::from_array(e, &round_id.to_be_bytes()));
    data.append(&Bytes::from_array(e, &nonce.to_be_bytes()));
    data.append(&Bytes::from_array(e, &net_additional_m3.to_be_bytes()));
    data.append(&Bytes::from_array(e, &nitrogen_removed_g.to_be_bytes()));
    data.append(&Bytes::from_array(e, &phosphorus_removed_g.to_be_bytes()));
    data.append(&Bytes::from_slice(e, &cid_hash.to_array()));
    data.append(&Bytes::from_slice(e, &salt.to_array()));

    e.crypto().sha256(&data).into()
}

fn median_i128(values: &Vec<i128>) -> i128 {
    let n = values.len() as usize;
    if n == 0 {
        panic!("empty median input");
    }
    if n > MAX_VERIFIERS_HARD_LIMIT as usize {
        panic!("median input exceeds verifier buffer capacity");
    }
    let mut buf = [0i128; MAX_VERIFIERS_HARD_LIMIT as usize];
    for (i, slot) in buf.iter_mut().take(n).enumerate() {
        *slot = values.get(i as u32).unwrap();
    }
    // Insertion sort in-place (zero host calls)
    for i in 1..n {
        let key = buf[i];
        let mut j = i;
        while j > 0 && buf[j - 1] > key {
            buf[j] = buf[j - 1];
            j -= 1;
        }
        buf[j] = key;
    }
    if n % 2 == 1 {
        buf[n / 2]
    } else {
        // Overflow-safe midpoint average
        let a = buf[n / 2 - 1];
        let b = buf[n / 2];
        a + (b - a) / 2
    }
}

fn consensus_evidence_cid(e: &Env, reveals: &Vec<RevealedEntry>) -> String {
    let n = reveals.len();
    let mut best_cid = reveals.get(0).unwrap().evidence_cid;
    let mut best_count: u32 = 0;

    for i in 0..n {
        let candidate = reveals.get(i).unwrap().evidence_cid;
        let mut count: u32 = 0;
        for j in 0..n {
            if reveals.get(j).unwrap().evidence_cid == candidate {
                count += 1;
            }
        }
        if count > best_count {
            best_count = count;
            best_cid = candidate;
        }
    }
    if best_cid.is_empty() {
        return String::from_str(e, "");
    }
    best_cid
}

// ── Internal Storage Helpers ──

fn has_admin(e: &Env) -> bool {
    e.storage().instance().has(&DataKey::Admin)
}

fn read_admin(e: &Env) -> Address {
    e.storage().instance().get(&DataKey::Admin).unwrap()
}

fn require_admin(e: &Env, admin: &Address) {
    admin.require_auth();
    if *admin != read_admin(e) {
        panic!("unauthorized");
    }
}

fn is_paused(e: &Env) -> bool {
    e.storage()
        .instance()
        .get(&DataKey::Paused)
        .unwrap_or(false)
}

fn require_not_paused(e: &Env) {
    if is_paused(e) {
        panic!("oracle is paused");
    }
}

fn read_config(e: &Env) -> OracleConfig {
    e.storage().instance().get(&DataKey::Config).unwrap()
}

fn read_verifiers(e: &Env) -> Vec<Address> {
    e.storage()
        .instance()
        .get(&DataKey::VerifierList)
        .unwrap_or_else(|| Vec::new(e))
}

fn read_stake(e: &Env, verifier: &Address) -> StakeInfo {
    e.storage()
        .persistent()
        .get(&DataKey::VerifierStake(verifier.clone()))
        .unwrap_or(StakeInfo {
            amount: 0,
            unstake_amount: 0,
            unstake_available_at: 0,
        })
}

fn write_stake(e: &Env, verifier: &Address, info: &StakeInfo) {
    let key = DataKey::VerifierStake(verifier.clone());
    e.storage().persistent().set(&key, info);
    extend_persistent_ttl(e, &key);
}

fn require_active_verifier(e: &Env, verifier: &Address, config: &OracleConfig) {
    let active: bool = e
        .storage()
        .persistent()
        .get(&DataKey::VerifierActive(verifier.clone()))
        .unwrap_or(false);
    if !active {
        panic!("verifier not active");
    }
    if config.min_stake > 0 && read_stake(e, verifier).amount < config.min_stake {
        panic!("insufficient verifier stake");
    }
}

fn apply_proportional_slash(
    e: &Env,
    verifier: &Address,
    config: &OracleConfig,
    reason: u32,
) -> i128 {
    let mut stake = read_stake(e, verifier);
    if stake.amount <= 0 || config.slash_pct_bps == 0 {
        return 0;
    }
    let raw = stake
        .amount
        .checked_mul(config.slash_pct_bps as i128)
        .expect("slash overflow")
        / BPS_DENOMINATOR;
    let clamped = raw
        .max(config.min_slash_amount)
        .min(config.max_slash_amount);
    let slash_amt = clamped.min(stake.amount);
    if slash_amt <= 0 {
        return 0;
    }

    stake.amount -= slash_amt;
    if stake.unstake_amount > stake.amount {
        stake.unstake_amount = stake.amount;
    }
    write_stake(e, verifier, &stake);

    let staking_token: Address = e.storage().instance().get(&DataKey::StakingToken).unwrap();
    let treasury: Address = e.storage().instance().get(&DataKey::Treasury).unwrap();
    let token = TokenClient::new(e, &staking_token);
    token.transfer(&e.current_contract_address(), &treasury, &slash_amt);

    VerifierSlashedEvent {
        verifier: verifier.clone(),
        amount: slash_amt,
        reason,
    }
    .publish(e);

    slash_amt
}

#[contract]
pub struct MrvOracle;

#[contractimpl]
impl MrvOracle {
    /// Initialize the VWBA v2.0 MRV Attestation & Dispute Oracle.
    pub fn initialize(
        e: Env,
        admin: Address,
        project_registry: Address,
        staking_token: Address,
        treasury: Address,
        pause_guardian: Option<Address>,
    ) {
        if has_admin(&e) {
            panic!("already initialized");
        }
        let default_config = OracleConfig {
            min_verifiers: 3,
            max_verifiers: 10,
            commit_phase_secs: 300,
            min_reveal_ledgers: 1,
            max_reveal_ledgers: 1_000,
            challenge_window_secs: 3_600,
            max_deviation_bps: 1_000,
            min_stake: 0,
            unstake_cooldown_secs: 86_400,
            slash_pct_bps: 1_000,
            min_slash_amount: 0,
            max_slash_amount: i128::MAX,
        };
        e.storage().instance().set(&DataKey::Admin, &admin);
        e.storage()
            .instance()
            .set(&DataKey::ProjectRegistry, &project_registry);
        e.storage()
            .instance()
            .set(&DataKey::StakingToken, &staking_token);
        e.storage().instance().set(&DataKey::Treasury, &treasury);
        if let Some(g) = pause_guardian {
            e.storage().instance().set(&DataKey::PauseGuardian, &g);
        }
        e.storage()
            .instance()
            .set(&DataKey::Config, &default_config);
        e.storage().instance().set(&DataKey::Paused, &false);
        e.storage()
            .instance()
            .set(&DataKey::VerifierList, &Vec::<Address>::new(&e));
        extend_instance_ttl(&e);
    }

    /// Expose deterministic commitment hash so off-chain verifiers never drift on encoding.
    pub fn commitment_hash(
        e: Env,
        project_id: BytesN<32>,
        round_id: u64,
        nonce: u64,
        net_additional_m3: i128,
        nitrogen_removed_g: i128,
        phosphorus_removed_g: i128,
        evidence_cid: String,
        salt: BytesN<32>,
    ) -> BytesN<32> {
        compute_commitment(
            &e,
            &project_id,
            round_id,
            nonce,
            net_additional_m3,
            nitrogen_removed_g,
            phosphorus_removed_g,
            &evidence_cid,
            &salt,
        )
    }

    // ── Config & Emergency Controls ──

    pub fn update_config(e: Env, admin: Address, config: OracleConfig) {
        require_admin(&e, &admin);
        if config.min_verifiers == 0 || config.min_verifiers > config.max_verifiers {
            panic!("invalid verifier bounds");
        }
        if config.max_verifiers > MAX_VERIFIERS_HARD_LIMIT {
            panic!("max_verifiers exceeds hard limit");
        }
        if config.max_reveal_ledgers < config.min_reveal_ledgers {
            panic!("invalid reveal ledger window");
        }
        if config.slash_pct_bps > MAX_SLASH_BPS {
            panic!("slash_pct_bps exceeds 50%");
        }
        if config.min_slash_amount < 0 || config.min_slash_amount > config.max_slash_amount {
            panic!("invalid slash bounds");
        }
        if config.min_stake < 0 {
            panic!("min_stake must be non-negative");
        }
        e.storage().instance().set(&DataKey::Config, &config);
        extend_instance_ttl(&e);
    }

    pub fn get_config(e: Env) -> OracleConfig {
        read_config(&e)
    }

    pub fn set_project_registry(e: Env, admin: Address, project_registry: Address) {
        require_admin(&e, &admin);
        e.storage()
            .instance()
            .set(&DataKey::ProjectRegistry, &project_registry);
        extend_instance_ttl(&e);
    }

    pub fn transfer_admin(e: Env, admin: Address, new_admin: Address) {
        require_admin(&e, &admin);
        e.storage().instance().set(&DataKey::Admin, &new_admin);
        extend_instance_ttl(&e);
    }

    pub fn upgrade(e: Env, admin: Address, new_wasm_hash: BytesN<32>) {
        require_admin(&e, &admin);
        extend_instance_ttl(&e);
        e.deployer()
            .update_current_contract(soroban_sdk::ContractExecutable::Wasm(new_wasm_hash.clone()));
        ContractUpgradedEvent {
            admin,
            new_wasm_hash,
        }
        .publish(&e);
    }

    pub fn pause(e: Env, caller: Address) {
        caller.require_auth();
        let admin = read_admin(&e);
        let guardian: Option<Address> = e.storage().instance().get(&DataKey::PauseGuardian);
        if caller != admin && guardian.as_ref() != Some(&caller) {
            panic!("unauthorized");
        }
        e.storage().instance().set(&DataKey::Paused, &true);
    }

    pub fn unpause(e: Env, caller: Address) {
        caller.require_auth();
        let admin = read_admin(&e);
        let guardian: Option<Address> = e.storage().instance().get(&DataKey::PauseGuardian);
        if caller != admin && guardian.as_ref() != Some(&caller) {
            panic!("unauthorized");
        }
        e.storage().instance().set(&DataKey::Paused, &false);
    }

    pub fn paused(e: Env) -> bool {
        is_paused(&e)
    }

    // ── Verifier Accreditation & Staking ──

    pub fn stake(e: Env, verifier: Address, amount: i128) {
        verifier.require_auth();
        if amount <= 0 {
            panic!("stake amount must be positive");
        }
        extend_instance_ttl(&e);
        let staking_token: Address = e.storage().instance().get(&DataKey::StakingToken).unwrap();
        let token = TokenClient::new(&e, &staking_token);
        token.transfer(&verifier, e.current_contract_address(), &amount);

        let mut info = read_stake(&e, &verifier);
        info.amount = info.amount.checked_add(amount).expect("stake overflow");
        info.unstake_amount = 0;
        info.unstake_available_at = 0;
        write_stake(&e, &verifier, &info);

        VerifierStakedEvent { verifier, amount }.publish(&e);
    }

    pub fn request_unstake(e: Env, verifier: Address, amount: i128) {
        verifier.require_auth();
        if amount <= 0 {
            panic!("unstake amount must be positive");
        }
        let config = read_config(&e);
        let mut info = read_stake(&e, &verifier);
        if amount > info.amount {
            panic!("insufficient stake");
        }
        let active: bool = e
            .storage()
            .persistent()
            .get(&DataKey::VerifierActive(verifier.clone()))
            .unwrap_or(false);
        if active && info.amount - amount < config.min_stake {
            panic!("active verifier must maintain min_stake");
        }
        info.unstake_amount = amount;
        info.unstake_available_at = e
            .ledger()
            .timestamp()
            .saturating_add(config.unstake_cooldown_secs);
        write_stake(&e, &verifier, &info);
    }

    pub fn claim_unstake(e: Env, verifier: Address) {
        verifier.require_auth();
        let mut info = read_stake(&e, &verifier);
        if info.unstake_amount <= 0 {
            panic!("no pending unstake");
        }
        if e.ledger().timestamp() < info.unstake_available_at {
            panic!("unstake cooldown not elapsed");
        }
        let withdraw = info.unstake_amount.min(info.amount);
        info.amount -= withdraw;
        info.unstake_amount = 0;
        info.unstake_available_at = 0;
        write_stake(&e, &verifier, &info);

        let staking_token: Address = e.storage().instance().get(&DataKey::StakingToken).unwrap();
        let token = TokenClient::new(&e, &staking_token);
        token.transfer(&e.current_contract_address(), &verifier, &withdraw);
    }

    pub fn add_verifier(e: Env, admin: Address, verifier: Address) {
        require_admin(&e, &admin);
        extend_instance_ttl(&e);
        let config = read_config(&e);
        if config.min_stake > 0 && read_stake(&e, &verifier).amount < config.min_stake {
            panic!("insufficient stake to become verifier");
        }
        let mut list = read_verifiers(&e);
        if list.contains(&verifier) {
            panic!("verifier already registered");
        }
        if list.len() >= config.max_verifiers {
            panic!("max verifiers reached");
        }
        list.push_back(verifier.clone());
        e.storage().instance().set(&DataKey::VerifierList, &list);
        let key = DataKey::VerifierActive(verifier);
        e.storage().persistent().set(&key, &true);
        extend_persistent_ttl(&e, &key);
    }

    pub fn remove_verifier(e: Env, admin: Address, verifier: Address) {
        require_admin(&e, &admin);
        extend_instance_ttl(&e);
        let key = DataKey::VerifierActive(verifier.clone());
        e.storage().persistent().set(&key, &false);
        extend_persistent_ttl(&e, &key);

        let list = read_verifiers(&e);
        let mut updated = Vec::new(&e);
        for i in 0..list.len() {
            let v = list.get(i).unwrap();
            if v != verifier {
                updated.push_back(v);
            }
        }
        e.storage().instance().set(&DataKey::VerifierList, &updated);
    }

    pub fn is_verifier_active(e: Env, verifier: Address) -> bool {
        e.storage()
            .persistent()
            .get(&DataKey::VerifierActive(verifier))
            .unwrap_or(false)
    }

    pub fn get_verifiers(e: Env) -> Vec<Address> {
        read_verifiers(&e)
    }

    pub fn get_stake(e: Env, verifier: Address) -> StakeInfo {
        read_stake(&e, &verifier)
    }

    pub fn get_verifier_nonce(e: Env, project_id: BytesN<32>, verifier: Address) -> u64 {
        e.storage()
            .persistent()
            .get(&DataKey::VerifierNonce(project_id, verifier))
            .unwrap_or(0)
    }

    // ── Commit-Reveal MRV Claim Lifecycle ──

    /// Open a new MRV reporting round for an active watershed project.
    /// Callable by admin or any active accredited verifier.
    pub fn open_round(
        e: Env,
        caller: Address,
        project_id: BytesN<32>,
        period_start: u64,
        period_end: u64,
        methodology_hash: BytesN<32>,
    ) -> u64 {
        caller.require_auth();
        require_not_paused(&e);
        extend_instance_ttl(&e);

        let config = read_config(&e);
        if caller != read_admin(&e) {
            require_active_verifier(&e, &caller, &config);
        }
        if period_end <= period_start {
            panic!("period_end must be after period_start");
        }

        // Verify project exists and is active in project_registry
        let project = Self::fetch_project(&e, &project_id);
        if project.status != String::from_str(&e, "active") {
            panic!("project is not active");
        }

        let active_key = DataKey::ActiveRound(project_id.clone());
        if e.storage().persistent().has(&active_key) {
            panic!("project already has an active MRV round");
        }

        let last_end_key = DataKey::LastFinalizedPeriodEnd(project_id.clone());
        if let Some(last_end) = e.storage().persistent().get::<_, u64>(&last_end_key) {
            if period_start < last_end {
                panic!("overlapping MRV reporting period");
            }
        }

        let cnt_key = DataKey::ProjectRoundCount(project_id.clone());
        let round_id: u64 = e.storage().persistent().get(&cnt_key).unwrap_or(0) + 1;
        e.storage().persistent().set(&cnt_key, &round_id);
        extend_persistent_ttl(&e, &cnt_key);
        e.storage().persistent().set(&active_key, &round_id);
        extend_persistent_ttl(&e, &active_key);

        let round = RoundState {
            round_id,
            project_id: project_id.clone(),
            period_start,
            period_end,
            methodology_hash: methodology_hash.clone(),
            phase: RoundPhase::Commit,
            opened_at: e.ledger().timestamp(),
            reveal_opened_ledger: 0,
            challenge_ends_at: 0,
            reveals: Vec::new(&e),
            proposed_additional_m3: 0,
            proposed_nitrogen_g: 0,
            proposed_phosphorus_g: 0,
            proposed_evidence_cid: String::from_str(&e, ""),
            dispute_challenger: None,
            dispute_reason_cid: String::from_str(&e, ""),
        };

        let round_key = DataKey::Round(project_id.clone(), round_id);
        e.storage().persistent().set(&round_key, &round);
        extend_persistent_ttl(&e, &round_key);

        RoundOpenedEvent {
            project_id,
            round_id,
            period_start,
            period_end,
            methodology_hash,
        }
        .publish(&e);

        round_id
    }

    /// Phase 1 (Commit): Verifier commits SHA-256 hash of their VWBA MRV assessment.
    pub fn commit_claim(
        e: Env,
        verifier: Address,
        project_id: BytesN<32>,
        round_id: u64,
        nonce: u64,
        commitment: BytesN<32>,
    ) {
        verifier.require_auth();
        require_not_paused(&e);
        extend_instance_ttl(&e);

        let config = read_config(&e);
        require_active_verifier(&e, &verifier, &config);

        let round_key = DataKey::Round(project_id.clone(), round_id);
        let round: RoundState = e
            .storage()
            .persistent()
            .get(&round_key)
            .expect("round not found");
        if round.phase != RoundPhase::Commit {
            panic!("round is not in commit phase");
        }

        let commit_key = DataKey::Commitment(project_id.clone(), round_id, verifier.clone());
        if e.storage().persistent().has(&commit_key) {
            panic!("already committed for this round");
        }

        let nonce_key = DataKey::VerifierNonce(project_id.clone(), verifier.clone());
        let last_nonce: u64 = e.storage().persistent().get(&nonce_key).unwrap_or(0);
        if nonce != last_nonce + 1 {
            panic!("invalid nonce");
        }
        e.storage().persistent().set(&nonce_key, &nonce);
        extend_persistent_ttl(&e, &nonce_key);

        let rec = CommitRecord {
            commitment: commitment.clone(),
            nonce,
            committed_at: e.ledger().timestamp(),
        };
        e.storage().persistent().set(&commit_key, &rec);
        extend_persistent_ttl(&e, &commit_key);

        ClaimCommittedEvent {
            project_id,
            verifier,
            round_id,
            nonce,
            commitment,
        }
        .publish(&e);
    }

    /// Transition round from Commit → Reveal once `commit_phase_secs` have elapsed.
    pub fn begin_reveal(e: Env, project_id: BytesN<32>, round_id: u64) {
        require_not_paused(&e);
        let config = read_config(&e);
        let round_key = DataKey::Round(project_id, round_id);
        let mut round: RoundState = e
            .storage()
            .persistent()
            .get(&round_key)
            .expect("round not found");
        if round.phase != RoundPhase::Commit {
            panic!("round is not in commit phase");
        }
        if e.ledger().timestamp() < round.opened_at.saturating_add(config.commit_phase_secs) {
            panic!("commit phase not yet elapsed");
        }
        round.phase = RoundPhase::Reveal;
        round.reveal_opened_ledger = e.ledger().sequence();
        e.storage().persistent().set(&round_key, &round);
        extend_persistent_ttl(&e, &round_key);
    }

    /// Phase 2 (Reveal): Verifier reveals their VWBA MRV assessment and salt.
    /// Once `min_verifiers` valid reveals arrive, median consensus is computed and
    /// the round enters `PendingChallenge` for the configured dispute window.
    pub fn reveal_claim(
        e: Env,
        verifier: Address,
        project_id: BytesN<32>,
        round_id: u64,
        params: RevealParams,
    ) -> RoundPhase {
        verifier.require_auth();
        require_not_paused(&e);
        extend_instance_ttl(&e);

        let config = read_config(&e);
        require_active_verifier(&e, &verifier, &config);

        if params.net_additional_m3 < 0
            || params.nitrogen_removed_g < 0
            || params.phosphorus_removed_g < 0
        {
            panic!("MRV quantities must be non-negative");
        }
        if params.evidence_cid.is_empty() || params.evidence_cid.len() > 128 {
            panic!("invalid evidence_cid");
        }

        let round_key = DataKey::Round(project_id.clone(), round_id);
        let mut round: RoundState = e
            .storage()
            .persistent()
            .get(&round_key)
            .expect("round not found");
        if round.phase != RoundPhase::Reveal {
            panic!("round is not in reveal phase");
        }

        let cur_ledger = e.ledger().sequence();
        let min_ledger = round
            .reveal_opened_ledger
            .saturating_add(config.min_reveal_ledgers);
        let max_ledger = round
            .reveal_opened_ledger
            .saturating_add(config.max_reveal_ledgers);
        if cur_ledger < min_ledger {
            panic!("reveal submitted before reveal window opened");
        }
        if cur_ledger > max_ledger {
            panic!("reveal window has closed");
        }

        let commit_key = DataKey::Commitment(project_id.clone(), round_id, verifier.clone());
        let commit_rec: CommitRecord = e
            .storage()
            .persistent()
            .get(&commit_key)
            .expect("no commitment found");
        if params.nonce != commit_rec.nonce {
            panic!("nonce mismatch with commitment");
        }

        let rev_key = DataKey::RevealedFlag(project_id.clone(), round_id, verifier.clone());
        if e.storage().persistent().get(&rev_key).unwrap_or(false) {
            panic!("already revealed");
        }

        let expected = compute_commitment(
            &e,
            &project_id,
            round_id,
            params.nonce,
            params.net_additional_m3,
            params.nitrogen_removed_g,
            params.phosphorus_removed_g,
            &params.evidence_cid,
            &params.salt,
        );
        if expected != commit_rec.commitment {
            panic!("hash mismatch: revealed values do not match commitment");
        }

        e.storage().persistent().set(&rev_key, &true);
        extend_persistent_ttl(&e, &rev_key);

        round.reveals.push_back(RevealedEntry {
            verifier: verifier.clone(),
            net_additional_m3: params.net_additional_m3,
            nitrogen_removed_g: params.nitrogen_removed_g,
            phosphorus_removed_g: params.phosphorus_removed_g,
            evidence_cid: params.evidence_cid.clone(),
        });

        ClaimRevealedEvent {
            project_id: project_id.clone(),
            verifier,
            round_id,
            net_additional_m3: params.net_additional_m3,
            evidence_cid: params.evidence_cid,
        }
        .publish(&e);

        if round.reveals.len() >= config.min_verifiers {
            Self::compute_consensus_and_enter_challenge(&e, &mut round, &config, false);
        }

        let phase = round.phase;
        e.storage().persistent().set(&round_key, &round);
        extend_persistent_ttl(&e, &round_key);
        phase
    }

    /// Challenge a `PendingChallenge` round before finalization by citing an IPFS
    /// fraud-proof / discrepancy report CID. Halts minting until admin/governance resolves.
    pub fn dispute_round(
        e: Env,
        challenger: Address,
        project_id: BytesN<32>,
        round_id: u64,
        reason_cid: String,
    ) {
        challenger.require_auth();
        if reason_cid.is_empty() || reason_cid.len() > 128 {
            panic!("invalid reason_cid");
        }
        let round_key = DataKey::Round(project_id.clone(), round_id);
        let mut round: RoundState = e
            .storage()
            .persistent()
            .get(&round_key)
            .expect("round not found");
        if round.phase != RoundPhase::PendingChallenge {
            panic!("round is not in challenge window");
        }
        if e.ledger().timestamp() >= round.challenge_ends_at {
            panic!("challenge window has elapsed");
        }
        round.phase = RoundPhase::Disputed;
        round.dispute_challenger = Some(challenger.clone());
        round.dispute_reason_cid = reason_cid.clone();
        e.storage().persistent().set(&round_key, &round);
        extend_persistent_ttl(&e, &round_key);

        RoundDisputedEvent {
            project_id,
            round_id,
            challenger,
            reason_cid,
        }
        .publish(&e);
    }

    /// Resolve a disputed round (Protocol Council / admin only).
    /// - If `uphold_dispute == true`: marks round `Rejected` (0 credits minted) and
    ///   optionally slashes all verifiers who revealed fraudulent data.
    /// - If `uphold_dispute == false`: dismisses the dispute and immediately finalizes
    ///   and mints the verified credits.
    pub fn resolve_dispute(
        e: Env,
        admin: Address,
        project_id: BytesN<32>,
        round_id: u64,
        uphold_dispute: bool,
        slash_verifiers: bool,
    ) -> Option<VerifiedClaim> {
        require_admin(&e, &admin);
        extend_instance_ttl(&e);
        let config = read_config(&e);
        let round_key = DataKey::Round(project_id.clone(), round_id);
        let mut round: RoundState = e
            .storage()
            .persistent()
            .get(&round_key)
            .expect("round not found");
        if round.phase != RoundPhase::Disputed {
            panic!("round is not disputed");
        }

        if uphold_dispute {
            round.phase = RoundPhase::Rejected;
            e.storage()
                .persistent()
                .remove(&DataKey::ActiveRound(project_id.clone()));
            let mut slashed_count: u32 = 0;
            if slash_verifiers {
                for i in 0..round.reveals.len() {
                    let v = round.reveals.get(i).unwrap().verifier;
                    if apply_proportional_slash(&e, &v, &config, 2) > 0 {
                        slashed_count += 1;
                    }
                }
            }
            e.storage().persistent().set(&round_key, &round);
            extend_persistent_ttl(&e, &round_key);
            RoundRejectedEvent {
                project_id,
                round_id,
                slashed_verifiers: slashed_count,
            }
            .publish(&e);
            None
        } else {
            let claim = Self::execute_finalization(&e, &mut round, &config);
            e.storage().persistent().set(&round_key, &round);
            extend_persistent_ttl(&e, &round_key);
            Some(claim)
        }
    }

    /// Phase 3 (Finalize): Callable by anyone once the challenge window has elapsed
    /// (for `PendingChallenge`) or once `max_reveal_ledgers` has elapsed (to penalize
    /// non-revealers and reject an under-subscribed round).
    pub fn finalize_round(e: Env, project_id: BytesN<32>, round_id: u64) -> Option<VerifiedClaim> {
        require_not_paused(&e);
        extend_instance_ttl(&e);
        let config = read_config(&e);
        let round_key = DataKey::Round(project_id.clone(), round_id);
        let mut round: RoundState = e
            .storage()
            .persistent()
            .get(&round_key)
            .expect("round not found");

        match round.phase {
            RoundPhase::PendingChallenge => {
                if e.ledger().timestamp() < round.challenge_ends_at {
                    panic!("challenge window not yet elapsed");
                }
                Self::penalize_non_revealers(&e, &project_id, round_id, &config);
                let claim = Self::execute_finalization(&e, &mut round, &config);
                e.storage().persistent().set(&round_key, &round);
                extend_persistent_ttl(&e, &round_key);
                Some(claim)
            }
            RoundPhase::Reveal => {
                let max_ledger = round
                    .reveal_opened_ledger
                    .saturating_add(config.max_reveal_ledgers);
                if e.ledger().sequence() <= max_ledger {
                    panic!("reveal window still open");
                }
                Self::penalize_non_revealers(&e, &project_id, round_id, &config);
                if round.reveals.len() >= config.min_verifiers {
                    Self::compute_consensus_and_enter_challenge(&e, &mut round, &config, true);
                    e.storage().persistent().set(&round_key, &round);
                    extend_persistent_ttl(&e, &round_key);
                    None
                } else {
                    round.phase = RoundPhase::Rejected;
                    e.storage()
                        .persistent()
                        .remove(&DataKey::ActiveRound(project_id.clone()));
                    e.storage().persistent().set(&round_key, &round);
                    extend_persistent_ttl(&e, &round_key);
                    RoundRejectedEvent {
                        project_id,
                        round_id,
                        slashed_verifiers: 0,
                    }
                    .publish(&e);
                    None
                }
            }
            _ => panic!("round cannot be finalized in current phase"),
        }
    }

    // ── Read-Only Queries ──

    pub fn get_round(e: Env, project_id: BytesN<32>, round_id: u64) -> Option<RoundState> {
        let key = DataKey::Round(project_id, round_id);
        let r: Option<RoundState> = e.storage().persistent().get(&key);
        if r.is_some() {
            extend_persistent_ttl(&e, &key);
        }
        r
    }

    pub fn get_active_round(e: Env, project_id: BytesN<32>) -> Option<u64> {
        let key = DataKey::ActiveRound(project_id);
        let active: Option<u64> = e.storage().persistent().get(&key);
        if active.is_some() {
            extend_persistent_ttl(&e, &key);
        }
        active
    }

    pub fn get_last_finalized_period_end(e: Env, project_id: BytesN<32>) -> u64 {
        e.storage()
            .persistent()
            .get(&DataKey::LastFinalizedPeriodEnd(project_id))
            .unwrap_or(0)
    }

    pub fn project_round_count(e: Env, project_id: BytesN<32>) -> u64 {
        e.storage()
            .persistent()
            .get(&DataKey::ProjectRoundCount(project_id))
            .unwrap_or(0)
    }

    pub fn claim_history_count(e: Env, project_id: BytesN<32>) -> u64 {
        e.storage()
            .persistent()
            .get(&DataKey::ClaimHistoryCount(project_id))
            .unwrap_or(0)
    }

    pub fn get_claim_history(
        e: Env,
        project_id: BytesN<32>,
        offset: u64,
        limit: u32,
    ) -> Vec<VerifiedClaim> {
        let total = Self::claim_history_count(e.clone(), project_id.clone());
        let end = offset.saturating_add(limit as u64).min(total);
        let mut out = Vec::new(&e);
        for pos in offset..end {
            if let Some(c) = e
                .storage()
                .persistent()
                .get::<_, VerifiedClaim>(&DataKey::ClaimAt(project_id.clone(), pos))
            {
                out.push_back(c);
            }
        }
        out
    }

    // ── Internal Helpers ──

    fn fetch_project(e: &Env, project_id: &BytesN<32>) -> ProjectInfo {
        let registry: Address = e
            .storage()
            .instance()
            .get(&DataKey::ProjectRegistry)
            .unwrap();
        let opt: Option<ProjectInfo> = e.invoke_contract(
            &registry,
            &Symbol::new(e, "get_project"),
            vec![e, project_id.clone().to_val()],
        );
        opt.expect("project not registered")
    }

    fn compute_consensus_and_enter_challenge(
        e: &Env,
        round: &mut RoundState,
        config: &OracleConfig,
        window_closed: bool,
    ) {
        let mut vol_vals = Vec::new(e);
        for i in 0..round.reveals.len() {
            vol_vals.push_back(round.reveals.get(i).unwrap().net_additional_m3);
        }
        let raw_median_m3 = median_i128(&vol_vals);

        let consensus_reveals = if config.max_deviation_bps > 0 && raw_median_m3 > 0 {
            let mut inliers = Vec::new(e);
            let mut outliers: Vec<(RevealedEntry, u32)> = Vec::new(e);

            for i in 0..round.reveals.len() {
                let entry = round.reveals.get(i).unwrap();
                let diff = (entry.net_additional_m3 - raw_median_m3).abs();
                let dev_i128 = diff.saturating_mul(BPS_DENOMINATOR) / raw_median_m3;
                let dev_bps = if dev_i128 > u32::MAX as i128 {
                    u32::MAX
                } else {
                    dev_i128 as u32
                };

                if dev_bps > config.max_deviation_bps {
                    outliers.push_back((entry, dev_bps));
                } else {
                    inliers.push_back(entry);
                }
            }

            if inliers.len() < config.min_verifiers {
                if !window_closed {
                    return;
                }
                let mut slashed_count: u32 = 0;
                for i in 0..outliers.len() {
                    let (outlier, dev_bps) = outliers.get(i).unwrap();
                    OutlierDetectedEvent {
                        project_id: round.project_id.clone(),
                        verifier: outlier.verifier.clone(),
                        round_id: round.round_id,
                        reported_m3: outlier.net_additional_m3,
                        median_m3: raw_median_m3,
                        deviation_bps: dev_bps,
                    }
                    .publish(e);
                    if apply_proportional_slash(e, &outlier.verifier, config, 1) > 0 {
                        slashed_count += 1;
                    }
                }
                round.phase = RoundPhase::Rejected;
                e.storage()
                    .persistent()
                    .remove(&DataKey::ActiveRound(round.project_id.clone()));
                RoundRejectedEvent {
                    project_id: round.project_id.clone(),
                    round_id: round.round_id,
                    slashed_verifiers: slashed_count,
                }
                .publish(e);
                return;
            }

            for i in 0..outliers.len() {
                let (outlier, dev_bps) = outliers.get(i).unwrap();
                OutlierDetectedEvent {
                    project_id: round.project_id.clone(),
                    verifier: outlier.verifier.clone(),
                    round_id: round.round_id,
                    reported_m3: outlier.net_additional_m3,
                    median_m3: raw_median_m3,
                    deviation_bps: dev_bps,
                }
                .publish(e);
                apply_proportional_slash(e, &outlier.verifier, config, 1);
            }

            inliers
        } else {
            round.reveals.clone()
        };

        let mut inlier_vol = Vec::new(e);
        let mut n_vals = Vec::new(e);
        let mut p_vals = Vec::new(e);
        for i in 0..consensus_reveals.len() {
            let entry = consensus_reveals.get(i).unwrap();
            inlier_vol.push_back(entry.net_additional_m3);
            n_vals.push_back(entry.nitrogen_removed_g);
            p_vals.push_back(entry.phosphorus_removed_g);
        }

        round.reveals = consensus_reveals;
        round.proposed_additional_m3 = median_i128(&inlier_vol);
        round.proposed_nitrogen_g = median_i128(&n_vals);
        round.proposed_phosphorus_g = median_i128(&p_vals);
        round.proposed_evidence_cid = consensus_evidence_cid(e, &round.reveals);
        round.phase = RoundPhase::PendingChallenge;
        round.challenge_ends_at = e
            .ledger()
            .timestamp()
            .saturating_add(config.challenge_window_secs);

        RoundPendingChallengeEvent {
            project_id: round.project_id.clone(),
            round_id: round.round_id,
            median_additional_m3: round.proposed_additional_m3,
            evidence_cid: round.proposed_evidence_cid.clone(),
            challenge_ends_at: round.challenge_ends_at,
        }
        .publish(e);
    }

    fn penalize_non_revealers(
        e: &Env,
        project_id: &BytesN<32>,
        round_id: u64,
        config: &OracleConfig,
    ) {
        let verifiers = read_verifiers(e);
        for i in 0..verifiers.len() {
            let v = verifiers.get(i).unwrap();
            let c_key = DataKey::Commitment(project_id.clone(), round_id, v.clone());
            let r_key = DataKey::RevealedFlag(project_id.clone(), round_id, v.clone());
            let committed = e.storage().persistent().has(&c_key);
            let revealed: bool = e.storage().persistent().get(&r_key).unwrap_or(false);
            if committed && !revealed {
                let miss_key = DataKey::VerifierMissedReveals(v.clone());
                let misses: u64 = e.storage().persistent().get(&miss_key).unwrap_or(0);
                e.storage().persistent().set(&miss_key, &(misses + 1));
                extend_persistent_ttl(e, &miss_key);
                apply_proportional_slash(e, &v, config, 3);
                e.storage().persistent().remove(&c_key);
            }
        }
    }

    fn execute_finalization(
        e: &Env,
        round: &mut RoundState,
        _config: &OracleConfig,
    ) -> VerifiedClaim {
        let project = Self::fetch_project(e, &round.project_id);
        if project.status != String::from_str(e, "active") {
            panic!("project is not active");
        }

        // Enforce single-claim bound against project's annual cap (token also enforces lifetime cap)
        if round.proposed_additional_m3 > project.annual_cap_m3 {
            panic!("claim exceeds project annual_cap_m3");
        }

        let credits_to_mint = round.proposed_additional_m3;
        if credits_to_mint > 0 {
            let mint_args: Vec<Val> = vec![
                e,
                e.current_contract_address().to_val(),
                project.owner.to_val(),
                credits_to_mint.into_val(e),
                round.round_id.into_val(e),
                round.proposed_evidence_cid.clone().to_val(),
            ];
            e.invoke_contract::<()>(
                &project.credit_token,
                &Symbol::new(e, "mint_verified"),
                mint_args,
            );
        }

        // Update verifier contribution counters
        for i in 0..round.reveals.len() {
            let v = round.reveals.get(i).unwrap().verifier;
            let cnt_key = DataKey::VerifierFinalizedCount(v);
            let cnt: u64 = e.storage().persistent().get(&cnt_key).unwrap_or(0);
            e.storage().persistent().set(&cnt_key, &(cnt + 1));
            extend_persistent_ttl(e, &cnt_key);
        }

        let finalized_at = e.ledger().timestamp();
        round.phase = RoundPhase::Finalized;
        e.storage()
            .persistent()
            .remove(&DataKey::ActiveRound(round.project_id.clone()));
        let last_end_key = DataKey::LastFinalizedPeriodEnd(round.project_id.clone());
        let prev_end: u64 = e.storage().persistent().get(&last_end_key).unwrap_or(0);
        let next_end = prev_end.max(round.period_end);
        e.storage().persistent().set(&last_end_key, &next_end);
        extend_persistent_ttl(e, &last_end_key);

        let claim = VerifiedClaim {
            round_id: round.round_id,
            project_id: round.project_id.clone(),
            period_start: round.period_start,
            period_end: round.period_end,
            methodology_hash: round.methodology_hash.clone(),
            credits_minted: credits_to_mint,
            nitrogen_removed_g: round.proposed_nitrogen_g,
            phosphorus_removed_g: round.proposed_phosphorus_g,
            evidence_cid: round.proposed_evidence_cid.clone(),
            verifier_count: round.reveals.len(),
            finalized_at,
        };

        let hist_cnt_key = DataKey::ClaimHistoryCount(round.project_id.clone());
        let pos: u64 = e.storage().persistent().get(&hist_cnt_key).unwrap_or(0);
        let hist_key = DataKey::ClaimAt(round.project_id.clone(), pos);
        e.storage().persistent().set(&hist_key, &claim);
        extend_persistent_ttl(e, &hist_key);
        e.storage().persistent().set(&hist_cnt_key, &(pos + 1));
        extend_persistent_ttl(e, &hist_cnt_key);

        RoundFinalizedEvent {
            project_id: round.project_id.clone(),
            round_id: round.round_id,
            credits_minted: credits_to_mint,
            nitrogen_removed_g: round.proposed_nitrogen_g,
            phosphorus_removed_g: round.proposed_phosphorus_g,
            evidence_cid: round.proposed_evidence_cid.clone(),
            finalized_at,
        }
        .publish(e);

        claim
    }
}
