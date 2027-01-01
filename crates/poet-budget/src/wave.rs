//! Staggered wave admission for memory-bandwidth-sensitive background swarms.
//!
//! Pure state machine with explicit time (`Instant` supplied by the caller) and no I/O.
//! When a foreground latency-sensitive workload shares unified DRAM with many background
//! tasks (such as warm-world VM forks), admitting the swarm in small paced waves rather than
//! all at once limits simultaneous DRAM contention and peak memory footprint without
//! changing hard memory or disk caps.

use std::time::{Duration, Instant};

/// Configuration for paced wave admission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WavePolicy {
    /// Maximum background units allowed to execute concurrently. Always `>= 1`.
    max_in_flight: usize,
    /// Minimum quiet interval after a unit completes before admitting the next unit.
    cooldown: Duration,
}

impl WavePolicy {
    /// Construct a wave policy. Returns `None` if `max_in_flight == 0`.
    pub const fn new(max_in_flight: usize, cooldown: Duration) -> Option<Self> {
        if max_in_flight == 0 {
            return None;
        }
        Some(Self {
            max_in_flight,
            cooldown,
        })
    }

    /// Balanced default calibrated on Apple Silicon unified memory alongside active model
    /// decode: up to 2 active units with a 4 ms cooldown, cutting peak process-tree swarm
    /// footprint by ~164 MiB while keeping live dense 9B `llama-server` decode slowdown
    /// within the `<= 15%` bound (`-12.2%..-13.9%` quiet, `chrysopoet/swarm-bound-tighten`;
    /// `-4.45%` on synthetic Metal GEMV, `chrysopoet/swarm-model-contention`).
    pub const fn model_friendly() -> Self {
        Self {
            max_in_flight: 2,
            cooldown: Duration::from_millis(4),
        }
    }

    /// Strict single-file pacing (`max_in_flight = 1`, 4 ms cooldown) for higher decode
    /// retention (`~91%–93%` beside live dense 9B `llama-server` in
    /// `chrysopoet/swarm-bound-tighten`; `>= 97%` on synthetic Metal GEMV) or constrained
    /// memory/thermal envelopes.
    pub const fn conservative() -> Self {
        Self {
            max_in_flight: 1,
            cooldown: Duration::from_millis(4),
        }
    }

    /// Maximum concurrent units allowed by this policy.
    pub const fn max_in_flight(self) -> usize {
        self.max_in_flight
    }

    /// Minimum quiet interval between a completion and the next admission.
    pub const fn cooldown(self) -> Duration {
        self.cooldown
    }
}

/// Result of querying or attempting admission through a [`WaveGate`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaveDecision {
    /// Admission is permitted now.
    Admit,
    /// Concurrency cap is full; wait for an in-flight unit to finish.
    Full,
    /// A slot is free, but the inter-wave cooldown has this remaining duration.
    Cooldown(Duration),
}

/// Pure, caller-clocked wave admission gate.
///
/// The gate issues no OS permits or sleeps; callers check it alongside [`crate::Damper`]
/// before starting a background unit and report completions via [`WaveGate::finish`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WaveGate {
    policy: WavePolicy,
    in_flight: usize,
    last_finish: Option<Instant>,
}

impl WaveGate {
    /// Create a new idle gate with `policy`.
    pub const fn new(policy: WavePolicy) -> Self {
        Self {
            policy,
            in_flight: 0,
            last_finish: None,
        }
    }

    /// Active wave policy.
    pub const fn policy(&self) -> WavePolicy {
        self.policy
    }

    /// Update the active policy without disturbing the current in-flight count.
    pub fn set_policy(&mut self, policy: WavePolicy) {
        self.policy = policy;
    }

    /// Number of units currently recorded as in-flight.
    pub const fn in_flight(&self) -> usize {
        self.in_flight
    }

    /// Check whether a unit may start at `now` without mutating state.
    pub fn check(&self, now: Instant) -> WaveDecision {
        if self.in_flight >= self.policy.max_in_flight {
            return WaveDecision::Full;
        }
        if let Some(last) = self.last_finish {
            let elapsed = now.saturating_duration_since(last);
            if let Some(remaining) = self.policy.cooldown.checked_sub(elapsed) {
                if !remaining.is_zero() {
                    return WaveDecision::Cooldown(remaining);
                }
            }
        }
        WaveDecision::Admit
    }

    /// Attempt to admit one unit at `now`. Increments [`WaveGate::in_flight`] only on
    /// [`WaveDecision::Admit`].
    pub fn try_admit(&mut self, now: Instant) -> WaveDecision {
        let decision = self.check(now);
        if decision == WaveDecision::Admit {
            self.in_flight += 1;
        }
        decision
    }

    /// Record completion of one in-flight unit at `now`, starting the cooldown window.
    /// Returns `false` if no unit was recorded as in-flight.
    pub fn finish(&mut self, now: Instant) -> bool {
        if self.in_flight == 0 {
            return false;
        }
        self.in_flight -= 1;
        self.last_finish = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_in_flight() {
        assert_eq!(WavePolicy::new(0, Duration::from_millis(4)), None);
        let p = WavePolicy::new(2, Duration::from_millis(4)).expect("valid policy");
        assert_eq!(p.max_in_flight(), 2);
        assert_eq!(p.cooldown(), Duration::from_millis(4));
    }

    #[test]
    fn admits_up_to_cap_then_enforces_cooldown() {
        let t0 = Instant::now();
        let mut gate = WaveGate::new(WavePolicy::model_friendly());

        assert_eq!(gate.try_admit(t0), WaveDecision::Admit);
        assert_eq!(gate.try_admit(t0), WaveDecision::Admit);
        assert_eq!(gate.in_flight(), 2);
        assert_eq!(gate.try_admit(t0), WaveDecision::Full);

        let t1 = t0 + Duration::from_millis(1);
        assert!(gate.finish(t1));
        assert_eq!(gate.in_flight(), 1);
        assert_eq!(
            gate.try_admit(t1 + Duration::from_millis(1)),
            WaveDecision::Cooldown(Duration::from_millis(3))
        );
        assert_eq!(gate.in_flight(), 1);

        assert_eq!(
            gate.try_admit(t1 + Duration::from_millis(4)),
            WaveDecision::Admit
        );
        assert_eq!(gate.in_flight(), 2);
    }

    #[test]
    fn policy_tightening_preserves_in_flight_until_drained() {
        let t0 = Instant::now();
        let mut gate = WaveGate::new(WavePolicy::model_friendly());
        assert_eq!(gate.try_admit(t0), WaveDecision::Admit);
        assert_eq!(gate.try_admit(t0), WaveDecision::Admit);

        gate.set_policy(WavePolicy::conservative());
        assert_eq!(gate.check(t0), WaveDecision::Full);
        assert!(gate.finish(t0 + Duration::from_millis(2)));
        assert_eq!(gate.in_flight(), 1);
        assert_eq!(
            gate.check(t0 + Duration::from_millis(10)),
            WaveDecision::Full
        );

        assert!(gate.finish(t0 + Duration::from_millis(10)));
        assert_eq!(gate.in_flight(), 0);
        assert_eq!(
            gate.check(t0 + Duration::from_millis(12)),
            WaveDecision::Cooldown(Duration::from_millis(2))
        );
        assert_eq!(
            gate.try_admit(t0 + Duration::from_millis(14)),
            WaveDecision::Admit
        );
        assert!(!gate.finish(t0 + Duration::from_millis(20)) || gate.in_flight() == 0);
        assert!(!gate.finish(t0 + Duration::from_millis(21)));
    }
}
