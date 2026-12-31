//! Verify an isolated printed Ⅲ omitted from a short horizontal line.
use super::parseq::RecognizeResult;
use crate::pipeline::crop::{BBox, CroppedImage, crop_rgb_u8};

pub(crate) fn recover(
    base: &RecognizeResult,
    crop: &CroppedImage,
    mut read: impl FnMut(&CroppedImage) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (w, h) = (crop.width, crop.height);
    if h < 16
        || w > h.saturating_mul(16)
        || w.checked_mul(h)?.checked_mul(3)? != crop.data.len()
        || !(0.98..=1.0).contains(&base.mean_confidence)
        || !(2..=16).contains(&base.text.chars().count())
        || base.text.contains(['Ⅲ', 'Ⅰ', 'Ⅱ', 'I', '|'])
    {
        return None;
    }

    let ink = |x: usize, y: usize| {
        let offset = (y * w + x) * 3;
        crop.data[offset..offset + 3].iter().all(|&v| v < 160)
    };
    let occupied = |x| (0..h).any(|y| ink(x, y));
    let mut x = 0;
    let mut previous_end = 0;
    let mut symbol = None;
    while x < w {
        if !occupied(x) {
            x += 1;
            continue;
        }
        let start = x;
        while x < w && occupied(x) {
            x += 1;
        }
        if previous_end > 0
            && start - previous_end >= 2
            && x + 2 < w
            && !occupied(x + 1)
            && is_three(start, x, h, &ink)
        {
            if symbol.is_some() {
                return None;
            }
            symbol = Some((previous_end + 2, x));
        }
        previous_end = x;
    }
    let (left, right) = symbol?;
    if previous_end == right {
        return None;
    }
    let mut part = |a, b| {
        let image = crop_rgb_u8(&crop.data, w, h, BBox::new(a, 0, b, h)).ok()?;
        let result = read(&image).ok()?;
        (!result.text.trim().is_empty() && (0.99..=1.0).contains(&result.mean_confidence))
            .then_some(result)
    };
    let prefix = part(0, left)?;
    let suffix = part(right, w)?;
    if base.text.strip_prefix(&prefix.text)? != suffix.text {
        return None;
    }
    Some(RecognizeResult {
        text: format!("{}Ⅲ{}", prefix.text, suffix.text),
        mean_confidence: base
            .mean_confidence
            .min(prefix.mean_confidence)
            .min(suffix.mean_confidence),
    })
}

fn is_three(left: usize, right: usize, h: usize, ink: &impl Fn(usize, usize) -> bool) -> bool {
    let width = right - left;
    if width < h * 2 / 3 || width > h * 5 / 4 {
        return false;
    }
    let occupied = |&y: &usize| (left..right).any(|x| ink(x, y));
    let Some(top) = (0..h).find(occupied) else {
        return false;
    };
    let bottom = (top..h).rfind(occupied).unwrap();
    let bar = |y| (left..right).all(|x| ink(x, y));
    if bottom - top < h * 2 / 3 || !bar(top) || !bar(bottom) {
        return false;
    }
    // Away from the serifs, require exactly three straight narrow stems.
    let middle = (top + bottom) / 2;
    let inset = h / 8;
    let mut centers = Vec::new();
    let mut x = left;
    while x < right {
        if !ink(x, middle) {
            x += 1;
            continue;
        }
        let start = x;
        while x < right && ink(x, middle) {
            x += 1;
        }
        if x - start > width / 6 || start == left || x == right {
            return false;
        }
        centers.push((start + x) / 2 - left);
    }
    let [a, b, c] = centers[..] else {
        return false;
    };
    a <= width / 4
        && c >= width * 3 / 4
        && (b - a).abs_diff(c - b) <= width / 8
        && (top + inset..=bottom - inset)
            .all(|y| (left..right).all(|x| ink(x, y) == ink(x, middle)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(stems: &[usize]) -> CroppedImage {
        let mut data = vec![255; 100 * 30 * 3];
        for y in 3..27 {
            for x in 37..63 {
                if y == 3 || y == 26 || stems.contains(&(x - 37)) {
                    let offset = (y * 100 + x) * 3;
                    data[offset..offset + 3].fill(0);
                }
            }
        }
        for x in [5, 25, 70, 91] {
            let pos = (10 * 100 + x) * 3;
            data[pos..pos + 3].fill(0);
        }
        CroppedImage {
            data,
            width: 100,
            height: 30,
        }
    }

    #[test]
    fn numeral_needs_two_bars_three_stems_and_matching_neighbors() {
        let crop = sample(&[4, 12, 21]);
        let base = RecognizeResult {
            text: "資料12号".into(),
            mean_confidence: 0.999,
        };
        let retry = |left: &str, right: &str, score| {
            let mut parts = [left, right].into_iter();
            recover(&base, &crop, |_| {
                Ok(RecognizeResult {
                    text: parts.next().unwrap().into(),
                    mean_confidence: score,
                })
            })
        };
        assert_eq!(retry("資料", "12号", 0.999).unwrap().text, "資料Ⅲ12号");
        assert!(retry("資料", "13号", 0.999).is_none());
        assert!(retry("資", "12号", 0.999).is_none());
        assert!(retry("資料", "12号", 0.90).is_none());
        for stems in [&[4, 21][..], &[4, 8, 12, 21], &[4, 6, 21], &[0, 12, 25]] {
            assert!(recover(&base, &sample(stems), |_| panic!()).is_none());
        }
        let mut broken = crop;
        broken.data[3 * 100 * 3..4 * 100 * 3].fill(255);
        assert!(recover(&base, &broken, |_| panic!()).is_none());
    }
}
