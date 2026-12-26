//! Geometry / optics tests on synthetic images with known distortions.

use lightcraft_develop::{DevelopSettings, EmbeddedLens, EmbeddedVignette, EmbeddedWarp};
use lightcraft_geom::Point;
use lightcraft_raster::resample::{Filter, resize};
use lightcraft_raster::{Rgb32f, Rgba8};

use crate::{RenderRequest, SourceInfo, render};

/// A light grid: dark lines every `step` px (soft, ~3 px wide) on a light background.
pub(crate) fn grid_value(p: Point, step: f64) -> f32 {
    let d = |v: f64| {
        let m = v.rem_euclid(step);
        m.min(step - m)
    };
    let dist = d(p.x).min(d(p.y));
    (0.05 + 0.75 * ((dist - 1.0) / 1.5).clamp(0.0, 1.0)) as f32
}

/// Render a source of `w × h` where each pixel shows `pattern` at `undistort(pixel centre)`.
pub(crate) fn synth(w: usize, h: usize, undistort: impl Fn(Point) -> Point + Sync, pattern: impl Fn(Point) -> [f32; 3] + Sync) -> Rgb32f {
    Rgb32f::from_fn(w, h, |x, y| pattern(undistort(Point::new(x as f64 + 0.5, y as f64 + 0.5))))
}

/// Sub-pixel x of the dark vertical line nearest `x0` on row `y` (green channel darkness centroid).
pub(crate) fn line_x(img: &Rgba8, y: usize, x0: f64, win: f64) -> f64 {
    let (a, b) = ((x0 - win).max(0.0) as usize, ((x0 + win) as usize).min(img.width - 1));
    let row: Vec<f64> = (a..=b).map(|x| img.get(x, y)[1] as f64).collect();
    let max = row.iter().cloned().fold(0.0, f64::max);
    let min = row.iter().cloned().fold(f64::MAX, f64::min);
    if max - min <= 1.0 {
        return (a as f64 + b as f64) / 2.0 + 0.5;
    }
    let (mut s, mut sw) = (0.0, 0.0);
    for (i, v) in row.iter().enumerate() {
        let wgt = (max - v).max(0.0).powi(2);
        s += wgt * (a + i) as f64;
        sw += wgt;
    }
    s / sw.max(1e-9) + 0.5
}

/// Sub-pixel y of the dark horizontal line nearest `y0` in column `x`.
pub(crate) fn line_y(img: &Rgba8, x: usize, y0: f64, win: f64) -> f64 {
    let (a, b) = ((y0 - win).max(0.0) as usize, ((y0 + win) as usize).min(img.height - 1));
    let col: Vec<f64> = (a..=b).map(|y| img.get(x, y)[1] as f64).collect();
    let max = col.iter().cloned().fold(0.0, f64::max);
    let min = col.iter().cloned().fold(f64::MAX, f64::min);
    if max - min <= 1.0 {
        return (a as f64 + b as f64) / 2.0 + 0.5;
    }
    let (mut s, mut sw) = (0.0, 0.0);
    for (i, v) in col.iter().enumerate() {
        let wgt = (max - v).max(0.0).powi(2);
        s += wgt * (a + i) as f64;
        sw += wgt;
    }
    s / sw.max(1e-9) + 0.5
}

fn spread(v: &[f64]) -> f64 {
    v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min)
}

/// Asserts that a vertical edge with contrast > 1 LSB exists in row `y` around `x0 ± win`.
fn assert_vertical_edge(img: &Rgba8, y: usize, x0: f64, win: f64) {
    let (a, b) = ((x0 - win).max(0.0) as usize, ((x0 + win) as usize).min(img.width - 1));
    let values: Vec<f64> = (a..=b).map(|x| img.get(x, y)[1] as f64).collect();
    assert!(spread(&values) > 1.0, "no vertical edge near x={x0} on row {y}");
}

/// Asserts that a horizontal edge with contrast > 1 LSB exists in column `x` around `y0 ± win`.
fn assert_horizontal_edge(img: &Rgba8, x: usize, y0: f64, win: f64) {
    let (a, b) = ((y0 - win).max(0.0) as usize, ((y0 + win) as usize).min(img.height - 1));
    let values: Vec<f64> = (a..=b).map(|y| img.get(x, y)[1] as f64).collect();
    assert!(spread(&values) > 1.0, "no horizontal edge near y={y0} on column {x}");
}

/// Barrel distortion with coefficient `k` (< 0): distorted radius = r·(1 + k·r²), r in half-diagonal units.
fn barrel_undistort(w: f64, h: f64, k: f64) -> impl Fn(Point) -> Point + Sync {
    let (cx, cy, hd) = (w / 2.0, h / 2.0, w.hypot(h) / 2.0);
    move |p: Point| {
        let (dx, dy) = ((p.x - cx) / hd, (p.y - cy) / hd);
        let rd = dx.hypot(dy);
        if rd < 1e-12 {
            return p;
        }
        // solve r·(1 + k r²) = rd (Newton)
        let mut r = rd;
        for _ in 0..20 {
            let f = r * (1.0 + k * r * r) - rd;
            r -= f / (1.0 + 3.0 * k * r * r);
        }
        let s = r / rd;
        Point::new(cx + dx * s * hd, cy + dy * s * hd)
    }
}

#[test]
fn manual_distortion_straightens_barrel_grid() {
    let (w, h) = (480usize, 320usize);
    // the Distortion slider at +60 corrects exactly this barrel
    let k = -0.2 * 0.6;
    let src = synth(w, h, barrel_undistort(w as f64, h as f64, k), |p| [grid_value(p, 40.0); 3]);
    let rows = [12usize, 150, 308];
    let measure = |s: &DevelopSettings| {
        let img = render(&src, &SourceInfo::default(), s, &RenderRequest::fit(w, h)).image;
        let xs: Vec<f64> = rows.iter().map(|&y| line_x(&img, y, 40.0, 15.0)).collect();
        let ys: Vec<f64> = [12usize, 220, 468].iter().map(|&x| line_y(&img, x, 40.0, 15.0)).collect();
        (spread(&xs), spread(&ys))
    };
    let (bx, by) = measure(&DevelopSettings::default());
    assert!(bx > 4.0 && by > 3.0, "the synthetic barrel should bend lines: {bx} {by}");
    let mut s = DevelopSettings::default();
    s.optics.distortion = 60.0;
    let (cx, cy) = measure(&s);
    assert!(cx < 1.0 && cy < 1.0, "corrected lines should be straight: {cx} {cy}");
}

/// CA: red plane magnified by `ar`, blue by `ab`, on a neutral disc grid.
fn ca_source(w: usize, h: usize, ar: f64, ab: f64) -> Rgb32f {
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let disc = move |p: Point| -> f32 {
        let cell = 40.0;
        let (fx, fy) = ((p.x / cell).rem_euclid(1.0) - 0.5, (p.y / cell).rem_euclid(1.0) - 0.5);
        let d = fx.hypot(fy) * cell - 11.0;
        (0.04 + 0.8 * (d / 1.2 + 0.5).clamp(0.0, 1.0)) as f32
    };
    Rgb32f::from_fn(w, h, |x, y| {
        let p = Point::new(x as f64 + 0.5, y as f64 + 0.5);
        let at = |a: f64| disc(Point::new(cx + (p.x - cx) / (1.0 + a), cy + (p.y - cy) / (1.0 + a)));
        [at(ar), at(0.0), at(ab)]
    })
}

fn fringe(img: &Rgba8) -> f64 {
    img.data.iter().map(|p| (p[0] as f64 - p[1] as f64).abs() + (p[2] as f64 - p[1] as f64).abs()).sum::<f64>() / img.len() as f64
}

#[test]
fn remove_ca_aligns_colour_planes() {
    let (w, h) = (640usize, 420usize);
    let src = ca_source(w, h, 0.005, -0.004);
    let before = render(&src, &SourceInfo::default(), &DevelopSettings::default(), &RenderRequest::fit(w, h)).image;
    let mut s = DevelopSettings::default();
    s.optics.remove_ca = true;
    let after = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(w, h)).image;
    let (fb, fa) = (fringe(&before), fringe(&after));
    assert!(fa < fb * 0.35, "fringing {fb:.2} → {fa:.2}");
    // manual sliders can do the same: +ca_red shrinks... the red plane is sampled further out
    let mut m = DevelopSettings::default();
    m.optics.ca_red = 0.005 / 0.003 * 100.0;
    m.optics.ca_blue = -0.004 / 0.003 * 100.0;
    let manual = render(&src, &SourceInfo::default(), &m, &RenderRequest::fit(w, h)).image;
    assert!(fringe(&manual) < fb * 0.35, "manual {:.2}", fringe(&manual));
}

#[test]
fn profile_corrections_use_embedded_lens_only_when_enabled() {
    let (w, h) = (300usize, 200usize);
    let src = synth(w, h, |p| p, |p| [grid_value(p, 30.0); 3]);
    let lens = EmbeddedLens {
        warp: Some(EmbeddedWarp { planes: [[1.0, -0.08, 0.0, 0.0, 0.0, 0.0]; 3], center: Point::new(0.5, 0.5), radius: 0.6 }),
        vignette: Some(EmbeddedVignette { k: [0.5, 0.0, 0.0, 0.0, 0.0].into(), center: Point::new(0.5, 0.5), radius: 0.6 }),
        ..Default::default()
    };
    let info = SourceInfo { lens: Some(lens), ..SourceInfo::default() };
    let mut s = DevelopSettings::default();
    let off = render(&src, &info, &s, &RenderRequest::fit(w, h)).image;
    let plain = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(w, h)).image;
    assert_eq!(off.data, plain.data, "profile corrections off: embedded data ignored");
    s.optics.lens_profile = true;
    let on = render(&src, &info, &s, &RenderRequest::fit(w, h)).image;
    assert_ne!(on.data, off.data);
    // corners brightened by the embedded vignette correction
    assert!(on.get(2, 2)[1] as i32 >= off.get(2, 2)[1] as i32);
    s.optics.profile_distortion = 0.0;
    s.optics.profile_vignetting = 0.0;
    let zero = render(&src, &info, &s, &RenderRequest::fit(w, h)).image;
    assert_eq!(zero.data, off.data, "0 % = no correction");
}

fn mean_abs_diff_downscaled(small: &Rgba8, big: &Rgba8) -> f32 {
    let down = resize(&big.to_linear(), small.width, small.height, Filter::Box).to_srgb8();
    small.data.iter().zip(&down.data).map(|(a, b)| (0..3).map(|i| (a[i] as f32 - b[i] as f32).abs()).sum::<f32>() / 3.0).sum::<f32>()
        / small.len() as f32
}

#[test]
fn optics_preview_matches_export() {
    let src = lightcraft_scenes::demo_library()[2].render(960, 640);
    let mut s = DevelopSettings::default();
    s.optics.distortion = 40.0;
    s.optics.vignetting = 60.0;
    s.optics.vignetting_midpoint = 30.0;
    s.optics.ca_red = 30.0;
    s.optics.defringe_purple_amount = 8.0;
    let small = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(240, 240)).image;
    let big = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(960, 960)).image;
    let err = mean_abs_diff_downscaled(&small, &big);
    assert!(err < 4.0, "mean abs error {err}");
}

// ------------------------------------------------------------------------------------------ M4.3 transforms

/// Source whose content is a straight grid after the forward transform `h` (centred coordinates of a `w × h`
/// image): each source pixel shows the grid at its transformed position.
fn keystoned_grid(w: usize, h: usize, fwd: lightcraft_geom::Homography, step: f64) -> Rgb32f {
    let l = w.max(h) as f64 / 2.0;
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    synth(
        w,
        h,
        move |p| {
            let q = fwd.apply(Point::new((p.x - cx) / l, (p.y - cy) / l));
            Point::new(cx + q.x * l, cy + q.y * l)
        },
        move |p| [grid_value(p, step); 3],
    )
}

#[test]
fn manual_vertical_keystone_widens_the_top() {
    let g = lightcraft_develop::Geometry { vertical: -50.0, ..Default::default() };
    let hm = crate::transform::manual(&g);
    let (tl, tr) = (hm.apply(Point::new(-1.0, -0.66)), hm.apply(Point::new(1.0, -0.66)));
    let (bl, br) = (hm.apply(Point::new(-1.0, 0.66)), hm.apply(Point::new(1.0, 0.66)));
    assert!(tr.x - tl.x > (br.x - bl.x) * 1.15, "top {} bottom {}", tr.x - tl.x, br.x - bl.x);
    let c = hm.apply(Point::new(0.0, 0.0));
    assert!(c.dist(Point::new(0.0, 0.0)) < 1e-9, "centre stays put");
    let g = lightcraft_develop::Geometry { horizontal: -50.0, ..Default::default() };
    let hm = crate::transform::manual(&g);
    let (lt, lb) = (hm.apply(Point::new(-0.9, -0.6)), hm.apply(Point::new(-0.9, 0.6)));
    let (rt, rb) = (hm.apply(Point::new(0.9, -0.6)), hm.apply(Point::new(0.9, 0.6)));
    assert!(lb.y - lt.y > rb.y - rt.y, "left side enlarged");
}

/// Verifies manual geometry corrections straighten a keystoned grid test fixture.
#[test]
fn manual_transforms_straighten_known_keystone() {
    let (w, h) = (480usize, 320usize);
    for g in [
        lightcraft_develop::Geometry { vertical: -40.0, ..Default::default() },
        lightcraft_develop::Geometry { horizontal: 35.0, rotate: 3.0, ..Default::default() },
        lightcraft_develop::Geometry { vertical: 25.0, aspect: 30.0, scale: 110.0, offset_x: 6.0, offset_y: -4.0, ..Default::default() },
    ] {
        // the source was "shot" with the inverse transform; correcting with `g` must give the straight grid back
        let fwd = crate::transform::manual(&g);
        let src = keystoned_grid(w, h, fwd, 40.0);
        let s = DevelopSettings { geometry: g.clone(), ..Default::default() };
        let img = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(w, h)).image;
        for &y in &[60usize, 150, 260] {
            assert_vertical_edge(&img, y, 200.0, 15.0);
        }
        for &x in &[60usize, 220, 420] {
            assert_horizontal_edge(&img, x, 200.0, 15.0);
        }
        let xs: Vec<f64> = [60usize, 150, 260].iter().map(|&y| line_x(&img, y, 200.0, 15.0)).collect();
        let ys: Vec<f64> = [60usize, 220, 420].iter().map(|&x| line_y(&img, x, 200.0, 15.0)).collect();
        assert!(spread(&xs) < 1.0 && (xs[0] - 200.0).abs() < 1.0, "{g:?}: vertical line at {xs:?}");
        assert!(spread(&ys) < 1.0 && (ys[0] - 200.0).abs() < 1.0, "{g:?}: horizontal line at {ys:?}");
        // and without the correction the lines are not straight/where they belong
        let raw = render(&src, &SourceInfo::default(), &DevelopSettings::default(), &RenderRequest::fit(w, h)).image;
        let rx: Vec<f64> = [60usize, 150, 260].iter().map(|&y| line_x(&raw, y, 200.0, 15.0)).collect();
        let ry: Vec<f64> = [60usize, 220, 420].iter().map(|&x| line_y(&raw, x, 200.0, 15.0)).collect();
        assert!(spread(&rx) > 1.5 || spread(&ry) > 1.5 || (rx[0] - 200.0).abs() > 1.5, "{g:?}: source should be distorted");
    }
}

fn blank_fraction(img: &Rgba8) -> f64 {
    let blank =
        crate::render(&Rgb32f::filled(4, 4, crate::geometry::BLANK), &SourceInfo::default(), &DevelopSettings::default(), &RenderRequest::fit(4, 4))
            .image
            .get(1, 1);
    img.data.iter().filter(|p| (0..3).all(|i| (p[i] as i32 - blank[i] as i32).abs() <= 1)).count() as f64 / img.len() as f64
}

#[test]
fn constrain_crop_removes_blank_areas() {
    let src = Rgb32f::from_fn(300, 200, |x, y| [0.05 + 0.002 * x as f32, 0.1 + 0.002 * y as f32, 0.3]);
    let mut s = DevelopSettings::default();
    s.geometry.vertical = -60.0;
    s.geometry.rotate = 4.0;
    let free = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(300, 300)).image;
    assert!(blank_fraction(&free) > 0.03, "keystone leaves blank corners: {}", blank_fraction(&free));
    s.geometry.constrain_crop = true;
    let c = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(300, 300)).image;
    assert_eq!((c.width, c.height), (free.width, free.height), "constrain keeps the aspect");
    assert!(blank_fraction(&c) < 0.002, "constrained: {}", blank_fraction(&c));
}

/// Issue #2361: lens corrections never show the blank past the photo's edge, with or without
/// Constrain Crop, in every colour plane; perspective alone still needs Constrain Crop.
#[test]
fn lens_corrections_leave_no_blank_corners() {
    let src = Rgb32f::from_fn(300, 200, |x, y| [0.05 + 0.002 * x as f32, 0.1 + 0.002 * y as f32, 0.3]);
    for (distortion, ca) in [(-80.0, 0.0), (80.0, 0.0), (-40.0, 100.0), (0.0, -100.0)] {
        let mut s = DevelopSettings::default();
        s.optics.distortion = distortion;
        s.optics.ca_red = ca;
        s.optics.ca_blue = -ca;
        let r = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(300, 300)).image;
        assert!(blank_fraction(&r) < 0.002, "distortion {distortion}, CA {ca}: {}", blank_fraction(&r));
    }
    let mut s = DevelopSettings::default();
    s.optics.distortion = -60.0;
    s.geometry.vertical = -60.0;
    let r = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(300, 300)).image;
    assert!(blank_fraction(&r) > 0.03, "the keystone keeps its corners: {}", blank_fraction(&r));
}

#[test]
fn transforms_preview_matches_export() {
    let src = lightcraft_scenes::demo_library()[4].render(960, 640);
    let mut s = DevelopSettings::default();
    s.geometry.vertical = -30.0;
    s.geometry.horizontal = 15.0;
    s.geometry.rotate = 2.5;
    s.geometry.scale = 105.0;
    s.geometry.constrain_crop = true;
    let small = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(240, 240)).image;
    let big = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(960, 960)).image;
    assert_eq!(small.width * 4, big.width);
    let err = mean_abs_diff_downscaled(&small, &big);
    assert!(err < 4.0, "mean abs error {err}");
}

// ------------------------------------------------------------------------------------------ M4.4 Upright

use crate::upright::{Segment, detect_segments, solve_guided};
use lightcraft_develop::Upright;

#[test]
fn segment_detector_finds_known_lines() {
    // three dark lines at known angles on a light background
    let lines = [
        (Point::new(60.0, 40.0), Point::new(80.0, 280.0)),
        (Point::new(120.0, 300.0), Point::new(420.0, 260.0)),
        (Point::new(300.0, 30.0), Point::new(440.0, 200.0)),
    ];
    let dist = |p: Point, a: Point, b: Point| {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
        p.dist(a + ab * t)
    };
    let lum = lightcraft_raster::Plane::from_fn(480, 320, |x, y| {
        let p = Point::new(x as f64 + 0.5, y as f64 + 0.5);
        let d = lines.iter().map(|(a, b)| dist(p, *a, *b)).fold(f64::MAX, f64::min);
        (0.15 + 0.7 * ((d - 1.0) / 1.2).clamp(0.0, 1.0)) as f32
    });
    let segs = detect_segments(&lum);
    let l = 240.0;
    for (a, b) in lines {
        let want = (b.y - a.y).atan2(b.x - a.x);
        let len = a.dist(b) / l;
        let hit = segs.iter().any(|s| {
            let got = (s.b.y - s.a.y).atan2(s.b.x - s.a.x);
            let mut d = (got - want).abs() % std::f64::consts::PI;
            if d > std::f64::consts::FRAC_PI_2 {
                d = std::f64::consts::PI - d;
            }
            d.to_degrees() < 0.7 && s.len() > 0.6 * len
        });
        assert!(hit, "line {a:?}–{b:?} not found in {segs:?}");
    }
}

/// x of the same dark vertical line at the top, bottom and middle of the output (tracked from the middle).
fn vertical_line_track(img: &Rgba8, x0: f64) -> Vec<f64> {
    let mid = line_x(img, img.height / 2 + 7, x0, 14.0);
    [img.height / 6 + 7, img.height * 5 / 6 - 7].iter().map(|&y| line_x(img, y, mid, 10.0)).chain([mid]).collect()
}

fn horizontal_line_track(img: &Rgba8, y0: f64) -> Vec<f64> {
    let mid = line_y(img, img.width / 2 + 7, y0, 14.0);
    [img.width / 6 + 7, img.width * 5 / 6 - 7].iter().map(|&x| line_y(img, x, mid, 10.0)).chain([mid]).collect()
}

fn upright_render(src: &Rgb32f, mode: Upright) -> Rgba8 {
    let mut s = DevelopSettings::default();
    s.geometry.upright = mode;
    s.geometry.upright_transform = Some(crate::upright::auto_transform(src, &SourceInfo::default(), &s, mode));
    render(src, &SourceInfo::default(), &s, &RenderRequest::fit(src.width, src.height)).image
}

#[test]
fn upright_vertical_fixes_converging_verticals() {
    let (w, h) = (720usize, 480usize);
    // "shot from below" and slightly rolled: the inverse of what the correction should do
    let shot = lightcraft_develop::Geometry { vertical: 35.0, rotate: -2.0, ..Default::default() };
    let src = keystoned_grid(w, h, crate::transform::manual(&shot), 48.0);
    let raw = render(&src, &SourceInfo::default(), &DevelopSettings::default(), &RenderRequest::fit(w, h)).image;
    let before = vertical_line_track(&raw, 130.0);
    assert!(spread(&before) > 6.0, "source verticals converge: {before:?}");
    for mode in [Upright::Vertical, Upright::Auto, Upright::Full] {
        let img = upright_render(&src, mode);
        for x0 in [130.0, 360.0, 590.0] {
            let t = vertical_line_track(&img, x0);
            assert!(spread(&t) < 1.2, "{mode:?}: line near {x0} at {t:?}");
        }
        let t = horizontal_line_track(&img, 240.0);
        assert!(spread(&t) < 1.5, "{mode:?}: horizontals stay level: {t:?}");
    }
}

#[test]
fn upright_level_straightens_a_tilted_horizon() {
    let (w, h) = (720usize, 480usize);
    let shot = lightcraft_develop::Geometry { rotate: 3.5, ..Default::default() };
    let src = keystoned_grid(w, h, crate::transform::manual(&shot), 48.0);
    let img = upright_render(&src, Upright::Level);
    for y0 in [120.0, 240.0, 360.0] {
        let t = horizontal_line_track(&img, y0);
        assert!(spread(&t) < 1.2, "line near {y0} at {t:?}");
    }
}

#[test]
fn upright_full_fixes_both_families() {
    let (w, h) = (720usize, 480usize);
    let shot = lightcraft_develop::Geometry { vertical: 25.0, horizontal: -25.0, ..Default::default() };
    let src = keystoned_grid(w, h, crate::transform::manual(&shot), 48.0);
    let img = upright_render(&src, Upright::Full);
    for x0 in [200.0, 360.0, 520.0] {
        let t = vertical_line_track(&img, x0);
        assert!(spread(&t) < 1.5, "vertical near {x0}: {t:?}");
    }
    for y0 in [150.0, 330.0] {
        let t = horizontal_line_track(&img, y0);
        assert!(spread(&t) < 1.5, "horizontal near {y0}: {t:?}");
    }
}

#[test]
fn guided_upright_from_two_vertical_guides() {
    let (w, h) = (720usize, 480usize);
    let shot = lightcraft_develop::Geometry { vertical: 30.0, ..Default::default() };
    let fwd = crate::transform::manual(&shot);
    let src = keystoned_grid(w, h, fwd, 48.0);
    // guides drawn along two building edges: straight lines of the "true" image, seen through fwd⁻¹
    let inv = fwd.inverse().unwrap();
    let l = 360.0;
    let norm = |p: Point| {
        let q = inv.apply(p);
        Point::new((q.x * l + 360.0) / 720.0, (q.y * l + 240.0) / 480.0)
    };
    let mut s = DevelopSettings::default();
    s.geometry.upright = Upright::Guided;
    s.geometry.guides =
        vec![(norm(Point::new(-0.5, -0.5)), norm(Point::new(-0.5, 0.5))), (norm(Point::new(0.55, -0.4)), norm(Point::new(0.55, 0.5)))];
    let img = render(&src, &SourceInfo::default(), &s, &RenderRequest::fit(w, h)).image;
    for x0 in [180.0, 360.0, 540.0] {
        let t = vertical_line_track(&img, x0);
        assert!(spread(&t) < 1.2, "guided: line near {x0} at {t:?}");
    }
    // a single guide only levels (rotation): it becomes vertical
    let one = solve_guided(&[Segment { a: Point::new(0.1, -0.5), b: Point::new(0.12, 0.5) }]);
    let p = one.apply(Point::new(0.1, -0.5));
    let q = one.apply(Point::new(0.12, 0.5));
    assert!((p.x - q.x).abs() < 1e-9, "single vertical guide becomes vertical: {p:?} {q:?}");
}

#[test]
fn upright_analysis_is_resolution_independent() {
    let shot = lightcraft_develop::Geometry { vertical: 30.0, rotate: 1.5, ..Default::default() };
    let fwd = crate::transform::manual(&shot);
    let big = keystoned_grid(1200, 800, fwd, 80.0);
    let small = keystoned_grid(600, 400, fwd, 40.0);
    let s = DevelopSettings::default();
    let a = crate::upright::auto_transform(&big, &SourceInfo::default(), &s, Upright::Vertical);
    let b = crate::upright::auto_transform(&small, &SourceInfo::default(), &s, Upright::Vertical);
    for p in [Point::new(-1.0, -0.66), Point::new(1.0, -0.66), Point::new(1.0, 0.66), Point::new(-1.0, 0.66)] {
        assert!(a.apply(p).dist(b.apply(p)) < 0.006, "{:?} vs {:?}", a.apply(p), b.apply(p));
    }
    // a setting that names the mode without a stored transform renders like the stored one
    let mut s1 = DevelopSettings::default();
    s1.geometry.upright = Upright::Vertical;
    let lazy = render(&small, &SourceInfo::default(), &s1, &RenderRequest::fit(300, 300)).image;
    s1.geometry.upright_transform = Some(b);
    let stored = render(&small, &SourceInfo::default(), &s1, &RenderRequest::fit(300, 300)).image;
    assert_eq!(lazy.data, stored.data);
}

/// Raw decoding keeps negative channels; Upright analyses a dark noisy frame as it did when decoding clipped them at
/// zero (resampled as they are, they lowered the luminance and changed the correction found).
#[test]
fn upright_analysis_clips_negative_channels_first() {
    let shot = lightcraft_develop::Geometry { vertical: 30.0, rotate: 1.5, ..Default::default() };
    let grid = keystoned_grid(1200, 800, crate::transform::manual(&shot), 80.0);
    // ±0.04 of noise per channel, a hash of the position
    let noise = |i: usize, c: usize| {
        let h = ((i * 7919 + c * 1_299_709) as u32).wrapping_mul(2_654_435_761);
        (h >> 8) as f32 / (1u32 << 24) as f32 * 0.08 - 0.04
    };
    let mut signed = grid.clone();
    for (i, p) in signed.data.iter_mut().enumerate() {
        *p = std::array::from_fn(|c| p[c] * 0.02 + noise(i, c));
    }
    let clipped = signed.map(|p| p.map(|v| v.max(0.0)));
    assert!(signed.data.iter().flatten().filter(|v| **v < 0.0).count() > signed.data.len() / 4, "the frame has few negatives");
    let (info, s) = (SourceInfo::default(), DevelopSettings::default());
    let (a, b) = (crate::upright::analysis_plane(&signed, &info, &s), crate::upright::analysis_plane(&clipped, &info, &s));
    assert!(a.data == b.data, "negative channels change Upright's analysis image");
}

/// Regression: Upright Auto must not invent perspective in natural scenes (conical trees, ridgelines, a level
/// water line) — the demo library has no buildings, so Auto should stay close to identity everywhere.
#[test]
fn upright_auto_leaves_natural_scenes_nearly_alone() {
    use lightcraft_develop::Upright;
    for scene in lightcraft_scenes::demo_library() {
        let src = scene.render_fit(768);
        let h = crate::upright::auto_transform(&src, &SourceInfo::default(), &DevelopSettings::default(), Upright::Auto);
        // how far the corners of the centred unit frame move
        let worst = [(-1.0, -0.66), (1.0, -0.66), (-1.0, 0.66), (1.0, 0.66)]
            .iter()
            .map(|&(x, y)| {
                let p = h.apply(lightcraft_geom::Point::new(x, y));
                (p.x - x).hypot(p.y - y)
            })
            .fold(0.0f64, f64::max);
        assert!(worst < 0.06, "{}: Auto moved a corner by {worst:.3} (centred units)", scene.name);
    }
}

/// Diagnostics: `SCENE="Lake" cargo test -p lightcraft-pipeline debug_upright_scene -- --ignored --nocapture`.
#[test]
#[ignore]
fn debug_upright_scene() {
    let scene =
        lightcraft_scenes::demo_library().into_iter().find(|s| s.name.starts_with(std::env::var("SCENE").as_deref().unwrap_or("Lake"))).unwrap();
    let src = scene.render_fit(768);
    let a = crate::upright::analyze_source(&src, &SourceInfo::default(), &DevelopSettings::default());
    eprintln!("vert {} horiz {} vvp {:?} hvp {:?}", a.vertical.len(), a.horizontal.len(), a.vertical_vp, a.horizontal_vp);
    for s in a.vertical.iter().take(20) {
        eprintln!("  v {:.3},{:.3} -> {:.3},{:.3} len {:.3}", s.a.x, s.a.y, s.b.x, s.b.y, s.len());
    }
    for m in [Upright::Level, Upright::Vertical, Upright::Full, Upright::Auto] {
        eprintln!("{m:?}: {:?}", crate::upright::solve(m, &a).0);
    }
}

/// Sign convention for Auto straighten: a horizon descending 4° to the right needs crop angle −4°,
/// which `level_degrees` must report (the crop panel uses it as the crop angle directly).
#[test]
fn level_degrees_sign_matches_crop_angle() {
    let (w, h) = (900usize, 600usize);
    let t = 4f32.to_radians().tan();
    let src = Rgb32f::from_fn(w, h, |x, y| {
        let yh = h as f32 / 2.0 + (x as f32 - w as f32 / 2.0) * t;
        if (y as f32) < yh {
            [0.6, 0.7, 0.9]
        } else if (((y as f32 - yh) / 30.0) as i32) % 2 == 0 {
            [0.05, 0.1, 0.2]
        } else {
            [0.1, 0.2, 0.3]
        }
    });
    let deg = crate::upright::level_degrees(&src, &SourceInfo::default(), &DevelopSettings::default()).expect("lines found");
    assert!((deg + 4.0).abs() < 0.5, "{deg}");
}

/// A "horizon" of `deg` degrees: sky above, below it bands of `band` px (0: one edge only).
fn tilted_scene(deg: f32, band: f32) -> Rgb32f {
    let (w, h) = (900usize, 600usize);
    let t = deg.to_radians().tan();
    Rgb32f::from_fn(w, h, |x, y| {
        let yh = h as f32 / 2.0 + (x as f32 - w as f32 / 2.0) * t;
        if (y as f32) < yh {
            [0.6, 0.7, 0.9]
        } else if band > 0.0 && (((y as f32 - yh) / band) as i32) % 2 == 1 {
            [0.1, 0.2, 0.3]
        } else {
            [0.05, 0.1, 0.2]
        }
    })
}

fn auto_level(src: &Rgb32f) -> Option<f64> {
    crate::upright::level_degrees(src, &SourceInfo::default(), &DevelopSettings::default())
}

/// Thick dark lines on a light ground, each from `a` to `b` in centred coordinates (half the long
/// edge = 1).
fn line_drawing(lines: &[((f32, f32), (f32, f32))]) -> Rgb32f {
    let (w, h) = (900usize, 600usize);
    let half = w as f32 / 2.0;
    Rgb32f::from_fn(w, h, |x, y| {
        let p = ((x as f32 - w as f32 / 2.0) / half, (y as f32 - h as f32 / 2.0) / half);
        let near = lines.iter().any(|&((ax, ay), (bx, by))| {
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((p.0 - ax) * dx + (p.1 - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (qx, qy) = (ax + t * dx - p.0, ay + t * dy - p.1);
            qx.hypot(qy) * half < 3.0
        });
        if near { [0.05, 0.05, 0.05] } else { [0.8, 0.8, 0.8] }
    })
}

/// A single short line (the frame of a window, a branch) levels nothing: it turned straight
/// photos in a measurement on real ones.
#[test]
fn auto_straighten_ignores_a_single_short_line() {
    let t = 4f32.to_radians().tan();
    assert_eq!(auto_level(&line_drawing(&[((-0.3, -0.3 * t), (0.3, 0.3 * t))])), None, "one short line");
    // a horizon is one straight edge too, but across the whole width
    let deg = auto_level(&tilted_scene(4.0, 0.0)).expect("a horizon");
    assert!((deg + 4.0).abs() < 0.3, "{deg}");
}

/// Auto straighten turns by at most `straighten::MAX_DEGREES` (5°): none of 113 photos
/// straightened by hand needed more than 6.1°, and larger "levels" came from texture.
#[test]
fn auto_straighten_leaves_steep_lines_alone() {
    assert_eq!(auto_level(&tilted_scene(20.0, 30.0)), None, "20° is not a horizon to level");
    assert_eq!(auto_level(&tilted_scene(8.0, 30.0)), None, "nor is 8°");
    let deg = auto_level(&tilted_scene(4.0, 30.0)).expect("4° is");
    assert!((deg + 4.0).abs() < 0.3, "{deg}");
}

/// A sea horizon among ripples: the short, randomly tilted edges of the water outnumber the
/// horizon, which the line consensus took for no answer (or the ripples' angle), but the horizon
/// runs across the whole width and levels the photo.
#[test]
fn auto_straighten_finds_a_sea_horizon_among_ripples() {
    let (w, h) = (900usize, 600usize);
    let t = 2f32.to_radians().tan();
    let mut seed = 7u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    // ripples: short bright dashes tilted up to ±12°
    let ripples: Vec<(f32, f32, f32, f32)> =
        (0..400).map(|_| (rnd() * w as f32, rnd() * h as f32, (rnd() - 0.5) * 0.4, 8.0 + rnd() * 25.0)).collect();
    let src = Rgb32f::from_fn(w, h, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let yh = h as f32 * 0.4 + (x - w as f32 / 2.0) * t;
        if y < yh {
            return [0.75, 0.8, 0.9];
        }
        let lit = ripples.iter().any(|&(rx, ry, slope, len)| {
            let dx = x - rx;
            dx.abs() < len && (y - ry - slope * dx).abs() < 1.2 && ry > yh + 4.0
        });
        if lit { [0.5, 0.55, 0.6] } else { [0.1, 0.15, 0.25] }
    });
    let deg = auto_level(&src).expect("the horizon");
    assert!((deg + 2.0).abs() < 0.3, "{deg}");
}

/// A building shot upward and rolled 3°: its verticals converge on a vanishing point above the
/// frame. Their mean tilt depends on where in the frame they stand (here all right of centre);
/// the vanishing point gives the roll.
#[test]
fn auto_straighten_takes_the_roll_from_converging_verticals() {
    let roll = 3f32.to_radians();
    let vp = (6.0 * roll.sin(), -6.0 * roll.cos());
    let lines: Vec<_> = (0..12)
        .map(|i| {
            let x = 0.05 + i as f32 * 0.07;
            let bottom = (x, 0.6);
            // two thirds of the way from the bottom towards the vanishing point, ending in the frame
            let top_t = (0.6 + 0.6) / (0.6 - vp.1);
            (bottom, (x + (vp.0 - x) * top_t, 0.6 + (vp.1 - 0.6) * top_t))
        })
        .collect();
    let deg = auto_level(&line_drawing(&lines)).expect("the vanishing point");
    assert!((deg + 3.0).abs() < 0.3, "{deg}");
}

/// The Upright analysis cache tells apart what changes the analysis image: another lens (`info.lens`)
/// or the optics section switched off (review of #2809).
#[test]
fn the_analysis_cache_tells_lenses_and_optics_apart() {
    let src = tilted_scene(2.0, 30.0);
    let s = DevelopSettings::default();
    let plain = SourceInfo::default();
    let vignette = lightcraft_develop::EmbeddedVignette::default();
    let lens =
        SourceInfo { lens: Some(lightcraft_develop::EmbeddedLens { vignette: Some(vignette), ..Default::default() }), ..SourceInfo::default() };
    let key = crate::upright::analysis_key;
    assert_eq!(key(&src, &plain, &s), key(&src, &plain.clone(), &s), "the same source, settings and lens");
    assert_ne!(key(&src, &plain, &s), key(&src, &lens, &s), "another lens");
    let mut off = s.clone();
    off.disabled_sections.push("optics".into());
    assert!(!off.section_enabled("optics"));
    assert_ne!(key(&src, &plain, &s), key(&src, &plain, &off), "the optics section off");
}

/// Per-channel embedded lens correction stays inside every colour plane after orientation,
/// while the crop tool's uncropped source remains available.
#[test]
fn corrected_lens_crop_keeps_every_channel_inside_after_orientation() {
    use lightcraft_geom::Orientation;
    let src = Rgb32f::filled(240, 160, [0.03, 0.2, 0.6]);
    let info = SourceInfo {
        lens: Some(EmbeddedLens {
            warp: Some(EmbeddedWarp {
                planes: [[1.0, 0.12, 0.0, 0.0, 0.0, 0.0], [1.0, 0.06, 0.0, 0.0, 0.0, 0.0], [1.0, 0.18, 0.0, 0.0, 0.0, 0.0]],
                center: Point::new(0.5, 0.5),
                radius: 0.6,
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let req = RenderRequest::fit(240, 240);
    let baseline = render(&src, &SourceInfo::default(), &DevelopSettings::default(), &req).image.get(120, 80);
    for orientation in [Orientation::Normal, Orientation::Rotate90, Orientation::Rotate180, Orientation::Rotate270] {
        let mut s = DevelopSettings { orientation, ..Default::default() };
        s.optics.lens_profile = true;
        let frame = crate::frame_for(&src, &info, &s, true);
        let warp = frame.warp.as_ref().expect("profile correction warp");
        let to_source = frame.crop.output_to_source(frame.ow, frame.oh, 1.0, 1.0);
        for corner in [Point::new(0.0, 0.0), Point::new(1.0, 0.0), Point::new(0.0, 1.0), Point::new(1.0, 1.0)] {
            for channel in 0..3 {
                let p = warp.to_source(to_source.apply(corner), channel);
                assert!(
                    p.x >= -0.001 && p.y >= -0.001 && p.x <= frame.ow + 0.001 && p.y <= frame.oh + 0.001,
                    "{orientation:?} channel {channel}: a crop corner reads outside its colour plane: {p:?}"
                );
            }
        }
        let corrected = render(&src, &info, &s, &req).image;
        assert!(corrected.data.iter().all(|p| (0..3).all(|c| p[c].abs_diff(baseline[c]) <= 1)), "{orientation:?}: an edge has a blank colour plane");
        let uncropped = crate::frame_for(&src, &info, &s, false);
        assert_eq!(uncropped.crop.rect, lightcraft_geom::CropGeometry::default().rect, "the crop tool still sees the whole source");
        s.optics.lens_profile = false;
        let off = render(&src, &info, &s, &req).image;
        let plain = render(&src, &SourceInfo::default(), &s, &req).image;
        assert_eq!(off, plain, "{orientation:?}: the resolver/profile off path remains unchanged");
    }
}

/// The new multi-window noise probe must sample the same export filter as the render.
#[test]
fn multi_window_sampling_keeps_the_requested_downscale() {
    use crate::{Downscale, PixelWindow};
    let src = Rgb32f::from_fn(600, 400, |x, y| {
        let v = 0.18 * (1.0 + 0.8 * ((x + y) as f32 * std::f32::consts::TAU / 5.0).sin());
        [v; 3]
    });
    let window = PixelWindow { x: 30, y: 20, w: 100, h: 80 };
    let mut outputs = Vec::new();
    for downscale in [Downscale::Smooth, Downscale::Sharp] {
        let req = RenderRequest { downscale, ..RenderRequest::fit(300, 200) };
        let settings = DevelopSettings::default();
        let plan = crate::plan(&src, &SourceInfo::default(), &settings, &req);
        let sampled = plan.frame.sample_windows(&src, 300, 200, &[window]);
        let expected = plan.frame.window(300, 200, window).sample(&src, window.w, window.h);
        assert_eq!(sampled[0], expected, "noise measurement and render must use {downscale:?}");
        outputs.push(sampled[0].clone());
    }
    assert_ne!(outputs[0], outputs[1], "the fixture must distinguish the filters");
}

/// A verified unshaded camera reference controls only its matching database shading in Auto.
/// The frame is shared by CPU and Metal; geometry, CA and manual amounts stay independent.
#[test]
fn reference_unshaded_only_omits_matching_automatic_database_vignette() {
    use lightcraft_develop::LensSource;
    let vignette = EmbeddedVignette { k: [0.4, 0.05, 0.0, 0.0, 0.0].into(), center: Point::new(0.5, 0.5), radius: 0.7 };
    let mut lens = EmbeddedLens { source: LensSource::Database, vignette: Some(vignette), ..Default::default() };
    let mut planes = [[0.0; 6]; 3];
    for plane in &mut planes {
        plane[0] = 1.0;
        plane[1] = -0.02;
    }
    lens.warp = Some(EmbeddedWarp { planes, center: vignette.center, radius: vignette.radius });
    let mut info = SourceInfo {
        raw: true,
        lens: Some(lens),
        camera_tone: Some(crate::tone::CameraTone::generic().unwrap().with_reference_unshaded(vignette)),
        ..Default::default()
    };
    let src = Rgb32f::from_fn(80, 60, |_, _| [0.2; 3]);
    let mut settings = DevelopSettings::default();
    settings.optics.lens_profile = true;
    settings.optics.ca_red = 20.0;
    let frame = crate::frame_for(&src, &info, &settings, true);
    let auto = frame.warp.unwrap();
    assert_eq!(auto.lens_vig, 0.0);
    assert_eq!(auto.lens_dist, 1.0);
    assert_eq!(auto.lens, Some(lens));
    assert_ne!(auto.ca, [0.0; 3]);
    let mut rotated = settings.clone();
    rotated.orientation = lightcraft_geom::Orientation::Rotate90;
    let rotated_frame = crate::frame_for(&src, &info, &rotated, true);
    assert_eq!(rotated_frame.warp.unwrap().lens_vig, 0.0, "match before user rotation reorients the coefficients");
    for strength in [0.0, 50.0, 100.0] {
        let mut explicit = settings.clone();
        lightcraft_develop::controls::set(&mut explicit, "optics.profileVignetting", strength);
        let frame = crate::frame_for(&src, &info, &explicit, true);
        assert_eq!(frame.warp.unwrap().lens_vig, strength / 100.0);
    }
    // Old edits never had a manual marker; any nondefault amount keeps its original meaning.
    settings.optics.profile_vignetting = 50.0;
    assert_eq!(crate::frame_for(&src, &info, &settings, true).warp.unwrap().lens_vig, 0.5);
    settings.optics.profile_vignetting = 100.0;
    for source in [LensSource::File, LensSource::Legacy] {
        info.lens.as_mut().unwrap().source = source;
        assert_eq!(crate::frame_for(&src, &info, &settings, true).warp.unwrap().lens_vig, 1.0);
    }
    info.lens.as_mut().unwrap().source = LensSource::Database;
    let mut different = vignette.k.coefficients();
    different[0] += 0.001;
    info.lens.as_mut().unwrap().vignette.as_mut().unwrap().k = different.into();
    assert_eq!(crate::frame_for(&src, &info, &settings, true).warp.unwrap().lens_vig, 1.0);
    // The same numbers describe a different correction in an attenuation profile.
    info.lens.as_mut().unwrap().vignette.as_mut().unwrap().k = lightcraft_develop::VignettePolynomial::Attenuation { attenuation: [0.4, 0.05, 0.0] };
    assert_eq!(crate::frame_for(&src, &info, &settings, true).warp.unwrap().lens_vig, 1.0);
    info.lens = Some(lens);
    info.raw = false;
    assert_eq!(crate::frame_for(&src, &info, &settings, true).warp.unwrap().lens_vig, 1.0);
    info.raw = true;
    info.camera_tone = crate::tone::CameraTone::generic();
    assert_eq!(crate::frame_for(&src, &info, &settings, true).warp.unwrap().lens_vig, 1.0);
}

#[test]
fn reference_unshaded_survives_smart_tone_serialization_and_old_tones_default_absent() {
    use crate::tone::CameraTone;
    let old = CameraTone::generic().unwrap();
    let old_wire = serde_json::to_value(old).unwrap();
    assert!(old_wire.get("reference_unshaded").is_none());
    assert!(serde_json::from_value::<CameraTone>(old_wire.clone()).unwrap().reference_unshaded().is_none());
    // Even older previews predate both generic luminance and chroma.
    let mut legacy = old_wire;
    legacy.as_object_mut().unwrap().remove("generic_luminance");
    legacy.as_object_mut().unwrap().remove("chroma");
    assert!(serde_json::from_value::<CameraTone>(legacy).unwrap().reference_unshaded().is_none());
    let vignette = EmbeddedVignette { k: [0.2, 0.01, 0.0, 0.0, 0.0].into(), center: Point::new(0.5, 0.5), radius: 0.6 };
    let marked = old.with_reference_unshaded(vignette);
    let read: CameraTone = serde_json::from_slice(&serde_json::to_vec(&marked).unwrap()).unwrap();
    assert_eq!(read, marked);
    assert_eq!(read.reference_unshaded(), Some(&vignette));
}

/// A ceremony aisle under a pavilion, shot from below and slightly rolled. Two thick white posts,
/// left and right, clipped by the frame's top and bottom, converge; a level hedge line; in the middle, people and
/// a dress whose edges are near-vertical but point nowhere in common; tree texture behind. Upright Vertical / Auto
/// did nothing on such a photo.
fn pavilion(w: usize, h: usize, fwd: lightcraft_geom::Homography) -> Rgb32f {
    let l = w.max(h) as f64 / 2.0;
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    // cheap deterministic noise
    let noise = |x: f64, y: f64| {
        let n = ((x * 12.9898 + y * 78.233).sin() * 43758.5453).fract().abs();
        n as f32
    };
    synth(
        w,
        h,
        move |p| {
            let q = fwd.apply(Point::new((p.x - cx) / l, (p.y - cy) / l));
            Point::new(q.x, q.y)
        },
        move |q| {
            let (x, y) = (q.x, q.y);
            // posts: thick, bright, the whole height
            for px in [-0.78, 0.8] {
                if (x - px).abs() < 0.045 {
                    return [0.95; 3];
                }
            }
            // people in the middle: tilted shapes (a dress, suits), near-vertical edges in every direction
            let people: [(f64, f64, f64, f64, f32); 6] = [
                (-0.32, 0.25, 0.09, 9.0, 0.08),
                (-0.12, 0.2, 0.13, -11.0, 0.92),
                (0.05, 0.22, 0.08, 14.0, 0.1),
                (0.22, 0.28, 0.07, -7.0, 0.85),
                (0.38, 0.3, 0.06, 18.0, 0.15),
                (-0.5, 0.33, 0.05, -16.0, 0.12),
            ];
            for (px, py, half_w, tilt, v) in people {
                let (s, c) = tilt.to_radians().sin_cos();
                let (dx, dy) = (x - px, y - py);
                let (u, t) = (dx * c - dy * s, dx * s + dy * c);
                // a body from py − 0.35 (head) to py + 0.35, wider at the bottom (a dress)
                if t.abs() < 0.35 && u.abs() < half_w * (1.0 + 0.8 * (t + 0.35)) {
                    return [v; 3];
                }
            }
            if y < -0.12 {
                // sky (bright, but not as bright as the white posts)
                [0.62 - 0.05 * y.abs() as f32; 3]
            } else if y < 0.08 {
                // trees: dark, textured
                [0.18 + 0.12 * noise((x * 90.0).floor(), (y * 90.0).floor()); 3]
            } else {
                // lawn, below a level hedge line
                [0.42 + 0.06 * noise((x * 140.0).floor(), (y * 140.0).floor()); 3]
            }
        },
    )
}

#[test]
fn upright_corrects_converging_posts_among_people() {
    let (w, h) = (900usize, 600usize);
    let shot = lightcraft_develop::Geometry { vertical: 30.0, rotate: -1.5, ..Default::default() };
    let src = pavilion(w, h, crate::transform::manual(&shot));
    let a = crate::upright::analyze_source(&src, &SourceInfo::default(), &DevelopSettings::default());
    assert!(a.vertical_vp.is_some(), "the posts give a vertical vanishing point: {:?}", a.vertical_why);
    // the middle of the bright post in a quarter of the frame, on a row (centroid of the white pixels)
    let post_x = |img: &Rgba8, y: usize, right: bool| {
        let (a, b) = if right { (img.width * 3 / 4, img.width) } else { (0, img.width / 4) };
        let (mut s, mut n) = (0.0f64, 0.0f64);
        for x in a..b {
            if img.get(x, y)[1] > 225 {
                s += x as f64;
                n += 1.0;
            }
        }
        assert!(n > 0.0, "a post is visible on row {y}");
        s / n
    };
    let lean = |img: &Rgba8, right: bool| post_x(img, img.height / 6, right) - post_x(img, img.height * 5 / 6, right);
    let raw = render(&src, &SourceInfo::default(), &DevelopSettings::default(), &RenderRequest::fit(w, h)).image;
    assert!(lean(&raw, false).abs() > 8.0 && lean(&raw, true).abs() > 8.0, "the posts lean in the photo: {} {}", lean(&raw, false), lean(&raw, true));
    for mode in [Upright::Vertical, Upright::Auto] {
        let img = upright_render(&src, mode);
        for right in [false, true] {
            assert!(
                lean(&img, right).abs() < 2.5,
                "{mode:?}: the {} post still leans {} px",
                if right { "right" } else { "left" },
                lean(&img, right)
            );
        }
    }
}

/// A ceremony under a white gazebo, shot level with a long lens but rolled 1.6°
/// (portrait). Two white posts stand up the whole frame; the deck's boards run away to the horizon (they meet
/// inside the photo); two drapes hang diagonally from the roof; a couple stands between the posts. Upright
/// Vertical said "the straight lines point in different directions" and did nothing.
fn gazebo(w: usize, h: usize, fwd: lightcraft_geom::Homography) -> Rgb32f {
    let l = w.max(h) as f64 / 2.0;
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    synth(
        w,
        h,
        move |p| fwd.apply(Point::new((p.x - cx) / l, (p.y - cy) / l)),
        move |q| {
            let (x, y) = (q.x, q.y);
            for px in [-0.47, 0.47] {
                if (x - px).abs() < 0.035 {
                    return [0.95; 3];
                }
            }
            // drapes from the roof's middle out and down, thin bright bands
            for (x0, x1) in [(-0.05, -0.3), (0.05, 0.3)] {
                let (y0, y1) = (-1.0, 0.25);
                if y > y0 && y < y1 {
                    let t = (y - y0) / (y1 - y0);
                    if (x - (x0 + (x1 - x0) * t)).abs() < 0.02 {
                        return [0.7; 3];
                    }
                }
            }
            // the couple: a dark suit and a white gown, a little tilted
            for (px, half_w, tilt, v) in [(-0.1, 0.07, 6.0f64, 0.85f32), (0.1, 0.06, -5.0, 0.08)] {
                let (s, c) = tilt.to_radians().sin_cos();
                let (dx, dy) = (x - px, y - 0.25);
                let (u, t) = (dx * c - dy * s, dx * s + dy * c);
                if t.abs() < 0.4 && u.abs() < half_w * (1.0 + 0.8 * (t + 0.4)) {
                    return [v; 3];
                }
            }
            if y > 0.3 {
                // deck boards running to a point on the horizon (inside the photo)
                let a = x.atan2(y + 0.1);
                if (a * 14.0).rem_euclid(1.0) < 0.12 {
                    return [0.15; 3];
                }
                return [0.55; 3];
            }
            // sky, a railing line
            if (y - 0.05).abs() < 0.01 { [0.3; 3] } else { [0.62; 3] }
        },
    )
}

#[test]
fn upright_vertical_follows_the_posts_not_the_deck_or_the_drapes() {
    let (w, h) = (600usize, 900usize);
    let shot = lightcraft_develop::Geometry { rotate: 1.6, ..Default::default() };
    let src = gazebo(w, h, crate::transform::manual(&shot));
    let a = crate::upright::analyze_source(&src, &SourceInfo::default(), &DevelopSettings::default());
    assert!(a.vertical_vp.is_some(), "the posts give a vertical vanishing point: {:?}", a.vertical_why);
    let post_x = |img: &Rgba8, y: usize, right: bool| {
        let (a, b) = if right { (img.width * 3 / 4, img.width) } else { (0, img.width / 4) };
        let (mut s, mut n) = (0.0f64, 0.0f64);
        for x in a..b {
            if img.get(x, y)[1] > 235 {
                s += x as f64;
                n += 1.0;
            }
        }
        assert!(n > 0.0, "a post is visible on row {y}");
        s / n
    };
    let lean = |img: &Rgba8, right: bool| post_x(img, img.height / 8, right) - post_x(img, img.height * 5 / 8, right);
    let raw = render(&src, &SourceInfo::default(), &DevelopSettings::default(), &RenderRequest::fit(w, h)).image;
    assert!(lean(&raw, false).abs() > 6.0 && lean(&raw, true).abs() > 6.0, "the posts lean: {} {}", lean(&raw, false), lean(&raw, true));
    for mode in [Upright::Vertical, Upright::Auto] {
        let img = upright_render(&src, mode);
        for right in [false, true] {
            assert!(
                lean(&img, right).abs() < 2.0,
                "{mode:?}: the {} post still leans {} px",
                if right { "right" } else { "left" },
                lean(&img, right)
            );
        }
    }
}

/// Do no harm: a gown's folds spreading to the floor point at a far point too, but they are short and there is
/// no post, wall or door among them: Upright Vertical leaves such a photo alone.
#[test]
fn upright_vertical_leaves_a_gown_without_structure_alone() {
    let (w, h) = (600usize, 900usize);
    let l = 450.0;
    let src = synth(
        w,
        h,
        |p| Point::new((p.x - 300.0) / l, (p.y - 450.0) / l),
        |q| {
            let (x, y) = (q.x, q.y);
            // the gown: from the waist (y = −0.1) to the floor (y = 0.9), widening
            if y > -0.1 && y < 0.9 && x.abs() < 0.08 + 0.45 * (y + 0.1) {
                // folds: soft, wavy dark lines that all aim at a point far below (y = 3)
                let a = x.atan2(3.0 - y) + 0.012 * (y * 23.0).sin();
                let band = (a * 40.0).rem_euclid(1.0) < 0.15;
                let piece = ((y * 9.0).floor() as i64 + (a * 40.0).floor() as i64).rem_euclid(3) == 0;
                return if band && piece { [0.55; 3] } else { [0.92; 3] };
            }
            // a plain, soft background
            [0.35 + 0.05 * (x as f32); 3]
        },
    );
    let a = crate::upright::analyze_source(&src, &SourceInfo::default(), &DevelopSettings::default());
    assert!(a.vertical_vp.is_none(), "folds are not structure: {:?}", a.vertical_vp);
    assert!(crate::upright::shortfall(Upright::Vertical, &a).is_some(), "and it says why");
}

/// Auto's note follows what Auto did: a tilted horizon it won't fix (over 5°) and a vertical correction too steep
/// to make both say why, while a level horizon it accepts says nothing.
#[test]
fn upright_auto_says_why_whenever_it_leaves_the_photo_alone() {
    use crate::upright::{Analysis, Reject, Segment, shortfall, solve};
    use lightcraft_develop::Upright;
    use lightcraft_geom::Homography;
    let line = |deg: f64, y: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        Segment { a: Point::new(-0.4 * c, y - 0.4 * s), b: Point::new(0.4 * c, y + 0.4 * s) }
    };
    // a level horizon: Auto accepts a zero-degree correction, so it has nothing to explain
    let level = Analysis { horizontal: vec![line(0.0, -0.2), line(0.0, 0.2)], ..Analysis::default() };
    assert_eq!(shortfall(Upright::Auto, &level), None);
    // a horizon 10° off: Auto leaves it alone, and says so
    let tilted = Analysis { horizontal: vec![line(10.0, -0.2), line(10.0, 0.2)], ..Analysis::default() };
    assert_eq!(solve(Upright::Auto, &tilted), Homography::IDENTITY);
    assert_eq!(shortfall(Upright::Auto, &tilted), Some(Reject::TooTilted.message()), "too tilted, not too few lines");
    assert_ne!(solve(Upright::Level, &tilted), Homography::IDENTITY, "Level still fixes it");
    // lines meeting just below the photo: too steep for Auto, which says so; Vertical still corrects them
    let steep = Analysis { vertical_vp: Some([0.0, 0.3, 1.0]), ..Analysis::default() };
    assert_eq!(solve(Upright::Auto, &steep), Homography::IDENTITY);
    assert_eq!(shortfall(Upright::Auto, &steep), Some(Reject::TooSteep.message()));
    assert_ne!(solve(Upright::Vertical, &steep), Homography::IDENTITY);
    // Level with no lines at all says there are too few, not that they disagree
    assert_eq!(shortfall(Upright::Level, &Analysis::default()), Some(Reject::TooFew.message()));
}

/// A mode that falls back to a lesser correction says which one it applied, and "no correction" is kept for no
/// correction at all (CodeRabbit on #2966).
#[test]
fn upright_note_names_the_fallback_it_applied() {
    use crate::upright::{Analysis, Segment, fallback, shortfall, solve};
    use lightcraft_develop::Upright;
    use lightcraft_geom::Homography;
    let line = |deg: f64, y: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        Segment { a: Point::new(-0.4 * c, y - 0.4 * s), b: Point::new(0.4 * c, y + 0.4 * s) }
    };
    // no verticals, a tilted horizon: Vertical and Full both level it, and say so
    let tilted = Analysis { horizontal: vec![line(4.0, -0.2), line(4.0, 0.2)], ..Analysis::default() };
    for m in [Upright::Vertical, Upright::Full] {
        assert!(shortfall(m, &tilted).is_some());
        assert_ne!(solve(m, &tilted), Homography::IDENTITY);
        assert_eq!(fallback(m, &tilted), Some("Levelled the photo instead"), "{m:?}");
    }
    // a vertical vanishing point but no horizontal one: Full straightens the verticals
    let vertical = Analysis { vertical_vp: Some([0.0, 3.0, 1.0]), ..Analysis::default() };
    assert!(shortfall(Upright::Full, &vertical).is_some());
    assert_ne!(solve(Upright::Full, &vertical), Homography::IDENTITY);
    assert_eq!(fallback(Upright::Full, &vertical), Some("Straightened the vertical lines instead"));
    assert_eq!(fallback(Upright::Vertical, &vertical), None, "Vertical did what it says");
    // verticals already along the image's y axis: Full stores no correction, so it names no fallback
    let straight = Analysis { vertical_vp: Some([0.0, 1.0, 0.0]), ..Analysis::default() };
    assert!(shortfall(Upright::Full, &straight).is_some());
    assert_eq!(solve(Upright::Full, &straight), Homography::IDENTITY);
    assert_eq!(fallback(Upright::Full, &straight), None);
    // nothing at all to go by: no fallback, the note says there was no correction
    for m in [Upright::Vertical, Upright::Full, Upright::Level] {
        assert_eq!(fallback(m, &Analysis::default()), None);
        assert_eq!(solve(m, &Analysis::default()), Homography::IDENTITY);
    }
}

/// The Guided hint says what to draw: Full needs two guides of each family (Guided uses only the guides drawn, and
/// one of a kind only levels), Vertical two vertical ones, and Level a single line.
#[test]
fn upright_hint_asks_for_the_lines_guided_needs() {
    use crate::upright::{Analysis, Segment, guided_hint};
    use lightcraft_develop::Upright;
    let none = Analysis::default();
    assert_eq!(guided_hint(Upright::Full, &none), "two lines along what should be vertical and two along what should be horizontal");
    assert_eq!(guided_hint(Upright::Vertical, &none), "two lines along what should be vertical");
    assert_eq!(guided_hint(Upright::Level, &none), "a line along what should be level or upright");
    // Auto with no usable lines: either kind of guide can help
    assert_eq!(guided_hint(Upright::Auto, &none), "two lines along what should be vertical, or one line along what should be level");
    // Auto stopped by a horizon over 5°: one level line fixes it (solve_guided_levels_one_guide_of_each_family_only)
    let line = |deg: f64, y: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        Segment { a: Point::new(-0.4 * c, y - 0.4 * s), b: Point::new(0.4 * c, y + 0.4 * s) }
    };
    let tilted = Analysis { horizontal: vec![line(10.0, -0.2), line(10.0, 0.2)], ..Analysis::default() };
    assert_eq!(guided_hint(Upright::Auto, &tilted), "one line along what should be level");
    // the same tilt found from vertical lines only (posts 10° off, no horizon): one upright line, as
    // one vertical guide levels too (CodeRabbit, #2966)
    let leaning = Analysis { vertical: vec![line(100.0, -0.2), line(100.0, 0.2)], ..Analysis::default() };
    assert_eq!(guided_hint(Upright::Auto, &leaning), "one line along what should be upright");
    // Auto stopped by converging posts too steep for it: a level line can't straighten them (CodeRabbit, #2966)
    let steep = Analysis { vertical_vp: Some([0.0, 0.3, 1.0]), ..Analysis::default() };
    assert_eq!(guided_hint(Upright::Auto, &steep), "two lines along what should be vertical");
}

/// What the hints promise is what Guided does: one vertical and one horizontal guide only level (the horizontal one
/// becomes level, the vertical one keeps its lean, so Full's hint asks for two of each), and the single level line
/// Auto's hint offers fixes the horizon Auto leaves alone for being more than 5° off.
#[test]
fn solve_guided_levels_one_guide_of_each_family_only() {
    use crate::upright::{Analysis, Reject, Segment, shortfall, solve_guided};
    use lightcraft_develop::Upright;
    let vertical = Segment { a: Point::new(0.1, -0.5), b: Point::new(0.19, 0.5) };
    let horizontal = Segment { a: Point::new(-0.5, 0.1), b: Point::new(0.5, 0.12) };
    let h = solve_guided(&[vertical, horizontal]);
    let (p, q) = (h.apply(horizontal.a), h.apply(horizontal.b));
    assert!((p.y - q.y).abs() < 1e-9, "the horizontal guide is levelled: {p:?} {q:?}");
    let (p, q) = (h.apply(vertical.a), h.apply(vertical.b));
    assert!((p.x - q.x).abs() > 0.03, "the vertical guide keeps its lean (no full correction): {p:?} {q:?}");
    // a horizon 10° off: too tilted for Auto, levelled by the one line its hint asks for
    let (s, c) = 10f64.to_radians().sin_cos();
    let horizon = Segment { a: Point::new(-0.4 * c, -0.4 * s), b: Point::new(0.4 * c, 0.4 * s) };
    let tilted = Analysis {
        horizontal: vec![horizon, Segment { a: Point::new(horizon.a.x, 0.2 + horizon.a.y), b: Point::new(horizon.b.x, 0.2 + horizon.b.y) }],
        ..Analysis::default()
    };
    assert_eq!(shortfall(Upright::Auto, &tilted), Some(Reject::TooTilted.message()));
    let h = solve_guided(&[horizon]);
    let (p, q) = (h.apply(horizon.a), h.apply(horizon.b));
    assert!((p.y - q.y).abs() < 1e-9, "one level guide fixes it: {p:?} {q:?}");
}

/// Convert Negative converts the photo and leaves the blank canvas of a warp as it is: the canvas
/// of a converted render is the canvas of the same render without the conversion.
#[test]
fn a_converted_negative_keeps_the_blank_canvas() {
    let src = Rgb32f::from_fn(300, 200, |x, y| [0.45 + 0.0005 * x as f32, 0.3 + 0.0005 * y as f32, 0.15]);
    let mut s = DevelopSettings::default();
    s.geometry.vertical = -60.0;
    s.geometry.rotate = 4.0;
    let req = RenderRequest::fit(300, 300);
    let plain = render(&src, &SourceInfo::default(), &s, &req).image;
    s.negative.enabled = true;
    let converted = render(&src, &SourceInfo::default(), &s, &req).image;
    let blank =
        crate::render(&Rgb32f::filled(4, 4, crate::geometry::BLANK), &SourceInfo::default(), &DevelopSettings::default(), &RenderRequest::fit(4, 4))
            .image
            .get(1, 1);
    let canvas: Vec<usize> = (0..plain.len()).filter(|&i| (0..3).all(|c| (plain.data[i][c] as i32 - blank[c] as i32).abs() <= 1)).collect();
    assert!(canvas.len() as f64 / plain.len() as f64 > 0.03, "the keystone leaves blank corners");
    for &i in &canvas {
        assert!((0..3).all(|c| (converted.data[i][c] as i32 - blank[c] as i32).abs() <= 1), "canvas pixel {i}: {:?}", converted.data[i]);
    }
    let changed = (0..plain.len()).filter(|i| !canvas.contains(i)).filter(|&i| plain.data[i] != converted.data[i]).count();
    assert!(changed > plain.len() / 2, "the photo itself is converted");
}
