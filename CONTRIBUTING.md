# Contributing to ads-bazaar-contract

Thanks for helping build AdsBazaar's on-chain layer. The core campaign
lifecycle and dispute flow are implemented end-to-end; see
`docs/ARCHITECTURE.md` for the design decisions each function made and the
open design questions that remain (trustless proof verification, arbitration
models beyond a single trusted arbiter, auto-release timeouts, and more).

## Getting set up

You'll need:

- [Rust](https://rustup.rs/) (the toolchain and `wasm32v1-none` /
  `wasm32-unknown-unknown` targets are pinned in `rust-toolchain.toml` and
  will be installed automatically by `rustup` on first use)
- The [Stellar CLI](https://developers.stellar.org/docs/tools/cli/install-cli)
  (`stellar`) for building/deploying/invoking contracts against a local or
  test network

```sh
cargo test --workspace          # run all unit tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all                 # or `-- --check` in CI
stellar contract build          # builds every contract to .wasm
```

## Where to start

1. Read `docs/ARCHITECTURE.md` — it lists the design decision each function
   made and the open design questions that remain.
2. Pick an open design question, a test gap, or a bug. If it changes a
   decision other contributors have built on top of (the arbitration model,
   payout sizing, fee collection), open an issue or discussion proposing an
   approach before writing the implementation.
3. Add tests alongside your change in the crate's `test.rs`. The existing
   tests show the pattern: register the contract, `env.mock_all_auths()`,
   call through the generated `Client`, and assert on the returned/persisted
   state (or the `Error` from `try_*` for failure cases).

## Pull requests

- Keep PRs scoped to one `todo!()` / one design question where possible —
  it's much easier to review and merge incrementally than as one large
  change.
- Make sure `cargo fmt --all -- --check`, `cargo clippy --workspace
  --all-targets -- -D warnings`, and `cargo test --workspace` all pass (CI
  runs the same checks).
- Explain *why* in the PR description, especially for anything touching an
  open design question — the reasoning matters as much as the code for
  contract logic that moves real funds.

## Code style

- No comments explaining *what* the code does — name things clearly
  instead. Comments are for *why*: a non-obvious constraint, an invariant,
  a reason a simpler approach doesn't work.
- Prefer extending an existing `Error` variant over introducing a new
  pattern for the same failure mode.
- Escrow-affecting logic (anything that moves or releases funds) should
  favor explicit checks and `Result<_, Error>` returns over `panic!`/
  `unwrap()` — the exception is the `todo!()` stubs themselves, which are
  expected to panic until implemented.
