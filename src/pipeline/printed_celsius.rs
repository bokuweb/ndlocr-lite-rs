//! Recover an omitted printed ℃ only when the glyph and both neighboring reads agree.
use super::component_bands::components_in_region;
use super::crop::{BBox, CroppedImage, crop_rgb_u8};
use crate::infer::parseq::RecognizeResult;

const INK: u8 = 160;

pub(crate) fn recover(
    base: &RecognizeResult,
    crop: &CroppedImage,
    mut read: impl FnMut(&CroppedImage) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (w, h) = (crop.width, crop.height);
    if h < 16
        || w.checked_mul(h)?.checked_mul(3)? != crop.data.len()
        || !(0.98..=1.0).contains(&base.mean_confidence)
        || base.text.contains(['℃', '°'])
        || !base.text.bytes().any(|b| b.is_ascii_digit())
    {
        return None;
    }
    let (left, right) = locate(crop)?;
    let mut part = |start, end| {
        let image = crop_rgb_u8(&crop.data, w, h, BBox::new(start, 0, end, h)).ok()?;
        let result = read(&image).ok()?;
        (!result.text.trim().is_empty() && (0.99..=1.0).contains(&result.mean_confidence))
            .then_some(result)
    };
    let prefix = part(0, left)?;
    if !prefix.text.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let tail = base.text.strip_prefix(&prefix.text)?;
    let suffix = part(right, w)?;
    if !matches!(tail.strip_suffix(&suffix.text)?, "" | "C") {
        return None;
    }
    Some(RecognizeResult {
        text: format!("{}℃{}", prefix.text, suffix.text),
        mean_confidence: base
            .mean_confidence
            .min(prefix.mean_confidence)
            .min(suffix.mean_confidence),
    })
}

fn locate(crop: &CroppedImage) -> Option<(usize, usize)> {
    let (w, h) = (crop.width, crop.height);
    let ink = |x: usize, y: usize| {
        let i = (y * w + x) * 3;
        crop.data[i..i + 3]
            .iter()
            .map(|&c| u16::from(c))
            .sum::<u16>()
            < u16::from(INK) * 3
    };
    let occupied = |x| (0..h).any(|y| ink(x, y));
    let mut candidate = None;
    let mut x = 0;
    while x < w {
        if !occupied(x) {
            x += 1;
            continue;
        }
        let start = x;
        while x < w && occupied(x) {
            x += 1;
        }
        if start == 0 || x == w || x - start < h * 3 / 4 || x - start > h * 5 / 4 {
            continue;
        }
        let parts = components_in_region(&crop.data, w, [start, 0, x, h], INK)?;
        let [ring, letter] = parts.as_slice() else {
            continue;
        };
        let [a, t, b, u] = ring.bounds;
        let [l, y, r, z] = letter.bounds;
        let d = b - a;
        if a != start
            || b != l
            || r != x
            || d < h / 4
            || d > h * 2 / 5
            || d.abs_diff(u - t) > 1
            || t > h / 5
            || y <= t
            || y >= u
            || z - y < h * 2 / 3
            || r - l < h / 2
        {
            continue;
        }
        let (cx, cy) = (a + d / 2, t + (u - t) / 2);
        // Require a hollow degree sign above the left shoulder of the C.
        if ink(cx, cy)
            || !(a..cx).any(|i| ink(i, cy))
            || !(cx..b).any(|i| ink(i, cy))
            || !(t..cy).any(|j| ink(cx, j))
            || !(cy..u).any(|j| ink(cx, j))
        {
            continue;
        }
        let mid = y + (z - y) / 2;
        let tip = l + 2 * (r - l) / 3;
        let arm = |j| (tip..r).any(|i| ink(i, j));
        if !(y..mid).any(arm)
            || !(mid..z).any(arm)
            || !(mid - 1..=mid + 1).all(|j| {
                (l..l + (r - l) / 3).any(|i| ink(i, j)) && (l + (r - l) / 3..r).all(|i| !ink(i, j))
            })
        {
            continue;
        }
        if candidate.is_some() {
            return None;
        }
        candidate = Some((start, x));
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CroppedImage {
        let mut data = vec![255; 100 * 24 * 3];
        for y in 1..21 {
            for x in 40..61 {
                let ring = x < 47 && y < 8 && (x == 40 || x == 46 || y == 1 || y == 7);
                let letter = y >= 4
                    && ((x >= 47 && x < 50 && y >= 9) || (x >= 49 && (x < 51 || y < 6 || y >= 19)));
                if ring || letter {
                    let i = (y * 100 + x) * 3;
                    data[i..i + 3].fill(0);
                }
            }
        }
        CroppedImage {
            data,
            width: 100,
            height: 24,
        }
    }

    fn rec(text: &str) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence: 0.999,
        }
    }

    #[test]
    fn both_sides_must_agree_including_digits_and_spaces() {
        let crop = sample();
        let retry = |text: &str, score| {
            let mut parts = ["室温18", "を維持"].into_iter();
            recover(&rec(text), &crop, |img| {
                assert!(matches!(img.width, 40 | 39));
                let mut result = rec(parts.next().unwrap());
                result.mean_confidence = score;
                Ok(result)
            })
        };
        for text in ["室温18を維持", "室温18Cを維持"] {
            assert_eq!(retry(text, 0.998).unwrap().text, "室温18℃を維持");
        }
        for text in [
            "室温18℃を維持",
            "室温18°Cを維持",
            "室温19を維持",
            "室温18 を維持",
            "室温18Fを維持",
        ] {
            assert!(retry(text, 0.998).is_none());
        }
        assert!(retry("室温18を維持", 0.96).is_none());
    }

    #[test]
    fn ambiguous_positions_and_unconfirmed_numbers_preserve_input() {
        let mut crop = sample();
        let base = rec("第3室を維持");
        assert!(recover(&base, &crop, |_| Ok(rec("第3室"))).is_none());
        assert!(recover(&base, &crop, |_| anyhow::bail!("unavailable")).is_none());
        for row in crop.data.chunks_exact_mut(300) {
            row.copy_within(40 * 3..61 * 3, 70 * 3);
        }
        assert!(recover(&rec("18から24まで"), &crop, |_| panic!()).is_none());
    }

    #[test]
    fn ordinary_letters_dots_and_closed_shapes_do_not_trigger_inference() {
        for (a, b, t, u, value) in [(40, 47, 1, 8, 255), (40, 47, 1, 8, 0), (59, 61, 4, 21, 0)] {
            let mut image = sample();
            for y in t..u {
                image.data[(y * 100 + a) * 3..(y * 100 + b) * 3].fill(value);
            }
            assert!(recover(&rec("室温18Cを維持"), &image, |_| panic!()).is_none());
        }
    }
}
