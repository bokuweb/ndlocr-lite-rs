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
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_uses_deim_and_recognizes_a_vertical_handwritten_page() {
    let directory = tempfile::tempdir().unwrap();
    let trace_path = directory.path().join("trace.json");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_ndlocr-lite-rs"))
        .args([
            "recognize-page",
            "--model-set",
            "v2",
            "--image",
            "tests/fixtures/vertical_handwriting/page.png",
            "--trace-json",
        ])
        .arg(&trace_path)
        .env("NDLOCR_INTRA_THREADS", "1")
        .env("NDLOCR_PARSEQ_PARALLELISM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let trace: serde_json::Value =
        serde_json::from_slice(&std::fs::read(trace_path).unwrap()).unwrap();
    assert_eq!(trace["stages"]["detection"]["status"], "ok");
    assert_eq!(trace["stages"]["detection"]["selection_reason"], "deim");
    let lines = trace["stages"]["reading_order"].as_array().unwrap();
    assert_eq!(lines.len(), 6);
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
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_ndlocr-lite-rs"))
        .args([
            "recognize-page",
            "--model-set",
            "v2",
            "--image",
            "tests/fixtures/eval/images/jma_climate_2025.png",
        ])
        .env("NDLOCR_INTRA_THREADS", "1")
        .env("NDLOCR_PARSEQ_PARALLELISM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.contains("https://www.data.jma.gojp/cpdinfo/ccj/movie/index.html"),
        "{output}"
    );
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires the official v2 assets in models/"]
fn official_v2_cli_keeps_five_handwritten_rows_and_recovers_the_last_line() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_ndlocr-lite-rs"))
        .args([
            "recognize-page",
            "--model-set",
            "v2",
            "--image",
            "tests/fixtures/horizontal_handwriting/page.png",
        ])
        .env("NDLOCR_INTRA_THREADS", "1")
        .env("NDLOCR_PARSEQ_PARALLELISM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.lines().count(), 5, "{output}");
    assert!(
        output.lines().last().unwrap().contains("ものぐる"),
        "{output}"
    );
}
