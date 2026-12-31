//! Resolve a single ambiguous voicing mark using independent lines on this page.
use super::parseq::RecognizeResult;
use std::collections::{HashMap, HashSet};

fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    text.split_inclusive(boundary).filter_map(move |part| {
        let start = offset;
        offset += part.len();
        let word = part.trim_end_matches(boundary);
        (6..=24)
            .contains(&word.chars().count())
            .then_some((start, word))
    })
}

fn alternate(word: &str) -> Option<String> {
    let mut marks = word.char_indices().filter_map(|(i, c)| {
        "バビブベボ"
            .chars()
            .zip("パピプペポ".chars())
            .find_map(|(a, b)| {
                if c == a {
                    Some((i, b))
                } else if c == b {
                    Some((i, a))
                } else {
                    None
                }
            })
    });
    let (i, c) = marks.next()?;
    let end = i + c.len_utf8();
    if marks.next().is_some() || word[..i].chars().count() < 2 || word[end..].chars().count() < 2 {
        return None;
    }
    Some(format!("{}{c}{}", &word[..i], &word[end..]))
}

#[derive(Default)]
struct Votes {
    last_row: Option<usize>,
    rows: usize,
    strong: usize,
}

pub(crate) fn restore(
    lines: &mut [RecognizeResult],
    bounds: &[[i32; 4]],
    eligible: impl Fn(usize) -> bool,
) {
    if lines.len() < 5 {
        return;
    }
    let mut votes = HashMap::<&str, Votes>::new();
    for (i, line) in lines.iter().enumerate() {
        if !eligible(i) {
            continue;
        }
        for (_, word) in words(&line.text) {
            let v = votes.entry(word).or_default();
            if v.last_row != Some(i) {
                v.last_row = Some(i);
                v.rows += 1;
                v.strong += usize::from((0.99..=1.0).contains(&line.mean_confidence));
            }
        }
    }
    let mut replacements = HashMap::new();
    for (&word, v) in &votes {
        if v.strong >= 4
            && let Some(other) = alternate(word)
            && votes
                .get(other.as_str())
                .is_none_or(|w| w.strong == 0 && w.rows <= 2)
        {
            replacements.insert(other, word.to_owned());
        }
    }
    let wrapped = wrapped_changes(lines, bounds, &eligible, &replacements);
    if replacements.is_empty() {
        return;
    }
    for (i, line) in lines.iter_mut().enumerate() {
        if !eligible(i) || !(0.97..0.99).contains(&line.mean_confidence) {
            continue;
        }
        // Only whole tokens match. The two forms have identical byte lengths.
        let changes: Vec<_> = words(&line.text)
            .filter_map(|(start, word)| {
                replacements
                    .get(word)
                    .map(|new| (start..start + word.len(), new))
            })
            .collect();
        for (range, word) in changes {
            line.text.replace_range(range, word);
        }
    }
    for (i, start, part) in wrapped {
        lines[i]
            .text
            .replace_range(start..start + part.len(), &part);
    }
}

fn boundary(c: char) -> bool {
    !matches!(c, 'ァ'..='ヺ' | 'ー')
}

fn follows(upper: [i32; 4], lower: [i32; 4]) -> bool {
    let [x, y, right, bottom] = upper.map(i64::from);
    let [left, top, _, end] = lower.map(i64::from);
    let h = bottom - y;
    h > 0
        && right - x >= 12 * h
        && (left - x).abs() <= h
        && (end - top - h).abs() <= h / 4
        && (h / 4..=h * 3 / 2).contains(&(top - bottom))
}

// Keep the original row boundaries. A partial token never supplies a vote.
fn wrapped_changes(
    lines: &[RecognizeResult],
    bounds: &[[i32; 4]],
    eligible: &impl Fn(usize) -> bool,
    replacements: &HashMap<String, String>,
) -> Vec<(usize, usize, String)> {
    let mut changes = Vec::new();
    if bounds.len() != lines.len() || replacements.is_empty() {
        return Vec::new();
    }
    let mut counts = HashMap::new();
    let mut contested = HashSet::new();
    for (i, upper) in lines.iter().enumerate() {
        let a = upper.text.rsplit(boundary).next().unwrap_or_default();
        if !eligible(i)
            || a.chars().count() < 2
            || !replacements.keys().any(|word| word.starts_with(a))
        {
            continue;
        }
        let mut below = (0..lines.len()).filter(|&j| eligible(j) && follows(bounds[i], bounds[j]));
        let Some(j) = below.next() else { continue };
        if below.next().is_some()
            || (0..lines.len()).any(|k| k != i && eligible(k) && follows(bounds[k], bounds[j]))
        {
            continue;
        }
        let lower = &lines[j];
        let b = lower.text.split(boundary).next().unwrap_or_default();
        if b.chars().count() < 2 {
            continue;
        }
        let key = format!("{a}{b}");
        let Some(new) = replacements.get(&key) else {
            continue;
        };
        let (idx, start, part) = if new.starts_with(a) {
            (j, 0, &new[a.len()..])
        } else {
            (i, upper.text.len() - a.len(), &new[..a.len()])
        };
        *counts.entry(key.clone()).or_insert(0usize) += 1;
        let partner = if idx == i { lower } else { upper };
        if lines[idx].mean_confidence >= 0.99 {
            contested.insert(key);
        } else if (0.97..0.99).contains(&lines[idx].mean_confidence)
            && (0.99..=1.0).contains(&partner.mean_confidence)
        {
            changes.push((idx, start, part.to_owned(), key));
        }
    }
    changes
        .into_iter()
        .filter_map(|(i, start, part, key)| {
            (counts[&key] <= 2 && !contested.contains(&key)).then_some((i, start, part))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str, mean_confidence: f32) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence,
        }
    }

    #[test]
    fn only_a_weak_internal_mark_changes_in_either_direction() {
        for (word, other, expected) in [
            ("コンピューター", "コンビューター", "コンピューター"),
            ("ナビゲーション", "ナピゲーション", "ナピゲーション"),
            ("テレビジョン", "テレピジョン", "テレビジョン"),
        ] {
            let mut lines = vec![row(word, 0.999); 4];
            lines.push(row(&format!("次の{other} 12、{other}"), 0.98));
            restore(&mut lines, &[], |_| true);
            assert_eq!(lines[4].text, format!("次の{expected} 12、{expected}"));
            assert_eq!(lines[4].mean_confidence, 0.98);
        }
    }

    #[test]
    fn repeated_mentions_do_not_overrule_conflicting_or_insufficient_rows() {
        for case in 0..9 {
            let mut lines = vec![row("コンピューター、コンピューター", 0.999); 4];
            lines.push(row("コンビューター", 0.98));
            match case {
                0 => lines[0].mean_confidence = 0.98,
                1 => lines.push(row("コンビューター", 0.99)),
                2 => lines[4].mean_confidence = 0.96,
                3 => lines[4].text.push('ズ'),
                4 => lines[4].mean_confidence = 0.99,
                5 => lines.extend(vec![row("コンビューター", 0.98); 2]),
                6 => lines[4].text = "コンビユータ".into(),
                _ => {}
            }
            let before = lines[4].text.clone();
            restore(&mut lines, &[], |i| {
                !(case == 7 && i == 0 || case == 8 && i == 4)
            });
            assert_eq!(lines[4].text, before, "case {case}");
        }
    }
    #[test]
    fn an_inferred_join_cannot_veto_an_independent_whole_word() {
        let mut lines = vec![row("テレビジョン", 0.999); 4];
        lines.extend([
            row("記事のテレピ", 0.999),
            row("ジョンの説明", 0.999),
            row("テレピジョン", 0.98),
            row("記事のテレピ", 0.98),
            row("ジョンの説明", 0.999),
        ]);
        let mut bounds = vec![[0; 4]; 4];
        bounds.extend([
            [10, 10, 430, 30],
            [10, 50, 220, 70],
            [0; 4],
            [10, 150, 430, 170],
            [10, 190, 220, 210],
        ]);
        restore(&mut lines, &bounds, |_| true);
        assert_eq!(lines[6].text, "テレビジョン");
        assert_eq!(lines[7].text, "記事のテレピ");
    }

    #[test]
    fn wrapped_mark_requires_aligned_rows_and_full_word_support() {
        for case in 0..11 {
            let mut lines = vec![row("テレビジョン", 0.999); 4];
            lines.push(row("ジョンの説明", 0.999));
            lines.push(row("新しいテレピ", 0.98));
            let mut bounds = vec![[0, 0, 0, 0]; 4];
            bounds.extend([[10, 50, 220, 70], [30, 10, 440, 30]]);
            match case {
                0 => {}
                1 => {
                    lines[4] = row("ピジョンの説明", 0.98);
                    lines[5] = row("新しいテレ", 0.999);
                }
                2 => bounds[4][0] = 150,
                3 => bounds[4] = [10, 150, 220, 170],
                4 => lines[4].text = "ジョンズの説明".into(),
                5 => lines[5].mean_confidence = 0.999,
                6 => {
                    lines.push(lines[4].clone());
                    bounds.push(bounds[4]);
                }
                7 => bounds[5][2] = 100,
                8 => {
                    lines.extend(vec![row("テレピジョン", 0.98); 2]);
                    bounds.extend([[0; 4]; 2]);
                }
                10 => lines[4].mean_confidence = 0.975,
                _ => {}
            }
            let before = lines.clone();
            restore(&mut lines, &bounds, |i| case != 9 || i != 4);
            assert_eq!(
                lines[5].text,
                if case == 0 || case == 8 {
                    "新しいテレビ"
                } else {
                    &before[5].text
                },
                "case {case}"
            );
            assert_eq!(
                lines[4].text,
                if case == 1 {
                    "ビジョンの説明"
                } else {
                    &before[4].text
                },
                "case {case}"
            );
        }
    }
}
