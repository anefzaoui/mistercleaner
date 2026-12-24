//! A System Info page fills its window at every size (#110), checked on what it paints: the
//! cards and the scroll bar keep their distances from the right and bottom edges.

use egui::{Context, Pos2, RawInput, Rect, Shape, vec2};
use mcl_sysinfo::{Page, Row, Section};

use super::{View, show};

/// The visible rectangles a page longer than its area paints, scrolled to its end.
fn painted(area: Rect) -> Vec<Rect> {
    let mut section = Section::new("Overview");
    for n in 0..200 {
        section = section.row(Row::new(format!("Fact {n}"), "a value"));
    }
    let page = Page {
        id: "made-up".into(),
        title: "Made up".into(),
        note: None,
        sections: vec![section],
    };
    let mut view = View::default();
    let ctx = Context::default();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(area),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            show(ui, area, &page, &mut view, &|_| None, &|_| None);
        });
        out.textures_delta.clear();
        shapes = out.shapes;
        // The second frame is the page's end.
        view.scroll = f32::MAX;
    }
    shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) => Some(r.rect.intersect(s.clip_rect)),
            _ => None,
        })
        .filter(|r| r.is_positive())
        .collect()
}

/// The distances from the area's edges: the card's from the left and the right, its end's and
/// the scroll bar thumb's from the bottom.
fn margins(w: f32, h: f32) -> [f32; 4] {
    let area = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
    let all = painted(area);
    let card = all
        .iter()
        .filter(|r| r.width() > w / 2.0 && r.width() < w - 20.0)
        .copied()
        .reduce(|a, b| a.union(b))
        .expect("a card");
    let thumb = all
        .iter()
        .filter(|r| r.width() < 10.0 && r.min.x >= w - 10.0)
        .max_by(|a, b| a.max.y.total_cmp(&b.max.y))
        .expect("a scroll bar thumb");
    [card.min.x, w - card.max.x, h - card.max.y, h - thumb.max.y]
}

#[test]
fn a_page_keeps_its_distances_from_the_edges_at_every_size() {
    // The page's area beside the category list, at the reference window's size, the default's,
    // 1400 x 900, and a maximized 1920 x 1040 one.
    let reference = margins(752.0, 567.0);
    assert!(
        reference.iter().all(|d| (0.0..=32.0).contains(d)),
        "{reference:?}"
    );
    for (w, h) in [(752.0, 649.0), (1144.0, 798.0), (1664.0, 938.0)] {
        assert_eq!(margins(w, h), reference, "{w} x {h}");
    }
}
