//! Match short decimal tokens against a low dot between two digit-sized runs.
use super::{CroppedImage, japanese};

#[derive(Clone, Copy)]
struct Run {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
}

fn runs(crop: &CroppedImage) -> Vec<Run> {
    let mut groups = Vec::new();
    let mut current: Option<Run> = None;
    for x in 0..crop.width {
        for y in 0..crop.height {
            let i = (y * crop.width + x) * 3;
            if crop.data[i..i + 3].iter().all(|&v| v < 160) {
                let run = current.get_or_insert(Run {
                    left: x,
                    right: x + 1,
                    top: y,
                    bottom: y + 1,
                });
                run.right = x + 1;
                run.top = run.top.min(y);
                run.bottom = run.bottom.max(y + 1);
            }
        }
        if let Some(run) = current
            && run.right == x
        {
            groups.push(run);
            current = None;
        }
    }
    groups.extend(current);
    groups
}

fn gaps(window: &[Run], h: usize) -> Option<(bool, bool)> {
    let &[prev, a, dot, b, next] = window else {
        return None;
    };
    let digit = |r: Run| {
        let width = r.right - r.left;
        width * 5 >= h
            && width * 5 <= h * 3
            && (r.bottom - r.top) * 5 >= h * 3
            && r.bottom.abs_diff(dot.bottom) <= h / 8
    };
    if dot.top * 3 < h * 2
        || dot.bottom - dot.top > h / 5
        || dot.right - dot.left > h / 5
        || dot.left - a.right > h / 3
        || b.left - dot.right > h / 3
        || !digit(a)
        || !digit(b)
        || a.top.abs_diff(b.top) > h / 8
    {
        return None;
    }
    let spaced = |gap: usize| gap * 10 >= h * 3 && gap <= h;
    Some((spaced(a.left - prev.right), spaced(next.left - b.right)))
}

pub(super) fn restore(text: &str, crop: &CroppedImage) -> Option<String> {
    if text.contains(['/', '@']) || !text.chars().any(japanese) {
        return None;
    }
    let mut tokens = Vec::new();
    for (i, _) in text.match_indices('.') {
        let left = text[..i]
            .strip_suffix(|c: char| c.is_ascii_digit())?
            .chars()
            .next_back()?;
        let right = text[i + 1..]
            .strip_prefix(|c: char| c.is_ascii_digit())?
            .chars()
            .next()?;
        if left.is_ascii_digit() || right.is_ascii_digit() || left == '.' || right == '.' {
            return None;
        }
        tokens.push((i, left, right));
    }
    // A missing or extra dot makes the left-to-right correspondence ambiguous.
    let groups = runs(crop);
    let mut matches = groups.windows(5).filter_map(|w| gaps(w, crop.height));
    let mut result = String::new();
    let mut offset = 0;
    for (i, left, right) in tokens {
        let (before, after) = matches.next()?;
        result.push_str(&text[offset..i - 1]);
        if before && (japanese(left) || left.is_ascii_uppercase()) {
            result.push(' ');
        }
        result.push_str(&text[i - 1..i + 2]);
        if after && japanese(right) {
            result.push(' ');
        }
        offset = i + 2;
    }
    result.push_str(&text[offset..]);
    (matches.next().is_none() && result.len() > text.len()).then_some(result)
}
