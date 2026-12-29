//! The score, held to what a person chose: their relayouts of the Edit
//! columns dialog, as screenshots (tests/look/). Each later one was preferred.

fn look(name: &str) -> sluurp_look::Report {
    let path = format!("{}/../../tests/look/{name}.png", env!("CARGO_MANIFEST_DIR"));
    sluurp_look::look(&image::open(path).unwrap().to_rgba8(), 1.0)
}

#[test]
fn preferred_layouts_score_higher() {
    let score = |n: &str| sluurp_look::relayout::score_as_is(&look(n)).0;
    let (original, before, after) = (score("edit-columns"), score("edit-columns-before-add"), score("edit-columns-after"));
    assert!(original < before && before < after, "{original} < {before} < {after}");
}

#[test]
fn a_button_in_the_icons_gutter_is_a_column_miss() {
    // "Add a column" under the icons, where the names start 32px further in: moved there by hand.
    let misses = |n: &str| look(n).findings.iter().filter(|f| f.kind == "column-miss").count();
    assert_eq!(misses("edit-columns-before-add"), 1);
    assert_eq!(misses("edit-columns-after"), 0);
}
