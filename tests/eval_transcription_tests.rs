use ndlocr_lite_rs::postprocess::rule_pack::RulePack;
use std::path::Path;

// scaned0.png, x=962..1762, y=353..395 (see docs/evaluation.md).
const PRINTED: &str = "自然環境保全活動と漁村振興活動";

#[test]
fn scaned0_transcription_matches_the_printed_activity() {
    let reference = include_str!("fixtures/eval/truth/scaned0.txt");
    assert!(reference.contains(PRINTED));
}

#[test]
fn scaned0_pack_preserves_the_printed_activity() {
    let pack = RulePack::load_yaml(Path::new("docs/rule_pack.scaned0.yaml")).unwrap();
    assert_eq!(pack.apply(&[PRINTED.to_owned()]), [PRINTED]);
}
