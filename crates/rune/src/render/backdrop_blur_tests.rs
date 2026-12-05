use super::bands;
use super::{SIGMAS, levels};

#[test]
fn levels_cover_the_range_continuously() {
    let top = SIGMAS.len() - 1;
    assert_eq!(levels(0.0, top), (1, 0.0));
    assert_eq!(levels(SIGMAS[top] * 4.0, top), (top, 1.0));
    let mut last = 0.0;
    for k in 1..400 {
        let sigma = k as f32 * 0.5;
        let (n, share) = levels(sigma, top);
        let (a, b) = (SIGMAS[n - 1], SIGMAS[n]);
        let got = (a * a + share * (b * b - a * a)).sqrt();
        assert!((got - sigma.clamp(SIGMAS[0], SIGMAS[top])).abs() < 1e-3, "sigma {sigma}: {got}");
        assert!(got >= last);
        last = got;
    }
}

#[test]
fn bands_go_around_a_hole_without_overlapping_or_covering_its_inside() {
    let area = [0.0, 0.0, 100.0, 80.0];
    assert_eq!(bands(area, None, 5.0), ([area, [0.0; 4], [0.0; 4], [0.0; 4]], 1));
    // An L: the hole reaches the right and bottom edges, so only a top and a left band.
    let (b, n) = bands(area, Some(([20.0, 10.0, 100.0, 80.0], 4.0)), 5.0);
    assert_eq!(&b[..n], &[[0.0, 0.0, 100.0, 19.0], [0.0, 19.0, 29.0, 80.0]]);
    // A hole inside: four bands, together all of the area but the hole's inside.
    let (b, n) = bands(area, Some(([30.0, 30.0, 70.0, 60.0], 0.0)), 2.0);
    assert_eq!(n, 4);
    let covered: f32 = b[..n].iter().map(|r| (r[2] - r[0]) * (r[3] - r[1])).sum();
    assert_eq!(covered, 100.0 * 80.0 - 36.0 * 26.0);
    // A hole too small to leave an inside past the reach: the whole area.
    assert_eq!(bands(area, Some(([30.0, 30.0, 40.0, 40.0], 2.0)), 5.0).1, 1);
}

#[test]
fn masks_pack_into_a_whole_number_and_read_back() {
    use super::{mask_alpha, pack_backdrop_mask};
    assert_eq!(pack_backdrop_mask([None, None]), 0.0);
    let code = pack_backdrop_mask([Some((0.25, 0.75)), None]);
    assert!(code == code.round() && code < 16_777_216.0, "exact in an f32");
    let mut i: crate::render::Instance = bytemuck::Zeroable::zeroed();
    i.rect = [0.0, 100.0, 50.0, 200.0];
    i.params[2] = code;
    assert_eq!(mask_alpha(&i, [10.0, 120.0]), 0.0, "clear above a quarter of the way down");
    assert!((mask_alpha(&i, [10.0, 200.0]) - 0.5).abs() < 0.03, "half way between");
    assert_eq!(mask_alpha(&i, [10.0, 290.0]), 1.0, "full past three quarters");
    // Across alone, the other way.
    i.params[2] = pack_backdrop_mask([None, Some((1.0, 0.0))]);
    assert_eq!(mask_alpha(&i, [0.0, 120.0]), 1.0);
    assert_eq!(mask_alpha(&i, [50.0, 120.0]), 0.0);
    // Both: they multiply (down full at the bottom, across fading out to the right).
    i.params[2] = pack_backdrop_mask([Some((0.0, 1.0)), Some((1.0, 0.0))]);
    assert_eq!(mask_alpha(&i, [0.0, 300.0]), 1.0, "bottom left: all of it");
    assert_eq!(mask_alpha(&i, [50.0, 300.0]), 0.0, "bottom right: none");
    assert!((mask_alpha(&i, [25.0, 200.0]) - 0.25).abs() < 0.03, "middle: half of half");
}
