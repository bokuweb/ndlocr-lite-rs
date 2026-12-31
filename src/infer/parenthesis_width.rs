//! Distinguish fullwidth parentheses by the asymmetric blank space in each cell.
use crate::pipeline::crop::CroppedImage;
use crate::{app::PreparedLineCrop, pipeline::connect::RecognizedLine};

fn japanese(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '一'..='鿿' | '々')
}

// Only consider a single pair spanning two or three consecutive rows in reading order.
pub(crate) fn restore_wrapped(lines: &mut [RecognizedLine], crops: &[PreparedLineCrop]) {
    let image = |line: &RecognizedLine| {
        crops
            .iter()
            .find(|p| !p.is_vertical && p.bbox_xyxy == line.bbox_xyxy)
            .map(|p| &p.crop)
    };
    for i in 0..lines.len() {
        let Some((before, inside)) = lines[i].text.split_once('(') else {
            continue;
        };
        let brackets = ['(', ')', '（', '）'];
        if before.contains(brackets)
            || inside.contains(brackets)
            || !before.chars().any(japanese)
            || !inside.chars().next().is_some_and(japanese)
        {
            continue;
        }
        let Some(j) = (i + 1..lines.len().min(i + 3)).find(|&j| lines[j].text.contains(brackets))
        else {
            continue;
        };
        let Some((end, after)) = lines[j].text.split_once(')') else {
            continue;
        };
        let Some(b) = image(&lines[j]) else {
            continue;
        };
        let separator = if after == "。" {
            raised_separator(b, end)
        } else {
            None
        };
        if end.contains(brackets)
            || after.contains(brackets)
            || (separator.is_none() && !end.ends_with(japanese))
            || lines[i..=j].iter().enumerate().any(|(k, l)| {
                let minimum = if i + k == j && separator.is_some() {
                    0.94
                } else {
                    0.97
                };
                l.is_vertical
                    || !(minimum..=1.0).contains(&l.confidence)
                    || !l.text.chars().any(japanese)
                    || l.text.contains("://")
            })
            || !lines[i..=j].windows(2).all(|pair| {
                let [x, y, _, bottom] = pair[0].bbox_xyxy.map(i64::from);
                let [left, top, _, b] = pair[1].bbox_xyxy.map(i64::from);
                let h = bottom - y;
                h > 0
                    && (left - x).abs() <= h
                    && (0..=2 * h).contains(&(top - bottom))
                    && (b - top - h).abs() <= h / 4
            })
        {
            continue;
        }
        if let Some(a) = image(&lines[i])
            && wrapped_curve(a, before, inside, true)
            && (separator.is_some() || wrapped_curve(b, end, after, false))
        {
            lines[i].text = lines[i].text.replace('(', "（");
            lines[j].text = lines[j].text.replace(')', "）");
            if let Some(range) = separator {
                lines[j].text.replace_range(range, "、");
            }
        }
    }
}

// Raised figures have their own baseline. A Japanese comma sits near the
// bottom of those figures, whereas a middle dot sits near their center.
fn raised_separator(crop: &CroppedImage, text: &str) -> Option<std::ops::Range<usize>> {
    let digit = |c: char| c.is_ascii_digit() || matches!(c, '０'..='９');
    let prefix = text.strip_suffix(digit)?;
    let before = prefix.strip_suffix(['・', '、'])?;
    if !before.strip_suffix(digit)?.ends_with(japanese) {
        return None;
    }
    let h = crop.height;
    if h < 12 || crop.width.checked_mul(h)?.checked_mul(3)? != crop.data.len() {
        return None;
    }
    let runs = crate::infer::ink_runs::runs(crop);
    let [.., body, a, mark, b, close, stop] = runs.as_slice() else {
        return None;
    };
    let raised = |r: &crate::infer::ink_runs::Run| {
        r.top <= h / 8
            && (r.bottom - r.top) * 3 >= h
            && r.bottom * 2 <= h
            && (r.right - r.left) * 8 >= h
            && (r.right - r.left) * 2 <= h
    };
    let baseline = a.bottom.max(b.bottom);
    if (body.bottom - body.top) * 3 < h * 2
        || !raised(a)
        || !raised(b)
        || a.bottom.abs_diff(b.bottom) > h / 10
        || b.left - a.left < h
        || (b.left - a.left) * 2 > h * 3
        || mark.top * 3 < baseline * 2
        || mark.bottom.abs_diff(baseline) > h / 8
        || (mark.right - mark.left) * 5 > h
        || (mark.bottom - mark.top) * 5 > h
        || (close.bottom - close.top) * 4 < h * 3
        || !curve(crop, close.left, close.right, false)
        || stop.top * 2 < h
        || (stop.right - stop.left) * 2 > h
        || stop.bottom * 4 < h * 3
    {
        return None;
    }
    Some(before.len()..prefix.len())
}

fn wrapped_curve(crop: &CroppedImage, before: &str, after: &str, opening: bool) -> bool {
    let (w, h) = (crop.width, crop.height);
    let index = before.chars().count();
    let pitch = w as f64 / (index + 1 + after.chars().count()) as f64;
    if h < 12
        || !(0.75..=1.2).contains(&(pitch / h as f64))
        || w.checked_mul(h).and_then(|n| n.checked_mul(3)) != Some(crop.data.len())
    {
        return false;
    }
    let occupied = |x| (0..h).any(|y| ink(crop, x, y));
    let mut x = ((index as f64 - 0.5) * pitch) as usize;
    let mut found = false;
    while x < w && (x as f64) < (index as f64 + 1.4) * pitch {
        if !occupied(x) {
            x += 1;
            continue;
        }
        let start = x;
        while x < w && occupied(x) {
            x += 1;
        }
        let center = (start + x) as f64 / (2.0 * pitch) - index as f64;
        let position = if opening {
            0.45..=1.25
        } else if after.is_empty() {
            0.5..=1.0
        } else {
            -0.2..=0.6
        };
        if !position.contains(&center) || !curve(crop, start, x, opening) {
            continue;
        }
        let left = (0..start).rev().take_while(|&a| !occupied(a)).count();
        let right = (x..w).take_while(|&a| !occupied(a)).count();
        let (outer, inner) = if opening {
            (left, right)
        } else {
            (right, left)
        };
        let margin = if after.is_empty() {
            w - x <= h / 6
        } else {
            (h / 2..=h).contains(&outer) && x + right < w
        };
        if margin && left < start && (1..=h / 4).contains(&inner) {
            if found {
                return false;
            }
            found = true;
        }
    }
    found
}

fn ink(crop: &CroppedImage, x: usize, y: usize) -> bool {
    let w = crop.width;
    let i = (y * w + x) * 3;
    crop.data[i..i + 3].iter().all(|&c| c < 160)
}

fn curve(crop: &CroppedImage, start: usize, end: usize, opening: bool) -> bool {
    let h = crop.height;
    let width = end - start;
    if !(0.16..=0.38).contains(&(width as f64 / h as f64)) {
        return false;
    }
    let edge =
        |y| (0..width).find(|&d| ink(crop, if opening { start + d } else { end - 1 - d }, y));
    let middle = (h * 2 / 5..h * 3 / 5).filter_map(edge).min();
    let upper = (0..h / 4).filter_map(edge).max();
    let lower = (h * 3 / 4..h).filter_map(edge).max();
    matches!((middle, upper, lower), (Some(m),Some(a),Some(b)) if m + (width/3).max(1) <= a.min(b))
}

pub(crate) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    let (before, rest) = text.split_once('(')?;
    let (inside, after) = rest.split_once(')')?;
    if inside.is_empty()
        || crop.height < 12
        || (crop.height < 16 && !after.is_empty())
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
        if !before.chars().any(japanese) || before.contains([')', '（', '）']) {
            return None;
        }
        if before.ends_with(|c: char| c.is_ascii_digit()) && numbered_label(crop, inside).is_some()
        {
            return Some(format!("{before}（{inside}）"));
        }
        let label = inside.strip_suffix(|c: char| c.is_ascii_digit());
        let kana_or_kanji = label.unwrap_or(inside);
        return (!kana_or_kanji.is_empty()
            && kana_or_kanji.chars().all(japanese)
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

// The label uses Japanese cells, but the final digits have their own pitch.
fn numbered_label(crop: &CroppedImage, inside: &str) -> Option<()> {
    let prefix = inside.trim_end_matches(|c: char| c.is_ascii_digit());
    let n = inside.len() - prefix.len();
    let label = prefix.strip_suffix(' ').unwrap_or(prefix);
    let cells = label.chars().count();
    if !(3..=6).contains(&n) || !(1..=6).contains(&cells) || !label.chars().all(japanese) {
        return None;
    }
    let h = crop.height;
    let runs = crate::infer::ink_runs::runs(crop);
    let (close, rest) = runs.split_last()?;
    let (left, digits) = rest.split_at(rest.len().checked_sub(n)?);
    let last = left.last()?;
    if !crate::infer::ink_runs::separated_digits(*last, digits, digits[0], h)
        || close.left - digits.last()?.right > h / 3
        || !curve(crop, close.left, close.right, false)
    {
        return None;
    }
    left.windows(3).rev().find(|p| {
        let open = p[1];
        let outer = open.left - p[0].right;
        let span = last.right - open.right;
        outer * 2 >= h
            && outer <= h
            && p[2].left - open.right <= h / 3
            && span * 10 >= 9 * cells * h
            && span * 10 <= (11 * cells + 3) * h
            && curve(crop, open.left, open.right, true)
    })?;
    Some(())
}

// At a cropped line end there is no outer margin after the closing mark.
// Locate the two curves locally instead of using the pitch of the entire line.
fn trailing_pair(crop: &CroppedImage, count: usize, numbered: bool) -> bool {
    let (w, h) = (crop.width, crop.height);
    if !(2..=6).contains(&count) || w < h * count {
        return false;
    }
    let ink = |x, y| ink(crop, x, y);
    let occupied = |x| (0..h).any(|y| ink(x, y));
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
                && curve(crop, start, end, true)
                && (outer * 10 >= h * 4 || inner() <= inner_limit)
            {
                return true;
            }
        } else {
            if w - end > h / 6 || !curve(crop, start, end, false) {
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
    fn wrapped_rows(h: usize, texts: &[&str]) -> (Vec<RecognizedLine>, Vec<PreparedLineCrop>) {
        let mut rows = vec![];
        let mut crops = vec![];
        for (i, text) in texts.iter().enumerate() {
            let mut crop = sample(text, h, [true; 2]);
            for (j, c) in text
                .chars()
                .enumerate()
                .filter(|(_, c)| matches!(c, '(' | ')'))
            {
                for (y, row) in crop.data.chunks_exact_mut(3 * crop.width).enumerate() {
                    let cell = &mut row[3 * j * h..3 * (j + 1) * h];
                    cell.fill(255);
                    let offset = h * 2 / 3 + y.abs_diff(h / 2) / 2;
                    let x = if c == '(' { offset } else { h - offset - 1 };
                    cell[3 * x..3 * x + 3].fill(0);
                }
            }
            let top = i * 2 * h;
            let bbox_xyxy = [0, top as i32, crop.width as i32, (top + h) as i32];
            rows.push(RecognizedLine {
                text: text.to_string(),
                bbox_xyxy,
                confidence: 1.,
                is_vertical: false,
            });
            crops.push(PreparedLineCrop {
                crop,
                bbox_xyxy,
                confidence: 1.,
                pred_char_count: 0.,
                is_vertical: false,
            });
        }
        (rows, crops)
    }

    #[test]
    fn raised_numbers_need_a_low_separator_and_two_confirmed_curves() {
        for case in 0..10 {
            let raw = match case {
                5 => "末１２・３)。",
                6 => "末３・５)。",
                7 => "末3、5)。",
                8 => "末3.5)。",
                9 => "末3・5)続",
                _ => "末3・5)。",
            };
            let (mut rows, mut crops) = wrapped_rows(24, &["記録(補足", raw]);
            rows[1].confidence = if case == 4 { 0.91 } else { 0.95 };
            if case == 3 {
                crops[0].crop.data.fill(255);
            }
            let image = &mut crops[1].crop;
            image.width = 94;
            image.data = vec![255; 94 * 24 * 3];
            let mut rect = |x: usize, y: usize, w: usize, h: usize| {
                for j in y..y + h {
                    image.data[(j * 94 + x) * 3..(j * 94 + x + w) * 3].fill(0);
                }
            };
            rect(0, 1, 18, 22);
            let top = if case == 2 { 9 } else { 0 };
            rect(24, top, 6, 10);
            rect(38, if case == 1 { 4 } else { 8 }, 3, 3);
            rect(54, top, 7, 10);
            for y in 1usize..23 {
                rect(68 + (11 - y.abs_diff(12)) / 2, y, 2, 1);
            }
            rect(84, 16, 6, 7);
            restore_wrapped(&mut rows, &crops);
            match case {
                0 | 7 => assert_eq!(rows[1].text, "末3、5）。"),
                6 => assert_eq!(rows[1].text, "末３、５）。"),
                _ => assert_eq!(rows[1].text, raw),
            }
            assert_eq!(
                rows[0].text,
                if matches!(case, 0 | 6 | 7) {
                    "記録（補足"
                } else {
                    "記録(補足"
                }
            );
        }
    }

    proptest! {
        #[test]
        fn wrapped_pair_preserves_rows(h in 12usize..56) {
            let (mut rows,crops)=wrapped_rows(h,&["案内(受付","時刻)変更"]);
            restore_wrapped(&mut rows,&crops);
            prop_assert_eq!(&rows[0].text,"案内（受付");
            prop_assert_eq!(&rows[1].text,"時刻）変更");
        }
    }

    #[test]
    fn compact_curves_still_require_a_bend_and_a_minimum_height() {
        let mut img = CroppedImage {
            width: 4,
            height: 12,
            data: vec![255; 4 * 12 * 3],
        };
        for row in img.data.chunks_exact_mut(12) {
            row[3..9].fill(0);
        }
        assert!(!curve(&img, 1, 3, true));
        for row in img.data.chunks_exact_mut(12).take(3) {
            row[3..6].fill(255);
        }
        for row in img.data.chunks_exact_mut(12).skip(9) {
            row[3..6].fill(255);
        }
        assert!(curve(&img, 1, 3, true));
        let (mut rows, crops) = wrapped_rows(11, &["案内(受付", "時刻)変更"]);
        restore_wrapped(&mut rows, &crops);
        assert_eq!(rows[0].text, "案内(受付");
    }

    #[test]
    fn wrapped_pair_requires_continuity_and_both_curves() {
        let (rows, crops) = wrapped_rows(32, &["案内(受付", "開始予定", "時刻)変更"]);
        let mut good = rows.clone();
        restore_wrapped(&mut good, &crops);
        assert_eq!(good[0].text, "案内（受付");
        assert_eq!(good[1], rows[1]);
        assert_eq!(good[2].text, "時刻）変更");
        for case in 0..9 {
            let mut input = rows.clone();
            let mut images = crops.clone();
            match case {
                0 => input[1].bbox_xyxy[0] += 100,
                1 => input[1].is_vertical = true,
                2 => input[1].text = "別（件）".into(),
                3 => images[2].crop = sample("時刻)変更", 32, [true; 2]),
                4 => images[0].crop.data.clear(),
                5 => input[0].text = "http(AB".into(),
                6 => input[2].confidence = 0.7,
                7 => input[0].text = "案内(受付(".into(),
                _ => {
                    images.pop();
                }
            }
            let before = input.clone();
            restore_wrapped(&mut input, &images);
            assert_eq!(before, input);
        }
    }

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
                row[x * 3..(x + if h < 16 { 1 } else { 2 }) * 3].fill(0);
            }
        }
        CroppedImage {
            width: w,
            height: h,
            data,
        }
    }

    #[test]
    fn trailing_digit_group_needs_both_curves_and_aligned_digits() {
        let image = |gap, mirror, short| {
            let crop = trailing(32, gap, mirror);
            let width = crop.width + 55;
            let mut data = vec![255; width * 32 * 3];
            for (y, row) in data.chunks_exact_mut(width * 3).enumerate() {
                let old = &crop.data[y * crop.width * 3..][..crop.width * 3];
                let cut = (crop.width - 12) * 3;
                row[..cut].copy_from_slice(&old[..cut]);
                row[cut + 165..].copy_from_slice(&old[cut..]);
                for i in 0..3 {
                    let x = crop.width - 5 + i * 18;
                    if (3..29).contains(&y) && !(short && i == 1 && y < 19) {
                        row[x * 3..(x + 13) * 3].fill(0);
                    }
                }
            }
            CroppedImage {
                width,
                height: 32,
                data,
            }
        };
        let good = image(22, true, false);
        for label in ["別表321", "別表 007"] {
            assert_eq!(
                restore(&format!("案内12({label})"), &good),
                Some(format!("案内12（{label}）"))
            );
        }
        for text in [
            "案内12(別表4321)",
            "案内12(別321)",
            "案内12(AB321)",
            "案内12 (別表321)",
            "案内12(別表32)",
        ] {
            assert_eq!(restore(text, &good), None, "{text}");
        }
        for bad in [
            image(5, true, false),
            image(22, false, false),
            image(22, true, true),
        ] {
            assert_eq!(restore("案内12(別表321)", &bad), None);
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
        fn trailing_curves_scale_with_the_line(h in 12usize..64) {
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
