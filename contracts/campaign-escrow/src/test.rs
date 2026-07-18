//! Baseline tests covering what's actually implemented so far
//! (`initialize` and the read-only getters). As contributors fill in the
//! `todo!()` bodies in `lib.rs`, add corresponding tests here — e.g.
//! `test_create_and_fund_campaign`, `test_release_payment_pays_creator_minus_fee`.
#![cfg(test)]

use super::*;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::Env;

fn setup(env: &Env) -> (CampaignEscrowContractClient<'_>, Address, Address) {
    let contract_id = env.register(CampaignEscrowContract, ());
    let client = CampaignEscrowContractClient::new(env, &contract_id);
    let admin = Address::generate(env);
    let dispute_contract = Address::generate(env);
    (client, admin, dispute_contract)
}

#[test]
fn initialize_sets_admin_and_fee() {
    let env = Env::default();
    env.mock_all_auths();
    let (client, admin, dispute_contract) = setup(&env);

    client.initialize(&admin, &dispute_contract, &250);
}

#[test]
fn initialize_twice_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let (client, admin, dispute_contract) = setup(&env);

    client.initialize(&admin, &dispute_contract, &250);
    let result = client.try_initialize(&admin, &dispute_contract, &250);
    assert_eq!(result, Err(Ok(Error::AlreadyInitialized)));
}

#[test]
fn initialize_rejects_out_of_range_fee() {
    let env = Env::default();
    env.mock_all_auths();
    let (client, admin, dispute_contract) = setup(&env);

    let result = client.try_initialize(
        &admin,
        &dispute_contract,
        &(ads_bazaar_shared::BASIS_POINTS_DENOMINATOR + 1),
    );
    assert_eq!(result, Err(Ok(Error::InvalidAmount)));
}

#[test]
fn get_campaign_not_found_before_creation() {
    let env = Env::default();
    env.mock_all_auths();
    let (client, admin, dispute_contract) = setup(&env);
    client.initialize(&admin, &dispute_contract, &250);

    let result = client.try_get_campaign(&0);
    assert_eq!(result, Err(Ok(Error::CampaignNotFound)));
}

#[test]
fn create_campaign_persists_draft_campaign() {
    let env = Env::default();
    env.mock_all_auths();
    let (client, admin, dispute_contract) = setup(&env);
    client.initialize(&admin, &dispute_contract, &250);

    let business = Address::generate(&env);
    let token = Address::generate(&env);
    let asset = ads_bazaar_shared::PayoutAsset {
        token,
        symbol: String::from_str(&env, "USDC"),
    };

    let campaign_id = client.create_campaign(
        &business,
        &asset,
        &1_000_000,
        &5,
        &(env.ledger().timestamp() + 86_400),
        &(env.ledger().timestamp() + 604_800),
        &String::from_str(&env, "ipfs://brief"),
    );

    let campaign = client.get_campaign(&campaign_id);
    assert_eq!(campaign.business, business);
    assert_eq!(campaign.total_budget, 1_000_000);
    assert_eq!(campaign.escrow_balance, 0);
    assert_eq!(campaign.status, ads_bazaar_shared::CampaignStatus::Draft);
}
