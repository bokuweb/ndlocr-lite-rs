//! Confirm a suspected spurious kana in the faint top margin of a vertical line.
use super::parseq::RecognizeResult;
use crate::pipeline::crop::CroppedImage;

fn hiragana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ')
}

pub(crate) fn recover(
    base: &RecognizeResult,
    crop: &CroppedImage,
    mut confirm: impl FnMut(&[u8]) -> anyhow::Result<(RecognizeResult, RecognizeResult)>,
) -> Option<RecognizeResult> {
    let (w, h) = (crop.width, crop.height);
    let n = base.text.chars().count();
    if !(0.75..0.92).contains(&base.mean_confidence)
        || w < 24
        || h / w < 5
        || w.checked_mul(h)?.checked_mul(3)? != crop.data.len()
        || !(6..=24).contains(&n)
        || !base.text.starts_with(hiragana)
        || base.text.chars().filter(|&c| hiragana(c)).count() * 2 < n
    {
        return None;
    }
    let strip = w / 8;
    let offset = strip * w * 3;
    let min_brightness = |bytes: &[u8]| {
        bytes
            .chunks_exact(3)
            .map(|p| p.iter().map(|&v| u16::from(v)).sum::<u16>())
            .min()
    };
    // Retain a buffer between the proposed edge and the first strong strokes.
    if !(3 * 160..3 * 215).contains(&min_brightness(&crop.data[..offset])?)
        || min_brightness(&crop.data[offset..2 * offset])? < 3 * 160
        || min_brightness(&crop.data[2 * offset..w * w * 3])? >= 3 * 160
    {
        return None;
    }
    let (original, trimmed) = confirm(&crop.data[offset..]).ok()?;
    if original.text != trimmed.text
        || !(0.97..=1.0).contains(&original.mean_confidence)
        || !(0.93..=1.0).contains(&trimmed.mean_confidence)
        || !compatible(&base.text, &original.text)
    {
        return None;
    }
    Some(RecognizeResult {
        text: original.text,
        mean_confidence: original.mean_confidence.min(trimmed.mean_confidence),
    })
}

fn compatible(old: &str, new: &str) -> bool {
    let mut next = new.chars().peekable();
    let mut replaced = false;
    let mut comma = false;
    for (i, c) in old.chars().skip(1).enumerate() {
        if i > 0 && c != '、' && !comma && next.peek() == Some(&'、') {
            comma = true;
            next.next();
        }
        let Some(other) = next.next() else {
            return false;
        };
        if c != other {
            if replaced || !hiragana(c) || !hiragana(other) {
                return false;
            }
            replaced = true;
        }
    }
    next.next().is_none()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn result(text: &str, mean_confidence: f32) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence,
        }
    }
    fn sample(w: usize) -> CroppedImage {
        let mut crop = CroppedImage {
            width: w,
            height: w * 10,
            data: vec![255; w * w * 30],
        };
        for y in 0..w / 6 {
            let i = (y * w + w / 2) * 3;
            crop.data[i..i + 3].fill(182);
        }
        for y in w / 3..crop.height {
            let i = (y * w + w / 3) * 3;
            crop.data[i..i + 6].fill(48);
        }
        crop
    }
    proptest::proptest! {
        #[test]
        fn confirm_a_shorter_read_without_trimming_dark_ink(w in 32usize..86){
            let crop=sample(w);
            let base=result("つひかりかさす朝の道",0.87);
            let text="ひかりがさす、朝の道";
            let out=recover(&base,&crop,|tail|{
                assert_eq!(tail,&crop.data[w*(w/8)*3..]);
                Ok((result(text,0.99),result(text,0.96)))
            }).unwrap();
            proptest::prop_assert_eq!(out.text,text);
            proptest::prop_assert_eq!(out.mean_confidence,0.96);
        }
    }

    #[test]
    fn keep_ambiguous_or_substantially_changed_lines() {
        let mut crop = sample(48);
        let base = result("つひかりかさす朝の道", 0.87);
        let good = "ひかりがさす、朝の道";
        for text in [
            "ひかりがさす、夜の道",
            "ひかりがさす道",
            "ひまりがさす朝の道",
            "つひかりがさす朝の道",
            "ひかりがさす。朝の道",
        ] {
            assert!(
                recover(&base, &crop, |_| Ok((
                    result(text, 0.99),
                    result(text, 0.99)
                )))
                .is_none()
            );
        }
        assert!(
            recover(&base, &crop, |_| Ok((
                result(good, 0.99),
                result("ひかりがさす朝の道", 0.99)
            )))
            .is_none()
        );
        assert!(
            recover(&base, &crop, |_| Ok((
                result(good, 0.99),
                result(good, 0.85)
            )))
            .is_none()
        );
        assert!(recover(&base, &crop, |_| anyhow::bail!("unavailable")).is_none());
        crop.data[0..3].fill(0);
        assert!(recover(&base, &crop, |_| panic!("dark ink")).is_none());
        crop.data.fill(255);
        assert!(recover(&base, &crop, |_| panic!("blank")).is_none());
    }
}
