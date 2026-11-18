//! Behaviour tests in the record-and-replay manner of rust-anything: the expected output of
//! each case is a file under `tests/golden/`, written once (`UPDATE_GOLDEN=1 cargo test`),
//! reviewed by eye, committed, and compared byte for byte on every later run. A change that
//! alters a stored document or an export shows up as a diff to review, never silently.

#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use board_core::{
    Color, Dash, Document, End, Fill, Geo, History, Kind, Size, Style, StyleChange, Theme, Vec2,
    svg,
};

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

/// Compares `actual` with the recorded file, or records it under `UPDATE_GOLDEN=1`.
fn check_golden(name: &str, actual: &str) {
    let path = golden(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap_or(&path)).ok();
        std::fs::write(&path, actual).ok();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| String::from("<missing: run UPDATE_GOLDEN=1 cargo test>"));
    assert!(
        expected == actual,
        "{name} differs from the recording; review and re-record with UPDATE_GOLDEN=1"
    );
}

fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> board_core::Rect {
    board_core::Rect::from_points(Vec2::new(x0, y0), Vec2::new(x1, y1))
}

fn style(color: Color) -> Style {
    Style {
        color,
        ..Style::default()
    }
}

/// One of everything: the document the golden files record.
fn showcase() -> Document {
    let mut d = Document::default();
    let a = d.add(
        Style {
            color: Color::Blue,
            fill: Fill::Semi,
            ..Style::default()
        },
        Kind::Geo {
            geo: Geo::Rect,
            rect: r(0.0, 0.0, 160.0, 90.0),
            label: "需求 Ideas".into(),
        },
    );
    let b = d.add(
        Style {
            color: Color::Green,
            fill: Fill::Solid,
            ..Style::default()
        },
        Kind::Geo {
            geo: Geo::Ellipse,
            rect: r(320.0, 0.0, 480.0, 90.0),
            label: "Ship".into(),
        },
    );
    d.add(
        Style {
            color: Color::Violet,
            dash: Dash::Dashed,
            ..Style::default()
        },
        Kind::Geo {
            geo: Geo::Diamond,
            rect: r(160.0, 180.0, 320.0, 280.0),
            label: String::new(),
        },
    );
    d.add(
        style(Color::Red),
        Kind::Geo {
            geo: Geo::Triangle,
            rect: r(380.0, 180.0, 460.0, 260.0),
            label: String::new(),
        },
    );
    d.add(
        style(Color::Black),
        Kind::Arrow {
            start: End {
                point: Vec2::ZERO,
                bind: Some(a.clone()),
            },
            end: End {
                point: Vec2::ZERO,
                bind: Some(b.clone()),
            },
            label: "next".into(),
        },
    );
    d.add(
        Style {
            color: Color::Yellow,
            ..Style::default()
        },
        Kind::Note {
            rect: r(-220.0, 0.0, -20.0, 200.0),
            text: "记得：先画草图，再写代码。Sketch first.".into(),
        },
    );
    d.add(
        Style {
            color: Color::Black,
            size: Size::L,
            ..Style::default()
        },
        Kind::Text {
            rect: r(0.0, 320.0, 200.0, 360.0),
            text: "白板 <whiteboard> & co".into(),
        },
    );
    d.add(
        Style {
            color: Color::Orange,
            dash: Dash::Dotted,
            ..Style::default()
        },
        Kind::Line {
            points: vec![
                Vec2::new(0.0, 400.0),
                Vec2::new(120.0, 440.0),
                Vec2::new(240.0, 400.0),
            ],
        },
    );
    d.add(
        Style {
            color: Color::Grey,
            size: Size::Xl,
            ..Style::default()
        },
        Kind::Pen {
            points: (0..12)
                .map(|i| {
                    Vec2::new(
                        300.0 + i as f32 * 12.0,
                        420.0 + ((i as f32) * 0.9).sin() * 18.0,
                    )
                })
                .collect(),
        },
    );
    // Every geo outline once, cycling through the fills and dashes, with one translucent.
    for (i, geo) in Geo::ALL.iter().enumerate() {
        let col = (i % 5) as f32;
        let row = (i / 5) as f32;
        d.add(
            Style {
                color: Color::ALL[i % Color::ALL.len()],
                fill: Fill::ALL[i % Fill::ALL.len()],
                dash: Dash::ALL[i % Dash::ALL.len()],
                opacity: if i == 7 { 60 } else { 100 },
                ..Style::default()
            },
            Kind::Geo {
                geo: *geo,
                rect: r(
                    560.0 + col * 130.0,
                    row * 110.0,
                    670.0 + col * 130.0,
                    90.0 + row * 110.0,
                ),
                label: String::new(),
            },
        );
    }
    // A highlighter swipe across the first row of outlines.
    d.add(
        style(Color::Yellow),
        Kind::Highlight {
            points: (0..=20)
                .map(|i| Vec2::new(560.0 + i as f32 * 30.0, 50.0 + (i as f32 * 0.7).sin() * 8.0))
                .collect(),
        },
    );
    // A frame holding a turned box and a flipped arrow shape that are grouped.
    let frame = d.add(
        style(Color::Black),
        Kind::Frame {
            rect: r(0.0, 560.0, 320.0, 740.0),
            name: "Plan 计划".into(),
        },
    );
    let turned = d.add(
        style(Color::Blue),
        Kind::Geo {
            geo: Geo::Rect,
            rect: r(30.0, 600.0, 150.0, 680.0),
            label: "turned".into(),
        },
    );
    let flipped = d.add(
        Style {
            fill: Fill::Solid,
            ..style(Color::Green)
        },
        Kind::Geo {
            geo: Geo::Triangle,
            rect: r(190.0, 600.0, 290.0, 700.0),
            label: String::new(),
        },
    );
    d.rotate(std::slice::from_ref(&turned), Vec2::new(90.0, 640.0), 0.3);
    d.flip(std::slice::from_ref(&flipped), false);
    d.group(&[turned, flipped]);
    d.adopt(&frame);
    // A box sticking out of the frame is clipped by it.
    let out = d.add(
        style(Color::Red),
        Kind::Geo {
            geo: Geo::Ellipse,
            rect: r(260.0, 690.0, 360.0, 760.0),
            label: String::new(),
        },
    );
    d.reparent(&[out]);
    d.settle_arrows();
    d
}

#[test]
fn frame_children_move_and_go_with_it() {
    let mut d = showcase();
    let frame = d
        .shapes
        .iter()
        .find(|s| s.is_frame())
        .map(|s| s.id.clone())
        .unwrap();
    let kids: Vec<String> = d
        .shapes
        .iter()
        .filter(|s| s.frame.as_deref() == Some(frame.as_str()))
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(kids.len(), 3);
    let before = d.bounds_of(&kids).unwrap();
    d.translate(std::slice::from_ref(&frame), Vec2::new(10.0, 0.0));
    assert_eq!(d.bounds_of(&kids).unwrap().min.x, before.min.x + 10.0);
    // Moving a child out of the frame takes it out.
    d.translate(&[kids[0].clone()], Vec2::new(1000.0, 0.0));
    d.reparent(&[kids[0].clone()]);
    assert_eq!(d.get(&kids[0]).unwrap().frame, None);
    d.delete(&[frame]);
    assert!(d.get(&kids[1]).is_none());
    assert!(d.get(&kids[0]).is_some());
}

#[test]
fn groups_rotation_flip_and_lock() {
    let mut d = showcase();
    let grouped: Vec<String> = d
        .shapes
        .iter()
        .filter(|s| s.group.is_some())
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(grouped.len(), 2);
    assert_eq!(d.with_groups(&grouped[..1]).len(), 2);
    // Copies form a new group of their own.
    let copies = d.duplicate(&grouped, Vec2::new(0.0, 300.0));
    let g = d.get(&copies[0]).unwrap().group.clone();
    assert!(g.is_some() && g != d.get(&grouped[0]).unwrap().group);
    d.ungroup(&grouped[..1]);
    assert!(grouped.iter().all(|id| d.get(id).unwrap().group.is_none()));

    // A quarter turn swaps the bounds' sides; a full turn returns to zero.
    let (mut d, ids) = three_boxes();
    let b = d.bounds_of(&ids[..1]).unwrap();
    d.rotate(&ids[..1], b.center(), std::f32::consts::FRAC_PI_2);
    let t = d.bounds_of(&ids[..1]).unwrap();
    assert!((t.width() - b.height()).abs() < 1e-3 && (t.height() - b.width()).abs() < 1e-3);
    d.rotate(&ids[..1], b.center(), std::f32::consts::PI * 1.5);
    assert_eq!(d.get(&ids[0]).unwrap().rotation, 0.0);

    // Flipping twice is a no-op.
    let before = d.clone();
    d.flip(&ids, true);
    assert!(d.get(&ids[0]).unwrap().flip_x);
    d.flip(&ids, true);
    assert_eq!(d, before);

    d.set_locked(&ids[..1], true);
    assert!(d.get(&ids[0]).unwrap().locked);
    d.unlock_all();
    assert!(!d.get(&ids[0]).unwrap().locked);
}

#[test]
fn stored_document_format_is_stable() {
    let json = serde_json::to_string_pretty(&showcase()).unwrap_or_default();
    check_golden("showcase.json", &json);
}

#[test]
fn recorded_document_replays_to_recorded_svg() {
    // Replay from the recorded file, not from code: this is what a board saved by an older
    // build looks like when this build opens it.
    let text =
        std::fs::read_to_string(golden("showcase.json")).unwrap_or_else(|_| showcase().to_json());
    let doc = Document::from_json(&text)
        .unwrap_or_else(|e| panic!("recorded document no longer loads: {e}"));
    check_golden("showcase.light.svg", &svg::export(&doc, Theme::Light));
    check_golden("showcase.dark.svg", &svg::export(&doc, Theme::Dark));
}

#[test]
fn bound_arrow_follows_its_shape() {
    let mut d = showcase();
    let arrow = d
        .shapes
        .iter()
        .find(|s| matches!(s.kind, Kind::Arrow { .. }))
        .cloned()
        .unwrap_or_else(|| panic!());
    let (_, before_end) = d.arrow_points(&arrow).unwrap_or_default();
    d.translate(&["s2".into()], Vec2::new(0.0, 200.0));
    let (_, after_end) = d.arrow_points(&arrow).unwrap_or_default();
    assert!(
        after_end.y > before_end.y + 50.0,
        "end should follow the ellipse down: {before_end:?} -> {after_end:?}"
    );
    // Still bound, and still outside the ellipse by the gap.
    let ellipse = d.get("s2").and_then(|s| s.rect()).unwrap_or_default();
    assert!(!ellipse.contains(after_end) || after_end.distance(ellipse.center()) > 10.0);
}

#[test]
fn arrow_moved_alone_lets_go_where_it_was_drawn() {
    let mut d = showcase();
    let id = "s5".to_string();
    let drawn = d
        .get(&id)
        .and_then(|s| d.arrow_points(s))
        .unwrap_or_default();
    d.translate(std::slice::from_ref(&id), Vec2::new(10.0, 10.0));
    let Some(Kind::Arrow { start, end, .. }) = d.get(&id).map(|s| s.kind.clone()) else {
        panic!()
    };
    assert_eq!((start.bind, end.bind), (None, None));
    assert_eq!(start.point, drawn.0 + Vec2::new(10.0, 10.0));
}

#[test]
fn deleting_a_bound_shape_keeps_the_arrow_in_place() {
    let mut d = showcase();
    let drawn = d
        .get("s5")
        .and_then(|s| d.arrow_points(s))
        .unwrap_or_default();
    d.delete(&["s2".into()]);
    let arrow = d.get("s5").cloned().unwrap_or_else(|| panic!());
    let Kind::Arrow { start, end, .. } = &arrow.kind else {
        panic!()
    };
    assert_eq!(start.bind.as_deref(), Some("s1"));
    assert_eq!(end.bind, None);
    assert_eq!(d.arrow_points(&arrow).map(|p| p.1), Some(drawn.1));
}

#[test]
fn duplicate_rebinds_between_copies_only() {
    let mut d = showcase();
    let n = d.shapes.len();
    let ids = d.duplicate(&["s1".into(), "s5".into()], Vec2::new(20.0, 20.0));
    assert_eq!(d.shapes.len(), n + 2);
    let Some(Kind::Arrow { start, end, .. }) = d.get(&ids[1]).map(|s| s.kind.clone()) else {
        panic!()
    };
    assert_eq!(start.bind.as_deref(), Some(ids[0].as_str()));
    assert_eq!(
        end.bind, None,
        "the ellipse was not copied, so the copy lets go of it"
    );
}

#[test]
fn resize_scales_strokes_and_keeps_text_size() {
    let mut d = showcase();
    let from = d.bounds_of(&["s9".into()]).unwrap_or_default();
    let to = board_core::Rect::from_min_size(from.min, from.size() * 2.0);
    d.resize(&["s9".into(), "s7".into()], from, to);
    assert_eq!(d.bounds_of(&["s9".into()]), Some(to));
    assert_eq!(
        d.get("s7").and_then(|s| s.rect()).map(|r| r.size()),
        Some(Vec2::new(200.0, 40.0))
    );
}

#[test]
fn hit_test_finds_the_top_shape_and_strokes_within_reach() {
    let d = showcase();
    assert_eq!(
        d.hit_test(Vec2::new(80.0, 45.0), 4.0)
            .map(|s| s.id.as_str()),
        Some("s1")
    );
    assert_eq!(
        d.hit_test(Vec2::new(120.0, 443.0), 4.0)
            .map(|s| s.id.as_str()),
        Some("s8")
    );
    assert!(d.hit_test(Vec2::new(1000.0, 1000.0), 4.0).is_none());
}

#[test]
fn undo_and_redo_restore_whole_documents() {
    let mut d = showcase();
    let original = d.clone();
    let mut h = History::default();
    h.record(&d);
    d.restyle(
        &["s1".into()],
        StyleChange {
            color: Some(Color::Red),
            ..Default::default()
        },
    );
    let edited = d.clone();
    assert!(h.undo(&mut d));
    assert_eq!(d, original);
    assert!(h.redo(&mut d));
    assert_eq!(d, edited);
    assert!(!h.redo(&mut d));
}

#[test]
fn reorder_moves_selection_keeping_its_order() {
    let mut d = showcase();
    d.reorder(&["s3".into(), "s1".into()], true);
    let order: Vec<&str> = d.shapes.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(&order[order.len() - 2..], ["s1", "s3"]);
}

#[test]
fn validation_refuses_what_json_alone_allows() {
    let bad = [
        (r#"{"format":2,"shapes":[]}"#, "newer"),
        (
            r#"{"format":1,"shapes":[{"id":"a","type":"pen","points":[]}]}"#,
            "at least one point",
        ),
        (
            r#"{"format":1,"shapes":[{"id":"a","type":"text","rect":{"min":{"x":0,"y":0},"max":{"x":1,"y":1}},"text":""},{"id":"a","type":"text","rect":{"min":{"x":0,"y":0},"max":{"x":1,"y":1}},"text":""}]}"#,
            "twice",
        ),
        (
            r#"{"format":1,"shapes":[{"id":"a","type":"line","points":[{"x":1e30,"y":0}]}]}"#,
            "out of range",
        ),
        (
            r#"{"format":1,"shapes":[{"id":"a","type":"blob"}]}"#,
            "invalid document",
        ),
    ];
    for (json, want) in bad {
        let err = Document::from_json(json)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.contains(want), "{json}: got {err:?}, want {want:?}");
    }
}

#[test]
fn new_ids_skip_ids_already_taken() {
    let mut d = Document::from_json(
        r#"{"format":1,"next_id":1,"shapes":[{"id":"s1","type":"pen","points":[{"x":0,"y":0}]}]}"#,
    )
    .unwrap_or_default();
    assert_eq!(d.new_id(), "s2");
}

fn three_boxes() -> (Document, Vec<String>) {
    let mut d = Document::default();
    let ids = [
        r(0.0, 0.0, 40.0, 20.0),
        r(100.0, 50.0, 120.0, 90.0),
        r(300.0, 10.0, 360.0, 30.0),
    ]
    .into_iter()
    .map(|rect| {
        d.add(
            style(Color::Black),
            Kind::Geo {
                geo: Geo::Rect,
                rect,
                label: String::new(),
            },
        )
    })
    .collect();
    (d, ids)
}

fn rect_of(d: &Document, id: &str) -> board_core::Rect {
    d.get(id).and_then(|s| s.rect()).unwrap()
}

#[test]
fn align_distribute_stack_and_stretch() {
    use board_core::arrange::Align;
    let (mut d, ids) = three_boxes();
    d.align(&ids, Align::Top);
    assert!(ids.iter().all(|id| rect_of(&d, id).min.y == 0.0));
    d.align(&ids, Align::Right);
    assert!(ids.iter().all(|id| rect_of(&d, id).max.x == 360.0));

    // Distribute keeps the outer two and evens the gaps: widths 40 + 20 + 60 over 0..360.
    let (mut d, ids) = three_boxes();
    d.distribute(&ids, true);
    assert_eq!(rect_of(&d, &ids[0]).min.x, 0.0);
    assert_eq!(rect_of(&d, &ids[1]).min.x, 160.0);
    assert_eq!(rect_of(&d, &ids[2]).min.x, 300.0);

    let (mut d, ids) = three_boxes();
    d.stack(&ids, true);
    assert_eq!(rect_of(&d, &ids[1]).min.x, 50.0);
    assert_eq!(rect_of(&d, &ids[2]).min.x, 80.0);

    let (mut d, ids) = three_boxes();
    d.stretch(&ids, false);
    assert!(ids.iter().all(|id| {
        let r = rect_of(&d, id);
        r.min.y == 0.0 && r.max.y == 90.0
    }));
    // Two shapes are not enough to distribute.
    let before = d.clone();
    d.distribute(&ids[..2], true);
    assert_eq!(d, before);
}

#[test]
fn crop_maps_between_the_shown_part_and_the_whole_picture() {
    use board_core::model::Crop;
    let full = r(0.0, 0.0, 400.0, 200.0);
    let shown = r(100.0, 50.0, 300.0, 150.0);
    let c = Crop::of(&shown, &full);
    assert_eq!(
        c,
        Crop {
            x0: 0.25,
            y0: 0.25,
            x1: 0.75,
            y1: 0.75
        }
    );
    assert_eq!(c.full_rect(&shown), full);
    assert!(c.is_valid());
    assert!(
        !Crop {
            x0: 0.5,
            y0: 0.0,
            x1: 0.5,
            y1: 1.0
        }
        .is_valid()
    );
    // A stored crop out of range is refused.
    let mut d = Document::default();
    d.add(
        style(Color::Black),
        Kind::Image {
            rect: shown,
            asset: "a".repeat(64),
            crop: Some(Crop {
                x0: -0.5,
                y0: 0.0,
                x1: 1.0,
                y1: 1.0,
            }),
        },
    );
    assert!(d.validate().is_err());
    // An export clips a cropped picture to the shown part and lays the whole one out.
    let mut d = Document::default();
    d.add(
        style(Color::Black),
        Kind::Image {
            rect: shown,
            asset: "a".repeat(64),
            crop: Some(c),
        },
    );
    let svg = board_core::svg::export(&d, Theme::Light);
    assert!(svg.contains("clip-path=\"url(#crop-"), "{svg}");
    assert!(svg.contains(r#"width="400" height="200""#), "{svg}");
}
