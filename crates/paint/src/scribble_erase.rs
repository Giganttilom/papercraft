//! Scribble-to-erase gesture detection and page target matching.

use std::sync::Arc;

use papercraft_doc::{GeometricShape, InkStroke, PenKind, StrokeId, StrokeSample};
use papercraft_geom::{Point, Rect, Vec2, distance_to_segment, rdp_indices};

const MAX_INPUT_SAMPLES: usize = 4096;
const MAX_SIMPLIFIED_VERTICES: usize = 256;
const CHUNK_LEN: usize = 8;

/// Targets on a notebook page matched by a scribble-to-erase gesture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScribbleErasePlan {
    pub stroke_ids: Vec<StrokeId>,
    pub shape_indices: Vec<usize>,
}

impl ScribbleErasePlan {
    /// Returns `true` when at least one stroke or geometric shape will be erased.
    #[must_use]
    pub fn has_targets(&self) -> bool {
        !self.stroke_ids.is_empty() || !self.shape_indices.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScribbleTier {
    CompactBackAndForth,
    TightCoil,
    SawtoothCrossOut,
}

#[derive(Clone, Copy, Debug)]
struct SweepLeg {
    end: Point,
    dir: Vec2,
    simp_start: usize,
    simp_end: usize,
}

#[derive(Clone, Debug)]
struct ScribbleAnalysis {
    tier: ScribbleTier,
    pts: Vec<Point>,
    simp: Vec<Point>,
    hull: Vec<Point>,
    legs: Vec<SweepLeg>,
    bbox: Rect,
    major_axis: Vec2,
    minor_axis: Vec2,
    major_min: f64,
    major_max: f64,
    minor_min: f64,
    minor_max: f64,
}

struct TargetHitStats {
    leg_hit: Vec<bool>,
    straddled_leg_hit: Vec<bool>,
    crossing_leg_hit: Vec<bool>,
    true_crossings: usize,
    hit_major: ProjectionRange,
    hit_minor: ProjectionRange,
}

impl TargetHitStats {
    fn new(leg_count: usize) -> Self {
        Self {
            leg_hit: vec![false; leg_count],
            straddled_leg_hit: vec![false; leg_count],
            crossing_leg_hit: vec![false; leg_count],
            true_crossings: 0,
            hit_major: ProjectionRange::default(),
            hit_minor: ProjectionRange::default(),
        }
    }
}

struct StrokeCoverage {
    target_len: f64,
    covered_fraction: f64,
    hull_major_coverage: f64,
    covered_major: ProjectionRange,
    covered_minor: ProjectionRange,
}

/// Evaluates `raw_samples` drawn with `pen_kind`/`pen_size` at `zoom`, returning all
/// covered or cross-scrubbed strokes and multi-hit geometric shapes when the stroke is a scribble-to-erase gesture.
#[must_use]
pub fn evaluate_scribble_erase(
    raw_samples: &[StrokeSample],
    pen_kind: PenKind,
    pen_size: f32,
    zoom: f32,
    strokes: &[Arc<InkStroke>],
    shapes: &[Arc<GeometricShape>],
) -> Option<ScribbleErasePlan> {
    if pen_kind == PenKind::Highlighter
        || (shapes.is_empty() && strokes.iter().all(|s| s.pen.kind == PenKind::Highlighter))
    {
        return None;
    }

    let zoom_scale = if zoom.is_finite() {
        f64::from(zoom.clamp(0.25, 6.0))
    } else {
        1.0
    };
    let safe_pen = if pen_size.is_finite() {
        f64::from(pen_size.clamp(0.5, 64.0))
    } else {
        2.2
    };

    let analysis = analyze_scribble(raw_samples, zoom_scale)?;
    let scribble_pad = (safe_pen * 0.5 + (0.7 / zoom_scale).clamp(0.3, 1.4)).clamp(0.9, 16.0);
    let hit_bounds = analysis.bbox.inflated(scribble_pad + 32.0);
    let scribble_chunks = build_segment_chunks(&analysis.pts);

    let mut stroke_ids = Vec::new();
    let mut leg_hit = vec![false; analysis.legs.len()];
    let mut hit_major = ProjectionRange::default();
    let mut hit_minor = ProjectionRange::default();
    let mut has_enclosed_dot = false;

    for stroke in strokes {
        if stroke.pen.kind == PenKind::Highlighter || !stroke.bounds.intersects(hit_bounds) {
            continue;
        }
        let target_pts = stroke_page_points(stroke);
        if target_pts.is_empty() {
            continue;
        }
        let stroke_r = f64::from(stroke.pen.size * 0.5).max(0.5);
        let hit_r = scribble_pad + stroke_r;
        let hit =
            polylines_within_distance(&analysis.pts, &scribble_chunks, &target_pts, false, hit_r);
        if !hit {
            continue;
        }

        let mut stats = TargetHitStats::new(analysis.legs.len());
        record_target_leg_hits(&analysis, &target_pts, false, hit_r, zoom_scale, &mut stats);
        let coverage = measure_polyline_coverage(
            &[(target_pts.as_slice(), false)],
            &analysis,
            hit_r,
            zoom_scale,
        );
        let (qualifies, merge_covered_span, is_dot) =
            stroke_qualifies_for_erase(&analysis, &target_pts, &stats, &coverage, zoom_scale);
        if !qualifies {
            continue;
        }

        stroke_ids.push(stroke.id);
        for (dst, &src) in leg_hit.iter_mut().zip(stats.leg_hit.iter()) {
            *dst |= src;
        }
        hit_major.merge(stats.hit_major);
        hit_minor.merge(stats.hit_minor);
        if merge_covered_span {
            hit_major.merge(coverage.covered_major);
            hit_minor.merge(coverage.covered_minor);
        }
        has_enclosed_dot |= is_dot;
    }

    let cross_margin = (1.5 / zoom_scale).clamp(0.5, 2.5);
    let mut shape_indices = Vec::new();
    for (idx, shape) in shapes.iter().enumerate() {
        let clean = shape.sanitized();
        let shape_r = f64::from(clean.width * 0.5).max(0.5);
        let hit_r = scribble_pad + shape_r;
        let segments = clean.path_segments();
        let mut shape_seg_hits = 0usize;
        let mut shape_stats = TargetHitStats::new(analysis.legs.len());

        for (poly, closed) in &segments {
            if poly.is_empty() {
                continue;
            }
            let poly_bounds = Rect::from_point_iter(poly.iter().copied()).inflated(hit_r);
            if !poly_bounds.intersects(analysis.bbox.inflated(scribble_pad)) {
                continue;
            }
            shape_seg_hits = shape_seg_hits.saturating_add(count_simp_segment_hits(
                &analysis.simp,
                poly,
                *closed,
                hit_r,
            ));
            record_target_leg_hits(
                &analysis,
                poly,
                *closed,
                hit_r,
                zoom_scale,
                &mut shape_stats,
            );
        }

        let shape_hit_legs = shape_stats.leg_hit.iter().filter(|&&h| h).count();
        let shape_straddled_legs = shape_stats.straddled_leg_hit.iter().filter(|&&h| h).count();
        let shape_has_opposing_legs = has_opposing_hit_legs(&analysis.legs, &shape_stats.leg_hit);
        let shape_touches_core = hit_touches_core(
            shape_stats.hit_major,
            analysis.major_min,
            analysis.major_max,
        );
        let shape_straddles_minor = hit_bounds_straddle_minor(
            shape_stats.hit_minor,
            analysis.minor_min,
            analysis.minor_max,
            zoom_scale,
        );
        let shape_crosses_minor = shape_stats.hit_minor.bounds.is_some_and(|(m_min, m_max)| {
            m_max >= analysis.minor_min + cross_margin && m_min <= analysis.minor_max - cross_margin
        });

        let seg_refs: Vec<(&[Point], bool)> =
            segments.iter().map(|(p, c)| (p.as_slice(), *c)).collect();
        let shape_coverage = measure_polyline_coverage(&seg_refs, &analysis, hit_r, zoom_scale);

        // Require bilateral normal straddling (or majority convex-hull coverage for small shapes)
        // along with opposing/straddling core sweeps so inner hatching never deletes an enclosing box.
        if shape_seg_hits >= 2
            && shape_hit_legs >= 2
            && shape_touches_core
            && shape_crosses_minor
            && (shape_has_opposing_legs || shape_straddles_minor)
            && (shape_straddled_legs >= 2 || shape_coverage.covered_fraction >= 0.50)
        {
            shape_indices.push(idx);
            for (dst, &src) in leg_hit.iter_mut().zip(shape_stats.leg_hit.iter()) {
                *dst |= src;
            }
            hit_major.merge(shape_stats.hit_major);
            hit_minor.merge(shape_stats.hit_minor);
        }
    }

    if stroke_ids.is_empty() && shape_indices.is_empty() {
        return None;
    }

    let (Some((raw_h_min, raw_h_max)), Some(_)) = (hit_major.bounds, hit_minor.bounds) else {
        return None;
    };
    let h_min = raw_h_min.clamp(analysis.major_min, analysis.major_max);
    let h_max = raw_h_max.clamp(analysis.major_min, analysis.major_max);
    let major_span = (analysis.major_max - analysis.major_min).max(1e-6);
    let touches_core = hit_touches_core(hit_major, analysis.major_min, analysis.major_max);
    let major_coverage = ((h_max - h_min).max(0.0) / major_span).clamp(0.0, 1.0);

    let total_legs = analysis.legs.len().max(1);
    let hit_leg_count = leg_hit.iter().filter(|&&h| h).count();
    let has_opposing = has_opposing_hit_legs(&analysis.legs, &leg_hit);
    let straddles_minor = hit_bounds_straddle_minor(
        hit_minor,
        analysis.minor_min,
        analysis.minor_max,
        zoom_scale,
    );

    let passes = match analysis.tier {
        ScribbleTier::CompactBackAndForth => {
            touches_core
                && ((hit_leg_count >= 2 && has_opposing)
                    || (hit_leg_count >= 1
                        && straddles_minor
                        && (major_coverage >= 0.50 || has_enclosed_dot)))
        }
        ScribbleTier::TightCoil => touches_core && hit_leg_count >= 3 && has_opposing,
        ScribbleTier::SawtoothCrossOut => {
            touches_core
                && hit_leg_count >= 4
                && hit_leg_count * 2 >= total_legs
                && has_opposing
                && straddles_minor
        }
    };
    if !passes {
        return None;
    }

    Some(ScribbleErasePlan {
        stroke_ids,
        shape_indices,
    })
}

fn analyze_scribble(raw_samples: &[StrokeSample], zoom_scale: f64) -> Option<ScribbleAnalysis> {
    let min_step = (1.0 / zoom_scale).clamp(0.35, 2.0);
    let timed_pts = filter_finite_points(raw_samples, min_step);
    if timed_pts.len() < 4 {
        return None;
    }
    let pts: Vec<Point> = timed_pts.iter().map(|(p, _)| *p).collect();

    let bbox = Rect::from_point_iter(pts.iter().copied());
    let diag = bbox.w.hypot(bbox.h);
    let total_len = polyline_length(&pts);
    let min_diag = (18.0 / zoom_scale).clamp(6.0, 26.0);
    let min_len = (58.0 / zoom_scale).clamp(18.0, 82.0);
    if !diag.is_finite() || !total_len.is_finite() || diag < min_diag || total_len < min_len {
        return None;
    }

    let rdp_eps = (2.0 / zoom_scale).min(diag * 0.12).clamp(0.5, 3.5);
    let kept = rdp_indices(&pts, rdp_eps);
    let mut simp: Vec<Point> = kept
        .into_iter()
        .filter_map(|i| pts.get(i).copied())
        .collect();
    if simp.len() > MAX_SIMPLIFIED_VERTICES {
        simp = stride_sample_points(&simp, MAX_SIMPLIFIED_VERTICES);
    }
    if simp.len() < 4 {
        return None;
    }

    let min_leg = (4.5 / zoom_scale).min(diag * 0.22).clamp(1.2, 6.0);
    let legs = extract_legs(&simp, min_leg);
    let (leg_reversals, strong_reversals, min_turn_dot, has_alternating_turns) =
        measure_leg_reversals(&legs);

    let (axis_u, axis_v) = principal_axes(&simp);
    let (u_min, u_max) = project_range(&simp, axis_u);
    let (v_min, v_max) = project_range(&simp, axis_v);
    let u_span = (u_max - u_min).max(0.0);
    let v_span = (v_max - v_min).max(0.0);
    let (major_axis, major_min, major_max, minor_axis, minor_min, minor_max) = if u_span >= v_span {
        (axis_u, u_min, u_max, axis_v, v_min, v_max)
    } else {
        (axis_v, v_min, v_max, axis_u, u_min, u_max)
    };
    let major_span = (major_max - major_min).max(0.0);
    let minor_span = (minor_max - minor_min).max(0.0);

    let base_amp = (5.0 / zoom_scale).min(diag * 0.25).clamp(1.5, 8.0);
    let major_amp = base_amp
        .max(major_span * 0.42)
        .min(major_span * 0.52)
        .max(1.5);
    let minor_amp = base_amp
        .max(minor_span * 0.48)
        .min(minor_span * 0.60)
        .max(1.5);
    let major_revs = count_axis_reversals(&simp, major_axis, major_amp);
    let minor_revs = count_axis_reversals(&simp, minor_axis, minor_amp);

    let self_intersections = count_self_intersections(&simp);
    let ratio = total_len / diag;

    // Compact erase scribbles are open sweeps. A path that returns to its origin is much more
    // likely to be a closed symbol or shape (for example, a figure-eight) than a cross-out.
    // Closed multi-loop scribbles can still qualify through the independent TightCoil tier.
    let is_thin_linear_scrub =
        minor_span < (10.0 / zoom_scale).max(major_span * 0.14) && min_turn_dot <= -0.95;
    let closes_loop = !is_thin_linear_scrub
        && pts.first().zip(pts.last()).is_some_and(|(first, last)| {
            first.distance(*last) <= (diag * 0.10).max(3.0 / zoom_scale)
        });
    let vertical_letter_zigzag = is_monotonic_vertical_letter_zigzag(
        &simp,
        &legs,
        major_axis,
        major_span,
        minor_span,
        self_intersections,
        leg_reversals,
        minor_revs,
    );
    let compact_back_and_forth = !closes_loop
        && !vertical_letter_zigzag
        && leg_reversals >= 3
        && (strong_reversals >= 3 || (strong_reversals >= 2 && leg_reversals >= 4))
        && major_revs >= 3
        && ratio >= 3.10
        && (has_alternating_turns || min_turn_dot <= -0.90)
        && (self_intersections >= 1
            || leg_reversals >= 4
            || (ratio >= 3.25 && min_turn_dot <= -0.82)
            || (ratio >= 3.10 && min_turn_dot <= -0.94));

    let tight_coil = self_intersections >= 3
        && ratio >= 4.8
        && major_revs >= 4
        && minor_revs >= 4
        && simp.len() >= 10;

    let sawtooth_cross_out = minor_revs >= 5
        && leg_reversals >= 5
        && strong_reversals >= 4
        && ratio >= 1.75
        && has_alternating_turns
        && has_alternating_sharp_simp_turns(&simp, min_leg * 0.5);

    let tier = if compact_back_and_forth {
        ScribbleTier::CompactBackAndForth
    } else if tight_coil {
        ScribbleTier::TightCoil
    } else if sawtooth_cross_out {
        ScribbleTier::SawtoothCrossOut
    } else {
        return None;
    };

    let eff_revs = leg_reversals.max(major_revs).max(minor_revs).max(1);
    if !is_fast_scribble(&timed_pts, total_len, zoom_scale, eff_revs) {
        return None;
    }

    let hull = convex_hull(&simp);
    Some(ScribbleAnalysis {
        tier,
        pts,
        simp,
        hull,
        legs,
        bbox,
        major_axis,
        minor_axis,
        major_min,
        major_max,
        minor_min,
        minor_max,
    })
}

fn is_fast_scribble(
    timed_pts: &[(Point, f64)],
    total_len: f64,
    zoom_scale: f64,
    reversal_count: usize,
) -> bool {
    let (Some(&(_, first_t)), Some(&(_, last_t))) = (timed_pts.first(), timed_pts.last()) else {
        return false;
    };
    if !first_t.is_finite() || !last_t.is_finite() {
        return false;
    }
    let duration_ms = last_t - first_t;
    // Samples without multi-frame timestamps (synthetic command inputs / 1-frame bursts) bypass timing.
    if duration_ms <= 20.0 {
        return true;
    }
    if duration_ms > 2200.0 {
        return false;
    }
    let ms_per_rev = duration_ms / reversal_count.max(1) as f64;
    if ms_per_rev > 240.0 {
        return false;
    }
    let screen_speed_px_s = (total_len * zoom_scale) / (duration_ms / 1000.0);
    if !screen_speed_px_s.is_finite() || screen_speed_px_s < 160.0 {
        return false;
    }
    for w in timed_pts.windows(2) {
        let dt = w[1].1 - w[0].1;
        if dt.is_finite() && dt > 320.0 {
            return false;
        }
    }
    true
}

/// Ensures a sawtooth cross-out has sharp direction reversals in both turn directions
/// directly in the simplified polyline, rejecting cursive arches (`m`, `n`, `u`, `minimum`)
/// whose rounded tops produce positive-dot transitions merged only at leg extraction.
fn has_alternating_sharp_simp_turns(simp: &[Point], min_seg_len: f64) -> bool {
    let mut dirs: Vec<Vec2> = Vec::with_capacity(simp.len());
    for w in simp.windows(2) {
        let v = Vec2::from_points(w[0], w[1]);
        if v.len() >= min_seg_len
            && let Some(dir) = v.normalized()
        {
            dirs.push(dir);
        }
    }
    let mut pos_sharp = 0usize;
    let mut neg_sharp = 0usize;
    for w in dirs.windows(2) {
        let dot = w[0].dot(w[1]);
        if dot.is_finite() && dot <= -0.15 {
            let cross = w[0].x * w[1].y - w[0].y * w[1].x;
            if cross > 1e-4 {
                pos_sharp += 1;
            } else if cross < -1e-4 {
                neg_sharp += 1;
            }
        }
    }
    pos_sharp >= 2 && neg_sharp >= 2
}

/// Rejects narrow print/cursive zigzag or looped letters (e.g., `m`, `w`, `M`, `W`, `ll`, `ee`)
/// whose vertical strokes progress monotonically across X rather than scrubbing back over themselves.
#[allow(clippy::too_many_arguments)]
fn is_monotonic_vertical_letter_zigzag(
    simp: &[Point],
    legs: &[SweepLeg],
    major_axis: Vec2,
    major_span: f64,
    minor_span: f64,
    self_intersections: usize,
    leg_reversals: usize,
    minor_revs: usize,
) -> bool {
    if self_intersections > 2
        || leg_reversals > 4
        || minor_revs >= 4
        || major_axis.y.abs() < 0.85
        || major_span / minor_span.max(1e-6) >= 1.85
        || legs.len() < 3
    {
        return false;
    }
    let mut mid_xs = Vec::with_capacity(legs.len());
    for leg in legs {
        let Some(start) = simp.get(leg.simp_start) else {
            return false;
        };
        let mx = 0.5 * (start.x + leg.end.x);
        if !mx.is_finite() {
            return false;
        }
        mid_xs.push(mx);
    }
    let tol = minor_span * 0.12;
    let inc = mid_xs.windows(2).all(|w| w[1] - w[0] >= -tol);
    let dec = mid_xs.windows(2).all(|w| w[1] - w[0] <= tol);
    if !(inc || dec) {
        return false;
    }
    let Some((&first_x, &last_x)) = mid_xs.first().zip(mid_xs.last()) else {
        return false;
    };
    (last_x - first_x).abs() >= minor_span * 0.50
}

fn filter_finite_points(samples: &[StrokeSample], min_step: f64) -> Vec<(Point, f64)> {
    let mut finite: Vec<(Point, f64)> = Vec::with_capacity(samples.len().min(MAX_INPUT_SAMPLES));
    let push_if_valid = |s: &StrokeSample, dst: &mut Vec<(Point, f64)>| {
        if s.x.is_finite() && s.y.is_finite() && s.x.abs() <= 1e6 && s.y.abs() <= 1e6 {
            let t = if s.time_ms.is_finite() && s.time_ms >= 0.0 {
                s.time_ms
            } else {
                0.0
            };
            dst.push((Point::new(s.x, s.y), t));
        }
    };
    if samples.len() <= MAX_INPUT_SAMPLES {
        for s in samples {
            push_if_valid(s, &mut finite);
        }
    } else {
        let last_idx = samples.len() - 1;
        for step in 0..MAX_INPUT_SAMPLES {
            let idx = (step * last_idx) / (MAX_INPUT_SAMPLES - 1);
            if let Some(s) = samples.get(idx) {
                push_if_valid(s, &mut finite);
            }
        }
    }

    let mut out: Vec<(Point, f64)> = Vec::with_capacity(finite.len());
    for (idx, &(p, t)) in finite.iter().enumerate() {
        let is_last = idx + 1 == finite.len();
        let threshold = if is_last { min_step * 0.25 } else { min_step };
        let is_single = out.len() == 1;
        match out.last_mut() {
            None => out.push((p, t)),
            Some((prev_p, prev_t)) => {
                if prev_p.distance(p) >= threshold {
                    out.push((p, t));
                } else if is_single && t > *prev_t {
                    // Advance initial timestamp while the stylus rests stationary before scribbling.
                    *prev_t = t;
                }
            }
        }
    }
    out
}

fn stride_sample_points(pts: &[Point], max_len: usize) -> Vec<Point> {
    if pts.len() <= max_len || max_len < 2 {
        return pts.to_vec();
    }
    let last_idx = pts.len() - 1;
    (0..max_len)
        .map(|step| pts[(step * last_idx) / (max_len - 1)])
        .collect()
}

fn polyline_length(pts: &[Point]) -> f64 {
    pts.windows(2).map(|w| w[0].distance(w[1])).sum()
}

fn extract_legs(simp: &[Point], min_leg: f64) -> Vec<SweepLeg> {
    let mut legs = Vec::new();
    let Some(&first) = simp.first() else {
        return legs;
    };

    let mut pass_start = first;
    let mut pass_start_idx = 0usize;
    let mut pass_far = first;
    let mut pass_far_idx = 0usize;
    let mut pass_dir: Option<Vec2> = None;
    let mut far_along = 0.0_f64;

    for (idx, &p) in simp.iter().enumerate().skip(1) {
        if let Some(dir) = pass_dir {
            let v = Vec2::from_points(pass_start, p);
            let along = v.dot(dir);
            if along > far_along {
                far_along = along;
                pass_far = p;
                pass_far_idx = idx;
            } else {
                let back_vec = Vec2::from_points(pass_far, p);
                let back_dist = back_vec.len();
                let back_along = -back_vec.dot(dir);
                let turns_back = back_along >= min_leg
                    || (back_dist >= min_leg * 1.25
                        && back_vec.normalized().is_some_and(|nd| nd.dot(dir) <= -0.15));
                if turns_back {
                    push_leg(
                        &mut legs,
                        pass_start,
                        pass_far,
                        pass_start_idx,
                        pass_far_idx,
                        simp.len(),
                        min_leg * 0.6,
                    );
                    pass_start = pass_far;
                    pass_start_idx = pass_far_idx;
                    pass_dir = Vec2::from_points(pass_start, p).normalized();
                    pass_far = p;
                    pass_far_idx = idx;
                    far_along = pass_start.distance(p);
                }
            }
        } else {
            let v = Vec2::from_points(pass_start, p);
            if v.len() >= min_leg
                && let Some(dir) = v.normalized()
            {
                pass_dir = Some(dir);
                pass_far = p;
                pass_far_idx = idx;
                far_along = v.len();
            }
        }
    }

    if pass_dir.is_some() {
        push_leg(
            &mut legs,
            pass_start,
            pass_far,
            pass_start_idx,
            pass_far_idx,
            simp.len(),
            min_leg * 0.6,
        );
    }
    if let Some(&last) = simp.last() {
        let last_idx = simp.len().saturating_sub(1);
        let (tail_start, tail_start_idx) = legs
            .last()
            .map_or((pass_start, pass_start_idx), |l| (l.end, l.simp_end));
        push_leg(
            &mut legs,
            tail_start,
            last,
            tail_start_idx,
            last_idx,
            simp.len(),
            min_leg * 0.6,
        );
    }

    legs
}

fn push_leg(
    legs: &mut Vec<SweepLeg>,
    start: Point,
    end: Point,
    simp_start: usize,
    simp_end: usize,
    simp_len: usize,
    min_len: f64,
) {
    if simp_end <= simp_start || simp_end >= simp_len {
        return;
    }
    let v = Vec2::from_points(start, end);
    let len = v.len();
    if len >= min_len
        && let Some(dir) = v.normalized()
    {
        legs.push(SweepLeg {
            end,
            dir,
            simp_start,
            simp_end,
        });
    }
}

fn measure_leg_reversals(legs: &[SweepLeg]) -> (usize, usize, f64, bool) {
    let mut reversals = 0usize;
    let mut strong = 0usize;
    let mut min_dot = 1.0_f64;
    let mut saw_pos_cross = false;
    let mut saw_neg_cross = false;
    for w in legs.windows(2) {
        let dot = w[0].dir.dot(w[1].dir);
        if dot.is_finite() {
            min_dot = min_dot.min(dot);
            if dot <= -0.20 {
                reversals += 1;
                let cross = w[0].dir.x * w[1].dir.y - w[0].dir.y * w[1].dir.x;
                if cross > 1e-4 {
                    saw_pos_cross = true;
                } else if cross < -1e-4 {
                    saw_neg_cross = true;
                }
            }
            if dot <= -0.45 {
                strong += 1;
            }
        }
    }
    (reversals, strong, min_dot, saw_pos_cross && saw_neg_cross)
}

fn principal_axes(pts: &[Point]) -> (Vec2, Vec2) {
    if pts.is_empty() {
        return (Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0));
    }
    let inv_n = 1.0 / pts.len() as f64;
    let mut mx = 0.0_f64;
    let mut my = 0.0_f64;
    for p in pts {
        mx += p.x * inv_n;
        my += p.y * inv_n;
    }
    let mut cxx = 0.0_f64;
    let mut cxy = 0.0_f64;
    let mut cyy = 0.0_f64;
    for p in pts {
        let dx = p.x - mx;
        let dy = p.y - my;
        cxx += dx * dx;
        cxy += dx * dy;
        cyy += dy * dy;
    }
    let theta = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
    let (sin_t, cos_t) = if theta.is_finite() {
        theta.sin_cos()
    } else {
        (0.0, 1.0)
    };
    let u = Vec2::new(cos_t, sin_t);
    (u, u.perp())
}

fn project_range(pts: &[Point], axis: Vec2) -> (f64, f64) {
    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;
    let mut any = false;
    for &p in pts {
        let val = p.x * axis.x + p.y * axis.y;
        if val.is_finite() {
            min_p = min_p.min(val);
            max_p = max_p.max(val);
            any = true;
        }
    }
    if any { (min_p, max_p) } else { (0.0, 0.0) }
}

#[derive(Clone, Copy, Debug, Default)]
struct ProjectionRange {
    bounds: Option<(f64, f64)>,
}

impl ProjectionRange {
    fn extend_point(&mut self, p: Point, axis: Vec2) {
        let proj = p.x * axis.x + p.y * axis.y;
        if !proj.is_finite() {
            return;
        }
        self.bounds = Some(match self.bounds {
            None => (proj, proj),
            Some((lo, hi)) => (lo.min(proj), hi.max(proj)),
        });
    }

    fn extend_segment(&mut self, a: Point, b: Point, axis: Vec2) {
        self.extend_point(a, axis);
        self.extend_point(b, axis);
    }

    fn merge(&mut self, other: Self) {
        if let Some((o_lo, o_hi)) = other.bounds {
            self.bounds = Some(match self.bounds {
                None => (o_lo, o_hi),
                Some((lo, hi)) => (lo.min(o_lo), hi.max(o_hi)),
            });
        }
    }
}

fn convex_hull(pts: &[Point]) -> Vec<Point> {
    let mut sorted: Vec<Point> = pts.iter().copied().filter(|p| p.is_finite()).collect();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
    let mut unique: Vec<Point> = Vec::with_capacity(sorted.len());
    for p in sorted {
        if unique.last().is_none_or(|prev| prev.distance(p) > 1e-6) {
            unique.push(p);
        }
    }
    if unique.len() < 3 {
        return unique;
    }

    let mut lower: Vec<Point> = Vec::with_capacity(unique.len());
    for &p in &unique {
        while lower.len() >= 2 && cross2(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }

    let mut upper: Vec<Point> = Vec::with_capacity(unique.len());
    for &p in unique.iter().rev() {
        while upper.len() >= 2 && cross2(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }

    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn hull_inset_distance(p: Point, hull: &[Point]) -> f64 {
    if hull.len() < 3 || !p.is_finite() {
        return f64::NEG_INFINITY;
    }
    let mut min_dist = f64::INFINITY;
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let len = a.distance(b);
        if !len.is_finite() || len <= 1e-9 {
            continue;
        }
        let d = cross2(a, b, p) / len;
        if !d.is_finite() {
            return f64::NEG_INFINITY;
        }
        min_dist = min_dist.min(d);
    }
    if min_dist.is_finite() {
        min_dist
    } else {
        f64::NEG_INFINITY
    }
}

fn point_to_polyline_distance(p: Point, pts: &[Point]) -> f64 {
    if pts.is_empty() {
        return f64::INFINITY;
    }
    if pts.len() == 1 {
        return p.distance(pts[0]);
    }
    let mut best = f64::INFINITY;
    for w in pts.windows(2) {
        let (d, _) = distance_to_segment(p, w[0], w[1]);
        best = best.min(d);
    }
    best
}

fn segment_contact_range(
    a: Point,
    b: Point,
    q0: Point,
    q1: Point,
    hit_r: f64,
) -> Option<(Point, Point, bool)> {
    let intersected = segments_intersect(a, b, q0, q1);
    if !intersected && segment_to_segment_distance(a, b, q0, q1) > hit_r {
        return None;
    }

    let dx = q1.x - q0.x;
    let dy = q1.y - q0.y;
    let l2 = dx * dx + dy * dy;
    if !l2.is_finite() || l2 <= 1e-12 {
        return Some((q0, q0, intersected));
    }

    let mut t_lo = f64::INFINITY;
    let mut t_hi = f64::NEG_INFINITY;
    let mut record_t = |t: f64| {
        if t.is_finite() {
            let clamped = t.clamp(0.0, 1.0);
            t_lo = t_lo.min(clamped);
            t_hi = t_hi.max(clamped);
        }
    };

    if intersected {
        let rx = b.x - a.x;
        let ry = b.y - a.y;
        let denom = rx * dy - ry * dx;
        if denom.abs() > 1e-9 {
            let qpx = q0.x - a.x;
            let qpy = q0.y - a.y;
            let u = (qpx * ry - qpy * rx) / denom;
            record_t(u);
        } else {
            let ta = ((a.x - q0.x) * dx + (a.y - q0.y) * dy) / l2;
            let tb = ((b.x - q0.x) * dx + (b.y - q0.y) * dy) / l2;
            record_t(ta);
            record_t(tb);
        }
    }

    let (dq0, _) = distance_to_segment(q0, a, b);
    if dq0 <= hit_r {
        record_t(0.0);
    }
    let (dq1, _) = distance_to_segment(q1, a, b);
    if dq1 <= hit_r {
        record_t(1.0);
    }
    let (da, ta) = distance_to_segment(a, q0, q1);
    if da <= hit_r {
        record_t(ta);
    }
    let (db, tb) = distance_to_segment(b, q0, q1);
    if db <= hit_r {
        record_t(tb);
    }

    if !(t_lo.is_finite() && t_hi.is_finite()) {
        let candidates = [(dq0, 0.0), (dq1, 1.0), (da, ta), (db, tb)];
        if let Some(&(_, best_t)) = candidates
            .iter()
            .filter(|(d, _)| d.is_finite())
            .min_by(|x, y| x.0.total_cmp(&y.0))
        {
            let clamped = best_t.clamp(0.0, 1.0);
            t_lo = clamped;
            t_hi = clamped;
        } else {
            return Some((q0, q0, intersected));
        }
    }

    Some((q0.lerp(q1, t_lo), q0.lerp(q1, t_hi), intersected))
}

fn signed_normal_extents(pts: &[Point], q0: Point, q1: Point) -> Option<(f64, f64)> {
    if q0.distance(q1) < 1e-4 {
        return None;
    }
    let n_dir = Vec2::from_points(q0, q1).normalized()?.perp();
    let mut min_d = 0.0_f64;
    let mut max_d = 0.0_f64;
    let mut any = false;
    for &p in pts {
        let d = (p.x - q0.x) * n_dir.x + (p.y - q0.y) * n_dir.y;
        if d.is_finite() {
            if !any {
                min_d = d;
                max_d = d;
                any = true;
            } else {
                min_d = min_d.min(d);
                max_d = max_d.max(d);
            }
        }
    }
    if !any {
        return None;
    }
    Some(((-min_d).max(0.0), max_d.max(0.0)))
}

fn scribble_straddles_segment_normal(
    simp: &[Point],
    q0: Point,
    q1: Point,
    zoom_scale: f64,
) -> bool {
    let Some((neg_ext, pos_ext)) = signed_normal_extents(simp, q0, q1) else {
        return false;
    };
    let normal_span = neg_ext + pos_ext;
    if normal_span <= 1e-6 {
        return false;
    }
    let min_side = (1.5 / zoom_scale).clamp(0.5, 2.5).min(normal_span * 0.35);
    let thresh = (normal_span * 0.20).max(min_side);
    neg_ext >= thresh && pos_ext >= thresh
}

fn leg_crosses_segment_normal(leg_pts: &[Point], q0: Point, q1: Point, zoom_scale: f64) -> bool {
    let Some((neg_ext, pos_ext)) = signed_normal_extents(leg_pts, q0, q1) else {
        return false;
    };
    let leg_thresh = (1.5 / zoom_scale).clamp(0.5, 2.5);
    neg_ext >= leg_thresh && pos_ext >= leg_thresh
}

fn record_leg_segment_contact(
    analysis: &ScribbleAnalysis,
    (leg_idx, leg_pts): (usize, &[Point]),
    (q0, q1): (Point, Point),
    hit_r: f64,
    zoom_scale: f64,
    stats: &mut TargetHitStats,
) -> bool {
    let seg_box = Rect::from_points(q0, q1).inflated(hit_r);
    let mut hit = false;
    let mut crossed = false;
    for w in leg_pts.windows(2) {
        let a = w[0];
        let b = w[1];
        if !Rect::from_points(a, b).intersects(seg_box) {
            continue;
        }
        if let Some((c0, c1, is_crossing)) = segment_contact_range(a, b, q0, q1, hit_r) {
            hit = true;
            crossed |= is_crossing;
            stats.hit_major.extend_segment(c0, c1, analysis.major_axis);
            stats.hit_minor.extend_segment(c0, c1, analysis.minor_axis);
        }
    }
    if hit {
        if crossed {
            stats.true_crossings = stats.true_crossings.saturating_add(1);
        }
        if scribble_straddles_segment_normal(&analysis.simp, q0, q1, zoom_scale)
            && let Some(slot) = stats.straddled_leg_hit.get_mut(leg_idx)
        {
            *slot = true;
        }
        if leg_crosses_segment_normal(leg_pts, q0, q1, zoom_scale)
            && let Some(slot) = stats.crossing_leg_hit.get_mut(leg_idx)
        {
            *slot = true;
        }
    }
    hit
}

fn record_target_leg_hits(
    analysis: &ScribbleAnalysis,
    target_pts: &[Point],
    closed: bool,
    hit_r: f64,
    zoom_scale: f64,
    stats: &mut TargetHitStats,
) {
    if target_pts.is_empty() || analysis.legs.is_empty() {
        return;
    }
    let target_box = Rect::from_point_iter(target_pts.iter().copied()).inflated(hit_r);
    if !target_box.intersects(analysis.bbox) {
        return;
    }

    for (leg_idx, leg) in analysis.legs.iter().enumerate() {
        let Some(leg_pts) = analysis.simp.get(leg.simp_start..=leg.simp_end) else {
            continue;
        };
        if leg_pts.len() < 2 {
            continue;
        }
        let leg_box = Rect::from_point_iter(leg_pts.iter().copied()).inflated(hit_r);
        if !leg_box.intersects(target_box) {
            continue;
        }
        let mut any_hit = false;
        if target_pts.len() == 1 {
            let p = target_pts[0];
            if leg_pts
                .windows(2)
                .any(|w| distance_to_segment(p, w[0], w[1]).0 <= hit_r)
            {
                any_hit = true;
                stats.hit_major.extend_point(p, analysis.major_axis);
                stats.hit_minor.extend_point(p, analysis.minor_axis);
            }
        } else {
            for w in target_pts.windows(2) {
                if record_leg_segment_contact(
                    analysis,
                    (leg_idx, leg_pts),
                    (w[0], w[1]),
                    hit_r,
                    zoom_scale,
                    stats,
                ) {
                    any_hit = true;
                }
            }
            if closed
                && let (Some(&first), Some(&last)) = (target_pts.first(), target_pts.last())
                && record_leg_segment_contact(
                    analysis,
                    (leg_idx, leg_pts),
                    (last, first),
                    hit_r,
                    zoom_scale,
                    stats,
                )
            {
                any_hit = true;
            }
        }
        if any_hit && let Some(slot) = stats.leg_hit.get_mut(leg_idx) {
            *slot = true;
        }
    }
}

fn measure_polyline_coverage(
    segments: &[(&[Point], bool)],
    analysis: &ScribbleAnalysis,
    hit_r: f64,
    zoom_scale: f64,
) -> StrokeCoverage {
    const MAX_COVERAGE_SAMPLES: usize = 1024;
    let mut target_len = 0.0_f64;
    for &(poly, closed) in segments {
        target_len += polyline_length(poly);
        if closed
            && poly.len() >= 2
            && let (Some(&f), Some(&l)) = (poly.first(), poly.last())
        {
            let d = l.distance(f);
            if d.is_finite() {
                target_len += d;
            }
        }
    }
    if !target_len.is_finite() || target_len <= 1e-6 {
        return StrokeCoverage {
            target_len: 0.0,
            covered_fraction: 0.0,
            hull_major_coverage: 0.0,
            covered_major: ProjectionRange::default(),
            covered_minor: ProjectionRange::default(),
        };
    }

    let step_len = (4.0 / zoom_scale).clamp(1.0, 8.0);
    let eff_step = step_len.max(target_len / MAX_COVERAGE_SAMPLES as f64);
    let minor_span = (analysis.minor_max - analysis.minor_min).max(0.0);
    let major_span = (analysis.major_max - analysis.major_min).max(0.0);
    let use_hull = analysis.hull.len() >= 3 && minor_span >= 4.0 / zoom_scale;
    let hull_eps = (minor_span * 0.08).clamp(0.25, 2.5 / zoom_scale);
    let core_major_lo = analysis.major_min + major_span * 0.05;
    let core_major_hi = analysis.major_max - major_span * 0.05;
    let check_bounds = analysis.bbox.inflated(hit_r);

    let mut covered_len = 0.0_f64;
    let mut covered_major = ProjectionRange::default();
    let mut covered_minor = ProjectionRange::default();
    let mut used_samples = 0usize;

    let mut sample_segment = |p0: Point, p1: Point| {
        if used_samples >= MAX_COVERAGE_SAMPLES
            || !Rect::from_points(p0, p1).intersects(check_bounds)
        {
            return;
        }
        let seg_len = p0.distance(p1);
        if !seg_len.is_finite() || seg_len <= 1e-9 {
            return;
        }
        let remaining = MAX_COVERAGE_SAMPLES - used_samples;
        let subs = ((seg_len / eff_step).ceil() as usize).clamp(1, remaining);
        used_samples = used_samples.saturating_add(subs);
        let sub_len = seg_len / subs as f64;
        for k in 0..subs {
            let t_mid = (k as f64 + 0.5) / subs as f64;
            let mid = p0.lerp(p1, t_mid);
            let covered = if use_hull {
                hull_inset_distance(mid, &analysis.hull) >= hull_eps
            } else {
                let proj_major = mid.x * analysis.major_axis.x + mid.y * analysis.major_axis.y;
                proj_major >= core_major_lo
                    && proj_major <= core_major_hi
                    && point_to_polyline_distance(mid, &analysis.pts) <= hit_r
            };
            if covered {
                covered_len += sub_len;
                covered_major.extend_point(mid, analysis.major_axis);
                covered_minor.extend_point(mid, analysis.minor_axis);
            }
        }
    };

    for &(poly, closed) in segments {
        for w in poly.windows(2) {
            sample_segment(w[0], w[1]);
        }
        if closed
            && poly.len() >= 2
            && let (Some(&first), Some(&last)) = (poly.first(), poly.last())
        {
            sample_segment(last, first);
        }
    }

    let covered_fraction = (covered_len / target_len).clamp(0.0, 1.0);
    let hull_major_coverage = covered_major.bounds.map_or(0.0, |(lo, hi)| {
        let clamped_lo = lo.clamp(analysis.major_min, analysis.major_max);
        let clamped_hi = hi.clamp(analysis.major_min, analysis.major_max);
        ((clamped_hi - clamped_lo).max(0.0) / major_span.max(1e-6)).clamp(0.0, 1.0)
    });

    StrokeCoverage {
        target_len,
        covered_fraction,
        hull_major_coverage,
        covered_major,
        covered_minor,
    }
}

fn stroke_qualifies_for_erase(
    analysis: &ScribbleAnalysis,
    target_pts: &[Point],
    stats: &TargetHitStats,
    coverage: &StrokeCoverage,
    zoom_scale: f64,
) -> (bool, bool, bool) {
    let s_hit_legs = stats.leg_hit.iter().filter(|&&h| h).count();
    let s_has_opposing = has_opposing_hit_legs(&analysis.legs, &stats.leg_hit);
    let s_straddled_legs = stats.straddled_leg_hit.iter().filter(|&&h| h).count();
    let s_crossing_opposing = has_opposing_hit_legs(&analysis.legs, &stats.crossing_leg_hit);
    let s_touches_core = hit_touches_core(stats.hit_major, analysis.major_min, analysis.major_max);
    let covered_touches_core = hit_touches_core(
        coverage.covered_major,
        analysis.major_min,
        analysis.major_max,
    );
    let covered_straddles_minor = hit_bounds_straddle_minor(
        coverage.covered_minor,
        analysis.minor_min,
        analysis.minor_max,
        zoom_scale,
    );

    let dot_len_thresh = (4.0 / zoom_scale).clamp(1.5, 6.0);
    if coverage.target_len < dot_len_thresh {
        let mid = if target_pts.len() == 1 {
            target_pts[0]
        } else {
            let mut sx = 0.0_f64;
            let mut sy = 0.0_f64;
            let inv_n = 1.0 / target_pts.len().max(1) as f64;
            for p in target_pts {
                sx += p.x * inv_n;
                sy += p.y * inv_n;
            }
            Point::new(sx, sy)
        };
        let minor_span = (analysis.minor_max - analysis.minor_min).max(0.0);
        let major_span = (analysis.major_max - analysis.major_min).max(0.0);
        let dot_inset = (minor_span * 0.14).clamp(0.5, 4.0 / zoom_scale);
        let mid_major = mid.x * analysis.major_axis.x + mid.y * analysis.major_axis.y;
        let in_major_interior = mid_major >= analysis.major_min + major_span * 0.10
            && mid_major <= analysis.major_max - major_span * 0.10;
        let enclosed = analysis.hull.len() >= 3
            && minor_span >= 4.0 / zoom_scale
            && hull_inset_distance(mid, &analysis.hull) >= dot_inset
            && in_major_interior;
        let multi_hit = s_hit_legs >= 2 && s_has_opposing && s_touches_core;
        return (enclosed || multi_hit, false, enclosed);
    }

    // Path A: Target stroke is substantially covered inside the scribble's footprint.
    let path_a_full = s_hit_legs >= 1
        && coverage.covered_fraction >= 0.50
        && (s_touches_core
            || covered_touches_core
            || covered_straddles_minor
            || (s_hit_legs >= 2 && s_has_opposing));
    let path_a_partial = s_hit_legs >= 2
        && s_has_opposing
        && coverage.covered_fraction >= 0.35
        && (s_touches_core || covered_touches_core);
    if path_a_full || path_a_partial {
        return (true, path_a_full, false);
    }

    // Path B1: Deliberate back-and-forth cross-scrubbing across a longer stroke.
    let s_crossing_legs = stats.crossing_leg_hit.iter().filter(|&&h| h).count();
    let sawtooth_ok = analysis.tier != ScribbleTier::SawtoothCrossOut
        || (s_crossing_opposing && s_crossing_legs >= 3 && s_crossing_legs * 2 >= s_hit_legs);
    if s_hit_legs >= 2
        && s_has_opposing
        && s_touches_core
        && stats.true_crossings >= 1
        && s_straddled_legs >= 2
        && sawtooth_ok
    {
        return (true, false, false);
    }

    // Path B2: Parallel back-and-forth scrubbing along a longer stroke (e.g., crossing out a long horizontal stroke).
    let minor_span = (analysis.minor_max - analysis.minor_min).max(0.0);
    if analysis.tier == ScribbleTier::CompactBackAndForth
        && s_touches_core
        && coverage.hull_major_coverage >= 0.55
        && ((s_straddled_legs >= 1 && stats.true_crossings >= 1)
            || (minor_span < 4.0 / zoom_scale && s_hit_legs >= 3 && s_has_opposing))
    {
        return (true, true, false);
    }

    (false, false, false)
}

fn has_opposing_hit_legs(legs: &[SweepLeg], leg_hit: &[bool]) -> bool {
    for (i, (&hit_i, leg_i)) in leg_hit.iter().zip(legs.iter()).enumerate() {
        if !hit_i {
            continue;
        }
        for (&hit_j, leg_j) in leg_hit.iter().zip(legs.iter()).skip(i + 1) {
            if hit_j && leg_i.dir.dot(leg_j.dir) <= -0.25 {
                return true;
            }
        }
    }
    false
}

fn hit_touches_core(hit_major: ProjectionRange, major_min: f64, major_max: f64) -> bool {
    let Some((raw_h_min, raw_h_max)) = hit_major.bounds else {
        return false;
    };
    let h_min = raw_h_min.clamp(major_min, major_max);
    let h_max = raw_h_max.clamp(major_min, major_max);
    let major_span = (major_max - major_min).max(1e-6);
    let core_lo = major_min + major_span * 0.15;
    let core_hi = major_max - major_span * 0.15;
    h_max >= core_lo && h_min <= core_hi
}

fn hit_bounds_straddle_minor(
    hit_minor: ProjectionRange,
    minor_min: f64,
    minor_max: f64,
    zoom_scale: f64,
) -> bool {
    let Some((m_min, m_max)) = hit_minor.bounds else {
        return false;
    };
    let minor_span = (minor_max - minor_min).max(1e-6);
    let hit_minor_mid = 0.5 * (m_min + m_max);
    let straddle_margin = (3.0 / zoom_scale).clamp(1.0, 5.0).max(minor_span * 0.15);
    (hit_minor_mid - minor_min) >= straddle_margin && (minor_max - hit_minor_mid) >= straddle_margin
}

fn count_axis_reversals(pts: &[Point], axis: Vec2, amp_thresh: f64) -> usize {
    let Some(&first) = pts.first() else {
        return 0;
    };
    let mut dir = 0i8;
    let first_proj = first.x * axis.x + first.y * axis.y;
    let mut min_v = first_proj;
    let mut max_v = first_proj;
    let mut extreme = first_proj;
    let mut reversals = 0usize;

    for &p in pts.iter().skip(1) {
        let val = p.x * axis.x + p.y * axis.y;
        if !val.is_finite() {
            continue;
        }
        match dir {
            0 => {
                min_v = min_v.min(val);
                max_v = max_v.max(val);
                if val - min_v >= amp_thresh {
                    dir = 1;
                    extreme = val;
                } else if max_v - val >= amp_thresh {
                    dir = -1;
                    extreme = val;
                }
            }
            1 => {
                if val > extreme {
                    extreme = val;
                } else if extreme - val >= amp_thresh {
                    reversals += 1;
                    dir = -1;
                    extreme = val;
                }
            }
            _ => {
                if val < extreme {
                    extreme = val;
                } else if val - extreme >= amp_thresh {
                    reversals += 1;
                    dir = 1;
                    extreme = val;
                }
            }
        }
    }
    reversals
}

fn cross2(a: Point, b: Point, c: Point) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn on_segment_bbox(a: Point, b: Point, p: Point) -> bool {
    p.x >= a.x.min(b.x) - 1e-6
        && p.x <= a.x.max(b.x) + 1e-6
        && p.y >= a.y.min(b.y) - 1e-6
        && p.y <= a.y.max(b.y) + 1e-6
}

fn segments_intersect(a: Point, b: Point, c: Point, d: Point) -> bool {
    let ab_min_x = a.x.min(b.x);
    let ab_max_x = a.x.max(b.x);
    let cd_min_x = c.x.min(d.x);
    let cd_max_x = c.x.max(d.x);
    if ab_max_x < cd_min_x || cd_max_x < ab_min_x {
        return false;
    }
    let ab_min_y = a.y.min(b.y);
    let ab_max_y = a.y.max(b.y);
    let cd_min_y = c.y.min(d.y);
    let cd_max_y = c.y.max(d.y);
    if ab_max_y < cd_min_y || cd_max_y < ab_min_y {
        return false;
    }

    let d1 = cross2(c, d, a);
    let d2 = cross2(c, d, b);
    let d3 = cross2(a, b, c);
    let d4 = cross2(a, b, d);

    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }

    (d1.abs() <= 1e-6 && on_segment_bbox(c, d, a))
        || (d2.abs() <= 1e-6 && on_segment_bbox(c, d, b))
        || (d3.abs() <= 1e-6 && on_segment_bbox(a, b, c))
        || (d4.abs() <= 1e-6 && on_segment_bbox(a, b, d))
}

fn count_self_intersections(simp: &[Point]) -> usize {
    if simp.len() < 4 {
        return 0;
    }
    let seg_count = simp.len() - 1;
    let mut hits = 0usize;
    for i in 0..seg_count {
        let a = simp[i];
        let b = simp[i + 1];
        for j in (i + 2)..seg_count {
            if i == 0 && j + 1 == seg_count {
                continue;
            }
            if segments_intersect(a, b, simp[j], simp[j + 1]) {
                hits += 1;
                if hits >= 16 {
                    return hits;
                }
            }
        }
    }
    hits
}

fn segment_to_segment_distance(a: Point, b: Point, c: Point, d: Point) -> f64 {
    if segments_intersect(a, b, c, d) {
        return 0.0;
    }
    let (d1, _) = distance_to_segment(a, c, d);
    let (d2, _) = distance_to_segment(b, c, d);
    let (d3, _) = distance_to_segment(c, a, b);
    let (d4, _) = distance_to_segment(d, a, b);
    d1.min(d2).min(d3).min(d4)
}

#[derive(Clone, Copy, Debug)]
struct SegmentChunk {
    start_seg: usize,
    end_seg: usize,
    bounds: Rect,
}

fn build_segment_chunks(pts: &[Point]) -> Vec<SegmentChunk> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let seg_count = pts.len() - 1;
    let mut chunks = Vec::with_capacity(seg_count.div_ceil(CHUNK_LEN));
    let mut s = 0usize;
    while s < seg_count {
        let e = (s + CHUNK_LEN).min(seg_count);
        let bounds = Rect::from_point_iter(pts[s..=e].iter().copied());
        chunks.push(SegmentChunk {
            start_seg: s,
            end_seg: e,
            bounds,
        });
        s = e;
    }
    chunks
}

fn stroke_page_points(stroke: &InkStroke) -> Vec<Point> {
    let src = if !stroke.smoothed_points.is_empty() {
        stroke.smoothed_points.as_slice()
    } else {
        stroke.raw_points.as_slice()
    };
    src.iter()
        .map(|s| s.point())
        .filter(|p| p.is_finite())
        .collect()
}

fn polylines_within_distance(
    a_pts: &[Point],
    a_chunks: &[SegmentChunk],
    b_pts: &[Point],
    b_closed: bool,
    hit_r: f64,
) -> bool {
    if a_pts.is_empty() || b_pts.is_empty() {
        return false;
    }
    if a_pts.len() == 1 && b_pts.len() == 1 {
        return a_pts[0].distance(b_pts[0]) <= hit_r;
    }
    if b_pts.len() == 1 {
        let p = b_pts[0];
        return a_pts
            .windows(2)
            .any(|w| distance_to_segment(p, w[0], w[1]).0 <= hit_r);
    }
    if a_pts.len() == 1 {
        let p = a_pts[0];
        if b_pts
            .windows(2)
            .any(|w| distance_to_segment(p, w[0], w[1]).0 <= hit_r)
        {
            return true;
        }
        return b_closed
            && b_pts
                .first()
                .zip(b_pts.last())
                .is_some_and(|(&f, &l)| distance_to_segment(p, l, f).0 <= hit_r);
    }

    let b_chunks = build_segment_chunks(b_pts);
    for ac in a_chunks {
        let a_box = ac.bounds.inflated(hit_r);
        for bc in &b_chunks {
            if !a_box.intersects(bc.bounds) {
                continue;
            }
            for i in ac.start_seg..ac.end_seg {
                let a0 = a_pts[i];
                let a1 = a_pts[i + 1];
                let seg_box = Rect::from_points(a0, a1).inflated(hit_r);
                if !seg_box.intersects(bc.bounds) {
                    continue;
                }
                for j in bc.start_seg..bc.end_seg {
                    if segment_to_segment_distance(a0, a1, b_pts[j], b_pts[j + 1]) <= hit_r {
                        return true;
                    }
                }
            }
        }
    }

    if b_closed && let (Some(&first), Some(&last)) = (b_pts.first(), b_pts.last()) {
        let close_box = Rect::from_points(last, first).inflated(hit_r);
        for ac in a_chunks {
            if !ac.bounds.intersects(close_box) {
                continue;
            }
            for i in ac.start_seg..ac.end_seg {
                if segment_to_segment_distance(a_pts[i], a_pts[i + 1], last, first) <= hit_r {
                    return true;
                }
            }
        }
    }

    false
}

fn segment_hits_polyline(
    a: Point,
    b: Point,
    target_pts: &[Point],
    closed: bool,
    hit_r: f64,
) -> bool {
    if target_pts.is_empty() {
        return false;
    }
    if target_pts.len() == 1 {
        return distance_to_segment(target_pts[0], a, b).0 <= hit_r;
    }
    let seg_box = Rect::from_points(a, b).inflated(hit_r);
    let target_box = Rect::from_point_iter(target_pts.iter().copied());
    if !seg_box.intersects(target_box) {
        return false;
    }
    if target_pts
        .windows(2)
        .any(|w| segment_to_segment_distance(a, b, w[0], w[1]) <= hit_r)
    {
        return true;
    }
    closed
        && target_pts
            .first()
            .zip(target_pts.last())
            .is_some_and(|(&f, &l)| segment_to_segment_distance(a, b, l, f) <= hit_r)
}

fn count_simp_segment_hits(
    simp: &[Point],
    target_pts: &[Point],
    closed: bool,
    hit_r: f64,
) -> usize {
    simp.windows(2)
        .filter(|w| segment_hits_polyline(w[0], w[1], target_pts, closed, hit_r))
        .count()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use papercraft_color::Color;
    use papercraft_doc::{PenSettings, ShapeKind};

    fn make_stroke(id: u64, kind: PenKind, pts: &[(f64, f64)]) -> Arc<InkStroke> {
        let mut pen = PenSettings::for_kind(kind);
        pen.size = if kind == PenKind::Highlighter {
            16.0
        } else {
            2.5
        };
        let samples: Vec<StrokeSample> = pts
            .iter()
            .map(|&(x, y)| StrokeSample::from_xy_pressure(x, y, 0.7))
            .collect();
        Arc::new(InkStroke::new(StrokeId(id), pen, samples.clone(), samples))
    }

    fn samples_from_xy(pts: &[(f64, f64)]) -> Vec<StrokeSample> {
        pts.iter()
            .map(|&(x, y)| StrokeSample::from_xy_pressure(x, y, 0.7))
            .collect()
    }

    #[test]
    fn closed_figure_eight_over_ink_is_not_compact_erase_scribble() {
        let target = make_stroke(1, PenKind::BallPen, &[(160.0, 260.0), (360.0, 260.0)]);
        let figure_eight: Vec<StrokeSample> = (0..=72)
            .map(|i| {
                let a = i as f64 / 72.0 * std::f64::consts::TAU;
                StrokeSample::from_xy_pressure(
                    260.0 + 70.0 * (2.0 * a).sin(),
                    260.0 + 55.0 * a.cos(),
                    0.7,
                )
            })
            .collect();

        assert!(
            evaluate_scribble_erase(
                &figure_eight,
                PenKind::FountainPen,
                2.2,
                1.0,
                &[target],
                &[],
            )
            .is_none(),
            "a closed self-crossing shape must remain ink instead of erasing intersected strokes"
        );
    }

    #[test]
    fn horizontal_and_diagonal_scribbles_erase_touched_strokes_only() {
        let target = make_stroke(1, PenKind::BallPen, &[(100.0, 120.0), (190.0, 120.0)]);
        let nearby = make_stroke(2, PenKind::BallPen, &[(100.0, 165.0), (190.0, 165.0)]);
        let strokes = vec![target, nearby];

        let scribble = samples_from_xy(&[
            (105.0, 112.0),
            (185.0, 115.0),
            (108.0, 121.0),
            (182.0, 125.0),
            (110.0, 129.0),
        ]);
        let plan = evaluate_scribble_erase(&scribble, PenKind::BallPen, 2.2, 1.0, &strokes, &[])
            .expect("horizontal back-and-forth scribble should trigger erase");
        assert_eq!(plan.stroke_ids, vec![StrokeId(1)]);
        assert!(plan.shape_indices.is_empty());
    }

    #[test]
    fn sawtooth_cross_out_erases_wide_word_strokes() {
        let strokes = vec![
            make_stroke(1, PenKind::FountainPen, &[(100.0, 200.0), (130.0, 200.0)]),
            make_stroke(2, PenKind::FountainPen, &[(140.0, 200.0), (170.0, 200.0)]),
            make_stroke(3, PenKind::FountainPen, &[(180.0, 200.0), (220.0, 200.0)]),
        ];
        let sawtooth = samples_from_xy(&[
            (95.0, 218.0),
            (115.0, 182.0),
            (135.0, 218.0),
            (155.0, 182.0),
            (175.0, 218.0),
            (195.0, 182.0),
            (215.0, 218.0),
            (230.0, 182.0),
        ]);
        let plan =
            evaluate_scribble_erase(&sawtooth, PenKind::FountainPen, 2.2, 1.0, &strokes, &[])
                .expect("sawtooth cross-out across word strokes should erase");
        assert_eq!(plan.stroke_ids, vec![StrokeId(1), StrokeId(2), StrokeId(3)]);
    }

    #[test]
    fn normal_handwriting_letters_and_single_strikethrough_never_erase() {
        let hl = make_stroke(1, PenKind::Highlighter, &[(80.0, 200.0), (300.0, 200.0)]);
        let ink = make_stroke(2, PenKind::BallPen, &[(100.0, 200.0), (180.0, 200.0)]);
        let strokes = vec![hl, ink];

        // Single strikethrough across ink
        let strikethrough = samples_from_xy(&[(90.0, 200.0), (140.0, 200.0), (190.0, 200.0)]);
        assert!(
            evaluate_scribble_erase(&strikethrough, PenKind::BallPen, 2.2, 1.0, &strokes, &[])
                .is_none(),
            "single strikethrough must not erase"
        );

        // Letter 'W' written across a highlighter stroke
        let letter_w = samples_from_xy(&[
            (100.0, 188.0),
            (110.0, 212.0),
            (120.0, 188.0),
            (130.0, 212.0),
            (140.0, 188.0),
        ]);
        assert!(
            evaluate_scribble_erase(&letter_w, PenKind::BallPen, 2.2, 1.0, &strokes[..1], &[])
                .is_none(),
            "writing letter W over a highlighter must not erase it"
        );

        // Circle 'O' drawn over existing ink
        let circle: Vec<(f64, f64)> = (0..=24)
            .map(|i| {
                let ang = (i as f64 / 24.0) * std::f64::consts::TAU;
                (140.0 + 35.0 * ang.cos(), 200.0 + 35.0 * ang.sin())
            })
            .collect();
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&circle),
                PenKind::BallPen,
                2.2,
                1.0,
                &strokes,
                &[]
            )
            .is_none(),
            "circling a word must not erase it"
        );
    }

    #[test]
    fn highlighter_pen_never_triggers_scribble_to_erase() {
        let ink = make_stroke(1, PenKind::BallPen, &[(100.0, 120.0), (190.0, 120.0)]);
        let scribble = samples_from_xy(&[
            (105.0, 112.0),
            (185.0, 115.0),
            (108.0, 121.0),
            (182.0, 125.0),
            (110.0, 129.0),
        ]);
        assert!(
            evaluate_scribble_erase(&scribble, PenKind::Highlighter, 14.0, 1.0, &[ink], &[])
                .is_none()
        );
    }

    #[test]
    fn container_box_shape_survives_inner_scribble_while_direct_border_scribble_erases_shape() {
        let outer_box = Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 50.0,
            y1: 50.0,
            x2: 350.0,
            y2: 260.0,
            color: Color::BLACK,
            width: 2.5,
            ..GeometricShape::default()
        });
        let inner_word = make_stroke(1, PenKind::BallPen, &[(130.0, 150.0), (210.0, 150.0)]);

        // Scribble inside box over inner word -> deletes inner word only, keeps outer box intact.
        let inner_scribble = samples_from_xy(&[
            (125.0, 142.0),
            (215.0, 145.0),
            (128.0, 152.0),
            (212.0, 156.0),
            (130.0, 160.0),
        ]);
        let inner_plan = evaluate_scribble_erase(
            &inner_scribble,
            PenKind::BallPen,
            2.2,
            1.0,
            &[inner_word],
            std::slice::from_ref(&outer_box),
        )
        .expect("inner word should be erased");
        assert_eq!(inner_plan.stroke_ids, vec![StrokeId(1)]);
        assert!(inner_plan.shape_indices.is_empty());

        // Scribble directly back-and-forth across the box border -> erases the box shape.
        let border_scribble = samples_from_xy(&[
            (160.0, 35.0),
            (180.0, 68.0),
            (158.0, 38.0),
            (182.0, 66.0),
            (162.0, 40.0),
        ]);
        let border_plan = evaluate_scribble_erase(
            &border_scribble,
            PenKind::BallPen,
            2.2,
            1.0,
            &[],
            &[outer_box],
        )
        .expect("scribbling directly across a shape border should erase it");
        assert_eq!(border_plan.shape_indices, vec![0]);
    }

    #[test]
    fn handles_rounded_uturn_scribbles_and_hostile_nan_inputs() {
        let target = make_stroke(1, PenKind::Pencil, &[(100.0, 100.0), (160.0, 100.0)]);
        // Rounded U-turn scribble
        let uturn = samples_from_xy(&[
            (95.0, 92.0),
            (165.0, 92.0),
            (169.0, 95.0),
            (169.0, 99.0),
            (165.0, 101.0),
            (95.0, 101.0),
            (91.0, 104.0),
            (91.0, 108.0),
            (95.0, 110.0),
            (165.0, 110.0),
            (169.0, 113.0),
            (165.0, 118.0),
            (95.0, 118.0),
        ]);
        let plan = evaluate_scribble_erase(
            &uturn,
            PenKind::Pencil,
            1.8,
            1.0,
            std::slice::from_ref(&target),
            &[],
        )
        .expect("rounded U-turn scribble should still detect reversals");
        assert_eq!(plan.stroke_ids, vec![StrokeId(1)]);

        // Hostile NaN/Inf inputs never panic
        let hostile = vec![
            StrokeSample::from_xy_pressure(f64::NAN, 10.0, 0.5),
            StrokeSample::from_xy_pressure(f64::INFINITY, f64::NEG_INFINITY, f32::NAN),
            StrokeSample::from_xy_pressure(10.0, 10.0, 0.5),
        ];
        assert!(
            evaluate_scribble_erase(
                &hostile,
                PenKind::BallPen,
                f32::NAN,
                f32::INFINITY,
                &[target],
                &[]
            )
            .is_none()
        );
    }

    #[test]
    fn tight_coil_vertical_and_zoomed_scribbles_erase_while_cursive_and_star_do_not() {
        let hl = make_stroke(1, PenKind::Highlighter, &[(80.0, 200.0), (300.0, 200.0)]);
        let ink = make_stroke(2, PenKind::BallPen, &[(150.0, 180.0), (150.0, 220.0)]);

        // Tight 3-loop overlapping coil scribble over vertical ink stroke
        let mut coil = Vec::new();
        for i in 0..=48 {
            let t = i as f64 / 16.0;
            let ang = t * std::f64::consts::TAU;
            coil.push((150.0 + 18.0 * ang.cos(), 200.0 + 12.0 * ang.sin() + t * 1.5));
        }
        let coil_plan = evaluate_scribble_erase(
            &samples_from_xy(&coil),
            PenKind::BallPen,
            2.2,
            1.0,
            std::slice::from_ref(&ink),
            &[],
        )
        .expect("tight multi-loop coil scribble should erase");
        assert_eq!(coil_plan.stroke_ids, vec![StrokeId(2)]);

        // Zoomed-in tiny scribble (zoom = 3.0) over a tiny mark
        let tiny_target = make_stroke(3, PenKind::BallPen, &[(300.0, 300.0), (306.0, 300.0)]);
        let tiny_scribble = samples_from_xy(&[
            (298.0, 297.0),
            (308.0, 298.0),
            (298.5, 300.0),
            (307.5, 301.5),
            (299.0, 303.0),
        ]);
        let tiny_plan = evaluate_scribble_erase(
            &tiny_scribble,
            PenKind::BallPen,
            1.5,
            3.0,
            &[tiny_target],
            &[],
        )
        .expect("zoomed-in small scribble should erase");
        assert_eq!(tiny_plan.stroke_ids, vec![StrokeId(3)]);

        // Cursive "mmmm" written across a highlighter must NOT erase the highlighter
        let mut cursive_m = Vec::new();
        for arch in 0..6 {
            let base_x = 95.0 + arch as f64 * 20.0;
            cursive_m.push((base_x, 210.0));
            cursive_m.push((base_x + 5.0, 194.0));
            cursive_m.push((base_x + 12.0, 194.0));
            cursive_m.push((base_x + 18.0, 210.0));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&cursive_m),
                PenKind::BallPen,
                2.2,
                1.0,
                std::slice::from_ref(&hl),
                &[],
            )
            .is_none(),
            "cursive writing over a highlighter must not erase it"
        );

        // 5-point star drawn over a highlighter must NOT erase the highlighter
        let star = samples_from_xy(&[
            (150.0, 175.0),
            (168.0, 225.0),
            (122.0, 192.0),
            (178.0, 192.0),
            (132.0, 225.0),
            (150.0, 175.0),
        ]);
        assert!(
            evaluate_scribble_erase(&star, PenKind::BallPen, 2.2, 1.0, &[hl], &[]).is_none(),
            "5-point star over a highlighter must not erase it"
        );
    }

    #[test]
    fn slow_zigzag_or_tiny_squiggle_never_erases_while_fast_scribble_erases() {
        let target = make_stroke(1, PenKind::BallPen, &[(100.0, 120.0), (190.0, 120.0)]);
        let coords = [
            (105.0, 112.0),
            (185.0, 115.0),
            (108.0, 121.0),
            (182.0, 125.0),
            (110.0, 129.0),
        ];

        // Slow deliberate drawing (500ms per pass = 2000ms total) must stay as ink.
        let slow: Vec<StrokeSample> = coords
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| StrokeSample {
                x,
                y,
                pressure: 0.7,
                tilt_x: 0.0,
                tilt_y: 0.0,
                rotation: 0.0,
                time_ms: i as f64 * 500.0,
            })
            .collect();
        assert!(
            evaluate_scribble_erase(
                &slow,
                PenKind::BallPen,
                2.2,
                1.0,
                std::slice::from_ref(&target),
                &[]
            )
            .is_none(),
            "slow deliberate zigzag must not erase"
        );

        // Fast scribble (75ms per pass = 300ms total) must erase cleanly.
        let fast: Vec<StrokeSample> = coords
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| StrokeSample {
                x,
                y,
                pressure: 0.7,
                tilt_x: 0.0,
                tilt_y: 0.0,
                rotation: 0.0,
                time_ms: i as f64 * 75.0,
            })
            .collect();
        let plan = evaluate_scribble_erase(
            &fast,
            PenKind::BallPen,
            2.2,
            1.0,
            std::slice::from_ref(&target),
            &[],
        )
        .expect("fast scribble must erase");
        assert_eq!(plan.stroke_ids, vec![StrokeId(1)]);

        // Tiny < 14px casual squiggle at 1.0 zoom must not erase.
        let tiny_causal = samples_from_xy(&[
            (140.0, 118.0),
            (150.0, 119.0),
            (141.0, 121.0),
            (149.0, 122.0),
            (142.0, 124.0),
        ]);
        assert!(
            evaluate_scribble_erase(&tiny_causal, PenKind::BallPen, 2.2, 1.0, &[target], &[])
                .is_none(),
            "tiny sub-14px squiggle at normal zoom must not erase"
        );
    }

    #[test]
    fn tight_cursive_self_crossing_letters_and_edge_grazes_never_erase_own_or_adjacent_ink() {
        // Adjacent committed letter 'a' next to where user starts writing, plus an underline below,
        // plus a yellow highlighter highlight behind the line.
        let prev_letter = make_stroke(1, PenKind::BallPen, &[(90.0, 210.0), (103.0, 210.0)]);
        let underline = make_stroke(2, PenKind::BallPen, &[(95.0, 214.0), (260.0, 214.0)]);
        let highlight = make_stroke(3, PenKind::Highlighter, &[(85.0, 202.0), (275.0, 202.0)]);
        let page_strokes = vec![
            Arc::clone(&prev_letter),
            Arc::clone(&underline),
            Arc::clone(&highlight),
        ];

        // 1. Tight cursive "minimum" whose baseline touches the underline and start touches prev_letter.
        let mut cursive_minimum = Vec::new();
        for arch in 0..8 {
            let bx = 100.0 + arch as f64 * 16.0;
            cursive_minimum.push((bx, 212.0));
            cursive_minimum.push((bx + 4.0, 192.0));
            cursive_minimum.push((bx + 10.0, 192.0));
            cursive_minimum.push((bx + 14.0, 212.0));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&cursive_minimum),
                PenKind::BallPen,
                2.2,
                1.0,
                &page_strokes,
                &[],
            )
            .is_none(),
            "tight cursive word touching baseline/neighbor must never erase"
        );

        // 2. Looped cursive "ele" resting along the underline.
        let mut cursive_ele = Vec::new();
        for (i, cx) in [115.0, 145.0, 175.0].iter().enumerate() {
            let top = if i == 1 { 172.0 } else { 190.0 };
            cursive_ele.push((cx - 12.0, 211.0));
            cursive_ele.push((cx + 8.0, top));
            cursive_ele.push((cx - 4.0, top));
            cursive_ele.push((cx + 12.0, 212.0));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&cursive_ele),
                PenKind::FountainPen,
                2.2,
                1.0,
                &page_strokes,
                &[],
            )
            .is_none(),
            "looped cursive 'ele' over underline/highlight must never erase"
        );

        // 3. Self-crossing '8' and '∞' touching adjacent/underline strokes.
        let mut fig_eight = Vec::new();
        for i in 0..=32 {
            let t = (i as f64 / 32.0) * std::f64::consts::TAU;
            fig_eight.push((105.0 + 10.0 * (2.0 * t).sin(), 202.0 - 16.0 * t.cos()));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&fig_eight),
                PenKind::BallPen,
                2.2,
                1.0,
                &page_strokes,
                &[],
            )
            .is_none(),
            "self-crossing '8' touching neighboring ink must not erase"
        );

        let mut infinity_symbol = Vec::new();
        for i in 0..=32 {
            let t = (i as f64 / 32.0) * std::f64::consts::TAU;
            infinity_symbol.push((140.0 + 18.0 * t.sin(), 204.0 - 10.0 * (2.0 * t).sin()));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&infinity_symbol),
                PenKind::BallPen,
                2.2,
                1.0,
                &page_strokes,
                &[],
            )
            .is_none(),
            "self-crossing '∞' resting over underline/highlight must not erase"
        );

        // 4. '@' symbol written rapidly near previous stroke.
        let mut at_sign = Vec::new();
        for i in 0..=16 {
            let ang = (i as f64 / 16.0) * std::f64::consts::TAU;
            at_sign.push((112.0 + 8.0 * ang.cos(), 202.0 + 8.0 * ang.sin()));
        }
        for i in 0..=20 {
            let ang = (i as f64 / 20.0) * std::f64::consts::TAU * 0.9;
            at_sign.push((112.0 + 16.0 * ang.cos(), 202.0 + 16.0 * ang.sin()));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&at_sign),
                PenKind::BallPen,
                2.2,
                1.0,
                &page_strokes,
                &[],
            )
            .is_none(),
            "'@' written quickly near ink must not erase"
        );

        // 5. Double-traced 'o' and cursive "ooo" touching adjacent ink.
        let mut double_o = Vec::new();
        for i in 0..=32 {
            let ang = (i as f64 / 16.0) * std::f64::consts::TAU;
            double_o.push((110.0 + 14.0 * ang.cos(), 202.0 + 14.0 * ang.sin()));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&double_o),
                PenKind::BallPen,
                2.2,
                1.0,
                &page_strokes,
                &[],
            )
            .is_none(),
            "double-traced 'o' touching adjacent letter must not erase"
        );

        let mut cursive_ooo = Vec::new();
        for c in 0..3 {
            let cx = 110.0 + c as f64 * 26.0;
            for i in 0..=16 {
                let ang = (i as f64 / 16.0) * std::f64::consts::TAU;
                cursive_ooo.push((cx + 10.0 * ang.cos(), 202.0 + 10.0 * ang.sin()));
            }
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&cursive_ooo),
                PenKind::BallPen,
                2.2,
                1.0,
                &page_strokes,
                &[],
            )
            .is_none(),
            "cursive 'ooo' touching neighbor must not erase"
        );

        // 6. Fast scribble drawn mostly in blank space whose outermost turnaround edge grazes a neighbor.
        let neighbor = make_stroke(4, PenKind::BallPen, &[(300.0, 290.0), (300.0, 350.0)]);
        let blank_scribble_grazing_edge = samples_from_xy(&[
            (210.0, 300.0),
            (299.0, 305.0),
            (210.0, 315.0),
            (299.0, 320.0),
            (210.0, 330.0),
            (299.0, 335.0),
        ]);
        assert!(
            evaluate_scribble_erase(
                &blank_scribble_grazing_edge,
                PenKind::BallPen,
                2.2,
                1.0,
                &[neighbor],
                &[],
            )
            .is_none(),
            "scribble outside target whose turnaround edge merely grazes neighbor must not erase"
        );

        // 7. Fast hatching inside a container box that kisses an inner wall without crossing outside.
        let container_box = Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 50.0,
            y1: 50.0,
            x2: 350.0,
            y2: 260.0,
            color: Color::BLACK,
            width: 2.5,
            ..GeometricShape::default()
        });
        let inner_wall_hatching = samples_from_xy(&[
            (52.0, 90.0),
            (150.0, 95.0),
            (52.0, 102.0),
            (150.0, 108.0),
            (52.0, 115.0),
            (150.0, 120.0),
        ]);
        assert!(
            evaluate_scribble_erase(
                &inner_wall_hatching,
                PenKind::BallPen,
                2.2,
                1.0,
                &[],
                std::slice::from_ref(&container_box),
            )
            .is_none(),
            "hatching inside box kissing inner wall without crossing outside must preserve box"
        );

        let parallel_wall_hatching = samples_from_xy(&[
            (51.5, 80.0),
            (72.0, 82.0),
            (51.5, 92.0),
            (72.0, 95.0),
            (51.5, 105.0),
            (72.0, 108.0),
        ]);
        assert!(
            evaluate_scribble_erase(
                &parallel_wall_hatching,
                PenKind::BallPen,
                2.2,
                1.0,
                &[],
                &[container_box],
            )
            .is_none(),
            "parallel shading along inner wall without crossing border must preserve box"
        );

        // 8. Genuine quick scribble directly across a short vertical stroke ('l') and a small dot
        //    must still erase cleanly.
        let short_l = make_stroke(5, PenKind::BallPen, &[(150.0, 185.0), (150.0, 215.0)]);
        let scribble_over_l = samples_from_xy(&[
            (132.0, 190.0),
            (168.0, 195.0),
            (132.0, 200.0),
            (168.0, 205.0),
            (132.0, 210.0),
        ]);
        let l_plan = evaluate_scribble_erase(
            &scribble_over_l,
            PenKind::BallPen,
            2.2,
            1.0,
            &[short_l],
            &[],
        )
        .expect("genuine quick scribble directly over short vertical stroke must erase");
        assert_eq!(l_plan.stroke_ids, vec![StrokeId(5)]);

        let dot = make_stroke(6, PenKind::BallPen, &[(220.0, 200.0)]);
        let scribble_over_dot = samples_from_xy(&[
            (204.0, 192.0),
            (236.0, 196.0),
            (204.0, 200.0),
            (236.0, 204.0),
            (204.0, 208.0),
        ]);
        let dot_plan =
            evaluate_scribble_erase(&scribble_over_dot, PenKind::BallPen, 2.2, 1.0, &[dot], &[])
                .expect("genuine quick scribble directly over a dot must erase");
        assert_eq!(dot_plan.stroke_ids, vec![StrokeId(6)]);
    }

    #[test]
    fn fast_handwriting_letters_and_words_over_real_ink_never_erase() {
        let underline = make_stroke(1, PenKind::BallPen, &[(60.0, 214.0), (340.0, 214.0)]);
        let horiz_ink = make_stroke(2, PenKind::BallPen, &[(60.0, 200.0), (340.0, 200.0)]);
        let prev_o = make_stroke(
            3,
            PenKind::BallPen,
            &(0..=16)
                .map(|i| {
                    let a = (i as f64 / 16.0) * std::f64::consts::TAU;
                    (100.0 + 9.0 * a.cos(), 202.0 + 10.0 * a.sin())
                })
                .collect::<Vec<_>>(),
        );
        let descender_above = make_stroke(
            4,
            PenKind::BallPen,
            &[(155.0, 165.0), (155.0, 203.0), (149.0, 201.0)],
        );
        let ink_page = vec![
            Arc::clone(&underline),
            Arc::clone(&horiz_ink),
            Arc::clone(&prev_o),
            Arc::clone(&descender_above),
        ];

        // 1. Narrow 'm', 'w', 'M', 'W' written next to 'o' (both 3px gap and 2px overlap) and over real ink.
        let narrow_w_gap = samples_from_xy(&[
            (112.0, 188.0),
            (117.0, 214.0),
            (122.0, 192.0),
            (127.0, 214.0),
            (132.0, 188.0),
        ]);
        let narrow_m_overlap = samples_from_xy(&[
            (107.0, 214.0),
            (112.0, 188.0),
            (117.0, 212.0),
            (122.0, 188.0),
            (127.0, 214.0),
        ]);
        let narrow_cap_m = samples_from_xy(&[
            (108.0, 216.0),
            (113.0, 184.0),
            (119.0, 206.0),
            (125.0, 184.0),
            (130.0, 216.0),
        ]);
        let wide_w = samples_from_xy(&[
            (110.0, 184.0),
            (120.0, 216.0),
            (130.0, 188.0),
            (140.0, 216.0),
            (150.0, 184.0),
        ]);
        for (name, gesture) in [
            ("narrow w with gap", &narrow_w_gap),
            ("narrow m overlapping prev letter", &narrow_m_overlap),
            ("narrow M", &narrow_cap_m),
            ("wide W", &wide_w),
        ] {
            assert!(
                evaluate_scribble_erase(gesture, PenKind::BallPen, 2.2, 1.0, &ink_page, &[])
                    .is_none(),
                "{name} written over/next to real ink must not erase"
            );
        }

        // 2. 5-point star directly over real ink.
        let star = samples_from_xy(&[
            (150.0, 175.0),
            (168.0, 225.0),
            (122.0, 192.0),
            (178.0, 192.0),
            (132.0, 225.0),
            (150.0, 175.0),
        ]);
        assert!(
            evaluate_scribble_erase(&star, PenKind::BallPen, 2.2, 1.0, &ink_page, &[]).is_none(),
            "5-point star over real ink must not erase"
        );

        // 3. Cursive "ll", "el", "le", "ly", open '8', 'B', 'E', '3' touching underline/ink.
        let cursive_ll = samples_from_xy(&[
            (110.0, 213.0),
            (122.0, 178.0),
            (118.0, 178.0),
            (124.0, 213.0),
            (136.0, 178.0),
            (132.0, 178.0),
            (138.0, 213.0),
        ]);
        let cursive_el = samples_from_xy(&[
            (110.0, 212.0),
            (122.0, 196.0),
            (116.0, 196.0),
            (120.0, 213.0),
            (134.0, 178.0),
            (129.0, 178.0),
            (136.0, 213.0),
        ]);
        let cursive_le = samples_from_xy(&[
            (110.0, 213.0),
            (122.0, 178.0),
            (117.0, 178.0),
            (124.0, 213.0),
            (136.0, 196.0),
            (130.0, 196.0),
            (138.0, 212.0),
        ]);
        let cursive_ly = samples_from_xy(&[
            (110.0, 213.0),
            (122.0, 178.0),
            (118.0, 178.0),
            (124.0, 213.0),
            (134.0, 196.0),
            (136.0, 213.0),
            (144.0, 196.0),
            (144.0, 232.0),
            (134.0, 228.0),
            (148.0, 206.0),
        ]);
        let open_eight = samples_from_xy(&[
            (146.0, 186.0),
            (136.0, 186.0),
            (136.0, 196.0),
            (148.0, 204.0),
            (148.0, 214.0),
            (134.0, 214.0),
            (134.0, 204.0),
            (146.0, 194.0),
            (146.0, 188.0),
        ]);
        let letter_b = samples_from_xy(&[
            (132.0, 180.0),
            (132.0, 216.0),
            (132.0, 180.0),
            (148.0, 184.0),
            (133.0, 198.0),
            (150.0, 206.0),
            (132.0, 216.0),
        ]);
        let letter_e = samples_from_xy(&[
            (148.0, 182.0),
            (132.0, 182.0),
            (132.0, 198.0),
            (146.0, 198.0),
            (132.0, 198.0),
            (132.0, 215.0),
            (149.0, 215.0),
        ]);
        let digit_3 = samples_from_xy(&[
            (132.0, 184.0),
            (148.0, 184.0),
            (136.0, 198.0),
            (149.0, 205.0),
            (146.0, 216.0),
            (132.0, 214.0),
        ]);
        for (name, gesture) in [
            ("cursive ll", &cursive_ll),
            ("cursive el", &cursive_el),
            ("cursive le", &cursive_le),
            ("cursive ly", &cursive_ly),
            ("open 8", &open_eight),
            ("letter B", &letter_b),
            ("letter E", &letter_e),
            ("digit 3", &digit_3),
        ] {
            assert!(
                evaluate_scribble_erase(gesture, PenKind::BallPen, 2.2, 1.0, &ink_page, &[])
                    .is_none(),
                "{name} touching underline/real ink must not erase"
            );
        }

        // 4. Cursive word with descender 'g' written across a hand-drawn underline.
        let cursive_with_g = samples_from_xy(&[
            (110.0, 212.0),
            (118.0, 194.0),
            (126.0, 212.0),
            (136.0, 196.0),
            (144.0, 212.0),
            (146.0, 234.0),
            (138.0, 230.0),
            (154.0, 210.0),
            (164.0, 194.0),
            (172.0, 212.0),
            (182.0, 194.0),
            (190.0, 212.0),
        ]);
        assert!(
            evaluate_scribble_erase(
                &cursive_with_g,
                PenKind::FountainPen,
                2.2,
                1.0,
                &[Arc::clone(&underline)],
                &[],
            )
            .is_none(),
            "cursive word with descender crossing underline must not erase underline"
        );

        // 5. Cursive "minimum" touching prev 'o' and crossing descender from line above.
        let mut cursive_minimum = Vec::new();
        for arch in 0..8 {
            let bx = 107.0 + arch as f64 * 16.0;
            cursive_minimum.push((bx, 212.0));
            cursive_minimum.push((bx + 4.0, 192.0));
            cursive_minimum.push((bx + 10.0, 192.0));
            cursive_minimum.push((bx + 14.0, 212.0));
        }
        assert!(
            evaluate_scribble_erase(
                &samples_from_xy(&cursive_minimum),
                PenKind::BallPen,
                2.2,
                1.0,
                &ink_page,
                &[],
            )
            .is_none(),
            "cursive minimum touching prev letter and descender must not erase"
        );
    }

    #[test]
    fn scribble_only_erases_covered_targets_and_spares_slightly_touched_neighbors() {
        let target_left = make_stroke(1, PenKind::BallPen, &[(130.0, 200.0), (158.0, 200.0)]);
        let target_right = make_stroke(2, PenKind::BallPen, &[(162.0, 200.0), (195.0, 200.0)]);
        let left_neighbor = make_stroke(3, PenKind::BallPen, &[(95.0, 200.0), (125.0, 200.0)]);
        let right_neighbor = make_stroke(4, PenKind::BallPen, &[(200.0, 200.0), (235.0, 200.0)]);
        let line_above = make_stroke(5, PenKind::BallPen, &[(120.0, 180.0), (210.0, 180.0)]);
        let underline_below = make_stroke(6, PenKind::BallPen, &[(115.0, 218.0), (215.0, 218.0)]);
        let descender_tip = make_stroke(7, PenKind::BallPen, &[(160.0, 155.0), (160.0, 184.0)]);
        let prev_cursive_word = make_stroke(8, PenKind::BallPen, &[(40.0, 204.0), (127.0, 204.0)]);
        let lead_out_stroke = make_stroke(9, PenKind::BallPen, &[(206.0, 190.0), (216.0, 228.0)]);
        let whitespace_near = make_stroke(10, PenKind::BallPen, &[(130.0, 220.5), (195.0, 220.5)]);
        let freehand_box = make_stroke(
            11,
            PenKind::BallPen,
            &[
                (118.0, 179.0),
                (212.0, 179.0),
                (212.0, 223.0),
                (118.0, 223.0),
                (118.0, 179.0),
            ],
        );

        let all_strokes = vec![
            target_left,
            target_right,
            left_neighbor,
            right_neighbor,
            line_above,
            underline_below,
            descender_tip,
            prev_cursive_word,
            lead_out_stroke,
            whitespace_near,
            freehand_box,
        ];

        // Scribble covers x=122..203, y=182..217:
        // - overlaps left_neighbor & prev_cursive_word by ~3-5px on left
        // - overlaps right_neighbor by ~3px on right
        // - grazes line_above (y=180) and inner top of freehand_box (y=179) within 2-3px
        // - grazes underline_below (y=218) within 1px and descender_tip (y=184) by 2px
        // - stops 3.5px short of whitespace_near (y=220.5)
        let scribble = samples_from_xy(&[
            (122.0, 182.0),
            (203.0, 185.0),
            (123.0, 194.0),
            (202.0, 199.0),
            (123.0, 206.0),
            (203.0, 211.0),
            (122.0, 217.0),
        ]);

        let plan =
            evaluate_scribble_erase(&scribble, PenKind::BallPen, 2.2, 1.0, &all_strokes, &[])
                .expect("scribble covering target word must erase target strokes");
        assert_eq!(plan.stroke_ids, vec![StrokeId(1), StrokeId(2)]);

        // Lead-out flick crossing lead_out_stroke only once must spare it.
        let scribble_with_leadout = samples_from_xy(&[
            (125.0, 185.0),
            (195.0, 189.0),
            (126.0, 198.0),
            (194.0, 203.0),
            (126.0, 210.0),
            (222.0, 212.0),
        ]);
        let leadout_plan = evaluate_scribble_erase(
            &scribble_with_leadout,
            PenKind::BallPen,
            2.2,
            1.0,
            &all_strokes,
            &[],
        )
        .expect("scribble with trailing leadout must still erase covered target");
        assert_eq!(leadout_plan.stroke_ids, vec![StrokeId(1), StrokeId(2)]);

        // TightCoil over target stroke spares adjacent stroke grazed by outer rim.
        let coil_target = make_stroke(20, PenKind::BallPen, &[(150.0, 185.0), (150.0, 215.0)]);
        let coil_grazed = make_stroke(21, PenKind::BallPen, &[(169.0, 180.0), (169.0, 220.0)]);
        let mut coil = Vec::new();
        for i in 0..=48 {
            let t = i as f64 / 16.0;
            let ang = t * std::f64::consts::TAU;
            coil.push((150.0 + 18.0 * ang.cos(), 200.0 + 12.0 * ang.sin() + t * 1.5));
        }
        let coil_plan = evaluate_scribble_erase(
            &samples_from_xy(&coil),
            PenKind::BallPen,
            2.2,
            1.0,
            &[coil_target, coil_grazed],
            &[],
        )
        .expect("tight coil should erase inner target");
        assert_eq!(coil_plan.stroke_ids, vec![StrokeId(20)]);

        // SawtoothCrossOut across 3-stroke word spares 4th stroke grazed only by final upward flick.
        let word_strokes = vec![
            make_stroke(30, PenKind::FountainPen, &[(100.0, 200.0), (130.0, 200.0)]),
            make_stroke(31, PenKind::FountainPen, &[(140.0, 200.0), (170.0, 200.0)]),
            make_stroke(32, PenKind::FountainPen, &[(180.0, 200.0), (215.0, 200.0)]),
            make_stroke(33, PenKind::FountainPen, &[(229.0, 180.0), (265.0, 180.0)]),
        ];
        let sawtooth = samples_from_xy(&[
            (95.0, 218.0),
            (115.0, 182.0),
            (135.0, 218.0),
            (155.0, 182.0),
            (175.0, 218.0),
            (195.0, 182.0),
            (215.0, 218.0),
            (230.0, 182.0),
        ]);
        let saw_plan = evaluate_scribble_erase(
            &sawtooth,
            PenKind::FountainPen,
            2.2,
            1.0,
            &word_strokes,
            &[],
        )
        .expect("sawtooth should erase the 3 covered strokes");
        assert_eq!(
            saw_plan.stroke_ids,
            vec![StrokeId(30), StrokeId(31), StrokeId(32)]
        );

        // GeometricShape border poked 2px past by an inner scribble is spared while inner word is erased.
        let outer_box = Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 50.0,
            y1: 50.0,
            x2: 350.0,
            y2: 260.0,
            color: Color::BLACK,
            width: 2.5,
            ..GeometricShape::default()
        });
        let inner_word = make_stroke(40, PenKind::BallPen, &[(85.0, 150.0), (145.0, 150.0)]);
        let inner_poke_scribble = samples_from_xy(&[
            (48.0, 140.0),
            (155.0, 144.0),
            (48.0, 150.0),
            (155.0, 155.0),
            (48.0, 160.0),
        ]);
        let shape_plan = evaluate_scribble_erase(
            &inner_poke_scribble,
            PenKind::BallPen,
            2.2,
            1.0,
            &[inner_word],
            &[outer_box],
        )
        .expect("inner scribble should erase inner word");
        assert_eq!(shape_plan.stroke_ids, vec![StrokeId(40)]);
        assert!(shape_plan.shape_indices.is_empty());
    }

    #[test]
    fn genuine_scribbles_still_erase_long_thin_vertical_and_border_targets() {
        // 1. Compact back-and-forth across the middle of a long 300px horizontal stroke.
        let long_horiz = make_stroke(1, PenKind::BallPen, &[(50.0, 200.0), (350.0, 200.0)]);
        let mid_scribble = samples_from_xy(&[
            (150.0, 186.0),
            (230.0, 191.0),
            (152.0, 199.0),
            (228.0, 205.0),
            (154.0, 214.0),
        ]);
        let mid_plan = evaluate_scribble_erase(
            &mid_scribble,
            PenKind::BallPen,
            2.2,
            1.0,
            &[long_horiz],
            &[],
        )
        .expect("compact back-and-forth across middle of long stroke must erase");
        assert_eq!(mid_plan.stroke_ids, vec![StrokeId(1)]);

        // 2. Razor-thin (4px tall) tight horizontal scratch directly along a horizontal stroke.
        let horiz = make_stroke(2, PenKind::BallPen, &[(100.0, 200.0), (190.0, 200.0)]);
        let thin_scratch = samples_from_xy(&[
            (105.0, 198.0),
            (185.0, 199.0),
            (106.0, 200.0),
            (184.0, 201.0),
            (107.0, 202.0),
        ]);
        let thin_plan =
            evaluate_scribble_erase(&thin_scratch, PenKind::BallPen, 2.2, 1.0, &[horiz], &[])
                .expect("razor-thin horizontal scratch along stroke must erase");
        assert_eq!(thin_plan.stroke_ids, vec![StrokeId(2)]);

        // 3. Horizontal scribble across the middle of a tall vertical stroke.
        let tall_vert = make_stroke(3, PenKind::BallPen, &[(200.0, 80.0), (200.0, 320.0)]);
        let horiz_over_vert = samples_from_xy(&[
            (175.0, 185.0),
            (225.0, 191.0),
            (176.0, 199.0),
            (224.0, 206.0),
            (177.0, 214.0),
        ]);
        let vert_plan = evaluate_scribble_erase(
            &horiz_over_vert,
            PenKind::BallPen,
            2.2,
            1.0,
            &[tall_vert],
            &[],
        )
        .expect("horizontal scribble across middle of tall vertical stroke must erase");
        assert_eq!(vert_plan.stroke_ids, vec![StrokeId(3)]);

        // 4. Tight vertical back-and-forth scribble directly across a horizontal stroke.
        let horiz_target = make_stroke(4, PenKind::BallPen, &[(120.0, 200.0), (180.0, 200.0)]);
        let vert_scribble = samples_from_xy(&[
            (142.0, 178.0),
            (146.0, 222.0),
            (150.0, 178.0),
            (154.0, 222.0),
            (158.0, 178.0),
        ]);
        let v_plan = evaluate_scribble_erase(
            &vert_scribble,
            PenKind::BallPen,
            2.2,
            1.0,
            &[horiz_target],
            &[],
        )
        .expect("tight vertical scribble across horizontal stroke must erase");
        assert_eq!(v_plan.stroke_ids, vec![StrokeId(4)]);

        // 5. SawtoothCrossOut across multi-stroke word containing a narrow single-stroke 'i'.
        let word_with_i = vec![
            make_stroke(10, PenKind::FountainPen, &[(100.0, 200.0), (130.0, 200.0)]),
            make_stroke(11, PenKind::FountainPen, &[(150.0, 195.0), (150.0, 215.0)]),
            make_stroke(12, PenKind::FountainPen, &[(150.0, 188.0)]),
            make_stroke(13, PenKind::FountainPen, &[(175.0, 200.0), (215.0, 200.0)]),
        ];
        let sawtooth_over_i = samples_from_xy(&[
            (95.0, 218.0),
            (115.0, 182.0),
            (135.0, 218.0),
            (155.0, 182.0),
            (175.0, 218.0),
            (195.0, 182.0),
            (215.0, 218.0),
            (230.0, 182.0),
        ]);
        let word_i_plan = evaluate_scribble_erase(
            &sawtooth_over_i,
            PenKind::FountainPen,
            2.2,
            1.0,
            &word_with_i,
            &[],
        )
        .expect("sawtooth across word with narrow 'i' must erase all strokes");
        assert_eq!(
            word_i_plan.stroke_ids,
            vec![StrokeId(10), StrokeId(11), StrokeId(12), StrokeId(13)]
        );

        // 6. Scribbling directly back-and-forth across a freehand ink box border erases the box border.
        let freehand_box = make_stroke(
            20,
            PenKind::BallPen,
            &[
                (50.0, 50.0),
                (350.0, 50.0),
                (350.0, 260.0),
                (50.0, 260.0),
                (50.0, 50.0),
            ],
        );
        let border_scribble = samples_from_xy(&[
            (160.0, 35.0),
            (180.0, 68.0),
            (158.0, 38.0),
            (182.0, 66.0),
            (162.0, 40.0),
        ]);
        let box_plan = evaluate_scribble_erase(
            &border_scribble,
            PenKind::BallPen,
            2.2,
            1.0,
            &[freehand_box],
            &[],
        )
        .expect("scribbling directly across a freehand ink box border must erase it");
        assert_eq!(box_plan.stroke_ids, vec![StrokeId(20)]);

        // 7. Natural tapering 4-pass scribble (final pass ~50% of initial width) still erases.
        let taper_target = make_stroke(21, PenKind::BallPen, &[(120.0, 200.0), (180.0, 200.0)]);
        let tapering_scribble = samples_from_xy(&[
            (105.0, 188.0),
            (195.0, 192.0),
            (112.0, 198.0),
            (182.0, 204.0),
            (134.0, 210.0),
        ]);
        let taper_plan = evaluate_scribble_erase(
            &tapering_scribble,
            PenKind::BallPen,
            2.2,
            1.0,
            &[taper_target],
            &[],
        )
        .expect("natural tapering 4-pass scribble must erase target stroke");
        assert_eq!(taper_plan.stroke_ids, vec![StrokeId(21)]);
    }
}
