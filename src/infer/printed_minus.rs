//! Recover fullwidth minus signs only when every separator has a wide printed stroke.
use crate::pipeline::crop::CroppedImage;

pub(crate) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    let (w, h) = (crop.width, crop.height);
    if !text.contains('-') || h < 16 || w.checked_mul(h)?.checked_mul(3)? != crop.data.len() {
        return None;
    }
    let mut japanese = false;
    let mut expected = 0;
    for (i, c) in text.char_indices() {
        match c {
            '-' => {
                if !text
                    .as_bytes()
                    .get(i.checked_sub(1)?)?
                    .is_ascii_alphanumeric()
                    || !text.as_bytes().get(i + 1)?.is_ascii_digit()
                {
                    return None;
                }
                expected += 1;
            }
            '一' => return None,
            'ぁ'..='ゖ' | 'ァ'..='ヺ' | '丁'..='鿿' | '々' => japanese = true,
            '0'..='9' | 'A'..='Z' | '、' | '。' | '(' | ')' | '（' | '）' => (),
            _ => return None,
        }
    }
    if !japanese {
        return None;
    }

    // A blank column closes each connected run. Reject mixed narrow/wide bars.
    let mut found = 0;
    let (mut left, mut top, mut bottom) = (0, h, 0);
    for x in 0..w {
        let mut ink = false;
        for y in 0..h {
            let i = (y * w + x) * 3;
            if crop.data[i..i + 3].iter().all(|&c| c < 160) {
                top = top.min(y);
                bottom = bottom.max(y + 1);
                ink = true;
            }
        }
        if ink {
            continue;
        }
        if left > 0 && x > left && top >= h * 3 / 8 && bottom <= h * 5 / 8 && bottom - top <= h / 8
        {
            let width = (x - left) as f64 / h as f64;
            if !(0.8..=1.12).contains(&width) {
                return None;
            }
            found += 1;
        }
        (left, top, bottom) = (x + 1, h, 0);
    }
    (found == expected).then(|| text.replace('-', "－"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::crop::CroppedImage;
    use proptest::prelude::*;

    fn line(h: usize, bars: &[(usize, usize)]) -> CroppedImage {
        let width = h * (2 * bars.len() + 2);
        let mut data = vec![255; width * h * 3];
        for y in 0..h {
            let row = &mut data[y * width * 3..][..width * 3];
            for i in 0..=bars.len() {
                let x = (2 * i + 1) * h;
                row[x * 3..(x + h / 2) * 3].fill(0);
            }
            for (i, &(length, top)) in bars.iter().enumerate() {
                if (top..top + 2).contains(&y) {
                    let x = (2 * i + 2) * h - length / 2;
                    row[x * 3..(x + length) * 3].fill(0);
                }
            }
        }
        CroppedImage {
            width,
            height: h,
            data,
        }
    }

    #[test]
    fn require_matching_isolated_strokes_and_unambiguous_text() {
        let crop = line(32, &[(29, 15), (29, 15)]);
        assert_eq!(restore("図A-2-3", &crop).as_deref(), Some("図A－2－3"));
        assert_eq!(restore("図A－2－3", &crop), None);
        for s in [
            "図A-2",
            "図A-2-3-4",
            "A-2-3",
            "図A-2-",
            "図A-2-3/4",
            "図ーA-2-3",
        ] {
            assert_eq!(restore(s, &crop), None);
        }
        for bar in [(12, 15), (29, 3), (29, 27), (42, 15)] {
            assert_eq!(restore("図1-2-3", &line(32, &[(29, 15), bar])), None);
        }
    }

    proptest! {
        #[test]
        fn scale_with_height_without_widening_short_hyphens(h in 20usize..72) {
            let wide = line(h,&[(h*9/10,h/2)]);
            let narrow = line(h,&[(h/3,h/2)]);
            prop_assert_eq!(restore("図3-5",&wide),Some("図3－5".into()));
            prop_assert_eq!(restore("図3-5",&narrow),None);
        }
    }
}
