//! Sustained thermal and LUT4 coexistence guard for unified-memory wave pacing.
//!
//! Pure, caller-driven state machine with zero I/O, grounded in sustained thermal-soak and
//! thermal-recovery measurements (`ordinith/coreml/sustained-thermal-lut4-policy`, batch
//! `20270101T001843-2ac2`; `materith/thermal-recovery-physics`, `0f1e7f8`):
//!
//! - macOS `ProcessInfo.thermalState` lags both thermal onset and recovery inside `.fair`.
//!   Escalation therefore triggers on two consecutive isolated retention windows below
//!   `escalate_below` (or `OsThermalState::Serious`), and recovery triggers on two consecutive
//!   isolated retention windows at or above `recover_at` even while the OS still reports `Fair`.
//! - Severe retention drops (`< severe_below`), `Critical`/`Unknown` OS thermal states, parity
//!   failures, or non-finite telemetry immediately enter a sticky fallback mode that ignores
//!   subsequent healthy samples until an explicit [`ThermalCoexistenceGuard::reset`].
//! - Unisolated DRAM-contention probes (`dram_contention_isolated == false`) cannot fabricate
//!   thermal recovery or soft escalation, while hard safety breaches (parity / `Critical` /
//!   `Unknown` / invalid telemetry) still fail closed.

use std::time::Duration;

use crate::wave::{WaveGate, WavePolicy};

/// Coarse operating-system thermal state reported by the host (e.g. macOS `ProcessInfo.thermalState`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OsThermalState {
    /// No thermal throttling reported by the OS.
    Nominal,
    /// Elevated thermal state; on Apple Silicon this state can mask both real retention drift
    /// during thermal onset and complete physical recovery during cooldown.
    Fair,
    /// Sustained elevated thermal state requiring active pacing.
    Serious,
    /// Critical thermal limit; triggers immediate sticky fallback.
    Critical,
    /// Missing or unreadable thermal telemetry; fails closed into sticky fallback.
    Unknown,
}

/// Configuration validation error for [`ThermalPolicy`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThermalError {
    /// A policy threshold or window count is non-finite or violates ordering invariants.
    InvalidPolicy(&'static str),
}

/// Policy thresholds and wave presets for [`ThermalCoexistenceGuard`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThermalPolicy {
    /// Isolated GPU decode retention ratio below which a window counts toward escalation.
    pub escalate_below: f64,
    /// Isolated GPU decode retention ratio at or above which a window counts toward recovery.
    pub recover_at: f64,
    /// Isolated GPU decode retention ratio below which sticky fallback triggers immediately.
    pub severe_below: f64,
    /// Consecutive degraded windows required to escalate from `Unpaced` to `PacedWave`.
    pub escalate_windows: u32,
    /// Consecutive recovered windows required to return from `PacedWave` to `Unpaced`.
    pub recover_windows: u32,
    /// Wave policy recommended while unpaced.
    pub unpaced_policy: WavePolicy,
    /// Wave policy recommended while thermally paced (e.g. 1000 us LUT4-style wave pacing).
    pub paced_policy: WavePolicy,
    /// Conservative wave policy recommended in sticky fallback.
    pub fallback_policy: WavePolicy,
}

impl ThermalPolicy {
    /// Calibrated defaults derived from Apple M5 Pro sustained thermal-ramp and LUT4 coexistence
    /// measurements (`ordinith/coreml/sustained-thermal-lut4-policy`, batch `20270101T001843-2ac2`):
    ///
    /// - `escalate_below = 0.78` over `2` consecutive isolated windows
    /// - `recover_at = 0.88` over `2` consecutive isolated windows (even while OS reports `Fair`)
    /// - `severe_below = 0.55` immediate sticky fallback
    /// - `paced_policy = WavePolicy(max_in_flight = 1, cooldown = 1000 us)`
    pub const fn ordinith_m5_pro() -> Self {
        let paced = match WavePolicy::new(1, Duration::from_micros(1000)) {
            Some(p) => p,
            None => unreachable!(),
        };
        Self {
            escalate_below: 0.78,
            recover_at: 0.88,
            severe_below: 0.55,
            escalate_windows: 2,
            recover_windows: 2,
            unpaced_policy: WavePolicy::model_friendly(),
            paced_policy: paced,
            fallback_policy: WavePolicy::conservative(),
        }
    }

    /// Validates threshold ordering (`0 < severe_below < escalate_below < recover_at <= 1`)
    /// and window counts (`>= 1`).
    pub fn validate(&self) -> Result<(), ThermalError> {
        if !self.severe_below.is_finite() || self.severe_below <= 0.0 {
            return Err(ThermalError::InvalidPolicy("severe_below"));
        }
        if !self.escalate_below.is_finite() || self.escalate_below <= self.severe_below {
            return Err(ThermalError::InvalidPolicy("escalate_below"));
        }
        if !self.recover_at.is_finite()
            || self.recover_at <= self.escalate_below
            || self.recover_at > 1.0
        {
            return Err(ThermalError::InvalidPolicy("recover_at"));
        }
        if self.escalate_windows == 0 {
            return Err(ThermalError::InvalidPolicy("escalate_windows"));
        }
        if self.recover_windows == 0 {
            return Err(ThermalError::InvalidPolicy("recover_windows"));
        }
        Ok(())
    }
}

/// One telemetry window observed by the caller and passed to [`ThermalCoexistenceGuard::observe`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThermalObservation {
    /// Coarse OS thermal state for this window.
    pub os_state: OsThermalState,
    /// Measured foreground GPU decode throughput retention relative to cool baseline (`1.0` = 100%).
    pub gpu_retention: f64,
    /// Whether numerical parity checks passed during this window.
    pub parity_ok: bool,
    /// Whether this probe was isolated from concurrent DRAM-striding CPU contention.
    ///
    /// When `false`, soft thermal escalation and recovery transitions are suppressed so unisolated
    /// DRAM contention cannot fabricate thermal drift or thermal recovery.
    pub dram_contention_isolated: bool,
}

/// Cause of entering [`CoexistenceMode::StickyFallback`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FallbackReason {
    /// Foreground GPU retention dropped below [`ThermalPolicy::severe_below`].
    SevereRetentionDrop,
    /// OS reported [`OsThermalState::Critical`].
    CriticalOsThermal,
    /// OS thermal state was [`OsThermalState::Unknown`].
    UnknownOsThermal,
    /// Numerical parity check failed.
    ParityBreach,
    /// GPU retention reading was non-finite or non-positive.
    InvalidTelemetry,
}

/// Active coexistence mode maintained by [`ThermalCoexistenceGuard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoexistenceMode {
    /// Normal coexistence using [`ThermalPolicy::unpaced_policy`].
    Unpaced,
    /// Sustained thermal drift detected; enforces [`ThermalPolicy::paced_policy`].
    PacedWave(WavePolicy),
    /// Sticky safety fallback requiring an explicit [`ThermalCoexistenceGuard::reset`].
    StickyFallback(FallbackReason),
}

/// Result returned by [`ThermalCoexistenceGuard::observe`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThermalDecision {
    /// Mode after processing this observation.
    pub mode: CoexistenceMode,
    /// Wave policy corresponding to `mode`.
    pub recommended_wave: WavePolicy,
    /// True when this observation completed a transition while OS thermal state stayed `Fair`
    /// (either `.fair`-masked escalation or lingering-`.fair` recovery).
    pub api_hysteresis_gap: bool,
    /// True when an unisolated DRAM-contention window was ignored for soft thermal transitions.
    pub ignored_unisolated_contention: bool,
}

/// Pure, caller-driven state machine coupling sustained thermal telemetry to [`WaveGate`].
#[derive(Clone, Debug, PartialEq)]
pub struct ThermalCoexistenceGuard {
    policy: ThermalPolicy,
    mode: CoexistenceMode,
    degraded_streak: u32,
    recovery_streak: u32,
}

impl ThermalCoexistenceGuard {
    /// Creates a new guard in [`CoexistenceMode::Unpaced`] after validating `policy`.
    pub fn new(policy: ThermalPolicy) -> Result<Self, ThermalError> {
        policy.validate()?;
        Ok(Self {
            policy,
            mode: CoexistenceMode::Unpaced,
            degraded_streak: 0,
            recovery_streak: 0,
        })
    }

    /// Returns the guard's active [`ThermalPolicy`].
    pub const fn policy(&self) -> ThermalPolicy {
        self.policy
    }

    /// Returns the current [`CoexistenceMode`].
    pub const fn mode(&self) -> CoexistenceMode {
        self.mode
    }

    /// Returns the [`WavePolicy`] corresponding to the current mode.
    pub const fn recommended_wave(&self) -> WavePolicy {
        match self.mode {
            CoexistenceMode::Unpaced => self.policy.unpaced_policy,
            CoexistenceMode::PacedWave(wave) => wave,
            CoexistenceMode::StickyFallback(_) => self.policy.fallback_policy,
        }
    }

    /// Applies the current [`Self::recommended_wave`] to `gate` without disturbing in-flight counts.
    pub fn apply_to_wave_gate(&self, gate: &mut WaveGate) {
        gate.set_policy(self.recommended_wave());
    }

    /// Explicitly resets the guard (including clearing [`CoexistenceMode::StickyFallback`])
    /// back to [`CoexistenceMode::Unpaced`].
    pub fn reset(&mut self) {
        self.mode = CoexistenceMode::Unpaced;
        self.degraded_streak = 0;
        self.recovery_streak = 0;
    }

    /// Advances the guard with one caller-supplied [`ThermalObservation`].
    pub fn observe(&mut self, obs: ThermalObservation) -> ThermalDecision {
        // Hard fail-closed checks run first regardless of DRAM contention isolation.
        let hard_fallback = if !obs.parity_ok {
            Some(FallbackReason::ParityBreach)
        } else if obs.os_state == OsThermalState::Critical {
            Some(FallbackReason::CriticalOsThermal)
        } else if obs.os_state == OsThermalState::Unknown {
            Some(FallbackReason::UnknownOsThermal)
        } else if !obs.gpu_retention.is_finite() || obs.gpu_retention <= 0.0 {
            Some(FallbackReason::InvalidTelemetry)
        } else if obs.dram_contention_isolated && obs.gpu_retention < self.policy.severe_below {
            Some(FallbackReason::SevereRetentionDrop)
        } else {
            None
        };

        if let Some(reason) = hard_fallback {
            if !matches!(self.mode, CoexistenceMode::StickyFallback(_)) {
                self.mode = CoexistenceMode::StickyFallback(reason);
            }
            self.degraded_streak = 0;
            self.recovery_streak = 0;
            return ThermalDecision {
                mode: self.mode,
                recommended_wave: self.recommended_wave(),
                api_hysteresis_gap: false,
                ignored_unisolated_contention: false,
            };
        }

        // Sticky fallback remains latched until explicit reset().
        if matches!(self.mode, CoexistenceMode::StickyFallback(_)) {
            self.degraded_streak = 0;
            self.recovery_streak = 0;
            return ThermalDecision {
                mode: self.mode,
                recommended_wave: self.recommended_wave(),
                api_hysteresis_gap: false,
                ignored_unisolated_contention: !obs.dram_contention_isolated,
            };
        }

        // Unisolated DRAM-contention probes cannot trigger soft thermal transitions or recovery.
        if !obs.dram_contention_isolated {
            self.recovery_streak = 0;
            return ThermalDecision {
                mode: self.mode,
                recommended_wave: self.recommended_wave(),
                api_hysteresis_gap: false,
                ignored_unisolated_contention: true,
            };
        }

        let mut api_hysteresis_gap = false;
        match self.mode {
            CoexistenceMode::Unpaced => {
                let degraded = obs.gpu_retention < self.policy.escalate_below
                    || obs.os_state == OsThermalState::Serious;
                if degraded {
                    self.degraded_streak = self.degraded_streak.saturating_add(1);
                    self.recovery_streak = 0;
                    if self.degraded_streak >= self.policy.escalate_windows {
                        self.mode = CoexistenceMode::PacedWave(self.policy.paced_policy);
                        self.degraded_streak = 0;
                        api_hysteresis_gap = obs.os_state == OsThermalState::Fair;
                    }
                } else {
                    self.degraded_streak = 0;
                }
            }
            CoexistenceMode::PacedWave(_) => {
                let recovered = obs.gpu_retention >= self.policy.recover_at
                    && obs.os_state != OsThermalState::Serious;
                if recovered {
                    self.recovery_streak = self.recovery_streak.saturating_add(1);
                    self.degraded_streak = 0;
                    if self.recovery_streak >= self.policy.recover_windows {
                        self.mode = CoexistenceMode::Unpaced;
                        self.recovery_streak = 0;
                        api_hysteresis_gap = obs.os_state == OsThermalState::Fair;
                    }
                } else {
                    self.recovery_streak = 0;
                }
            }
            CoexistenceMode::StickyFallback(_) => unreachable!(),
        }

        ThermalDecision {
            mode: self.mode,
            recommended_wave: self.recommended_wave(),
            api_hysteresis_gap,
            ignored_unisolated_contention: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(
        os_state: OsThermalState,
        gpu_retention: f64,
        parity_ok: bool,
        dram_contention_isolated: bool,
    ) -> ThermalObservation {
        ThermalObservation {
            os_state,
            gpu_retention,
            parity_ok,
            dram_contention_isolated,
        }
    }

    #[test]
    fn fair_masked_escalation_lingering_fair_recovery_sticky_fallback_and_dram_isolation() {
        let policy = ThermalPolicy::ordinith_m5_pro();
        let mut guard = ThermalCoexistenceGuard::new(policy).expect("valid defaults");
        let mut gate = WaveGate::new(policy.unpaced_policy);

        // Single degraded window under Fair does not flap immediately.
        let d1 = guard.observe(obs(OsThermalState::Fair, 0.76, true, true));
        assert_eq!(d1.mode, CoexistenceMode::Unpaced);
        assert!(!d1.api_hysteresis_gap);

        // Second consecutive degraded window under Fair escalates into 1000 us paced wave.
        let d2 = guard.observe(obs(OsThermalState::Fair, 0.75, true, true));
        assert_eq!(d2.mode, CoexistenceMode::PacedWave(policy.paced_policy));
        assert!(d2.api_hysteresis_gap);
        guard.apply_to_wave_gate(&mut gate);
        assert_eq!(gate.policy(), policy.paced_policy);

        // Unisolated DRAM-contention windows cannot fabricate recovery even with high retention.
        for _ in 0..3 {
            let d = guard.observe(obs(OsThermalState::Fair, 0.99, true, false));
            assert_eq!(d.mode, CoexistenceMode::PacedWave(policy.paced_policy));
            assert!(d.ignored_unisolated_contention);
        }

        // Two isolated recovery windows >= 0.88 recover to Unpaced even while OS stays Fair.
        let r1 = guard.observe(obs(OsThermalState::Fair, 0.91, true, true));
        assert_eq!(r1.mode, CoexistenceMode::PacedWave(policy.paced_policy));
        let r2 = guard.observe(obs(OsThermalState::Fair, 0.94, true, true));
        assert_eq!(r2.mode, CoexistenceMode::Unpaced);
        assert!(r2.api_hysteresis_gap);
        guard.apply_to_wave_gate(&mut gate);
        assert_eq!(gate.policy(), policy.unpaced_policy);

        // Severe retention drop (< 0.55) latches StickyFallback even after healthy samples.
        let s1 = guard.observe(obs(OsThermalState::Fair, 0.52, true, true));
        assert_eq!(
            s1.mode,
            CoexistenceMode::StickyFallback(FallbackReason::SevereRetentionDrop)
        );
        let s2 = guard.observe(obs(OsThermalState::Nominal, 1.00, true, true));
        assert_eq!(
            s2.mode,
            CoexistenceMode::StickyFallback(FallbackReason::SevereRetentionDrop)
        );
        guard.apply_to_wave_gate(&mut gate);
        assert_eq!(gate.policy(), policy.fallback_policy);

        // Explicit reset restores Unpaced mode.
        guard.reset();
        assert_eq!(guard.mode(), CoexistenceMode::Unpaced);

        // Parity breach, Critical, and Unknown all fail closed immediately (even unisolated).
        for (o, expected) in [
            (
                obs(OsThermalState::Nominal, 1.0, false, false),
                FallbackReason::ParityBreach,
            ),
            (
                obs(OsThermalState::Critical, 0.95, true, false),
                FallbackReason::CriticalOsThermal,
            ),
            (
                obs(OsThermalState::Unknown, 0.95, true, false),
                FallbackReason::UnknownOsThermal,
            ),
            (
                obs(OsThermalState::Nominal, f64::NAN, true, true),
                FallbackReason::InvalidTelemetry,
            ),
        ] {
            let d = guard.observe(o);
            assert_eq!(d.mode, CoexistenceMode::StickyFallback(expected));
            guard.reset();
        }
    }

    #[test]
    fn rejects_invalid_thermal_policies() {
        let mut p = ThermalPolicy::ordinith_m5_pro();
        p.recover_at = p.escalate_below;
        assert_eq!(
            ThermalCoexistenceGuard::new(p),
            Err(ThermalError::InvalidPolicy("recover_at"))
        );

        let mut p2 = ThermalPolicy::ordinith_m5_pro();
        p2.escalate_windows = 0;
        assert_eq!(
            ThermalCoexistenceGuard::new(p2),
            Err(ThermalError::InvalidPolicy("escalate_windows"))
        );
    }
}
