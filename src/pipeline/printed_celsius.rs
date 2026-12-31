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
    if h < 11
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

// At small sizes the degree sign can join the C diagonally. Look for a
// light center enclosed on all four sides, allowing a faint antialiased rim.
fn compact_symbol(crop: &CroppedImage, start: usize, end: usize) -> bool {
    let h = crop.height;
    let w = end - start;
    let gray = |x: usize, y: usize| {
        let i = (y * crop.width + start + x) * 3;
        crop.data[i..i + 3]
            .iter()
            .map(|&v| u16::from(v))
            .sum::<u16>()
            / 3
    };
    let ink = |x, y| gray(x, y) < u16::from(INK);
    let split = w / 3;
    let tip = w * 3 / 4;
    let middle = h.div_ceil(2);
    let arm = |y| (tip..w).any(|x| ink(x, y));
    if !(1..middle - 1).any(arm)
        || !(middle + 1..h).any(arm)
        || !(middle..h).all(|y| (0..split).all(|x| !ink(x, y)))
        || !(middle - 1..=middle)
            .all(|y| (split..w / 2 + 1).any(|x| ink(x, y)) && (w / 2 + 1..w).all(|x| !ink(x, y)))
    {
        return false;
    }
    // Both arms must belong to the same component as the spine.
    let Some(parts) = components_in_region(&crop.data, crop.width, [start + split, 0, end, h], INK)
    else {
        return false;
    };
    if !parts.iter().any(|part| {
        let [l, t, r, b] = part.bounds;
        l <= start + split + 1 && r == end && b - t >= h * 2 / 3
    }) {
        return false;
    }
    (1..=h / 3).any(|y| {
        (1..split).any(|x| {
            let center = gray(x, y);
            let rim = |a, b| gray(a, b).saturating_add(35) <= center && gray(a, b) < 200;
            center >= 210
                && (0..x).any(|a| rim(a, y))
                && (x + 1..=split).any(|a| rim(a, y))
                && (0..y).any(|b| rim(x, b))
                && (y + 1..middle).any(|b| rim(x, b))
        })
    })
}

// The digit and the degree sign can occupy consecutive columns while
// remaining separate components. Never cut through a component.
fn after_digit(crop: &CroppedImage, start: usize, end: usize) -> Option<usize> {
    let h = crop.height;
    let parts = components_in_region(&crop.data, crop.width, [start, 0, end, h], INK)?;
    let digit = parts.iter().find(|p| p.bounds[0] == start)?;
    let [_, top, split, bottom] = digit.bounds;
    if !(h / 4..=h * 2 / 3).contains(&(split - start))
        || bottom - top < h * 3 / 5
        || !(h * 3 / 4..=h * 5 / 4).contains(&(end - split))
        || parts.iter().filter(|p| p.bounds[0] < split).count() != 1
    {
        return None;
    }
    Some(split)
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
        if start == 0 || x == w || x - start < h * 3 / 4 {
            continue;
        }
        let start = if x - start <= h * 5 / 4 {
            start
        } else if h < 16 && x - start <= 2 * h {
            let Some(split) = after_digit(crop, start, x) else {
                continue;
            };
            split
        } else {
            continue;
        };
        if h < 16 {
            if compact_symbol(crop, start, x) && candidate.replace((start, x)).is_some() {
                return None;
            }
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

    fn compact_sample() -> CroppedImage {
        let mut image = CroppedImage {
            width: 60,
            height: 12,
            data: vec![255; 60 * 12 * 3],
        };
        let set = |img: &mut CroppedImage, x: usize, y: usize, v: u8| {
            let i = (y * 60 + x + 20) * 3;
            img.data[i..i + 3].fill(v);
        };
        for (y, row) in [
            "...........",
            ".##........",
            "#..~..###..",
            ".###.##.###",
            "....##....#",
            "....#......",
            "....#......",
            "....##....#",
            "....##...##",
            ".....#####.",
        ]
        .iter()
        .enumerate()
        {
            for (x, c) in row.bytes().enumerate() {
                if c != b'.' {
                    set(&mut image, x, y, if c == b'~' { 185 } else { 120 });
                }
            }
        }
        image
    }

    #[test]
    fn adjacent_digit_stays_in_the_prefix_and_its_strokes_are_not_cut() {
        let mut image = compact_sample();
        for y in 2..10 {
            let row = &mut image.data[y * 180..(y + 1) * 180];
            row[16 * 3..18 * 3].fill(0);
            if y == 7 {
                row[14 * 3..20 * 3].fill(0);
            }
        }
        let mut parts = [(20, "室温24"), (29, "を維持")].into_iter();
        let out = recover(&rec("室温24Cを維持"), &image, |part| {
            let (width, text) = parts.next().unwrap();
            assert_eq!(part.width, width);
            Ok(rec(text))
        })
        .unwrap();
        assert_eq!(out.text, "室温24℃を維持");
        for y in 2..=7 {
            image.data[(y * 60 + 19) * 3..(y * 60 + 20) * 3].fill(0);
        }
        assert!(recover(&rec("室温24Cを維持"), &image, |_| panic!()).is_none());
    }

    #[test]
    fn compact_ring_can_touch_the_letter_but_must_have_a_white_center() {
        let image = compact_sample();
        let set = |img: &mut CroppedImage, x: usize, y: usize, v: u8| {
            let i = (y * 60 + x + 20) * 3;
            img.data[i..i + 3].fill(v);
        };
        let mut parts = ["外気は7", "まで"].into_iter();
        let out = recover(&rec("外気は7Cまで"), &image, |_| {
            Ok(rec(parts.next().unwrap()))
        })
        .unwrap();
        assert_eq!(out.text, "外気は7℃まで");
        let mut odd = image.clone();
        odd.height = 11;
        odd.data.truncate(60 * 11 * 3);
        set(&mut odd, 10, 4, 90);
        assert_eq!(locate(&odd), Some((20, 31)));
        for mode in 0..6 {
            let mut bad = image.clone();
            match mode {
                0 => {
                    for x in 0..4 {
                        set(&mut bad, x, 2, 90);
                    }
                }
                1 => {
                    for x in 0..4 {
                        for y in 0..4 {
                            set(&mut bad, x, y, 255);
                        }
                    }
                }
                2 => {
                    for y in 4..9 {
                        set(&mut bad, 10, y, 90);
                    }
                }
                3 => set(&mut bad, 3, 2, 255),
                4 => {
                    for x in 4..11 {
                        set(&mut bad, x, 7, 255);
                    }
                }
                _ => {
                    for row in bad.data.chunks_exact_mut(60 * 3) {
                        row.copy_within(60..93, 120);
                    }
                }
            }
            assert!(recover(&rec("外気は7Cまで"), &bad, |_| panic!("mode {mode}")).is_none());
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
