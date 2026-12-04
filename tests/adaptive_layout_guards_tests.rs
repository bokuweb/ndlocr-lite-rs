use ndlocr_lite_rs::{app::prepare_page_line_detections, infer::deim::Detection};

#[test]
fn duplicated_captions_cannot_select_a_merged_multiline_body() {
    let (w, h) = (320, 290);
    let mut rgb = vec![255; w * h * 3];
    let mut detected = Vec::new();
    for y in [10, 50, 90] {
        for yy in y..y + 22 {
            for x in 20..280 {
                rgb[(yy * w + x) * 3..(yy * w + x) * 3 + 3].fill(0);
            }
        }
        for (x0, x1) in [(20, 280), (40, 100)] {
            detected.push(Detection {
                class_index: 1,
                class_name: "line_main".into(),
                confidence: 0.8,
                box_xyxy: [x0, y as i32, x1, y as i32 + 22],
                pred_char_count: 3.0,
            });
        }
    }
    for y in 150..270 {
        for x in 20..280 {
            rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].fill(0);
        }
    }
    let (actual, reason) = prepare_page_line_detections(&rgb, w, h, detected, 220, 25, 45);
    assert_eq!(reason, "deim");
    assert_eq!(actual.len(), 6);
}

#[test]
fn confident_distinct_vertical_columns_survive_horizontal_projection() {
    let image = ndlocr_lite_rs::io::load_rgb_u8(std::path::Path::new(
        "tests/fixtures/vertical_handwriting/page.png",
    ))
    .unwrap();
    let vertical = |x| Detection {
        box_xyxy: [x, 20, x + 40, 350],
        class_index: 1,
        class_name: "line_main".into(),
        confidence: 0.8,
        pred_char_count: 12.0,
    };
    let project = |lines| {
        prepare_page_line_detections(&image.data, image.width, image.height, lines, 220, 25, 45)
    };
    let columns = vec![vertical(20), vertical(100), vertical(200)];
    assert_eq!(project(columns.clone()).1, "deim");
    assert_eq!(
        project(vec![vertical(20), vertical(20), vertical(21)]).1,
        "horizontal_columns",
    );
    let mut mixed = columns;
    mixed.push(Detection {
        box_xyxy: [20, 10, 300, 30],
        ..vertical(20)
    });
    assert_eq!(project(mixed).1, "horizontal_columns");
}
