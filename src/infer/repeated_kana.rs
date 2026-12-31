//! Resolve a single ambiguous voicing mark using independent lines on this page.
use super::parseq::RecognizeResult;
use std::collections::HashMap;

fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let boundary = |c| !matches!(c, 'ァ'..='ヺ' | 'ー');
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

pub(crate) fn restore(lines: &mut [RecognizeResult], eligible: impl Fn(usize) -> bool) {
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
                .is_some_and(|w| w.strong == 0 && w.rows <= 2)
        {
            replacements.insert(other, word.to_owned());
        }
    }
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
            restore(&mut lines, |_| true);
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
            restore(&mut lines, |i| {
                !(case == 7 && i == 0 || case == 8 && i == 4)
            });
            assert_eq!(lines[4].text, before, "case {case}");
        }
    }
}
