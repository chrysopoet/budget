//! The testkit's fakes keep the contracts the real adapters keep, so a test that passes with them
//! says something about the real ones.

use poet_budget_testkit::{ledger_contract, system_contract, FakeSystem, MemoryLedger};

#[test]
fn the_memory_ledger_passes_the_ledger_contract() {
    ledger_contract(MemoryLedger::new);
}

#[test]
fn the_fake_system_passes_the_system_contract() {
    system_contract(&FakeSystem::new());
}
