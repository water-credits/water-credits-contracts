use credit_token::CreditTokenClient;
use governance::{
    Governance, GovernanceAction, GovernanceClient, GovernanceConfig, ProtocolAction,
};
use mrv_oracle::{MrvOracle, MrvOracleClient, OracleConfig, RevealParams, RoundPhase};
use project_registry::{ProjectRegistry, ProjectRegistryClient};
use retirement_registry::{RetirementRegistry, RetirementRegistryClient};
use shared::ONE_CREDIT;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{vec, Address, BytesN, Env, String, Symbol};

const CREDIT_TOKEN_WASM: &[u8] = include_bytes!(env!("CREDIT_TOKEN_WASM"));

fn deploy_full_stack() -> (
    Env,
    Address,
    Address,
    ProjectRegistryClient<'static>,
    MrvOracleClient<'static>,
    RetirementRegistryClient<'static>,
    GovernanceClient<'static>,
    Address,
) {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(1_750_000_000);
    e.ledger().set_sequence_number(100);

    let admin = Address::generate(&e);
    let treasury = Address::generate(&e);

    // Deploy a native Stellar Asset Contract (SAC) as the staking token (e.g., USDC/XLM)
    let sac = e.register_stellar_asset_contract_v2(admin.clone());
    let staking_token = sac.address();

    // Deploy core contracts
    let gov_id = e.register(Governance, ());
    let reg_id = e.register(ProjectRegistry, ());
    let orc_id = e.register(MrvOracle, ());
    let ret_id = e.register(RetirementRegistry, ());

    let gov = GovernanceClient::new(&e, &gov_id);
    let registry = ProjectRegistryClient::new(&e, &reg_id);
    let oracle = MrvOracleClient::new(&e, &orc_id);
    let retirements = RetirementRegistryClient::new(&e, &ret_id);

    // Upload real SEP-41 credit_token WASM for factory deployment
    let token_wasm_hash = e.deployer().upload_contract_wasm(CREDIT_TOKEN_WASM);

    // Initialize governance council (3 members)
    let m1 = Address::generate(&e);
    let m2 = Address::generate(&e);
    let m3 = Address::generate(&e);
    gov.initialize(
        &admin,
        &vec![&e, m1, m2, m3],
        &GovernanceConfig {
            voting_period_secs: 600,
            timelock_secs: 60,
            quorum_bps: 6_000,
            approval_threshold_bps: 6_000,
        },
    );

    retirements.initialize(&admin);
    retirements.set_registrar(&admin, &reg_id);

    registry.initialize(
        &admin,
        &token_wasm_hash,
        &orc_id,
        &ret_id,
        &Some(gov_id.clone()),
    );

    oracle.initialize(
        &admin,
        &reg_id,
        &staking_token,
        &treasury,
        &Some(gov_id.clone()),
    );

    gov.register_protected_contract(&admin, &orc_id);

    (
        e,
        admin,
        treasury,
        registry,
        oracle,
        retirements,
        gov,
        staking_token,
    )
}

#[test]
fn test_end_to_end_vwba_sep41_lifecycle() {
    let (e, admin, _treasury, registry, oracle, retirements, gov, staking_token) =
        deploy_full_stack();

    let farmer_coop = Address::generate(&e);
    let corporate_buyer = Address::generate(&e);

    // 1. Register a real VWBA v2.0 watershed project — atomically deploys SEP-41 credit_token
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Tana Basin Wetland Restoration 2026"),
        &String::from_str(&e, "VWBC-TANA26"),
        &String::from_str(&e, "HB06-1060000010"),
        &-1_292_100i64,
        &36_821_900i64,
        &String::from_str(&e, "VWBA-2.0-WETLAND"),
        &String::from_str(&e, "bafybeibaseline0001"),
        &farmer_coop,
        &250u64,
        &2026u32,
        &(10_000 * ONE_CREDIT),
    );
    assert_eq!(project.status, String::from_str(&e, "registered"));
    assert_eq!(registry.project_count(), 1);
    assert!(retirements.is_authorized_caller(&project.credit_token));

    // Activate project
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));
    gov.register_protected_contract(&admin, &project.credit_token);

    // 2. Configure oracle staking & register 3 independent verifiers
    let mut cfg: OracleConfig = oracle.get_config();
    cfg.min_stake = 100 * ONE_CREDIT;
    cfg.commit_phase_secs = 60;
    cfg.min_reveal_ledgers = 1;
    cfg.max_reveal_ledgers = 50;
    cfg.challenge_window_secs = 120;
    oracle.update_config(&admin, &cfg);

    let sac_admin = StellarAssetClient::new(&e, &staking_token);
    let v1 = Address::generate(&e);
    let v2 = Address::generate(&e);
    let v3 = Address::generate(&e);
    for v in [&v1, &v2, &v3] {
        sac_admin.mint(v, &(200 * ONE_CREDIT));
        oracle.stake(v, &(100 * ONE_CREDIT));
        oracle.add_verifier(&admin, v);
    }

    // 3. Open MRV reporting round (Q1 2026) & execute commit-reveal
    let meth_hash = BytesN::from_array(&e, &[42u8; 32]);
    let round_id = oracle.open_round(
        &v1,
        &project.id,
        &1_750_000_000u64,
        &1_750_086_400u64,
        &meth_hash,
    );
    assert_eq!(round_id, 1);

    let cid = String::from_str(&e, "bafybeimrvbundle2026q1");
    let s1 = BytesN::from_array(&e, &[1u8; 32]);
    let s2 = BytesN::from_array(&e, &[2u8; 32]);
    let s3 = BytesN::from_array(&e, &[3u8; 32]);

    // Three verifiers independently compute net additional m³: 120, 125, 130 -> median = 125 m³
    let c1 = oracle.commitment_hash(
        &project.id,
        &round_id,
        &1,
        &(120 * ONE_CREDIT),
        &45_000,
        &3_200,
        &cid,
        &s1,
    );
    let c2 = oracle.commitment_hash(
        &project.id,
        &round_id,
        &1,
        &(125 * ONE_CREDIT),
        &46_000,
        &3_500,
        &cid,
        &s2,
    );
    let c3 = oracle.commitment_hash(
        &project.id,
        &round_id,
        &1,
        &(130 * ONE_CREDIT),
        &47_000,
        &3_800,
        &cid,
        &s3,
    );

    oracle.commit_claim(&v1, &project.id, &round_id, &1, &c1);
    oracle.commit_claim(&v2, &project.id, &round_id, &1, &c2);
    oracle.commit_claim(&v3, &project.id, &round_id, &1, &c3);

    // Advance past commit phase and open reveal window
    e.ledger().set_timestamp(1_750_000_070);
    oracle.begin_reveal(&project.id, &round_id);
    e.ledger().set_sequence_number(102);

    assert_eq!(
        oracle.reveal_claim(
            &v1,
            &project.id,
            &round_id,
            &RevealParams {
                nonce: 1,
                net_additional_m3: 120 * ONE_CREDIT,
                nitrogen_removed_g: 45_000,
                phosphorus_removed_g: 3_200,
                evidence_cid: cid.clone(),
                salt: s1,
            },
        ),
        RoundPhase::Reveal
    );
    assert_eq!(
        oracle.reveal_claim(
            &v2,
            &project.id,
            &round_id,
            &RevealParams {
                nonce: 1,
                net_additional_m3: 125 * ONE_CREDIT,
                nitrogen_removed_g: 46_000,
                phosphorus_removed_g: 3_500,
                evidence_cid: cid.clone(),
                salt: s2,
            },
        ),
        RoundPhase::Reveal
    );
    // 3rd reveal triggers median consensus and enters PendingChallenge window
    assert_eq!(
        oracle.reveal_claim(
            &v3,
            &project.id,
            &round_id,
            &RevealParams {
                nonce: 1,
                net_additional_m3: 130 * ONE_CREDIT,
                nitrogen_removed_g: 47_000,
                phosphorus_removed_g: 3_800,
                evidence_cid: cid.clone(),
                salt: s3,
            },
        ),
        RoundPhase::PendingChallenge
    );

    // 4. Advance past challenge window and finalize -> auto-mints 125 SEP-41 VWBCs to farmer_coop
    e.ledger().set_timestamp(1_750_000_200);
    let claim = oracle
        .finalize_round(&project.id, &round_id)
        .expect("expected finalized claim");
    assert_eq!(claim.credits_minted, 125 * ONE_CREDIT);
    assert_eq!(claim.nitrogen_removed_g, 46_000);
    assert_eq!(claim.phosphorus_removed_g, 3_500);
    assert_eq!(oracle.claim_history_count(&project.id), 1);

    // 5. Verify full SEP-41 TokenClient interoperability (transfer to corporate buyer)
    let sep41 = TokenClient::new(&e, &project.credit_token);
    assert_eq!(sep41.decimals(), 7);
    assert_eq!(sep41.balance(&farmer_coop), 125 * ONE_CREDIT);

    sep41.transfer(&farmer_coop, &corporate_buyer, &(100 * ONE_CREDIT));
    assert_eq!(sep41.balance(&corporate_buyer), 100 * ONE_CREDIT);

    // 6. Non-custodial retirement -> burns circulating supply & records watershed certificate
    let token = CreditTokenClient::new(&e, &project.credit_token);
    let cert = token.retire(
        &corporate_buyer,
        &(60 * ONE_CREDIT),
        &String::from_str(&e, "Global Cloud Corp"),
        &String::from_str(&e, "2026 Water Positive Replenishment"),
        &String::from_str(&e, "ipfs://bafycert2026"),
    );
    assert_eq!(cert.registry_record_id, Some(1));
    assert_eq!(sep41.balance(&corporate_buyer), 40 * ONE_CREDIT);
    assert_eq!(token.total_supply(), 65 * ONE_CREDIT);
    assert_eq!(token.total_retired(), 60 * ONE_CREDIT);
    assert_eq!(
        token.total_supply() + token.total_retired() + token.total_burned(),
        token.ever_minted()
    );

    // Verify global & watershed basin accounting in retirement_registry
    assert_eq!(retirements.total_retired(), 60 * ONE_CREDIT);
    assert_eq!(
        retirements.basin_total_retired(&String::from_str(&e, "HB06-1060000010")),
        60 * ONE_CREDIT
    );

    // 7. Governance emergency pause halts token & oracle atomically
    let members = gov.get_members();
    let prop_id = gov.propose(
        &members.get(0).unwrap(),
        &String::from_str(&e, "Emergency Pause"),
        &String::from_str(&e, "Sensor calibration anomaly detected"),
        &vec![
            &e,
            GovernanceAction {
                target: project.credit_token.clone(),
                function: Symbol::new(&e, "pause"),
                args: vec![&e],
                protocol_action: ProtocolAction::EmergencyPause,
            },
        ],
        &true,
    );
    gov.vote(&members.get(0).unwrap(), &prop_id, &true);
    gov.vote(&members.get(1).unwrap(), &prop_id, &true);
    e.ledger().set_timestamp(1_750_000_300);
    gov.execute(&members.get(0).unwrap(), &prop_id);

    assert!(token.paused());
    assert!(oracle.paused());
}

#[test]
fn test_dispute_upheld_prevents_minting_and_slashes_verifiers() {
    let (e, admin, treasury, registry, oracle, _retirements, _gov, staking_token) =
        deploy_full_stack();

    let owner = Address::generate(&e);
    let challenger = Address::generate(&e);

    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Rift Valley Drip Efficiency"),
        &String::from_str(&e, "VWBC-RIFT26"),
        &String::from_str(&e, "HB06-1060000099"),
        &-300_000i64,
        &36_000_000i64,
        &String::from_str(&e, "VWBA-2.0-AGRI-DRIP"),
        &String::from_str(&e, "bafybeibaseline-agri"),
        &owner,
        &80u64,
        &2026u32,
        &(5_000 * ONE_CREDIT),
    );
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));

    let mut cfg = oracle.get_config();
    cfg.min_verifiers = 2;
    cfg.min_stake = 100 * ONE_CREDIT;
    cfg.commit_phase_secs = 10;
    cfg.challenge_window_secs = 600;
    cfg.slash_pct_bps = 2_000; // 20%
    oracle.update_config(&admin, &cfg);

    let sac_admin = StellarAssetClient::new(&e, &staking_token);
    let v1 = Address::generate(&e);
    let v2 = Address::generate(&e);
    for v in [&v1, &v2] {
        sac_admin.mint(v, &(100 * ONE_CREDIT));
        oracle.stake(v, &(100 * ONE_CREDIT));
        oracle.add_verifier(&admin, v);
    }

    let round_id = oracle.open_round(
        &v1,
        &project.id,
        &1_750_000_000,
        &1_750_086_400,
        &BytesN::from_array(&e, &[9u8; 32]),
    );
    let cid = String::from_str(&e, "bafybeifraudulentclaim");
    let s1 = BytesN::from_array(&e, &[11u8; 32]);
    let s2 = BytesN::from_array(&e, &[12u8; 32]);

    let c1 = oracle.commitment_hash(
        &project.id,
        &round_id,
        &1,
        &(500 * ONE_CREDIT),
        &0,
        &0,
        &cid,
        &s1,
    );
    let c2 = oracle.commitment_hash(
        &project.id,
        &round_id,
        &1,
        &(500 * ONE_CREDIT),
        &0,
        &0,
        &cid,
        &s2,
    );
    oracle.commit_claim(&v1, &project.id, &round_id, &1, &c1);
    oracle.commit_claim(&v2, &project.id, &round_id, &1, &c2);

    e.ledger().set_timestamp(1_750_000_020);
    oracle.begin_reveal(&project.id, &round_id);
    e.ledger().set_sequence_number(102);

    oracle.reveal_claim(
        &v1,
        &project.id,
        &round_id,
        &RevealParams {
            nonce: 1,
            net_additional_m3: 500 * ONE_CREDIT,
            nitrogen_removed_g: 0,
            phosphorus_removed_g: 0,
            evidence_cid: cid.clone(),
            salt: s1,
        },
    );
    oracle.reveal_claim(
        &v2,
        &project.id,
        &round_id,
        &RevealParams {
            nonce: 1,
            net_additional_m3: 500 * ONE_CREDIT,
            nitrogen_removed_g: 0,
            phosphorus_removed_g: 0,
            evidence_cid: cid,
            salt: s2,
        },
    );

    // Independent auditor challenges the claim during the dispute window
    oracle.dispute_round(
        &challenger,
        &project.id,
        &round_id,
        &String::from_str(&e, "bafybeifraudproof1"),
    );

    // Council upholds dispute and slashes both dishonest verifiers (20% each = 40 tokens to treasury)
    let res = oracle.resolve_dispute(&admin, &project.id, &round_id, &true, &true);
    assert!(res.is_none());

    let sep41 = TokenClient::new(&e, &project.credit_token);
    assert_eq!(sep41.balance(&owner), 0);

    let stake_tok = TokenClient::new(&e, &staking_token);
    assert_eq!(stake_tok.balance(&treasury), 40 * ONE_CREDIT);
    assert_eq!(oracle.get_stake(&v1).amount, 80 * ONE_CREDIT);
    assert_eq!(oracle.get_stake(&v2).amount, 80 * ONE_CREDIT);
}

#[test]
fn test_missed_reveal_slashes_non_revealer_and_still_finalizes() {
    let (e, admin, treasury, registry, oracle, _retirements, _gov, staking_token) =
        deploy_full_stack();

    let owner = Address::generate(&e);
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Okavango Recharge Basin"),
        &String::from_str(&e, "VWBC-OKAV26"),
        &String::from_str(&e, "HB06-1060000200"),
        &-19_500_000i64,
        &22_800_000i64,
        &String::from_str(&e, "VWBA-2.0-RECHARGE"),
        &String::from_str(&e, "bafybeibaseline-mar"),
        &owner,
        &500u64,
        &2026u32,
        &(20_000 * ONE_CREDIT),
    );
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));

    let mut cfg = oracle.get_config();
    cfg.min_verifiers = 2;
    cfg.min_stake = 100 * ONE_CREDIT;
    cfg.commit_phase_secs = 10;
    cfg.challenge_window_secs = 60;
    cfg.slash_pct_bps = 1_000; // 10%
    oracle.update_config(&admin, &cfg);

    let sac_admin = StellarAssetClient::new(&e, &staking_token);
    let v1 = Address::generate(&e);
    let v2 = Address::generate(&e);
    let v3_lazy = Address::generate(&e);
    for v in [&v1, &v2, &v3_lazy] {
        sac_admin.mint(v, &(100 * ONE_CREDIT));
        oracle.stake(v, &(100 * ONE_CREDIT));
        oracle.add_verifier(&admin, v);
    }

    let round_id = oracle.open_round(
        &v1,
        &project.id,
        &1_750_000_000,
        &1_750_086_400,
        &BytesN::from_array(&e, &[5u8; 32]),
    );
    let cid = String::from_str(&e, "bafybeimar2026");
    let s1 = BytesN::from_array(&e, &[1u8; 32]);
    let s2 = BytesN::from_array(&e, &[2u8; 32]);
    let s3 = BytesN::from_array(&e, &[3u8; 32]);

    oracle.commit_claim(
        &v1,
        &project.id,
        &round_id,
        &1,
        &oracle.commitment_hash(
            &project.id,
            &round_id,
            &1,
            &(200 * ONE_CREDIT),
            &0,
            &0,
            &cid,
            &s1,
        ),
    );
    oracle.commit_claim(
        &v2,
        &project.id,
        &round_id,
        &1,
        &oracle.commitment_hash(
            &project.id,
            &round_id,
            &1,
            &(220 * ONE_CREDIT),
            &0,
            &0,
            &cid,
            &s2,
        ),
    );
    oracle.commit_claim(
        &v3_lazy,
        &project.id,
        &round_id,
        &1,
        &oracle.commitment_hash(
            &project.id,
            &round_id,
            &1,
            &(210 * ONE_CREDIT),
            &0,
            &0,
            &cid,
            &s3,
        ),
    );

    e.ledger().set_timestamp(1_750_000_020);
    oracle.begin_reveal(&project.id, &round_id);
    e.ledger().set_sequence_number(102);

    // v1 and v2 reveal; v3_lazy fails to reveal
    oracle.reveal_claim(
        &v1,
        &project.id,
        &round_id,
        &RevealParams {
            nonce: 1,
            net_additional_m3: 200 * ONE_CREDIT,
            nitrogen_removed_g: 0,
            phosphorus_removed_g: 0,
            evidence_cid: cid.clone(),
            salt: s1,
        },
    );
    oracle.reveal_claim(
        &v2,
        &project.id,
        &round_id,
        &RevealParams {
            nonce: 1,
            net_additional_m3: 220 * ONE_CREDIT,
            nitrogen_removed_g: 0,
            phosphorus_removed_g: 0,
            evidence_cid: cid,
            salt: s2,
        },
    );

    e.ledger().set_timestamp(1_750_000_100);
    let claim = oracle.finalize_round(&project.id, &round_id).unwrap();
    assert_eq!(claim.credits_minted, 210 * ONE_CREDIT);

    // v3_lazy got slashed 10% (10 tokens) to treasury; v1 & v2 untouched
    let stake_tok = TokenClient::new(&e, &staking_token);
    assert_eq!(stake_tok.balance(&treasury), 10 * ONE_CREDIT);
    assert_eq!(oracle.get_stake(&v3_lazy).amount, 90 * ONE_CREDIT);
    assert_eq!(oracle.get_stake(&v1).amount, 100 * ONE_CREDIT);
}

#[test]
#[should_panic(expected = "unsupported VWBA methodology")]
fn test_rejects_unrecognized_methodology() {
    let (e, admin, _treasury, registry, _oracle, _retirements, _gov, _staking_token) =
        deploy_full_stack();
    let owner = Address::generate(&e);
    registry.register_project(
        &admin,
        &String::from_str(&e, "Invalid Project"),
        &String::from_str(&e, "BAD"),
        &String::from_str(&e, "HB06-0001"),
        &0,
        &0,
        &String::from_str(&e, "LEGACY-RAW-FLOW"),
        &String::from_str(&e, "bafy1"),
        &owner,
        &10,
        &2026,
        &(100 * ONE_CREDIT),
    );
}

#[test]
#[should_panic(expected = "project already has an active MRV round")]
fn test_rejects_concurrent_active_mrv_round() {
    let (e, admin, _treasury, registry, oracle, _retirements, _gov, _staking_token) =
        deploy_full_stack();
    let owner = Address::generate(&e);
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Concurrent Round Basin"),
        &String::from_str(&e, "VWBC-CONC26"),
        &String::from_str(&e, "HB06-1060000300"),
        &0,
        &0,
        &String::from_str(&e, "VWBA-2.0-WETLAND"),
        &String::from_str(&e, "bafybeiconc"),
        &owner,
        &100,
        &2026,
        &(5_000 * ONE_CREDIT),
    );
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));
    let meth_hash = BytesN::from_array(&e, &[1u8; 32]);
    let round_id = oracle.open_round(
        &admin,
        &project.id,
        &1_750_000_000,
        &1_750_086_400,
        &meth_hash,
    );
    assert_eq!(oracle.get_active_round(&project.id), Some(round_id));
    oracle.open_round(
        &admin,
        &project.id,
        &1_750_086_400,
        &1_750_172_800,
        &meth_hash,
    );
}

#[test]
#[should_panic(expected = "overlapping MRV reporting period")]
fn test_rejects_overlapping_mrv_reporting_period() {
    let (e, admin, _treasury, registry, oracle, _retirements, _gov, staking_token) =
        deploy_full_stack();
    let owner = Address::generate(&e);
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Overlap Basin"),
        &String::from_str(&e, "VWBC-OVLP26"),
        &String::from_str(&e, "HB06-1060000301"),
        &0,
        &0,
        &String::from_str(&e, "VWBA-2.0-WETLAND"),
        &String::from_str(&e, "bafybeiovlp"),
        &owner,
        &100,
        &2026,
        &(5_000 * ONE_CREDIT),
    );
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));

    let mut cfg = oracle.get_config();
    cfg.min_verifiers = 1;
    cfg.min_stake = 10 * ONE_CREDIT;
    cfg.commit_phase_secs = 10;
    cfg.challenge_window_secs = 10;
    oracle.update_config(&admin, &cfg);

    let sac_admin = StellarAssetClient::new(&e, &staking_token);
    let v1 = Address::generate(&e);
    sac_admin.mint(&v1, &(50 * ONE_CREDIT));
    oracle.stake(&v1, &(50 * ONE_CREDIT));
    oracle.add_verifier(&admin, &v1);

    let meth_hash = BytesN::from_array(&e, &[2u8; 32]);
    let r1 = oracle.open_round(&v1, &project.id, &1_750_000_000, &1_750_086_400, &meth_hash);
    let cid = String::from_str(&e, "bafybeiperiod1");
    let salt = BytesN::from_array(&e, &[7u8; 32]);
    let c1 = oracle.commitment_hash(
        &project.id,
        &r1,
        &1,
        &(50 * ONE_CREDIT),
        &0,
        &0,
        &cid,
        &salt,
    );
    oracle.commit_claim(&v1, &project.id, &r1, &1, &c1);
    e.ledger().set_timestamp(1_750_000_020);
    oracle.begin_reveal(&project.id, &r1);
    e.ledger().set_sequence_number(102);
    oracle.reveal_claim(
        &v1,
        &project.id,
        &r1,
        &RevealParams {
            nonce: 1,
            net_additional_m3: 50 * ONE_CREDIT,
            nitrogen_removed_g: 0,
            phosphorus_removed_g: 0,
            evidence_cid: cid,
            salt,
        },
    );
    e.ledger().set_timestamp(1_750_000_050);
    oracle.finalize_round(&project.id, &r1);
    assert_eq!(oracle.get_active_round(&project.id), None);
    assert_eq!(
        oracle.get_last_finalized_period_end(&project.id),
        1_750_086_400
    );

    // Attempt overlapping period starting 1 second before last finalized period_end
    oracle.open_round(&v1, &project.id, &1_750_086_399, &1_750_172_800, &meth_hash);
}

#[test]
fn test_allows_contiguous_period_and_retry_after_rejection() {
    let (e, admin, _treasury, registry, oracle, _retirements, _gov, staking_token) =
        deploy_full_stack();
    let owner = Address::generate(&e);
    let challenger = Address::generate(&e);
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Retry Basin"),
        &String::from_str(&e, "VWBC-RTRY26"),
        &String::from_str(&e, "HB06-1060000302"),
        &0,
        &0,
        &String::from_str(&e, "VWBA-2.0-WETLAND"),
        &String::from_str(&e, "bafybeirtry"),
        &owner,
        &100,
        &2026,
        &(5_000 * ONE_CREDIT),
    );
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));

    let mut cfg = oracle.get_config();
    cfg.min_verifiers = 1;
    cfg.min_stake = 10 * ONE_CREDIT;
    cfg.commit_phase_secs = 10;
    cfg.challenge_window_secs = 60;
    oracle.update_config(&admin, &cfg);

    let sac_admin = StellarAssetClient::new(&e, &staking_token);
    let v1 = Address::generate(&e);
    sac_admin.mint(&v1, &(50 * ONE_CREDIT));
    oracle.stake(&v1, &(50 * ONE_CREDIT));
    oracle.add_verifier(&admin, &v1);

    let meth_hash = BytesN::from_array(&e, &[3u8; 32]);
    let cid = String::from_str(&e, "bafybeir1");
    let salt1 = BytesN::from_array(&e, &[1u8; 32]);

    // Round 1 finalized for [1_750_000_000, 1_750_086_400)
    let r1 = oracle.open_round(&v1, &project.id, &1_750_000_000, &1_750_086_400, &meth_hash);
    let c1 = oracle.commitment_hash(
        &project.id,
        &r1,
        &1,
        &(40 * ONE_CREDIT),
        &0,
        &0,
        &cid,
        &salt1,
    );
    oracle.commit_claim(&v1, &project.id, &r1, &1, &c1);
    e.ledger().set_timestamp(1_750_000_020);
    oracle.begin_reveal(&project.id, &r1);
    e.ledger().set_sequence_number(102);
    oracle.reveal_claim(
        &v1,
        &project.id,
        &r1,
        &RevealParams {
            nonce: 1,
            net_additional_m3: 40 * ONE_CREDIT,
            nitrogen_removed_g: 0,
            phosphorus_removed_g: 0,
            evidence_cid: cid.clone(),
            salt: salt1,
        },
    );
    e.ledger().set_timestamp(1_750_000_100);
    oracle.finalize_round(&project.id, &r1);

    // Round 2 contiguous period [1_750_086_400, 1_750_172_800) gets disputed & rejected
    let r2 = oracle.open_round(&v1, &project.id, &1_750_086_400, &1_750_172_800, &meth_hash);
    let salt2 = BytesN::from_array(&e, &[2u8; 32]);
    let c2 = oracle.commitment_hash(
        &project.id,
        &r2,
        &2,
        &(500 * ONE_CREDIT),
        &0,
        &0,
        &cid,
        &salt2,
    );
    oracle.commit_claim(&v1, &project.id, &r2, &2, &c2);
    e.ledger().set_timestamp(1_750_000_120);
    oracle.begin_reveal(&project.id, &r2);
    e.ledger().set_sequence_number(104);
    oracle.reveal_claim(
        &v1,
        &project.id,
        &r2,
        &RevealParams {
            nonce: 2,
            net_additional_m3: 500 * ONE_CREDIT,
            nitrogen_removed_g: 0,
            phosphorus_removed_g: 0,
            evidence_cid: cid,
            salt: salt2,
        },
    );
    oracle.dispute_round(
        &challenger,
        &project.id,
        &r2,
        &String::from_str(&e, "bafybeidispute"),
    );
    oracle.resolve_dispute(&admin, &project.id, &r2, &true, &false);
    assert_eq!(oracle.get_active_round(&project.id), None);
    assert_eq!(
        oracle.get_last_finalized_period_end(&project.id),
        1_750_086_400
    );

    // Round 3 can retry the exact same period after Round 2 was rejected
    let r3 = oracle.open_round(&v1, &project.id, &1_750_086_400, &1_750_172_800, &meth_hash);
    assert_eq!(r3, 3);
    assert_eq!(oracle.get_active_round(&project.id), Some(3));
}

#[test]
fn test_outlier_excluded_and_slashed_when_inliers_meet_quorum() {
    let (e, admin, treasury, registry, oracle, _retirements, _gov, staking_token) =
        deploy_full_stack();
    let owner = Address::generate(&e);
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Outlier Filter Basin"),
        &String::from_str(&e, "VWBC-OUTL26"),
        &String::from_str(&e, "HB06-1060000303"),
        &0,
        &0,
        &String::from_str(&e, "VWBA-2.0-WETLAND"),
        &String::from_str(&e, "bafybeioutl"),
        &owner,
        &100,
        &2026,
        &(5_000 * ONE_CREDIT),
    );
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));

    let mut cfg = oracle.get_config();
    cfg.min_verifiers = 3;
    cfg.max_deviation_bps = 1_500; // 15%
    cfg.min_stake = 100 * ONE_CREDIT;
    cfg.commit_phase_secs = 10;
    cfg.challenge_window_secs = 60;
    cfg.slash_pct_bps = 1_000; // 10%
    oracle.update_config(&admin, &cfg);

    let sac_admin = StellarAssetClient::new(&e, &staking_token);
    let v1 = Address::generate(&e);
    let v2 = Address::generate(&e);
    let v3 = Address::generate(&e);
    let v4_outlier = Address::generate(&e);
    for v in [&v1, &v2, &v3, &v4_outlier] {
        sac_admin.mint(v, &(100 * ONE_CREDIT));
        oracle.stake(v, &(100 * ONE_CREDIT));
        oracle.add_verifier(&admin, v);
    }

    let r1 = oracle.open_round(
        &v1,
        &project.id,
        &1_750_000_000,
        &1_750_086_400,
        &BytesN::from_array(&e, &[4u8; 32]),
    );
    let cid = String::from_str(&e, "bafybeioutlierev");
    let entries = [
        (&v1, 100 * ONE_CREDIT, [1u8; 32]),
        (&v2, 102 * ONE_CREDIT, [2u8; 32]),
        (&v3, 100 * ONE_CREDIT, [3u8; 32]),
        (&v4_outlier, 500 * ONE_CREDIT, [4u8; 32]),
    ];

    for (v, val, salt_arr) in entries {
        let salt = BytesN::from_array(&e, &salt_arr);
        let c = oracle.commitment_hash(&project.id, &r1, &1, &val, &0, &0, &cid, &salt);
        oracle.commit_claim(v, &project.id, &r1, &1, &c);
    }

    e.ledger().set_timestamp(1_750_000_020);
    oracle.begin_reveal(&project.id, &r1);
    e.ledger().set_sequence_number(102);

    // Reveal outlier first, then 2 inliers -> only 2 inliers (< 3), stays in Reveal!
    assert_eq!(
        oracle.reveal_claim(
            &v4_outlier,
            &project.id,
            &r1,
            &RevealParams {
                nonce: 1,
                net_additional_m3: 500 * ONE_CREDIT,
                nitrogen_removed_g: 0,
                phosphorus_removed_g: 0,
                evidence_cid: cid.clone(),
                salt: BytesN::from_array(&e, &[4u8; 32]),
            },
        ),
        RoundPhase::Reveal
    );
    assert_eq!(
        oracle.reveal_claim(
            &v1,
            &project.id,
            &r1,
            &RevealParams {
                nonce: 1,
                net_additional_m3: 100 * ONE_CREDIT,
                nitrogen_removed_g: 0,
                phosphorus_removed_g: 0,
                evidence_cid: cid.clone(),
                salt: BytesN::from_array(&e, &[1u8; 32]),
            },
        ),
        RoundPhase::Reveal
    );
    assert_eq!(
        oracle.reveal_claim(
            &v2,
            &project.id,
            &r1,
            &RevealParams {
                nonce: 1,
                net_additional_m3: 102 * ONE_CREDIT,
                nitrogen_removed_g: 0,
                phosphorus_removed_g: 0,
                evidence_cid: cid.clone(),
                salt: BytesN::from_array(&e, &[2u8; 32]),
            },
        ),
        RoundPhase::Reveal
    );
    // 4th reveal brings inliers to 3 ([100, 102, 100]) -> outlier slashed, PendingChallenge!
    assert_eq!(
        oracle.reveal_claim(
            &v3,
            &project.id,
            &r1,
            &RevealParams {
                nonce: 1,
                net_additional_m3: 100 * ONE_CREDIT,
                nitrogen_removed_g: 0,
                phosphorus_removed_g: 0,
                evidence_cid: cid,
                salt: BytesN::from_array(&e, &[3u8; 32]),
            },
        ),
        RoundPhase::PendingChallenge
    );

    let round = oracle.get_round(&project.id, &r1).unwrap();
    assert_eq!(round.proposed_additional_m3, 100 * ONE_CREDIT);
    assert_eq!(round.reveals.len(), 3);

    let stake_tok = TokenClient::new(&e, &staking_token);
    assert_eq!(stake_tok.balance(&treasury), 10 * ONE_CREDIT);
    assert_eq!(oracle.get_stake(&v4_outlier).amount, 90 * ONE_CREDIT);
    assert_eq!(oracle.get_stake(&v1).amount, 100 * ONE_CREDIT);
}

#[test]
fn test_outlier_causes_rejection_when_window_expires_without_inlier_quorum() {
    let (e, admin, treasury, registry, oracle, _retirements, _gov, staking_token) =
        deploy_full_stack();
    let owner = Address::generate(&e);
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Outlier Reject Basin"),
        &String::from_str(&e, "VWBC-OUTR26"),
        &String::from_str(&e, "HB06-1060000304"),
        &0,
        &0,
        &String::from_str(&e, "VWBA-2.0-WETLAND"),
        &String::from_str(&e, "bafybeioutr"),
        &owner,
        &100,
        &2026,
        &(5_000 * ONE_CREDIT),
    );
    registry.update_status(&admin, &project.id, &String::from_str(&e, "active"));

    let mut cfg = oracle.get_config();
    cfg.min_verifiers = 3;
    cfg.max_deviation_bps = 1_500;
    cfg.min_stake = 100 * ONE_CREDIT;
    cfg.commit_phase_secs = 10;
    cfg.max_reveal_ledgers = 20;
    cfg.slash_pct_bps = 1_000;
    oracle.update_config(&admin, &cfg);

    let sac_admin = StellarAssetClient::new(&e, &staking_token);
    let v1 = Address::generate(&e);
    let v2 = Address::generate(&e);
    let v3_outlier = Address::generate(&e);
    for v in [&v1, &v2, &v3_outlier] {
        sac_admin.mint(v, &(100 * ONE_CREDIT));
        oracle.stake(v, &(100 * ONE_CREDIT));
        oracle.add_verifier(&admin, v);
    }

    let r1 = oracle.open_round(
        &v1,
        &project.id,
        &1_750_000_000,
        &1_750_086_400,
        &BytesN::from_array(&e, &[5u8; 32]),
    );
    let cid = String::from_str(&e, "bafybeioutr");
    for (v, val, salt_arr) in [
        (&v1, 100 * ONE_CREDIT, [1u8; 32]),
        (&v2, 100 * ONE_CREDIT, [2u8; 32]),
        (&v3_outlier, 500 * ONE_CREDIT, [3u8; 32]),
    ] {
        let salt = BytesN::from_array(&e, &salt_arr);
        let c = oracle.commitment_hash(&project.id, &r1, &1, &val, &0, &0, &cid, &salt);
        oracle.commit_claim(v, &project.id, &r1, &1, &c);
    }

    e.ledger().set_timestamp(1_750_000_020);
    oracle.begin_reveal(&project.id, &r1);
    e.ledger().set_sequence_number(102);

    for (v, val, salt_arr) in [
        (&v1, 100 * ONE_CREDIT, [1u8; 32]),
        (&v2, 100 * ONE_CREDIT, [2u8; 32]),
        (&v3_outlier, 500 * ONE_CREDIT, [3u8; 32]),
    ] {
        oracle.reveal_claim(
            v,
            &project.id,
            &r1,
            &RevealParams {
                nonce: 1,
                net_additional_m3: val,
                nitrogen_removed_g: 0,
                phosphorus_removed_g: 0,
                evidence_cid: cid.clone(),
                salt: BytesN::from_array(&e, &salt_arr),
            },
        );
    }

    // Still in Reveal because only 2 inliers < 3
    assert_eq!(
        oracle.get_round(&project.id, &r1).unwrap().phase,
        RoundPhase::Reveal
    );

    // Reveal window expires -> finalize_round rejects, slashes outlier, clears ActiveRound
    e.ledger().set_sequence_number(130);
    assert!(oracle.finalize_round(&project.id, &r1).is_none());
    assert_eq!(
        oracle.get_round(&project.id, &r1).unwrap().phase,
        RoundPhase::Rejected
    );
    assert_eq!(oracle.get_active_round(&project.id), None);

    let stake_tok = TokenClient::new(&e, &staking_token);
    assert_eq!(stake_tok.balance(&treasury), 10 * ONE_CREDIT);
    assert_eq!(oracle.get_stake(&v3_outlier).amount, 90 * ONE_CREDIT);
}

#[test]
#[should_panic(expected = "unauthorized")]
fn test_upgrade_rejects_non_admin_project_registry() {
    let (e, _admin, _treasury, registry, _oracle, _retirements, _gov, _staking_token) =
        deploy_full_stack();
    let attacker = Address::generate(&e);
    registry.upgrade(&attacker, &BytesN::from_array(&e, &[9u8; 32]));
}

#[test]
#[should_panic(expected = "unauthorized")]
fn test_upgrade_rejects_non_admin_mrv_oracle() {
    let (e, _admin, _treasury, _registry, oracle, _retirements, _gov, _staking_token) =
        deploy_full_stack();
    let attacker = Address::generate(&e);
    oracle.upgrade(&attacker, &BytesN::from_array(&e, &[9u8; 32]));
}

#[test]
#[should_panic(expected = "unauthorized")]
fn test_upgrade_rejects_non_admin_retirement_registry() {
    let (e, _admin, _treasury, _registry, _oracle, retirements, _gov, _staking_token) =
        deploy_full_stack();
    let attacker = Address::generate(&e);
    retirements.upgrade(&attacker, &BytesN::from_array(&e, &[9u8; 32]));
}

#[test]
#[should_panic(expected = "unauthorized")]
fn test_upgrade_rejects_non_admin_governance() {
    let (e, _admin, _treasury, _registry, _oracle, _retirements, gov, _staking_token) =
        deploy_full_stack();
    let attacker = Address::generate(&e);
    gov.upgrade(&attacker, &BytesN::from_array(&e, &[9u8; 32]));
}

#[test]
#[should_panic(expected = "InvalidAction")]
fn test_upgrade_rejects_non_admin_credit_token() {
    let (e, admin, _treasury, registry, _oracle, _retirements, _gov, _staking_token) =
        deploy_full_stack();
    let owner = Address::generate(&e);
    let attacker = Address::generate(&e);
    let project = registry.register_project(
        &admin,
        &String::from_str(&e, "Upgrade Guard Basin"),
        &String::from_str(&e, "VWBC-UPGR26"),
        &String::from_str(&e, "HB06-1060000305"),
        &0,
        &0,
        &String::from_str(&e, "VWBA-2.0-WETLAND"),
        &String::from_str(&e, "bafybeiupgr"),
        &owner,
        &100,
        &2026,
        &(5_000 * ONE_CREDIT),
    );
    let token = CreditTokenClient::new(&e, &project.credit_token);
    token.upgrade(&attacker, &BytesN::from_array(&e, &[9u8; 32]));
}
