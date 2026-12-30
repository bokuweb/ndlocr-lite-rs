//! Distinguish a tall 日 from a wider 曰 without consulting surrounding words.
use super::parseq::RecognizeResult;
use crate::pipeline::crop::CroppedImage;

pub(crate) fn recover(
    base: &RecognizeResult,
    crop: &CroppedImage,
    confirm: impl FnOnce() -> anyhow::Result<(RecognizeResult, RecognizeResult)>,
) -> Option<RecognizeResult> {
    let tail = base.text.strip_prefix('曰')?;
    if tail.is_empty() || !(0.0..0.95).contains(&base.mean_confidence) || !tall(crop) {
        return None;
    }
    let (medium, large) = confirm().ok()?;
    (medium.text == large.text
        && large.text.strip_prefix('日') == Some(tail)
        && (0.88..=1.0).contains(&medium.mean_confidence)
        && (0.92..=1.0).contains(&large.mean_confidence)
        && large.mean_confidence > base.mean_confidence)
        .then_some(large)
}

fn tall(crop: &CroppedImage) -> bool {
    let (w, h) = (crop.width, crop.height);
    if h < 24
        || w / h < 2
        || w.checked_mul(h).and_then(|n| n.checked_mul(3)) != Some(crop.data.len())
    {
        return false;
    }
    let (mut left, mut right, mut top, mut bottom) = (w, 0, h, 0);
    for x in 0..2 * h {
        let mut ink = false;
        for y in 0..h {
            let i = (y * w + x) * 3;
            if crop.data[i..i + 3].iter().all(|&v| v < 160) {
                ink = true;
                top = top.min(y);
                bottom = bottom.max(y + 1);
            }
        }
        if ink {
            left = left.min(x);
            right = x + 1;
        } else if right > 0 && x + 1 - right >= h / 8 {
            let height = bottom - top;
            let width = right - left;
            return left < h / 4
                && height >= h / 2
                && width >= height / 2
                && width * 5 <= height * 4;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, score: f32) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence: score,
        }
    }
    fn sample(w: usize) -> CroppedImage {
        let mut data = vec![255; 120 * 40 * 3];
        for y in 5..35 {
            for x in 3..3 + w {
                if [5, 19, 34].contains(&y) || x == 3 || x == 2 + w {
                    data[(120 * y + x) * 3..(120 * y + x + 1) * 3].fill(0);
                }
            }
            data[(120 * y + 45) * 3..(120 * y + 46) * 3].fill(0);
        }
        CroppedImage {
            width: 120,
            height: 40,
            data,
        }
    }
    #[test]
    fn only_confirm_tall_separated_ink() {
        let base = line("曰差し", 0.91);
        for width in 18..=36 {
            let result = recover(&base, &sample(width), || {
                assert!(width <= 24);
                Ok((line("日差し", 0.90), line("日差し", 0.96)))
            });
            assert_eq!(result.is_some(), width <= 24);
        }
    }
    #[test]
    fn keep_uncertain_readings_and_other_changes() {
        let base = line("曰差し", 0.91);
        for (a, b, score) in [
            ("日差し", "曰差し", 0.99),
            ("日ざし", "日ざし", 0.99),
            ("日差し", "日差し", 0.91),
            ("目差し", "目差し", 0.99),
        ] {
            assert!(recover(&base, &sample(21), || Ok((line(a, 0.95), line(b, score)))).is_none());
        }
        assert!(recover(&base, &sample(21), || anyhow::bail!("failed")).is_none());
        assert!(recover(&line("曰く", 0.99), &sample(21), || panic!()).is_none());
    }
}
