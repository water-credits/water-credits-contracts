#![no_std]
#![allow(clippy::too_many_arguments)]

use shared::{extend_instance_ttl, extend_persistent_ttl};
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, vec, Address, BytesN, Env, InvokeError,
    String, Symbol, Val, Vec,
};

#[cfg(test)]
extern crate std;

pub const BPS_DENOMINATOR: u32 = 10_000;

// ── Events ──

#[contractevent(topics = ["proposal_created"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalCreatedEvent {
    #[topic]
    pub proposal_id: u64,
    #[topic]
    pub proposer: Address,
    pub title: String,
    pub voting_ends_at: u64,
}

#[contractevent(topics = ["vote_cast"])]
#[derive(Clone, Debug, PartialEq)]
pub struct VoteCastEvent {
    #[topic]
    pub proposal_id: u64,
    #[topic]
    pub voter: Address,
    pub support: bool,
}

#[contractevent(topics = ["proposal_executed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalExecutedEvent {
    #[topic]
    pub proposal_id: u64,
    pub executor: Address,
    pub action_results: Vec<bool>,
}

#[contractevent(topics = ["proposal_cancelled"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalCancelledEvent {
    #[topic]
    pub proposal_id: u64,
}

#[contractevent(topics = ["member_changed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct MemberChangedEvent {
    #[topic]
    pub member: Address,
    pub added: bool,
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
pub enum ProposalStatus {
    Active = 0,
    Approved = 1,
    Rejected = 2,
    Executed = 3,
    Cancelled = 4,
}

#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ProtocolAction {
    None = 0,
    EmergencyPause = 1,
    EmergencyUnpause = 2,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct GovernanceAction {
    pub target: Address,
    pub function: Symbol,
    pub args: Vec<Val>,
    pub protocol_action: ProtocolAction,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct GovernanceConfig {
    pub voting_period_secs: u64,
    pub timelock_secs: u64,
    pub quorum_bps: u32,
    pub approval_threshold_bps: u32,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub id: u64,
    pub proposer: Address,
    pub title: String,
    pub description: String,
    pub actions: Vec<GovernanceAction>,
    pub allow_partial_execution: bool,
    pub action_results: Vec<bool>,
    pub votes_for: u32,
    pub votes_against: u32,
    pub eligible_voters: u32,
    pub status: ProposalStatus,
    pub created_at: u64,
    pub voting_ends_at: u64,
    pub timelock_ends_at: u64,
}

#[contracttype]
pub enum DataKey {
    // Instance
    Admin,
    Config,
    Members,
    ProtectedContracts,
    ProposalCount,
    // Persistent
    Proposal(u64),
    HasVoted(u64, Address),
}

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

fn read_members(e: &Env) -> Vec<Address> {
    e.storage()
        .instance()
        .get(&DataKey::Members)
        .unwrap_or_else(|| Vec::new(e))
}

fn read_config(e: &Env) -> GovernanceConfig {
    e.storage().instance().get(&DataKey::Config).unwrap()
}

#[contract]
pub struct Governance;

#[contractimpl]
impl Governance {
    /// Initialize the Protocol Council Multisig & Timelock governance contract.
    pub fn initialize(e: Env, admin: Address, members: Vec<Address>, config: GovernanceConfig) {
        if has_admin(&e) {
            panic!("already initialized");
        }
        if members.is_empty() {
            panic!("at least one council member required");
        }
        if config.quorum_bps == 0
            || config.quorum_bps > BPS_DENOMINATOR
            || config.approval_threshold_bps == 0
            || config.approval_threshold_bps > BPS_DENOMINATOR
        {
            panic!("invalid bps configuration");
        }

        e.storage().instance().set(&DataKey::Admin, &admin);
        e.storage().instance().set(&DataKey::Members, &members);
        e.storage().instance().set(&DataKey::Config, &config);
        e.storage()
            .instance()
            .set(&DataKey::ProtectedContracts, &Vec::<Address>::new(&e));
        e.storage().instance().set(&DataKey::ProposalCount, &0u64);
        extend_instance_ttl(&e);
    }

    pub fn add_member(e: Env, admin: Address, member: Address) {
        require_admin(&e, &admin);
        let mut members = read_members(&e);
        if members.contains(&member) {
            panic!("already a member");
        }
        members.push_back(member.clone());
        e.storage().instance().set(&DataKey::Members, &members);
        extend_instance_ttl(&e);
        MemberChangedEvent {
            member,
            added: true,
        }
        .publish(&e);
    }

    pub fn remove_member(e: Env, admin: Address, member: Address) {
        require_admin(&e, &admin);
        let members = read_members(&e);
        if members.len() <= 1 {
            panic!("cannot remove last member");
        }
        let mut next = Vec::new(&e);
        for i in 0..members.len() {
            let m = members.get(i).unwrap();
            if m != member {
                next.push_back(m);
            }
        }
        e.storage().instance().set(&DataKey::Members, &next);
        extend_instance_ttl(&e);
        MemberChangedEvent {
            member,
            added: false,
        }
        .publish(&e);
    }

    pub fn register_protected_contract(e: Env, admin: Address, contract_addr: Address) {
        require_admin(&e, &admin);
        let mut list: Vec<Address> = e
            .storage()
            .instance()
            .get(&DataKey::ProtectedContracts)
            .unwrap_or_else(|| Vec::new(&e));
        if !list.contains(&contract_addr) {
            list.push_back(contract_addr);
            e.storage()
                .instance()
                .set(&DataKey::ProtectedContracts, &list);
        }
        extend_instance_ttl(&e);
    }

    pub fn update_config(e: Env, admin: Address, config: GovernanceConfig) {
        require_admin(&e, &admin);
        if config.quorum_bps == 0
            || config.quorum_bps > BPS_DENOMINATOR
            || config.approval_threshold_bps == 0
            || config.approval_threshold_bps > BPS_DENOMINATOR
        {
            panic!("invalid bps configuration");
        }
        e.storage().instance().set(&DataKey::Config, &config);
        extend_instance_ttl(&e);
    }

    pub fn propose(
        e: Env,
        proposer: Address,
        title: String,
        description: String,
        actions: Vec<GovernanceAction>,
        allow_partial_execution: bool,
    ) -> u64 {
        proposer.require_auth();
        extend_instance_ttl(&e);
        let members = read_members(&e);
        if !members.contains(&proposer) {
            panic!("proposer must be a council member");
        }
        if title.is_empty() {
            panic!("title required");
        }

        let config = read_config(&e);
        let count: u64 = e
            .storage()
            .instance()
            .get(&DataKey::ProposalCount)
            .unwrap_or(0);
        let id = count + 1;
        let now = e.ledger().timestamp();
        let voting_ends_at = now.saturating_add(config.voting_period_secs);

        let proposal = Proposal {
            id,
            proposer: proposer.clone(),
            title: title.clone(),
            description,
            actions,
            allow_partial_execution,
            action_results: Vec::new(&e),
            votes_for: 0,
            votes_against: 0,
            eligible_voters: members.len(),
            status: ProposalStatus::Active,
            created_at: now,
            voting_ends_at,
            timelock_ends_at: 0,
        };

        let key = DataKey::Proposal(id);
        e.storage().persistent().set(&key, &proposal);
        extend_persistent_ttl(&e, &key);
        e.storage().instance().set(&DataKey::ProposalCount, &id);

        ProposalCreatedEvent {
            proposal_id: id,
            proposer,
            title,
            voting_ends_at,
        }
        .publish(&e);

        id
    }

    pub fn vote(e: Env, voter: Address, proposal_id: u64, support: bool) -> ProposalStatus {
        voter.require_auth();
        extend_instance_ttl(&e);
        let members = read_members(&e);
        if !members.contains(&voter) {
            panic!("voter must be a council member");
        }

        let key = DataKey::Proposal(proposal_id);
        let mut proposal: Proposal = e
            .storage()
            .persistent()
            .get(&key)
            .expect("proposal not found");
        if proposal.status != ProposalStatus::Active {
            panic!("proposal is not active");
        }
        if e.ledger().timestamp() > proposal.voting_ends_at {
            panic!("voting period ended");
        }

        let voted_key = DataKey::HasVoted(proposal_id, voter.clone());
        if e.storage().persistent().get(&voted_key).unwrap_or(false) {
            panic!("already voted");
        }
        e.storage().persistent().set(&voted_key, &true);
        extend_persistent_ttl(&e, &voted_key);

        if support {
            proposal.votes_for += 1;
        } else {
            proposal.votes_against += 1;
        }

        VoteCastEvent {
            proposal_id,
            voter,
            support,
        }
        .publish(&e);

        // Early resolution if quorum & decisive threshold reached
        let config = read_config(&e);
        let total_votes = proposal.votes_for + proposal.votes_against;
        let quorum_needed =
            (proposal.eligible_voters as u64 * config.quorum_bps as u64).div_ceil(10_000);
        let approval_needed = (proposal.eligible_voters as u64
            * config.approval_threshold_bps as u64)
            .div_ceil(10_000);

        if (total_votes as u64) >= quorum_needed && (proposal.votes_for as u64) >= approval_needed {
            proposal.status = ProposalStatus::Approved;
            proposal.timelock_ends_at = e.ledger().timestamp().saturating_add(config.timelock_secs);
        }

        let status = proposal.status;
        e.storage().persistent().set(&key, &proposal);
        extend_persistent_ttl(&e, &key);
        status
    }

    pub fn finalize_voting(e: Env, proposal_id: u64) -> ProposalStatus {
        let key = DataKey::Proposal(proposal_id);
        let mut proposal: Proposal = e
            .storage()
            .persistent()
            .get(&key)
            .expect("proposal not found");
        if proposal.status != ProposalStatus::Active {
            return proposal.status;
        }
        if e.ledger().timestamp() <= proposal.voting_ends_at {
            panic!("voting period still open");
        }
        let config = read_config(&e);
        let total_votes = proposal.votes_for + proposal.votes_against;
        let quorum_needed =
            (proposal.eligible_voters as u64 * config.quorum_bps as u64).div_ceil(10_000);
        let approval_needed =
            (total_votes as u64 * config.approval_threshold_bps as u64).div_ceil(10_000);

        if (total_votes as u64) >= quorum_needed
            && total_votes > 0
            && (proposal.votes_for as u64) >= approval_needed
        {
            proposal.status = ProposalStatus::Approved;
            proposal.timelock_ends_at = e.ledger().timestamp().saturating_add(config.timelock_secs);
        } else {
            proposal.status = ProposalStatus::Rejected;
        }

        let status = proposal.status;
        e.storage().persistent().set(&key, &proposal);
        extend_persistent_ttl(&e, &key);
        status
    }

    pub fn execute(e: Env, executor: Address, proposal_id: u64) -> Vec<bool> {
        executor.require_auth();
        extend_instance_ttl(&e);
        let members = read_members(&e);
        if executor != read_admin(&e) && !members.contains(&executor) {
            panic!("unauthorized executor");
        }

        let key = DataKey::Proposal(proposal_id);
        let mut proposal: Proposal = e
            .storage()
            .persistent()
            .get(&key)
            .expect("proposal not found");
        if proposal.status != ProposalStatus::Approved {
            panic!("proposal not approved");
        }
        if e.ledger().timestamp() < proposal.timelock_ends_at {
            panic!("timelock not expired");
        }

        let mut results = Vec::new(&e);
        let protected: Vec<Address> = e
            .storage()
            .instance()
            .get(&DataKey::ProtectedContracts)
            .unwrap_or_else(|| Vec::new(&e));

        for i in 0..proposal.actions.len() {
            let action = proposal.actions.get(i).unwrap();
            match action.protocol_action {
                ProtocolAction::EmergencyPause | ProtocolAction::EmergencyUnpause => {
                    let fn_name = if action.protocol_action == ProtocolAction::EmergencyPause {
                        Symbol::new(&e, "pause")
                    } else {
                        Symbol::new(&e, "unpause")
                    };
                    let mut all_ok = true;
                    for j in 0..protected.len() {
                        let target = protected.get(j).unwrap();
                        let args: Vec<Val> = vec![&e, e.current_contract_address().to_val()];
                        if proposal.allow_partial_execution {
                            let res =
                                e.try_invoke_contract::<(), InvokeError>(&target, &fn_name, args);
                            if res.is_err() {
                                all_ok = false;
                            }
                        } else {
                            e.invoke_contract::<()>(&target, &fn_name, args);
                        }
                    }
                    results.push_back(all_ok);
                }
                ProtocolAction::None => {
                    if proposal.allow_partial_execution {
                        let res = e.try_invoke_contract::<Val, InvokeError>(
                            &action.target,
                            &action.function,
                            action.args,
                        );
                        results.push_back(res.is_ok());
                    } else {
                        e.invoke_contract::<Val>(&action.target, &action.function, action.args);
                        results.push_back(true);
                    }
                }
            }
        }

        proposal.status = ProposalStatus::Executed;
        proposal.action_results = results.clone();
        e.storage().persistent().set(&key, &proposal);
        extend_persistent_ttl(&e, &key);

        ProposalExecutedEvent {
            proposal_id,
            executor,
            action_results: results.clone(),
        }
        .publish(&e);

        results
    }

    pub fn cancel_proposal(e: Env, admin: Address, proposal_id: u64) {
        require_admin(&e, &admin);
        let key = DataKey::Proposal(proposal_id);
        let mut proposal: Proposal = e
            .storage()
            .persistent()
            .get(&key)
            .expect("proposal not found");
        if proposal.status != ProposalStatus::Active && proposal.status != ProposalStatus::Approved
        {
            panic!("cannot cancel proposal in current status");
        }
        proposal.status = ProposalStatus::Cancelled;
        e.storage().persistent().set(&key, &proposal);
        extend_persistent_ttl(&e, &key);
        ProposalCancelledEvent { proposal_id }.publish(&e);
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

    // ── Read-Only Queries ──

    pub fn admin(e: Env) -> Address {
        read_admin(&e)
    }

    pub fn get_config(e: Env) -> GovernanceConfig {
        read_config(&e)
    }

    pub fn get_members(e: Env) -> Vec<Address> {
        read_members(&e)
    }

    pub fn proposal_count(e: Env) -> u64 {
        e.storage()
            .instance()
            .get(&DataKey::ProposalCount)
            .unwrap_or(0)
    }

    pub fn get_proposal(e: Env, proposal_id: u64) -> Option<Proposal> {
        let key = DataKey::Proposal(proposal_id);
        let p: Option<Proposal> = e.storage().persistent().get(&key);
        if p.is_some() {
            extend_persistent_ttl(&e, &key);
        }
        p
    }
}
