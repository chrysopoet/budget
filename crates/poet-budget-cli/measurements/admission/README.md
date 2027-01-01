# Admission

Measure individual admission decisions on a disposable ledger. Check the decision against the fixture before interpreting time.

From the package root, check the Rust targets with `cargo check --offline --example admit_cost`.

From the repository root validate the spec with `poet-eval spec check crates/poet-budget-cli/measurements/admission/admit-cost.toml`. Review inputs and limits before running. Keep run data in `poet-eval`.
