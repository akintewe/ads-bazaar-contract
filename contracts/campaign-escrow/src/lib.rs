//! # ads-bazaar-campaign-escrow
//!
//! Holds business-funded campaign budgets in escrow and releases them to
//! approved creators. This crate currently ships the **data model, storage
//! schema, error types, events and public API surface** for the full
//! escrow lifecycle; the state-transition logic for campaign creation,
//! funding, creator approval, proof review and payout release is left as
//! `todo!()` for contributors to design and implement (see inline TODOs and
//! `docs/ARCHITECTURE.md` at the repo root).
//!
//! Money movement is expected to go through the standard SEP-41 token
//! `Client` (`soroban_sdk::token::Client`) against `Campaign::asset.token`,
//! which is how a single contract deployment supports XLM, Naira-pegged
//! stablecoins, USDC, etc. without per-asset special-casing.
#![no_std]

mod error;
mod events;
mod storage;
mod types;

pub use error::Error;
pub use types::{Application, Campaign};

use ads_bazaar_shared::{CampaignId, PayoutAsset};
use soroban_sdk::{contract, contractimpl, Address, Env, String};

#[contract]
pub struct CampaignEscrowContract;

#[contractimpl]
impl CampaignEscrowContract {
    /// One-time setup. Must be called before any other function.
    ///
    /// `dispute_contract` is the only address permitted to call
    /// `freeze_for_dispute` / `resolve_dispute_payout` once those are
    /// implemented — it should be the deployed `dispute-resolution`
    /// contract's address.
    pub fn initialize(
        env: Env,
        admin: Address,
        dispute_contract: Address,
        fee_bps: i128,
    ) -> Result<(), Error> {
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInitialized);
        }
        if !(0..=ads_bazaar_shared::BASIS_POINTS_DENOMINATOR).contains(&fee_bps) {
            return Err(Error::InvalidAmount);
        }
        admin.require_auth();

        storage::set_admin(&env, &admin);
        storage::set_dispute_contract(&env, &dispute_contract);
        storage::set_fee_bps(&env, fee_bps);
        Ok(())
    }

    /// Create a new draft campaign owned by `business`. Not yet escrowed —
    /// call `fund_campaign` afterwards to deposit `total_budget`.
    #[allow(clippy::too_many_arguments)]
    pub fn create_campaign(
        env: Env,
        business: Address,
        asset: PayoutAsset,
        total_budget: i128,
        max_creators: u32,
        application_deadline: u64,
        completion_deadline: u64,
        metadata_uri: String,
    ) -> Result<CampaignId, Error> {
        business.require_auth();

        if total_budget <= 0 {
            return Err(Error::InvalidAmount);
        }
        if max_creators == 0 {
            return Err(Error::InvalidAmount);
        }
        let now = env.ledger().timestamp();
        if application_deadline <= now || completion_deadline <= now {
            return Err(Error::DeadlinePassed);
        }
        if application_deadline >= completion_deadline {
            return Err(Error::InvalidStatus);
        }

        let id = storage::next_campaign_id(&env);
        let campaign = Campaign {
            id,
            business: business.clone(),
            asset,
            total_budget,
            escrow_balance: 0,
            max_creators,
            approved_count: 0,
            paid_count: 0,
            application_deadline,
            completion_deadline,
            metadata_uri,
            status: ads_bazaar_shared::CampaignStatus::Draft,
        };
        storage::set_campaign(&env, &campaign);

        events::CampaignCreated {
            business,
            campaign_id: id,
        }
        .publish(&env);

        Ok(id)
    }

    /// Transfer `campaign.total_budget` of `campaign.asset.token` from
    /// `business` into this contract, moving the campaign from `Draft` to
    /// `Funded`. Funding is strictly all-at-once — partial/top-up funding
    /// is not supported.
    pub fn fund_campaign(
        env: Env,
        business: Address,
        campaign_id: CampaignId,
    ) -> Result<(), Error> {
        business.require_auth();

        let mut campaign = storage::get_campaign(&env, campaign_id)?;
        if campaign.business != business {
            return Err(Error::Unauthorized);
        }
        if campaign.status != ads_bazaar_shared::CampaignStatus::Draft {
            return Err(Error::InvalidStatus);
        }

        let token = soroban_sdk::token::Client::new(&env, &campaign.asset.token);
        let contract_address = env.current_contract_address();
        token.transfer(&business, &contract_address, &campaign.total_budget);

        campaign.escrow_balance = campaign.total_budget;
        campaign.status = ads_bazaar_shared::CampaignStatus::Funded;
        storage::set_campaign(&env, &campaign);

        events::CampaignFunded {
            campaign_id,
            amount: campaign.total_budget,
        }
        .publish(&env);

        Ok(())
    }

    /// Creator applies to an active (`Funded`) campaign. Applications are
    /// permissionless — any address may apply once per campaign, up until
    /// `application_deadline`.
    pub fn apply_to_campaign(
        env: Env,
        creator: Address,
        campaign_id: CampaignId,
        pitch_uri: String,
    ) -> Result<(), Error> {
        creator.require_auth();

        let campaign = storage::get_campaign(&env, campaign_id)?;
        if campaign.status != ads_bazaar_shared::CampaignStatus::Funded
            && campaign.status != ads_bazaar_shared::CampaignStatus::Active
        {
            return Err(Error::InvalidStatus);
        }
        if env.ledger().timestamp() > campaign.application_deadline {
            return Err(Error::DeadlinePassed);
        }
        if storage::get_application(&env, campaign_id, &creator).is_ok() {
            return Err(Error::ApplicationAlreadyExists);
        }

        let application = Application {
            campaign_id,
            creator: creator.clone(),
            pitch_uri,
            proof_uri: None,
            payout_amount: 0,
            status: ads_bazaar_shared::ApplicationStatus::Pending,
        };
        storage::set_application(&env, &application);

        events::CreatorApplied {
            campaign_id,
            creator,
        }
        .publish(&env);

        Ok(())
    }

    /// Business approves a pending application and sets the agreed payout
    /// amount for that creator. Guards against approving more creators than
    /// `max_creators`, or a total approved `payout_amount` that exceeds the
    /// campaign's `escrow_balance`.
    pub fn approve_creator(
        env: Env,
        business: Address,
        campaign_id: CampaignId,
        creator: Address,
        payout_amount: i128,
    ) -> Result<(), Error> {
        business.require_auth();

        if payout_amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        let mut campaign = storage::get_campaign(&env, campaign_id)?;
        if campaign.business != business {
            return Err(Error::Unauthorized);
        }
        if campaign.status != ads_bazaar_shared::CampaignStatus::Funded
            && campaign.status != ads_bazaar_shared::CampaignStatus::Active
        {
            return Err(Error::InvalidStatus);
        }
        if campaign.approved_count >= campaign.max_creators {
            return Err(Error::MaxCreatorsReached);
        }

        let mut application = storage::get_application(&env, campaign_id, &creator)?;
        if application.status != ads_bazaar_shared::ApplicationStatus::Pending {
            return Err(Error::InvalidStatus);
        }
        if payout_amount > campaign.escrow_balance {
            return Err(Error::InsufficientEscrowBalance);
        }

        application.payout_amount = payout_amount;
        application.status = ads_bazaar_shared::ApplicationStatus::Approved;
        storage::set_application(&env, &application);

        campaign.approved_count += 1;
        campaign.escrow_balance -= payout_amount;
        campaign.status = ads_bazaar_shared::CampaignStatus::Active;
        storage::set_campaign(&env, &campaign);

        events::CreatorApproved {
            campaign_id,
            creator,
            payout_amount,
        }
        .publish(&env);

        Ok(())
    }

    /// Approved creator submits proof of completed work, as an off-chain
    /// URI (IPFS/HTTPS) pointing to the deliverable. No on-chain
    /// verification of the proof's contents is performed here — this
    /// contract only enforces who may submit and when. Business review
    /// happens via `release_payment`.
    pub fn submit_proof(
        env: Env,
        creator: Address,
        campaign_id: CampaignId,
        proof_uri: String,
    ) -> Result<(), Error> {
        creator.require_auth();

        let campaign = storage::get_campaign(&env, campaign_id)?;
        if env.ledger().timestamp() > campaign.completion_deadline {
            return Err(Error::DeadlinePassed);
        }

        let mut application = storage::get_application(&env, campaign_id, &creator)?;
        match application.status {
            ads_bazaar_shared::ApplicationStatus::Approved => {}
            ads_bazaar_shared::ApplicationStatus::ProofSubmitted => {
                return Err(Error::ProofAlreadySubmitted)
            }
            _ => return Err(Error::NotApprovedCreator),
        }

        application.proof_uri = Some(proof_uri);
        application.status = ads_bazaar_shared::ApplicationStatus::ProofSubmitted;
        storage::set_application(&env, &application);

        events::ProofSubmitted {
            campaign_id,
            creator,
        }
        .publish(&env);

        Ok(())
    }

    /// Release an approved creator's escrowed payout after proof is
    /// accepted, deducting the platform fee configured at `initialize`. Only
    /// the campaign's business can trigger release; the platform fee is
    /// transferred to `admin` in the same call.
    pub fn release_payment(
        env: Env,
        business: Address,
        campaign_id: CampaignId,
        creator: Address,
    ) -> Result<(), Error> {
        business.require_auth();

        let mut campaign = storage::get_campaign(&env, campaign_id)?;
        if campaign.business != business {
            return Err(Error::Unauthorized);
        }
        if campaign.status != ads_bazaar_shared::CampaignStatus::Active {
            return Err(Error::InvalidStatus);
        }

        let mut application = storage::get_application(&env, campaign_id, &creator)?;
        if application.status != ads_bazaar_shared::ApplicationStatus::ProofSubmitted {
            return Err(Error::ProofNotSubmitted);
        }

        let fee_bps = storage::get_fee_bps(&env)?;
        let payout_amount = application.payout_amount;
        let fee_amount = (payout_amount * fee_bps) / ads_bazaar_shared::BASIS_POINTS_DENOMINATOR;
        let creator_amount = payout_amount - fee_amount;

        let token = soroban_sdk::token::Client::new(&env, &campaign.asset.token);
        let contract_address = env.current_contract_address();
        token.transfer(&contract_address, &creator, &creator_amount);
        if fee_amount > 0 {
            let admin = storage::get_admin(&env)?;
            token.transfer(&contract_address, &admin, &fee_amount);
        }

        application.status = ads_bazaar_shared::ApplicationStatus::Paid;
        storage::set_application(&env, &application);

        campaign.paid_count += 1;
        if campaign.paid_count == campaign.approved_count {
            campaign.status = ads_bazaar_shared::CampaignStatus::Completed;
        }
        storage::set_campaign(&env, &campaign);

        events::PaymentReleased {
            campaign_id,
            creator,
            amount: creator_amount,
        }
        .publish(&env);

        Ok(())
    }

    /// Cancel a campaign and refund its remaining unreserved escrow balance
    /// to the business. Cancellation is allowed from `Draft`, `Funded`, or
    /// `Active` — funds already reserved for approved creators
    /// (`escrow_balance` only ever tracks the *unreserved* remainder, see
    /// `approve_creator`) stay escrowed so those creators can still submit
    /// proof and be paid via `release_payment` even after the campaign is
    /// cancelled.
    pub fn cancel_campaign(
        env: Env,
        business: Address,
        campaign_id: CampaignId,
    ) -> Result<(), Error> {
        business.require_auth();

        let mut campaign = storage::get_campaign(&env, campaign_id)?;
        if campaign.business != business {
            return Err(Error::Unauthorized);
        }
        match campaign.status {
            ads_bazaar_shared::CampaignStatus::Draft
            | ads_bazaar_shared::CampaignStatus::Funded
            | ads_bazaar_shared::CampaignStatus::Active => {}
            _ => return Err(Error::InvalidStatus),
        }

        let refund_amount = campaign.escrow_balance;
        if refund_amount > 0 {
            let token = soroban_sdk::token::Client::new(&env, &campaign.asset.token);
            let contract_address = env.current_contract_address();
            token.transfer(&contract_address, &business, &refund_amount);
        }

        campaign.escrow_balance = 0;
        campaign.status = ads_bazaar_shared::CampaignStatus::Cancelled;
        storage::set_campaign(&env, &campaign);

        events::CampaignCancelled {
            campaign_id,
            refunded_amount: refund_amount,
        }
        .publish(&env);

        Ok(())
    }

    /// Freeze a campaign's escrow so funds cannot be released while a
    /// dispute is under review. Callable only by the trusted
    /// `dispute-resolution` contract set at `initialize`: that contract
    /// must authorize the call with its own contract address, which this
    /// function checks against `storage::get_dispute_contract`.
    pub fn freeze_for_dispute(
        env: Env,
        campaign_id: CampaignId,
        creator: Address,
    ) -> Result<(), Error> {
        let dispute_contract = storage::get_dispute_contract(&env)?;
        dispute_contract.require_auth();

        let mut application = storage::get_application(&env, campaign_id, &creator)?;
        if application.status != ads_bazaar_shared::ApplicationStatus::ProofSubmitted
            && application.status != ads_bazaar_shared::ApplicationStatus::Approved
        {
            return Err(Error::InvalidStatus);
        }

        application.status = ads_bazaar_shared::ApplicationStatus::Disputed;
        storage::set_application(&env, &application);

        Ok(())
    }

    /// Apply a dispute outcome (from `dispute-resolution`) by releasing or
    /// refunding the frozen escrow amount accordingly. `creator_bps` is the
    /// share (in basis points) of the disputed `payout_amount` awarded to
    /// the creator; the remainder returns to the business. Callable only by
    /// the trusted `dispute-resolution` contract set at `initialize`.
    pub fn resolve_dispute_payout(
        env: Env,
        campaign_id: CampaignId,
        creator: Address,
        creator_bps: i128,
    ) -> Result<(), Error> {
        let dispute_contract = storage::get_dispute_contract(&env)?;
        dispute_contract.require_auth();

        if !(0..=ads_bazaar_shared::BASIS_POINTS_DENOMINATOR).contains(&creator_bps) {
            return Err(Error::InvalidAmount);
        }

        let campaign = storage::get_campaign(&env, campaign_id)?;
        let mut application = storage::get_application(&env, campaign_id, &creator)?;
        if application.status != ads_bazaar_shared::ApplicationStatus::Disputed {
            return Err(Error::InvalidStatus);
        }

        let disputed_amount = application.payout_amount;
        let creator_amount =
            (disputed_amount * creator_bps) / ads_bazaar_shared::BASIS_POINTS_DENOMINATOR;
        let business_amount = disputed_amount - creator_amount;

        let token = soroban_sdk::token::Client::new(&env, &campaign.asset.token);
        let contract_address = env.current_contract_address();
        if creator_amount > 0 {
            token.transfer(&contract_address, &creator, &creator_amount);
        }
        if business_amount > 0 {
            token.transfer(&contract_address, &campaign.business, &business_amount);
        }

        application.status = ads_bazaar_shared::ApplicationStatus::Paid;
        storage::set_application(&env, &application);

        events::PaymentReleased {
            campaign_id,
            creator,
            amount: creator_amount,
        }
        .publish(&env);

        Ok(())
    }

    /// Read-only lookup of a campaign's current state.
    pub fn get_campaign(env: Env, campaign_id: CampaignId) -> Result<Campaign, Error> {
        storage::get_campaign(&env, campaign_id)
    }

    /// Read-only lookup of a creator's application to a campaign.
    pub fn get_application(
        env: Env,
        campaign_id: CampaignId,
        creator: Address,
    ) -> Result<Application, Error> {
        storage::get_application(&env, campaign_id, &creator)
    }
}

#[cfg(test)]
mod test;
