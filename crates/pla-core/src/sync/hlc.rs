//! Hybrid logical clock (Kulkarni et al. 2014; spec §9.3 "saat kayması"): wall-clock milliseconds,
//! a counter for events within the same millisecond, and the device id to break the last tie, so
//! every device orders every pair of events the same way even when their clocks disagree.

use std::cmp::Ordering;

/// How far a remote clock may pull this one ahead of its own wall clock. A device whose clock is
/// set years ahead must not drag every other device into the future; its entries still apply.
pub const MAX_FORWARD_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hlc {
    pub wall_ms: u64,
    pub counter: u32,
    pub device: String,
}

impl Ord for Hlc {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.wall_ms, self.counter, &self.device).cmp(&(other.wall_ms, other.counter, &other.device))
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hlc {
    /// Fixed-width text whose byte order is the clock's order (wall time below year 2286 fits 16
    /// digits), so SQLite can compare stored clocks as text.
    pub fn encode(&self) -> String {
        format!("{:016}-{:08x}-{}", self.wall_ms, self.counter, self.device)
    }

    pub fn decode(s: &str) -> Option<Hlc> {
        let (wall, rest) = s.split_once('-')?;
        let (counter, device) = rest.split_once('-')?;
        if wall.len() != 16 || counter.len() != 8 || device.is_empty() || !wall.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if !device.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        Some(Hlc { wall_ms: wall.parse().ok()?, counter: u32::from_str_radix(counter, 16).ok()?, device: device.to_owned() })
    }
}

/// This device's clock: the last time it handed out or saw.
#[derive(Debug, Clone)]
pub struct Clock {
    device: String,
    wall_ms: u64,
    counter: u32,
}

impl Clock {
    /// `last` is the clock kept from the previous run (`sync_state.hlc`), if any.
    pub fn new(device: &str, last: Option<&Hlc>) -> Self {
        Self { device: device.to_owned(), wall_ms: last.map_or(0, |h| h.wall_ms), counter: last.map_or(0, |h| h.counter) }
    }

    /// The time of a new local event: later than everything this clock handed out or saw.
    pub fn tick(&mut self, now_ms: u64) -> Hlc {
        if now_ms > self.wall_ms {
            self.wall_ms = now_ms;
            self.counter = 0;
        } else {
            self.counter += 1;
        }
        self.current()
    }

    /// A remote event was seen: later local events must order after it.
    pub fn observe(&mut self, remote: &Hlc, now_ms: u64) {
        let limit = now_ms.saturating_add(MAX_FORWARD_MS);
        let (remote_wall, remote_counter) = if remote.wall_ms > limit { (limit, 0) } else { (remote.wall_ms, remote.counter) };
        match remote_wall.cmp(&self.wall_ms) {
            Ordering::Greater => {
                self.wall_ms = remote_wall;
                self.counter = remote_counter;
            }
            Ordering::Equal => self.counter = self.counter.max(remote_counter),
            Ordering::Less => {}
        }
    }

    /// The last clock value, to store between runs.
    pub fn current(&self) -> Hlc {
        Hlc { wall_ms: self.wall_ms, counter: self.counter, device: self.device.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn hlc(wall_ms: u64, counter: u32, device: &str) -> Hlc {
        Hlc { wall_ms, counter, device: device.to_owned() }
    }

    #[test]
    fn tick_is_monotonic_when_wall_clock_goes_back() {
        let mut c = Clock::new(A, None);
        let first = c.tick(1000);
        let second = c.tick(900);
        assert!(second > first);
        assert_eq!(second, hlc(1000, 1, A));
    }

    #[test]
    fn tick_resets_counter_when_wall_advances() {
        let mut c = Clock::new(A, None);
        c.tick(1000);
        c.tick(1000);
        assert_eq!(c.tick(2000), hlc(2000, 0, A));
    }

    #[test]
    fn observe_moves_past_remote() {
        let mut c = Clock::new(A, None);
        let remote = hlc(5000, 3, B);
        c.observe(&remote, 1000);
        let next = c.tick(1000);
        assert!(next > remote, "{next:?} after {remote:?}");
        assert_eq!(next, hlc(5000, 4, A));
    }

    #[test]
    fn observe_of_an_older_clock_changes_nothing() {
        let mut c = Clock::new(A, None);
        c.tick(9000);
        c.observe(&hlc(5000, 7, B), 9000);
        assert_eq!(c.tick(9000), hlc(9000, 1, A));
    }

    #[test]
    fn a_clock_far_in_the_future_pulls_only_a_day_ahead() {
        let mut c = Clock::new(A, None);
        c.observe(&hlc(u64::MAX / 2, 5, B), 1000);
        assert_eq!(c.tick(1000).wall_ms, 1000 + MAX_FORWARD_MS);
    }

    #[test]
    fn a_stored_clock_resumes() {
        let mut c = Clock::new(A, Some(&hlc(7000, 2, A)));
        assert_eq!(c.tick(5000), hlc(7000, 3, A));
    }

    #[test]
    fn equal_wall_and_counter_order_by_device() {
        assert!(hlc(1, 1, A) < hlc(1, 1, B));
        assert!(hlc(1, 1, A).encode() < hlc(1, 1, B).encode());
    }

    #[test]
    fn encode_order_matches_ord() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..1000 {
            let x = hlc(next() % 4_000_000_000_000, (next() % 5) as u32, if next() % 2 == 0 { A } else { B });
            let y = hlc(next() % 4_000_000_000_000, (next() % 5) as u32, if next() % 2 == 0 { A } else { B });
            assert_eq!(x.cmp(&y), x.encode().cmp(&y.encode()), "{x:?} {y:?}");
            assert_eq!(Hlc::decode(&x.encode()), Some(x));
        }
    }

    #[test]
    fn decode_rejects_garbage() {
        for bad in [
            "",
            "x",
            "0000000000001000-00000001-",
            "1000-00000001-aa",
            "0000000000001000-0000001-aa",
            "000000000000100x-00000001-aa",
            "0000000000001000-00000001-a/b",
        ] {
            assert_eq!(Hlc::decode(bad), None, "{bad}");
        }
    }
}
