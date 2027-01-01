//! Short-burst CPU cluster pacing and race-to-idle conservatism guard.
//!
//! Pure, zero-dependency, caller-driven policy module grounded on:
//! - `materith/cpu/race-to-idle-vs-pacing` (`2ca9c98`, batch `20270101T063626-774d`):
//!   Super-core `USER_INTERACTIVE` race-to-idle uses 1.23x-1.88x more gross package energy
//!   (and 2.7x-5.3x more net dynamic energy) than Performance-cluster `BACKGROUND` pacing
//!   across 1 ms-1 s periodic NEON and SME2 bursts on Apple M5 Pro, while continuous
//!   100%-duty SME2 coalescing cuts periodic energy by 33%-48% by amortizing the 2.52-2.64 W
//!   idle package floor.
//! - `ordinith/coreml/burst-race-to-idle-routing` (`9dec23c`, batch `20270101T105015-0c9b`):
//!   Performance-cluster pacing cuts active burst CPU energy 26%-79% while preserving ANE and
//!   Metal GPU retention, but incurs a 2.0x-3.7x per-burst latency penalty and 8.3% overruns
//!   on tight 6 ms deadlines.
//!
//! This module pairs those bounds with [`crate::power::compare`]'s adverse unobserved-power
//! conservatism rules so callers never adopt an energy-motivated cluster change that regresses
//! foreground latency under Nominal/Fair defaults or collapses under unobserved telemetry gaps.

use crate::power::Condition;
use crate::thermal::OsThermalState;

/// Denominator for exact integer parts-per-million (`1_000_000` == 100%).
pub const PPM_SCALE: u32 = 1_000_000;

/// Independently justified Apple M5 Pro whole-package burst ceiling in milliwatts
/// (`66.84 W` observed peak in `materith/whole-package-power-thermal`, `20261231T201820-5ee5`).
pub const M5_PRO_CEILING_MW: u32 = 67_000;

/// Workload latency sensitivity class for a periodic or short CPU burst.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BurstClass {
    /// Foreground latency-sensitive burst where exceeding the deadline regresses user latency.
    ForegroundStrictSla,
    /// Deferrable or background periodic burst whose deadline tolerates Performance-cluster pacing.
    DeferrableBackground,
}

/// Recommended CPU cluster execution tier for a burst.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BurstTier {
    /// Preserve Nominal/Fair OS default placement (zero latency regression).
    DefaultNominal,
    /// Route to Performance-cluster pacing (`QOS_CLASS_BACKGROUND`).
    PerformancePaced,
    /// Coalesce spread-out periodic bursts into one continuous Performance-cluster run to
    /// amortize the package idle floor when the caller can batch work.
    CoalescePerformance,
    /// Guarded strict-SLA escape hatch onto Super-core race-to-idle (`QOS_CLASS_USER_INTERACTIVE`),
    /// allowed only on plugged-in AC under healthy thermal/GPU-retention conditions when
    /// Performance-cluster pacing cannot meet the burst deadline.
    SuperRaceToIdle,
}

/// Cause of latching fail-closed rollback on [`BurstPowerGuard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BurstFallbackReason {
    /// Numerical or output parity check failed.
    ParityBreach,
    /// OS reported [`OsThermalState::Critical`].
    CriticalOsThermal,
    /// OS reported [`OsThermalState::Unknown`].
    UnknownOsThermal,
    /// Isolated foreground GPU decode retention fell below [`BurstPowerPolicy::severe_gpu_retention_ppm`].
    SevereGpuRetentionDrop,
}

/// Validation error for [`BurstPowerPolicy`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BurstError {
    /// A policy field violates ordering or positivity invariants.
    InvalidPolicy(&'static str),
}

/// Validated policy thresholds for short-burst cluster routing and unobserved-power conservatism.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BurstPowerPolicy {
    /// Independently justified whole-package power ceiling in milliwatts.
    pub ceiling_mw: u32,
    /// Maximum acceptable burst deadline overrun rate in ppm (`20_000` == 2%).
    pub max_overrun_rate_ppm: u32,
    /// Minimum foreground GPU decode retention in ppm (`780_000` == 0.78) to allow Super bursts.
    pub min_gpu_retention_ppm: u32,
    /// Severe GPU retention floor in ppm (`550_000` == 0.55) triggering immediate sticky rollback.
    pub severe_gpu_retention_ppm: u32,
    /// Maximum periodic duty cycle in ppm (`500_000` == 50%) below which coalescing batchable
    /// bursts beats periodic pacing by amortizing the idle floor.
    pub coalesce_duty_threshold_ppm: u32,
    /// Block Super-core race-to-idle when on battery or thermally constrained.
    pub block_super_when_constrained: bool,
    /// Block Super-core race-to-idle when OS thermal state is `Serious` or worse.
    pub block_super_under_thermal_pressure: bool,
}

impl BurstPowerPolicy {
    /// Calibrated defaults anchored on Apple M5 Pro (`materith/cpu/race-to-idle-vs-pacing@2ca9c98`
    /// and `ordinith/coreml/burst-race-to-idle-routing@9dec23c`).
    pub const fn apple_m5_pro() -> Self {
        Self {
            ceiling_mw: M5_PRO_CEILING_MW,
            max_overrun_rate_ppm: 20_000,
            min_gpu_retention_ppm: 780_000,
            severe_gpu_retention_ppm: 550_000,
            coalesce_duty_threshold_ppm: 500_000,
            block_super_when_constrained: true,
            block_super_under_thermal_pressure: true,
        }
    }

    /// Validates ceiling and threshold invariants.
    pub const fn validate(&self) -> Result<(), BurstError> {
        if self.ceiling_mw == 0 {
            return Err(BurstError::InvalidPolicy("ceiling_mw"));
        }
        if self.max_overrun_rate_ppm > PPM_SCALE {
            return Err(BurstError::InvalidPolicy("max_overrun_rate_ppm"));
        }
        if self.severe_gpu_retention_ppm == 0
            || self.severe_gpu_retention_ppm >= self.min_gpu_retention_ppm
        {
            return Err(BurstError::InvalidPolicy("severe_gpu_retention_ppm"));
        }
        if self.min_gpu_retention_ppm > PPM_SCALE {
            return Err(BurstError::InvalidPolicy("min_gpu_retention_ppm"));
        }
        if self.coalesce_duty_threshold_ppm == 0 || self.coalesce_duty_threshold_ppm > PPM_SCALE {
            return Err(BurstError::InvalidPolicy("coalesce_duty_threshold_ppm"));
        }
        Ok(())
    }
}

/// Caller-supplied snapshot describing one burst decision point.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BurstObservation {
    /// Latency sensitivity class of the burst.
    pub class: BurstClass,
    /// Power/thermal condition (`PluggedIn`, `Constrained`, or `Unknown`).
    pub condition: Condition,
    /// Coarse OS thermal state.
    pub os_thermal: OsThermalState,
    /// Measured foreground GPU decode retention in ppm (`1_000_000` == 1.0x).
    pub gpu_retention_ppm: u32,
    /// Whether numerical parity checks passed.
    pub parity_ok: bool,
    /// Measured Performance-cluster burst p99 latency in microseconds.
    pub perf_p99_us: u64,
    /// Burst deadline SLA in microseconds (`0` if unbounded).
    pub sla_us: u64,
    /// Observed Performance-cluster period overrun rate in ppm.
    pub perf_overrun_rate_ppm: u32,
    /// Periodic burst duty cycle in ppm (`0..=1_000_000`).
    pub duty_cycle_ppm: u32,
    /// Whether periodic bursts can be coalesced into a single continuous run.
    pub batchable: bool,
    /// Baseline (Super race-to-idle) mean package power in milliwatts.
    pub baseline_mw: u32,
    /// Baseline elapsed period in milliseconds.
    pub baseline_elapsed_ms: u64,
    /// Candidate (Performance-paced or coalesced) mean package power in milliwatts.
    pub candidate_mw: u32,
    /// Candidate elapsed period in milliseconds.
    pub candidate_elapsed_ms: u64,
    /// Unobserved telemetry gap fraction in ppm (`0..=1_000_000`).
    pub unobserved_gap_ppm: u32,
    /// Conservative unobserved rail penalty (e.g., unavailable DRAM rail) added to candidate in mW.
    pub unobserved_rail_penalty_mw: u32,
}

/// Decision returned by [`BurstPowerGuard::decide`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BurstDecision {
    /// Selected execution tier.
    pub tier: BurstTier,
    /// Whether the candidate survives `power::compare` adverse unobserved-power bounds.
    pub power_compare_proven: bool,
    /// Exact maximum unobserved telemetry gap in ppm that still satisfies `power::compare`.
    pub max_safe_gap_ppm: u32,
    /// True if Performance-cluster pacing meets the declared SLA and overrun limit.
    pub sla_met_by_perf: bool,
    /// Non-`None` when sticky fail-closed rollback is currently latched.
    pub sticky_fallback: Option<BurstFallbackReason>,
}

/// Computes the exact maximum unobserved telemetry gap in ppm where [`crate::power::compare`]
/// still strictly proves candidate energy efficiency over baseline at `ceiling_mw`.
///
/// For symmetric unobserved gap `g = gap_ppm / 1_000_000`, strict improvement holds iff
/// `(1 - g) * B * T_b > (1 - g) * (C + R) * T_c + g * M * T_c`, i.e.
/// `g < delta / (M * T_c + delta)` where `delta = B * T_b - (C + R) * T_c`.
#[inline]
pub const fn max_safe_unobserved_gap_ppm(
    baseline_mw: u32,
    baseline_elapsed_ms: u64,
    candidate_mw: u32,
    candidate_elapsed_ms: u64,
    ceiling_mw: u32,
    unobserved_rail_penalty_mw: u32,
) -> u32 {
    if ceiling_mw == 0
        || baseline_elapsed_ms == 0
        || candidate_elapsed_ms == 0
        || candidate_elapsed_ms > baseline_elapsed_ms
        || baseline_mw > ceiling_mw
    {
        return 0;
    }
    let eff_cand_mw = candidate_mw as u128 + unobserved_rail_penalty_mw as u128;
    if eff_cand_mw > ceiling_mw as u128 {
        return 0;
    }
    let base_e = baseline_mw as u128 * baseline_elapsed_ms as u128;
    let cand_e = eff_cand_mw * candidate_elapsed_ms as u128;
    if base_e <= cand_e {
        return 0;
    }
    let delta = base_e - cand_e;
    let denom = ceiling_mw as u128 * candidate_elapsed_ms as u128 + delta;
    let numer = delta * PPM_SCALE as u128;
    let q = numer / denom;
    let exact_strict = if numer == q * denom {
        q.saturating_sub(1)
    } else {
        q
    };
    if exact_strict > PPM_SCALE as u128 {
        PPM_SCALE
    } else {
        exact_strict as u32
    }
}

/// Zero-allocation exact integer check matching [`crate::power::compare`] under adverse
/// unobserved-power gap `obs.unobserved_gap_ppm` and asymmetric `obs.unobserved_rail_penalty_mw`.
#[inline]
pub const fn proves_power_compare(obs: &BurstObservation, ceiling_mw: u32) -> bool {
    if matches!(obs.condition, Condition::Unknown)
        || ceiling_mw == 0
        || obs.baseline_elapsed_ms == 0
        || obs.candidate_elapsed_ms == 0
        || obs.candidate_elapsed_ms > obs.baseline_elapsed_ms
        || obs.unobserved_gap_ppm >= PPM_SCALE
        || obs.baseline_mw > ceiling_mw
    {
        return false;
    }
    let eff_cand_mw = obs.candidate_mw as u128 + obs.unobserved_rail_penalty_mw as u128;
    if eff_cand_mw > ceiling_mw as u128 {
        return false;
    }
    let obs_ppm = (PPM_SCALE - obs.unobserved_gap_ppm) as u128;
    let gap_ppm = obs.unobserved_gap_ppm as u128;
    let base_min = obs_ppm * obs.baseline_mw as u128 * obs.baseline_elapsed_ms as u128;
    let cand_max =
        (obs_ppm * eff_cand_mw + gap_ppm * ceiling_mw as u128) * obs.candidate_elapsed_ms as u128;
    base_min > cand_max
}

#[inline]
const fn fused_gap_and_proof(obs: &BurstObservation, ceiling_mw: u32) -> (u32, bool) {
    if ceiling_mw == 0
        || obs.baseline_elapsed_ms == 0
        || obs.candidate_elapsed_ms == 0
        || obs.candidate_elapsed_ms > obs.baseline_elapsed_ms
        || obs.baseline_mw > ceiling_mw
    {
        return (0, false);
    }
    let eff_cand_mw = obs.candidate_mw as u128 + obs.unobserved_rail_penalty_mw as u128;
    if eff_cand_mw > ceiling_mw as u128 {
        return (0, false);
    }
    let base_e = obs.baseline_mw as u128 * obs.baseline_elapsed_ms as u128;
    let cand_e = eff_cand_mw * obs.candidate_elapsed_ms as u128;
    if base_e <= cand_e {
        return (0, false);
    }
    let delta = base_e - cand_e;
    let ceil_e = ceiling_mw as u128 * obs.candidate_elapsed_ms as u128;
    let denom = ceil_e + delta;
    let numer = delta * PPM_SCALE as u128;
    let q = numer / denom;
    let max_safe = if numer == q * denom {
        q.saturating_sub(1)
    } else {
        q
    } as u32;
    let proven = !matches!(obs.condition, Condition::Unknown)
        && obs.unobserved_gap_ppm < PPM_SCALE
        && (PPM_SCALE - obs.unobserved_gap_ppm) as u128 * delta
            > obs.unobserved_gap_ppm as u128 * ceil_e;
    (max_safe, proven)
}

/// Pure, caller-driven guard deciding short-burst CPU cluster routing under `power::compare`
/// conservatism rules and fail-closed sticky rollback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BurstPowerGuard {
    policy: BurstPowerPolicy,
    sticky_fallback: Option<BurstFallbackReason>,
}

impl BurstPowerGuard {
    /// Creates a new guard after validating `policy`.
    #[inline]
    pub const fn new(policy: BurstPowerPolicy) -> Result<Self, BurstError> {
        match policy.validate() {
            Ok(()) => Ok(Self {
                policy,
                sticky_fallback: None,
            }),
            Err(e) => Err(e),
        }
    }

    /// Returns the active [`BurstPowerPolicy`].
    #[inline]
    pub const fn policy(&self) -> BurstPowerPolicy {
        self.policy
    }

    /// Returns the latched sticky fallback reason, if any.
    #[inline]
    pub const fn sticky_fallback(&self) -> Option<BurstFallbackReason> {
        self.sticky_fallback
    }

    /// Explicitly clears any latched sticky fallback.
    #[inline]
    pub fn reset(&mut self) {
        self.sticky_fallback = None;
    }

    /// Decides the burst tier for `obs`, enforcing sticky rollback and `power::compare` bounds.
    #[inline]
    pub fn decide(&mut self, obs: BurstObservation) -> BurstDecision {
        let hard = if !obs.parity_ok {
            Some(BurstFallbackReason::ParityBreach)
        } else if matches!(obs.os_thermal, OsThermalState::Critical) {
            Some(BurstFallbackReason::CriticalOsThermal)
        } else if matches!(obs.os_thermal, OsThermalState::Unknown) {
            Some(BurstFallbackReason::UnknownOsThermal)
        } else if obs.gpu_retention_ppm < self.policy.severe_gpu_retention_ppm {
            Some(BurstFallbackReason::SevereGpuRetentionDrop)
        } else {
            None
        };
        if let Some(reason) = hard {
            if self.sticky_fallback.is_none() {
                self.sticky_fallback = Some(reason);
            }
        }

        let (max_safe_gap_ppm, power_compare_proven) =
            fused_gap_and_proof(&obs, self.policy.ceiling_mw);
        let sla_met_by_perf = (obs.sla_us == 0 || obs.perf_p99_us <= obs.sla_us)
            && obs.perf_overrun_rate_ppm <= self.policy.max_overrun_rate_ppm;

        if self.sticky_fallback.is_some() {
            return BurstDecision {
                tier: BurstTier::PerformancePaced,
                power_compare_proven,
                max_safe_gap_ppm,
                sla_met_by_perf,
                sticky_fallback: self.sticky_fallback,
            };
        }

        let tier = match obs.class {
            BurstClass::ForegroundStrictSla => {
                if !sla_met_by_perf {
                    let blocked_by_supply = self.policy.block_super_when_constrained
                        && !matches!(obs.condition, Condition::PluggedIn);
                    let blocked_by_thermal = self.policy.block_super_under_thermal_pressure
                        && matches!(
                            obs.os_thermal,
                            OsThermalState::Serious
                                | OsThermalState::Critical
                                | OsThermalState::Unknown
                        );
                    let blocked_by_gpu = obs.gpu_retention_ppm < self.policy.min_gpu_retention_ppm;
                    if !blocked_by_supply && !blocked_by_thermal && !blocked_by_gpu {
                        BurstTier::SuperRaceToIdle
                    } else {
                        BurstTier::DefaultNominal
                    }
                } else if power_compare_proven
                    && matches!(obs.condition, Condition::Constrained)
                    && matches!(obs.os_thermal, OsThermalState::Serious)
                {
                    BurstTier::PerformancePaced
                } else {
                    BurstTier::DefaultNominal
                }
            }
            BurstClass::DeferrableBackground => {
                if matches!(obs.condition, Condition::Unknown) || !power_compare_proven {
                    BurstTier::DefaultNominal
                } else if obs.batchable
                    && obs.duty_cycle_ppm > 0
                    && obs.duty_cycle_ppm <= self.policy.coalesce_duty_threshold_ppm
                    && obs.candidate_elapsed_ms < obs.baseline_elapsed_ms
                {
                    BurstTier::CoalescePerformance
                } else {
                    BurstTier::PerformancePaced
                }
            }
        };

        BurstDecision {
            tier,
            power_compare_proven,
            max_safe_gap_ppm,
            sla_met_by_perf,
            sticky_fallback: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::power::{compare, Task, Trace, Window};

    fn neon_10ms_battery_obs(gap_ppm: u32, rail_penalty_mw: u32) -> BurstObservation {
        // Anchored on materith/cpu/race-to-idle-vs-pacing@2ca9c98 Battery NEON 10 ms:
        // Super race-to-idle: 6.251 W over 8000 ms; Perf pacing: 3.217 W over 8000 ms.
        BurstObservation {
            class: BurstClass::DeferrableBackground,
            condition: Condition::Constrained,
            os_thermal: OsThermalState::Nominal,
            gpu_retention_ppm: 950_000,
            parity_ok: true,
            perf_p99_us: 26_413,
            sla_us: 50_000,
            perf_overrun_rate_ppm: 0,
            duty_cycle_ppm: 527_920,
            batchable: false,
            baseline_mw: 6_251,
            baseline_elapsed_ms: 8_000,
            candidate_mw: 3_217,
            candidate_elapsed_ms: 8_000,
            unobserved_gap_ppm: gap_ppm,
            unobserved_rail_penalty_mw: rail_penalty_mw,
        }
    }

    #[test]
    fn burst_policy_routes_deferrable_coalesce_strict_sla_and_sticky_rollback() {
        let policy = BurstPowerPolicy::apple_m5_pro();
        let mut guard = BurstPowerGuard::new(policy).expect("valid policy");

        // 1. Deferrable NEON 10ms on Battery: passes power::compare up to 43,321 ppm (4.33%),
        //    routes to PerformancePaced at 2% gap, refuses at 5% gap (DefaultNominal).
        let d_2pct = guard.decide(neon_10ms_battery_obs(20_000, 0));
        assert_eq!(d_2pct.tier, BurstTier::PerformancePaced);
        assert!(d_2pct.power_compare_proven);
        assert_eq!(d_2pct.max_safe_gap_ppm, 43_321);

        let d_5pct = guard.decide(neon_10ms_battery_obs(50_000, 0));
        assert_eq!(d_5pct.tier, BurstTier::DefaultNominal);
        assert!(!d_5pct.power_compare_proven);

        // 2. Asymmetric unavailable DRAM-rail penalty (+3.5 W) collapses NEON 3.03 W margin.
        let d_dram = guard.decide(neon_10ms_battery_obs(0, 3_500));
        assert_eq!(d_dram.tier, BurstTier::DefaultNominal);
        assert!(!d_dram.power_compare_proven);
        assert_eq!(d_dram.max_safe_gap_ppm, 0);

        // 3. Coalesced continuous SME2 (1176 ms @ 12.462 W vs periodic 8000 ms @ 3.611 W)
        //    survives even a 15% unobserved telemetry gap at 67 W ceiling.
        let mut sme2_coalesce = neon_10ms_battery_obs(150_000, 0);
        sme2_coalesce.duty_cycle_ppm = 462_850;
        sme2_coalesce.batchable = true;
        sme2_coalesce.baseline_mw = 3_611;
        sme2_coalesce.baseline_elapsed_ms = 8_000;
        sme2_coalesce.candidate_mw = 12_462;
        sme2_coalesce.candidate_elapsed_ms = 1_176;
        let d_coal = guard.decide(sme2_coalesce);
        assert_eq!(d_coal.tier, BurstTier::CoalescePerformance);
        assert!(d_coal.power_compare_proven);
        assert!(d_coal.max_safe_gap_ppm >= 152_000);

        // 4. Foreground strict-SLA on PluggedIn AC where Perf overruns (Ordinith short marshaling:
        //    p99 = 18.82 ms > 6 ms SLA, 8.3% overruns) escalates to SuperRaceToIdle.
        let mut fg_strict = neon_10ms_battery_obs(0, 0);
        fg_strict.class = BurstClass::ForegroundStrictSla;
        fg_strict.condition = Condition::PluggedIn;
        fg_strict.perf_p99_us = 18_818;
        fg_strict.sla_us = 6_000;
        fg_strict.perf_overrun_rate_ppm = 83_333;
        let d_fg_ac = guard.decide(fg_strict);
        assert_eq!(d_fg_ac.tier, BurstTier::SuperRaceToIdle);
        assert!(!d_fg_ac.sla_met_by_perf);

        // Same strict-SLA request on Battery or low GPU retention (<0.78) blocks Super -> DefaultNominal.
        fg_strict.condition = Condition::Constrained;
        assert_eq!(guard.decide(fg_strict).tier, BurstTier::DefaultNominal);
        fg_strict.condition = Condition::PluggedIn;
        fg_strict.gpu_retention_ppm = 750_000;
        assert_eq!(guard.decide(fg_strict).tier, BurstTier::DefaultNominal);

        // Foreground Nominal/Fair when Perf meets SLA still keeps DefaultNominal (zero regression).
        fg_strict.gpu_retention_ppm = 950_000;
        fg_strict.perf_p99_us = 4_000;
        fg_strict.perf_overrun_rate_ppm = 0;
        assert_eq!(guard.decide(fg_strict).tier, BurstTier::DefaultNominal);

        // 5. Sticky fail-closed rollback on parity breach / Critical / Unknown / severe GPU drop.
        for (mut obs, expected) in [
            (
                neon_10ms_battery_obs(0, 0),
                BurstFallbackReason::ParityBreach,
            ),
            (
                neon_10ms_battery_obs(0, 0),
                BurstFallbackReason::CriticalOsThermal,
            ),
            (
                neon_10ms_battery_obs(0, 0),
                BurstFallbackReason::UnknownOsThermal,
            ),
            (
                neon_10ms_battery_obs(0, 0),
                BurstFallbackReason::SevereGpuRetentionDrop,
            ),
        ] {
            match expected {
                BurstFallbackReason::ParityBreach => obs.parity_ok = false,
                BurstFallbackReason::CriticalOsThermal => obs.os_thermal = OsThermalState::Critical,
                BurstFallbackReason::UnknownOsThermal => obs.os_thermal = OsThermalState::Unknown,
                BurstFallbackReason::SevereGpuRetentionDrop => obs.gpu_retention_ppm = 520_000,
            }
            let d = guard.decide(obs);
            assert_eq!(d.sticky_fallback, Some(expected));
            assert_eq!(d.tier, BurstTier::PerformancePaced);
            // Stays latched even on healthy PluggedIn strict-SLA input until explicit reset().
            let mut healthy_fg = neon_10ms_battery_obs(0, 0);
            healthy_fg.class = BurstClass::ForegroundStrictSla;
            healthy_fg.condition = Condition::PluggedIn;
            healthy_fg.perf_p99_us = 18_818;
            healthy_fg.sla_us = 6_000;
            let latched = guard.decide(healthy_fg);
            assert_eq!(latched.sticky_fallback, Some(expected));
            assert_eq!(latched.tier, BurstTier::PerformancePaced);
            guard.reset();
            assert_eq!(guard.sticky_fallback(), None);
        }
    }

    #[test]
    fn closed_form_gap_bound_matches_power_compare_exact_boundary() {
        let obs = neon_10ms_battery_obs(0, 0);
        let max_gap = max_safe_unobserved_gap_ppm(
            obs.baseline_mw,
            obs.baseline_elapsed_ms,
            obs.candidate_mw,
            obs.candidate_elapsed_ms,
            M5_PRO_CEILING_MW,
            0,
        );
        assert_eq!(max_gap, 43_321);

        let check_with_compare = |gap_ppm: u32| -> bool {
            let total_ns = obs.baseline_elapsed_ms * 1_000_000;
            let obs_ns = (u128::from(total_ns) * u128::from(PPM_SCALE - gap_ppm)
                / u128::from(PPM_SCALE)) as u64;
            let b_win = [
                Window {
                    end: Duration::from_nanos(obs_ns),
                    milliwatts: Some(obs.baseline_mw),
                },
                Window {
                    end: Duration::from_nanos(total_ns),
                    milliwatts: None,
                },
            ];
            let c_win = [
                Window {
                    end: Duration::from_nanos(obs_ns),
                    milliwatts: Some(obs.candidate_mw),
                },
                Window {
                    end: Duration::from_nanos(total_ns),
                    milliwatts: None,
                },
            ];
            let tasks = [Task {
                id: "fg",
                verified: true,
                foreground: Some(Duration::from_millis(10)),
            }];
            compare(
                Trace {
                    condition: Condition::Constrained,
                    elapsed: Duration::from_nanos(total_ns),
                    windows: &b_win,
                    tasks: &tasks,
                },
                Trace {
                    condition: Condition::Constrained,
                    elapsed: Duration::from_nanos(total_ns),
                    windows: &c_win,
                    tasks: &tasks,
                },
                M5_PRO_CEILING_MW,
            )
            .expect("valid traces")
            .improves
        };

        assert!(check_with_compare(max_gap));
        assert!(!check_with_compare(max_gap + 1));
    }

    #[test]
    fn rejects_invalid_burst_policies() {
        let mut p = BurstPowerPolicy::apple_m5_pro();
        p.ceiling_mw = 0;
        assert_eq!(
            BurstPowerGuard::new(p),
            Err(BurstError::InvalidPolicy("ceiling_mw"))
        );

        let mut p2 = BurstPowerPolicy::apple_m5_pro();
        p2.severe_gpu_retention_ppm = p2.min_gpu_retention_ppm;
        assert_eq!(
            BurstPowerGuard::new(p2),
            Err(BurstError::InvalidPolicy("severe_gpu_retention_ppm"))
        );
    }
}
