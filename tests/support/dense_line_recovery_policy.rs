use super::*;
use crate::pipeline::line_chunks::{crop_line_chunk_rgb_u8, split_line_for_input};
use proptest::prelude::*;
use std::cell::Cell;
fn rec(text: &str, confidence: f32) -> RecognizeResult {
    RecognizeResult {
        text: text.into(),
        mean_confidence: confidence,
    }
}
fn image(groups: usize, height: usize, glyph_height: usize) -> (Vec<u8>, usize) {
    let width = groups * 28;
    let mut rgb = vec![255; width * height * 3];
    for group in 0..groups {
        for y in 2..2 + glyph_height {
            for x in group * 28 + 3..group * 28 + 17 {
                rgb[(y * width + x) * 3..(y * width + x + 1) * 3].copy_from_slice(&[20, 40, 60]);
            }
        }
    }
    (rgb, width)
}
#[test]
fn accepts_only_real_chunk_outputs_and_keeps_original_rgb() {
    let (rgb, w) = image(100, 24, 18);
    let original = rgb.clone();
    let chunks = split_line_for_input(&rgb, w, 24, 220, 768, 24).unwrap();
    assert!(chunks.len() > 1);
    let crops: Vec<_> = (0..chunks.len())
        .map(|i| crop_line_chunk_rgb_u8(&rgb, w, 24, &chunks, i).unwrap())
        .collect();
    let mut index = 0;
    let result = recover_dense_horizontal_line(
        &rec("欠落", 0.99),
        &rgb,
        w,
        24,
        (768, 24),
        |data, cw, ch| {
            let crop = &crops[index];
            assert_eq!((cw, ch), (crop.width, crop.height));
            assert_eq!(data, crop.data);
            index += 1;
            Ok(rec(
                "甲乙丙丁戊己庚辛壬癸",
                if index % 2 == 0 { 1.0 } else { 0.9 },
            ))
        },
    )
    .expect("many supported glyphs explain a truncated prefix");
    assert_eq!(index, chunks.len());
    assert_eq!(rgb, original);
    let expected = std::iter::repeat_n("甲乙丙丁戊己庚辛壬癸", chunks.len())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(result.text, expected);
    assert!(
        (result.mean_confidence
            - (0.9f32 * (index.div_ceil(2)) as f32 + 1.0 * (index / 2) as f32) / index as f32)
            .abs()
            < 0.00001
    );
}
#[test]
fn ineligible_inputs_never_call_recognition() {
    let (rgb, w) = image(100, 24, 18);
    for (text, width, height, input, data) in [
        ("ABCDEFGHIJKLMNOPQ", w, 24, (768, 24), rgb.as_slice()),
        ("AB", w, 24, (0, 24), rgb.as_slice()),
        ("AB", w, 24, (768, 0), rgb.as_slice()),
        ("AB", w, 0, (768, 24), rgb.as_slice()),
        ("AB", usize::MAX, 24, (768, 24), rgb.as_slice()),
        ("AB", w, 24, (768, 24), &rgb[..rgb.len() - 1]),
    ] {
        assert!(
            recover_dense_horizontal_line(
                &rec(text, 0.9),
                data,
                width,
                height,
                input,
                |_, _, _| panic!("ineligible")
            )
            .is_none()
        );
    }
    for (groups, h, gh) in [(39, 24, 18), (100, 11, 7), (100, 24, 7)] {
        let (data, width) = image(groups, h, gh);
        assert!(
            recover_dense_horizontal_line(
                &rec("AB", 0.9),
                &data,
                width,
                h,
                (768, 24),
                |_, _, _| panic!("insufficient support")
            )
            .is_none()
        );
    }
    for color in [0, 255] {
        assert!(
            recover_dense_horizontal_line(
                &rec("", 0.9),
                &vec![color; w * 24 * 3],
                w,
                24,
                (768, 24),
                |_, _, _| panic!("flat image")
            )
            .is_none()
        );
    }
    // Exact aspect boundary is excluded even with enough supported ink groups.
    let (data, width) = image(100, 25, 18);
    assert!(
        recover_dense_horizontal_line(
            &rec("AB", 0.9),
            &data,
            width,
            25,
            (1344, 24),
            |_, _, _| panic!("aspect boundary")
        )
        .is_none()
    );
}
#[test]
fn support_must_explain_four_times_the_initial_text() {
    let (data, w) = image(60, 16, 12);
    assert!(
        recover_dense_horizontal_line(
            &rec("ABCDEFGHIJKLMNOP", 0.99),
            &data,
            w,
            16,
            (768, 24),
            |_, _, _| panic!("not enough groups")
        )
        .is_none()
    );
}
#[test]
fn failed_or_uncertain_chunks_abort_without_replacing_the_base() {
    let (data, w) = image(100, 24, 18);
    for score in [0.8999, 1.0001, f32::NAN, f32::INFINITY, -1.0] {
        let count = Cell::new(0);
        assert!(
            recover_dense_horizontal_line(&rec("AB", 0.99), &data, w, 24, (768, 24), |_, _, _| {
                count.set(count.get() + 1);
                Ok(rec("甲乙丙丁戊己庚辛", score))
            })
            .is_none()
        );
        assert_eq!(count.get(), 1);
    }
    assert!(
        recover_dense_horizontal_line(&rec("AB", 0.99), &data, w, 24, (768, 24), |_, _, _| Err(
            anyhow::anyhow!("inference failed")
        ))
        .is_none()
    );
    assert!(
        recover_dense_horizontal_line(&rec("AB", 0.99), &data, w, 24, (768, 24), |_, _, _| Ok(
            rec("", 1.0)
        ))
        .is_none()
    );
}
#[test]
fn short_or_repetitive_candidates_do_not_explain_dense_text() {
    let (data, w) = image(100, 24, 18);
    for text in [
        "a",
        "IIIIIIIIIIIIIIIIIIII",
        "甲甲甲甲甲甲甲甲甲甲",
        "--------------------",
    ] {
        assert!(
            recover_dense_horizontal_line(&rec("AB", 0.99), &data, w, 24, (768, 24), |_, _, _| Ok(
                rec(text, 1.0)
            ))
            .is_none(),
            "{text}"
        );
    }
}
#[test]
fn distinct_but_too_short_candidate_is_rejected() {
    let (data, w) = image(100, 24, 18);
    let calls = Cell::new(0);
    let out =
        recover_dense_horizontal_line(&rec("AB", 0.99), &data, w, 24, (768, 24), |_, _, _| {
            calls.set(calls.get() + 1);
            Ok(rec(if calls.get() == 1 { "abcd" } else { "x" }, 1.0))
        });
    assert!(
        calls.get() + 3 < 50,
        "fixture must emit less than half the supported groups"
    );
    assert!(out.is_none());
}

proptest! {
    #[test]
    fn insufficient_ink_height_is_always_skipped(groups in 40usize..140,h in 12usize..48) {
        let (data,w)=image(groups,h,h/3-1);
        let out=recover_dense_horizontal_line(&rec("AB",0.99),&data,w,h,(256,24),|_,_,_|panic!("short marks are not glyphs"));
        prop_assert!(out.is_none());
    }
}

/// 生モデルの停止を確認し、真値を渡さずに全幅の元RGBから復旧する。
#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires pinned 100-character model"]
fn dense_full_width_model_recovers_four_frozen_japanese_lines() {
    use crate::{infer::cached::ParseqPool, io::load_rgb_u8};
    use std::path::Path;
    let pool = ParseqPool::load_for_fragments(
        Path::new("models/parseq-ndl-24x768-100-tiny-153epoch-tegaki3-r8data-202604.onnx"),
        Path::new("models/NDLmoji.yaml"),
        1,
    )
    .unwrap();
    for name in [
        "japanese_gothic24",
        "japanese_gothic36",
        "japanese_mincho24",
        "japanese_mincho36",
    ] {
        let image = load_rgb_u8(
            &Path::new("tests/fixtures/long_line_split/images").join(format!("{name}.png")),
        )
        .unwrap();
        let base = pool
            .recognize_rgb_u8(&image.data, image.width, image.height)
            .unwrap();
        assert!(base.text.chars().count() <= 16);
        let result = recover_dense_horizontal_line(
            &base,
            &image.data,
            image.width,
            image.height,
            pool.input_dimensions(),
            |rgb, w, h| pool.recognize_horizontal_rgb_u8(rgb, w, h),
        )
        .expect(name);
        let truth = std::fs::read_to_string(
            Path::new("tests/fixtures/long_line_split/truth").join(format!("{name}.txt")),
        )
        .unwrap();
        assert_eq!(result.text, truth, "{name}");
    }
}

#[test]
fn confidence_weights_emitted_characters_without_added_spaces() {
    let (data, w) = image(100, 24, 18);
    let mut calls = 0;
    let mut chars = 0;
    let mut sum = 0.0f64;
    let out =
        recover_dense_horizontal_line(&rec("AB", 0.99), &data, w, 24, (768, 24), |_, _, _| {
            calls += 1;
            let (text, score) = if calls % 2 == 0 {
                ("abcdefgh", 1.0)
            } else {
                ("甲乙丙丁戊己庚辛壬癸", 0.9)
            };
            chars += text.chars().count();
            sum += f64::from(score) * text.chars().count() as f64;
            Ok(rec(text, score))
        })
        .unwrap();
    assert!((out.mean_confidence - (sum / chars as f64) as f32).abs() < 1e-6);
    assert!(
        out.text.chars().count() > chars,
        "real word gaps add unweighted spaces"
    );
}

#[test]
fn overlapping_half_of_smaller_region_is_ambiguous_for_both() {
    for bounds in [
        vec![[0, 0, 100, 20], [50, 0, 150, 20]],
        vec![[0, 0, 100, 20], [10, 5, 90, 15]],
        vec![[78, 0, 2835, 33], [127, 7, 2832, 33]],
    ] {
        assert_eq!(isolated_recovery_regions(&bounds), vec![false, false]);
    }
    assert_eq!(
        isolated_recovery_regions(&[[0, 0, 100, 20], [51, 0, 151, 20]]),
        vec![true, true]
    );
    assert_eq!(
        isolated_recovery_regions(&[[0, 0, 100, 20], [0, 20, 100, 40], [200, 0, 300, 20]]),
        vec![true, true, true]
    );
    assert_eq!(
        isolated_recovery_regions(&[[0, 0, 0, 20], [10, 10, 5, 0]]),
        vec![false, false]
    );
    assert!(isolated_recovery_regions(&[]).is_empty());
    assert_eq!(
        isolated_recovery_regions(&[[i32::MIN, i32::MIN, i32::MAX, i32::MAX]; 2]),
        vec![false, false]
    );
}
proptest! {
    #[test]
    fn ambiguous_regions_are_invariant_under_order_scale_and_translation(scale in 1i32..30,x in -100i32..100,y in -100i32..100,reverse in any::<bool>()) {
        let mut boxes=vec![[x,y,x+100*scale,y+20*scale],[x+25*scale,y,x+125*scale,y+20*scale],[x,y+30*scale,x+100*scale,y+50*scale]];
        let mut expected=vec![false,false,true];if reverse{boxes.reverse();expected.reverse();}
        prop_assert_eq!(isolated_recovery_regions(&boxes),expected);
    }
}

#[test]
fn empty_and_sixteen_character_prefixes_can_be_recovered() {
    let (data, w) = image(100, 24, 18);
    for prefix in ["", "ABCDEFGHIJKLMNOP"] {
        let result = recover_dense_horizontal_line(
            &rec(prefix, 0.99),
            &data,
            w,
            24,
            (768, 24),
            |_, _, _| Ok(rec("甲乙丙丁戊己庚辛壬癸", 0.99)),
        );
        assert!(
            result.is_some(),
            "prefix at supported character boundary: {prefix}"
        );
    }
}

#[test]
fn wider_ascii_retry_keeps_existing_characters_and_demands_a_supported_tail() {
    let base = RecognizeResult {
        text: "abcdefghijk_lmnop".into(),
        mean_confidence: 0.99,
    };
    let try_retry = |width, text: &str, confidence| {
        recover_wide_ascii_prefix(&base, width, 24, (384, 24), || {
            Ok(RecognizeResult {
                text: text.into(),
                mean_confidence: confidence,
            })
        })
    };
    assert!(try_retry(576, "abcdefgh.ijk_lmnop12345678", 0.95).is_some());
    assert!(try_retry(575, "abcdefgh.ijk_lmnop12345678", 0.99).is_none());
    assert!(try_retry(576, "abcdefgh.ijk_lmnop1234567", 0.99).is_none());
    assert!(try_retry(576, "abcdefgh.ijklmnop12345678", 0.99).is_none());
    assert!(try_retry(576, "Abcdefgh.ijk_lmnop12345678", 0.99).is_none());
    assert!(try_retry(576, "abcdefgh.ijk_lmnop12345678", 0.94).is_none());
}

#[test]
fn kana_retry_requires_two_agreeing_prefix_extensions() {
    let base = rec("あかさたな", 0.99);
    let a = "あかさたなはまやらわかきく";
    let b = "あかさたなはまやらわかきけ";
    let recover = |width, a, b| {
        recover_short_kana_prefix(
            &base,
            width,
            24,
            (256, 24),
            || Ok(rec(a, 0.97)),
            || Ok(rec(b, 0.96)),
        )
    };
    assert_eq!(recover(192, a, b).unwrap().text, a);
    assert!(recover(191, a, b).is_none());
    assert!(recover(192, a, "あかさたなはまやらわかき").is_none());
    assert!(recover(192, a, "あかさたなはまやとものくれ").is_none());
    assert!(recover(192, a, "あかさたにほまやらわかきく").is_none());
}

#[test]
fn compressed_line_retry_selects_only_a_local_high_confidence_change() {
    let base = rec(
        "資料の編集手順では入力欄を確認してからアクセシピリティ要件を定めます。",
        0.993,
    );
    let good = "資料の編集手順では入力欄を確認してからアクセシビリティ要件を定めます。";
    assert_eq!(
        recheck_compressed_horizontal(&base, 768, 24, (384, 24), || Ok(rec(good, 0.999)))
            .unwrap()
            .text,
        good
    );
    for (width, text, confidence) in [
        (767, good, 0.999),
        (768, good, 0.995),
        (
            768,
            "資料の編集手順では検索方法を根本から変更して利用者向けに報告します。",
            0.999,
        ),
    ] {
        assert!(
            recheck_compressed_horizontal(&base, width, 24, (384, 24), || Ok(rec(
                text, confidence
            )))
            .is_none()
        );
    }
}

#[test]
fn compressed_kana_retry_requires_same_base_and_strong_support() {
    let original = "「会場のロピースペースを利用する場合の注意事項』をお読みください。";
    let retry = |text: &str, score| {
        recheck_compressed_horizontal(&rec(original, 0.9965), 900, 24, (384, 24), || {
            Ok(rec(text, score))
        })
    };
    let corrected = original.replace('ピ', "ビ").replace('』', "」");
    assert!(retry(&corrected, 0.9995).is_some());
    assert!(retry(&original.replace('ピ', "ビ"), 0.9995).is_some());
    assert!(retry(&corrected, 0.998).is_none());
    assert!(retry(&corrected.replace('ビ', "ミ"), 0.9995).is_none());
    assert!(retry(&corrected.replace('場', "議"), 0.9995).is_none());
    assert!(retry(&corrected.replace('」', "）"), 0.9995).is_none());
}

#[test]
fn padded_reads_must_agree_before_shortening_a_repeated_letter() {
    let base = rec("3 path://aaaa.example.org/folder-", 0.98);
    let (data, width) = image(12, 18, 14);
    let crop = crate::pipeline::crop::CroppedImage {
        data,
        width,
        height: 18,
    };
    let expected = "3 path://aaa.example.co.org/folder-";
    let mut sizes = Vec::new();
    let result = recheck_repeated_ascii(&base, &crop, |rgb, w, h| {
        sizes.push(h);
        let offset = (h - crop.height) / 2 * w * 3;
        assert_eq!(&rgb[offset..offset + crop.data.len()], crop.data);
        assert!(rgb[..offset].iter().all(|&p| p == 255));
        Ok(rec(expected, 0.996))
    });
    assert_eq!(result.unwrap().text, expected);
    assert_eq!(sizes, [22, 24]);
    for second in [
        rec("3 path://aaa.example.org/folder-", 0.995),
        rec(expected, 0.96),
    ] {
        let mut reads = [rec(expected, 0.996), second].into_iter();
        assert!(
            recheck_repeated_ascii(&base, &crop, |_, _, _| Ok(reads.next().unwrap())).is_none()
        );
    }
    for wrong in [
        "3 path://aaa.example.org/file-",
        "4 path://aaa.example.org/folder-",
        "3 path://aa.example.org/folder-",
        "3 path://aaa.example.12.org/folder-",
    ] {
        assert!(recheck_repeated_ascii(&base, &crop, |_, _, _| Ok(rec(wrong, 0.999))).is_none());
    }
    for text in [
        "1 path://5555.example.org/folder-",
        "abcdddd",
        "this is a veeeery long sentence",
    ] {
        assert!(recheck_repeated_ascii(&rec(text, 0.98), &crop, |_, _, _| panic!()).is_none());
    }
}

#[test]
fn both_crops_must_confirm_one_missing_separator_inside_the_overlap() {
    let text = "https://example.org/store/docs/edition/chapter12.html";
    let original = text.replace("store/docs", "storedocs");
    let (data, width) = image(22, 20, 16);
    let crop = crate::pipeline::crop::CroppedImage {
        data,
        width,
        height: 20,
    };
    let retry = |left: &str, right: &str, score| {
        let mut reads = [rec(left, score), rec(right, 0.996)].into_iter();
        recover_ascii_separator(&rec(&original, 0.999), &crop, |_, w, h| {
            assert_eq!((w, h), (width * 65 / 100, 20));
            Ok(reads.next().unwrap())
        })
    };
    let left = &text[..34];
    let right = &text[17..];
    let result = retry(left, right, 0.99).unwrap();
    assert_eq!(result.text, text);
    assert_eq!(result.mean_confidence, 0.99);
    assert!(retry(left, right, 0.9).is_none());
    assert!(retry(left, &right.replace("store/", "store."), 0.99).is_none());
    assert!(retry(&text[..25], right, 0.99).is_none());
    for c in ["X", "4", "@", "//"] {
        let changed = text.replace("store/", &format!("store{c}"));
        assert!(retry(&changed[..34], &changed[17..], 0.99).is_none());
    }
}

#[test]
fn path_reread_requires_agreement_and_preserves_existing_separators_and_numbers() {
    let original = "archive/2024/sources/image_proiect data final.png";
    let corrected = "archive/2024/sources/image_project_data_final.png";
    let retry = |first: &str, second: &str, score| {
        let mut reads = [rec(first, score), rec(second, 0.999)].into_iter();
        recheck_path_spaces(&rec(original, 0.98), |_| Ok(reads.next().unwrap()))
    };
    assert_eq!(retry(corrected, corrected, 0.995).unwrap().text, corrected);
    assert!(retry(corrected, original, 0.995).is_none());
    assert!(retry(corrected, corrected, 0.97).is_none());
    for wrong in [
        "2023",
        "image-project",
        "image_Project",
        "image_subject",
        "image_product",
    ] {
        let candidate = if wrong == "2023" {
            corrected.replace("2024", wrong)
        } else {
            corrected.replace("image_project", wrong)
        };
        assert!(retry(&candidate, &candidate, 0.999).is_none());
    }
    for s in [
        corrected,
        "this is a normal sentence with spaces and punctuation.",
        "a/b_c/d e",
    ] {
        assert!(recheck_path_spaces(&rec(s, 0.98), |_| panic!()).is_none());
    }
}

proptest! {
    #[test]
    fn path_reread_never_changes_a_digit(index in 0usize..10, step in 1u8..10) {
        let text = "archive/0123456789/scans/report_annual summary final.png";
        let mut candidate = text.replace(' ', "_").into_bytes();
        candidate["archive/".len() + index] = b'0' + (index as u8 + step) % 10;
        let candidate = String::from_utf8(candidate).unwrap();
        prop_assert!(recheck_path_spaces(&rec(text, 0.98), |_| Ok(rec(&candidate, 0.999))).is_none());
    }
}

#[test]
fn short_mark_recheck_requires_two_independent_exact_reads() {
    let text = "案内所のロピースペースを利用します";
    let good = "案内所のロビースペースを利用します";
    let retry = |a: &str, b: &str, score| {
        confirm_kana_marks(
            &rec(text, 0.992),
            false,
            || Ok(rec(a, score)),
            || Ok(rec(b, 0.999)),
        )
    };
    assert_eq!(retry(good, good, 0.9985).unwrap().text, good);
    assert!(retry(good, text, 0.999).is_none());
    assert!(retry(good, good, 0.997).is_none());
    for wrong in [
        good.replace("案内", "受付"),
        good.replace("ペ", "ベ"),
        good.replace("ビ", "ヒ"),
    ] {
        assert!(retry(&wrong, &wrong, 0.999).is_none());
    }
    assert!(confirm_kana_marks(&rec(good, 0.999), false, || panic!(), || panic!()).is_none());
}

#[test]
fn long_mark_recheck_only_allows_an_extra_repeated_letter_before_a_digit() {
    let good = "・ABC 2.1以降で新たに追加された達成基準のうち、資料のロビースペースを確認";
    let original = good.replace("ABC ", "ABCC").replace('ビ', "ピ");
    let retry = |text: &str, corrected: &str| {
        confirm_kana_marks(
            &rec(text, 0.978),
            true,
            || Ok(rec(corrected, 0.999)),
            || Ok(rec(corrected, 0.999)),
        )
    };
    assert_eq!(retry(&original, good).unwrap().text, good);
    for wrong in [
        good.replace('2', "3"),
        good.replace('ビ', "ピ"),
        good.replace(' ', ""),
        good.replace('・', "。"),
    ] {
        assert!(retry(&original, &wrong).is_none());
    }
    for wrong in [
        original.replace("ABCC", "ABCD"),
        original.replace("CC2", "CC第"),
    ] {
        assert!(retry(&wrong, good).is_none());
    }
}

#[test]
fn clipped_katakana_needs_continuous_ink_and_two_matching_reads() {
    use crate::pipeline::connect::RecognizedLine;
    let line = RecognizedLine {
        bbox_xyxy: [0, 0, 100, 24],
        text: "館内のトイ1".into(),
        confidence: 0.99,
        is_vertical: false,
    };
    let mut rgb = vec![255; 120 * 24 * 3];
    let mut lines = vec![line.clone()];
    recover_clipped_katakana(&mut lines, &rgb, 120, 24, |_, _, _| panic!());
    assert_eq!(lines, [line.clone()]);
    let mut flat = rgb.clone();
    for x in 99..112 {
        let pos = (120 * 20 + x) * 3;
        flat[pos..pos + 3].fill(0);
    }
    recover_clipped_katakana(&mut lines, &flat, 120, 24, |_, _, _| panic!());
    for x in 99..112 {
        let y = 20 - (x - 99) / 2;
        let pos = (120 * y + x) * 3;
        rgb[pos..pos + 3].fill(0);
    }
    let good = "館内のトイレ";
    for (other, score) in [
        ("館内のトイ1", 0.9999),
        ("館内のトイロ", 0.9999),
        (good, 0.995),
    ] {
        recover_clipped_katakana(&mut lines, &rgb, 120, 24, |_, _, _| {
            Ok((rec(good, 0.9998), rec(other, score)))
        });
        assert_eq!(lines, [line.clone()]);
    }
    for wrong in ["館外のトイレ", "館内のトイロ", "館内のトイレ1"] {
        recover_clipped_katakana(&mut lines, &rgb, 120, 24, |_, _, _| {
            Ok((rec(wrong, 0.9998), rec(wrong, 0.9995)))
        });
        assert_eq!(lines, [line.clone()]);
    }
    recover_clipped_katakana(&mut lines, &rgb, 120, 24, |_, _, _| {
        anyhow::bail!("unavailable")
    });
    assert_eq!(lines, [line.clone()]);
    recover_clipped_katakana(&mut lines, &rgb, 120, 24, |_, w, h| {
        assert_eq!((w, h), (118, 24));
        Ok((rec(good, 0.9998), rec(good, 0.9995)))
    });
    assert_eq!(lines[0].text, good);
    assert_eq!(lines[0].confidence, 0.9995);
    assert_eq!(lines[0].bbox_xyxy, [0, 0, 118, 24]);
    lines = vec![
        line.clone(),
        RecognizedLine {
            bbox_xyxy: [110, 0, 120, 24],
            text: "次".into(),
            ..line.clone()
        },
    ];
    recover_clipped_katakana(&mut lines, &rgb, 120, 24, |_, _, _| panic!());
    lines.pop();
    rgb[(19 * 120 + 102) * 3..(19 * 120 + 102) * 3 + 3].fill(255);
    recover_clipped_katakana(&mut lines, &rgb, 120, 24, |_, _, _| panic!());
    assert_eq!(lines, [line]);
}

#[test]
fn compact_marks_require_consensus_after_padding() {
    let base = rec("前回の発表では新しいグラプを使いました。", 0.997);
    let good = "前回の発表では新しいグラブを使いました。";
    let input = vec![63; 240 * 12 * 3];
    let mut calls = vec![];
    let result = confirm_compact_marks(&base, &input, 240, 12, |data, h, medium| {
        let pad = (h - 12) / 2 * 240 * 3;
        assert!(
            data[..pad]
                .iter()
                .chain(&data[pad + input.len()..])
                .all(|&v| v == 255)
        );
        assert_eq!(&data[pad..pad + input.len()], input);
        calls.push((h, medium));
        Ok(rec(good, 0.998))
    })
    .unwrap();
    assert_eq!(result.text, good);
    assert_eq!(calls, [(14, false), (16, false), (16, true)]);
    for other in [
        "前回の発表では新しいグラムを使いました。",
        "前回の発表では新しいグラブを使いました！",
        "前回の発表では新しいグラブを使いました",
    ] {
        assert!(
            confirm_compact_marks(&base, &input, 240, 12, |_, _, _| Ok(rec(other, 0.999)))
                .is_none()
        );
    }
    assert!(
        confirm_compact_marks(&base, &input, 240, 12, |_, _, m| Ok(if m {
            base.clone()
        } else {
            rec(good, 0.999)
        }))
        .is_none()
    );
    assert!(confirm_compact_marks(&base, &input, 240, 12, |_, _, _| Ok(rec(good, 0.98))).is_none());
    assert!(
        confirm_compact_marks(&base, &input, 240, 12, |_, _, _| anyhow::bail!("failed")).is_none()
    );
    assert!(confirm_compact_marks(&base, &input, 240, 16, |_, _, _| panic!()).is_none());
}

#[test]
fn clipped_katakana_rechecks_spacing_on_the_extended_crop() {
    use crate::pipeline::connect::RecognizedLine;
    let run = |gap: usize, alternative: &str| {
        let width = 145 + gap;
        let mut lines = [RecognizedLine {
            bbox_xyxy: [0, 0, width as i32 - 18, 24],
            text: "館12階トイ1".into(),
            confidence: 0.99,
            is_vertical: false,
        }];
        let mut rgb = vec![255; width * 24 * 3];
        for y in 3..21 {
            for x in (0..72)
                .chain(72 + gap..93 + gap)
                .chain(96 + gap..117 + gap)
                .chain(120 + gap..123 + gap)
            {
                let i = (y * width + x) * 3;
                rgb[i..i + 3].fill(0);
            }
        }
        for x in 126 + gap..140 + gap {
            let y = 20 - (x - 126 - gap) / 2;
            let i = (y * width + x) * 3;
            rgb[i..i + 3].fill(0);
        }
        recover_clipped_katakana(&mut lines, &rgb, width, 24, |_, _, _| {
            Ok((rec("館12階トイレ", 0.9998), rec(alternative, 0.9997)))
        });
        lines[0].text.clone()
    };
    assert_eq!(run(28, "館12階トイレ"), "館12階 トイレ");
    assert_eq!(run(7, "館12階トイレ"), "館12階トイレ");
    assert_eq!(run(28, "館12階トイロ"), "館12階トイ1");
}

#[test]
fn padded_filename_reads_only_recover_confirmed_underscores() {
    let raw = "archive/2026/scans/series0123north_gallery final.png";
    let good = "archive/2026/scans/series0123_north_gallery_final.png";
    let crop = crate::pipeline::crop::CroppedImage {
        width: 350,
        height: 10,
        data: vec![42; 350 * 10 * 3],
    };
    let run = |text: &str, second: &str| {
        recover_filename_marks(&rec(raw, 0.99), &crop, |data, w, h| {
            assert_eq!(data.len(), w * h * 3);
            assert!(data[..w * (h - 10) * 3].iter().all(|&v| v == 255));
            Ok(rec(if h == 11 { text } else { second }, 0.998))
        })
    };
    assert_eq!(run(good, good).unwrap().text, good);
    assert!(run(good, raw).is_none());
    for bad in [
        "series0124_north_gallery_final",
        "series_0123north_gallery_final",
        "series0123_northgallery_final",
        "series0123_north_gal_lery_final",
        "series0123_North_gallery_final",
    ] {
        let wrong = format!("archive/2026/scans/{bad}.png");
        assert!(run(&wrong, &wrong).is_none());
    }
    for bad in [good.replace("scans", "scan"), good.replace("png", "jpg")] {
        assert!(run(&bad, &bad).is_none());
    }
    assert!(
        recover_filename_marks(&rec(raw, 0.99), &crop, |_, _, _| anyhow::bail!("failed")).is_none()
    );
    assert!(
        recover_filename_marks(
            &rec("ordinary text is not a path", 0.99),
            &crop,
            |_, _, _| panic!()
        )
        .is_none()
    );
}

proptest! {
    #[test]
    fn filename_recovery_keeps_identifiers_and_existing_underscores(
        number in 0..u32::MAX,
        word in "[A-Za-z]{1,16}",
        ext in "[a-z]{2,5}",
    ) {
        let prefix=format!("files/scans/session{number}");
        let original=format!("{prefix}{word}_raw scan.{ext}");
        let corrected=format!("{prefix}_{word}_raw_scan.{ext}");
        prop_assert!(valid_filename_marks(&original,&corrected,FilenameChange::Marks));
        for changed in [
            corrected.replace(&prefix,&format!("files/scans/session{}",number+1)),
            corrected.replace("_raw_scan","raw_scan"),
            corrected.replace("_raw_scan","_raw__scan"),
        ] {
            prop_assert!(!valid_filename_marks(&original,&changed,FilenameChange::Marks));
        }
    }
}

#[test]
fn clipped_reference_requires_two_independent_reads_and_a_matching_second_item() {
    use crate::pipeline::connect::RecognizedLine;
    let line = |text: &str, bbox_xyxy| RecognizedLine {
        text: text.into(),
        bbox_xyxy,
        confidence: 0.95,
        is_vertical: false,
    };
    let first = line(". https://exarnple.org/docs", [8, 0, 220, 16]);
    let second = line("２ https://example.org/docs", [4, 48, 220, 64]);
    let candidate = "1 https://example.org/docs";
    let rgb = vec![255; 240 * 100 * 3];
    for (other, score, expected) in [
        (candidate, 0.995, true),
        (candidate, 0.98, false),
        ("1 https://example.org/doc", 0.999, false),
    ] {
        let mut lines = [second.clone(), first.clone()];
        recover_clipped_reference(&mut lines, &rgb, 240, 100, |_, w, h| {
            assert_eq!((w, h), (216, 16));
            Ok((rec(candidate, 0.999), rec(other, score)))
        });
        assert_eq!(
            lines[1].text,
            if expected { candidate } else { &first.text }
        );
        assert_eq!(lines[1].bbox_xyxy[0], if expected { 4 } else { 8 });
    }
    for mut lines in [
        vec![
            first.clone(),
            line("2 https://example.org/different", second.bbox_xyxy),
        ],
        vec![first.clone(), line(&second.text, [4, 82, 220, 98])],
        vec![first, second, line("x", [1, 1, 7, 15])],
    ] {
        recover_clipped_reference(&mut lines, &rgb, 240, 100, |_, _, _| {
            panic!("unrelated or occupied")
        });
    }
}

#[test]
fn padded_filename_reads_require_stronger_agreement_for_clipped_descenders() {
    let raw = "archive/2026/scans/series0123north proiect final draft.png";
    let good = "archive/2026/scans/series0123_north_project_final_draft.png";
    let crop = crate::pipeline::crop::CroppedImage {
        width: 400,
        height: 17,
        data: vec![42; 400 * 17 * 3],
    };
    let run = |a: &str, b: &str, confidence| {
        recover_filename_marks(&rec(raw, 0.991), &crop, |rgb, w, h| {
            if h != 20 {
                return Ok(rec(raw, 0.998));
            }
            assert_eq!(rgb.len(), w * h * 3);
            assert!(
                rgb[..w * 6]
                    .iter()
                    .chain(&rgb[w * 19 * 3..])
                    .all(|&c| c == 255)
            );
            assert_eq!(rgb[6 * w], 42);
            Ok(if w == 400 {
                rec(a, confidence)
            } else {
                rec(b, 0.993)
            })
        })
    };
    assert_eq!(run(good, good, 0.998).unwrap().text, good);
    assert!(run(good, raw, 0.998).is_none());
    assert!(run(good, good, 0.993).is_none());
    assert!(run(good, good, 0.990).is_none());
    for bad in [
        good.replace("final", "fjnal"),
        good.replace("0123", "0124"),
        good.replace("project", "protect"),
        good.replace("png", "jpg"),
    ] {
        assert!(run(&bad, &bad, 0.998).is_none());
    }
}

#[test]
fn padded_filename_reads_require_a_shaded_edge_and_four_matching_reads() {
    let raw = "archive/2026/scans/series0123north proxict final draft.png";
    let good = "archive/2026/scans/series0123_north_project_final_draft.png";
    let marks = good.replace("project", "proxict");
    let run = |answer: &str, original: f32, disagree: usize, shade: bool, strokes: usize| {
        let mut crop = crate::pipeline::crop::CroppedImage {
            width: 350,
            height: 10,
            data: vec![255; 350 * 10 * 3],
        };
        let row = &mut crop.data[350 * 9 * 3..];
        if shade {
            row.fill(160)
        }
        for x in (40..320).step_by(60).take(strokes) {
            row[x * 3..(x + 6) * 3].fill(80);
        }
        let mut count = 0;
        let result = recover_filename_marks(&rec(raw, original), &crop, |rgb, w, h| {
            if h != 11 || rgb[w * 10 * 3..].iter().any(|&c| c != 255) {
                return Ok(rec(raw, 0.99));
            }
            assert!(shade && strokes >= 3);
            assert!(rgb[..9 * w * 3].iter().all(|&c| c == 255));
            assert_eq!(rgb[w * 9 * 3], 255);
            assert!([95, 15].contains(&rgb[(9 * w + 40) * 3]));
            count += 1;
            Ok(rec(if count == disagree { raw } else { answer }, 0.997))
        });
        if result.is_some() {
            assert_eq!(count, 4);
        }
        result.map(|r| r.text)
    };
    assert_eq!(run(good, 0.98, 0, true, 4).as_deref(), Some(good));
    assert_eq!(
        run(&marks, 0.998, 0, true, 4).as_deref(),
        Some(marks.as_str())
    );
    assert!(run(good, 0.994, 0, true, 4).is_none());
    assert!(run(good, 0.98, 0, false, 4).is_none());
    assert!(run(good, 0.98, 0, true, 2).is_none());
    for n in 1..=4 {
        assert!(run(good, 0.98, n, true, 4).is_none());
    }
    for bad in [
        good.replace("0123", "0124"),
        good.replace("project", "protonx"),
        marks.replace("north", "North"),
        marks.replace("north", "norty").replace("final", "finel"),
        marks.replace("scans", "scanx"),
        marks.replace("png", "jpg"),
    ] {
        assert!(run(&bad, 0.98, 0, true, 4).is_none());
    }
}
