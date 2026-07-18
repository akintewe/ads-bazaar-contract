use soroban_sdk::contracterror;

/// Errors returned by the campaign-escrow contract.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    CampaignNotFound = 4,
    ApplicationNotFound = 5,
    InvalidStatus = 6,
    InvalidAmount = 7,
    DeadlinePassed = 8,
    MaxCreatorsReached = 9,
    InsufficientEscrowBalance = 10,
    ApplicationAlreadyExists = 11,
    ProofAlreadySubmitted = 12,
    NotApprovedCreator = 13,
    DeadlineNotReached = 14,
    ProofNotSubmitted = 15,
    AlreadyPaid = 16,
}
