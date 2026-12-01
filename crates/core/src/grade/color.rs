//! The color math grades are made of: sRGB's transfer function, OKLab, white balance along the
//! black-body line, hues on a color wheel, and the monotone curves tone and curves are drawn with.

/// The display value, 0 to 1, of a linear light level, as sRGB encodes it.
pub(super) fn encode(level: f64) -> f64 {
    if level <= 0.003_130_8 {
        12.92 * level
    } else {
        1.055 * level.powf(1.0 / 2.4) - 0.055
    }
}

/// The linear light level of a display value, 0 to 1, as sRGB decodes it.
pub(super) fn decode(value: f64) -> f64 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// How bright a color looks, by Rec. 709's weights: of linear light, its luminance, and of
/// display values, its luma.
pub(super) fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// 0 below `from`, 1 above `to`, and a smooth S between.
pub(super) fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 1, 0 or −1 as `x` is positive, zero or negative. Unlike `f64::signum`, 0 for zero, as the
/// spline needs.
fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// A linear sRGB color in OKLab: its lightness, then its green to red and blue to yellow
/// components.
pub(super) fn oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

/// The linear sRGB color of an OKLab one. Colors outside sRGB come out below 0 or above 1.
pub(super) fn linear_from_oklab([lightness, a, b]: [f64; 3]) -> [f64; 3] {
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
}

/// The OKLab hue, 0 to 360 degrees, of a color's `a` and `b`.
pub(super) fn hue_of(a: f64, b: f64) -> f64 {
    (b.atan2(a).to_degrees() + 360.0) % 360.0
}

/// The color of a black body at `kelvin`, in linear sRGB with a luminance of 1, by Kim et al.'s
/// fit of the black-body line.
fn planckian(kelvin: f64) -> [f64; 3] {
    let t = kelvin.clamp(1667.0, 25000.0);
    let x = if t <= 4000.0 {
        -0.266_123_9e9 / t.powi(3) - 0.234_358_9e6 / t.powi(2) + 0.877_695_6e3 / t + 0.179_910
    } else {
        -3.025_846_9e9 / t.powi(3) + 2.107_037_9e6 / t.powi(2) + 0.222_634_7e3 / t + 0.240_390
    };
    let y = if t <= 2222.0 {
        -1.106_381_4 * x.powi(3) - 1.348_110_20 * x.powi(2) + 2.185_558_32 * x - 0.202_196_83
    } else if t <= 4000.0 {
        -0.954_947_6 * x.powi(3) - 1.374_185_93 * x.powi(2) + 2.091_370_15 * x - 0.167_488_67
    } else {
        3.081_758 * x.powi(3) - 5.873_386_7 * x.powi(2) + 3.751_129_97 * x - 0.370_014_83
    };
    let big_x = x / y;
    let big_z = (1.0 - x - y) / y;
    [
        3.240_454_2 * big_x - 1.537_138_5 - 0.498_531_4 * big_z,
        -0.969_266 * big_x + 1.876_010_8 + 0.041_556 * big_z,
        0.055_643_4 * big_x - 0.204_025_9 + 1.057_225_2 * big_z,
    ]
}

/// The channel gains, for linear light, that move white along the black-body line, 80 mired per
/// unit of `temperature` from 6500 K, warmer for positive, and toward magenta for a positive
/// `tint`, keeping grey's brightness.
pub(super) fn white_balance(temperature: f64, tint: f64) -> [f64; 3] {
    let reference = 6500.0;
    let kelvin = 1e6 / (1e6 / reference + 80.0 * temperature);
    let from = planckian(reference);
    let to = planckian(kelvin);
    let gains = [
        to[0] / from[0],
        (to[1] / from[1]) * 2_f64.powf(-0.3 * tint),
        to[2] / from[2],
    ];
    let y = luminance(gains);
    gains.map(|gain| gain / y)
}

/// The display color at full saturation of a hue on a color wheel: 0 red, 120 green, 240 blue.
pub(super) fn hsv(hue: f64) -> [f64; 3] {
    let h = (((hue % 360.0) + 360.0) % 360.0) / 60.0;
    let x = 1.0 - ((h % 2.0) - 1.0).abs();
    let sectors = [
        [1.0, x, 0.0],
        [x, 1.0, 0.0],
        [0.0, 1.0, x],
        [0.0, x, 1.0],
        [x, 0.0, 1.0],
        [1.0, 0.0, x],
    ];
    // In 0 to 5 by the line before; 6 only for a hue a hair under 360.
    sectors[(h.floor() as usize).min(5)]
}

/// The OKLab hue of a hue on a color wheel, at full saturation.
pub(super) fn wheel_hue(hue: f64) -> f64 {
    let [_, a, b] = oklab(hsv(hue).map(decode));
    hue_of(a, b)
}

/// A linear color brought inside 0 to 1 by moving it toward the grey of its luminance, which
/// keeps its hue and lightness and gives up saturation.
pub(super) fn fit(color: [f64; 3]) -> [f64; 3] {
    let y = luminance(color).clamp(0.0, 1.0);
    let lo = color[0].min(color[1]).min(color[2]);
    let hi = color[0].max(color[1]).max(color[2]);
    let mut t = 1.0_f64;
    if lo < 0.0 {
        t = t.min(y / (y - lo));
    }
    if hi > 1.0 {
        t = t.min((1.0 - y) / (hi - y));
    }
    color.map(|channel| y + t * (channel - y))
}

/// A monotone cubic through points of increasing x, by Steffen's method: between two points it
/// never goes above or below both, so a curve through rising points never falls. Left of the
/// first point and right of the last it's flat.
pub(super) struct Spline {
    xs: Vec<f64>,
    ys: Vec<f64>,
    /// The slope at each point.
    slopes: Vec<f64>,
}

impl Spline {
    /// The spline through `points`, which have to be in order of x, with none at the same x,
    /// and at least one.
    pub(super) fn new(points: &[(f64, f64)]) -> Self {
        let xs: Vec<f64> = points.iter().map(|&(x, _)| x).collect();
        let ys: Vec<f64> = points.iter().map(|&(_, y)| y).collect();
        let n = xs.len();
        let h: Vec<f64> = xs.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let s: Vec<f64> = (0..n.saturating_sub(1))
            .map(|i| (ys[i + 1] - ys[i]) / h[i])
            .collect();
        let mut slopes = vec![0.0; n];
        if n == 2 {
            slopes = vec![s[0], s[0]];
        } else if n > 2 {
            for i in 1..n - 1 {
                let p = (s[i - 1] * h[i] + s[i] * h[i - 1]) / (h[i - 1] + h[i]);
                slopes[i] = (sign(s[i - 1]) + sign(s[i]))
                    * s[i - 1].abs().min(s[i].abs()).min(0.5 * p.abs());
            }
            let end = |s0: f64, s1: f64, h0: f64, h1: f64| {
                let p = s0 * (1.0 + h0 / (h0 + h1)) - s1 * (h0 / (h0 + h1));
                if p * s0 <= 0.0 {
                    0.0
                } else if p.abs() > 2.0 * s0.abs() {
                    2.0 * s0
                } else {
                    p
                }
            };
            slopes[0] = end(s[0], s[1], h[0], h[1]);
            slopes[n - 1] = end(s[n - 2], s[n - 3], h[n - 2], h[n - 3]);
        }
        Self { xs, ys, slopes }
    }

    pub(super) fn at(&self, x: f64) -> f64 {
        let (xs, ys, m) = (&self.xs, &self.ys, &self.slopes);
        let last = xs.len() - 1;
        if x <= xs[0] {
            return ys[0];
        }
        if x >= xs[last] {
            return ys[last];
        }
        let mut i = 0;
        while x > xs[i + 1] {
            i += 1;
        }
        let h = xs[i + 1] - xs[i];
        let t = (x - xs[i]) / h;
        let t2 = t * t;
        let t3 = t2 * t;
        (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i]
            + (t3 - 2.0 * t2 + t) * h * m[i]
            + (-2.0 * t3 + 3.0 * t2) * ys[i + 1]
            + (t3 - t2) * h * m[i + 1]
    }
}

/// The cubic Hermite through `y0` and `y1`, with the slopes times the gap `m0` and `m1`, at `t`
/// from 0 to 1.
fn hermite(t: f64, y0: f64, m0: f64, y1: f64, m1: f64) -> f64 {
    let t2 = t * t;
    let t3 = t2 * t;
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0
        + (t3 - 2.0 * t2 + t) * m0
        + (-2.0 * t3 + 3.0 * t2) * y1
        + (t3 - t2) * m1
}

/// Mid-grey, 18%, as displayed: contrast turns around it.
pub(super) fn pivot() -> f64 {
    encode(0.18)
}

/// Contrast `c`, −1 to 1, as an S-curve on display values through black, mid-grey and white,
/// steeper at mid-grey and flatter at the ends for positive `c`, the other way for negative.
pub(super) fn contrast(c: f64, x: f64) -> f64 {
    let pivot = pivot();
    let slope = if c >= 0.0 {
        1.0 + 0.9 * c
    } else {
        1.0 / (1.0 - 0.9 * c)
    };
    let edge = 1.0 / slope;
    if x <= pivot {
        hermite(x / pivot, 0.0, edge * pivot, pivot, slope * pivot)
    } else {
        hermite(
            (x - pivot) / (1.0 - pivot),
            pivot,
            slope * (1.0 - pivot),
            1.0,
            edge * (1.0 - pivot),
        )
    }
}

/// The value of a table of a curve over 0 to 1 at `x`, between its entries.
pub(super) fn sample(table: &[f32], x: f64) -> f64 {
    let at = x.clamp(0.0, 1.0) * (table.len() - 1) as f64;
    let i = (at.floor() as usize).min(table.len() - 2);
    let t = at - i as f64;
    f64::from(table[i]) + (f64::from(table[i + 1]) - f64::from(table[i])) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_undoes_encode() {
        for i in 0..=100 {
            let v = f64::from(i) / 100.0;
            assert!((encode(decode(v)) - v).abs() < 1e-12, "{v}");
        }
        assert!((encode(0.18) - 0.4614).abs() < 1e-4, "mid-grey");
    }

    #[test]
    fn oklab_goes_there_and_back() {
        // Its published matrices, to ten places, are each other's inverse to about 1e-7.
        for color in [
            [0.2, 0.5, 0.9],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
        ] {
            let back = linear_from_oklab(oklab(color));
            for c in 0..3 {
                assert!(
                    (back[c] - color[c]).abs() < 1e-6,
                    "{color:?} came back {back:?}"
                );
            }
        }
        let [lightness, a, b] = oklab([0.18, 0.18, 0.18]);
        assert!(a.abs() < 1e-6 && b.abs() < 1e-6, "grey has no hue");
        assert!((lightness - 0.18_f64.cbrt()).abs() < 1e-3);
    }

    #[test]
    fn white_balance_warms_cools_and_keeps_grey_as_bright() {
        let warm = white_balance(0.3, 0.0);
        assert!(warm[0] > 1.0 && warm[2] < 1.0, "{warm:?}");
        let cool = white_balance(-0.3, 0.0);
        assert!(cool[0] < 1.0 && cool[2] > 1.0, "{cool:?}");
        // Cooler white is blue, not cyan: green drops below blue.
        assert!(cool[1] < cool[2], "{cool:?}");
        let magenta = white_balance(0.0, 0.3);
        assert!(
            magenta[1] < magenta[0] && magenta[1] < magenta[2],
            "{magenta:?}"
        );
        for gains in [warm, cool, magenta] {
            assert!((luminance(gains) - 1.0).abs() < 1e-12);
        }
        let none = white_balance(0.0, 0.0);
        assert!(
            none.iter().all(|gain| (gain - 1.0).abs() < 1e-12),
            "{none:?}"
        );
    }

    #[test]
    fn the_wheel_goes_red_green_blue() {
        assert_eq!(hsv(0.0), [1.0, 0.0, 0.0]);
        assert_eq!(hsv(120.0), [0.0, 1.0, 0.0]);
        assert_eq!(hsv(240.0), [0.0, 0.0, 1.0]);
        assert_eq!(hsv(360.0), [1.0, 0.0, 0.0]);
        assert_eq!(hsv(-60.0), hsv(300.0));
        assert_eq!(hsv(359.9)[0], 1.0);
        // OKLab's hues of the primaries, as the color mixer's bands are centered on.
        assert!((wheel_hue(0.0) - 29.2).abs() < 0.1, "{}", wheel_hue(0.0));
        assert!(
            (wheel_hue(240.0) - 264.1).abs() < 0.1,
            "{}",
            wheel_hue(240.0)
        );
    }

    #[test]
    fn fit_keeps_hue_and_lightness_and_gives_up_saturation() {
        let inside = [0.2, 0.4, 0.6];
        assert_eq!(fit(inside), inside);
        let below = fit([-0.1, 0.3, 0.5]);
        assert!(below.iter().all(|&c| c >= -1e-12), "{below:?}");
        assert!((luminance(below) - luminance([-0.1, 0.3, 0.5])).abs() < 1e-12);
        let above = fit([1.4, 0.9, 0.2]);
        assert!(above.iter().all(|&c| c <= 1.0 + 1e-12), "{above:?}");
        assert!(
            above[0] > above[1] && above[1] > above[2],
            "still orange: {above:?}"
        );
    }

    #[test]
    fn the_spline_goes_through_its_points_and_never_overshoots() {
        let points = [(0.0, 0.0), (0.25, 0.1), (0.5, 0.5), (0.75, 0.9), (1.0, 1.0)];
        let spline = Spline::new(&points);
        for (x, y) in points {
            assert!((spline.at(x) - y).abs() < 1e-12);
        }
        let mut last = spline.at(0.0);
        for i in 1..=1000 {
            let y = spline.at(f64::from(i) / 1000.0);
            assert!(y >= last - 1e-12, "falls at {i}");
            last = y;
        }
        // A step stays flat on either side, rather than ringing.
        let step = Spline::new(&[(0.0, 0.0), (0.4, 0.0), (0.6, 1.0), (1.0, 1.0)]);
        for i in 0..=100 {
            let y = step.at(f64::from(i) / 100.0);
            assert!((-1e-12..=1.0 + 1e-12).contains(&y), "{y} at {i}");
        }
        assert!((Spline::new(&[(0.0, 0.2), (1.0, 0.8)]).at(0.5) - 0.5).abs() < 1e-12);
        assert_eq!(Spline::new(&[(0.5, 0.3)]).at(0.9), 0.3);
    }

    #[test]
    fn contrast_turns_around_mid_grey() {
        let pivot = pivot();
        for c in [-1.0, -0.3, 0.0, 0.5, 1.0] {
            assert!((contrast(c, pivot) - pivot).abs() < 1e-12);
            assert!(contrast(c, 0.0).abs() < 1e-12);
            assert!((contrast(c, 1.0) - 1.0).abs() < 1e-12);
        }
        assert!(contrast(0.5, 0.2) < 0.2 && contrast(0.5, 0.8) > 0.8);
        assert!(contrast(-0.5, 0.2) > 0.2 && contrast(-0.5, 0.8) < 0.8);
        assert!((contrast(0.0, 0.3) - 0.3).abs() < 1e-12);
    }
}
