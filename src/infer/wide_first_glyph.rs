//! Check whether one unusually wide leading glyph was decoded as two kana.
use super::parseq::RecognizeResult;
use crate::pipeline::crop::CroppedImage;

pub(crate) fn recover(
    base: &RecognizeResult,
    crop: &CroppedImage,
    mut read: impl FnMut(&CroppedImage) -> anyhow::Result<[RecognizeResult; 3]>,
) -> Option<RecognizeResult> {
    let mut chars = base.text.chars();
    if !(0.8..0.95).contains(&base.mean_confidence)
        || !matches!(chars.next()?, 'ァ'..='ヺ')
        || !matches!(chars.next()?,'ぁ'..='ゖ'|'ァ'..='ヺ')
    {
        return None;
    }
    let suffix = chars.as_str();
    let count = suffix.chars().count() + 1;
    if !(6..=24).contains(&count) || suffix.chars().filter(|c| matches!(c, 'ぁ'..='ゖ')).count() < 4
    {
        return None;
    }
    let compressed = compress(crop, count)?;
    let [first, second, third] = read(&compressed).ok()?;
    if first.text != second.text
        || first.text != third.text
        || ![
            first.mean_confidence,
            second.mean_confidence,
            third.mean_confidence,
        ]
        .into_iter()
        .all(|v| (0.95..=1.0).contains(&v))
        || first
            .text
            .strip_prefix(|c: char| matches!(c, '一'..='鿿'))?
            != suffix
    {
        return None;
    }
    Some(RecognizeResult {
        text: first.text,
        mean_confidence: first
            .mean_confidence
            .min(second.mean_confidence)
            .min(third.mean_confidence),
    })
}

fn compress(crop: &CroppedImage, count: usize) -> Option<CroppedImage> {
    let (w, h) = (crop.width, crop.height);
    if h < 24 || w / h < 4 || w.checked_mul(h)?.checked_mul(3)? != crop.data.len() {
        return None;
    }
    let pitch = w / count;
    if pitch * 2 < h || pitch > h {
        return None;
    }
    let mut end = 0;
    let mut area = 0;
    let mut gap = 0;
    for x in 0..2 * h {
        let dark = (0..h)
            .filter(|&y| {
                let i = (y * w + x) * 3;
                crop.data[i..i + 3].iter().all(|&v| v < 160)
            })
            .count();
        if dark > 0 {
            area += dark;
            end = x + 1;
            gap = 0;
        } else {
            gap += 1;
            if gap >= h / 4 {
                break;
            }
        }
    }
    if gap < h / 4
        || end <= h
        || end > h * 3 / 2
        || end * 4 < pitch * 5
        || area * 5 > end * h
        || area < h
    {
        return None;
    }
    // Preserve thin strokes during horizontal reduction. The entire tail,
    // including the separating gap, passes through byte for byte.
    let width = w - end + pitch;
    let mut data = Vec::with_capacity(width * h * 3);
    for row in crop.data.chunks_exact(w * 3) {
        for i in 0..pitch {
            let block = &row[3 * (i * end / pitch)..3 * ((i + 1) * end / pitch)];
            let pixel = block
                .chunks_exact(3)
                .min_by_key(|p| p.iter().map(|&v| u16::from(v)).sum::<u16>())?;
            data.extend_from_slice(pixel);
        }
        data.extend_from_slice(&row[end * 3..]);
    }
    Some(CroppedImage {
        width,
        height: h,
        data,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn result(text: &str, score: f32) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence: score,
        }
    }
    fn sample(h: usize) -> CroppedImage {
        let w = h * 8;
        let mut rgb = vec![255; w * h * 3];
        for x in (1..h * 5 / 4).step_by(h / 8) {
            for y in h / 4..h * 3 / 4 {
                rgb[(y * w + x) * 3..(y * w + x + 1) * 3].fill(0);
            }
        }
        for y in 0..h {
            rgb[(y * w + h * 3 / 2) * 3..(y * w + h * 3 / 2 + 1) * 3].fill(0);
        }
        CroppedImage {
            data: rgb,
            width: w,
            height: h,
        }
    }
    #[test]
    fn compress_only_the_leading_strokes_and_require_the_same_suffix() {
        let base = result("カミの上をあるいていく", 0.88);
        for h in [32, 40, 48, 56] {
            let img = sample(h);
            let candidate = "紙の上をあるいていく";
            let out = recover(&base, &img, |c| {
                assert!(c.width < img.width);
                for (a, b) in img
                    .data
                    .chunks_exact(img.width * 3)
                    .zip(c.data.chunks_exact(c.width * 3))
                {
                    assert!(b.ends_with(&a[h * 3 / 2 * 3..]));
                    assert_eq!(
                        a.iter().filter(|&&v| v == 0).count(),
                        b.iter().filter(|&&v| v == 0).count()
                    );
                }
                Ok([
                    result(candidate, 0.98),
                    result(candidate, 0.99),
                    result(candidate, 0.97),
                ])
            })
            .unwrap();
            assert_eq!(out.text, candidate);
        }
    }
    #[test]
    fn refuse_dense_ink_and_changes_beyond_the_first_glyph() {
        let base = result("カミの上をあるいていく", 0.88);
        let mut img = sample(48);
        for text in [
            "紙の下をあるいていく",
            "かの上をあるいていく",
            "紙の上をあるいていく。",
        ] {
            assert!(
                recover(&base, &img, |_| Ok(std::array::from_fn(|_| result(
                    text, 0.99
                ))))
                .is_none()
            );
        }
        let good = result("紙の上をあるいていく", 0.99);
        assert!(
            recover(&base, &img, |_| Ok([
                good.clone(),
                good.clone(),
                base.clone()
            ]))
            .is_none()
        );
        assert!(recover(&base, &img, |_| anyhow::bail!("unavailable")).is_none());
        img.data.fill(0);
        assert!(recover(&base, &img, |_| panic!("dense")).is_none());
    }
}
