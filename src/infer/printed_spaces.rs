//! Recover internal spaces supported by blank columns in horizontal Japanese print.
mod fields;
mod numbers;
use crate::pipeline::crop::CroppedImage;

fn japanese(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '一'..='鿿' | '々')
}

pub(crate) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    let (w, h) = (crop.width, crop.height);
    if h < 12 || w / h < 2 || w.checked_mul(h)?.checked_mul(3)? != crop.data.len() {
        return None;
    }
    if let Some(spaced) = fields::restore(text, crop).or_else(|| labeled_link(text, crop)) {
        return Some(spaced);
    }
    let restored = restore_groups(text, crop);
    numbers::integers(restored.as_deref().unwrap_or(text), crop).or(restored)
}

// A weaker row still needs its own pixel evidence. Only stronger, independent
// rows may confirm it, so a repair never becomes a vote for another repair.
pub(crate) fn restore_repeated(
    crops: &[crate::app::PreparedLineCrop],
    lines: &mut [crate::infer::parseq::RecognizeResult],
    isolated: &[bool],
) {
    let mut counts = std::collections::HashMap::new();
    for ((crop, line), &alone) in crops.iter().zip(lines.iter()).zip(isolated) {
        if alone
            && !crop.is_vertical
            && (0.98..=1.0).contains(&line.mean_confidence)
            && line.text.matches(' ').nth(1).is_some()
        {
            *counts.entry(line.text.clone()).or_insert(0usize) += 1;
        }
    }
    if !counts.values().any(|&n| n >= 2) {
        return;
    }
    for ((crop, line), &alone) in crops.iter().zip(lines).zip(isolated) {
        if alone
            && !crop.is_vertical
            && (0.95..0.98).contains(&line.mean_confidence)
            && !line.text.contains(' ')
            && let Some(candidate) = restore(&line.text, &crop.crop)
            && counts.get(&candidate).is_some_and(|&n| n >= 2)
            && candidate.replace(' ', "") == line.text
        {
            line.text = candidate;
        }
    }
}

fn restore_groups(text: &str, crop: &CroppedImage) -> Option<String> {
    let (w, h) = (crop.width, crop.height);
    let first = text.chars().next()?;
    let marker = matches!(first, '●' | '•' | '・' | '①'..='⑳');
    if marker || text.contains('.') {
        let marked = if marker {
            list_marker(text, crop, first)
        } else {
            None
        };
        if text.contains('.') {
            return numbers::decimals(marked.as_deref().unwrap_or(text), crop).or(marked);
        }
        return marked;
    }
    let mixed = text
        .chars()
        .any(|c| c.is_ascii_alphabetic() || matches!(c, ' ' | '('));
    if h < 16
        || !text.chars().any(japanese)
        || (!mixed
            && !text
                .chars()
                .all(|c| japanese(c) || c.is_ascii_digit() || "、。－-（）".contains(c)))
    {
        return None;
    }
    if mixed {
        let body = if let Some((before, tail)) = text.split_once('(') {
            let note = tail.strip_suffix(')')?;
            if note.is_empty() || !note.chars().all(japanese) {
                return None;
            }
            before
        } else {
            text
        };
        if !body
            .chars()
            .all(|c| japanese(c) || c.is_ascii_alphabetic() || c == ' ')
        {
            return None;
        }
    }
    let ink: Vec<bool> = (0..w)
        .map(|x| {
            (0..h).any(|y| {
                let i = (y * w + x) * 3;
                crop.data[i..i + 3].iter().all(|&c| c < 160)
            })
        })
        .collect();
    if mixed {
        return mixed_columns(text, &ink, h);
    }
    let mut start = ink.iter().position(|&v| v)?;
    let mut x = start;
    let mut rest = text;
    let mut output = String::new();
    while x < w {
        if ink[x] {
            x += 1;
            continue;
        }
        let end = x;
        while x < w && !ink[x] {
            x += 1;
        }
        if x - end < h {
            continue;
        }
        if x == w || x - end > h * 5 / 2 {
            break;
        }
        let span = &ink[start..end];
        let count = if output.is_empty()
            && rest.starts_with(|c: char| c.is_ascii_digit())
            && span.len() * 5 < h * 4
        {
            1
        } else {
            let Some(n) = cell_count(span, h)
                .filter(|&n| rest.chars().take(n).all(japanese))
                .or_else(|| suffix_boundary(rest, span.len(), &ink[x..], h))
            else {
                break;
            };
            n
        };
        let Some((at, next)) = rest.char_indices().nth(count) else {
            break;
        };
        if !japanese(next) {
            break;
        }
        output.push_str(&rest[..at]);
        output.push(' ');
        rest = &rest[at..];
        start = x;
    }
    if output.is_empty() {
        return None;
    }
    output.push_str(rest);
    Some(output)
}

// The leading mark must be a single compact group separated from the text.
// A small Japanese middle dot alone is not evidence of a list.
fn list_marker(text: &str, crop: &CroppedImage, mut mark: char) -> Option<String> {
    let body = &text[mark.len_utf8()..];
    if !body.chars().next()?.is_alphanumeric() || !body.chars().any(japanese) {
        return None;
    }
    let h = crop.height;
    let ink = |x: usize, y: usize| {
        let i = (y * crop.width + x) * 3;
        crop.data[i..i + 3].iter().all(|&v| v < 160)
    };
    let occupied = |&x: &usize| (0..h).any(|y| ink(x, y));
    let mut columns = 0..crop.width.min(4 * h);
    let left = columns.find(occupied)?;
    let end = columns.find(|x| !occupied(x))?;
    let gap = columns.find(occupied)? - end;
    if gap * 2 < h || gap > h * 2 {
        return None;
    }
    let size = match mark {
        '①'..='⑳' => 0.7..=1.15,
        '●' => 0.45..=1.0,
        '・' if gap < h => return None,
        _ => 0.27..=0.5,
    };
    let width = end - left;
    if !size.contains(&(width as f64 / h as f64)) {
        return None;
    }
    let (mut top, mut bottom, mut area) = (h, 0, 0);
    for y in 0..h {
        for x in left..end {
            if ink(x, y) {
                top = top.min(y);
                bottom = y + 1;
                area += 1;
            }
        }
    }
    let height = bottom - top;
    if !size.contains(&(height as f64 / h as f64)) || (top + bottom).abs_diff(h) > h / 3 {
        return None;
    }
    if mark == '・' {
        if area * 5 < width * height * 3 || width.abs_diff(height) > h / 8 {
            return None;
        }
        mark = '•';
    }
    Some(format!("{mark} {body}"))
}

// Mixed digit widths make the left group's cell count ambiguous. Use the
// last Japanese group only when its boundary also fits the preceding text.
fn suffix_boundary(text: &str, left: usize, tail: &[bool], h: usize) -> Option<usize> {
    let end = tail.iter().rposition(|&v| v)? + 1;
    let tail = &tail[..end];
    if tail.len() > 6 * h + h / 2 || tail.split(|&v| v).any(|gap| gap.len() >= h) {
        return None;
    }
    let n = cell_count(tail, h)?;
    if n > 6 {
        return None;
    }
    let (at, _) = text.char_indices().rev().nth(n - 1)?;
    let (prefix, suffix) = text.split_at(at);
    if !suffix.chars().all(japanese) {
        return None;
    }
    let mut digits = 0;
    let mut wide = 0;
    for c in prefix.chars() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if japanese(c) || c == '－' {
            wide += 1;
        } else {
            return None;
        }
    }
    let cells = left as f64 / h as f64;
    if digits < 2
        || !prefix.chars().any(japanese)
        || cells < 0.82 * wide as f64 + 0.4 * digits as f64
        || cells > 1.13 * (wide + digits) as f64
    {
        return None;
    }
    Some(wide + digits)
}

// For mixed scripts, require every gap to agree with the character grid,
// including boundaries whose spaces were already recognized.
fn mixed_columns(text: &str, ink: &[bool], h: usize) -> Option<String> {
    let mut chars = text.chars().peekable();
    let mut start = ink.iter().position(|&v| v)?;
    let mut out = String::new();
    let mut pitch = None;
    loop {
        let mut end = start;
        let mut next = start;
        while next < ink.len() {
            if ink[next] {
                if next - end >= h {
                    break;
                }
                end = next + 1;
            }
            next += 1;
        }
        if next < ink.len() && next - end > h * 5 / 2 {
            return None;
        }
        let span = &ink[start..end];
        let count = grid_cells(span, pitch.unwrap_or(h), 16)?;
        let advance = (span.len() + count / 2) / count;
        if advance.abs_diff(*pitch.get_or_insert(advance)) > h / 8 {
            return None;
        }
        let first = out.is_empty();
        if !first {
            chars.next_if_eq(&' ');
            out.push(' ');
        }
        for _ in 0..count {
            let c = chars.next()?;
            if c == ' ' || (first && !japanese(c)) {
                return None;
            }
            out.push(c);
        }
        if next == ink.len() {
            return (chars.next().is_none() && out != text).then_some(out);
        }
        start = next;
    }
}

// Check pitch only over short spans to limit accumulated alignment error.
fn cell_count(ink: &[bool], height: usize) -> Option<usize> {
    grid_cells(ink, height, 10)
}

fn grid_cells(ink: &[bool], height: usize, limit: usize) -> Option<usize> {
    let n = (ink.len() + height / 2) / height;
    // A single isolated glyph can be part of a widely tracked heading.
    if !(2..=limit).contains(&n) {
        return None;
    }
    let pitch = ink.len() as f64 / n as f64;
    if !(0.82..=1.13).contains(&(pitch / height as f64)) {
        return None;
    }
    for i in 0..n {
        let left = i * ink.len() / n;
        let right = (i + 1) * ink.len() / n;
        let margin = height / 8;
        if !ink[left + margin..right - margin].contains(&true)
            || (i > 0 && !ink[left - margin..=left + margin].contains(&false))
        {
            return None;
        }
    }
    Some(n)
}

fn labeled_link(text: &str, crop: &CroppedImage) -> Option<String> {
    let (label, link) = text.split_once(':')?;
    let address = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))?;
    if !(2..=8).contains(&label.len())
        || !label.bytes().all(|b| b.is_ascii_uppercase())
        || address.is_empty()
        || address.contains(char::is_whitespace)
    {
        return None;
    }
    // A blue hyperlink can have a saturated channel even on solid strokes.
    let ink = |p: &[u8]| u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]) < 3 * 160;
    let runs = crate::infer::ink_runs::runs_with(crop, ink);
    let n = label.len();
    let first = runs.get(n + 1)?;
    let colon = runs[n];
    let h = crop.height;
    let gap = first.left - colon.right;
    if gap * 5 < h * 2
        || gap * 4 > h * 3
        || first.bottom - first.top < h * 3 / 5
        || (colon.right - colon.left) * 5 > h
        || (colon.bottom - colon.top) * 3 < h
        || runs[..n].iter().any(|r| (r.bottom - r.top) * 5 < h * 3)
        || runs[..=n]
            .windows(2)
            .any(|p| (p[1].left - p[0].right) * 2 > gap)
    {
        return None;
    }
    let middle = (colon.top + colon.bottom) / 2;
    let row = middle * crop.width;
    if crop.data[(row + colon.left) * 3..(row + colon.right) * 3]
        .chunks_exact(3)
        .any(ink)
    {
        return None;
    }
    Some(format!("{label}: {link}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    #[test]
    fn repeated_spacing_requires_two_strong_rows_and_local_gaps() {
        use crate::{app::PreparedLineCrop, infer::parseq::RecognizeResult};
        let crop = sample(&[9, 43, 29, 3, 30, 38, 28, 4, 29, 3, 29], 32);
        let rows: Vec<_> = (0..4)
            .map(|i| PreparedLineCrop {
                crop: crop.clone(),
                bbox_xyxy: [0, 50 * i, crop.width as i32, 50 * i + 32],
                confidence: 1.,
                pred_char_count: 0.,
                is_vertical: false,
            })
            .collect();
        let base: Vec<_> = (0..4)
            .map(|i| RecognizeResult {
                text: if i % 2 == 0 {
                    "2受付北入口"
                } else {
                    "2 受付 北入口"
                }
                .to_owned(),
                mean_confidence: if i % 2 == 0 { 0.97 } else { 0.99 },
            })
            .collect();
        let mut good = base.clone();
        restore_repeated(&rows, &mut good, &[true; 4]);
        assert!(good.iter().all(|l| l.text == "2 受付 北入口"));
        for case in 0..7 {
            let mut crops = rows.clone();
            let mut lines = base.clone();
            let mut isolated = [true; 4];
            match case {
                0 => lines[1].mean_confidence = 0.97,
                1 => lines[3].text = "2 受付南 入口".into(),
                2 => crops[0].crop.data.fill(255),
                3 => crops[0].is_vertical = true,
                4 => isolated[1] = false,
                5 => lines[0].mean_confidence = 0.94,
                _ => isolated[0] = false,
            }
            restore_repeated(&crops, &mut lines, &isolated);
            assert_eq!(lines[0].text, "2受付北入口", "case {case}");
        }
    }

    fn sample(widths: &[usize], h: usize) -> CroppedImage {
        let mut row = Vec::new();
        for (i, &w) in widths.iter().enumerate() {
            row.extend(vec![if i % 2 == 0 { 0 } else { 255 }; w * 3]);
        }
        CroppedImage {
            width: row.len() / 3,
            height: h,
            data: row.repeat(h),
        }
    }

    #[test]
    fn link_space_requires_a_colon_and_a_visible_gap_before_the_first_letter() {
        let line = |gap, dots, color: [u8; 3]| {
            let mut crop = sample(&[12, 3, 11, 3, 10, 3, 2, gap, 9, 2, 120], 20);
            for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
                if dots && !matches!(y, 5..=7 | 14..=16) {
                    row[42 * 3..44 * 3].fill(255);
                }
                for px in row[(44 + gap) * 3..].chunks_exact_mut(3) {
                    if px[0] == 0 {
                        px.copy_from_slice(&color);
                    }
                }
            }
            crop
        };
        let text = "DOC:https://a.jp/x:y";
        for color in [[0; 3], [0, 90, 255]] {
            let crop = line(9, true, color);
            assert_eq!(
                restore(text, &crop).as_deref(),
                Some("DOC: https://a.jp/x:y")
            );
            assert_eq!(
                restore("REF:http://a.jp", &crop).as_deref(),
                Some("REF: http://a.jp")
            );
            for other in [
                "DOC: https://a.jp",
                "https://a.jp",
                "DOC:x",
                "AB:https://a.jp",
            ] {
                assert_eq!(restore(other, &crop), None);
            }
            assert_eq!(restore(text, &line(4, true, color)), None);
            assert_eq!(restore(text, &line(9, false, color)), None);
        }
        assert_eq!(restore(text, &line(9, true, [255; 3])), None);
    }

    #[test]
    fn mixed_columns_require_consistent_cells_and_preserve_existing_spaces() {
        let crop = sample(&[30, 2, 30, 38, 30, 2, 30, 38, 30, 2, 30, 2, 30, 2, 30], 32);
        for (text, expected) in [
            ("会場ABWest", "会場 AB West"),
            ("会場北口(東館)", "会場 北口 (東館)"),
            ("会場北口 東棟入口", "会場 北口 東棟入口"),
        ] {
            assert_eq!(restore(text, &crop).as_deref(), Some(expected));
            assert_eq!(restore(expected, &crop), None);
        }
        for text in [
            "会場AB東館",
            "会場AB東棟入口前",
            "AB会場東棟入口",
            "会場北口(東館前",
            "会場北口東 棟入口",
            "会場北口  東棟入口",
            "会場12AB入口",
        ] {
            assert_eq!(restore(text, &crop), None, "{text}");
        }
    }

    #[test]
    fn padded_rows_use_the_leading_grid_for_long_latin_groups() {
        let crop = sample(
            &[
                30, 2, 30, 2, 30, 38, 28, 4, 28, 4, 28, 4, 28, 4, 28, 4, 28, 4, 28, 40, 30, 2, 30,
            ],
            34,
        );
        assert_eq!(
            restore("案内所Central本館", &crop).as_deref(),
            Some("案内所 Central 本館")
        );
    }

    fn marker(h: usize, size: usize, gap: usize) -> CroppedImage {
        let mut crop = sample(&[size, gap, h, 2, h], h);
        for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
            if !(h / 2 - size / 2..h / 2 - size / 2 + size).contains(&y) {
                row[..size * 3].fill(255);
            }
        }
        crop
    }

    fn decimal(left: usize, right: usize, baseline: usize) -> CroppedImage {
        let mut crop = sample(&[20, left, 11, 3, 3, 3, 11, right, 20], 24);
        for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
            if !(3..21).contains(&y) {
                row[(20 + left) * 3..(51 + left) * 3].fill(255);
            }
            if !(baseline..baseline + 3).contains(&y) {
                row[(34 + left) * 3..(37 + left) * 3].fill(255);
            }
        }
        crop
    }

    fn grouped_number(n: usize, gap: usize) -> CroppedImage {
        let mut widths = vec![22, gap];
        for _ in 0..n {
            widths.extend([10, 3]);
        }
        *widths.last_mut().unwrap() = gap;
        widths.push(22);
        let mut crop = sample(&widths, 24);
        let end = crop.width - 22;
        for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
            if !(3..21).contains(&y) {
                row[22 * 3..end * 3].fill(255);
            }
        }
        crop
    }

    #[test]
    fn small_print_keeps_only_well_separated_markers_and_numbers() {
        for h in 12..16 {
            assert_eq!(
                restore("●項目", &marker(h, 8, 9)).as_deref(),
                Some("● 項目")
            );
            assert_eq!(restore("●項目", &marker(h, 8, 4)), None);
            assert_eq!(restore("一二三", &sample(&[h, h, h, 2, h], h)), None);
        }
        assert_eq!(restore("●項目", &marker(11, 8, 9)), None);
        let half = |large: CroppedImage| {
            let mut data = vec![];
            for row in large.data.chunks_exact(large.width * 3).step_by(2) {
                for px in row.chunks_exact(3).step_by(2) {
                    data.extend_from_slice(px);
                }
            }
            CroppedImage {
                width: large.width.div_ceil(2),
                height: 12,
                data,
            }
        };
        assert_eq!(
            restore("値2.5倍", &half(decimal(10, 10, 18))).as_deref(),
            Some("値 2.5 倍")
        );
        assert_eq!(restore("値2.5倍", &half(decimal(10, 10, 10))), None);
        assert_eq!(
            restore("計123件", &half(grouped_number(3, 10))).as_deref(),
            Some("計 123 件")
        );
    }

    #[test]
    fn quoted_numbers_keep_the_closing_mark_close_and_the_dash_separate() {
        let mut quote = grouped_number(4, 10);
        let end = quote.width - 22;
        for row in quote.data.chunks_exact_mut(3 * quote.width) {
            row[(end - 7) * 3..].fill(255);
            row[(end - 7) * 3..(end + 2) * 3].fill(0);
        }
        assert_eq!(
            restore("『年鑑2024』", &quote).as_deref(),
            Some("『年鑑 2024』")
        );
        assert_eq!(
            restore("「記録1999」", &quote).as_deref(),
            Some("「記録 1999」")
        );
        assert_eq!(restore("「年鑑2024』", &quote), None);
        assert_eq!(restore("『年鑑 2024』", &quote), None);
        let mut dash = grouped_number(4, 10);
        assert_eq!(restore("『年鑑2024-解説", &dash), None);
        for (y, row) in dash.data.chunks_exact_mut(3 * dash.width).enumerate() {
            if !(11..13).contains(&y) {
                row[(dash.width - 22) * 3..].fill(255);
            }
        }
        assert_eq!(
            restore("『年鑑2024-解説", &dash).as_deref(),
            Some("『年鑑 2024 -解説")
        );
        for bad in [
            "『年鑑2024-01",
            "『年鑑2024-",
            "『年鑑2024-AB",
            "番号2024-解説",
            "『年鑑2024』",
        ] {
            assert_eq!(restore(bad, &dash), None);
        }
    }

    #[test]
    fn range_needs_two_digit_groups_and_a_low_centered_mark() {
        let range = |top: usize| {
            let mut crop = sample(
                &[
                    22, 10, 10, 3, 10, 3, 10, 3, 10, 4, 20, 4, 10, 3, 10, 3, 10, 3, 10, 10, 22,
                ],
                24,
            );
            for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
                if !(3..21).contains(&y) {
                    row[32 * 3..(crop.width - 32) * 3].fill(255);
                }
                if !(top..top + 5).contains(&y) {
                    row[85 * 3..105 * 3].fill(255);
                }
            }
            crop
        };
        assert_eq!(
            restore("調査2011～2021年", &range(9)).as_deref(),
            Some("調査 2011～2021 年")
        );
        assert_eq!(restore("調査2011～2021年", &range(15)), None);
        for text in [
            "調査2011-2021年",
            "調査2011～202年",
            "調査2011～20210年",
            "調査2011～2021A",
            "調査 2011～2021 年",
        ] {
            assert_eq!(restore(text, &range(9)), None);
        }
    }

    #[test]
    fn short_numbers_need_long_digit_support_on_the_same_baseline() {
        let scene = |gap: usize, lower: usize| {
            let mut crop = sample(&[10, 3, 10, 3, 10, 9, 22, gap, 10, 3, 10, 9, 22], 24);
            for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
                if !(3..21).contains(&y) {
                    row[..36 * 3].fill(255);
                }
                if !(3 + lower..21 + lower).contains(&y) {
                    row[(67 + gap) * 3..(90 + gap) * 3].fill(255);
                }
            }
            crop
        };
        assert_eq!(
            restore("123組45名", &scene(9, 0)).as_deref(),
            Some("123 組 45 名")
        );
        for img in [scene(9, 3), scene(4, 0)] {
            assert_eq!(restore("123組45名", &img).as_deref(), Some("123 組45名"));
        }
        assert_eq!(
            restore("123組45名と67名", &scene(9, 0)).as_deref(),
            Some("123 組45名と67名")
        );
        assert_eq!(restore("計45名", &grouped_number(2, 10)), None);
        assert_eq!(
            restore("123組45.6名", &scene(9, 0)).as_deref(),
            Some("123 組45.6名")
        );
    }

    #[test]
    fn standalone_integer_is_not_a_spacing_candidate() {
        let mut crop = sample(&[10, 3, 10, 3, 10, 3, 10], 24);
        for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
            if !(3..21).contains(&y) {
                row.fill(255);
            }
        }
        assert_eq!(restore("1234", &crop), None);
    }

    #[test]
    fn integer_spacing_requires_matching_digits_and_clear_boundaries() {
        let crop = grouped_number(3, 9);
        assert_eq!(restore("計123件", &crop).as_deref(), Some("計 123 件"));
        for text in [
            "計 123 件",
            "計1234件",
            "計123件中456件",
            "番号A123件",
            "値123.5倍",
            "計1,123件",
            "市123-4567",
            "参照https://例123件",
        ] {
            assert_eq!(restore(text, &crop), None);
        }
        assert_eq!(restore("計123件", &grouped_number(3, 4)), None);
        assert_eq!(restore("計123件", &grouped_number(4, 9)), None);
    }

    proptest! {
        #[test]
        fn integer_spacing_preserves_all_digits(n in 100u16..10000, gap in 1usize..30) {
            let text=format!("全{n}枚");
            let result=restore(&text,&grouped_number(n.to_string().len(),gap));
            let expected=(8..=24).contains(&gap).then(||format!("全 {n} 枚"));
            prop_assert_eq!(result,expected);
        }
    }

    #[test]
    fn capital_run_before_decimal_needs_its_own_gap_and_matching_height() {
        let image = |gap: usize, digit_gap: usize, aligned: bool| {
            let mut crop = sample(
                &[23, gap, 17, 2, 15, 2, 16, digit_gap, 11, 3, 3, 3, 11, 9, 22],
                24,
            );
            let start = 23 + gap;
            let number = start + 52 + digit_gap;
            for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
                if !(3..21).contains(&y) {
                    row[number * 3..(number + 31) * 3].fill(255);
                    if aligned {
                        row[start * 3..number * 3].fill(255);
                    }
                }
                if !(18..21).contains(&y) {
                    row[(number + 14) * 3..(number + 17) * 3].fill(255);
                }
            }
            crop
        };
        let run = |s, g, d, a| restore(s, &image(g, d, a)).unwrap_or_else(|| s.to_string());
        assert_eq!(run("値ABC1.2倍", 9, 9, true), "値 ABC 1.2 倍");
        assert_eq!(run("値ABC1.2倍", 9, 2, true), "値 ABC1.2 倍");
        assert_eq!(run("値ABC 1.2 倍", 9, 9, true), "値 ABC 1.2 倍");
        assert_eq!(run("値 ABC 1.2 倍", 9, 9, true), "値 ABC 1.2 倍");
        assert_eq!(run("値ABC1.2倍", 2, 9, true), "値ABC 1.2 倍");
        assert_eq!(run("値ABC1.2倍", 9, 9, false), "値ABC 1.2 倍");
        assert_eq!(run("値AbC1.2倍", 9, 9, true), "値AbC 1.2 倍");
        assert_eq!(run("値ABCDEF1.2倍", 9, 9, true), "値ABCDEF 1.2 倍");
    }

    fn field_image(gap: usize, before: usize, mark_height: usize) -> CroppedImage {
        let mut crop = sample(
            &[
                60, gap, 40, before, 10, 2, 10, 2, 8, 2, 10, 2, 10, 2, 10, 12, 40,
            ],
            20,
        );
        let start = 100 + gap + before;
        for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
            if !(2..18).contains(&y) {
                row[start * 3..(start + 68) * 3].fill(255);
            }
            if !(9..9 + mark_height).contains(&y) {
                row[(start + 24) * 3..(start + 32) * 3].fill(255);
            }
        }
        crop
    }

    #[test]
    fn japanese_fields_and_grouped_number_need_matching_ink() {
        let raw = "資料室別館12-345（東）";
        let good = field_image(12, 8, 2);
        assert_eq!(
            restore(raw, &good).as_deref(),
            Some("資料室 別館 12-345（東）")
        );
        for bad in [
            field_image(6, 8, 2),
            field_image(12, 3, 2),
            field_image(12, 8, 7),
        ] {
            assert_eq!(restore(raw, &bad), None);
        }
        for other in [
            "資料室別館1-2345（東）",
            "資料室別館123-45（東）",
            "資料室別館12-34（東）",
            "資料室 別館 12-345（東）",
            "資料室ABC12-345（東）",
            "資料室別館12-345/abc",
            "資料室棟12-345（東）",
        ] {
            assert_eq!(restore(other, &good), None, "{other}");
        }
    }

    #[test]
    fn a_parenthesized_number_needs_its_own_gap_and_matching_digit_count() {
        let image = |gap| {
            let base = field_image(12, 8, 2);
            let mut tail = sample(&[20, gap, 10, 2, 10, 2, 10, 3, 5], 20);
            for (y, row) in tail.data.chunks_exact_mut(tail.width * 3).enumerate() {
                if !(2..18).contains(&y) {
                    row[(20 + gap) * 3..(54 + gap) * 3].fill(255);
                }
            }
            let data = base
                .data
                .chunks_exact(base.width * 3)
                .zip(tail.data.chunks_exact(tail.width * 3))
                .flat_map(|(a, b)| a.iter().chain(b).copied())
                .collect();
            CroppedImage {
                data,
                width: base.width + tail.width,
                height: 20,
            }
        };
        for (gap, raw, expected) in [
            (8, "（別表321）", "（別表 321）"),
            (8, "(別表321)", "(別表 321)"),
            (3, "（別表321）", "（別表321）"),
            (8, "（別表4321）", "（別表4321）"),
            (8, "（別表321号）", "（別表321号）"),
        ] {
            assert_eq!(
                restore(&format!("資料室別館12-345{raw}"), &image(gap)),
                Some(format!("資料室 別館 12-345{expected}"))
            );
        }
    }

    proptest! {
        #[test]
        fn printed_field_spacing_only_inserts_spaces(
            a in 10u16..100, b in 100u16..1000, gap in 10usize..26, before in 6usize..21
        ) {
            let image = field_image(gap, before, 2);
            let raw = format!("資料室別館{a}-{b}（東）");
            let actual = restore(&raw, &image).unwrap();
            prop_assert_eq!(actual.replace(' ', ""), raw);
            prop_assert_eq!(actual.matches(' ').count(), 2);
            prop_assert_eq!(restore(&actual, &image), None);
        }
    }

    fn digit_then_decimal(gap: usize, top: usize) -> CroppedImage {
        let mut prefix = sample(&[20, gap, 11, 9], 24);
        let tail = decimal(9, 9, 18);
        for (y, row) in prefix.data.chunks_exact_mut(prefix.width * 3).enumerate() {
            if !(top..top + 18).contains(&y) {
                row[(20 + gap) * 3..].fill(255);
            }
        }
        let data = prefix
            .data
            .chunks_exact(prefix.width * 3)
            .zip(tail.data.chunks_exact(tail.width * 3))
            .flat_map(|(a, b)| a.iter().chain(b).copied())
            .collect();
        CroppedImage {
            data,
            width: prefix.width + tail.width,
            height: 24,
        }
    }

    proptest! {
        #[test]
        fn isolated_digit_spacing_is_idempotent(gap in 1usize..30, digit in 0u8..10) {
            let image = digit_then_decimal(gap, 3);
            let raw = format!("第{digit}回2.5倍");
            let expected = if (7..=24).contains(&gap) {
                format!("第 {digit} 回 2.5 倍")
            } else {
                format!("第{digit}回 2.5 倍")
            };
            let actual = restore(&raw, &image).unwrap();
            prop_assert_eq!(&actual, &expected);
            prop_assert_eq!(restore(&actual, &image), None);
        }
    }

    #[test]
    fn rounded_single_digit_gaps_need_enough_combined_whitespace() {
        let image = |left, right| {
            let mut crop = sample(&[16, left, 8, right, 16, 6, 8, 2, 2, 2, 8, 6, 16], 18);
            let first = 16 + left;
            let decimal = first + 8 + right + 16 + 6;
            for (y, row) in crop.data.chunks_exact_mut(crop.width * 3).enumerate() {
                if !(2..16).contains(&y) {
                    row[first * 3..(first + 8) * 3].fill(255);
                    row[decimal * 3..(decimal + 22) * 3].fill(255);
                }
                if !(14..16).contains(&y) {
                    row[(decimal + 10) * 3..(decimal + 12) * 3].fill(255);
                }
            }
            crop
        };
        for (left, right, expected) in [
            (6, 5, "全 4 巻 1.2 倍"),
            (5, 6, "全 4 巻 1.2 倍"),
            (5, 5, "全4巻 1.2 倍"),
            (4, 8, "全4巻 1.2 倍"),
            (8, 4, "全4巻 1.2 倍"),
            (5, 19, "全4巻 1.2 倍"),
        ] {
            assert_eq!(
                restore("全4巻1.2倍", &image(left, right)).as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn single_digits_before_decimal_need_matching_count_gaps_and_baseline() {
        let good = digit_then_decimal(9, 3);
        assert_eq!(
            restore("第3回2.5倍", &good).as_deref(),
            Some("第 3 回 2.5 倍")
        );
        for bad in [digit_then_decimal(3, 3), digit_then_decimal(9, 0)] {
            assert_eq!(restore("第3回2.5倍", &bad).as_deref(), Some("第3回 2.5 倍"));
        }
        for prefix in ["第 3 回", "第3回第5期", "第33回", "第３回"] {
            assert_eq!(
                restore(&format!("{prefix}2.5倍"), &good),
                Some(format!("{prefix} 2.5 倍"))
            );
        }
    }

    #[test]
    fn decimal_spaces_require_matching_image_evidence() {
        let crop = decimal(9, 9, 18);
        assert_eq!(restore("値2.5倍", &crop).as_deref(), Some("値 2.5 倍"));
        assert_eq!(
            restore("版A 2.5以降", &crop).as_deref(),
            Some("版A 2.5 以降")
        );
        assert_eq!(restore("値2.5、次", &crop).as_deref(), Some("値 2.5、次"));
        for t in [
            "値 2.5 倍",
            "値12.5倍",
            "値2.50倍",
            "値2.5.1倍",
            "値2.5と3.5倍",
            "参照https://a/2.5倍",
        ] {
            assert_eq!(restore(t, &crop), None);
        }
        assert_eq!(restore("値2.5倍", &decimal(9, 9, 10)), None);
    }

    proptest! {
        #[test]
        fn decimal_gaps_are_independent(l in 1usize..18,r in 1usize..18,a in 0u8..10,b in 0u8..10) {
            let text = format!("約{a}.{b}回");
            let result=restore(&text,&decimal(l,r,18)).unwrap_or(text);
            let space=|gap| if gap>=8 {" "}else{""};
            prop_assert_eq!(result,format!("約{}{a}.{b}{}回",space(l),space(r)));
        }
    }

    #[test]
    fn separated_markers_keep_the_original_body() {
        for (s, size, expected) in [
            ("●案内", 16, "● 案内"),
            ("③ABCの説明", 22, "③ ABCの説明"),
            ("・資料", 9, "• 資料"),
            ("•資料", 9, "• 資料"),
        ] {
            let crop = marker(24, size, 30);
            assert_eq!(restore(s, &crop).as_deref(), Some(expected));
            assert_eq!(restore(expected, &crop), None);
        }
        for (s, size, gap) in [
            ("・連絡", 4, 30),
            ("・連絡", 9, 16),
            ("●案内", 16, 5),
            ("①案内", 22, 50),
            ("案内・資料", 9, 30),
            ("①", 22, 30),
            ("●　案内", 16, 30),
        ] {
            assert_eq!(restore(s, &marker(24, size, gap)), None);
        }
        assert_eq!(restore("・連絡", &sample(&[9, 30, 22], 24)), None);
    }

    proptest! {
        #[test]
        fn circled_number_spacing_scales_with_the_line(h in 18usize..60, gap in 1usize..130, n in 0u32..20) {
            let mark=char::from_u32(0x2460+n).unwrap();
            let result=restore(&format!("{mark}項目"),&marker(h,h-2,gap));
            let expected=(gap*2>=h && gap<=h*2).then(||format!("{mark} 項目"));
            prop_assert_eq!(result,expected);
        }
    }

    #[test]
    fn map_multiple_gaps_without_touching_the_remaining_text() {
        let crop = sample(&[9, 43, 29, 3, 30, 38, 28, 4, 29, 3, 29], 32);
        assert_eq!(restore("2受付北入口", &crop).unwrap(), "2 受付 北入口");
        for text in ["2 受付北入口", "2AB北入口", "21号北入口", "2"] {
            assert!(restore(text, &crop).is_none());
        }
        for widths in [
            &[27, 3, 30, 25, 30][..],
            &[62, 36, 30],
            &[28, 96, 30],
            &[28, 36, 0],
        ] {
            assert!(restore("会場名", &sample(widths, 32)).is_none());
        }
    }

    #[test]
    fn expanded_tracking_is_not_word_spacing() {
        let crop = sample(&[30, 36, 30, 36, 30, 36, 30], 32);
        assert!(restore("会場案内", &crop).is_none());
    }

    #[test]
    fn a_single_digit_in_a_heading_does_not_trigger_suffix_alignment() {
        let crop = sample(&[30, 2, 24, 2, 30, 36, 30, 2, 30], 32);
        assert_eq!(restore("第2部概要", &crop), None);
    }

    #[test]
    fn recover_a_japanese_suffix_after_mixed_width_numbers() {
        // 北館12階 has three full cells and two narrow digits.
        let crop = sample(&[30, 2, 30, 2, 14, 2, 14, 2, 30, 36, 30, 2, 30, 65], 32);
        assert_eq!(
            restore("北館12階受付", &crop).as_deref(),
            Some("北館12階 受付")
        );
        for text in [
            "北館12階3号",
            "北館12階 受付",
            "北館12階1階受付",
            "12345受付",
        ] {
            assert_eq!(restore(text, &crop), None);
        }
        for suffix in [&[62][..], &[30, 36, 30], &[30, 2, 30, 36, 30]] {
            let mut widths = vec![30, 2, 30, 2, 14, 2, 14, 2, 30, 36];
            widths.extend(suffix);
            assert_eq!(restore("北館12階受付", &sample(&widths, 32)), None);
        }
    }

    proptest! {
        #[test]
        fn suffix_alignment_keeps_prior_gaps_and_all_digits(h in 22usize..60, n in 10u8..100) {
            let a = h-2;
            let crop = sample(&[a,2,a,h,a,2,a,2,h/2-2,2,h/2-2,2,a,h,a,2,a],h);
            let text = format!("会場北館{n}階受付");
            prop_assert_eq!(restore(&text,&crop),Some(format!("会場 北館{n}階 受付")));
        }
    }

    proptest! {
        #[test]
        fn scale_and_spacing_preserve_the_original_characters(h in 20usize..60, gap in 0usize..120) {
            let crop=sample(&[h-2,2,h-2,gap,h-2,2,h-2],h);
            let text="会場案内";
            let result=restore(text,&crop).unwrap_or_else(||text.into());
            prop_assert_eq!(result.replace(' ', ""), text);
            if gap<h || gap>h*5/2 {
                prop_assert_eq!(result,text);
            } else {
                prop_assert_eq!(result,"会場 案内");
            }
        }
    }
}
