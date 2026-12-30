//! Match numeric tokens to groups of ink columns in reading order.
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

// A decimal anchors the right edge of a possible uppercase abbreviation.
// Adjacent letters can touch, so compare the full span, not just the run count.
fn capital_boundary(prefix: &str, before: &[Run], digit: Run, h: usize) -> Option<usize> {
    let word = prefix.strip_suffix(' ').unwrap_or(prefix);
    let left = word.trim_end_matches(|c: char| c.is_ascii_uppercase());
    let n = word.len() - left.len();
    if !(3..=6).contains(&n) || !japanese(left.chars().next_back()?) {
        return None;
    }
    let last = before.last()?;
    let mut start = before.len() - 1;
    loop {
        let r = before[start];
        if r.top.abs_diff(digit.top) > h / 12 || r.bottom.abs_diff(digit.bottom) > h / 12 {
            return None;
        }
        let prev = before.get(start.checked_sub(1)?)?;
        let gap = r.left - prev.right;
        if gap * 4 >= h {
            let width = last.right - r.left;
            return (gap <= h && width * 5 >= n * h * 3 && width <= n * h).then_some(left.len());
        }
        start -= 1;
    }
}

pub(super) fn decimals(text: &str, crop: &CroppedImage) -> Option<String> {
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
    let mut matches = groups
        .windows(5)
        .enumerate()
        .filter_map(|(j, w)| gaps(w, crop.height).map(|g| (j, g)));
    let mut result = String::new();
    let mut offset = 0;
    for (i, left, right) in tokens {
        let (j, (before, after)) = matches.next()?;
        let prefix = &text[offset..i - 1];
        if let Some(at) = capital_boundary(prefix, &groups[..=j], groups[j + 1], crop.height) {
            result.push_str(&prefix[..at]);
            result.push(' ');
            result.push_str(&prefix[at..]);
        } else {
            result.push_str(prefix);
        }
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

// Require a complete, isolated group of compact digits with aligned baselines.
fn integer_group(groups: &[Run], i: usize, n: usize, h: usize) -> bool {
    let digits = &groups[i..i + n];
    let first = digits[0];
    let separated = |gap: usize| gap * 10 >= h * 3 && gap <= h;
    if i > 0 && !separated(first.left - groups[i - 1].right) {
        return false;
    }
    if let Some(next) = groups.get(i + n)
        && !separated(next.left - digits[n - 1].right)
    {
        return false;
    }
    digits.iter().all(|r| {
        let height = r.bottom - r.top;
        let width = r.right - r.left;
        height * 5 >= h * 3
            && height * 10 <= h * 9
            && width * 6 >= h
            && width * 5 <= h * 3
            && r.top.abs_diff(first.top) <= h / 12
            && r.bottom.abs_diff(first.bottom) <= h / 12
    }) && digits.windows(2).all(|pair| {
        let [a, b] = [pair[0], pair[1]];
        let double_pitch = (b.left - a.left) + (b.right - a.right);
        b.left - a.right <= h / 4 && double_pitch * 5 >= h * 4 && double_pitch * 5 <= h * 7
    })
}

pub(super) fn integers(text: &str, crop: &CroppedImage) -> Option<String> {
    if !text
        .as_bytes()
        .windows(3)
        .any(|w| w.iter().all(u8::is_ascii_digit))
        || text.contains(['/', '@'])
        || !text.chars().any(japanese)
    {
        return None;
    }
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let digits = &rest[start..];
        let n = digits.bytes().take_while(u8::is_ascii_digit).count();
        rest = &digits[n..];
        if n < 3 {
            continue;
        }
        let at = text.len() - digits.len();
        let left = text[..at].chars().next_back();
        let right = rest.chars().next();
        if n > 4 || left.is_some_and(|c| !japanese(c)) || right.is_some_and(|c| !japanese(c)) {
            return None;
        }
        tokens.push((at, n));
    }
    let groups = runs(crop);
    let mut matches = (0..groups.len()).filter_map(|i| {
        (3..=4)
            .find(|&n| i + n <= groups.len() && integer_group(&groups, i, n, crop.height))
            .map(|n| (i, n))
    });
    let mut result = String::new();
    let mut offset = 0;
    for (at, n) in tokens {
        let (i, count) = matches.next()?;
        if n != count || (i == 0) != (at == 0) || (i + n == groups.len()) != (at + n == text.len())
        {
            return None;
        }
        result.push_str(&text[offset..at]);
        if at > 0 {
            result.push(' ');
        }
        result.push_str(&text[at..at + n]);
        if at + n < text.len() {
            result.push(' ');
        }
        offset = at + n;
    }
    result.push_str(&text[offset..]);
    matches.next().is_none().then_some(result)
}
