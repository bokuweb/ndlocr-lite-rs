use clap::Parser;
use ndlocr_lite_rs::cli::{Cli, Command};
use std::path::Path;

#[test]
fn v2_page_selects_the_pinned_detector_and_all_cascade_models() {
    let Command::RecognizePage(args) = Cli::try_parse_from([
        "ocr",
        "recognize-page",
        "--image",
        "page.png",
        "--model-set",
        "v2",
    ])
    .unwrap()
    .command
    else {
        panic!("expected recognize-page")
    };
    assert_eq!(
        args.det_model,
        Path::new("models/deim-s-1024x1024-261124.onnx")
    );
    assert_eq!(
        args.model30,
        Path::new("models/parseq-ndl-24x256-30-tiny-499epoch-261124.onnx")
    );
    assert_eq!(
        args.model50,
        Path::new("models/parseq-ndl-24x384-50-tiny-278epoch-261124.onnx")
    );
    assert_eq!(
        args.model,
        Path::new("models/parseq-ndl-24x768-100-tiny-153epoch-261124.onnx")
    );
    assert_eq!(args.charset, Path::new("models/NDLmoji.yaml"));
}

#[test]
fn v2_single_image_commands_select_their_models_and_allow_explicit_overrides() {
    let Command::Detect(args) =
        Cli::try_parse_from(["ocr", "detect", "--model-set", "v2", "--image", "page.png"])
            .unwrap()
            .command
    else {
        panic!("expected detect")
    };
    assert_eq!(args.model, Path::new("models/deim-s-1024x1024-261124.onnx"));

    let Command::Recognize(args) = Cli::try_parse_from([
        "ocr",
        "recognize",
        "--model",
        "custom.onnx",
        "--image",
        "line.png",
        "--model-set",
        "v2",
    ])
    .unwrap()
    .command
    else {
        panic!("expected recognize")
    };
    assert_eq!(args.model, Path::new("custom.onnx"));
    assert_eq!(args.charset, Path::new("models/NDLmoji.yaml"));
}

#[test]
fn omitted_model_set_uses_the_existing_defaults() {
    let Command::RecognizePage(args) =
        Cli::try_parse_from(["ocr", "recognize-page", "--image", "page.png"])
            .unwrap()
            .command
    else {
        panic!("expected recognize-page")
    };
    assert_eq!(args.det_model, Path::new("models/deim-s-1024x1024.onnx"));
    assert_eq!(
        args.model30,
        Path::new("models/parseq-ndl-24x256-30-tiny-189epoch-tegaki3-r8data-202604.onnx")
    );
    assert_eq!(args.charset, Path::new("ndlocr/src/config/NDLmoji.yaml"));
}

#[test]
fn library_v2_paths_match_cli_v2_paths() {
    use ndlocr_lite_rs::{PageOptions, cli::ModelSet};

    let Command::RecognizePage(cli) = Cli::try_parse_from([
        "ocr",
        "recognize-page",
        "--image",
        "page.png",
        "--model-set",
        "v2",
    ])
    .unwrap()
    .command
    else {
        panic!("expected recognize-page")
    };
    let page = PageOptions::for_model_set(ModelSet::V2);
    assert_eq!(page.det_model, cli.det_model);
    assert_eq!(page.model, cli.model);
    assert_eq!(page.model30, cli.model30);
    assert_eq!(page.model50, cli.model50);
    assert_eq!(page.charset, cli.charset);
}

#[cfg(feature = "onnx")]
fn run_v2(image: &str, trace: Option<&Path>) -> String {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_ndlocr-lite-rs"));
    command
        .args(["recognize-page", "--model-set", "v2", "--image", image])
        .env("NDLOCR_INTRA_THREADS", "1")
        .env("NDLOCR_PARSEQ_PARALLELISM", "1");
    if let Some(path) = trace {
        command.arg("--trace-json").arg(path);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_uses_deim_and_recognizes_a_vertical_handwritten_page() {
    let directory = tempfile::tempdir().unwrap();
    let trace_path = directory.path().join("trace.json");
    run_v2(
        "tests/fixtures/vertical_handwriting/page.png",
        Some(&trace_path),
    );
    let trace: serde_json::Value =
        serde_json::from_slice(&std::fs::read(trace_path).unwrap()).unwrap();
    assert_eq!(trace["stages"]["detection"]["status"], "ok");
    assert_eq!(trace["stages"]["detection"]["selection_reason"], "deim");
    let lines = trace["stages"]["reading_order"].as_array().unwrap();
    assert_eq!(lines.len(), 6);
    assert_eq!(lines[0]["text"], "春はあけぼの。");
    assert_eq!(lines[2]["text"], "すこしあかりて、紫だちたる");
    assert!(lines.iter().all(|line| line["is_vertical"] == true));
    assert!(
        trace["body"]
            .as_str()
            .unwrap()
            .contains("蛍の多く飛びちがひたる")
    );
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_recovers_a_dense_ascii_line_sent_to_the_medium_model() {
    let output = run_v2("tests/fixtures/eval/images/jma_climate_2025.png", None);
    assert!(output.contains("大気と陸・海洋に関する観\n"));
    let truth = include_str!("fixtures/eval/truth/jma_climate_2025.txt");
    let dash_lines = |s: &str| {
        s.lines()
            .filter(|line| line.contains('—'))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(dash_lines(&output), dash_lines(truth), "{output}");
    let url = truth.lines().find(|s| s.starts_with("https://")).unwrap();
    assert!(output.lines().any(|line| line == url), "{output}");
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_preserves_both_link_prefixes_after_numbered_labels() {
    let output = run_v2("tests/fixtures/eval/images/jma_kobe_notice.png", None);
    assert!(output.contains("問合せ先：大気海洋部"));
    assert!(output.contains("03-6758-3900"));
    assert_eq!(
        output.lines().filter(|line| line.starts_with("• ")).count(),
        2
    );
    assert_eq!(output.matches("（予備日：3月24日）").count(), 2);
    let truth = include_str!("fixtures/eval/truth/jma_kobe_notice.txt");
    let paths: Vec<_> = truth.lines().filter(|s| s.ends_with(".pdf")).collect();
    assert_eq!(paths.len(), 2);
    for path in paths {
        assert!(output.lines().any(|line| line == path), "{path}\n{output}");
    }
    let link = truth
        .lines()
        .find_map(|s| {
            s.split_once(' ')
                .map(|(_, t)| t)
                .filter(|t| t.starts_with("https://"))
        })
        .unwrap();
    assert_eq!(
        output.lines().filter(|line| line.ends_with(link)).count(),
        2,
        "{output}"
    );
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_keeps_five_handwritten_rows_and_recovers_the_last_line() {
    let output = run_v2("tests/fixtures/horizontal_handwriting/page.png", None);
    assert_eq!(output.lines().count(), 5, "{output}");
    assert!(
        output.lines().nth(1).unwrap().starts_with("日くらし、"),
        "{output}"
    );
    assert!(output.contains("心に移りゆくよしなし事を、"), "{output}");
    assert!(
        output
            .trim_end()
            .ends_with("あやしうこそものぐるほしけれ。")
    );
    assert!(
        output.lines().last().unwrap().contains("ものぐる"),
        "{output}"
    );
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn opt_in_tcy_recovers_horizontal_letters_within_a_vertical_page() {
    let image = ndlocr_lite_rs::io::load_rgb_u8(Path::new(
        "tests/fixtures/tate_chu_yoko/images/mincho-06.png",
    ))
    .unwrap();
    let mut options = ndlocr_lite_rs::PageOptions::for_model_set(ndlocr_lite_rs::cli::ModelSet::V2);
    let recognize = |options: &ndlocr_lite_rs::PageOptions| {
        ndlocr_lite_rs::recognize_page_rgb_u8(&image.data, image.width, image.height, options)
            .unwrap()
            .body
    };
    let expected = include_str!("fixtures/tate_chu_yoko/truth/mincho-06.txt").trim_end();
    assert_ne!(recognize(&options), expected);
    options.enable_tcy = true;
    assert_eq!(recognize(&options), expected);
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn tcy_recovers_split_truncated_and_low_confidence_groups() {
    let mut options = ndlocr_lite_rs::PageOptions::for_model_set(ndlocr_lite_rs::cli::ModelSet::V2);
    options.enable_tcy = true;
    for name in [
        "mincho-04",
        "gothic-04",
        "mincho-05",
        "gothic-06",
        "gothic-07",
        "gothic-08",
        "mincho-08",
    ] {
        let image = ndlocr_lite_rs::io::load_rgb_u8(Path::new(&format!(
            "tests/fixtures/tate_chu_yoko/images/{name}.png"
        )))
        .unwrap();
        let expected =
            std::fs::read_to_string(format!("tests/fixtures/tate_chu_yoko/truth/{name}.txt"))
                .unwrap();
        let page =
            ndlocr_lite_rs::recognize_page_rgb_u8(&image.data, image.width, image.height, &options)
                .unwrap();
        assert_eq!(page.body, expected.trim_end(), "{name}");
    }
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_confirms_kana_marks_in_short_and_long_rows() {
    let output = run_v2("tests/fixtures/eval/images/ndl_accessibility_p2.png", None);
    assert!(output.contains("(WCAG) は World Wide Web Consortium が"));
    assert!(output.contains("検討会」（事務局"));
    assert!(output.contains("国立国会図書館）が"));
    assert!(output.contains("発達障害等（発達性ディスレクシアを含\nむ）による"));
    assert!(output.contains("03-3506-5103（直通）"));
    assert!(output.contains("2025 年"));
    assert!(output.contains("① 対象とする"));
    assert!(output.contains("・アクセシビリティ"));
    assert!(
        output.contains("対象とするアクセシビリティ機能の拡張"),
        "{output}"
    );
    assert!(
        output
            .lines()
            .any(|line| line.starts_with("・WCAG 2.1 以降")
                && line.ends_with("アクセシビリティ改善")),
        "{output}"
    );
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_recovers_clipped_katakana_and_preserves_final_digits() {
    let first = run_v2(
        "tests/fixtures/kanpo_layout/confirmation-two-columns.png",
        None,
    );
    assert!(first.contains("13号（営業所\nの住所"));
    assert!(first.contains("304号（申\n立時の住所"));
    assert!(first.contains("家ビル1階）"));
    assert!(first.contains("2－705号）"));
    assert!(first.lines().any(|s| s.ends_with("8 マーレ")));
    assert!(first.lines().any(|s| s.ends_with("66番地1")));
    let second = run_v2("tests/fixtures/kanpo_layout/heldout-page.png", None);
    assert!(second.lines().any(|s| s.ends_with("1 プラチナパレ")));
    assert!(second.lines().any(|s| s.ends_with("美ら桜3")));
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_retains_wrapped_number_and_printed_roman_numerals() {
    let output = run_v2("tests/fixtures/kanpo_layout/heldout-page.png", None);
    assert_eq!(
        output
            .matches("4 主文 破産者について免責を許可する。")
            .count(),
        18
    );
    assert!(output.contains("1972番地\n2\n"));
    for line in ["部Ⅲ104号", "スⅢ202号", "ミングⅢタムラ101号"] {
        assert!(output.lines().any(|s| s == line), "{line}");
    }
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_preserves_celsius_after_integer_and_decimal_values() {
    let body = run_v2("tests/fixtures/eval/images/jma_climate_2025.png", None);
    assert_eq!(body.matches("（全国平均）").count(), 2);
    assert_eq!(
        body.lines().filter(|line| line.starts_with("● ")).count(),
        4
    );
    assert!(body.contains("変化（図1）"));
    assert!(body.contains("変化（図2）"));
    assert!(body.contains("工業化以前に 100 年"));
    assert!(body.contains("100 年に約 2.8 回"));
    assert!(body.contains("約 5.3 回"));
    assert!(body.contains("『日本の気候変動 2025』"));
    assert!(body.contains("約 67 回"));
    assert!(body.contains("約 99 回"));
    assert!(body.contains("気温が 1898～2024 年の間に 100 年"));
    assert_eq!(body.matches("℃").count(), 5);
    assert_eq!(body.matches("2℃上昇").count(), 2);
    assert_eq!(body.matches("4℃上昇").count(), 2);
    assert!(body.contains("1.40℃の割合"));
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_respects_printed_parenthesis_width_and_preserves_digits() {
    let body = run_v2(
        "tests/fixtures/kanpo_layout/confirmation-two-columns.png",
        None,
    );
    assert!(body.lines().any(|line| line == "令和8年（再イ）第14号"));
    let body = run_v2("tests/fixtures/kanpo_layout/heldout-page.png", None);
    assert!(body.lines().any(|line| line == "令和8年（フ）第503号"));
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_restores_wide_gaps_without_splitting_dates() {
    let output = run_v2("tests/fixtures/kanpo_layout/heldout-page.png", None);
    assert!(output.lines().any(|s| s == "1 決定年月日 令和8年10月2日"));
    assert!(output.lines().any(|s| s == "破産者 山口須美子"));
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_restores_two_printed_fullwidth_minuses() {
    let body = run_v2(
        "tests/fixtures/kanpo_layout/confirmation-two-columns.png",
        None,
    );
    assert!(body.contains("3－5－23 梅の"));
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_reads_clipped_long_row_once_in_full() {
    let root = "tests/fixtures/long_line_split";
    for name in [
        "observations_gothic24",
        "observations_gothic36",
        "library_gothic36",
        "uri_mincho24",
        "control_en_gothic36",
    ] {
        let output = run_v2(&format!("{root}/images/{name}.png"), None);
        let truth = std::fs::read_to_string(format!("{root}/truth/{name}.txt")).unwrap();
        assert_eq!(output.trim_end_matches(['\r', '\n']), truth, "{name}");
    }
}
