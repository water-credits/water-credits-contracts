#![no_std]
#![allow(clippy::too_many_arguments)]

use shared::{
    extend_instance_ttl, extend_persistent_ttl, generate_project_id, is_valid_methodology,
    is_valid_status, is_valid_status_transition, ProjectInfo,
};
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, vec, Address, BytesN, Env, IntoVal,
    String, Symbol, Val, Vec,
};

#[cfg(test)]
extern crate std;

// ── Events ──

#[contractevent(topics = ["project_registered"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectRegisteredEvent {
    #[topic]
    pub project_id: BytesN<32>,
    #[topic]
    pub owner: Address,
    pub name: String,
    pub hydrobasins_id: String,
    pub methodology_id: String,
    pub credit_token: Address,
    pub vintage_year: u32,
    pub annual_cap_m3: i128,
    pub registered_at: u64,
}

#[contractevent(topics = ["project_status_changed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectStatusChangedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    pub old_status: String,
    pub new_status: String,
}

#[contractevent(topics = ["project_owner_changed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectOwnerChangedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    pub old_owner: Address,
    pub new_owner: Address,
}

#[contractevent(topics = ["project_cap_updated"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectCapUpdatedEvent {
    #[topic]
    pub project_id: BytesN<32>,
    pub new_annual_cap_m3: i128,
}

#[contractevent(topics = ["contract_upgraded"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ContractUpgradedEvent {
    pub admin: Address,
    pub new_wasm_hash: BytesN<32>,
}

// ── Storage Keys ──

#[contracttype]
pub enum DataKey {
    // Instance
    Admin,
    CreditTokenWasmHash,
    MrvOracle,
    RetirementRegistry,
    PauseGuardian,
    ProjectCount,
    // Persistent
    Project(BytesN<32>),
    ProjectIdAt(u64),
    BasinProjectCount(String),
    BasinProjectAt(String, u64),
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
pub struct ProjectRegistry;

#[contractimpl]
impl ProjectRegistry {
    /// Initialize the unified Project Registry & SEP-41 Credit Token Factory.
    pub fn initialize(
        e: Env,
        admin: Address,
        credit_token_wasm_hash: BytesN<32>,
        mrv_oracle: Address,
        retirement_registry: Address,
        pause_guardian: Option<Address>,
    ) {
        if has_admin(&e) {
            panic!("already initialized");
        }
        e.storage().instance().set(&DataKey::Admin, &admin);
        e.storage()
            .instance()
            .set(&DataKey::CreditTokenWasmHash, &credit_token_wasm_hash);
        e.storage().instance().set(&DataKey::MrvOracle, &mrv_oracle);
        e.storage()
            .instance()
            .set(&DataKey::RetirementRegistry, &retirement_registry);
        if let Some(guardian) = pause_guardian {
            e.storage()
                .instance()
                .set(&DataKey::PauseGuardian, &guardian);
        }
        e.storage().instance().set(&DataKey::ProjectCount, &0u64);
        extend_instance_ttl(&e);
    }

    /// Register a new watershed restoration/efficiency project and atomically deploy
    /// and wire its dedicated SEP-41 `credit_token` contract.
    pub fn register_project(
        e: Env,
        admin: Address,
        name: String,
        token_symbol: String,
        hydrobasins_id: String,
        latitude: i64,
        longitude: i64,
        methodology_id: String,
        baseline_spec_cid: String,
        owner: Address,
        area_hectares: u64,
        vintage_year: u32,
        annual_cap_m3: i128,
    ) -> ProjectInfo {
        require_admin(&e, &admin);
        extend_instance_ttl(&e);

        if name.is_empty() || name.len() > 128 {
            panic!("invalid project name length");
        }
        if token_symbol.is_empty() || token_symbol.len() > 16 {
            panic!("invalid token symbol length");
        }
        if hydrobasins_id.is_empty() || hydrobasins_id.len() > 64 {
            panic!("invalid hydrobasins_id");
        }
        if !is_valid_methodology(&e, &methodology_id) {
            panic!("unsupported VWBA methodology");
        }
        if baseline_spec_cid.is_empty() {
            panic!("baseline_spec_cid required");
        }
        if !(-90_000_000..=90_000_000).contains(&latitude) {
            panic!("invalid latitude");
        }
        if !(-180_000_000..=180_000_000).contains(&longitude) {
            panic!("invalid longitude");
        }
        if area_hectares == 0 {
            panic!("area must be positive");
        }
        if !(2020..=2100).contains(&vintage_year) {
            panic!("invalid vintage year");
        }
        if annual_cap_m3 <= 0 {
            panic!("annual_cap_m3 must be positive");
        }

        let count: u64 = e
            .storage()
            .instance()
            .get(&DataKey::ProjectCount)
            .unwrap_or(0);
        let project_id = generate_project_id(
            &e,
            count,
            &name,
            &hydrobasins_id,
            &methodology_id,
            latitude,
            longitude,
            area_hectares,
        );

        let proj_key = DataKey::Project(project_id.clone());
        if e.storage().persistent().has(&proj_key) {
            panic!("project id collision");
        }

        let wasm_hash: BytesN<32> = e
            .storage()
            .instance()
            .get(&DataKey::CreditTokenWasmHash)
            .unwrap();
        let mrv_oracle: Address = e.storage().instance().get(&DataKey::MrvOracle).unwrap();
        let retirement_registry: Address = e
            .storage()
            .instance()
            .get(&DataKey::RetirementRegistry)
            .unwrap();
        let pause_guardian: Option<Address> = e.storage().instance().get(&DataKey::PauseGuardian);

        // Deploy SEP-41 credit_token via deterministic salt = project_id
        let token_address = e
            .deployer()
            .with_current_contract(project_id.clone())
            .deploy_contract(soroban_sdk::ContractExecutable::Wasm(wasm_hash), ());

        // Initialize the token with this contract's admin as token admin
        // Temporarily initialize with `self` as admin so we can wire minter, registry,
        // pause_guardian, and then transfer admin directly to `admin`? No — `credit_token`
        // uses timelocked admin transfer, so initialize with `admin` directly and authorize
        // through `admin` (who already signed this transaction!).
        let init_args: Vec<Val> = vec![
            &e,
            admin.clone().to_val(),
            name.clone().to_val(),
            token_symbol.to_val(),
            project_id.clone().to_val(),
            hydrobasins_id.clone().to_val(),
            methodology_id.clone().to_val(),
            vintage_year.into_val(&e),
            annual_cap_m3.into_val(&e),
        ];
        e.invoke_contract::<()>(&token_address, &Symbol::new(&e, "initialize"), init_args);

        e.invoke_contract::<()>(
            &token_address,
            &Symbol::new(&e, "set_minter"),
            vec![&e, admin.clone().to_val(), mrv_oracle.to_val()],
        );
        e.invoke_contract::<()>(
            &token_address,
            &Symbol::new(&e, "set_retirement_registry"),
            vec![
                &e,
                admin.clone().to_val(),
                retirement_registry.clone().to_val(),
            ],
        );
        e.invoke_contract::<()>(
            &token_address,
            &Symbol::new(&e, "set_require_registry"),
            vec![&e, admin.clone().to_val(), true.into_val(&e)],
        );
        if let Some(guardian) = pause_guardian {
            e.invoke_contract::<()>(
                &token_address,
                &Symbol::new(&e, "set_pause_guardian"),
                vec![&e, admin.clone().to_val(), guardian.to_val()],
            );
        }

        // Atomically authorize the newly deployed token on retirement_registry
        e.invoke_contract::<()>(
            &retirement_registry,
            &Symbol::new(&e, "set_authorized_caller"),
            vec![
                &e,
                e.current_contract_address().to_val(),
                token_address.clone().to_val(),
                true.into_val(&e),
            ],
        );

        let registered_at = e.ledger().timestamp();
        let info = ProjectInfo {
            id: project_id.clone(),
            name: name.clone(),
            hydrobasins_id: hydrobasins_id.clone(),
            latitude,
            longitude,
            methodology_id: methodology_id.clone(),
            baseline_spec_cid,
            owner: owner.clone(),
            credit_token: token_address.clone(),
            status: String::from_str(&e, "registered"),
            area_hectares,
            vintage_year,
            annual_cap_m3,
            registered_at,
        };

        e.storage().persistent().set(&proj_key, &info);
        extend_persistent_ttl(&e, &proj_key);

        let idx_key = DataKey::ProjectIdAt(count);
        e.storage().persistent().set(&idx_key, &project_id);
        extend_persistent_ttl(&e, &idx_key);

        let basin_cnt_key = DataKey::BasinProjectCount(hydrobasins_id.clone());
        let basin_pos: u64 = e.storage().persistent().get(&basin_cnt_key).unwrap_or(0);
        let basin_idx_key = DataKey::BasinProjectAt(hydrobasins_id.clone(), basin_pos);
        e.storage().persistent().set(&basin_idx_key, &project_id);
        extend_persistent_ttl(&e, &basin_idx_key);
        e.storage()
            .persistent()
            .set(&basin_cnt_key, &(basin_pos + 1));
        extend_persistent_ttl(&e, &basin_cnt_key);

        e.storage()
            .instance()
            .set(&DataKey::ProjectCount, &(count + 1));

        ProjectRegisteredEvent {
            project_id,
            owner,
            name,
            hydrobasins_id,
            methodology_id,
            credit_token: token_address,
            vintage_year,
            annual_cap_m3,
            registered_at,
        }
        .publish(&e);

        info
    }

    pub fn update_status(e: Env, admin: Address, project_id: BytesN<32>, new_status: String) {
        require_admin(&e, &admin);
        extend_instance_ttl(&e);
        if !is_valid_status(&e, &new_status) {
            panic!("invalid status");
        }
        let key = DataKey::Project(project_id.clone());
        let mut project: ProjectInfo = e
            .storage()
            .persistent()
            .get(&key)
            .expect("project not found");
        if project.status == new_status {
            return;
        }
        if !is_valid_status_transition(&e, &project.status, &new_status) {
            panic!("invalid status transition");
        }
        let old_status = project.status.clone();
        project.status = new_status.clone();
        e.storage().persistent().set(&key, &project);
        extend_persistent_ttl(&e, &key);

        ProjectStatusChangedEvent {
            project_id,
            old_status,
            new_status,
        }
        .publish(&e);
    }

    pub fn update_owner(e: Env, caller: Address, project_id: BytesN<32>, new_owner: Address) {
        caller.require_auth();
        extend_instance_ttl(&e);
        let key = DataKey::Project(project_id.clone());
        let mut project: ProjectInfo = e
            .storage()
            .persistent()
            .get(&key)
            .expect("project not found");
        if caller != read_admin(&e) && caller != project.owner {
            panic!("unauthorized");
        }
        let old_owner = project.owner.clone();
        project.owner = new_owner.clone();
        e.storage().persistent().set(&key, &project);
        extend_persistent_ttl(&e, &key);

        ProjectOwnerChangedEvent {
            project_id,
            old_owner,
            new_owner,
        }
        .publish(&e);
    }

    pub fn update_annual_cap(e: Env, admin: Address, project_id: BytesN<32>, new_cap_m3: i128) {
        require_admin(&e, &admin);
        if new_cap_m3 <= 0 {
            panic!("annual_cap_m3 must be positive");
        }
        let key = DataKey::Project(project_id.clone());
        let mut project: ProjectInfo = e
            .storage()
            .persistent()
            .get(&key)
            .expect("project not found");
        project.annual_cap_m3 = new_cap_m3;
        e.storage().persistent().set(&key, &project);
        extend_persistent_ttl(&e, &key);

        // Sync max_supply on the deployed credit_token
        e.invoke_contract::<()>(
            &project.credit_token,
            &Symbol::new(&e, "set_max_supply"),
            vec![&e, admin.to_val(), new_cap_m3.into_val(&e)],
        );

        ProjectCapUpdatedEvent {
            project_id,
            new_annual_cap_m3: new_cap_m3,
        }
        .publish(&e);
    }

    pub fn set_credit_token_wasm_hash(e: Env, admin: Address, wasm_hash: BytesN<32>) {
        require_admin(&e, &admin);
        e.storage()
            .instance()
            .set(&DataKey::CreditTokenWasmHash, &wasm_hash);
        extend_instance_ttl(&e);
    }

    pub fn set_mrv_oracle(e: Env, admin: Address, mrv_oracle: Address) {
        require_admin(&e, &admin);
        e.storage().instance().set(&DataKey::MrvOracle, &mrv_oracle);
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

    // ── Read-Only Queries ──

    pub fn admin(e: Env) -> Address {
        read_admin(&e)
    }

    pub fn mrv_oracle(e: Env) -> Address {
        e.storage().instance().get(&DataKey::MrvOracle).unwrap()
    }

    pub fn retirement_registry(e: Env) -> Address {
        e.storage()
            .instance()
            .get(&DataKey::RetirementRegistry)
            .unwrap()
    }

    pub fn project_count(e: Env) -> u64 {
        e.storage()
            .instance()
            .get(&DataKey::ProjectCount)
            .unwrap_or(0)
    }

    pub fn get_project(e: Env, project_id: BytesN<32>) -> Option<ProjectInfo> {
        let key = DataKey::Project(project_id);
        let project: Option<ProjectInfo> = e.storage().persistent().get(&key);
        if project.is_some() {
            extend_persistent_ttl(&e, &key);
        }
        project
    }

    pub fn list_projects(e: Env, offset: u64, limit: u32) -> Vec<ProjectInfo> {
        let total = Self::project_count(e.clone());
        let end = offset.saturating_add(limit as u64).min(total);
        let mut out = Vec::new(&e);
        for pos in offset..end {
            if let Some(pid) = e
                .storage()
                .persistent()
                .get::<_, BytesN<32>>(&DataKey::ProjectIdAt(pos))
            {
                if let Some(info) = Self::get_project(e.clone(), pid) {
                    out.push_back(info);
                }
            }
        }
        out
    }

    pub fn list_projects_by_basin(
        e: Env,
        hydrobasins_id: String,
        offset: u64,
        limit: u32,
    ) -> Vec<ProjectInfo> {
        let total: u64 = e
            .storage()
            .persistent()
            .get(&DataKey::BasinProjectCount(hydrobasins_id.clone()))
            .unwrap_or(0);
        let end = offset.saturating_add(limit as u64).min(total);
        let mut out = Vec::new(&e);
        for pos in offset..end {
            if let Some(pid) = e
                .storage()
                .persistent()
                .get::<_, BytesN<32>>(&DataKey::BasinProjectAt(hydrobasins_id.clone(), pos))
            {
                if let Some(info) = Self::get_project(e.clone(), pid) {
                    out.push_back(info);
                }
            }
        }
        out
    }
}
