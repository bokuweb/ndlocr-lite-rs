//! 極端に圧縮された横長行の短い初回結果を、同じモデルで再確認する。
use crate::infer::parseq::RecognizeResult;

pub(crate) fn recover_clipped_reference(
    lines: &mut [crate::pipeline::connect::RecognizedLine],
    rgb: &[u8],
    width: usize,
    height: usize,
    mut read: impl FnMut(&[u8], usize, usize) -> anyhow::Result<(RecognizeResult, RecognizeResult)>,
) {
    use crate::pipeline::crop::{BBox, crop_rgb_u8};
    for i in 0..lines.len() {
        let line = &lines[i];
        let Some(url) = line.text.strip_prefix(". ") else {
            continue;
        };
        let [x, y, right, bottom] = line.bbox_xyxy;
        if line.is_vertical
            || x <= 0
            || y < 0
            || x >= right
            || bottom <= y
            || !url.is_ascii()
            || url.contains(char::is_whitespace)
        {
            continue;
        }
        let Some((scheme, rest)) = url.split_once("://") else {
            continue;
        };
        let Some((host, path)) = rest.split_once('/') else {
            continue;
        };
        let Some((_, suffix)) = host.rsplit_once('.') else {
            continue;
        };
        if !matches!(scheme, "http" | "https") || suffix.is_empty() {
            continue;
        }
        let h = bottom - y;
        let Some((left, link)) = lines.iter().find_map(|next| {
            let [l, t, _, _] = next.bbox_xyxy;
            let gap = t.saturating_sub(y);
            if next.is_vertical
                || l < 0
                || l >= x
                || x - l > h / 2
                || !(h.saturating_mul(2)..=h.saturating_mul(5)).contains(&gap)
            {
                return None;
            }
            let link = next
                .text
                .strip_prefix("2 ")
                .or_else(|| next.text.strip_prefix("２ "))?;
            let (protocol, rest) = link.split_once("://")?;
            let (domain, tail) = rest.split_once('/')?;
            (scheme == protocol && path == tail && domain.rsplit_once('.')?.1 == suffix)
                .then_some((l, link))
        }) else {
            continue;
        };
        if lines.iter().any(|other| {
            let [l, t, r, b] = other.bbox_xyxy;
            l < x && r > left && t < bottom && b > y
        }) {
            continue;
        }
        let bounds = BBox::new(left as usize, y as usize, right as usize, bottom as usize);
        let Ok(crop) = crop_rgb_u8(rgb, width, height, bounds) else {
            continue;
        };
        let Ok((a, b)) = read(&crop.data, crop.width, crop.height) else {
            continue;
        };
        if a.text == b.text
            && a.text.strip_prefix("1 ") == Some(link)
            && [a.mean_confidence, b.mean_confidence]
                .into_iter()
                .all(|s| (0.99..=1.0).contains(&s) && s > line.confidence)
        {
            lines[i].text = a.text;
            lines[i].confidence = a.mean_confidence.min(b.mean_confidence);
            lines[i].bbox_xyxy[0] = left;
        }
    }
}

/// A truncated レ can look like 1. Require an ascending stroke across
/// the original right edge before letting either model revisit the line.
pub(crate) fn recover_clipped_katakana(
    lines: &mut [crate::pipeline::connect::RecognizedLine],
    rgb: &[u8],
    width: usize,
    height: usize,
    mut read: impl FnMut(&[u8], usize, usize) -> anyhow::Result<(RecognizeResult, RecognizeResult)>,
) {
    use crate::pipeline::crop::{BBox, crop_rgb_u8};
    for i in 0..lines.len() {
        let line = &lines[i];
        let Some(prefix) = line.text.strip_suffix('1') else {
            continue;
        };
        if line.is_vertical
            || prefix
                .chars()
                .rev()
                .take_while(|c| matches!(c, 'ァ'..='ヺ' | 'ー'))
                .take(2)
                .count()
                < 2
        {
            continue;
        }
        let [x, y, right, bottom] = line.bbox_xyxy;
        if x < 0 || y < 0 || x >= right || bottom.saturating_sub(y) < 12 {
            continue;
        }
        let h = bottom - y;
        let Some(end) = right.checked_add(h / 2 + h / 4) else {
            continue;
        };
        if lines.iter().any(|other| {
            let [l, t, r, b] = other.bbox_xyxy;
            l < end && r > right && t < bottom && b > y
        }) {
            continue;
        }
        let bounds = BBox::new(x as usize, y as usize, end as usize, bottom as usize);
        let Ok(crop) = crop_rgb_u8(rgb, width, height, bounds) else {
            continue;
        };
        if !rising_stroke_at_edge(&crop, (right - x) as usize) {
            continue;
        }
        let Ok((a, b)) = read(&crop.data, crop.width, crop.height) else {
            continue;
        };
        if [a.mean_confidence, b.mean_confidence]
            .into_iter()
            .all(|score| (0.999..=1.0).contains(&score) && score > line.confidence)
            && a.text == b.text
            && a.text.strip_suffix('レ') == Some(prefix)
        {
            lines[i].text = crate::infer::printed_spaces::restore(&a.text, &crop).unwrap_or(a.text);
            lines[i].confidence = a.mean_confidence.min(b.mean_confidence);
            lines[i].bbox_xyxy[2] = end;
        }
    }
}

fn rising_stroke_at_edge(crop: &crate::pipeline::crop::CroppedImage, edge: usize) -> bool {
    let ink_bottom = |x: usize| {
        (crop.height / 2..crop.height).rev().find(|&y| {
            let start = (y * crop.width + x) * 3;
            crop.data[start..start + 3].iter().all(|&v| v < 160)
        })
    };
    let Some(start) = ink_bottom(edge - 1) else {
        return false;
    };
    let mut prev = start;
    for x in edge..edge + crop.height / 4 {
        let Some(y) = ink_bottom(x) else { return false };
        if y.abs_diff(prev) > 1 {
            return false;
        }
        prev = y;
    }
    start.saturating_sub(prev) >= (crop.height / 12).max(2)
}

/// Check an overlong letter run in a compact ASCII line using two vertical margins.
pub(crate) fn recheck_repeated_ascii(
    base: &RecognizeResult,
    crop: &crate::pipeline::crop::CroppedImage,
    mut recognize: impl FnMut(&[u8], usize, usize) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let text = base.text.as_bytes();
    if !(24..=50).contains(&text.len())
        || !text.is_ascii()
        || !(0.9..=0.995).contains(&base.mean_confidence)
        || text.iter().filter(|c| c.is_ascii_punctuation()).count() < 3
        || crop.height < 12
        || crop.width / crop.height < 10
        || crop.width.checked_mul(crop.height)?.checked_mul(3)? != crop.data.len()
    {
        return None;
    }
    let run = text
        .windows(4)
        .position(|w| w[0].is_ascii_alphabetic() && w.iter().all(|&c| c == w[0]))?;
    let mut padded = |pad: usize| {
        let margin = crop.width.checked_mul(3)?.checked_mul(pad)?;
        let mut data = vec![255; crop.data.len().checked_add(margin.checked_mul(2)?)?];
        data[margin..margin + crop.data.len()].copy_from_slice(&crop.data);
        recognize(&data, crop.width, crop.height + 2 * pad).ok()
    };
    let pad = crop.height / 8;
    let first = padded(pad)?;
    if !(0.97..=1.0).contains(&first.mean_confidence)
        || !consistent_shorter_run(text, first.text.as_bytes(), run)
    {
        return None;
    }
    let second = padded(pad + 1)?;
    if first.text != second.text || !(0.97..=1.0).contains(&second.mean_confidence) {
        return None;
    }
    let best = if first.mean_confidence > second.mean_confidence {
        first
    } else {
        second
    };
    (best.mean_confidence >= 0.99 && best.mean_confidence - base.mean_confidence >= 0.005)
        .then_some(best)
}

fn consistent_shorter_run(base: &[u8], new: &[u8], run: usize) -> bool {
    let Some(prefix) = new.get(..run + 3) else {
        return false;
    };
    // Allow at most one separator substitution before the repeat.
    let mut changes = prefix.iter().zip(base).filter(|(a, b)| a != b);
    if let Some((a, b)) = changes.next()
        && (!a.is_ascii_punctuation() || !b.is_ascii_punctuation() || changes.next().is_some())
    {
        return false;
    }
    // Preserve the suffix, allowing one short insertion between existing characters.
    let old = &base[run + 4..];
    let tail = &new[run + 3..];
    if tail == old {
        return true;
    }
    let common = old.iter().zip(tail).take_while(|(a, b)| a == b).count();
    let Some(extra) = tail[common..].strip_suffix(&old[common..]) else {
        return false;
    };
    common > 0
        && common < old.len()
        && extra.len() <= 3
        && extra
            .iter()
            .all(|c| c.is_ascii_alphabetic() || c.is_ascii_punctuation())
        && extra.iter().filter(|c| c.is_ascii_alphabetic()).count() <= 2
}

/// Keep the baseline at the bottom while varying horizontal sampling by one pixel.
pub(crate) fn recover_path_spaces(
    base: &RecognizeResult,
    crop: &crate::pipeline::crop::CroppedImage,
    mut recognize: impl FnMut(&[u8], usize, usize) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    if crop.height < 12
        || crop.width / crop.height < 20
        || crop.width.checked_mul(crop.height)?.checked_mul(3)? != crop.data.len()
    {
        return None;
    }
    let top = crop.height / 8;
    let height = crop.height + top;
    recheck_path_spaces(base, |inset| {
        let (width, left) = if inset {
            (crop.width - 1, 0)
        } else {
            (crop.width + 1, 1)
        };
        let stride = width * 3;
        let mut rgb = vec![255; height * stride];
        for (src, dst) in crop
            .data
            .chunks_exact(crop.width * 3)
            .zip(rgb.chunks_exact_mut(stride).skip(top))
        {
            let row = &mut dst[left * 3..];
            row.copy_from_slice(&src[..row.len()]);
        }
        recognize(&rgb, width, height)
    })
}

enum FilenameChange {
    Marks,
    Descender,
    Adjacent,
}

// A faint baseline can lose an underscore entirely at a digit/letter
// transition, or leave a space. Keep directory names and extensions exact.
fn valid_filename_marks(base: &str, candidate: &str, change: FilenameChange) -> bool {
    let Some((dir, file)) = base.rsplit_once('/') else {
        return false;
    };
    let Some((stem, ext)) = file.rsplit_once('.') else {
        return false;
    };
    let Some((path, suffix)) = candidate.rsplit_once('.') else {
        return false;
    };
    let Some((parent, name)) = path.rsplit_once('/') else {
        return false;
    };
    if dir != parent || ext != suffix || candidate == base {
        return false;
    }
    let mut chars = name.bytes().peekable();
    let mut added = false;
    let mut first_change = None;
    for (i, c) in stem.bytes().enumerate() {
        let prev = i.checked_sub(1).and_then(|j| stem.as_bytes().get(j));
        if c == b' ' {
            if !prev.is_some_and(u8::is_ascii_alphanumeric)
                || !stem
                    .as_bytes()
                    .get(i + 1)
                    .is_some_and(u8::is_ascii_alphanumeric)
                || chars.next() != Some(b'_')
            {
                return false;
            }
            continue;
        }
        if chars.peek() == Some(&b'_')
            && c.is_ascii_alphabetic()
            && prev.is_some_and(u8::is_ascii_digit)
            && !added
        {
            chars.next();
            added = true;
        }
        match chars.next() {
            Some(next) if next == c => {}
            Some(b'j')
                if c == b'i'
                    && matches!(change, FilenameChange::Descender)
                    && first_change.is_none() =>
            {
                first_change = Some(i)
            }
            Some(next)
                if matches!(change, FilenameChange::Adjacent)
                    && c.is_ascii_lowercase()
                    && next.is_ascii_lowercase() =>
            {
                let start = *first_change.get_or_insert(i);
                if i > start + 1 {
                    return false;
                }
            }
            _ => return false,
        }
    }
    chars.next().is_none()
}

// A continuous link underline can obscure the short strokes of underscores.
fn underlined_filename(
    base: &RecognizeResult,
    crop: &crate::pipeline::crop::CroppedImage,
    mut read: impl FnMut(&[u8], usize, usize) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (w, h) = (crop.width, crop.height);
    let row = &crop.data[(h - 1) * w * 3..];
    let mut samples = row.to_vec();
    let level = *samples.select_nth_unstable(row.len() / 2).1;
    if !(100..=210).contains(&level)
        || row
            .chunks_exact(3)
            .filter(|p| p.iter().all(|&v| v > 225))
            .count()
            > w / 10
    {
        return None;
    }
    let mut runs = 0;
    let mut length = 0;
    for pixel in row.chunks_exact(3) {
        if pixel.iter().any(|&v| v < level - 55) {
            length += 1;
            if length == h / 3 {
                runs += 1;
            }
        } else {
            length = 0;
        }
    }
    if runs < 3 {
        return None;
    }
    let mut agreed: Option<RecognizeResult> = None;
    for right in [0, 2] {
        let width = w + right;
        let stride = width * 3;
        let mut rgb = vec![255; stride.checked_mul(h + 1)?];
        for (src, dst) in crop
            .data
            .chunks_exact(w * 3)
            .zip(rgb.chunks_exact_mut(stride))
        {
            dst[..src.len()].copy_from_slice(src);
        }
        for gain in [2, 3] {
            for (dst, &src) in rgb[(h - 1) * stride..].iter_mut().zip(row) {
                *dst = 255 - level.saturating_sub(src).saturating_mul(gain);
            }
            let result = read(&rgb, width, h + 1).ok()?;
            if !(0.99..=1.).contains(&result.mean_confidence) {
                return None;
            }
            match &mut agreed {
                None => agreed = Some(result),
                Some(a) if a.text == result.text => {
                    a.mean_confidence = a.mean_confidence.min(result.mean_confidence)
                }
                _ => return None,
            }
        }
    }
    let result = agreed?;
    let mode = if result.mean_confidence - base.mean_confidence >= 0.005 {
        FilenameChange::Adjacent
    } else {
        FilenameChange::Marks
    };
    valid_filename_marks(&base.text, &result.text, mode).then_some(result)
}

pub(crate) fn recover_filename_marks(
    base: &RecognizeResult,
    crop: &crate::pipeline::crop::CroppedImage,
    mut read: impl FnMut(&[u8], usize, usize) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (w, h) = (crop.width, crop.height);
    let text = &base.text;
    let (parent, file) = text.rsplit_once('/')?;
    let (stem, ext) = file.rsplit_once('.')?;
    if !(9..=24).contains(&h)
        || w / h < 20
        || w.checked_mul(h)?.checked_mul(3)? != crop.data.len()
        || !(48..=100).contains(&text.len())
        || !(0.95..=1.).contains(&base.mean_confidence)
        || !parent.contains('/')
        || !parent.bytes().all(|b| b.is_ascii_graphic())
        || !(2..=5).contains(&ext.len())
        || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
        || stem.matches(['_', ' ']).count() < 2
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_- ".contains(&b))
        || (!stem.contains(' ')
            && !stem
                .as_bytes()
                .windows(2)
                .any(|p| p[0].is_ascii_digit() && p[1].is_ascii_alphabetic()))
    {
        return None;
    }
    let padded = |right: usize, bottom: usize| {
        let width = w + right;
        let stride = 3 * width;
        let mut image = vec![255; stride.checked_mul(h + 2 + bottom)?];
        for (src, dst) in crop
            .data
            .chunks_exact(w * 3)
            .zip(image.chunks_exact_mut(stride).skip(2))
        {
            dst[..src.len()].copy_from_slice(src);
        }
        Some((image, width, stride))
    };
    for right in [0, 2] {
        let (image, width, stride) = padded(right, 0)?;
        let first = read(&image[stride..], width, h + 1).ok()?;
        if !(0.99..=1.).contains(&first.mean_confidence)
            || !valid_filename_marks(text, &first.text, FilenameChange::Marks)
        {
            continue;
        }
        let second = read(&image, width, h + 2).ok()?;
        if first.text == second.text && (0.99..=1.).contains(&second.mean_confidence) {
            return Some(RecognizeResult {
                text: first.text,
                mean_confidence: first.mean_confidence.min(second.mean_confidence),
            });
        }
    }
    if stem.matches(' ').count() < 3 {
        return None;
    }
    if let Some(result) = underlined_filename(base, crop, &mut read) {
        return Some(result);
    }
    let mut retry = |right| {
        let (image, width, _) = padded(right, 1)?;
        let result = read(&image, width, h + 3).ok()?;
        ((0.99..=1.0).contains(&result.mean_confidence)
            && result.mean_confidence > base.mean_confidence)
            .then_some(result)
    };
    let first = retry(0)?;
    let second = retry(2)?;
    if first.text != second.text
        || first.mean_confidence.max(second.mean_confidence) - base.mean_confidence < 0.003
    {
        return None;
    }
    valid_filename_marks(text, &first.text, FilenameChange::Descender).then_some(RecognizeResult {
        text: first.text,
        mean_confidence: first.mean_confidence.min(second.mean_confidence),
    })
}

/// Accept only corroborated underscores in a path, optionally with one
/// lowercase descender correction. Preserve all existing numbers and delimiters.
fn recheck_path_spaces(
    base: &RecognizeResult,
    mut read: impl FnMut(bool) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let text = base.text.as_bytes();
    if !(48..=100).contains(&text.len())
        || !(0.95..=0.995).contains(&base.mean_confidence)
        || !text.contains(&b'_')
        || !text.contains(&b' ')
        || text.iter().filter(|&&c| c == b'/').count() < 2
        || !text.iter().all(|c| c.is_ascii_graphic() || *c == b' ')
    {
        return None;
    }
    let first = read(true).ok()?;
    if first.text.len() != text.len() || !(0.98..=1.0).contains(&first.mean_confidence) {
        return None;
    }
    let mut changed_letter = false;
    for (i, (&old, new)) in text.iter().zip(first.text.bytes()).enumerate() {
        match (old, new) {
            (b' ', b'_')
                if i > 0
                    && text[i - 1].is_ascii_alphanumeric()
                    && text.get(i + 1).is_some_and(u8::is_ascii_alphanumeric) => {}
            (b' ', _) => return None,
            (a, b) if a == b => {}
            (b'i', b'j') if !changed_letter => changed_letter = true,
            _ => return None,
        }
    }
    let second = read(false).ok()?;
    if second.text != first.text || !(0.98..=1.0).contains(&second.mean_confidence) {
        return None;
    }
    let best = first.mean_confidence.max(second.mean_confidence);
    (best >= 0.99 && best - base.mean_confidence >= 0.003).then_some(RecognizeResult {
        text: first.text,
        mean_confidence: first.mean_confidence.min(second.mean_confidence),
    })
}

/// The two overlapping reads must independently support the same insertion.
/// Neither crop may change any original byte, including case and punctuation.
pub(crate) fn recover_ascii_separator(
    base: &RecognizeResult,
    crop: &crate::pipeline::crop::CroppedImage,
    mut recognize: impl FnMut(&[u8], usize, usize) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    use crate::pipeline::crop::{BBox, crop_rgb_u8};
    let original = base.text.as_bytes();
    if !(48..=100).contains(&original.len())
        || !original.iter().all(u8::is_ascii_graphic)
        || !(0.95..=1.0).contains(&base.mean_confidence)
        || crop.height < 12
        || crop.width / crop.height < 20
        || [b'/', b'.']
            .iter()
            .any(|c| original.iter().filter(|b| *b == c).count() < 2)
    {
        return None;
    }
    let width = crop.width.checked_mul(65)? / 100;
    let mut read = |x| {
        let image = crop_rgb_u8(
            &crop.data,
            crop.width,
            crop.height,
            BBox::new(x, 0, x + width, crop.height),
        )
        .ok()?;
        let result = recognize(&image.data, width, crop.height).ok()?;
        (0.98..=1.0)
            .contains(&result.mean_confidence)
            .then_some(result)
    };
    let left = read(0)?;
    let split = original
        .iter()
        .zip(left.text.as_bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let mark = *left.text.as_bytes().get(split)?;
    if split < 3
        || split + 3 > original.len()
        || !matches!(mark, b'.' | b'/')
        || !original[split - 1].is_ascii_alphanumeric()
        || !original[split].is_ascii_alphanumeric()
        || left.text.len() < split + 4
    {
        return None;
    }
    let mut text = base.text.clone();
    text.insert(split, char::from(mark));
    if !text.starts_with(&left.text) {
        return None;
    }
    let right = read(crop.width - width)?;
    if right.text.len() < text.len() - split + 3 || !text.ends_with(&right.text) {
        return None;
    }
    Some(RecognizeResult {
        text,
        mean_confidence: base
            .mean_confidence
            .min(left.mean_confidence)
            .min(right.mean_confidence),
    })
}

/// Confirm a small transcription change when the medium model compresses a long row.
pub(crate) fn recheck_compressed_horizontal(
    base: &RecognizeResult,
    width: usize,
    height: usize,
    input: (usize, usize),
    recognize: impl FnOnce() -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (input_width, input_height) = input;
    if height == 0
        || input_width == 0
        || input_height == 0
        || width as u128 * (input_height as u128)
            < (height as u128 * input_width as u128).checked_mul(2)?
        || !(0.95..=0.997).contains(&base.mean_confidence)
    {
        return None;
    }
    let original: Vec<_> = base.text.chars().filter(|c| !c.is_whitespace()).collect();
    if original.len() < 24
        || (base.mean_confidence > 0.996
            && !original
                .iter()
                .any(|&c| "ばびぶべぼバビブベボぱぴぷぺぽパピプペポ".contains(c)))
    {
        return None;
    }
    let candidate = recognize().ok()?;
    if !(0.99..=1.0).contains(&candidate.mean_confidence) {
        return None;
    }
    let alternative: Vec<_> = candidate
        .text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if original == alternative {
        return None;
    }
    let gain = candidate.mean_confidence - base.mean_confidence;
    if candidate.mean_confidence >= 0.999
        && gain >= 0.002
        && same_kana_with_corrected_marks(&original, &alternative)
    {
        return Some(candidate);
    }
    if base.mean_confidence > 0.996 || gain < 0.004 {
        return None;
    }
    let prefix = original
        .iter()
        .zip(&alternative)
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = original[prefix..]
        .iter()
        .rev()
        .zip(alternative[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (original.len().max(alternative.len()) - prefix - suffix <= 3).then_some(candidate)
}

/// Require exact agreement before changing a voicing mark. Never accept
/// the optional quotation repair used by the compressed-line fallback here.
pub(crate) fn confirm_kana_marks(
    base: &RecognizeResult,
    long: bool,
    first: impl FnOnce() -> anyhow::Result<RecognizeResult>,
    second: impl FnOnce() -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let lengths = if long { 31..=50 } else { 16..=30 };
    if !(0.95..=0.995).contains(&base.mean_confidence)
        || !lengths.contains(&base.text.chars().count())
        || !base
            .text
            .contains(|c: char| "ばびぶべぼバビブベボぱぴぷぺぽパピプペポ".contains(c))
    {
        return None;
    }
    let mut original: Vec<_> = base.text.chars().collect();
    if long {
        // Only a doubled uppercase letter immediately before a number
        // may turn into a space. Both rereads must support that space.
        let index = original
            .windows(3)
            .position(|w| w[0].is_ascii_uppercase() && w[0] == w[1] && w[2].is_ascii_digit())?
            + 1;
        original[index] = ' ';
    }
    let supported =
        |score: f32| (0.998..=1.0).contains(&score) && score - base.mean_confidence >= 0.003;
    let mut candidate = first().ok()?;
    if !supported(candidate.mean_confidence) {
        return None;
    }
    let alternative: Vec<_> = candidate.text.chars().collect();
    if !same_kana_with_corrected_marks(&original, &alternative)
        || original
            .iter()
            .zip(&alternative)
            .filter(|(a, b)| a != b)
            .count()
            != 1
    {
        return None;
    }
    let check = second().ok()?;
    if candidate.text != check.text || !supported(check.mean_confidence) {
        return None;
    }
    candidate.mean_confidence = candidate.mean_confidence.min(check.mean_confidence);
    Some(candidate)
}

// A one-pixel shift in the vertical sampling grid can merge two small
// dakuten strokes. Confirm the alternate mark at both margins and sizes.
pub(crate) fn confirm_compact_marks(
    base: &RecognizeResult,
    rgb: &[u8],
    w: usize,
    h: usize,
    mut read: impl FnMut(&[u8], usize, bool) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let marked = |c: char| "バビブベボパピプペポ".contains(c);
    if !(12..16).contains(&h)
        || w / h < 12
        || !(0.98..=1.0).contains(&base.mean_confidence)
        || !(16..=50).contains(&base.text.chars().count())
        || !base.text.contains(marked)
        || w.checked_mul(h)?.checked_mul(3)? != rgb.len()
    {
        return None;
    }
    let row = w * 3;
    let mut image = vec![255; w.checked_mul(h + 4)?.checked_mul(3)?];
    image[2 * row..2 * row + rgb.len()].copy_from_slice(rgb);
    let mut candidate = read(&image[row..image.len() - row], h + 2, false).ok()?;
    let strong = |v| (0.99..=1.0).contains(&v);
    if !strong(candidate.mean_confidence) || candidate.text == base.text {
        return None;
    }
    let original: Vec<_> = base.text.chars().collect();
    let alternate: Vec<_> = candidate.text.chars().collect();
    if !same_kana_with_corrected_marks(&original, &alternate)
        || original
            .iter()
            .zip(&alternate)
            .any(|(&a, &b)| a != b && !marked(a))
    {
        return None;
    }
    for medium in [false, true] {
        let check = read(&image, h + 4, medium).ok()?;
        if check.text != candidate.text || !strong(check.mean_confidence) {
            return None;
        }
        candidate.mean_confidence = candidate.mean_confidence.min(check.mean_confidence);
    }
    Some(candidate)
}

// Permit one dakuten/handakuten change, optionally alongside repair of
// a mismatched closing quote in a single quoted passage.
fn same_kana_with_corrected_marks(original: &[char], alternative: &[char]) -> bool {
    if original.len() != alternative.len() {
        return false;
    }
    let mut changed = false;
    for (&a, &b) in original.iter().zip(alternative) {
        if a == b {
            continue;
        }
        if !changed
            && "ばびぶべぼバビブベボ"
                .chars()
                .zip("ぱぴぷぺぽパピプペポ".chars())
                .any(|pair| pair == (a, b) || pair == (b, a))
        {
            changed = true;
            continue;
        }
        if !matches!(
            (original.first(), a, b),
            (Some('「'), '』', '」') | (Some('『'), '」', '』')
        ) || original
            .iter()
            .filter(|c| matches!(c, '「' | '」' | '『' | '』'))
            .count()
            != 2
        {
            return false;
        }
    }
    changed
}

/// Use a larger model's extension only when both models read near-identical kana.
pub(crate) fn recover_short_kana_prefix(
    base: &RecognizeResult,
    width: usize,
    height: usize,
    input: (usize, usize),
    recognize50: impl FnOnce() -> anyhow::Result<RecognizeResult>,
    recognize100: impl FnOnce() -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (input_width, input_height) = input;
    let kana = |ch: char| matches!(ch, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー');
    if height == 0
        || input_width == 0
        || input_height == 0
        || (width as u128 * input_height as u128).checked_mul(4)?
            < (height as u128 * input_width as u128).checked_mul(3)?
        || !(0.95..=1.0).contains(&base.mean_confidence)
        || !(4..=6).contains(&base.text.chars().count())
        || !base.text.chars().all(kana)
    {
        return None;
    }

    let suffix = |result: &RecognizeResult| {
        let suffix = result.text.strip_prefix(&base.text)?;
        if !(0.95..=1.0).contains(&result.mean_confidence)
            || !(8..=20).contains(&suffix.chars().count())
            || !suffix.chars().all(kana)
        {
            return None;
        }
        Some(suffix.chars().collect::<Vec<_>>())
    };
    let candidate50 = recognize50().ok()?;
    let suffix50 = suffix(&candidate50)?;
    let candidate100 = recognize100().ok()?;
    let suffix100 = suffix(&candidate100)?;
    let matching = suffix50
        .iter()
        .zip(&suffix100)
        .filter(|(a, b)| a == b)
        .count();
    if suffix50.len() != suffix100.len() || matching * 4 < suffix50.len() * 3 {
        return None;
    }
    Some(
        if candidate50.mean_confidence > candidate100.mean_confidence {
            candidate50
        } else {
            candidate100
        },
    )
}

/// Recheck a short ASCII prefix in a crop heavily compressed by the medium model.
pub(crate) fn recover_wide_ascii_prefix(
    base: &RecognizeResult,
    width: usize,
    height: usize,
    input: (usize, usize),
    recognize: impl FnOnce() -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (input_width, input_height) = input;
    let printable_ascii = |text: &str| text.bytes().all(|b| b.is_ascii_graphic() || b == b' ');
    if height == 0
        || input_width == 0
        || input_height == 0
        || (width as u128 * input_height as u128).checked_mul(2)?
            < (height as u128 * input_width as u128).checked_mul(3)?
        || base.text.len() > 24
        || !printable_ascii(&base.text)
        || base.text.bytes().filter(u8::is_ascii_alphanumeric).count() < 12
    {
        return None;
    }

    let candidate = recognize().ok()?;
    if !(0.95..=1.0).contains(&candidate.mean_confidence) || !printable_ascii(&candidate.text) {
        return None;
    }
    let mut remainder = candidate.text.bytes();
    for wanted in base.text.bytes() {
        loop {
            let actual = remainder.next()?;
            if actual == wanted {
                break;
            }
            if !actual.is_ascii_punctuation() {
                return None;
            }
        }
    }
    (remainder.filter(u8::is_ascii_alphanumeric).count() >= 8).then_some(candidate)
}

pub(crate) fn recover_dense_horizontal_line<F>(
    base: &RecognizeResult,
    rgb: &[u8],
    width: usize,
    height: usize,
    input: (usize, usize),
    mut recognize: F,
) -> Option<RecognizeResult>
where
    F: FnMut(&[u8], usize, usize) -> anyhow::Result<RecognizeResult>,
{
    use crate::pipeline::line_chunks::{crop_line_chunk_rgb_u8, split_line_for_input};
    let count = base.text.chars().count();
    let (iw, ih) = input;
    if height < 12
        || iw == 0
        || ih == 0
        || count > 16
        || width as u128 * ih as u128 <= (height as u128 * iw as u128).checked_mul(2)?
        || width.checked_mul(height)?.checked_mul(3)? != rgb.len()
    {
        return None;
    }
    let mut ink_columns = 0;
    let mut groups = 0;
    let mut top = height;
    let mut bottom = 0;
    let mut group_start = 0;
    let mut group_top = height;
    let mut group_bottom = 0;
    let mut in_group = false;
    for x in 0..=width {
        let mut column_top = height;
        let mut column_bottom = 0;
        if x < width {
            for y in 0..height {
                let p = (y * width + x) * 3;
                if rgb[p..p + 3].iter().map(|&v| u16::from(v)).sum::<u16>() < 660 {
                    column_top = column_top.min(y);
                    column_bottom = column_bottom.max(y + 1);
                }
            }
        }
        if column_bottom > 0 {
            ink_columns += 1;
            top = top.min(column_top);
            bottom = bottom.max(column_bottom);
            if !in_group {
                group_start = x;
                group_top = height;
                group_bottom = 0;
            }
            group_top = group_top.min(column_top);
            group_bottom = group_bottom.max(column_bottom);
            in_group = true;
        } else if in_group {
            if x - group_start <= height.saturating_mul(2)
                && group_bottom - group_top >= height.div_ceil(3)
            {
                groups += 1;
            }
            in_group = false;
        }
    }
    if ink_columns < width.div_ceil(3)
        || bottom.saturating_sub(top) < height.div_ceil(2)
        || groups < 40
        || groups < count * 4
    {
        return None;
    }
    let chunks = split_line_for_input(rgb, width, height, 220, iw, ih).ok()?;
    if chunks.len() < 2 {
        return None;
    }
    let mut text = String::new();
    let mut emitted = 0;
    let mut confidence_sum = 0.0f64;
    for (index, chunk) in chunks.iter().enumerate() {
        let crop = crop_line_chunk_rgb_u8(rgb, width, height, &chunks, index).ok()?;
        let result = recognize(&crop.data, crop.width, crop.height).ok()?;
        if result.text.trim().is_empty() || !(0.9..=1.0).contains(&result.mean_confidence) {
            return None;
        }
        let chars = result.text.chars().count();
        emitted += chars;
        confidence_sum += f64::from(result.mean_confidence) * chars as f64;
        if chunk.insert_space_before(&text, &result.text, height) {
            text.push(' ');
        }
        text.push_str(&result.text);
    }
    if emitted < (count * 2).max(groups.div_ceil(2))
        || text
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<std::collections::HashSet<_>>()
            .len()
            < 4
    {
        return None;
    }
    Some(RecognizeResult {
        text,
        mean_confidence: (confidence_sum / emitted as f64) as f32,
    })
}

/// 別の選択領域と大きく重なる行は、追加認識で重複を増幅しない。
pub(crate) fn isolated_recovery_regions(bounds: &[[i32; 4]]) -> Vec<bool> {
    let area = |b: [i32; 4]| -> u128 {
        let w = (i64::from(b[2]) - i64::from(b[0])).max(0) as u128;
        let h = (i64::from(b[3]) - i64::from(b[1])).max(0) as u128;
        w * h
    };
    bounds
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let aa = area(a);
            aa > 0
                && !bounds.iter().enumerate().any(|(j, &b)| {
                    if i == j {
                        return false;
                    }
                    let ba = area(b);
                    ba > 0
                        && area([
                            a[0].max(b[0]),
                            a[1].max(b[1]),
                            a[2].min(b[2]),
                            a[3].min(b[3]),
                        ]) * 2
                            >= aa.min(ba)
                })
        })
        .collect()
}

#[cfg(test)]
#[path = "../../tests/support/dense_line_recovery_policy.rs"]
mod tests;
