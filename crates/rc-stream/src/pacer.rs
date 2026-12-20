//! Spreads one frame's datagrams over part of the frame interval instead of
//! sending them in one burst. Bursts overflow shallow router and WiFi queues;
//! spreading them costs at most `spread` of extra delay for the last datagram.

use std::time::Duration;

/// A frame's pacing schedule, generated one batch at a time.
#[derive(Clone, Copy)]
pub struct PlanIter {
    packets: usize,
    batches: usize,
    next: usize,
    step: Duration,
}

impl Iterator for PlanIter {
    type Item = (Duration, usize);

    fn next(&mut self) -> Option<Self::Item> {
        let i = self.next;
        if i == self.batches { return None; }
        self.next += 1;
        // Batch i gets packets [i*n/b, (i+1)*n/b).
        let size = self.next * self.packets / self.batches - i * self.packets / self.batches;
        Some((self.step * i as u32, size))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.batches - self.next;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for PlanIter {}

/// Splits `packets` datagrams into batches sent `gap` apart, finishing within
/// `spread`. Returns (offset from frame start, batch size) pairs; sizes sum to `packets`.
/// `spread` of zero sends everything at once.
pub fn plan(packets: usize, spread: Duration, gap: Duration) -> PlanIter {
    let slots = if gap.is_zero() { 1 } else { (spread.as_nanos() / gap.as_nanos()).saturating_add(1) };
    let batches = slots.min(packets as u128) as usize;
    let step = if batches > 1 { spread / (batches - 1) as u32 } else { Duration::ZERO };
    PlanIter { packets, batches, next: 0, step }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_when_spread_is_zero() {
        assert_eq!(plan(30, Duration::ZERO, Duration::from_millis(1)).collect::<Vec<_>>(), vec![(Duration::ZERO, 30)]);
    }

    #[test]
    fn spreads_evenly() {
        let p = plan(36, Duration::from_millis(8), Duration::from_millis(1)).collect::<Vec<_>>();
        assert_eq!(p.len(), 9);
        assert_eq!(p.iter().map(|b| b.1).sum::<usize>(), 36);
        assert_eq!(p.last().unwrap().0, Duration::from_millis(8));
        assert!(p.iter().all(|b| b.1 == 4));
    }

    #[test]
    fn fewer_packets_than_slots() {
        let p = plan(3, Duration::from_millis(8), Duration::from_millis(1)).collect::<Vec<_>>();
        assert_eq!(p.len(), 3);
        assert_eq!(p.iter().map(|b| b.1).sum::<usize>(), 3);
    }

    #[test]
    fn copying_partial_plan_preserves_offsets_and_uneven_sizes() {
        let gap = Duration::from_millis(1);
        assert_eq!(plan(0, gap, gap).next(), None);
        assert_eq!(plan(8, gap, Duration::ZERO).collect::<Vec<_>>(), [(Duration::ZERO, 8)]);
        let mut p = plan(8, gap * 2, gap);
        assert_eq!(p.next(), Some((Duration::ZERO, 2)));
        let copy = p;
        assert_eq!(copy.len(), 2);
        assert_eq!(copy.collect::<Vec<_>>(), [(gap, 3), (gap * 2, 3)]);
        assert_eq!(p.collect::<Vec<_>>(), [(gap, 3), (gap * 2, 3)]);
    }
}
