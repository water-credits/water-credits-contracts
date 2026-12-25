#![no_std]
#![allow(clippy::too_many_arguments)]

use shared::{extend_instance_ttl, extend_persistent_ttl};
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, Address, BytesN, Env, String, Vec,
};

#[cfg(test)]
extern crate std;

// ── Events ──

#[contractevent(topics = ["retirement_recorded"])]
#[derive(Clone, Debug, PartialEq)]
pub struct RetirementRecordedEvent {
    #[topic]
    pub retiree: Address,
    #[topic]
    pub project_id: BytesN<32>,
    pub record_id: u64,
    pub beneficiary: String,
    pub hydrobasins_id: String,
    pub vintage_year: u32,
    pub credit_token: Address,
    pub amount: i128,
    pub purpose: String,
    pub metadata_uri: String,
    pub timestamp: u64,
}

#[contractevent(topics = ["caller_authorized"])]
#[derive(Clone, Debug, PartialEq)]
pub struct CallerAuthorizedEvent {
    #[topic]
    pub caller: Address,
    pub authorized: bool,
}

#[contractevent(topics = ["contract_upgraded"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ContractUpgradedEvent {
    pub admin: Address,
    pub new_wasm_hash: BytesN<32>,
}

// ── Data Types ──

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RetirementRecord {
    pub id: u64,
    pub retiree: Address,
    pub beneficiary: String,
    pub project_id: BytesN<32>,
    pub hydrobasins_id: String,
    pub vintage_year: u32,
    pub credit_token: Address,
    pub amount: i128,
    pub purpose: String,
    pub metadata_uri: String,
    pub timestamp: u64,
}

#[contracttype]
pub enum DataKey {
    // Instance
    Admin,
    Registrar,
    RecordCount,
    TotalRetired,
    // Persistent
    AuthorizedCaller(Address),
    Record(u64),
    RetireeCount(Address),
    RetireeIndex(Address, u64),
    ProjectCount(BytesN<32>),
    ProjectIndex(BytesN<32>, u64),
    ProjectTotalRetired(BytesN<32>),
    BasinCount(String),
    BasinIndex(String, u64),
    BasinTotalRetired(String),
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

#[contract]
pub struct RetirementRegistry;

#[contractimpl]
impl RetirementRegistry {
    /// Initialize the global anti-double-counting retirement ledger.
    pub fn initialize(e: Env, admin: Address) {
        if has_admin(&e) {
            panic!("already initialized");
        }
        e.storage().instance().set(&DataKey::Admin, &admin);
        e.storage().instance().set(&DataKey::RecordCount, &0u64);
        e.storage().instance().set(&DataKey::TotalRetired, &0i128);
        extend_instance_ttl(&e);
    }

    /// Set the `project_registry` contract as registrar so newly deployed SEP-41
    /// `credit_token` instances can be atomically authorized during project registration.
    pub fn set_registrar(e: Env, admin: Address, registrar: Address) {
        require_admin(&e, &admin);
        e.storage().instance().set(&DataKey::Registrar, &registrar);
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

    pub fn registrar(e: Env) -> Option<Address> {
        e.storage().instance().get(&DataKey::Registrar)
    }

    /// Authorize or revoke a credit token contract. Callable by admin or registrar.
    pub fn set_authorized_caller(
        e: Env,
        caller_auth: Address,
        token_contract: Address,
        authorized: bool,
    ) {
        caller_auth.require_auth();
        let admin = read_admin(&e);
        let registrar: Option<Address> = e.storage().instance().get(&DataKey::Registrar);
        if caller_auth != admin && registrar.as_ref() != Some(&caller_auth) {
            panic!("unauthorized");
        }
        let key = DataKey::AuthorizedCaller(token_contract.clone());
        e.storage().persistent().set(&key, &authorized);
        extend_persistent_ttl(&e, &key);
        extend_instance_ttl(&e);
        CallerAuthorizedEvent {
            caller: token_contract,
            authorized,
        }
        .publish(&e);
    }

    pub fn is_authorized_caller(e: Env, caller: Address) -> bool {
        e.storage()
            .persistent()
            .get(&DataKey::AuthorizedCaller(caller))
            .unwrap_or(false)
    }

    /// Append an immutable retirement record. Callable only by an authorized `credit_token`
    /// contract (invoked atomically from `credit_token::retire`) or admin.
    pub fn record_retirement(
        e: Env,
        caller: Address,
        retiree: Address,
        beneficiary: String,
        project_id: BytesN<32>,
        hydrobasins_id: String,
        vintage_year: u32,
        amount: i128,
        purpose: String,
        metadata_uri: String,
    ) -> u64 {
        caller.require_auth();
        let admin = read_admin(&e);
        let authorized: bool = e
            .storage()
            .persistent()
            .get(&DataKey::AuthorizedCaller(caller.clone()))
            .unwrap_or(false);
        if caller != admin && !authorized {
            panic!("unauthorized");
        }
        if amount <= 0 {
            panic!("amount must be positive");
        }
        extend_instance_ttl(&e);

        let total: i128 = e
            .storage()
            .instance()
            .get(&DataKey::TotalRetired)
            .unwrap_or(0);
        let new_total = total.checked_add(amount).expect("total_retired overflow");

        let count: u64 = e
            .storage()
            .instance()
            .get(&DataKey::RecordCount)
            .unwrap_or(0);
        let record_id = count.checked_add(1).expect("record_count overflow");
        let timestamp = e.ledger().timestamp();

        let record = RetirementRecord {
            id: record_id,
            retiree: retiree.clone(),
            beneficiary: beneficiary.clone(),
            project_id: project_id.clone(),
            hydrobasins_id: hydrobasins_id.clone(),
            vintage_year,
            credit_token: caller.clone(),
            amount,
            purpose: purpose.clone(),
            metadata_uri: metadata_uri.clone(),
            timestamp,
        };

        let rec_key = DataKey::Record(record_id);
        e.storage().persistent().set(&rec_key, &record);
        extend_persistent_ttl(&e, &rec_key);

        // Index by retiree
        let r_cnt_key = DataKey::RetireeCount(retiree.clone());
        let r_pos: u64 = e.storage().persistent().get(&r_cnt_key).unwrap_or(0);
        let r_idx_key = DataKey::RetireeIndex(retiree.clone(), r_pos);
        e.storage().persistent().set(&r_idx_key, &record_id);
        extend_persistent_ttl(&e, &r_idx_key);
        e.storage().persistent().set(&r_cnt_key, &(r_pos + 1));
        extend_persistent_ttl(&e, &r_cnt_key);

        // Index by project
        let p_cnt_key = DataKey::ProjectCount(project_id.clone());
        let p_pos: u64 = e.storage().persistent().get(&p_cnt_key).unwrap_or(0);
        let p_idx_key = DataKey::ProjectIndex(project_id.clone(), p_pos);
        e.storage().persistent().set(&p_idx_key, &record_id);
        extend_persistent_ttl(&e, &p_idx_key);
        e.storage().persistent().set(&p_cnt_key, &(p_pos + 1));
        extend_persistent_ttl(&e, &p_cnt_key);

        let p_tot_key = DataKey::ProjectTotalRetired(project_id.clone());
        let p_tot: i128 = e.storage().persistent().get(&p_tot_key).unwrap_or(0);
        e.storage()
            .persistent()
            .set(&p_tot_key, &p_tot.checked_add(amount).expect("overflow"));
        extend_persistent_ttl(&e, &p_tot_key);

        // Index by HydroBASINS watershed basin
        let b_cnt_key = DataKey::BasinCount(hydrobasins_id.clone());
        let b_pos: u64 = e.storage().persistent().get(&b_cnt_key).unwrap_or(0);
        let b_idx_key = DataKey::BasinIndex(hydrobasins_id.clone(), b_pos);
        e.storage().persistent().set(&b_idx_key, &record_id);
        extend_persistent_ttl(&e, &b_idx_key);
        e.storage().persistent().set(&b_cnt_key, &(b_pos + 1));
        extend_persistent_ttl(&e, &b_cnt_key);

        let b_tot_key = DataKey::BasinTotalRetired(hydrobasins_id.clone());
        let b_tot: i128 = e.storage().persistent().get(&b_tot_key).unwrap_or(0);
        e.storage()
            .persistent()
            .set(&b_tot_key, &b_tot.checked_add(amount).expect("overflow"));
        extend_persistent_ttl(&e, &b_tot_key);

        e.storage()
            .instance()
            .set(&DataKey::TotalRetired, &new_total);
        e.storage()
            .instance()
            .set(&DataKey::RecordCount, &record_id);

        RetirementRecordedEvent {
            retiree,
            project_id,
            record_id,
            beneficiary,
            hydrobasins_id,
            vintage_year,
            credit_token: caller,
            amount,
            purpose,
            metadata_uri,
            timestamp,
        }
        .publish(&e);

        record_id
    }

    // ── Read-Only Queries ──

    pub fn get_record(e: Env, id: u64) -> Option<RetirementRecord> {
        let key = DataKey::Record(id);
        let rec: Option<RetirementRecord> = e.storage().persistent().get(&key);
        if rec.is_some() {
            extend_persistent_ttl(&e, &key);
        }
        rec
    }

    pub fn total_retired(e: Env) -> i128 {
        e.storage()
            .instance()
            .get(&DataKey::TotalRetired)
            .unwrap_or(0)
    }

    pub fn record_count(e: Env) -> u64 {
        e.storage()
            .instance()
            .get(&DataKey::RecordCount)
            .unwrap_or(0)
    }

    pub fn project_total_retired(e: Env, project_id: BytesN<32>) -> i128 {
        e.storage()
            .persistent()
            .get(&DataKey::ProjectTotalRetired(project_id))
            .unwrap_or(0)
    }

    pub fn basin_total_retired(e: Env, hydrobasins_id: String) -> i128 {
        e.storage()
            .persistent()
            .get(&DataKey::BasinTotalRetired(hydrobasins_id))
            .unwrap_or(0)
    }

    pub fn get_retirements_by_retiree(
        e: Env,
        retiree: Address,
        offset: u64,
        limit: u32,
    ) -> Vec<RetirementRecord> {
        let total: u64 = e
            .storage()
            .persistent()
            .get(&DataKey::RetireeCount(retiree.clone()))
            .unwrap_or(0);
        let mut out = Vec::new(&e);
        let end = offset.saturating_add(limit as u64).min(total);
        for pos in offset..end {
            if let Some(id) = e
                .storage()
                .persistent()
                .get::<_, u64>(&DataKey::RetireeIndex(retiree.clone(), pos))
            {
                if let Some(rec) = Self::get_record(e.clone(), id) {
                    out.push_back(rec);
                }
            }
        }
        out
    }

    pub fn get_retirements_by_project(
        e: Env,
        project_id: BytesN<32>,
        offset: u64,
        limit: u32,
    ) -> Vec<RetirementRecord> {
        let total: u64 = e
            .storage()
            .persistent()
            .get(&DataKey::ProjectCount(project_id.clone()))
            .unwrap_or(0);
        let mut out = Vec::new(&e);
        let end = offset.saturating_add(limit as u64).min(total);
        for pos in offset..end {
            if let Some(id) = e
                .storage()
                .persistent()
                .get::<_, u64>(&DataKey::ProjectIndex(project_id.clone(), pos))
            {
                if let Some(rec) = Self::get_record(e.clone(), id) {
                    out.push_back(rec);
                }
            }
        }
        out
    }

    pub fn get_retirements_by_basin(
        e: Env,
        hydrobasins_id: String,
        offset: u64,
        limit: u32,
    ) -> Vec<RetirementRecord> {
        let total: u64 = e
            .storage()
            .persistent()
            .get(&DataKey::BasinCount(hydrobasins_id.clone()))
            .unwrap_or(0);
        let mut out = Vec::new(&e);
        let end = offset.saturating_add(limit as u64).min(total);
        for pos in offset..end {
            if let Some(id) = e
                .storage()
                .persistent()
                .get::<_, u64>(&DataKey::BasinIndex(hydrobasins_id.clone(), pos))
            {
                if let Some(rec) = Self::get_record(e.clone(), id) {
                    out.push_back(rec);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::ONE_CREDIT;
    use soroban_sdk::testutils::Address as _;

    #[test]
    fn test_record_and_query_by_retiree_project_and_basin() {
        let e = Env::default();
        e.mock_all_auths();
        let id = e.register(RetirementRegistry, ());
        let client = RetirementRegistryClient::new(&e, &id);
        let admin = Address::generate(&e);
        let registrar = Address::generate(&e);
        let token = Address::generate(&e);
        let retiree = Address::generate(&e);
        let project_id = BytesN::from_array(&e, &[1u8; 32]);
        let basin = String::from_str(&e, "HB06-1060000010");

        client.initialize(&admin);
        client.set_registrar(&admin, &registrar);
        client.set_authorized_caller(&registrar, &token, &true);

        let rec_id = client.record_retirement(
            &token,
            &retiree,
            &String::from_str(&e, "Acme Corp"),
            &project_id,
            &basin,
            &2026u32,
            &(50 * ONE_CREDIT),
            &String::from_str(&e, "Water Positive 2030"),
            &String::from_str(&e, "ipfs://cert1"),
        );
        assert_eq!(rec_id, 1);
        assert_eq!(client.total_retired(), 50 * ONE_CREDIT);
        assert_eq!(client.project_total_retired(&project_id), 50 * ONE_CREDIT);
        assert_eq!(client.basin_total_retired(&basin), 50 * ONE_CREDIT);
        assert_eq!(
            client.get_retirements_by_retiree(&retiree, &0, &10).len(),
            1
        );
        assert_eq!(
            client
                .get_retirements_by_project(&project_id, &0, &10)
                .len(),
            1
        );
        assert_eq!(client.get_retirements_by_basin(&basin, &0, &10).len(), 1);
    }
}
