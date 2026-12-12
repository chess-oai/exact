use super::policy::PanSet;
use std::ops::Sub;

/// A tie is vertical for scroll arbitration and meets neither strict candidate axis.
#[derive(Clone, Copy)]
pub(in crate::presenter) struct Crossing {
    pub sideways: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub tie: bool,
    pub signs: (i8, i8),
    vertical: bool,
}

#[derive(Clone, Copy)]
pub(in crate::presenter) enum Slop {
    Local,
    Reader(Option<Crossing>),
    ReaderUnowned,
    ReaderDisarm,
}

impl Slop {
    // The reader sends one physical direction, with bit 4 marking a tie or unordered axes.
    // Zero marks an ordinary sample. Bit 5 reports an unowned crossing; bit 6 reports a
    // scroller-owned lift crossing that disarms plain presses without starting a gesture.
    pub(in crate::presenter) fn from_reader(word: i32) -> Self {
        if word == 32 {
            return Self::ReaderUnowned;
        }
        if word == 64 {
            return Self::ReaderDisarm;
        }
        let tie = word & 16 != 0;
        let (sideways, signs) = match word & !16 {
            0 => return Self::Reader(None),
            1 => (true, (1, 0)),
            2 => (true, (-1, 0)),
            4 => (false, (0, 1)),
            8 => (false, (0, -1)),
            12 => (false, (0, 0)), // An unordered sample can still keep a vertical claim.
            _ => {
                debug_assert!(false, "invalid reader crossing {word}");
                return Self::Reader(None);
            }
        };
        Self::Reader(Some(Crossing {
            sideways,
            tie,
            signs,
            vertical: !sideways && !tie && signs.1 != 0,
        }))
    }

    pub(in crate::presenter) fn at<T>(
        self,
        origin: (T, T),
        point: (T, T),
        slop: f64,
    ) -> Option<Crossing>
    where
        T: Copy + Into<f64> + Sub<Output = T>,
    {
        match self {
            Self::Local => Crossing::of(origin, &[point], slop).map(|(_, crossing)| crossing),
            Self::Reader(crossing) => crossing,
            Self::ReaderUnowned | Self::ReaderDisarm => None,
        }
    }
}

impl Crossing {
    /// The first sample strictly past slop, with any history preceding the current sample.
    pub(in crate::presenter) fn of<T>(
        origin: (T, T),
        samples: &[(T, T)],
        slop: f64,
    ) -> Option<(usize, Self)>
    where
        T: Copy + Into<f64> + Sub<Output = T>,
    {
        debug_assert!(slop.is_finite() && slop >= 0. && !samples.is_empty());
        let sign = |d: f64| i8::from(d > 0.) - i8::from(d < 0.);
        for (index, &(x, y)) in samples.iter().enumerate() {
            // Subtract in the caller's coordinate precision before comparing with slop.
            let (dx, dy) = ((x - origin.0).into(), (y - origin.1).into());
            let (ax, ay) = (dx.abs(), dy.abs());
            if ax > slop || ay > slop {
                let crossing = Self {
                    sideways: ax > ay,
                    tie: ax == ay,
                    signs: (sign(dx), sign(dy)),
                    vertical: ay > ax,
                };
                return Some((index, crossing));
            }
        }
        None
    }

    pub(in crate::presenter) fn vertical(self) -> bool {
        self.vertical
    }

    /// Physical scroll direction along the leading axis (Pointer Events Level 4).
    pub(in crate::presenter) fn direction(self) -> PanSet {
        PanSet::from_delta(self.sideways, self.signs.0.into(), self.signs.1.into())
    }
}
