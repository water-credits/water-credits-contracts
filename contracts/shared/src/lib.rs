#![no_std]
use soroban_sdk::{contracttype, Address, Bytes, BytesN, Env, String};

/// One day in ledgers (~5s per ledger).
pub const DAY_IN_LEDGERS: u32 = 17_280;
/// ~30 days threshold before bumping TTL.
pub const DEFAULT_TTL_THRESHOLD: u32 = 30 * DAY_IN_LEDGERS;
/// ~180 days target TTL (clamped to the network's `max_ttl()`).
pub const DEFAULT_TTL_BUMP: u32 = 180 * DAY_IN_LEDGERS;

/// Token decimals for SEP-41 Water Benefit Credits (7 decimals = Stellar standard).
/// `10_000_000` stroops (1.0000000 VWBC) = 1 cubic meter (1,000 L) of verified
/// additional volumetric water benefit.
pub const CREDIT_DECIMALS: u32 = 7;
pub const ONE_CREDIT: i128 = 10_000_000;

/// Compute safe `(threshold, extend_to)` TTL bounds clamped to the active
/// network's `max_ttl()` so calls never trap on local, testnet, or mainnet.
pub fn safe_ttl_bounds(e: &Env, desired_threshold: u32, desired_bump: u32) -> (u32, u32) {
    let max_ttl = e.storage().max_ttl();
    let max_safe = max_ttl.saturating_sub(1);
    if max_safe == 0 {
        return (0, 0);
    }
    let extend_to = desired_bump.min(max_safe);
    let threshold = desired_threshold.min(extend_to);
    (threshold, extend_to)
}

/// Extend the current contract's instance storage TTL safely.
pub fn extend_instance_ttl(e: &Env) {
    let (threshold, extend_to) = safe_ttl_bounds(e, DEFAULT_TTL_THRESHOLD, DEFAULT_TTL_BUMP);
    if extend_to > 0 {
        e.storage().instance().extend_ttl(threshold, extend_to);
    }
}

/// Extend a persistent storage entry's TTL safely.
pub fn extend_persistent_ttl<K>(e: &Env, key: &K)
where
    K: soroban_sdk::IntoVal<Env, soroban_sdk::Val>,
{
    let (threshold, extend_to) = safe_ttl_bounds(e, DEFAULT_TTL_THRESHOLD, DEFAULT_TTL_BUMP);
    if extend_to > 0 {
        e.storage()
            .persistent()
            .extend_ttl(key, threshold, extend_to);
    }
}

/// Shared on-chain project metadata returned by `project_registry` and consumed
/// directly by `mrv_oracle` so project state never drifts between contracts.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectInfo {
    pub id: BytesN<32>,
    pub name: String,
    /// HydroBASINS watershed basin identifier (e.g., "HB06-1060000010").
    pub hydrobasins_id: String,
    /// Latitude in microdegrees (WGS84 × 10^6).
    pub latitude: i64,
    /// Longitude in microdegrees (WGS84 × 10^6).
    pub longitude: i64,
    /// Approved VWBA v2.0 methodology identifier (e.g., "VWBA-2.0-WETLAND").
    pub methodology_id: String,
    /// IPFS CID of the verified pre-project baseline & counterfactual specification.
    pub baseline_spec_cid: String,
    pub owner: Address,
    pub credit_token: Address,
    pub status: String,
    pub area_hectares: u64,
    pub vintage_year: u32,
    /// Maximum mintable credits (in 7-decimal stroops, 10^7 = 1 m³) per vintage/cap.
    pub annual_cap_m3: i128,
    pub registered_at: u64,
}

/// Returns `true` when `methodology_id` is a recognized WRI VWBA v2.0 methodology.
pub fn is_valid_methodology(e: &Env, methodology_id: &String) -> bool {
    *methodology_id == String::from_str(e, "VWBA-2.0-WETLAND")
        || *methodology_id == String::from_str(e, "VWBA-2.0-AGRI-DRIP")
        || *methodology_id == String::from_str(e, "VWBA-2.0-TREATMENT")
        || *methodology_id == String::from_str(e, "VWBA-2.0-RECHARGE")
}

/// Returns `true` when `status` is one of the four recognised lifecycle values.
pub fn is_valid_status(e: &Env, status: &String) -> bool {
    *status == String::from_str(e, "registered")
        || *status == String::from_str(e, "active")
        || *status == String::from_str(e, "completed")
        || *status == String::from_str(e, "suspended")
}

/// Strict project status transition state machine:
///   registered → active
///   active     → completed | suspended
///   completed  → active
///   suspended  → registered
/// Same-status transitions are allowed as no-ops.
pub fn is_valid_status_transition(e: &Env, current_status: &String, new_status: &String) -> bool {
    if current_status == new_status {
        return true;
    }

    let registered = String::from_str(e, "registered");
    let active = String::from_str(e, "active");
    let completed = String::from_str(e, "completed");
    let suspended = String::from_str(e, "suspended");

    (*current_status == registered && *new_status == active)
        || (*current_status == active && (*new_status == completed || *new_status == suspended))
        || (*current_status == completed && *new_status == active)
        || (*current_status == suspended && *new_status == registered)
}

/// Deterministic 32-byte project ID computed solely from registration inputs
/// (independent of ledger timestamp so off-chain tooling can pre-compute it).
#[allow(clippy::too_many_arguments)]
pub fn generate_project_id(
    e: &Env,
    count: u64,
    name: &String,
    hydrobasins_id: &String,
    methodology_id: &String,
    latitude: i64,
    longitude: i64,
    area_hectares: u64,
) -> BytesN<32> {
    if name.len() > 128 {
        panic!("name too long");
    }
    if hydrobasins_id.len() > 64 {
        panic!("hydrobasins_id too long");
    }
    if methodology_id.len() > 64 {
        panic!("methodology too long");
    }

    let mut preimage = Bytes::new(e);
    preimage.append(&Bytes::from_array(e, &count.to_be_bytes()));

    append_len_prefixed_str(e, &mut preimage, name);
    append_len_prefixed_str(e, &mut preimage, hydrobasins_id);
    append_len_prefixed_str(e, &mut preimage, methodology_id);

    preimage.append(&Bytes::from_array(e, &latitude.to_be_bytes()));
    preimage.append(&Bytes::from_array(e, &longitude.to_be_bytes()));
    preimage.append(&Bytes::from_array(e, &area_hectares.to_be_bytes()));

    e.crypto().sha256(&preimage).into()
}

fn append_len_prefixed_str(e: &Env, out: &mut Bytes, s: &String) {
    let len = s.len();
    out.append(&Bytes::from_array(e, &len.to_be_bytes()));
    let len_usize = len as usize;
    if len_usize > 0 {
        let mut buf = [0u8; 128];
        s.copy_into_slice(&mut buf[..len_usize]);
        out.append(&Bytes::from_slice(e, &buf[..len_usize]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_methodologies() {
        let e = Env::default();
        assert!(is_valid_methodology(
            &e,
            &String::from_str(&e, "VWBA-2.0-WETLAND")
        ));
        assert!(is_valid_methodology(
            &e,
            &String::from_str(&e, "VWBA-2.0-AGRI-DRIP")
        ));
        assert!(is_valid_methodology(
            &e,
            &String::from_str(&e, "VWBA-2.0-TREATMENT")
        ));
        assert!(is_valid_methodology(
            &e,
            &String::from_str(&e, "VWBA-2.0-RECHARGE")
        ));
        assert!(!is_valid_methodology(
            &e,
            &String::from_str(&e, "CUSTOM-UNVERIFIED")
        ));
    }

    #[test]
    fn test_status_transitions() {
        let e = Env::default();
        let reg = String::from_str(&e, "registered");
        let act = String::from_str(&e, "active");
        let cmp = String::from_str(&e, "completed");
        let sus = String::from_str(&e, "suspended");

        assert!(is_valid_status_transition(&e, &reg, &act));
        assert!(is_valid_status_transition(&e, &act, &cmp));
        assert!(is_valid_status_transition(&e, &act, &sus));
        assert!(is_valid_status_transition(&e, &cmp, &act));
        assert!(is_valid_status_transition(&e, &sus, &reg));
        assert!(!is_valid_status_transition(&e, &reg, &cmp));
        assert!(!is_valid_status_transition(&e, &sus, &act));
    }

    #[test]
    fn test_project_id_deterministic_and_collision_resistant() {
        let e = Env::default();
        let hb = String::from_str(&e, "HB06-1060000010");
        let meth = String::from_str(&e, "VWBA-2.0-WETLAND");
        let id1 = generate_project_id(&e, 0, &String::from_str(&e, "AB"), &hb, &meth, 10, 20, 100);
        let id2 = generate_project_id(&e, 0, &String::from_str(&e, "AB"), &hb, &meth, 10, 20, 100);
        let id3 = generate_project_id(&e, 1, &String::from_str(&e, "AB"), &hb, &meth, 10, 20, 100);
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
    }

    #[test]
    fn test_safe_ttl_bounds_clamped() {
        let e = Env::default();
        let (threshold, extend_to) = safe_ttl_bounds(&e, 999_999_999, 999_999_999);
        assert!(extend_to <= e.storage().max_ttl());
        assert!(threshold <= extend_to);
    }
}
