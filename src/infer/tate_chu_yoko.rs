//! Horizontal letters and digits embedded in a vertical text column.
// Projection-based segmentation adapted from NDLOCR-Lite 2.0.0 (NDL, CC BY 4.0).
// https://github.com/ndl-lab/ndlocr-lite/blob/2.0.0/src/tcy_wrapper.py
use crate::infer::parseq::RecognizeResult;
use crate::pipeline::connect::RecognizedLine;
use crate::pipeline::crop::{BBox, CroppedImage, crop_rgb_u8};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    Horizontal,
    Vertical,
    ConfirmHorizontal,
    ConfirmVertical,
}

pub(crate) fn recover(
    base: &RecognizeResult,
    rgb: &[u8],
    width: usize,
    height: usize,
    threshold: u8,
    mut recognize: impl FnMut(&CroppedImage, Read) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    if width < 24 || height / width < 3 || width.checked_mul(height)?.checked_mul(3)? != rgb.len() {
        return None;
    }
    let ink =
        |pixel: &[u8]| pixel.iter().map(|&x| u16::from(x)).sum::<u16>() < u16::from(threshold) * 3;
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let min_gap = width.div_ceil(12);
    for (y, row) in rgb.chunks_exact(width * 3).enumerate() {
        if !row.chunks_exact(3).any(ink) {
            continue;
        }
        match blocks.last_mut() {
            Some((_, end)) if y - *end < min_gap => *end = y + 1,
            _ => blocks.push((y, y + 1)),
        }
    }
    let candidates = |keep_thin: bool| {
        blocks.windows(3).filter(move |window| {
            let (start, end) = window[1];
            let glyph_height = end - start;
            if glyph_height < (width / 8).max(3) || glyph_height * 4 > width * 3 {
                return false;
            }
            let mut counts = vec![0usize; width];
            for row in rgb[start * width * 3..end * width * 3].chunks_exact(width * 3) {
                for (count, pixel) in counts.iter_mut().zip(row.chunks_exact(3)) {
                    *count += usize::from(ink(pixel));
                }
            }
            let minimum = if keep_thin {
                0
            } else {
                counts.iter().copied().max().unwrap_or_default() / 10
            };
            let mut previously_occupied = false;
            let mut components = 0;
            for count in counts {
                let occupied = count > minimum;
                components += usize::from(occupied && !previously_occupied);
                previously_occupied = occupied;
            }
            (2..=4).contains(&components)
        })
    };
    // Retry without dropping thin strokes only if the usual projection found nothing.
    let mut candidates_iter = candidates(false).peekable();
    if candidates_iter.peek().is_none() {
        candidates_iter = candidates(true).peekable();
    }
    let [(_, preceding_end), (start, end), (following_start, _)] = *candidates_iter.next()? else {
        return None;
    };
    if candidates_iter.next().is_some() {
        return None;
    }
    let top = start - (start - preceding_end) / 2;
    let bottom = end + (following_start - end) / 2;
    if top <= width || height - bottom <= width {
        return None;
    }
    let mut read = |y0, y1, orientation| {
        let crop = crop_rgb_u8(rgb, width, height, BBox::new(0, y0, width, y1)).ok()?;
        recognize(&crop, orientation).ok()
    };
    let alphanumeric = |text: &str| {
        (2..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    let mut middle = read(top, bottom, Read::Horizontal)?;
    if !(0.0..=1.0).contains(&middle.mean_confidence) || !alphanumeric(&middle.text) {
        return None;
    }
    let mut disputed = false;
    if middle.mean_confidence < 0.95 {
        let tight = read(start, end, Read::Horizontal)?;
        if !(0.98..=1.0).contains(&tight.mean_confidence) || !alphanumeric(&tight.text) {
            return None;
        }
        disputed = tight.text != middle.text;
        if disputed {
            let pad = ((end - start) / 10)
                .max(1)
                .min(start - top)
                .min(bottom - end);
            let check = read(start - pad, end + pad, Read::ConfirmHorizontal)?;
            if check.text != tight.text || !(0.98..=1.0).contains(&check.mean_confidence) {
                return None;
            }
        }
        middle = tight;
    }
    let before = read(0, top, Read::Vertical)?;
    let after = read(bottom, height, Read::Vertical)?;
    if [&before, &after]
        .iter()
        .any(|r| r.text.chars().count() < 2 || !(0.9..=1.0).contains(&r.mean_confidence))
    {
        return None;
    }
    if base.text == before.text {
        // No suffix in the original to anchor the split. Require a second
        // recognizer to agree on both missing parts before extending the line.
        if disputed || before.mean_confidence < 0.95 || after.mean_confidence < 0.95 {
            return None;
        }
        for (start, end, pass, expected) in [
            (top, bottom, Read::ConfirmHorizontal, &middle),
            (bottom, height, Read::ConfirmVertical, &after),
        ] {
            let check = read(start, end, pass)?;
            if !(0.95..=1.0).contains(&check.mean_confidence) || check.text != expected.text {
                return None;
            }
        }
    } else {
        let original = base
            .text
            .strip_prefix(&before.text)?
            .strip_suffix(&after.text)?;
        if original.trim() == middle.text
            || original.chars().count() > 4
            || (original.chars().count() > 1
                && !original
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch.is_ascii_whitespace()))
        {
            return None;
        }
    }
    let parts = [&before, &middle, &after];
    let total: usize = parts.iter().map(|part| part.text.chars().count()).sum();
    let weighted: f32 = parts
        .iter()
        .map(|part| part.text.chars().count() as f32 * part.mean_confidence)
        .sum();
    Some(RecognizeResult {
        text: format!("{}{}{}", before.text, middle.text, after.text),
        mean_confidence: weighted / total as f32,
    })
}

/// Plan against the original rows so two numbers cannot claim the same column fragment.
pub(crate) fn join_fragments(rows: &mut Vec<RecognizedLine>) {
    let mut claims = vec![0; rows.len()];
    let mut plans = Vec::new();
    for (i, middle) in rows.iter().enumerate() {
        if middle.is_vertical
            || !(2..=4).contains(&middle.text.len())
            || !middle.text.bytes().all(|b| b.is_ascii_alphanumeric())
            || !(0.95..=1.0).contains(&middle.confidence)
        {
            continue;
        }
        if let Some((indices, joined)) = column_plan(rows, i) {
            for &index in &indices {
                claims[index] += 1;
            }
            plans.push((indices, joined));
        }
    }
    let mut keep = vec![true; rows.len()];
    for (indices, joined) in plans {
        if indices.iter().all(|&i| claims[i] == 1) {
            rows[indices[0]] = joined;
            for &i in &indices[1..] {
                keep[i] = false;
            }
        }
    }
    let mut flags = keep.into_iter();
    rows.retain(|_| flags.next().unwrap());
}

fn column_plan(rows: &[RecognizedLine], middle: usize) -> Option<(Vec<usize>, RecognizedLine)> {
    let number = &rows[middle];
    let [x, y, r, b] = number.bbox_xyxy.map(i64::from);
    if b <= y || r - x < b - y {
        return None;
    }
    let mut above = None;
    let mut below = None;
    for (i, row) in rows.iter().enumerate() {
        if !row.is_vertical
            || !(0.95..=1.0).contains(&row.confidence)
            || row.text.chars().count() < 2
        {
            continue;
        }
        let [left, top, right, bottom] = row.bbox_xyxy.map(i64::from);
        let w = right - left;
        if left > x
            || right < r
            || w > 2 * (r - x)
            || bottom - top < 2 * w
            || 4 * (x + r - left - right).abs() > w
            || 4 * (b - y) > 3 * w
        {
            continue;
        }
        let (slot, gap) = if bottom <= y {
            (&mut above, y - bottom)
        } else {
            (&mut below, top - b)
        };
        if gap * 4 >= w && gap <= w && slot.replace(i).is_some() {
            return None;
        }
    }
    let (a, z) = (above?, below?);
    let (first, last) = (&rows[a], &rows[z]);
    let [left, top_y, right, _] = first.bbox_xyxy;
    let [lower_left, _, lower_right, bottom_y] = last.bbox_xyxy;
    let bounds = [
        left.min(lower_left),
        top_y,
        right.max(lower_right),
        bottom_y,
    ];
    let tolerance = (i64::from(bounds[2]) - i64::from(bounds[0])) / 8;
    if i64::from(left.abs_diff(lower_left)) > tolerance
        || i64::from(right.abs_diff(lower_right)) > tolerance
    {
        return None;
    }
    let mut joined = RecognizedLine {
        bbox_xyxy: bounds,
        text: format!("{}{}{}", first.text, number.text, last.text),
        confidence: first.confidence.min(number.confidence).min(last.confidence),
        is_vertical: true,
    };
    let mut indices = vec![a, middle, z];
    for (i, row) in rows.iter().enumerate() {
        let [left, top, right, bottom] = row.bbox_xyxy;
        if indices.contains(&i)
            || right <= bounds[0]
            || left >= bounds[2]
            || bottom <= top_y
            || top >= bottom_y
        {
            continue;
        }
        // A corroborating parent may omit the embedded group, but cannot contradict it.
        if indices.len() != 3
            || !row.is_vertical
            || (row.text != joined.text
                && row.text.strip_prefix(&first.text) != Some(last.text.as_str()))
            || !(0.95..=1.0).contains(&row.confidence)
            || row
                .bbox_xyxy
                .iter()
                .zip(bounds)
                .any(|(&u, v)| i64::from(u.abs_diff(v)) > tolerance)
        {
            return None;
        }
        indices.push(i);
        if row.text == joined.text {
            joined = row.clone();
        }
    }
    Some((indices, joined))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column() -> Vec<u8> {
        let mut rgb = vec![255; 40 * 120 * 3];
        for (x0, x1, y0, y1) in [
            (4, 36, 3, 37),
            (8, 15, 49, 69),
            (22, 30, 49, 69),
            (4, 36, 83, 117),
        ] {
            for y in y0..y1 {
                for x in x0..x1 {
                    let pixel = (y * 40 + x) * 3;
                    rgb[pixel..pixel + 3].fill(0);
                }
            }
        }
        rgb
    }

    fn rec(text: &str, mean_confidence: f32) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence,
        }
    }

    #[test]
    fn upright_alphanumerics_replace_only_the_embedded_span() {
        let mut calls = Vec::new();
        let result = recover(
            &rec("案内1月号", 0.99),
            &column(),
            40,
            120,
            220,
            |_, orientation| {
                calls.push(orientation);
                Ok(match calls.len() {
                    1 => rec("12", 0.99),
                    2 => rec("案内", 0.97),
                    _ => rec("月号", 0.99),
                })
            },
        );
        assert_eq!(result.unwrap().text, "案内12月号");
        assert_eq!(calls, [Read::Horizontal, Read::Vertical, Read::Vertical]);
    }

    #[test]
    fn narrow_crop_needs_high_confidence_and_corroboration() {
        for (retry, score, accept) in [("X3", 0.99, true), ("Y3", 0.99, false), ("X3", 0.97, false)]
        {
            let mut calls = 0;
            let result = recover(
                &rec("案内記号", 0.99),
                &column(),
                40,
                120,
                220,
                |crop, pass| {
                    calls += 1;
                    Ok(match calls {
                        1 => rec("X3", 0.75),
                        2 => {
                            assert_eq!(pass, Read::Horizontal);
                            assert_eq!(crop.height, 20);
                            rec(retry, score)
                        }
                        3 => rec("案内", 0.99),
                        _ => rec("記号", 0.99),
                    })
                },
            );
            assert_eq!(
                result.map(|r| r.text),
                accept.then(|| "案内X3記号".to_owned())
            );
        }
    }

    #[test]
    fn disagreement_requires_an_independent_read_with_a_small_margin() {
        for (confirmed, score, expected) in
            [("A7", 0.99, true), ("AB", 0.99, false), ("A7", 0.96, false)]
        {
            let mut n = 0;
            let result = recover(
                &rec("案内記号", 0.99),
                &column(),
                40,
                120,
                220,
                |crop, pass| {
                    n += 1;
                    Ok(match n {
                        1 => rec("AB", 0.72),
                        2 => rec("A7", 0.99),
                        3 => {
                            assert_eq!(pass, Read::ConfirmHorizontal);
                            assert_eq!(crop.height, 24);
                            rec(confirmed, score)
                        }
                        4 => rec("案内", 0.99),
                        _ => rec("記号", 0.99),
                    })
                },
            );
            assert_eq!(
                result.map(|r| r.text),
                expected.then(|| "案内A7記号".to_owned())
            );
        }
    }

    #[test]
    fn thin_bridges_may_split_two_glyphs_into_more_than_four_strokes() {
        let mut image = column();
        for y in 49..69 {
            for x in [10, 12, 25] {
                if y != 49 && y != 68 {
                    let p = (y * 40 + x) * 3;
                    image[p..p + 3].fill(255);
                }
            }
        }
        let mut reads = ["XY", "案内", "記号"].into_iter();
        let result = recover(
            &rec("案内の記号", 0.99),
            &image,
            40,
            120,
            220,
            |_, _| Ok(rec(reads.next().unwrap(), 0.99)),
        );
        assert_eq!(result.unwrap().text, "案内XY記号");
    }

    #[test]
    fn truncated_column_requires_confirmation_of_both_missing_parts() {
        for (number, suffix, score, accepted) in [
            ("12", "月号", 0.99, true),
            ("13", "月号", 0.99, false),
            ("12", "月刊", 0.99, false),
            ("12", "月号", 0.88, false),
        ] {
            let mut readings = ["12", "案内", "月号", number, suffix].into_iter();
            let result = recover(&rec("案内", 0.99), &column(), 40, 120, 220, |_, _| {
                let value = readings.next().unwrap();
                Ok(rec(value, if readings.len() == 0 { score } else { 0.99 }))
            });
            assert_eq!(
                result.map(|r| r.text),
                accepted.then(|| "案内12月号".to_owned())
            );
        }
    }

    #[test]
    fn adjacent_vertical_text_must_agree_and_plain_columns_need_no_retry() {
        let mut calls = 0;
        assert!(
            recover(
                &rec("案内6月号", 0.99),
                &column(),
                40,
                120,
                220,
                |_, _| {
                    calls += 1;
                    Ok(match calls {
                        1 => rec("12", 0.99),
                        2 => rec("参考", 0.99),
                        _ => rec("月号", 0.99),
                    })
                }
            )
            .is_none()
        );
        let mut plain = column();
        for y in 45..74 {
            let a = (y * 40 + 8) * 3;
            let b = (y * 40 + 31) * 3;
            plain[a..b].fill(0);
        }
        assert!(
            recover(
                &rec("案内の月号", 0.99),
                &plain,
                40,
                120,
                220,
                |_, _| {
                    panic!("a tall, connected glyph must not trigger re-recognition");
                }
            )
            .is_none()
        );
    }
}

#[cfg(test)]
mod fragment_tests {
    use super::join_fragments;
    use crate::pipeline::connect::RecognizedLine;

    fn line(text: &str, bbox_xyxy: [i32; 4], is_vertical: bool) -> RecognizedLine {
        RecognizedLine {
            text: text.into(),
            bbox_xyxy,
            confidence: 0.99,
            is_vertical,
        }
    }

    fn split() -> Vec<RecognizedLine> {
        vec![
            line("年度版", [10, 210, 50, 345], true),
            line("案内書", [10, 10, 50, 150], true),
            line("23", [15, 174, 45, 186], false),
        ]
    }

    #[test]
    fn assembles_in_reading_order_and_keeps_the_next_column() {
        let neighbor = line("別の列", [65, 10, 105, 345], true);
        let mut rows = split();
        rows.push(neighbor.clone());
        join_fragments(&mut rows);
        assert_eq!(rows.len(), 2);
        assert!(rows.contains(&neighbor));
        assert!(rows.contains(&line("案内書23年度版", [10, 10, 50, 345], true)));
    }

    #[test]
    fn retains_the_matching_whole_column_only_once_in_any_position() {
        let parent = line("案内書23年度版", [11, 9, 51, 344], true);
        for i in 0..4 {
            let mut rows = split();
            rows.insert(i, parent.clone());
            join_fragments(&mut rows);
            assert_eq!(rows, [parent.clone()]);
        }
    }

    proptest::proptest! {
        #[test]
        fn parent_missing_only_the_number_is_restored_at_any_scale(
            scale in 1..16i32, offset in 0..5000i32, position in 0..4usize,
            digits in "[0-9]{2,4}"
        ) {
            let mut rows = split();
            rows[2].text = digits.clone();
            rows.insert(position, line("案内書年度版", [10,10,50,345],true));
            for row in &mut rows {
                row.bbox_xyxy = row.bbox_xyxy.map(|v| v*scale + offset);
            }
            join_fragments(&mut rows);
            proptest::prop_assert_eq!(rows.len(),1);
            proptest::prop_assert_eq!(&rows[0].text, &format!("案内書{}年度版", digits));
        }
    }

    #[test]
    fn two_numbers_sharing_a_vertical_fragment_are_ambiguous() {
        let mut rows = split();
        rows.push(line("45", [15, 369, 45, 381], false));
        rows.push(line("追加分", [10, 405, 50, 540], true));
        let original = rows.clone();
        join_fragments(&mut rows);
        assert_eq!(rows, original);
    }

    #[test]
    fn preserves_conflicting_readings_and_ambiguous_geometry() {
        for extra in [
            line("案内書32年度版", [10, 10, 50, 345], true),
            line("別紙", [12, 13, 48, 151], true),
            line("AB", [14, 173, 45, 187], false),
            line("脚注", [42, 158, 80, 202], false),
        ] {
            let mut rows = split();
            rows.push(extra);
            let original = rows.clone();
            join_fragments(&mut rows);
            assert_eq!(rows, original);
        }
        for middle in [
            line("9", [15, 174, 45, 186], false),
            line("番号", [15, 174, 45, 186], false),
            line("12", [25, 174, 55, 186], false),
            line("12", [15, 151, 45, 163], false),
            line("12", [15, 174, 45, 186], true),
            RecognizedLine {
                confidence: 0.89,
                ..line("12", [15, 174, 45, 186], false)
            },
        ] {
            let mut rows = split();
            rows[2] = middle;
            let original = rows.clone();
            join_fragments(&mut rows);
            assert_eq!(rows, original);
        }
    }
}
