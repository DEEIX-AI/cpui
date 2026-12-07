//! Prefix-sum height cache for variable-height virtual lists.
//!
//! Stores measured row heights alongside a 1-indexed Fenwick tree (binary indexed tree) of
//! height deltas from the estimated row height. Unmeasured rows take the estimate with delta 0,
//! so prefix offsets, total extent, binary-lifted row lookup and measured-height updates all run
//! in O(log N) with zero allocations on steady frames.

use std::ops::Range;

use crate::id::Id;

/// One variable-height list built during the current layout pass, whose built rows will be
/// measured after layout finishes.
pub(crate) struct VariableListPass {
    pub(crate) id: Id,
    pub(crate) list_node: u32,
    pub(crate) first: usize,
    /// Range in `Context::variable_list_rows` holding the node index of each built row.
    pub(crate) rows: Range<usize>,
    /// Row requested via `Ui::scroll_to_row` on this pass, if any.
    pub(crate) scrolled_to: Option<usize>,
    /// Scroll offset used while laying out this pass.
    pub(crate) offset: f32,
}

/// Measured row heights and O(log N) prefix sums for one variable-height virtual list.
#[derive(Debug, Default)]
pub(crate) struct VariableHeights {
    count: usize,
    estimate: f32,
    /// Last laid-out viewport inner width; when it changes, wrapped rows re-measure.
    width: f32,
    /// `0.0` while unmeasured, otherwise the measured logical height (`>= 1.0`).
    measured: Vec<f32>,
    /// 1-indexed Fenwick tree of `height(i) - estimate` in `f64` so large sums stay exact.
    bit: Vec<f64>,
    /// Frame number when last seen, for cleanup alongside `Context::scroll`.
    pub(crate) seen: u64,
}

impl VariableHeights {
    /// Syncs the cache to `count` rows and `estimate` logical pixels per unmeasured row.
    pub(crate) fn sync(&mut self, count: usize, estimate: f32, frame: u64) {
        self.seen = frame;
        let estimate = estimate.max(1.0);
        let estimate_changed = (self.estimate - estimate).abs() > 0.01;
        if estimate_changed {
            self.estimate = estimate;
        }
        if count == self.count && !estimate_changed {
            return;
        }
        let old = self.count;
        self.count = count;
        if estimate_changed || count < old {
            self.measured.resize(count, 0.0);
            self.rebuild_bit();
        } else {
            // Appending unmeasured rows (delta = 0). Extend the Fenwick tree cleanly.
            self.measured.resize(count, 0.0);
            if count - old > old.max(64) {
                self.rebuild_bit();
            } else {
                self.bit.resize(count + 1, 0.0);
                for i in (old + 1)..=count {
                    let span = lowbit(i);
                    let start = i - span;
                    // Sum of existing deltas in `start..(i - 1)`, since delta[i - 1] == 0.
                    let sum = if span == 1 {
                        0.0
                    } else {
                        self.prefix_delta(i - 1) - self.prefix_delta(start)
                    };
                    self.bit[i] = sum;
                }
            }
        }
    }

    /// Resets cached heights if the list's inner width changed (wrapped text changes height).
    /// Returns whether heights were invalidated.
    pub(crate) fn set_width(&mut self, width: f32) -> bool {
        if width <= 0.0 {
            return false;
        }
        if self.width > 0.0 && (self.width - width).abs() > 0.5 {
            self.width = width;
            self.measured.fill(0.0);
            self.bit.fill(0.0);
            return true;
        }
        self.width = width;
        false
    }

    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// Whether row `index` already has a measured height.
    pub(crate) fn is_measured(&self, index: usize) -> bool {
        self.measured.get(index).is_some_and(|&h| h > 0.0)
    }

    /// Logical height of row `index` (measured if known, else the estimate).
    #[inline]
    pub(crate) fn height(&self, index: usize) -> f32 {
        match self.measured.get(index).copied() {
            Some(h) if h > 0.0 => h,
            _ => self.estimate,
        }
    }

    /// Y offset of the top of row `index` (`0..=count`), in logical pixels.
    pub(crate) fn offset_of(&self, index: usize) -> f32 {
        let index = index.min(self.count);
        let sum = index as f64 * f64::from(self.estimate) + self.prefix_delta(index);
        sum.max(0.0) as f32
    }

    /// Total logical height of all rows.
    pub(crate) fn total_height(&self) -> f32 {
        self.offset_of(self.count)
    }

    /// First row whose bottom edge is strictly greater than `y`, or `count` if `y >= total`.
    /// Uses O(log N) binary lifting over the Fenwick tree.
    pub(crate) fn row_at(&self, y: f32) -> usize {
        if self.count == 0 || y <= 0.0 {
            return 0;
        }
        let target = f64::from(y);
        let est = f64::from(self.estimate);
        let mut pos = 0usize;
        let mut acc = 0.0f64;
        let mut step = 1usize << (usize::BITS - 1 - self.count.leading_zeros());
        while step > 0 {
            let next = pos + step;
            if next <= self.count {
                let block = step as f64 * est + self.bit[next];
                if acc + block <= target {
                    acc += block;
                    pos = next;
                }
            }
            step >>= 1;
        }
        pos.min(self.count)
    }

    /// Records the laid-out height of row `index`. Returns the height delta (`new - old`) if the
    /// height changed beyond layout rounding noise, or `0.0` when unchanged.
    pub(crate) fn record(&mut self, index: usize, height: f32) -> f32 {
        if index >= self.count {
            return 0.0;
        }
        let height = height.max(1.0);
        let prev_measured = self.measured[index];
        let old = if prev_measured > 0.0 {
            prev_measured
        } else {
            self.estimate
        };
        let delta = height - old;
        if prev_measured > 0.0 && delta.abs() <= 0.25 {
            return 0.0;
        }
        self.measured[index] = height;
        if delta.abs() > 1e-4 {
            self.add_delta(index, f64::from(delta));
            delta
        } else {
            0.0
        }
    }

    fn prefix_delta(&self, count: usize) -> f64 {
        let mut sum = 0.0f64;
        let mut i = count.min(self.count);
        while i > 0 {
            sum += self.bit[i];
            i -= lowbit(i);
        }
        sum
    }

    fn add_delta(&mut self, index: usize, delta: f64) {
        let mut i = index + 1;
        while i <= self.count {
            self.bit[i] += delta;
            i += lowbit(i);
        }
    }

    fn rebuild_bit(&mut self) {
        self.bit.clear();
        self.bit.resize(self.count + 1, 0.0);
        let est = f64::from(self.estimate);
        for (idx, &h) in self.measured.iter().enumerate() {
            if h > 0.0 {
                self.bit[idx + 1] = f64::from(h) - est;
            }
        }
        for i in 1..=self.count {
            let parent = i + lowbit(i);
            if parent <= self.count {
                self.bit[parent] += self.bit[i];
            }
        }
    }
}

#[inline]
fn lowbit(i: usize) -> usize {
    i & i.wrapping_neg()
}

#[cfg(test)]
mod tests {
    use super::VariableHeights;

    #[test]
    fn fenwick_offsets_and_binary_lifting_match_linear_sums() {
        let mut vh = VariableHeights::default();
        vh.sync(20, 30.0, 1);
        assert_eq!(vh.total_height(), 600.0);
        assert_eq!(vh.row_at(0.0), 0);
        assert_eq!(vh.row_at(29.9), 0);
        assert_eq!(vh.row_at(30.0), 1);

        let custom = [(0, 12.0), (1, 80.0), (5, 110.0), (12, 18.0), (19, 64.0)];
        for (i, h) in custom {
            vh.record(i, h);
        }

        let mut expected = 0.0f32;
        for i in 0..20 {
            assert!((vh.offset_of(i) - expected).abs() < 1e-3, "row {i}");
            assert_eq!(vh.row_at(expected), i, "row_at start of {i}");
            assert_eq!(
                vh.row_at(expected + vh.height(i) * 0.5),
                i,
                "row_at middle of {i}"
            );
            expected += vh.height(i);
        }
        assert!((vh.total_height() - expected).abs() < 1e-3);
        assert_eq!(vh.row_at(expected + 10.0), 20);
    }

    #[test]
    fn growing_shrinking_and_width_reset_stay_consistent() {
        let mut vh = VariableHeights::default();
        vh.sync(10, 40.0, 1);
        vh.record(3, 100.0);
        vh.record(7, 20.0);
        assert_eq!(vh.total_height(), 400.0 + 60.0 - 20.0);

        // Grow incrementally (streaming append).
        vh.sync(15, 40.0, 2);
        assert_eq!(vh.total_height(), 600.0 + 60.0 - 20.0);
        assert_eq!(vh.offset_of(8), 320.0 + 60.0 - 20.0);

        // Shrink drops heights past the end.
        vh.sync(5, 40.0, 3);
        assert_eq!(vh.total_height(), 200.0 + 60.0);

        // Width change clears measured heights so wrapped rows re-measure.
        assert!(!vh.set_width(300.0));
        assert!(vh.set_width(240.0));
        assert!(!vh.is_measured(3));
        assert_eq!(vh.total_height(), 200.0);
    }

    #[test]
    fn large_list_lookup_is_accurate() {
        let mut vh = VariableHeights::default();
        vh.sync(100_000, 32.0, 1);
        vh.record(0, 100.0);
        vh.record(50_000, 200.0);
        vh.record(99_999, 64.0);
        let expected_50k = 50_000.0 * 32.0 + (100.0 - 32.0);
        assert!((vh.offset_of(50_000) - expected_50k).abs() < 1e-2);
        assert_eq!(vh.row_at(expected_50k + 100.0), 50_000);
        assert_eq!(vh.row_at(expected_50k + 200.0), 50_001);
    }
}
