//! Re-read a line only when an isolated hollow mark lies beyond its lower right edge.
use super::connect::RecognizedLine;
use super::crop::{BBox, CroppedImage, crop_rgb_u8};
use crate::infer::parseq::RecognizeResult;

pub(crate) fn recover(
    line: &RecognizedLine,
    rgb: &[u8],
    width: usize,
    height: usize,
    mut read: impl FnMut(&CroppedImage) -> anyhow::Result<(RecognizeResult, RecognizeResult)>,
) -> Option<RecognizedLine> {
    let hira = |c: char| matches!(c, 'ぁ'..='ゖ');
    let n = line.text.chars().count();
    if !(4..=24).contains(&n)
        || !(0.8..0.99).contains(&line.confidence)
        || line.text.chars().filter(|&c| hira(c)).count() * 2 < n
        || !line.text.ends_with(hira)
        || width.checked_mul(height)?.checked_mul(3)? != rgb.len()
    {
        return None;
    }
    let [x, y, r, b] = line.bbox_xyxy.map(|v| v as usize);
    if x >= r || y >= b || r > width || b > height {
        return None;
    }
    let scale = (r - x).min(b - y);
    if scale < 24 || (r - x).max(b - y) < scale * 3 {
        return None;
    }
    let (right, bottom) = mark_extent(rgb, width, height, r, b, scale, line.is_vertical)?;
    let crop = crop_rgb_u8(rgb, width, height, BBox::new(x, y, right, bottom)).ok()?;
    let (short, long) = read(&crop).ok()?;
    if short.text != long.text
        || ![short.mean_confidence, long.mean_confidence]
            .into_iter()
            .all(|v| (0.85..=1.).contains(&v))
    {
        return None;
    }
    let body = short.text.strip_suffix('。')?;
    if body.chars().count() != n {
        return None;
    }
    let mut changed = line.text.chars().zip(body.chars()).filter(|(a, b)| a != b);
    if let Some((a, b)) = changed.next()
        && (!hira(a) || !hira(b) || changed.next().is_some())
    {
        return None;
    }
    Some(RecognizedLine {
        bbox_xyxy: [
            line.bbox_xyxy[0],
            line.bbox_xyxy[1],
            right.try_into().ok()?,
            bottom.try_into().ok()?,
        ],
        text: short.text,
        confidence: short.mean_confidence.min(long.mean_confidence),
        is_vertical: line.is_vertical,
    })
}

fn mark_extent(
    rgb: &[u8],
    w: usize,
    h: usize,
    r: usize,
    b: usize,
    scale: usize,
    vertical: bool,
) -> Option<(usize, usize)> {
    let ink = |x: usize, y: usize| {
        let i = (y * w + x) * 3;
        rgb[i..i + 3].iter().map(|&v| u16::from(v)).sum::<u16>() < 3 * 160
    };
    let left = if vertical { r - scale / 3 } else { r };
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    let mut area = 0;
    for y in b..(b + scale / 2).min(h) {
        for x in left..(r + scale / 2).min(w) {
            if ink(x, y) {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
                area += 1;
            }
        }
    }
    if area == 0 || y0 == b || x0 == left || x1 <= r {
        return None;
    }
    let (dx, dy) = (x1 - x0, y1 - y0);
    if dx.min(dy) < (scale / 9).max(5)
        || dx.max(dy) > scale / 4
        || dx.abs_diff(dy) > scale / 12
        || area * 5 < dx * dy
        || area * 5 > dx * dy * 3
    {
        return None;
    }
    // Require ink on both sides of a clear center along both axes.
    let (cx, cy) = (x0 + dx / 2, y0 + dy / 2);
    if (cy - 1..=cy).any(|y| (cx - 1..=cx).any(|x| ink(x, y)))
        || !(x0..cx).any(|x| ink(x, cy))
        || !(cx..x1).any(|x| ink(x, cy))
        || !(y0..cy).any(|y| (cx - 1..=cx + 1).any(|x| ink(x, y)))
        || !(cy..y1).any(|y| (cx - 1..=cx + 1).any(|x| ink(x, y)))
    {
        return None;
    }
    let pad = (scale / 16).min(y0 - b);
    Some(((x1 + pad).min(w), (y1 + pad).min(h)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(text: &str) -> RecognizeResult {
        RecognizeResult {
            text: text.into(),
            mean_confidence: 0.98,
        }
    }

    fn sample(vertical: bool, solid: bool) -> (RecognizedLine, Vec<u8>) {
        let (r, b) = if vertical { (48, 210) } else { (210, 48) };
        let line = RecognizedLine {
            bbox_xyxy: [8, 8, r as i32, b as i32],
            text: "赤いほしです".into(),
            confidence: 0.92,
            is_vertical: vertical,
        };
        let mut data = vec![255; 256 * 256 * 3];
        let x0 = if vertical { r - 4 } else { r + 6 };
        for y in 0..8 {
            for x in 0..8 {
                if solid || x == 0 || x == 7 || y == 0 || y == 7 {
                    let i = ((b + 5 + y) * 256 + x0 + x) * 3;
                    data[i..i + 3].fill(0);
                }
            }
        }
        (line, data)
    }

    #[test]
    fn matching_reads_recover_the_stop_in_both_directions() {
        for vertical in [false, true] {
            let (line, data) = sample(vertical, false);
            for text in ["赤いほしです。", "赤いぼしです。"] {
                let out = recover(&line, &data, 256, 256, |c| {
                    assert!(c.height > line.bbox_xyxy[3] as usize - 8);
                    Ok((result(text), result(text)))
                })
                .unwrap();
                assert_eq!(out.text, text);
                assert_eq!(out.is_vertical, vertical);
                assert!(out.bbox_xyxy[3] > line.bbox_xyxy[3]);
            }
        }
    }

    #[test]
    fn solid_marks_disagreement_and_unrelated_changes_are_not_recovered() {
        let (line, solid) = sample(false, true);
        let (_, data) = sample(false, false);
        for rgb in [&solid[..], &data[1..]] {
            assert!(recover(&line, rgb, 256, 256, |_| panic!("no hollow mark")).is_none());
        }
        for text in [
            "赤いほしです",
            "青いほしです。",
            "赤いほしでした。",
            "赤いほし。",
            "赤いほしです、",
        ] {
            assert!(
                recover(&line, &data, 256, 256, |_| Ok((result(text), result(text)))).is_none()
            );
        }
        assert!(
            recover(&line, &data, 256, 256, |_| Ok((
                result("赤いほしです。"),
                result("赤いぼしです。")
            )))
            .is_none()
        );
    }

    #[test]
    fn thin_stroke_may_miss_the_exact_center_column() {
        let (line, mut data) = sample(false, false);
        let i = ((48 + 5 + 7) * 256 + 210 + 6 + 4) * 3;
        data[i..i + 3].fill(255);
        let text = "赤いほしです。";
        assert!(recover(&line, &data, 256, 256, |_| Ok((result(text), result(text)))).is_some());
    }
}
