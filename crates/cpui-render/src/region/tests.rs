//! Tests of `region`.

use super::*;

fn r(x: i32, y: i32, w: i32, h: i32) -> IRect {
    IRect::new(x, y, w, h)
}

fn assert_disjoint(region: &Region) {
    let rects: Vec<_> = region.iter().copied().collect();
    for (i, &a) in rects.iter().enumerate() {
        assert!(!a.is_empty(), "empty rect in region: {rects:?}");
        for &b in &rects[..i] {
            assert!(
                a.intersect(b).is_empty(),
                "overlapping rects in region: {a:?} and {b:?}"
            );
            assert!(
                !joins(a, b),
                "uncoalesced abutting rects in region: {a:?} and {b:?}"
            );
        }
    }
}

#[test]
fn keeps_up_to_max_separate_rects() {
    let mut region = Region::EMPTY;
    for i in 0..MAX {
        region.add(r(i as i32 * 20, 0, 10, 10));
    }
    assert_eq!(region.iter().count(), MAX);
    assert_disjoint(&region);
}

#[test]
fn extra_rect_merges_where_area_grows_least() {
    let mut region = Region::EMPTY;
    for i in 0..MAX {
        region.add(r(i as i32 * 100, 0, 10, 10));
    }
    region.add(r(12, 0, 10, 10));
    let rects: Vec<_> = region.iter().copied().collect();
    assert!(rects.contains(&r(0, 0, 22, 10)), "{rects:?}");
    assert_eq!(rects.len(), MAX);
    assert_disjoint(&region);
}

#[test]
fn overlapping_thin_borders_split_without_bounding_box_explosion() {
    let mut region = Region::EMPTY;
    let top = r(0, 0, 4096, 2);
    let left = r(0, 0, 2, 2304);
    region.add(top);
    region.add(left);
    assert_eq!(region.iter().count(), 2);
    assert_eq!(region.area(), 4096 * 2 + 2 * 2304 - 4);
    assert_disjoint(&region);
}

#[test]
fn overlapping_rects_split_so_no_pixel_is_painted_twice() {
    let mut region = Region::EMPTY;
    let inputs = [r(0, 0, 10, 10), r(100, 0, 10, 10), r(5, 5, 100, 2)];
    for rect in inputs {
        region.add(rect);
    }
    assert_disjoint(&region);
    // Two 10x10 squares plus a 90x2 bridge between them (5px overlap on each side).
    assert_eq!(region.area(), 100 + 100 + 90 * 2);
}

#[test]
fn compaction_keeps_region_disjoint_and_avoids_swallowing_long_edges() {
    let mut region = Region::EMPTY;
    // Frame perimeter plus small interior tiles exceeding MAX.
    let mut inputs = vec![
        r(0, 0, 4096, 2),
        r(0, 2302, 4096, 2),
        r(0, 2, 2, 2300),
        r(4094, 2, 2, 2300),
    ];
    for i in 0..16 {
        inputs.push(r(200 + i * 20, 400, 4, 4));
    }
    for &rect in &inputs {
        region.add(rect);
    }
    assert!(region.iter().count() <= MAX);
    assert_disjoint(&region);
    // Compaction must cover every input and keep area tiny relative to the 4096x2304 frame.
    assert!(region.area() < 40_000, "unexpected area {}", region.area());
    for rect in inputs {
        let mut remainder = Region::EMPTY;
        remainder.add(rect);
        for &covered in region.iter() {
            let cut = rect.intersect(covered);
            if !cut.is_empty() {
                assert!(
                    cut.pixels() > 0,
                    "input {rect:?} not covered cleanly by {covered:?}"
                );
            }
        }
        let covered_area: i64 = region.iter().map(|&c| area(rect.intersect(c))).sum();
        assert_eq!(covered_area, area(rect), "missed pixels of {rect:?}");
    }
}

#[test]
fn contained_rects_do_not_take_a_slot() {
    let mut region = Region::EMPTY;
    region.add(r(0, 0, 100, 100));
    region.add(r(10, 10, 5, 5));
    region.add(r(0, 0, 0, 5));
    assert_eq!(region.iter().count(), 1);
    assert_disjoint(&region);
}

#[test]
fn rects_sharing_a_whole_edge_merge_into_one() {
    let mut region = Region::EMPTY;
    region.add(r(0, 0, 10, 4));
    region.add(r(0, 4, 10, 4));
    region.add(r(0, 8, 10, 4));
    assert_eq!(
        region.iter().copied().collect::<Vec<_>>(),
        vec![r(0, 0, 10, 12)]
    );
}

#[test]
fn rects_sharing_only_part_of_an_edge_stay_apart() {
    let mut region = Region::EMPTY;
    region.add(r(0, 0, 10, 10));
    region.add(r(0, 10, 4, 10));
    assert_eq!(region.iter().count(), 2);
    assert_disjoint(&region);
}
