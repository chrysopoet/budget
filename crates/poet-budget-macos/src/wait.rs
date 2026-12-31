//! Wake on memory pressure changes and recheck the file ledger periodically.
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_memorypressure, dispatch_source_memorypressure_flags_t as Flags,
    DispatchObject, DispatchRetained, DispatchSource,
};
use poet_budget::Wait;

/// Wait for a change without holding a ledger transaction. Each waiter has its own queue.
pub struct MacWait {
    source: DispatchRetained<DispatchSource>,
    changes: Receiver<()>,
}

impl MacWait {
    /// Subscribe before the first admission attempt so a wakeup can remain pending.
    pub fn new() -> Self {
        let (sender, changes) = sync_channel(1);
        let notify = RcBlock::new(move || {
            // One pending notification already causes a fresh decision.
            let _ = sender.try_send(());
        });
        let mask = Flags::DISPATCH_MEMORYPRESSURE_NORMAL.0 | Flags::DISPATCH_MEMORYPRESSURE_WARN.0;
        // SAFETY: the system memory pressure source takes a zero handle, pressure
        // flags and the default global queue. Dispatch copies the block, whose only
        // capture is an owned thread-safe sender, before activation.
        let source = unsafe {
            let kind = &raw const _dispatch_source_type_memorypressure;
            let source = DispatchSource::new(kind.cast_mut(), 0, mask as usize, None);
            source.set_event_handler_with_block(RcBlock::as_ptr(&notify));
            source
        };
        source.activate();
        Self { source, changes }
    }
}

impl Default for MacWait {
    fn default() -> Self {
        Self::new()
    }
}

impl Wait for MacWait {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wait_until(&mut self, deadline: Instant) {
        // A release in another process, including a process exit, need not change pressure.
        let remaining = deadline.saturating_duration_since(self.now());
        let _ = self
            .changes
            .recv_timeout(remaining.min(Duration::from_millis(25)));
    }
}

impl Drop for MacWait {
    fn drop(&mut self) {
        self.source.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pressure_subscription_can_expire_without_a_notification() {
        let mut wait = MacWait::new();
        wait.wait_until(wait.now());
    }
}
