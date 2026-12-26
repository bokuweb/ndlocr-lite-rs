//! Distinguish fullwidth parentheses by the asymmetric blank space in each cell.
use crate::pipeline::crop::CroppedImage;

pub(crate) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    let (before, rest) = text.split_once('(')?;
    let (inside, after) = rest.split_once(')')?;
    let japanese = |c: char| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '一'..='鿿' | '々');
    if inside.is_empty()
        || !inside.chars().all(japanese)
        || crop.height < 16
        || crop.width.checked_mul(crop.height)?.checked_mul(3)? != crop.data.len()
    {
        return None;
    }
    if after.is_empty() {
        return (before.chars().any(japanese)
            && !before.contains([')', '（', '）'])
            && trailing_pair(crop, inside.chars().count()))
        .then(|| format!("{before}（{inside}）"));
    }
    if !japanese(before.chars().next_back()?)
        || !japanese(after.chars().next()?)
        || !before
            .chars()
            .chain(after.chars())
            .all(|c| japanese(c) || c.is_ascii_digit())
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

// At a cropped line end there is no outer margin after the closing mark.
// Locate the two curves locally instead of using the pitch of the entire line.
fn trailing_pair(crop: &CroppedImage, count: usize) -> bool {
    let (w, h) = (crop.width, crop.height);
    if !(2..=6).contains(&count) || w < h * count {
        return false;
    }
    let ink = |x: usize, y: usize| {
        let i = (y * w + x) * 3;
        crop.data[i..i + 3].iter().all(|&c| c < 160)
    };
    let occupied = |x| (0..h).any(|y| ink(x, y));
    let curve = |start: usize, end: usize, opening: bool| {
        let width = end - start;
        if !(0.16..=0.38).contains(&(width as f64 / h as f64)) {
            return false;
        }
        let edge = |y| (0..width).find(|&d| ink(if opening { start + d } else { end - 1 - d }, y));
        let middle = (h * 2 / 5..h * 3 / 5).filter_map(edge).min();
        let upper = (0..h / 4).filter_map(edge).max();
        let lower = (h * 3 / 4..h).filter_map(edge).max();
        matches!((middle, upper, lower), (Some(m),Some(a),Some(b)) if m + width/3 <= a.min(b))
    };
    let mut right = w;
    let mut close = None;
    while right > w.saturating_sub(h * (count + 3)) {
        let end = right;
        while right > 0 && occupied(right - 1) {
            right -= 1;
        }
        let start = right;
        while right > 0 && !occupied(right - 1) {
            right -= 1;
        }
        if start == end {
            continue;
        }
        if let Some(limit) = close {
            // The measured span includes the inner margins of both marks.
            let span = (limit - end) as f64 / h as f64;
            if span > 1.1 * count as f64 + 0.3 {
                break;
            }
            let outer = start - right;
            if span >= 0.9 * count as f64
                && right > 0
                && outer > h / 4
                && outer <= h
                && curve(start, end, true)
                && (outer * 10 >= h * 4
                    || (end..limit).take_while(|&x| !occupied(x)).count()
                        <= outer / 2 + usize::from(h <= 24))
            {
                return true;
            }
        } else {
            if w - end > h / 6 || !curve(start, end, false) {
                return false;
            }
            close = Some(start);
        }
    }
    false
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

    fn trailing(h: usize, gap: usize, mirror: bool) -> CroppedImage {
        let w = 7 * h + gap;
        let mut data = vec![255; w * h * 3];
        for y in 0..h {
            let row = &mut data[y * w * 3..][..w * 3];
            let open = 4 * h + gap;
            row[..4 * h * 3].fill(0);
            row[(open + h / 2) * 3..(w - h / 2) * 3].fill(0);
            let offset = y.abs_diff(h / 2) / 2;
            for x in [
                open + offset,
                if mirror {
                    w - 2 - offset
                } else {
                    w - h / 4 - 2 + offset
                },
            ] {
                row[x * 3..(x + 2) * 3].fill(0);
            }
        }
        CroppedImage {
            width: w,
            height: h,
            data,
        }
    }

    #[test]
    fn small_print_allows_one_pixel_of_inner_margin_rounding() {
        let text = "会場(別館)";
        assert_eq!(
            restore(text, &trailing(22, 6, true)).as_deref(),
            Some("会場（別館）")
        );
        assert_eq!(restore(text, &trailing(22, 5, true)), None);
    }

    #[test]
    fn compact_outer_margin_needs_strong_asymmetry() {
        let mut crop = trailing(32, 10, true);
        let text = "案内123(受付)";
        assert_eq!(restore(text, &crop), None);
        for row in crop.data.chunks_exact_mut(crop.width * 3) {
            row[151 * 3..154 * 3].fill(0);
        }
        assert_eq!(restore(text, &crop).as_deref(), Some("案内123（受付）"));
    }

    #[test]
    fn trailing_pair_needs_opposing_curves_and_outer_space() {
        let text = "案内123(受付)";
        assert_eq!(
            restore(text, &trailing(32, 20, true)).as_deref(),
            Some("案内123（受付）")
        );
        assert_eq!(restore(text, &trailing(32, 6, true)), None);
        assert_eq!(restore(text, &trailing(32, 20, false)), None);
        for invalid in [
            "案内123(AB)",
            "案内123(図1)",
            "案内(予)123(受付)",
            "案内123(受付窓口)",
        ] {
            assert_eq!(restore(invalid, &trailing(32, 20, true)), None);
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
        fn trailing_curves_scale_with_the_line(h in 20usize..64) {
            let crop = trailing(h, h / 2, true);
            prop_assert_eq!(restore("概要(別紙)", &crop), Some("概要（別紙）".into()));
            prop_assert_eq!(restore("概要(別紙)", &trailing(h, h / 4, true)), None);
        }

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
