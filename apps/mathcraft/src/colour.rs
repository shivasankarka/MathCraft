//! Colour arithmetic for the theme: contrast ratios, and a perceptual space (OKLCH) to make a chosen accent legible.
//!
//! Sources, both public specifications:
//! - Contrast ratio and relative luminance: W3C, WCAG 2.2, success criterion 1.4.3 and the definition of "relative
//!   luminance" (sRGB transfer function with the 0.04045 knee; weights 0.2126, 0.7152, 0.0722).
//! - OKLab/OKLCH: Björn Ottosson, "A perceptual color space for image processing" (2020),
//!   <https://bottosson.github.io/posts/oklab/>. The matrices below were written from memory of that post, so the
//!   tests check them against its stated anchors (white is L=1, a=b=0; sRGB red is L≈0.628, a≈0.225, b≈0.126) and that
//!   a round trip returns the same colour.

use egui::Color32;

fn to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

/// WCAG relative luminance of an opaque colour, 0 (black) to 1 (white).
pub fn luminance(c: Color32) -> f32 {
    0.2126 * to_linear(c.r()) + 0.7152 * to_linear(c.g()) + 0.0722 * to_linear(c.b())
}

/// WCAG contrast ratio of two colours, 1 (identical) to 21 (black on white). Alpha is ignored.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Lightness, chroma and hue (degrees) in OKLCH.
#[derive(Clone, Copy, Debug)]
pub struct Lch {
    pub l: f32,
    pub c: f32,
    pub h: f32,
}

pub fn to_lch(c: Color32) -> Lch {
    let (r, g, b) = (to_linear(c.r()), to_linear(c.g()), to_linear(c.b()));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let big_l = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
    let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    Lch { l: big_l, c: a.hypot(bb), h: bb.atan2(a).to_degrees().rem_euclid(360.0) }
}

/// The colour for an OKLCH triple, with chroma reduced until it fits the sRGB gamut (hue and lightness are kept).
pub fn from_lch(lch: Lch) -> Color32 {
    let mut chroma = lch.c;
    for _ in 0..24 {
        let (rgb, inside) = lch_to_linear(Lch { c: chroma, ..lch });
        if inside {
            return Color32::from_rgb(from_linear(rgb[0]), from_linear(rgb[1]), from_linear(rgb[2]));
        }
        chroma *= 0.9;
    }
    let (rgb, _) = lch_to_linear(Lch { c: 0.0, ..lch });
    Color32::from_rgb(from_linear(rgb[0]), from_linear(rgb[1]), from_linear(rgb[2]))
}

/// Linear sRGB for an OKLCH triple, and whether every channel is inside [0, 1] (with a hair of tolerance).
fn lch_to_linear(lch: Lch) -> ([f32; 3], bool) {
    let (sin, cos) = lch.h.to_radians().sin_cos();
    let (a, b) = (lch.c * cos, lch.c * sin);
    let l = (lch.l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lch.l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lch.l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let rgb = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    let inside = rgb.iter().all(|c| (-0.000_5..=1.000_5).contains(c));
    (rgb, inside)
}

/// `base` moved along lightness, keeping its hue and as much chroma as fits, until it reaches `min_ratio` contrast
/// against `background`. A colour that already does is returned unchanged. The move is towards white on a dark
/// background and towards black on a light one.
pub fn legible_on(base: Color32, background: Color32, min_ratio: f32) -> Color32 {
    if contrast(base, background) >= min_ratio {
        return base;
    }
    let start = to_lch(base);
    let toward = if luminance(background) < 0.5 { 1.0 } else { 0.0 };
    // bisect on the lightness between the colour's own and the extreme
    let (mut lo, mut hi) = (start.l, toward);
    let mut best = from_lch(Lch { l: toward, ..start });
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        let c = from_lch(Lch { l: mid, ..start });
        if contrast(c, background) >= min_ratio {
            best = c;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_matches_the_wcag_anchors() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 1e-4);
        // #767676 on white is the well-known smallest grey that passes 4.5:1
        let grey = Color32::from_rgb(0x76, 0x76, 0x76);
        assert!(contrast(grey, Color32::WHITE) > 4.5 && contrast(Color32::from_rgb(0x77, 0x77, 0x77), Color32::WHITE) < 4.5);
    }

    #[test]
    fn oklch_matches_ottossons_anchors() {
        let white = to_lch(Color32::WHITE);
        assert!((white.l - 1.0).abs() < 0.002 && white.c < 0.002, "{white:?}");
        let red = to_lch(Color32::from_rgb(255, 0, 0));
        assert!((red.l - 0.628).abs() < 0.002, "{red:?}");
        // a = 0.2249, b = 0.1258 gives chroma 0.2577 and hue 29.2 degrees
        assert!((red.c - 0.2577).abs() < 0.002 && (red.h - 29.2).abs() < 0.3, "{red:?}");
    }

    #[test]
    fn round_trip_returns_the_colour() {
        for c in [(20, 104, 225), (255, 150, 70), (84, 150, 255), (10, 10, 10), (200, 200, 200)] {
            let c = Color32::from_rgb(c.0, c.1, c.2);
            let back = from_lch(to_lch(c));
            assert!(back.r().abs_diff(c.r()) <= 1 && back.g().abs_diff(c.g()) <= 1 && back.b().abs_diff(c.b()) <= 1, "{c:?} -> {back:?}");
        }
    }

    #[test]
    fn legible_on_fixes_a_weak_colour_and_keeps_its_hue() {
        let dark_bg = Color32::from_rgb(30, 31, 34);
        let navy = Color32::from_rgb(20, 30, 120);
        assert!(contrast(navy, dark_bg) < 4.5);
        let fixed = legible_on(navy, dark_bg, 4.5);
        assert!(contrast(fixed, dark_bg) >= 4.5, "{fixed:?}");
        assert!((to_lch(fixed).h - to_lch(navy).h).abs() < 8.0, "hue drifted: {:?} vs {:?}", to_lch(fixed), to_lch(navy));
        let light_bg = Color32::WHITE;
        let yellow = Color32::from_rgb(250, 220, 40);
        assert!(contrast(legible_on(yellow, light_bg, 4.5), light_bg) >= 4.5);
        let fine = Color32::from_rgb(20, 104, 225);
        assert_eq!(legible_on(fine, light_bg, 4.5), fine, "a colour that already passes is left alone");
    }
}
