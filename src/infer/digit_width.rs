//! Recover digit width only when the line supports a common Japanese character pitch.
use crate::pipeline::crop::CroppedImage;

pub(crate) fn restore(text: &str, crop: &CroppedImage, threshold: u8) -> Option<String> {
    if text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| s.len() >= 2)
        .nth(1)
        .is_none()
    {
        return None;
    }
    let count = text.chars().count();
    let japanese = text
        .chars()
        .filter(|c| matches!(c, 'ぁ'..='ヿ' | '一'..='鿿'))
        .count();
    let pitch = crop.width as f64 / count as f64;
    if count < 10
        || japanese < count / 2
        || text
            .chars()
            .any(|c| c.is_whitespace() || c.is_ascii_alphabetic())
        || pitch < 12.0
        || !(0.8..=1.25).contains(&(pitch / crop.height as f64))
        || crop.width.checked_mul(crop.height)?.checked_mul(3)? != crop.data.len()
    {
        return None;
    }

    let mut ink = vec![false; crop.width];
    for row in crop.data.chunks_exact(crop.width * 3) {
        for (occupied, pixel) in ink.iter_mut().zip(row.chunks_exact(3)) {
            *occupied |=
                pixel.iter().map(|&v| u16::from(v)).sum::<u16>() < 3 * u16::from(threshold);
        }
    }
    // Require a single isolated stroke group near each predicted digit center.
    // Reject the whole line on disagreement, including mixed-width number runs.
    let mut previous = None;
    for (i, c) in text.chars().enumerate() {
        if !c.is_ascii_digit() {
            previous = None;
            continue;
        }
        let expected = (i as f64 + 0.5) * pitch;
        let mid = expected as usize;
        let radius = (pitch * 0.15).ceil() as usize;
        let x = (0..=radius)
            .flat_map(|d| [mid - d, mid + d])
            .find(|&x| ink[x])?;
        let start = x - ink[..x].iter().rev().take_while(|&&v| v).count();
        let end = x + ink[x..].iter().take_while(|&&v| v).count();
        let center = (start + end) as f64 / 2.0;
        let gap = (pitch * 0.12).ceil() as usize;
        if !(0.22..=0.72).contains(&((end - start) as f64 / pitch))
            || (center - expected).abs() > pitch / 3.0
            || ink.get(start.checked_sub(gap)?..start)?.contains(&true)
            || ink.get(end..end + gap)?.contains(&true)
            || previous.is_some_and(|last: f64| !(0.8..=1.2).contains(&((center - last) / pitch)))
        {
            return None;
        }
        previous = Some(center);
    }
    Some(
        text.chars()
            .map(|c| {
                if c.is_ascii_digit() {
                    char::from_u32('０' as u32 + (c as u32 - '0' as u32)).unwrap()
                } else {
                    c
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sample(text: &str, digit_pitch: usize) -> CroppedImage {
        let mut columns = Vec::new();
        for c in text.chars() {
            let (pitch, ink) = if c.is_ascii_digit() {
                (digit_pitch, 8)
            } else {
                (20, 18)
            };
            let left = (pitch - ink) / 2;
            columns.extend((0..pitch).map(|x| {
                if (left..left + ink).contains(&x) {
                    0
                } else {
                    255
                }
            }));
        }
        let width = columns.len();
        let row: Vec<_> = columns.into_iter().flat_map(|x| [x; 3]).collect();
        CroppedImage {
            data: row.repeat(20),
            width,
            height: 20,
        }
    }

    #[test]
    fn tolerates_small_offset_of_narrow_digits() {
        let text = "本日の予定は第12試合から第14試合まで";
        let mut crop = sample(text, 20);
        for row in crop.data.chunks_exact_mut(crop.width * 3) {
            row.rotate_left(5 * 3);
        }
        assert!(restore(text, &crop, 220).is_some());
    }

    proptest! {
        #[test]
        fn preserves_value_and_requires_wide_spacing(number in 10..10000u32) {
            let text = format!("掲載期間は{number}日間で公開期間も{number}日間です");
            let expected = text.replace(&number.to_string(), &number.to_string().chars()
                .map(|c| char::from_u32(c as u32 + 0xfee0).unwrap()).collect::<String>());
            prop_assert_eq!(restore(&text, &sample(&text,20), 220), Some(expected));
            prop_assert_eq!(restore(&text, &sample(&text,10), 220), None);
        }
    }

    #[test]
    fn skips_ambiguous_or_incomplete_lines() {
        for text in [
            "第12回",
            "本日の予定は第123試合まで",
            "本日の予定は第5試合まで",
            "本日の予定はA12会場にて",
        ] {
            assert_eq!(restore(text, &sample(text, 20), 220), None);
        }
        let text = "本日の予定は第12試合から第24試合まで";
        let mut image = sample(text, 20);
        image.data.fill(255);
        assert_eq!(restore(text, &image, 220), None);
        image.data.pop();
        assert_eq!(restore(text, &image, 220), None);
    }
}
