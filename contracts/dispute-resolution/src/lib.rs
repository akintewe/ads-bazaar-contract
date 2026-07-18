//! # ads-bazaar-dispute-resolution
//!
//! Arbitrates disputes over campaign payouts held by `campaign-escrow`. As
//! with that contract, this crate ships the data model, storage schema,
//! errors and public API surface; the arbitration workflow itself
//! (assigning arbiters, evidence windows, resolving outcomes and calling
//! back into escrow) is left as `todo!()` for contributors — the
//! arbitration *model* (single trusted arbiter vs. staked jurors vs. an
//! oracle) is the biggest open design question in this repo.
#![no_std]

mod error;
mod events;
mod storage;
mod types;

pub use error::Error;
pub use types::Dispute;

use ads_bazaar_campaign_escrow::CampaignEscrowContractClient;
use ads_bazaar_shared::{CampaignId, DisputeId, DisputeOutcome, DisputeStatus};
use soroban_sdk::{contract, contractimpl, Address, Env, String};

#[contract]
pub struct DisputeResolutionContract;

#[contractimpl]
impl DisputeResolutionContract {
    /// One-time setup. `escrow_contract` should be the deployed
    /// `campaign-escrow` contract's address — this contract will need to
    /// call back into it (`resolve_dispute_payout`) once resolution logic
    /// is implemented.
    pub fn initialize(env: Env, admin: Address, escrow_contract: Address) -> Result<(), Error> {
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInitialized);
        }
        admin.require_auth();

        storage::set_admin(&env, &admin);
        storage::set_escrow_contract(&env, &escrow_contract);
        Ok(())
    }

    /// Raise a dispute over a creator's payout on a given campaign. Either
    /// the campaign's business or the disputed creator may raise it — both
    /// are participants with something at stake in the outcome. Freezes the
    /// application in `campaign-escrow` via `freeze_for_dispute` so funds
    /// can't be released while the dispute is under review.
    pub fn raise_dispute(
        env: Env,
        raised_by: Address,
        campaign_id: CampaignId,
        creator: Address,
        reason_uri: String,
    ) -> Result<DisputeId, Error> {
        raised_by.require_auth();

        let escrow_contract = storage::get_escrow_contract(&env)?;
        let escrow = CampaignEscrowContractClient::new(&env, &escrow_contract);
        let campaign = escrow.get_campaign(&campaign_id);
        if raised_by != campaign.business && raised_by != creator {
            return Err(Error::Unauthorized);
        }

        escrow.freeze_for_dispute(&campaign_id, &creator);

        let id = storage::next_dispute_id(&env);
        let dispute = Dispute {
            campaign_id,
            creator,
            raised_by: raised_by.clone(),
            reason_uri,
            arbiter: None,
            status: DisputeStatus::Raised,
            outcome: DisputeOutcome::Pending,
            raised_at: env.ledger().timestamp(),
            resolved_at: None,
        };
        storage::set_dispute(&env, id, &dispute);

        events::DisputeRaised {
            dispute_id: id,
            raised_by,
        }
        .publish(&env);

        Ok(id)
    }

    /// Assign an arbiter to review a raised dispute. Only the contract
    /// admin may assign arbiters — this is the simplest starting point for
    /// the single-trusted-arbiter model described in `types::Dispute`.
    pub fn assign_arbiter(
        env: Env,
        admin: Address,
        dispute_id: DisputeId,
        arbiter: Address,
    ) -> Result<(), Error> {
        admin.require_auth();

        let stored_admin = storage::get_admin(&env)?;
        if admin != stored_admin {
            return Err(Error::Unauthorized);
        }

        let mut dispute = storage::get_dispute(&env, dispute_id)?;
        if dispute.status != DisputeStatus::Raised {
            return Err(Error::InvalidStatus);
        }

        dispute.arbiter = Some(arbiter);
        dispute.status = DisputeStatus::UnderReview;
        storage::set_dispute(&env, dispute_id, &dispute);

        Ok(())
    }

    /// Arbiter resolves a dispute with a final outcome, then calls back
    /// into `campaign-escrow::resolve_dispute_payout` to release the
    /// frozen funds accordingly.
    pub fn resolve_dispute(
        env: Env,
        arbiter: Address,
        dispute_id: DisputeId,
        outcome: DisputeOutcome,
    ) -> Result<(), Error> {
        arbiter.require_auth();

        let mut dispute = storage::get_dispute(&env, dispute_id)?;
        if dispute.status != DisputeStatus::UnderReview {
            return Err(Error::InvalidStatus);
        }
        if dispute.arbiter != Some(arbiter.clone()) {
            return Err(Error::Unauthorized);
        }

        let creator_bps = match outcome {
            DisputeOutcome::Pending => return Err(Error::InvalidStatus),
            DisputeOutcome::CreatorFavored => ads_bazaar_shared::BASIS_POINTS_DENOMINATOR,
            DisputeOutcome::BusinessFavored => 0,
            DisputeOutcome::Split(bps) => {
                if !(0..=ads_bazaar_shared::BASIS_POINTS_DENOMINATOR).contains(&bps) {
                    return Err(Error::InvalidStatus);
                }
                bps
            }
        };

        let escrow_contract = storage::get_escrow_contract(&env)?;
        let escrow = CampaignEscrowContractClient::new(&env, &escrow_contract);
        escrow.resolve_dispute_payout(&dispute.campaign_id, &dispute.creator, &creator_bps);

        dispute.outcome = outcome;
        dispute.status = DisputeStatus::Resolved;
        dispute.resolved_at = Some(env.ledger().timestamp());
        storage::set_dispute(&env, dispute_id, &dispute);

        events::DisputeResolved { dispute_id }.publish(&env);

        Ok(())
    }

    /// Read-only lookup of a dispute's current state.
    pub fn get_dispute(env: Env, dispute_id: DisputeId) -> Result<Dispute, Error> {
        storage::get_dispute(&env, dispute_id)
    }
}

#[cfg(test)]
mod test;
