//! Restore paired em dashes inside Japanese quotations in reading order.
use crate::{
    app::PreparedLineCrop,
    infer::ink_runs::{self, Run},
    pipeline::{connect::RecognizedLine, crop::CroppedImage},
};

fn quoted(text: &str) -> bool {
    let japanese = |c: char| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '一'..='鿿');
    if text.contains("://") {
        return false;
    }
    let mut parts = text.split('-');
    let (Some(before), Some(body), Some(after), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let brackets = ['「', '『', '」', '』'];
    let Some(start) = before.find(brackets) else {
        return false;
    };
    let title = &before[start..];
    let close = if title.starts_with('「') {
        '」'
    } else if title.starts_with('『') {
        '』'
    } else {
        return false;
    };
    title.chars().skip(1).all(|c| !brackets.contains(&c))
        && title.chars().any(japanese)
        && body.chars().filter(|&c| japanese(c)).count() >= 2
        && !body.contains(brackets)
        && body.starts_with(japanese)
        && body.ends_with(japanese)
        && after
            .strip_prefix(close)
            .is_some_and(|tail| !tail.contains(brackets))
}

fn dash_geometry(mark: Run, h: usize) -> Option<(f64, f64)> {
    let length = (mark.right - mark.left) as f64 / h as f64;
    let center = (mark.left + mark.right) as f64 / 2.0;
    ((0.45..=1.1).contains(&length)
        && (mark.bottom - mark.top) * 6 <= h
        && (mark.bottom + mark.top).abs_diff(h) * 4 <= h)
        .then_some((center, length))
}

// A faint connection can join the last dash to a closing bracket. Require
// both a dark horizontal stroke and the remaining upright in the same run.
fn touching_bracket(crop: &CroppedImage, marks: &[Run], expected: f64) -> Option<f64> {
    let h = crop.height;
    let dark = ink_runs::runs_at(crop, 112);
    let mut candidates = dark.iter().enumerate().filter_map(|(i, &bar)| {
        let (center, length) = dash_geometry(bar, h)?;
        if (center - expected).abs() > h as f64 * 0.75 {
            return None;
        }
        let joined = marks.iter().find(|m| {
            m.left <= bar.left
                && bar.left - m.left <= 1
                && m.right > bar.right
                && (m.bottom - m.top) * 2 >= h
        })?;
        let next = dark.get(i + 1)?;
        if !(1..=2).contains(&(next.left - bar.right)) {
            return None;
        }
        dark[i + 1..]
            .iter()
            .take_while(|r| r.right <= joined.right)
            .any(|r| (r.bottom - r.top) * 2 >= h)
            .then_some(length)
    });
    let length = candidates.next()?;
    candidates.next().is_none().then_some(length)
}

// Project half- and full-width cells to locate the mark, then measure the
// entire isolated ink run. A short hyphen or a low stroke isn't a dash.
fn widths(text: &str, crop: &CroppedImage) -> Option<Vec<f64>> {
    let (w, h) = (crop.width, crop.height);
    if h < 12 || w.checked_mul(h)?.checked_mul(3)? != crop.data.len() {
        return None;
    }
    let units = |s: &str| {
        s.chars()
            .map(|c| if c.is_ascii() && c != '-' { 1.0 } else { 2.0 })
            .sum::<f64>()
    };
    let pitch = w as f64 / units(text);
    let mut positions = text
        .match_indices('-')
        .map(|(i, _)| (units(&text[..i]) + 1.0) * pitch);
    let mut lengths = Vec::new();
    let marks = ink_runs::runs(crop);
    for &mark in &marks {
        if let Some((center, length)) = dash_geometry(mark, h) {
            if (center - positions.next()?).abs() > h as f64 * 0.75 {
                return None;
            }
            lengths.push(length);
        }
    }
    if let Some(expected) = positions.next() {
        if !text.rsplit_once('-')?.1.starts_with(['」', '』']) {
            return None;
        }
        lengths.push(touching_bracket(crop, &marks, expected)?);
    }
    positions.next().is_none().then_some(lengths)
}

pub(crate) fn restore(lines: &mut [RecognizedLine], crops: &[PreparedLineCrop]) {
    for i in 0..lines.len() {
        let line = &lines[i];
        if !line.text.contains(['「', '『']) || !line.text.contains('-') {
            continue;
        }
        let end = if line.text.matches('-').count() == 1 {
            let Some(next) = lines.get(i + 1) else {
                continue;
            };
            let [x, y, _, b] = line.bbox_xyxy.map(i64::from);
            let [l, t, _, bottom] = next.bbox_xyxy.map(i64::from);
            let h = b - y;
            if h <= 0
                || (x - l).abs() > h
                || !(0..=2 * h).contains(&(t - b))
                || (bottom - t - h).abs() > h / 4
            {
                continue;
            }
            i + 1
        } else {
            i
        };
        let pair = &mut lines[i..=end];
        if pair
            .iter()
            .any(|l| l.is_vertical || !(0.97..=1.).contains(&l.confidence))
            || !quoted(&pair.iter().map(|l| l.text.as_str()).collect::<String>())
        {
            continue;
        }
        let lengths = pair.iter().try_fold(Vec::new(), |mut all, l| {
            let p = crops
                .iter()
                .find(|p| !p.is_vertical && p.bbox_xyxy == l.bbox_xyxy)?;
            all.extend(widths(&l.text, &p.crop)?);
            Some(all)
        });
        if let Some([a, b]) = lengths.as_deref()
            && (a - b).abs() <= 0.15
        {
            for l in pair {
                l.text = l.text.replace('-', "—");
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::crop::CroppedImage;

    fn row(text: &str, y: i32, marks: &[(usize, usize)]) -> (RecognizedLine, PreparedLineCrop) {
        let width = text.chars().count() * 20;
        let mut crop = CroppedImage {
            width,
            height: 20,
            data: vec![255; width * 60],
        };
        for &(cell, len) in marks {
            let x = cell * 20 + (20 - len) / 2;
            crop.data[(width * 9 + x) * 3..(width * 9 + x + len) * 3].fill(0);
        }
        let bbox_xyxy = [0, y, width as i32, y + 20];
        (
            RecognizedLine {
                text: text.into(),
                bbox_xyxy,
                is_vertical: false,
                confidence: 0.99,
            },
            PreparedLineCrop {
                crop,
                bbox_xyxy,
                is_vertical: false,
                confidence: 1.,
                pred_char_count: 0.,
            },
        )
    }

    #[test]
    fn faint_contact_can_separate_the_last_dash_from_a_dark_closing_bracket() {
        let raw = "『風景-空と海-』";
        for (bridge, vertical, cell, expected) in [
            (140, 0, 7, true),
            (80, 0, 7, false),
            (140, 145, 7, false),
            (140, 0, 3, false),
        ] {
            let (mut line, mut image) = row(raw, 0, &[(3, 12), (7, 12)]);
            let x = cell * 20 + 16;
            let crop = &mut image.crop;
            let i = (crop.width * 9 + x) * 3;
            crop.data[i..i + 3].fill(bridge);
            for y in 1..19 {
                let at = (crop.width * y + x + 1) * 3;
                crop.data[at..at + 6].fill(vertical);
            }
            restore(std::slice::from_mut(&mut line), &[image]);
            assert_eq!(
                line.text,
                if expected {
                    "『風景—空と海—』"
                } else {
                    raw
                }
            );
        }
    }

    #[test]
    fn a_quoted_pair_needs_two_aligned_strokes_at_the_expected_positions() {
        let raw = "『風景-空と海-』";
        let run = |s, marks: &[(usize, usize)]| {
            let (mut line, crop) = row(s, 0, marks);
            restore(std::slice::from_mut(&mut line), &[crop]);
            line.text
        };
        let pair = [(3, 14), (7, 13)];
        assert_eq!(run(raw, &pair), "『風景—空と海—』");
        for bad in [
            &[(3, 6), (7, 6)][..],
            &[(3, 14)],
            &[(3, 10), (7, 18)],
            &[(1, 14), (7, 14)],
        ] {
            assert_eq!(run(raw, bad), raw);
        }
        for other in [
            "『風景-空と海-」",
            "『風景-123-』",
            "『風景-空-海-』",
            "「資料-ABC-」",
            "『風景-空と海-図』",
            "『風景-空と海-』https://a",
        ] {
            assert_eq!(run(other, &pair), other);
        }
    }

    #[test]
    fn wrapped_quotes_require_neighboring_horizontal_rows_and_both_images() {
        for case in 0..6 {
            let (a, ac) = row("「調査-山と", 0, &[(3, 11)]);
            let (mut b, mut bc) = row("川の記録-」", 30, &[(4, 11)]);
            match case {
                1 => b.is_vertical = true,
                2 => b.confidence = 0.85,
                3 => {
                    b.bbox_xyxy[1] = 120;
                    b.bbox_xyxy[3] = 140;
                    bc.bbox_xyxy = b.bbox_xyxy;
                }
                4 => bc.bbox_xyxy[0] = 10,
                5 => bc.crop.data.clear(),
                _ => {}
            }
            let mut lines = [a, b];
            restore(&mut lines, &[bc, ac]);
            assert_eq!(
                lines[0].text,
                if case == 0 {
                    "「調査—山と"
                } else {
                    "「調査-山と"
                }
            );
            assert_eq!(
                lines[1].text,
                if case == 0 {
                    "川の記録—」"
                } else {
                    "川の記録-」"
                }
            );
        }
    }
}
