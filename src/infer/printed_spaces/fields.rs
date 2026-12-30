//! Align Japanese text fields with the gaps before a hyphenated number.
use super::{CroppedImage, japanese};
use crate::infer::ink_runs::{Run, runs};

fn aligned_digit(r: Run, anchor: Run, h: usize) -> bool {
    let width = r.right - r.left;
    let height = r.bottom - r.top;
    width * 6 >= h
        && width * 3 <= h * 2
        && height * 5 >= h * 3
        && height * 10 <= h * 9
        && r.top.abs_diff(anchor.top) <= h / 8
        && r.bottom.abs_diff(anchor.bottom) <= h / 8
}

fn parenthesized_boundary(suffix: &str, groups: &[Run], anchor: Run, h: usize) -> Option<usize> {
    let body = suffix
        .strip_prefix('（')
        .and_then(|s| s.strip_suffix('）'))
        .or_else(|| suffix.strip_prefix('(')?.strip_suffix(')'))?;
    let label = body.trim_end_matches(|c: char| c.is_ascii_digit());
    let n = body.len() - label.len();
    if !(3..=6).contains(&n) || label.is_empty() || !label.chars().all(japanese) {
        return None;
    }
    let (close, rest) = groups.split_last()?;
    if (close.bottom - close.top) * 5 < h * 4 || (close.right - close.left) * 2 > h {
        return None;
    }
    let start = rest.len().checked_sub(n)?;
    let digits = &rest[start..];
    let gap = digits[0].left - rest.get(start.checked_sub(1)?)?.right;
    if gap * 10 < h * 3
        || gap > h
        || !digits.iter().all(|&r| aligned_digit(r, anchor, h))
        || digits.windows(2).any(|p| (p[1].left - p[0].right) * 3 > h)
    {
        return None;
    }
    Some(suffix.len() - n - suffix.chars().next_back()?.len_utf8())
}

// Use the short central strokes to locate the entire number, including
// every digit. A numeric range or a hyphen alone is not a field boundary.
fn grouped_number(number: &str, window: &[Run], h: usize) -> bool {
    let first = window[0];
    window.windows(2).all(|w| w[1].left - w[0].right <= h / 4)
        && number.bytes().zip(window).all(|(c, r)| {
            let width = r.right - r.left;
            let height = r.bottom - r.top;
            if c == b'-' {
                width * 5 >= h
                    && width * 5 <= h * 3
                    && height * 5 <= h
                    && (r.top + r.bottom).abs_diff(h) <= h / 3
            } else {
                aligned_digit(*r, first, h)
            }
        })
}

pub(super) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    if !text.contains('-') || text.contains([' ', '/', '@']) {
        return None;
    }
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let (prefix, tail) = text.split_at(start);
    if !prefix.ends_with(japanese) || !prefix.chars().all(|c| japanese(c) || c == '：') {
        return None;
    }
    let n = tail
        .bytes()
        .take_while(|b| b.is_ascii_digit() || *b == b'-')
        .count();
    let (number, suffix) = tail.split_at(n);
    if !number.contains('-')
        || number.split('-').any(|s| s.len() < 2)
        || !(suffix.is_empty() || suffix.starts_with(['(', '（']))
    {
        return None;
    }
    let h = crop.height;
    let groups = runs(crop);
    let mut matches = groups.windows(n).enumerate().filter(|&(i, window)| {
        i > 0
            && (window[0].left - groups[i - 1].right) * 10 >= 3 * h
            && window[0].left - groups[i - 1].right <= h
            && (i + n == groups.len()) == suffix.is_empty()
            && groups
                .get(i + n)
                .is_none_or(|next| (next.left - window[n - 1].right) * 10 >= 3 * h)
            && grouped_number(number, window, h)
    });
    let (end, _) = matches.next()?;
    if matches.next().is_some() {
        return None;
    }

    // Only count gaps flanked by substantial ink, not a narrow colon.
    let mut spans = Vec::new();
    let mut left = groups[0].left;
    for pair in groups[..end].windows(2) {
        let [a, b] = [pair[0], pair[1]];
        if (b.left - a.right) * 2 >= h && (a.right - a.left) * 4 >= h && (b.right - b.left) * 4 >= h
        {
            spans.push(a.right - left);
            left = b.left;
        }
    }
    if spans.is_empty() {
        return None;
    }
    spans.push(groups[end - 1].right - left);
    let pitch = spans.iter().sum::<usize>() as f64 / prefix.chars().count() as f64;
    if !(0.82..=1.2).contains(&(pitch / h as f64)) {
        return None;
    }
    let mut chars = prefix.chars();
    let mut out = String::new();
    for span in spans {
        let cells = span as f64 / pitch;
        if cells.round() < 2. || (cells - cells.round()).abs() > 0.3 {
            return None;
        }
        for _ in 0..cells.round() as usize {
            out.push(chars.next()?);
        }
        if !out.ends_with(japanese) {
            return None;
        }
        out.push(' ');
    }
    if chars.next().is_some() {
        return None;
    }
    out.push_str(number);
    if let Some(at) = parenthesized_boundary(suffix, &groups[end + n..], groups[end], h) {
        out.push_str(&suffix[..at]);
        out.push(' ');
        out.push_str(&suffix[at..]);
    } else {
        out.push_str(suffix);
    }
    Some(out)
}
