//! Confirm a missing Japanese separator with both the pixels and a short read.
use super::parseq::RecognizeResult;
use crate::pipeline::crop::{BBox, CroppedImage, crop_rgb_u8};

fn japanese(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '一'..='鿿' | '々')
}

pub(crate) fn recover(
    base: &RecognizeResult,
    crop: &CroppedImage,
    mut read: impl FnMut(&CroppedImage) -> anyhow::Result<RecognizeResult>,
) -> Option<RecognizeResult> {
    let (w, h) = (crop.width, crop.height);
    if h < 16
        || w < h.checked_mul(7)?
        || w.checked_mul(h)?.checked_mul(3)? != crop.data.len()
        || !(0.98..=1.0).contains(&base.mean_confidence)
        || base.text.contains(['・', ':', '：'])
        || !base
            .text
            .split(|c| !japanese(c))
            .any(|s| s.chars().count() >= 6)
    {
        return None;
    }
    let (center, mark) = locate(crop)?;
    let start = center.checked_sub(7 * h / 2)?;
    let end = start + 7 * h;
    if end > w {
        return None;
    }
    let local = crop_rgb_u8(&crop.data, w, h, BBox::new(start, 0, end, h)).ok()?;
    let candidate = read(&local).ok()?;
    let (a, b) = candidate.text.split_once(if mark == '：' {
        &[':', '：'][..]
    } else {
        &['・'][..]
    })?;
    if !(0.98..=1.0).contains(&candidate.mean_confidence)
        || a.chars().count() != 3
        || b.chars().count() != 3
        || !a.chars().chain(b.chars()).all(japanese)
    {
        return None;
    }
    let context = format!("{a}{b}");
    let pos = base.text.find(&context)?;
    if base.text.rfind(&context)? != pos {
        return None;
    }
    let mut result = base.clone();
    result.text.insert(pos + a.len(), mark);
    result.mean_confidence = result.mean_confidence.min(candidate.mean_confidence);
    Some(result)
}

fn locate(crop: &CroppedImage) -> Option<(usize, char)> {
    let (w, h) = (crop.width, crop.height);
    let ink = |x: usize, y: usize| {
        let i = (y * w + x) * 3;
        crop.data[i..i + 3].iter().all(|&v| v < 160)
    };
    let occupied = |x| (0..h).any(|y| ink(x, y));
    let mut found = None;
    let mut x = 0;
    while x < w {
        let previous = x;
        while x < w && !occupied(x) {
            x += 1;
        }
        let start = x;
        while x < w && occupied(x) {
            x += 1;
        }
        if previous == 0
            || start - previous < h * 2 / 5
            || !(2..=h / 4).contains(&(x - start))
            || (x..w).take_while(|&i| !occupied(i)).count() < h * 2 / 5
        {
            continue;
        }
        let mut edges = Vec::new();
        let mut active = false;
        for y in 0..h {
            let marked = (start..x).any(|i| ink(i, y));
            if marked != active {
                edges.push(y);
            }
            active = marked;
        }
        let small = |a: usize, b: usize| (2..=h / 4).contains(&(b - a));
        let mark = match edges[..] {
            [a, b] if small(a, b) && (a + b).abs_diff(h) <= h / 5 => '・',
            [a, b, c, d]
                if small(a, b)
                    && small(c, d)
                    && a >= h / 5
                    && a + b <= h
                    && c >= h / 2
                    && d < h
                    && c - b >= h / 8 =>
            {
                '：'
            }
            _ => continue,
        };
        if found.is_some() {
            return None;
        }
        found = Some(((start + x) / 2, mark));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(h: usize, colon: bool) -> CroppedImage {
        let w = h * 9;
        let mut data = vec![255; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let body = x / h != 4 && (1..h - 1).contains(&(x % h));
                let dot = x.abs_diff(w / 2) <= h / 14
                    && if colon {
                        y.abs_diff(h * 2 / 5 + 1) <= h / 16 || y.abs_diff(h * 4 / 5) <= h / 16
                    } else {
                        y.abs_diff(h / 2) <= h / 14
                    };
                if body || dot {
                    data[(y * w + x) * 3..(y * w + x + 1) * 3].fill(0);
                }
            }
        }
        CroppedImage {
            data,
            width: w,
            height: h,
        }
    }

    fn result(text: &str) -> RecognizeResult {
        RecognizeResult {
            text: text.to_owned(),
            mean_confidence: 0.999,
        }
    }

    proptest::proptest! {
        #[test]
        fn only_insert_the_mark_supported_by_ink_and_context(h in 22usize..48, colon in proptest::bool::ANY) {
            let base=result("本日の予定受付会場");
            let actual=recover(&base,&sample(h,colon),|crop|{
                assert_eq!(crop.width,7*h);
                Ok(result(if colon {"日の予:定受付"} else {"日の予・定受付"}))
            }).unwrap();
            proptest::prop_assert_eq!(actual.text, if colon {"本日の予：定受付会場"} else {"本日の予・定受付会場"});
        }
    }

    #[test]
    fn ambiguity_or_read_failure_leaves_the_line_alone() {
        let base = result("本日の予定受付会場");
        let crop = sample(26, false);
        for text in [
            "日の予:定受付",
            "日の予・定受村",
            "日の予定受付",
            "日の予・定受",
            "Aの予・定受付",
        ] {
            assert!(recover(&base, &crop, |_| Ok(result(text))).is_none());
        }
        assert!(recover(&base, &crop, |_| anyhow::bail!("unavailable")).is_none());
        for text in ["日の予定受付日の予定受付", "本日の予・定受付会場"] {
            assert!(recover(&result(text), &crop, |_| Ok(result("日の予・定受付"))).is_none());
        }
        let mut blank = crop;
        blank.data.fill(255);
        assert!(recover(&base, &blank, |_| panic!("blank")).is_none());
    }
}
