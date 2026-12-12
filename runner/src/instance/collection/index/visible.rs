//! Half-open visible row ranges and quiet travel bounds over [`SizeIndex`].
use super::*;

impl SizeIndex {
    /// Half-open `[start, end)` range of data rows intersecting the viewport at
    /// `offset` of size `viewport`, in content coordinates (before fixed lead).
    /// Any empty intersection normalizes to `(0, 0)`.
    pub(crate) fn visible_range(
        &self,
        offset: f64,
        viewport: f64,
    ) -> Result<(usize, usize), IndexError> {
        if !offset.is_finite() {
            return Err(IndexError::InvalidGeometry);
        }
        valid_geometry(viewport)?;
        if self.rows.is_empty() || viewport <= 0.0 {
            return Ok((0, 0));
        }
        let top = offset.max(-self.leading).min(self.max_offset(viewport));
        let bottom = top + viewport;
        let vis_start = (top - self.fixed[0]).max(0.0);
        let vis_end = (bottom - self.fixed[0]).max(0.0).min(self.data_extent());
        if vis_start >= vis_end {
            return Ok((0, 0));
        }
        let Some(mut first) = self.tree.find(vis_start, false) else {
            return Ok((0, 0));
        };
        let mut last = self.tree.find(vis_end, true).map_or(self.len(), |i| i + 1);
        if self.gap > 0.0 {
            while first < last {
                let body = (self.rows[first].height - self.gap).max(0.0);
                if body > 0.0 && self.tree.prefix(first) + body > vis_start {
                    break;
                }
                first += 1;
            }
            while last > first && (self.rows[last - 1].height - self.gap).max(0.0) == 0.0 {
                last -= 1;
            }
        }
        if first >= last {
            Ok((0, 0))
        } else {
            Ok((first, last))
        }
    }

    /// Quiet offset interval `([lo, hi], mask)` within which `visible_range`
    /// stays `(start, end)` for a port of `viewport` with no fixed lead/trail.
    /// Bit 0 of `mask` is strict lower (`>`), bit 1 strict upper (`<`).
    pub(crate) fn visible_range_quiet_band(
        &self,
        (start, end): (usize, usize),
        viewport: f64,
    ) -> Option<([f64; 2], u8)> {
        if start >= end || end > self.len() || viewport <= 0.0 || self.fixed != [0.0, 0.0] {
            return None;
        }
        let body = |i: usize| (self.rows[i].height - self.gap).max(0.0);
        let start_pos = self.tree.prefix(start);
        let start_body = body(start);
        let last_pos = self.tree.prefix(end - 1);
        if start_body <= 0.0 || body(end - 1) <= 0.0 {
            return None;
        }
        let mut lo = last_pos - viewport;
        let mut lo_strict = true;
        if start > 0 {
            let prev_end = if self.gap == 0.0 {
                (start_pos > 0.0).then_some(start_pos)
            } else {
                let prev_body = body(start - 1);
                if prev_body <= 0.0 {
                    return None;
                }
                Some(self.tree.prefix(start - 1) + prev_body)
            };
            if let Some(prev_end) = prev_end {
                if prev_end > lo {
                    lo = prev_end;
                    lo_strict = false;
                }
            }
        }
        let mut hi = start_pos + start_body;
        let mut hi_strict = true;
        if end < self.len() {
            let next_pos = self.tree.prefix(end);
            let next_start = if self.gap == 0.0 {
                (next_pos < self.data_extent()).then_some(next_pos)
            } else {
                if body(end) <= 0.0 {
                    return None;
                }
                Some(next_pos)
            };
            if let Some(next_start) = next_start {
                let bound = next_start - viewport;
                if bound < hi {
                    hi = bound;
                    hi_strict = false;
                }
            }
        }
        if !lo.is_finite() || !hi.is_finite() || lo > hi {
            return None;
        }
        let mask = u8::from(lo_strict) | (u8::from(hi_strict) << 1);
        Some(([lo, hi], mask))
    }
}
