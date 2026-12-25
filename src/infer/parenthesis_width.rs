//! Distinguish fullwidth parentheses by the asymmetric blank space in each cell.
use crate::pipeline::crop::CroppedImage;

pub(crate) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    let (before, rest) = text.split_once('(')?;
    let (inside, after) = rest.split_once(')')?;
    let japanese = |c: char| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '一'..='鿿' | '々');
    if !japanese(before.chars().next_back()?)
        || !japanese(after.chars().next()?)
        || inside.is_empty()
        || !inside.chars().all(japanese)
        || !before
            .chars()
            .chain(after.chars())
            .all(|c| japanese(c) || c.is_ascii_digit())
        || crop.height < 16
        || crop.width.checked_mul(crop.height)?.checked_mul(3)? != crop.data.len()
    {
        return None;
    }
    let pitch = crop.width as f64 / text.chars().count() as f64;
    if !(0.9..=1.1).contains(&(pitch / crop.height as f64)) {
        return None;
    }
    let open = before.chars().count();
    let close = open + 1 + inside.chars().count();
    if !supported(crop, pitch, open, true) || !supported(crop, pitch, close, false) {
        return None;
    }
    Some(format!("{before}（{inside}）{after}"))
}

fn supported(crop: &CroppedImage, pitch: f64, index: usize, opening: bool) -> bool {
    let ink = |x: usize| {
        (0..crop.height).any(|y| {
            let i = (y * crop.width + x) * 3;
            crop.data[i..i + 3].iter().all(|&c| c < 160)
        })
    };
    // The opening mark sits on the right side of its cell and vice versa.
    let offset = if opening { 0.82 } else { 0.18 };
    let anchor = ((index as f64 + offset) * pitch) as usize;
    if anchor >= crop.width || !ink(anchor) {
        return false;
    }
    let mut left = anchor;
    while left > 0 && ink(left - 1) {
        left -= 1;
    }
    let mut right = anchor + 1;
    while right < crop.width && ink(right) {
        right += 1;
    }
    let center = (left + right) as f64 / (2.0 * pitch) - index as f64;
    if !(0.15..=0.4).contains(&((right - left) as f64 / pitch)) || (center - offset).abs() > 0.12 {
        return false;
    }
    let Some(prev) = (0..left).rev().find(|&x| ink(x)) else {
        return false;
    };
    let Some(next) = (right..crop.width).find(|&x| ink(x)) else {
        return false;
    };
    let gaps = (left - prev - 1, next - right);
    let (outer, inner) = if opening { gaps } else { (gaps.1, gaps.0) };
    (0.5..=1.0).contains(&(outer as f64 / pitch)) && inner as f64 / pitch <= 0.35
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sample(text: &str, pitch: usize, full: [bool; 2]) -> CroppedImage {
        let mut row = Vec::new();
        for c in text.chars() {
            let (start, end) = match c {
                '(' if full[0] => (pitch * 7 / 10, pitch - 1),
                ')' if full[1] => (1, pitch * 3 / 10),
                '(' | ')' => (pitch * 2 / 5, pitch * 3 / 5),
                _ => (1, pitch - 1),
            };
            for x in 0..pitch {
                row.extend([if (start..end).contains(&x) { 0 } else { 255 }; 3]);
            }
        }
        CroppedImage {
            width: row.len() / 3,
            height: pitch,
            data: row.repeat(pitch),
        }
    }

    #[test]
    fn ambiguous_and_mixed_lines_remain_unchanged() {
        for text in ["案内(受付)時刻", "案内(受付)時刻2"] {
            for full in [[false, false], [true, false], [false, true]] {
                assert!(restore(text, &sample(text, 24, full)).is_none());
            }
        }
        for text in [
            "案内(受付)時刻(変更)",
            "案内(受付時刻",
            "案内(受付)",
            "(受付)時刻表",
            "案内(AI)時刻表",
            "案内 (受付) 時刻表",
            "案内(12)時刻表",
            "案内（受付）時刻表",
        ] {
            assert!(restore(text, &sample(text, 24, [true, true])).is_none());
        }
    }

    proptest! {
        #[test]
        fn only_the_pair_changes_across_pitches_and_digit_values(pitch in 18usize..50, number in 0u16..9999) {
            let original=format!("会場{number}番(北側)入口");
            let crop=sample(&original,pitch,[true,true]);
            let restored=restore(&original,&crop).unwrap();
            prop_assert_eq!(&restored,&format!("会場{number}番（北側）入口"));
            prop_assert!(restore(&restored,&crop).is_none());
        }
    }
}
