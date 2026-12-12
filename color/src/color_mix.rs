//! `color-mix()` (CSS Color 5 §2): the one evaluator the build's fold and a
//! run-time mix both call, so the same mix is the same colour to the bit
//! (LLP 1121 D7, LLP 1095 D10).

use crate::mix::{hue_arc, Interpolation, MixSpace};
use crate::{Space, Wide};

impl MixSpace {
    /// `w`'s components in this space: as written when `w` is in it (an
    /// `hsl()` colour in `hsl`), else converted.
    pub fn components(self, w: &Wide) -> [f64; 3] {
        if self.own() == w.space {
            return w.c;
        }
        self.from_linear_srgb(w.linear_srgb())
    }

    /// Components in this space as a colour, `hsl` and `hwb` as sRGB. A
    /// relative colour's components stay unclamped, so a fold over it starts
    /// from them (CSS Color 5 §4); the kernel clamps what it shows when it
    /// parses them.
    pub fn colour(self, c: [f64; 3], alpha: f64) -> Wide {
        let c = match self {
            MixSpace::Hsl | MixSpace::Hwb => {
                MixSpace::Srgb.from_linear_srgb(self.to_linear_srgb(c))
            }
            _ => c,
        };
        let c = if matches!(self, MixSpace::Lch | MixSpace::Oklch) {
            [c[0], c[1], c[2].rem_euclid(360.0)]
        } else {
            c
        };
        Wide {
            space: self.result(),
            c,
            alpha: alpha.clamp(0.0, 1.0),
            missing: [false; 4],
        }
    }

    /// The space a mix or a relative colour in this space is written in.
    fn result(self) -> Space {
        match self {
            MixSpace::Hsl | MixSpace::Hwb => Space::Srgb,
            space => space.own(),
        }
    }
}

/// `color-mix(<method>, <colour> [<percentage>], …)` (CSS Color 5 §2): each
/// colour with its percentage, `None` where omitted. The percentages are
/// normalised (an omitted one takes an equal share of what is left, a sum
/// over 100% scales down, a sum under it is an alpha multiplier, 0%
/// throughout an equal mix at alpha 0) and the colours interpolated
/// premultiplied in the method's space from their exact components, one
/// after another. The result is in that space even in sRGB.
///
/// `None` for what CSS refuses: no colour, or a percentage outside 0–100%;
/// for a colour with a missing component (`none`), which is not mixed yet;
/// and for components past f64's range (`color(srgb 1e308 0 0)` and its
/// negative), whose mix has no value.
pub fn color_mix(how: Interpolation, colours: &[(Wide, Option<f64>)]) -> Option<Wide> {
    let valid = |&(w, p): &(Wide, Option<f64>)| {
        w.missing == [false; 4] && p.is_none_or(|p| (0.0..=100.0).contains(&p))
    };
    if colours.is_empty() || !colours.iter().all(valid) {
        return None;
    }
    let given: Vec<Option<f64>> = colours.iter().map(|&(_, p)| p).collect();
    let (weights, multiplier) = normalise(&given);
    // One colour after another: the running mix toward the next, by its
    // share of the weight so far (CSS Color 5's n-ary mix). Exact in a
    // rectangular space; in a polar one each step takes its own shorter or
    // longer hue, which can differ a little from one n-way average.
    let mut acc = end(&colours[0].0, how.space);
    let mut total = weights[0];
    for ((w, _), &weight) in colours.iter().zip(&weights).skip(1) {
        total += weight;
        // All 0% so far: an even step, as CSS Color 5 mixes them.
        let t = if total > 0.0 { weight / total } else { 0.5 };
        acc = step(acc, end(w, how.space), t, how);
    }
    let mixed = how.space.colour(acc.c, acc.alpha * multiplier);
    debug_assert!((0.0..=1.0).contains(&mixed.alpha));
    mixed.c.iter().all(|v| v.is_finite()).then_some(mixed)
}

/// CSS Color 5's percentage normalisation: the weights, summing to 1 (all
/// 0 when every percentage is), and the alpha multiplier.
fn normalise(given: &[Option<f64>]) -> (Vec<f64>, f64) {
    let specified: f64 = given.iter().flatten().sum();
    let omitted = given.iter().filter(|p| p.is_none()).count();
    let share = if omitted > 0 {
        (100.0 - specified).max(0.0) / omitted as f64
    } else {
        0.0
    };
    let all: Vec<f64> = given.iter().map(|p| p.unwrap_or(share)).collect();
    let sum: f64 = all.iter().sum();
    if sum <= 0.0 {
        return (all, 0.0);
    }
    (
        all.iter().map(|w| w / sum).collect(),
        (sum / 100.0).min(1.0),
    )
}

/// A colour at one end of an interpolation in a space: its components, its
/// alpha, whether its hue is powerless (an achromatic colour's), and whether
/// its components are as written rather than converted.
#[derive(Clone, Copy)]
struct End {
    c: [f64; 3],
    alpha: f64,
    gray: bool,
    written: bool,
}

fn end(w: &Wide, space: MixSpace) -> End {
    let c = space.components(w);
    // A written hue acts as normal even on a gray (CSS Color 4 §4.4.1): only
    // the hue a conversion gives an achromatic colour is powerless.
    let written = space.own() == w.space;
    let gray = !written
        && match space {
            MixSpace::Hsl | MixSpace::Hwb => {
                let rgb = MixSpace::Srgb.components(w);
                rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]) < 1e-6
            }
            MixSpace::Lch | MixSpace::Oklch => c[1].abs() < 1e-6,
            _ => false,
        };
    End {
        c,
        alpha: w.alpha,
        gray,
        written,
    }
}

/// One interpolation between two ends (CSS Color 4 §12): premultiplied in
/// `how`'s space, a powerless hue taking the other's, the hue going round by
/// its method. The result's hue is powerless only where both ends' were, so
/// a running n-ary mix keeps the hue it has.
fn step(mut a: End, mut b: End, t: f64, how: Interpolation) -> End {
    let hue = how.space.is_polar().then(|| how.space.hue_index());
    if let Some(hue) = hue {
        match (a.gray, b.gray) {
            (true, false) => a.c[hue] = b.c[hue],
            (false, true) => b.c[hue] = a.c[hue],
            _ => {}
        }
        // As `mix` goes round, so a transition agrees.
        b.c[hue] = hue_arc(a.c[hue], b.c[hue], how.hue, a.written && b.written);
    }
    let alpha = a.alpha + (b.alpha - a.alpha) * t;
    let c = std::array::from_fn(|i| {
        if hue == Some(i) {
            return (a.c[i] + (b.c[i] - a.c[i]) * t).rem_euclid(360.0);
        }
        let (pa, pb) = (a.c[i] * a.alpha, b.c[i] * b.alpha);
        let v = pa + (pb - pa) * t;
        if alpha > 0.0 {
            v / alpha
        } else {
            v
        }
    });
    End {
        c,
        alpha,
        gray: a.gray && b.gray,
        // A converted end's rounding carries into the mix.
        written: a.written && b.written,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse, Parsed};

    fn wide(text: &str) -> Wide {
        match parse(text) {
            Some(Parsed::Wide(w) | Parsed::Legacy(_, w)) => w,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn how(words: &[&str]) -> Interpolation {
        Interpolation::parse(words).unwrap().0
    }

    fn mixed(method: &[&str], colours: &[(&str, Option<f64>)]) -> Option<Wide> {
        let colours: Vec<_> = colours.iter().map(|&(c, p)| (wide(c), p)).collect();
        color_mix(how(method), &colours)
    }

    // CSS Color 5 §2.1's percentages: an omitted one takes what is left, a
    // sum over 100% scales down, a sum under it is the alpha's multiplier,
    // and 0% throughout is an even mix at alpha 0.
    #[test]
    fn percentages_are_normalised_as_css_says() {
        let srgb = ["in", "srgb"];
        let at = |c: [f64; 3], alpha: f64| Wide::new(Space::Srgb, c, alpha);
        let red_blue = |p, q| mixed(&srgb, &[("red", p), ("blue", q)]).unwrap();
        assert_eq!(red_blue(None, None), at([0.5, 0.0, 0.5], 1.0));
        assert_eq!(red_blue(Some(25.0), None), at([0.25, 0.0, 0.75], 1.0));
        assert_eq!(red_blue(None, Some(25.0)), at([0.75, 0.0, 0.25], 1.0));
        assert_eq!(
            red_blue(Some(150.0 / 2.0), Some(75.0)),
            at([0.5, 0.0, 0.5], 1.0)
        );
        assert_eq!(red_blue(Some(30.0), Some(30.0)), at([0.5, 0.0, 0.5], 0.6));
        assert_eq!(red_blue(Some(0.0), Some(0.0)), at([0.5, 0.0, 0.5], 0.0));
        // Three colours, one after another: an even three-way mix.
        let three = mixed(&srgb, &[("red", None), ("lime", None), ("blue", None)]).unwrap();
        for c in three.c {
            assert!((c - 1.0 / 3.0).abs() < 1e-15, "{three:?}");
        }
    }

    // Premultiplied: a transparent colour lends no hue, only its alpha.
    #[test]
    fn colours_mix_premultiplied_in_the_methods_space() {
        let half = mixed(&["in", "srgb"], &[("red", None), ("transparent", None)]).unwrap();
        assert_eq!(half, Wide::new(Space::Srgb, [1.0, 0.0, 0.0], 0.5));
        let oklab = mixed(&["in", "oklab"], &[("red", None), ("blue", None)]).unwrap();
        assert_eq!(oklab.space, Space::Oklab);
        let hsl = mixed(&["in", "hsl"], &[("red", None), ("lime", None)]).unwrap();
        assert_eq!(hsl.space, Space::Srgb, "hsl and hwb are written as sRGB");
        assert!((hsl.c[0] - 1.0).abs() < 1e-12 && (hsl.c[1] - 1.0).abs() < 1e-12);
        let longer = mixed(
            &["in", "oklch", "longer", "hue"],
            &[("red", None), ("blue", None)],
        )
        .unwrap();
        let shorter = mixed(&["in", "oklch"], &[("red", None), ("blue", None)]).unwrap();
        assert!((0.0..360.0).contains(&longer.c[2]) && longer.c[2] != shorter.c[2]);
    }

    #[test]
    fn what_css_refuses_is_no_colour() {
        let srgb = ["in", "srgb"];
        assert_eq!(color_mix(how(&srgb), &[]), None);
        assert_eq!(mixed(&srgb, &[("red", Some(100.5)), ("blue", None)]), None);
        assert_eq!(mixed(&srgb, &[("red", Some(-1.0)), ("blue", None)]), None);
        assert_eq!(
            mixed(&srgb, &[("red", Some(f64::NAN)), ("blue", None)]),
            None
        );
        assert_eq!(
            mixed(&srgb, &[("rgb(none 0 0)", None), ("blue", None)]),
            None
        );
        // Finite colours whose difference overflows, and one a conversion
        // takes past f64's range.
        let far = [
            ("color(srgb 1e308 0 0)", None),
            ("color(srgb -1e308 0 0)", None),
        ];
        assert_eq!(mixed(&srgb, &far), None);
        assert_eq!(mixed(&["in", "oklab"], &far[..1]), None);
        assert!(mixed(&srgb, &[("red", Some(100.0)), ("blue", Some(0.0))]).is_some());
    }
}
