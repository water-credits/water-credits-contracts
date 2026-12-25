#![no_std]
#![allow(clippy::too_many_arguments)]

use shared::{extend_instance_ttl, extend_persistent_ttl, CREDIT_DECIMALS};
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, token::TokenInterface, vec, Address,
    BytesN, Env, IntoVal, MuxedAddress, String, Symbol, Val, Vec,
};

#[cfg(test)]
extern crate std;

// ── SEP-41 Standard Events ──

#[contractevent(topics = ["approve"])]
#[derive(Clone, Debug, PartialEq)]
pub struct ApproveEvent {
    #[topic]
    pub from: Address,
    #[topic]
    pub spender: Address,
    pub amount: i128,
    pub live_until_ledger: u32,
}

#[contractevent(topics = ["transfer"], data_format = "single-value")]
#[derive(Clone, Debug, PartialEq)]
pub struct TransferEvent {
    #[topic]
    pub from: Address,
    #[topic]
    pub to: Address,
    pub amount: i128,
}

#[contractevent(topics = ["burn"], data_format = "single-value")]
#[derive(Clone, Debug, PartialEq)]
pub struct BurnEvent {
    #[topic]
    pub from: Address,
    pub amount: i128,
}

// ── Water Credit RWA Extension Events ──

#[contractevent(topics = ["mint"])]
#[derive(Clone, Debug, PartialEq)]
pub struct MintVerifiedEvent {
    #[topic]
    pub to: Address,
    pub amount: i128,
    pub claim_id: u64,
    pub evidence_cid: String,
}

#[contractevent(topics = ["retire"])]
#[derive(Clone, Debug, PartialEq)]
pub struct RetireEvent {
    #[topic]
    pub holder: Address,
    pub amount: i128,
    pub beneficiary: String,
    pub purpose: String,
    pub metadata_uri: String,
    pub certificate_index: u64,
    pub registry_record_id: Option<u64>,
}

#[contractevent(topics = ["paused"])]
#[derive(Clone, Debug, PartialEq)]
pub struct PausedEvent {
    pub caller: Address,
    pub paused: bool,
}

#[contractevent(topics = ["admin_proposed"])]
#[derive(Clone, Debug, PartialEq)]
pub struct AdminProposedEvent {
    #[topic]
    pub current_admin: Address,
    pub new_admin: Address,
    pub active_after: u64,
}

#[contractevent(topics = ["admin_transferred"])]
#[derive(Clone, Debug, PartialEq)]
pub struct AdminTransferredEvent {
    #[topic]
    pub old_admin: Address,
    pub new_admin: Address,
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
pub struct CreditMetadata {
    pub project_id: BytesN<32>,
    /// HydroBASINS watershed basin identifier.
    pub hydrobasins_id: String,
    /// WRI VWBA v2.0 methodology identifier.
    pub methodology_id: String,
    /// Issuance vintage year (e.g., 2026).
    pub vintage_year: u32,
    pub issuance_date: u64,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct AllowanceValue {
    pub amount: i128,
    pub live_until_ledger: u32,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RetirementCertificate {
    pub retiree: Address,
    pub beneficiary: String,
    pub project_id: BytesN<32>,
    pub hydrobasins_id: String,
    pub vintage_year: u32,
    pub amount: i128,
    pub purpose: String,
    pub timestamp: u64,
    pub metadata_uri: String,
    pub registry_record_id: Option<u64>,
}

#[contracttype]
pub enum DataKey {
    // Instance
    Admin,
    PendingAdmin,
    PendingAdminActiveAfter,
    Minter,
    PauseGuardian,
    RetirementRegistry,
    RequireRegistry,
    Name,
    Symbol,
    Decimals,
    Metadata,
    TotalSupply,
    TotalRetired,
    TotalBurned,
    EverMinted,
    MaxSupply,
    Paused,
    CertCount,
    // Persistent
    Balance(Address),
    Allowance(Address, Address),
    Cert(u64),
}

// ── Storage Helpers ──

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

fn require_minter(e: &Env, caller: &Address) {
    caller.require_auth();
    let admin = read_admin(e);
    let minter: Option<Address> = e.storage().instance().get(&DataKey::Minter);
    if *caller != admin && minter.as_ref() != Some(caller) {
        panic!("unauthorized minter");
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
        panic!("contract is paused");
    }
}

fn read_balance(e: &Env, addr: &Address) -> i128 {
    let key = DataKey::Balance(addr.clone());
    let val: i128 = e.storage().persistent().get(&key).unwrap_or(0);
    if val > 0 {
        extend_persistent_ttl(e, &key);
    }
    val
}

fn write_balance(e: &Env, addr: &Address, amount: i128) {
    let key = DataKey::Balance(addr.clone());
    e.storage().persistent().set(&key, &amount);
    extend_persistent_ttl(e, &key);
}

fn read_allowance_val(e: &Env, from: &Address, spender: &Address) -> AllowanceValue {
    let key = DataKey::Allowance(from.clone(), spender.clone());
    match e.storage().persistent().get::<_, AllowanceValue>(&key) {
        Some(val) if val.live_until_ledger >= e.ledger().sequence() => {
            extend_persistent_ttl(e, &key);
            val
        }
        _ => AllowanceValue {
            amount: 0,
            live_until_ledger: 0,
        },
    }
}

fn write_allowance(
    e: &Env,
    from: &Address,
    spender: &Address,
    amount: i128,
    live_until_ledger: u32,
) {
    let key = DataKey::Allowance(from.clone(), spender.clone());
    let val = AllowanceValue {
        amount,
        live_until_ledger,
    };
    e.storage().persistent().set(&key, &val);
    if amount > 0 {
        let live_for = live_until_ledger
            .saturating_sub(e.ledger().sequence())
            .max(1);
        let max_safe = e.storage().max_ttl().saturating_sub(1);
        let bump = live_for.min(max_safe);
        if bump > 0 {
            e.storage().persistent().extend_ttl(&key, bump, bump);
        }
    }
}

fn spend_allowance(e: &Env, from: &Address, spender: &Address, amount: i128) {
    let current = read_allowance_val(e, from, spender);
    if current.amount < amount {
        panic!("insufficient allowance");
    }
    write_allowance(
        e,
        from,
        spender,
        current.amount - amount,
        current.live_until_ledger,
    );
}

fn read_i128(e: &Env, key: DataKey) -> i128 {
    e.storage().instance().get(&key).unwrap_or(0)
}

fn write_i128(e: &Env, key: DataKey, val: i128) {
    e.storage().instance().set(&key, &val);
}

fn burn_internal(e: &Env, from: &Address, amount: i128) {
    if amount < 0 {
        panic!("amount must be non-negative");
    }
    let bal = read_balance(e, from);
    if bal < amount {
        panic!("insufficient balance");
    }
    if amount > 0 {
        write_balance(e, from, bal - amount);
        let total = read_i128(e, DataKey::TotalSupply);
        write_i128(e, DataKey::TotalSupply, total - amount);
        let burned = read_i128(e, DataKey::TotalBurned)
            .checked_add(amount)
            .expect("total_burned overflow");
        write_i128(e, DataKey::TotalBurned, burned);
    }
    BurnEvent {
        from: from.clone(),
        amount,
    }
    .publish(e);
}

// ── Contract Definition ──

#[contract]
pub struct CreditToken;

// ── Strict SEP-41 TokenInterface Implementation ──

#[contractimpl]
impl TokenInterface for CreditToken {
    fn allowance(env: Env, from: Address, spender: Address) -> i128 {
        extend_instance_ttl(&env);
        read_allowance_val(&env, &from, &spender).amount
    }

    fn approve(env: Env, from: Address, spender: Address, amount: i128, live_until_ledger: u32) {
        from.require_auth();
        if amount < 0 {
            panic!("amount must be non-negative");
        }
        if amount > 0 && live_until_ledger < env.ledger().sequence() {
            panic!("live_until_ledger is in the past");
        }
        extend_instance_ttl(&env);
        write_allowance(&env, &from, &spender, amount, live_until_ledger);
        ApproveEvent {
            from,
            spender,
            amount,
            live_until_ledger,
        }
        .publish(&env);
    }

    fn balance(env: Env, id: Address) -> i128 {
        extend_instance_ttl(&env);
        read_balance(&env, &id)
    }

    fn transfer(env: Env, from: Address, to: MuxedAddress, amount: i128) {
        from.require_auth();
        require_not_paused(&env);
        if amount < 0 {
            panic!("amount must be non-negative");
        }
        extend_instance_ttl(&env);

        let to_addr = to.address();
        let from_bal = read_balance(&env, &from);
        if from_bal < amount {
            panic!("insufficient balance");
        }
        if amount > 0 {
            write_balance(&env, &from, from_bal - amount);
            let to_bal = read_balance(&env, &to_addr);
            write_balance(
                &env,
                &to_addr,
                to_bal.checked_add(amount).expect("balance overflow"),
            );
        }
        TransferEvent {
            from,
            to: to_addr,
            amount,
        }
        .publish(&env);
    }

    fn transfer_from(env: Env, spender: Address, from: Address, to: Address, amount: i128) {
        spender.require_auth();
        require_not_paused(&env);
        if amount < 0 {
            panic!("amount must be non-negative");
        }
        extend_instance_ttl(&env);
        spend_allowance(&env, &from, &spender, amount);

        let from_bal = read_balance(&env, &from);
        if from_bal < amount {
            panic!("insufficient balance");
        }
        if amount > 0 {
            write_balance(&env, &from, from_bal - amount);
            let to_bal = read_balance(&env, &to);
            write_balance(
                &env,
                &to,
                to_bal.checked_add(amount).expect("balance overflow"),
            );
        }
        TransferEvent { from, to, amount }.publish(&env);
    }

    fn burn(env: Env, from: Address, amount: i128) {
        from.require_auth();
        require_not_paused(&env);
        extend_instance_ttl(&env);
        burn_internal(&env, &from, amount);
    }

    fn burn_from(env: Env, spender: Address, from: Address, amount: i128) {
        spender.require_auth();
        require_not_paused(&env);
        extend_instance_ttl(&env);
        spend_allowance(&env, &from, &spender, amount);
        burn_internal(&env, &from, amount);
    }

    fn decimals(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::Decimals)
            .expect("not initialized")
    }

    fn name(env: Env) -> String {
        env.storage()
            .instance()
            .get(&DataKey::Name)
            .expect("not initialized")
    }

    fn symbol(env: Env) -> String {
        env.storage()
            .instance()
            .get(&DataKey::Symbol)
            .expect("not initialized")
    }
}

// ── Water Credit RWA Extension Interface ──

#[contractimpl]
impl CreditToken {
    /// Initialize the SEP-41 Water Benefit Credit token for a registered watershed project.
    pub fn initialize(
        e: Env,
        admin: Address,
        name: String,
        symbol: String,
        project_id: BytesN<32>,
        hydrobasins_id: String,
        methodology_id: String,
        vintage_year: u32,
        max_supply: i128,
    ) {
        if has_admin(&e) {
            panic!("already initialized");
        }
        if max_supply < 0 {
            panic!("max supply must be non-negative");
        }

        let metadata = CreditMetadata {
            project_id,
            hydrobasins_id,
            methodology_id,
            vintage_year,
            issuance_date: e.ledger().timestamp(),
        };

        e.storage().instance().set(&DataKey::Admin, &admin);
        e.storage().instance().set(&DataKey::Name, &name);
        e.storage().instance().set(&DataKey::Symbol, &symbol);
        e.storage()
            .instance()
            .set(&DataKey::Decimals, &CREDIT_DECIMALS);
        e.storage().instance().set(&DataKey::Metadata, &metadata);
        e.storage().instance().set(&DataKey::MaxSupply, &max_supply);
        write_i128(&e, DataKey::TotalSupply, 0);
        write_i128(&e, DataKey::TotalRetired, 0);
        write_i128(&e, DataKey::TotalBurned, 0);
        write_i128(&e, DataKey::EverMinted, 0);
        e.storage().instance().set(&DataKey::CertCount, &0u64);
        e.storage().instance().set(&DataKey::Paused, &false);
        extend_instance_ttl(&e);
    }

    // ── Minting (MRV Oracle / Admin) ──

    /// Mint verified water benefit credits backed by an MRV attestation claim and IPFS evidence CID.
    pub fn mint_verified(
        e: Env,
        minter: Address,
        to: Address,
        amount: i128,
        claim_id: u64,
        evidence_cid: String,
    ) {
        if amount <= 0 {
            panic!("amount must be positive");
        }
        if evidence_cid.is_empty() {
            panic!("evidence_cid required");
        }
        require_not_paused(&e);
        require_minter(&e, &minter);
        extend_instance_ttl(&e);

        let ever_minted = read_i128(&e, DataKey::EverMinted);
        let new_ever_minted = ever_minted
            .checked_add(amount)
            .expect("ever_minted overflow");
        let max_supply = read_i128(&e, DataKey::MaxSupply);
        if max_supply > 0 && new_ever_minted > max_supply {
            panic!("max supply cap exceeded");
        }

        let total = read_i128(&e, DataKey::TotalSupply);
        let new_total = total.checked_add(amount).expect("total_supply overflow");
        let bal = read_balance(&e, &to);
        write_balance(&e, &to, bal.checked_add(amount).expect("balance overflow"));
        write_i128(&e, DataKey::TotalSupply, new_total);
        write_i128(&e, DataKey::EverMinted, new_ever_minted);

        MintVerifiedEvent {
            to,
            amount,
            claim_id,
            evidence_cid,
        }
        .publish(&e);
    }

    // ── Non-Custodial Retirement ──

    /// Permanently retire water credits held by `holder` and record an immutable
    /// Stewardship Certificate in the global `retirement_registry`.
    pub fn retire(
        e: Env,
        holder: Address,
        amount: i128,
        beneficiary: String,
        purpose: String,
        metadata_uri: String,
    ) -> RetirementCertificate {
        if amount <= 0 {
            panic!("amount must be positive");
        }
        if beneficiary.is_empty() {
            panic!("beneficiary required");
        }
        require_not_paused(&e);
        holder.require_auth();
        extend_instance_ttl(&e);

        let bal = read_balance(&e, &holder);
        if bal < amount {
            panic!("insufficient balance");
        }

        let metadata: CreditMetadata = e.storage().instance().get(&DataKey::Metadata).unwrap();
        let registry_addr: Option<Address> =
            e.storage().instance().get(&DataKey::RetirementRegistry);
        let require_registry: bool = e
            .storage()
            .instance()
            .get(&DataKey::RequireRegistry)
            .unwrap_or(false);

        if registry_addr.is_none() && require_registry {
            panic!("retirement registry required");
        }

        let total = read_i128(&e, DataKey::TotalSupply);
        let retired = read_i128(&e, DataKey::TotalRetired);

        // Update accounting before cross-contract call (Soroban rolls back atomically on trap).
        write_balance(&e, &holder, bal - amount);
        write_i128(&e, DataKey::TotalSupply, total - amount);
        write_i128(
            &e,
            DataKey::TotalRetired,
            retired.checked_add(amount).expect("total_retired overflow"),
        );

        let registry_record_id = if let Some(registry) = registry_addr {
            let record_args: Vec<Val> = vec![
                &e,
                e.current_contract_address().to_val(),
                holder.to_val(),
                beneficiary.to_val(),
                metadata.project_id.to_val(),
                metadata.hydrobasins_id.to_val(),
                metadata.vintage_year.into_val(&e),
                amount.into_val(&e),
                purpose.to_val(),
                metadata_uri.to_val(),
            ];
            let rec_id: u64 = e.invoke_contract(
                &registry,
                &Symbol::new(&e, "record_retirement"),
                record_args,
            );
            Some(rec_id)
        } else {
            None
        };

        let cert_index: u64 = e.storage().instance().get(&DataKey::CertCount).unwrap_or(0);
        let cert = RetirementCertificate {
            retiree: holder.clone(),
            beneficiary: beneficiary.clone(),
            project_id: metadata.project_id,
            hydrobasins_id: metadata.hydrobasins_id,
            vintage_year: metadata.vintage_year,
            amount,
            purpose: purpose.clone(),
            timestamp: e.ledger().timestamp(),
            metadata_uri: metadata_uri.clone(),
            registry_record_id,
        };

        let cert_key = DataKey::Cert(cert_index);
        e.storage().persistent().set(&cert_key, &cert);
        extend_persistent_ttl(&e, &cert_key);
        e.storage()
            .instance()
            .set(&DataKey::CertCount, &(cert_index + 1));

        RetireEvent {
            holder,
            amount,
            beneficiary,
            purpose,
            metadata_uri,
            certificate_index: cert_index,
            registry_record_id,
        }
        .publish(&e);

        cert
    }

    // ── Admin & Emergency Controls ──

    pub fn admin(e: Env) -> Address {
        read_admin(&e)
    }

    pub fn propose_admin(e: Env, admin: Address, new_admin: Address, delay_secs: u64) {
        require_admin(&e, &admin);
        extend_instance_ttl(&e);
        let active_after = e.ledger().timestamp().saturating_add(delay_secs);
        e.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &new_admin);
        e.storage()
            .instance()
            .set(&DataKey::PendingAdminActiveAfter, &active_after);
        AdminProposedEvent {
            current_admin: admin,
            new_admin,
            active_after,
        }
        .publish(&e);
    }

    pub fn accept_admin(e: Env, new_admin: Address) {
        new_admin.require_auth();
        let pending: Address = e
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .expect("no pending admin");
        if pending != new_admin {
            panic!("unauthorized");
        }
        let active_after: u64 = e
            .storage()
            .instance()
            .get(&DataKey::PendingAdminActiveAfter)
            .expect("no pending admin");
        if e.ledger().timestamp() < active_after {
            panic!("timelock not expired");
        }
        let old_admin = read_admin(&e);
        e.storage().instance().set(&DataKey::Admin, &new_admin);
        e.storage().instance().remove(&DataKey::PendingAdmin);
        e.storage()
            .instance()
            .remove(&DataKey::PendingAdminActiveAfter);
        extend_instance_ttl(&e);
        AdminTransferredEvent {
            old_admin,
            new_admin,
        }
        .publish(&e);
    }

    pub fn cancel_admin_proposal(e: Env, admin: Address) {
        require_admin(&e, &admin);
        e.storage().instance().remove(&DataKey::PendingAdmin);
        e.storage()
            .instance()
            .remove(&DataKey::PendingAdminActiveAfter);
    }

    pub fn set_minter(e: Env, admin: Address, minter: Address) {
        require_admin(&e, &admin);
        e.storage().instance().set(&DataKey::Minter, &minter);
        extend_instance_ttl(&e);
    }

    pub fn minter(e: Env) -> Option<Address> {
        e.storage().instance().get(&DataKey::Minter)
    }

    pub fn set_retirement_registry(e: Env, admin: Address, registry: Address) {
        require_admin(&e, &admin);
        e.storage()
            .instance()
            .set(&DataKey::RetirementRegistry, &registry);
        extend_instance_ttl(&e);
    }

    pub fn set_require_registry(e: Env, admin: Address, require: bool) {
        require_admin(&e, &admin);
        e.storage()
            .instance()
            .set(&DataKey::RequireRegistry, &require);
    }

    pub fn set_max_supply(e: Env, admin: Address, max: i128) {
        require_admin(&e, &admin);
        if max < 0 {
            panic!("max supply must be non-negative");
        }
        e.storage().instance().set(&DataKey::MaxSupply, &max);
    }

    pub fn set_pause_guardian(e: Env, admin: Address, guardian: Address) {
        require_admin(&e, &admin);
        e.storage()
            .instance()
            .set(&DataKey::PauseGuardian, &guardian);
    }

    pub fn pause(e: Env, caller: Address) {
        caller.require_auth();
        let admin = read_admin(&e);
        let guardian: Option<Address> = e.storage().instance().get(&DataKey::PauseGuardian);
        if caller != admin && guardian.as_ref() != Some(&caller) {
            panic!("unauthorized");
        }
        e.storage().instance().set(&DataKey::Paused, &true);
        PausedEvent {
            caller,
            paused: true,
        }
        .publish(&e);
    }

    pub fn unpause(e: Env, caller: Address) {
        caller.require_auth();
        let admin = read_admin(&e);
        let guardian: Option<Address> = e.storage().instance().get(&DataKey::PauseGuardian);
        if caller != admin && guardian.as_ref() != Some(&caller) {
            panic!("unauthorized");
        }
        e.storage().instance().set(&DataKey::Paused, &false);
        PausedEvent {
            caller,
            paused: false,
        }
        .publish(&e);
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

    pub fn paused(e: Env) -> bool {
        is_paused(&e)
    }

    pub fn total_supply(e: Env) -> i128 {
        read_i128(&e, DataKey::TotalSupply)
    }

    pub fn total_retired(e: Env) -> i128 {
        read_i128(&e, DataKey::TotalRetired)
    }

    pub fn total_burned(e: Env) -> i128 {
        read_i128(&e, DataKey::TotalBurned)
    }

    pub fn ever_minted(e: Env) -> i128 {
        read_i128(&e, DataKey::EverMinted)
    }

    pub fn max_supply(e: Env) -> i128 {
        read_i128(&e, DataKey::MaxSupply)
    }

    pub fn metadata(e: Env) -> CreditMetadata {
        e.storage().instance().get(&DataKey::Metadata).unwrap()
    }

    pub fn certificate_count(e: Env) -> u64 {
        e.storage().instance().get(&DataKey::CertCount).unwrap_or(0)
    }

    pub fn get_certificate(e: Env, index: u64) -> Option<RetirementCertificate> {
        let key = DataKey::Cert(index);
        let cert: Option<RetirementCertificate> = e.storage().persistent().get(&key);
        if cert.is_some() {
            extend_persistent_ttl(&e, &key);
        }
        cert
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::ONE_CREDIT;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::token::TokenClient;

    fn setup() -> (Env, Address, Address, CreditTokenClient<'static>) {
        let e = Env::default();
        e.mock_all_auths();
        let contract_id = e.register(CreditToken, ());
        let client = CreditTokenClient::new(&e, &contract_id);
        let admin = Address::generate(&e);
        let minter = Address::generate(&e);
        client.initialize(
            &admin,
            &String::from_str(&e, "Tana Basin Wetland 2026"),
            &String::from_str(&e, "VWBC-TANA26"),
            &BytesN::from_array(&e, &[7u8; 32]),
            &String::from_str(&e, "HB06-1060000010"),
            &String::from_str(&e, "VWBA-2.0-WETLAND"),
            &2026u32,
            &(1_000 * ONE_CREDIT),
        );
        client.set_minter(&admin, &minter);
        (e, admin, minter, client)
    }

    #[test]
    fn test_sep41_token_client_interoperability() {
        let (e, _admin, minter, client) = setup();
        let alice = Address::generate(&e);
        let bob = Address::generate(&e);
        let spender = Address::generate(&e);

        client.mint_verified(
            &minter,
            &alice,
            &(100 * ONE_CREDIT),
            &1u64,
            &String::from_str(
                &e,
                "bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi",
            ),
        );

        // Interact through Soroban's standard SEP-41 TokenClient!
        let sep41 = TokenClient::new(&e, &client.address);
        assert_eq!(sep41.decimals(), 7);
        assert_eq!(sep41.balance(&alice), 100 * ONE_CREDIT);

        sep41.transfer(&alice, &bob, &(25 * ONE_CREDIT));
        assert_eq!(sep41.balance(&alice), 75 * ONE_CREDIT);
        assert_eq!(sep41.balance(&bob), 25 * ONE_CREDIT);

        sep41.approve(
            &alice,
            &spender,
            &(20 * ONE_CREDIT),
            &(e.ledger().sequence() + 100),
        );
        assert_eq!(sep41.allowance(&alice, &spender), 20 * ONE_CREDIT);
        sep41.transfer_from(&spender, &alice, &bob, &(15 * ONE_CREDIT));
        assert_eq!(sep41.balance(&bob), 40 * ONE_CREDIT);

        sep41.burn(&bob, &(10 * ONE_CREDIT));
        assert_eq!(sep41.balance(&bob), 30 * ONE_CREDIT);

        // Retire via RWA extension
        let cert = client.retire(
            &bob,
            &(20 * ONE_CREDIT),
            &String::from_str(&e, "Acme Cloud Data Centers"),
            &String::from_str(&e, "FY2026 Water Positive Pledge"),
            &String::from_str(&e, "ipfs://bafycert1"),
        );
        assert_eq!(cert.amount, 20 * ONE_CREDIT);
        assert_eq!(cert.hydrobasins_id, String::from_str(&e, "HB06-1060000010"));

        // Supply conservation invariant: supply + retired + burned == ever_minted
        assert_eq!(
            client.total_supply() + client.total_retired() + client.total_burned(),
            client.ever_minted()
        );
    }

    #[test]
    #[should_panic(expected = "max supply cap exceeded")]
    fn test_annual_cap_enforced_against_ever_minted() {
        let (e, _admin, minter, client) = setup();
        let alice = Address::generate(&e);
        client.mint_verified(
            &minter,
            &alice,
            &(800 * ONE_CREDIT),
            &1,
            &String::from_str(&e, "bafy1"),
        );
        // Even after retiring 500, minting another 300 exceeds the 1000 lifetime/vintage cap!
        client.retire(
            &alice,
            &(500 * ONE_CREDIT),
            &String::from_str(&e, "Buyer"),
            &String::from_str(&e, "Voluntary"),
            &String::from_str(&e, "ipfs://cert"),
        );
        client.mint_verified(
            &minter,
            &alice,
            &(300 * ONE_CREDIT),
            &2,
            &String::from_str(&e, "bafy2"),
        );
    }

    #[test]
    #[should_panic(expected = "unauthorized")]
    fn test_upgrade_rejects_non_admin() {
        let (e, _admin, _minter, client) = setup();
        let attacker = Address::generate(&e);
        client.upgrade(&attacker, &BytesN::from_array(&e, &[9u8; 32]));
    }
}
