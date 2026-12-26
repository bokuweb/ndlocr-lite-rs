//! Distinguish fullwidth parentheses by the asymmetric blank space in each cell.
use crate::pipeline::crop::CroppedImage;

pub(crate) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    let (before, rest) = text.split_once('(')?;
    let (inside, after) = rest.split_once(')')?;
    let japanese = |c: char| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '一'..='鿿' | '々');
    if inside.is_empty()
        || crop.height < 16
        || crop.width.checked_mul(crop.height)?.checked_mul(3)? != crop.data.len()
    {
        return None;
    }
    let pitch = crop.width as f64 / text.chars().count() as f64;
    if let Some((label, value)) = inside.split_once(':') {
        let n = label.chars().count();
        let m = value.chars().count();
        if !(1..=8).contains(&n)
            || !(1..=10).contains(&m)
            || !label.chars().all(japanese)
            || !value.chars().all(|c| japanese(c) || c.is_ascii_digit())
            || !japanese(before.chars().next_back()?)
            || after.is_empty()
            || before.contains([')', '（', '）', ':'])
            || after.contains(['(', ')', '（', '）', ':'])
            || !(0.9..=1.1).contains(&(pitch / crop.height as f64))
        {
            return None;
        }
        let center = colon_center(crop, pitch, before.chars().count() + 1 + n)?;
        let open = center - (n as f64 + 0.75) * pitch;
        let close = center + (m as f64 + 0.75) * pitch;
        return (supported(crop, pitch.round(), open, true)
            && supported(crop, pitch.round(), close, false))
        .then(|| format!("{before}（{label}：{value}）{after}"));
    }
    if after.is_empty() {
        let label = inside.strip_suffix(|c: char| c.is_ascii_digit());
        let kana_or_kanji = label.unwrap_or(inside);
        return (!kana_or_kanji.is_empty()
            && kana_or_kanji.chars().all(japanese)
            && before.chars().any(japanese)
            && !before.contains([')', '（', '）'])
            && trailing_pair(crop, inside.chars().count(), label.is_some()))
        .then(|| format!("{before}（{inside}）"));
    }
    if !inside.chars().all(japanese) {
        return None;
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
    if !(0.9..=1.1).contains(&(pitch / crop.height as f64)) {
        return None;
    }
    let open = before.chars().count();
    let close = open + 1 + inside.chars().count();
    if !supported(crop, pitch, (open as f64 + 0.82) * pitch, true)
        || !supported(crop, pitch, (close as f64 + 0.18) * pitch, false)
    {
        return None;
    }
    Some(format!("{before}（{inside}）{after}"))
}

// At a cropped line end there is no outer margin after the closing mark.
// Locate the two curves locally instead of using the pitch of the entire line.
fn trailing_pair(crop: &CroppedImage, count: usize, numbered: bool) -> bool {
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
            let inner = || (end..limit).take_while(|&x| !occupied(x)).count();
            let inner_limit = if numbered {
                h / 3
            } else {
                outer / 2 + usize::from(h <= 24)
            };
            if span >= 0.9 * count as f64
                && right > 0
                && outer > h / 4
                && outer <= h
                && curve(start, end, true)
                && (outer * 10 >= h * 4 || inner() <= inner_limit)
            {
                return true;
            }
        } else {
            if w - end > h / 6 || !curve(start, end, false) {
                return false;
            }
            if numbered {
                // The last run before the closing curve must be a separate digit
                // near the middle of the final fullwidth cell.
                let Some(prev) = (0..right).rev().find(|&x| !occupied(x)) else {
                    return false;
                };
                let left = prev + 1;
                let width = (right - left) as f64 / h as f64;
                let center = ((start - left) + (start - right)) as f64 / (2.0 * h as f64);
                let height = (0..h).filter(|&y| (left..right).any(|x| ink(x, y))).count();
                if !(0.22..=0.68).contains(&width)
                    || !(0.35..=0.8).contains(&center)
                    || !(0.6..=0.95).contains(&(height as f64 / h as f64))
                    || start - right < h / 10
                    || (0..left).rev().take_while(|&x| !occupied(x)).count() < h / 10
                {
                    return false;
                }
            }
            close = Some(start);
        }
    }
    false
}

// Find the two dots in an otherwise blank central strip. Use their measured
// position as the origin so small pitch errors before the label don't accumulate.
fn colon_center(crop: &CroppedImage, pitch: f64, index: usize) -> Option<f64> {
    let expected = (index as f64 + 0.5) * pitch;
    let start = (expected - 0.42 * pitch) as usize;
    let end = (expected + 0.42 * pitch) as usize;
    let mut dots = Vec::new();
    let mut active = false;
    let (mut left, mut right) = (end, start);
    for y in 0..crop.height {
        let mut marked = false;
        for x in start..end {
            let i = (y * crop.width + x) * 3;
            if crop.data[i..i + 3].iter().all(|&v| v < 160) {
                left = left.min(x);
                right = right.max(x + 1);
                marked = true;
            }
        }
        if marked != active {
            dots.push(y);
        }
        active = marked;
    }
    let [a, b, c, d] = dots[..] else { return None };
    let center = (left + right) as f64 / 2.0;
    let h = crop.height;
    (a >= h / 8
        && a + b <= h
        && c + d >= h
        && d <= h - h / 8
        && c - b >= h / 8
        && (b - a).max(d - c) <= h / 4
        && (right - left) as f64 <= pitch * 0.22
        && (center - expected).abs() <= pitch * 0.12)
        .then_some(center)
}

fn supported(crop: &CroppedImage, pitch: f64, expected: f64, opening: bool) -> bool {
    let ink = |x: usize| {
        (0..crop.height).any(|y| {
            let i = (y * crop.width + x) * 3;
            crop.data[i..i + 3].iter().all(|&c| c < 160)
        })
    };
    // The opening mark sits on the right side of its cell and vice versa.
    let anchor = expected as usize;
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
    let center = (left + right) as f64 / 2.0;
    if !(0.15..=0.4).contains(&((right - left) as f64 / pitch))
        || (center - expected).abs() > 0.12 * pitch
    {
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

    fn label_sample(text: &str, pitch: usize, full: [bool; 2], dots: usize) -> CroppedImage {
        let mut crop = sample(text, pitch, full);
        let start = text.split_once(':').unwrap().0.chars().count() * pitch;
        for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
            let cell = &mut row[start * 3..(start + pitch) * 3];
            cell.fill(255);
            if dots == 3 || (0..dots).any(|i| y.abs_diff((i + 1) * pitch / 3) < pitch / 12) {
                cell[(pitch / 2 - 1) * 3..(pitch / 2 + 1) * 3].fill(0);
            }
        }
        crop
    }

    #[test]
    fn a_low_baseline_can_put_the_upper_dot_across_the_midline() {
        let text = "案内(会場:第2館)参照";
        let mut crop = label_sample(text, 26, [true, true], 2);
        crop.data.rotate_right(4 * crop.width * 3);
        assert_eq!(
            restore(text, &crop).as_deref(),
            Some("案内（会場：第2館）参照")
        );
    }

    #[test]
    fn inline_label_requires_both_marks_and_two_isolated_dots() {
        let text = "開催日(受付:第2部)後半";
        let full = [true, true];
        let crop = label_sample(text, 24, full, 2);
        assert_eq!(
            restore(text, &crop).as_deref(),
            Some("開催日（受付：第2部）後半")
        );
        for dots in [0, 1, 3] {
            assert_eq!(restore(text, &label_sample(text, 24, full, dots)), None);
        }
        for marks in [[true, false], [false, true]] {
            assert_eq!(restore(text, &label_sample(text, 24, marks, 2)), None);
        }
        for s in [
            "案内(12:30)時刻",
            "案内(受付:1:2)時刻",
            "案内(https://a)参照",
            "案内(ID:123)時刻",
        ] {
            assert_eq!(restore(s, &label_sample(s, 24, full, 2)), None);
        }
    }

    proptest! {
        #[test]
        fn label_width_never_changes_digits(pitch in 24usize..48, number in 10u8..100) {
            let text = format!("申込日(開始:{number}時)以降");
            let crop = label_sample(&text,pitch,[true,true],2);
            prop_assert_eq!(restore(&text,&crop),Some(format!("申込日（開始：{number}時）以降")));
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

    fn numbered(h: usize, width: usize) -> CroppedImage {
        let mut crop = trailing(h, h / 3, true);
        let center = crop.width - h;
        for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
            row[(center - h / 2) * 3..(crop.width - h / 2) * 3].fill(255);
            if (h / 8..h - h / 8).contains(&y) {
                let left = center - width / 2;
                row[left * 3..(left + width) * 3].fill(0);
            }
        }
        crop
    }

    #[test]
    fn trailing_number_must_occupy_its_own_cell() {
        let crop = numbered(32, 14);
        assert_eq!(restore("詳細(表4)", &crop).as_deref(), Some("詳細（表4）"));
        for text in [
            "詳細(14)",
            "詳細(表44)",
            "詳細(B4)",
            "詳細(4表)",
            "詳細(表4)続き",
        ] {
            assert_eq!(restore(text, &crop), None);
        }
        for width in [2, 28, 32] {
            assert_eq!(restore("詳細(表4)", &numbered(32, width)), None);
        }
    }

    proptest! {
        #[test]
        fn numbered_endings_keep_the_digit(h in 22usize..60,d in 0u8..10) {
            let text=format!("参考(例{d})");
            let crop=numbered(h,h/2);
            prop_assert_eq!(restore(&text,&crop),Some(format!("参考（例{d}）")));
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
