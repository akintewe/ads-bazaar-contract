# Architecture

AdsBazaar's on-chain layer is a Cargo workspace of Soroban (Stellar smart
contracts) crates:

```
contracts/
├── shared/               ads-bazaar-shared     — common types/enums, no #[contract]
├── campaign-escrow/      ads-bazaar-campaign-escrow — holds & releases campaign funds
└── dispute-resolution/   ads-bazaar-dispute-resolution — arbitrates contested payouts
```

`shared` has no contract entry points of its own — it exists purely so the
two contracts (and any future ones) agree on the same `CampaignStatus`,
`ApplicationStatus`, `DisputeStatus`, `DisputeOutcome` and `PayoutAsset`
types instead of drifting apart.

## Why two contracts instead of one

- **Escrow correctness is the highest-stakes code in this repo** — it holds
  real business funds. Keeping it free of arbitration logic keeps its
  surface area (and audit surface) as small as possible.
- **Arbitration is the least-settled design space.** Whether disputes are
  resolved by a single trusted arbiter, a staked jury, or an oracle is an
  open question (see `dispute-resolution/src/lib.rs`). Isolating it in its
  own contract means that design can iterate — or even be redeployed —
  without touching escrow.
- Cross-contract calls between them go through an explicit, narrow
  interface: `campaign-escrow::freeze_for_dispute` /
  `resolve_dispute_payout`, callable only by the configured
  `dispute_contract` address (enforced via `require_auth` on that address),
  and `dispute-resolution` calling back into escrow once a dispute resolves.

## Multi-currency design

A campaign is funded in whatever Stellar asset the business already holds —
represented by `PayoutAsset { token: Address, symbol: String }`, where
`token` is any SEP-41-compatible token contract address (a classic Stellar
Asset Contract wrapping XLM/a Naira-pegged stablecoin/USDC, or a native
Soroban token). The escrow contract is asset-agnostic: it's expected to move
funds via the standard `soroban_sdk::token::Client` rather than special-
casing any one currency. This is what lets a Lagos business fund a campaign
in a Naira-denominated asset and a Nairobi creator withdraw through a
mobile-money-connected anchor without either side touching a different
contract.

## Current state of this scaffold

Every function in `campaign-escrow` and `dispute-resolution` is implemented,
including the full campaign lifecycle and a single-trusted-arbiter dispute
flow:

| Area | Status |
|---|---|
| Storage schema, error types, event types | Implemented |
| `initialize` (both contracts) | Implemented |
| Read-only getters (`get_campaign`, `get_application`, `get_dispute`) | Implemented |
| `create_campaign`, `fund_campaign` | Implemented |
| `apply_to_campaign`, `approve_creator`, `submit_proof` | Implemented |
| `release_payment`, `cancel_campaign` | Implemented |
| `freeze_for_dispute`, `resolve_dispute_payout` | Implemented |
| `raise_dispute`, `assign_arbiter`, `resolve_dispute` | Implemented |

## Design decisions

These are the choices made for each of the open questions the original
scaffold left for contributors — revisit any of them if the product
requirements change.

1. **Proof-of-work verification** (`submit_proof`): off-chain URI only, with
   no on-chain verification of contents. The contract only enforces *who*
   may submit (the approved creator) and *when* (before
   `completion_deadline`); the business reviews the proof off-chain before
   calling `release_payment`. An on-chain hash commitment or oracle
   attestation remains an open upgrade path if trustless verification is
   needed later.
2. **Payout sizing** (`approve_creator`): the business sets `payout_amount`
   per creator individually at approval time. `approve_creator` reserves
   that amount against `Campaign.escrow_balance` immediately (rather than
   only checking it at release time), so a campaign can never approve more
   total payout than it actually holds in escrow.
3. **Arbitration model** (`dispute-resolution`): single trusted arbiter,
   matching the `Dispute.arbiter: Option<Address>` field already in the
   scaffold. The contract `admin` assigns an arbiter per dispute via
   `assign_arbiter`; only that arbiter can resolve it. Staked juror voting
   or an oracle feed would replace `resolve_dispute`'s auth check and
   outcome derivation, but not the surrounding freeze/payout flow.
4. **Fee collection** (`release_payment`): the platform fee (in `fee_bps`,
   set at `initialize`) is transferred to `admin` in the same transaction as
   the creator's payout — no accrual/sweep step.
5. **Release trigger**: `release_payment` requires an explicit call from the
   campaign's `business`, authenticated via `require_auth`. There is no
   auto-release timeout yet; an unresponsive business after proof submission
   is a known gap (see below) rather than something creators can currently
   force on their own.
6. **Dispute outcome → payout split**: `resolve_dispute` maps
   `DisputeOutcome` to a `creator_bps` share of the disputed
   `Application.payout_amount` — `CreatorFavored` → 10000 bps (100%),
   `BusinessFavored` → 0 bps, `Split(bps)` → `bps` directly — and calls
   `campaign_escrow::resolve_dispute_payout`, which splits the payout
   between the creator and the business accordingly in one transaction.
7. **Cancellation with active creators** (`cancel_campaign`): allowed from
   `Draft`, `Funded`, or `Active`. Because `approve_creator` already reserves
   each approved creator's payout out of `Campaign.escrow_balance`,
   `escrow_balance` at any point in time represents only the *unreserved*
   remainder — that's what gets refunded to the business on cancellation.
   Funds already reserved for approved creators stay in the contract, so
   those creators can still submit proof and get paid via
   `submit_proof` + `release_payment` even after the campaign is cancelled.

## Open design questions for contributors

1. **Trustless proof verification**: replace the unverified off-chain URI in
   `submit_proof` with an on-chain hash commitment or oracle attestation.
2. **Beyond single-arbiter arbitration**: staked juror voting or an oracle
   feed for `dispute-resolution`, as an alternative to the current
   single-trusted-arbiter model.
3. **Auto-release timeout**: should `release_payment` be callable
   permissionlessly (e.g. by the creator) after some grace period past
   `completion_deadline` if the business hasn't acted, to protect creators
   from an unresponsive business?
4. **Milestone-based partial payouts**: the current model is all-or-nothing
   per creator (`payout_amount` released in a single `release_payment`
   call) — tiered/milestone payouts would need a new `Application` shape.
5. **Fee governance**: `fee_bps` is fixed at `initialize` with no update
   path — is a fee-change mechanism needed before mainnet, and if so, who
   can invoke it?

## Known scaffold quirks

- `stellar contract build` prints warnings like `type 'CampaignId' ... is not
  defined in the spec`. This is cosmetic — `CampaignId`/`DisputeId` are
  plain `u64` type aliases (see `contracts/shared/src/lib.rs`) and the
  spec-generation tooling doesn't register a name for bare aliases used
  across a crate boundary. The build still succeeds and the wasm is
  correct.
- `contracts/shared/Cargo.toml` pins `ed25519-dalek = "=2.2.0"` as a
  dev-dependency. This works around `soroban-env-host` declaring an
  unbounded `ed25519-dalek = ">=2.0.0"` dependency, which otherwise resolves
  to a newer semver-major release that breaks `cargo test`'s `testutils`
  build. It's dev-only so it never touches the release/wasm build graph.
  Safe to remove once upstream (`stellar/rs-soroban-env`) tightens that
  bound.
