//! When to look for updates (ADR-0047 D8). The caller brings the randomness.

use std::time::Duration;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;

/// The wait from the node's start to its first check: 1 to 10 minutes, so
/// machines that start together don't ask together.
#[must_use]
pub fn first_check(random: u64) -> Duration {
    Duration::from_secs(MINUTE + random % (9 * MINUTE + 1))
}

/// The wait from one check to the next: 24 to 25 hours.
#[must_use]
pub fn next_check(random: u64) -> Duration {
    Duration::from_secs(24 * HOUR + random % (HOUR + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waits_stay_in_their_ranges() {
        for random in [0, 1, 540, 541, 3600, 3601, u64::MAX] {
            let first = first_check(random).as_secs();
            assert!((MINUTE..=10 * MINUTE).contains(&first), "{first}");
            let next = next_check(random).as_secs();
            assert!((24 * HOUR..=25 * HOUR).contains(&next), "{next}");
        }
        assert_ne!(next_check(1), next_check(2));
    }
}
