use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[allow(dead_code)]
pub const MAX_FAULTS_IN_WINDOW: usize = 2;
#[allow(dead_code)]
pub const FAULT_WINDOW: Duration = Duration::from_secs(60);

/// Tracks `audiodg.exe` faults in a 60-second sliding window.
/// Triggers automatic `FxProperties` rollback on 2 faults within 60 seconds.
#[allow(dead_code)]
pub struct AudiodgWatchdog {
    faults: VecDeque<Instant>,
}

impl Default for AudiodgWatchdog {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl AudiodgWatchdog {
    pub fn new() -> Self {
        Self {
            faults: VecDeque::new(),
        }
    }

    pub fn record_fault(&mut self, now: Instant) -> bool {
        while let Some(&front) = self.faults.front() {
            if now.duration_since(front) > FAULT_WINDOW {
                self.faults.pop_front();
            } else {
                break;
            }
        }
        self.faults.push_back(now);
        self.faults.len() >= MAX_FAULTS_IN_WINDOW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_triggers_on_two_faults_within_60s() {
        let mut wd = AudiodgWatchdog::new();
        let t0 = Instant::now();
        assert!(!wd.record_fault(t0));
        assert!(wd.record_fault(t0 + Duration::from_secs(10)));
    }
}
