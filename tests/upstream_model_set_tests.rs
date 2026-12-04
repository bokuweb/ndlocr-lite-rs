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
