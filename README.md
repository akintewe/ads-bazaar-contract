# AdsBazaar Contracts

**Soroban smart contracts for AdsBazaar — a decentralized marketplace for multi-currency creator campaigns on Stellar.**

AdsBazaar helps businesses fund influencer marketing campaigns in the currency they already use, while creators receive escrow-protected payouts through Stellar assets and local payment rails.

The initial focus is emerging-market creator commerce: Nigerian businesses paying in Naira-denominated assets, Kenyan creators withdrawing through mobile-money-connected anchors, and global teams settling campaigns in stablecoins without rebuilding the same trust and FX workflow for every country.

This repository is the on-chain layer of the [AdsBazaar](https://twitter.com/AdsBazaar5) product: the Soroban contracts that hold campaign budgets in escrow and arbitrate contested payouts. The frontend and backend live in a separate repository.

> [!NOTE]
> The full campaign lifecycle (creation, funding, creator applications, approval, proof submission, payout release, cancellation) and a single-trusted-arbiter dispute flow are now implemented end-to-end across both contracts. See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the current design decisions and what's still open before mainnet (formal arbitration model beyond a single arbiter, on-chain proof verification, fee governance, external audit).

---

## Why AdsBazaar

Influencer marketing works poorly outside USD-first markets.

Businesses in Africa, Latin America, and other high-growth regions often pay creators through manual transfers, informal agreements, or centralized platforms that require USD conversion. The result is predictable: high fees, delayed payouts, limited recourse for creators, and operational overhead for brands trying to run cross-border campaigns.

AdsBazaar is designed around a simpler primitive:

1. A business funds a campaign in a Stellar-supported asset.
2. Funds move into a Soroban escrow contract.
3. Creators apply, are selected, submit proof of work, and claim payment when approved.
4. Local deposit and withdrawal providers handle fiat entry and exit through standardized Stellar anchor flows.

The goal is not to add crypto complexity to marketing. The goal is to remove the payment and trust overhead that prevents small businesses and independent creators from working across borders.

---

## Why Stellar

AdsBazaar is built for multi-currency payments first. Stellar is a strong fit because its core network, ecosystem standards, and Soroban contracts are designed around asset movement rather than speculative execution.

- **Native multi-asset infrastructure** — Stellar accounts can hold XLM, USDC, EURC, and anchored local-currency assets as first-class network assets. A campaign can be denominated in whatever asset makes sense for the business, without wrapping every payment path in a new token contract.
- **Low-fee settlement** — creator campaigns often involve many small payouts; Stellar's low transaction costs make paying ten or a hundred creators practical.
- **Soroban smart contracts** — deterministic, Rust-based escrow logic for campaign funding, creator selection, proof submission, approval, and payout claiming. This repo's contract layer is intentionally small: custody and state transitions are enforced on-chain, while discovery, notifications, identity, and anchor sessions live off-chain (see `apps/backend` in the frontend repo).
- **SEP-24 anchors** — a standardized interactive deposit/withdrawal flow. This is what lets a business or creator enter and exit through familiar local rails (bank transfer, mobile money) instead of a crypto-native onramp. Anchor orchestration lives in the backend service, not in these contracts — the contracts only ever see a Stellar asset that's already been deposited.

---

## Contract Architecture

```
contracts/
├── shared/               ads-bazaar-shared          — common types, no #[contract] of its own
├── campaign-escrow/      ads-bazaar-campaign-escrow  — holds & releases campaign funds
└── dispute-resolution/   ads-bazaar-dispute-resolution — arbitrates contested payouts
docs/
└── ARCHITECTURE.md       design overview + open questions for contributors
```

Two contracts instead of one, on purpose:

- **Escrow correctness is the highest-stakes code in this repo** — it holds real business funds, so its surface area (and audit surface) is kept as small as possible.
- **Arbitration is the least-settled design space.** Whether disputes are resolved by a single trusted arbiter, a staked jury, or an oracle is an open question. Isolating it in its own contract means that design can iterate — or even be redeployed — without touching escrow.

The two contracts talk to each other through a narrow, explicit interface (`freeze_for_dispute` / `resolve_dispute_payout`, callable only by the configured dispute contract address), not a shared database.

### Campaign lifecycle

```rust
pub enum CampaignStatus {
    Draft,      // created but not yet funded
    Funded,     // escrow balance deposited, open for applications
    Active,     // at least one creator approved and producing content
    Completed,  // all approved creators paid out
    Cancelled,  // refunded to the business before completion
}
```

### Contract capabilities

`campaign-escrow`:

| Function | Purpose | Status |
| --- | --- | --- |
| `initialize` | Sets admin, trusted dispute contract, platform fee bps | Implemented |
| `create_campaign` | Business creates a draft campaign for a given `PayoutAsset` | Implemented |
| `fund_campaign` | Transfers the campaign budget from the business into escrow | Implemented |
| `apply_to_campaign` | Creator applies to a funded/active campaign | Implemented |
| `approve_creator` | Business approves an applicant and sets their payout amount | Implemented |
| `submit_proof` | Approved creator submits proof of completed work | Implemented |
| `release_payment` | Releases an approved creator's escrowed payout, minus platform fee | Implemented |
| `cancel_campaign` | Cancels a campaign and refunds the remaining unreserved escrow balance | Implemented |
| `freeze_for_dispute` / `resolve_dispute_payout` | Cross-contract hooks called only by `dispute-resolution` | Implemented |
| `get_campaign` / `get_application` | Read-only lookups | Implemented |

`dispute-resolution`:

| Function | Purpose | Status |
| --- | --- | --- |
| `initialize` | Sets admin and the trusted escrow contract address | Implemented |
| `raise_dispute` | Raise a dispute over a creator's payout on a campaign | Implemented |
| `assign_arbiter` | Assign an arbiter to review a raised dispute | Implemented |
| `resolve_dispute` | Arbiter resolves a dispute and triggers payout via escrow | Implemented |
| `get_dispute` | Read-only lookup | Implemented |

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md#design-decisions) for the design decisions each implementation made and what's still open before mainnet.

### Escrow design principles

- No embedded exchange routing — the contract escrows and releases exactly the asset the business funded it with, via the standard `soroban_sdk::token::Client` (SEP-41). Currency conversion, if any, happens off-chain before funding.
- No oracle dependency for payout execution.
- No custody by the application backend — only the contract holds funds.
- No hidden admin release path — release/refund/dispute-resolution hooks are the only ways funds move.
- Structured `#[contractevent]` events for every state transition, for indexers and campaign activity feeds.

---

## Multi-currency asset model

A campaign is funded in whatever Stellar asset the business already holds, represented by:

```rust
pub struct PayoutAsset {
    pub token: Address,   // any SEP-41-compatible token contract
    pub symbol: String,   // display-only, e.g. "USDC", "NGNC" — not trusted on-chain
}
```

`token` can be a classic Stellar Asset Contract (XLM, a Naira-pegged stablecoin, USDC, EURC) or a native Soroban token. The escrow contract is asset-agnostic by design — this is what lets a Lagos business fund a campaign in a Naira-denominated asset and a Nairobi creator withdraw through a mobile-money-connected anchor without either side touching a different contract.

| Asset | Region | Expected rail |
| --- | --- | --- |
| XLM | Global | Native Stellar account funding and fees |
| USDC | Global | Circle-issued Stellar USDC |
| EURC | Europe | Euro stablecoin |
| NGN-denominated asset | Nigeria | Bank-transfer-connected Stellar anchor |
| KES-denominated asset | Kenya | Mobile-money-connected anchor |

> [!IMPORTANT]
> Asset symbols, issuers, and trustline requirements should be configured from verified network metadata before production deployment. `PayoutAsset.symbol` is display-only and must never be trusted for on-chain logic.

---

## Repository structure

```
.
├── contracts
│   ├── shared/               common types (CampaignStatus, PayoutAsset, ...)
│   ├── campaign-escrow/      escrow contract
│   └── dispute-resolution/   arbitration contract
├── docs
│   └── ARCHITECTURE.md
├── .github/workflows/ci.yml
├── Cargo.toml                 workspace manifest
└── rust-toolchain.toml
```

---

## Local development

### Prerequisites

- [Rust](https://rustup.rs/) — toolchain and wasm targets (`wasm32-unknown-unknown`, `wasm32v1-none`) are pinned in `rust-toolchain.toml` and installed automatically by `rustup`
- [Stellar CLI](https://developers.stellar.org/docs/tools/cli/install-cli) (`stellar`) for building and deploying contracts

### Commands

```bash
# run all unit tests
cargo test --workspace

# lint + format
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all

# build deployable .wasm for every contract
stellar contract build
```

Deploy with the Stellar CLI once your network profile and account are configured:

```bash
stellar contract deploy \
  --wasm target/wasm32v1-none/release/ads_bazaar_campaign_escrow.wasm \
  --source <account> --network testnet
```

---

## Testing

Current coverage exercises `initialize`, read-only getters, and basic happy-path/guard checks for `create_campaign` and `raise_dispute`. The full lifecycle is implemented but not yet exhaustively tested — see `CONTRIBUTING.md` for the pattern to follow.

| Area | Tests to add |
| --- | --- |
| Escrow funding/release | Funding, payout, fee accounting, duplicate claims, deadline behavior |
| Campaign workflow | Application limits, selection permissions, proof submission rules |
| Disputes | Participant authorization, status transitions, arbitration outcome application |
| Cross-contract | Only `dispute-resolution` can call `freeze_for_dispute` / `resolve_dispute_payout` |

---

## Security considerations

These contracts handle payment workflows and should be treated as financial infrastructure.

- Minimize contract surface area and keep escrow logic auditable.
- Require wallet authorization (`require_auth`) for every business/creator action.
- No backend custody of campaign funds — only the contract holds them.
- Emit contract events for independent indexing and reconciliation.
- Keep issuer addresses, anchor metadata, and network configuration explicit — never hardcoded assumptions in contract logic.
- Add contract tests for all payout and dispute edge cases before mainnet deployment.
- Complete external review before handling production campaign value.

Known areas requiring design work before production: formal dispute resolution/arbitration model, campaign cancellation and refund rules, fee governance policy, and an independent contract audit. See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the current list.

---

## Roadmap

| Phase | Focus | Status |
| --- | --- | --- |
| 0 | Workspace scaffold: data model, storage, errors, events, CI | Done |
| 1 | Campaign creation, funding, and escrow release logic | Done |
| 2 | Creator application, approval, and proof submission flow | Done |
| 3 | Dispute arbitration model and cross-contract dispute hooks | Done (single-arbiter model) |
| 4 | Testnet deployment and integration with the backend indexer | Planned |
| 5 | External audit and mainnet launch | Planned |

---

## Contributing

Contributions are welcome, especially in areas where Stellar infrastructure, emerging-market payments, and creator marketplace design intersect.

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for the full guide. Short version: read `docs/ARCHITECTURE.md`, pick a `todo!()`, and open a PR — most stubs have an open design question attached that's worth discussing before implementing.

### Good first contribution areas

- Contract tests for deadline and payout edge cases across the now-implemented lifecycle
- On-chain proof-of-work verification design (`submit_proof` currently accepts an unverified off-chain URI) — see the open question in `docs/ARCHITECTURE.md`
- Juror/oracle-based arbitration model to replace or augment the current single-trusted-arbiter design in `dispute-resolution`
- Auto-release timeout for `release_payment` so creators aren't stuck waiting on an unresponsive business

Open an issue before starting large protocol or state-machine changes.

---

## Current status

Pre-testnet, under active development.

- Workspace, storage schema, error/event types: in place and tested.
- Core escrow and marketplace state-transition logic: implemented, including the single-trusted-arbiter dispute flow.
- Testnet deployment: pending.
- External audit: not yet started.

---




---

## License

[MIT](LICENSE)
