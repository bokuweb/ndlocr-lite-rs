//! Recover an omitted kana between Latin words using two independent context reads.
use super::parseq::RecognizeResult;
use crate::pipeline::crop::{BBox, CroppedImage, crop_rgb_u8};

pub(crate) fn recover(
    base: &RecognizeResult,
    crop: &CroppedImage,
    mut read: impl FnMut(&CroppedImage) -> anyhow::Result<(RecognizeResult, RecognizeResult)>,
) -> Option<RecognizeResult> {
    let (w, h) = (crop.width, crop.height);
    if h < 16
        || w / h < 12
        || w.checked_mul(h)?.checked_mul(3)? != crop.data.len()
        || !(0.98..=1.0).contains(&base.mean_confidence)
        || !base
            .text
            .chars()
            .any(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '一'..='鿿'))
        || base
            .text
            .split_whitespace()
            .filter(|word| word.bytes().filter(u8::is_ascii_alphabetic).count() >= 3)
            .count()
            < 3
    {
        return None;
    }
    let groups = groups(crop);
    if groups.len() <= base.text.split_whitespace().count() {
        return None;
    }
    let mut confirm = |left: usize, right: usize| {
        let pad = h / 12;
        let start = left.saturating_sub(pad);
        let end = (right + pad).min(w);
        let local = crop_rgb_u8(&crop.data, w, h, BBox::new(start, 0, end, h)).ok()?;
        let (a, b) = read(&local).ok()?;
        if a.text != b.text
            || ![a.mean_confidence, b.mean_confidence]
                .into_iter()
                .all(|c| (0.98..=1.0).contains(&c))
        {
            return None;
        }
        Some(RecognizeResult {
            text: a.text,
            mean_confidence: a.mean_confidence.min(b.mean_confidence),
        })
    };
    let inserted = interior(base, &groups, h, &mut confirm);
    let current = inserted.as_ref().unwrap_or(base);
    trailing(current, &groups, h, confirm).or(inserted)
}

fn trailing(
    base: &RecognizeResult,
    groups: &[(usize, usize)],
    h: usize,
    mut confirm: impl FnMut(usize, usize) -> Option<RecognizeResult>,
) -> Option<RecognizeResult> {
    let kana = base.text.chars().last()?;
    if !matches!(kana,'ぁ'..='ゖ' | 'ァ'..='ヺ') {
        return None;
    }
    let word = base
        .text
        .split_whitespace()
        .next_back()?
        .strip_suffix(kana)?;
    if word.len() < 3 || !word.bytes().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let [.., (left, end), (start, right)] = *groups else {
        return None;
    };
    if !(h * 3 / 4..=h * 5 / 4).contains(&(right - start))
        || !(2 * h..=10 * h).contains(&(end - left))
        || start - end > h
    {
        return None;
    }
    let candidate = confirm(left, right)?;
    if candidate.text != format!("{word} {kana}") {
        return None;
    }
    let mut result = base.clone();
    result.text.insert(result.text.len() - kana.len_utf8(), ' ');
    result.mean_confidence = result.mean_confidence.min(candidate.mean_confidence);
    Some(result)
}

fn interior(
    base: &RecognizeResult,
    groups: &[(usize, usize)],
    h: usize,
    mut confirm: impl FnMut(usize, usize) -> Option<RecognizeResult>,
) -> Option<RecognizeResult> {
    let mut triples = groups.windows(3).filter(|g| {
        let len = |i: usize| g[i].1 - g[i].0;
        (h * 3 / 4..=h * 5 / 4).contains(&len(1))
            && len(0) >= 2 * h
            && len(2) >= 2 * h
            && g[1].0 - g[0].1 <= h
            && g[2].0 - g[1].1 <= h
            && g[2].1 - g[0].0 <= 12 * h
    });
    let triple = triples.next()?;
    if triples.next().is_some() {
        return None;
    }
    let candidate = confirm(triple[0].0, triple[2].1)?;
    let words: Vec<_> = candidate.text.split_whitespace().collect();
    let [left, middle, right] = words.as_slice() else {
        return None;
    };
    if middle.chars().count() != 1
        || !matches!(middle.chars().next()?, 'ぁ'..='ゖ' | 'ァ'..='ヺ')
        || ![left, right]
            .iter()
            .all(|s| s.is_ascii() && s.bytes().filter(u8::is_ascii_alphabetic).count() >= 3)
    {
        return None;
    }
    let pair = format!("{left} {right}");
    let pos = base.text.find(&pair)?;
    let end = pos + pair.len();
    if base.text.rfind(&pair)? != pos
        || (pos > 0 && !base.text[..pos].ends_with(' '))
        || (end < base.text.len() && !base.text[end..].starts_with(' '))
    {
        return None;
    }
    let mut result = base.clone();
    result
        .text
        .insert_str(pos + left.len(), &format!(" {middle}"));
    result.mean_confidence = result.mean_confidence.min(candidate.mean_confidence);
    Some(result)
}

// A word space is much wider than the blank columns between glyph strokes.
fn groups(crop: &CroppedImage) -> Vec<(usize, usize)> {
    let (w, h) = (crop.width, crop.height);
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for x in 0..w {
        if !(0..h).any(|y| {
            let i = (y * w + x) * 3;
            crop.data[i..i + 3].iter().all(|&v| v < 160)
        }) {
            continue;
        }
        if let Some((_, end)) = groups.last_mut()
            && (x - *end) * 10 < 3 * h
        {
            *end = x + 1;
        } else {
            groups.push((x, x + 1));
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(h: usize) -> CroppedImage {
        let w = 18 * h;
        let mut rgb = vec![255; w * h * 3];
        for (left, right) in [(0, 3), (4, 8), (9, 10), (11, 14), (15, 18)] {
            for x in left * h..right * h {
                for y in h / 8..h - h / 8 {
                    rgb[(y * w + x) * 3..(y * w + x + 1) * 3].fill(0);
                }
            }
        }
        CroppedImage {
            width: w,
            height: h,
            data: rgb,
        }
    }

    fn result(s: &str) -> RecognizeResult {
        RecognizeResult {
            text: s.into(),
            mean_confidence: 0.999,
        }
    }

    #[test]
    fn restore_one_missing_kana_only_between_the_same_two_words() {
        for h in [18, 23, 24, 32, 46] {
            let text = result("案内 (Club) Open News");
            let candidate = result("(Club) の Open");
            let actual = recover(&text, &sample(h), |crop| {
                assert!(crop.width >= 10 * h);
                Ok((candidate.clone(), candidate.clone()))
            })
            .unwrap();
            assert_eq!(actual.text, "案内 (Club) の Open News");
        }
    }

    #[test]
    fn keep_existing_words_and_reject_disagreement_or_ambiguous_context() {
        let crop = sample(24);
        let a = result("(Club) の Open");
        for text in [
            "Info (Club) Open News",
            "案内 (Club) の Open News",
            "案内 (Club) & Open News",
            "案内 (Club) Open (Club) Open",
            "案内 (Club) Web News",
        ] {
            assert!(recover(&result(text), &crop, |_| Ok((a.clone(), a.clone()))).is_none());
        }
        let base = result("案内 (Club) Open News");
        for other in [
            "(Club) は Open",
            "(CluB) の Open",
            "(Club) の OPEN",
            "(Club) Open",
        ] {
            assert!(recover(&base, &crop, |_| Ok((a.clone(), result(other)))).is_none());
        }
        let mut weak = a.clone();
        weak.mean_confidence = 0.6;
        assert!(recover(&base, &crop, |_| Ok((a.clone(), weak.clone()))).is_none());
        assert!(recover(&base, &crop, |_| anyhow::bail!("unavailable")).is_none());
    }
    #[test]
    fn trailing_gap_requires_the_exact_word_and_kana_with_a_visible_space() {
        let h = 24;
        let mut crop = sample(h);
        for row in crop.data.chunks_exact_mut(3 * crop.width) {
            row[15 * h * 3..17 * h * 3].fill(255);
            row[14 * h * 3..16 * h * 3].fill(0);
        }
        let base = result("English Club Info Newsが");
        let confirmed = result("News が");
        let actual = recover(&base, &crop, |_| Ok((confirmed.clone(), confirmed.clone()))).unwrap();
        assert_eq!(actual.text, "English Club Info News が");
        for unsupported in ["News は", "New が", "Newsが"] {
            assert!(
                recover(&base, &crop, |_| Ok((
                    result(unsupported),
                    result(unsupported)
                )))
                .is_none()
            );
        }
        assert!(
            recover(&base, &sample(h), |_| Ok((
                confirmed.clone(),
                confirmed.clone()
            )))
            .is_none()
        );
    }
}
