//! Where a footway ends and another is put on: the end of the footway round a junction
//! plate's corner, at the mouth of an arm whose road has none, and the footway part of a
//! road's free end. Neither is the end of a spline's line - the plate is an object, and a
//! road's footway lies metres beside its line - so the end-to-end catch never found them.
//! A footway drawn there (or an end dragged there) is laid with its walking surface on that
//! one: its kerb side on the kerb, at its height, running on the same way.

use super::*;
use crate::assets::SplineModel;

/// One end of a footway: its kerb side and its far side, at the top of it, and the way out of
/// it (the way a footway put on it runs away from it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WalkEnd {
    pub inner: DVec3,
    pub outer: DVec3,
    pub out: f64,
}

/// Steps across, a kerb's rise over the roadway, the narrowest footway, the furthest out.
const STEP: f64 = 0.1;
const RISE: f64 = 0.08;
const NARROWEST: f64 = 0.8;
const REACH: f64 = 20.0;

/// The height of a spline type's profile `x` metres to the right of its line (the highest of
/// its profiles there), if it draws anything there.
pub(crate) fn profile_z(m: &SplineModel, x: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for p in &m.def.profiles {
        for w in p.points.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            let (x0, x1) = (a.x as f64, b.x as f64);
            let (lo, hi) = (x0.min(x1), x0.max(x1));
            if x < lo - 1e-6 || x > hi + 1e-6 {
                continue;
            }
            let t = if (x1 - x0).abs() < 1e-9 { 0.0 } else { (x - x0) / (x1 - x0) };
            let z = a.z as f64 + (b.z as f64 - a.z as f64) * t.clamp(0.0, 1.0);
            best = Some(best.map_or(z, |q| q.max(z)));
        }
    }
    best
}

/// The first footway out from the middle on one side (`sign`: 1 right, -1 left): (its kerb
/// side, its far side, its height), where `at(x)` gives the surface's height `x` metres to the
/// right and `free(x)` whether nothing carries on from it there.
fn first_run(sign: f64, base: f64, at: &mut dyn FnMut(f64) -> Option<f64>, free: &dyn Fn(f64) -> bool) -> Option<(f64, f64, f64)> {
    let mut run: Option<(f64, f64, f64, usize)> = None;
    let n = (REACH / STEP) as usize;
    for i in 0..=n {
        let x = sign * i as f64 * STEP;
        let up = at(x).filter(|z| *z > base + RISE && *z < base + 0.6 && free(x));
        match (up, run.as_mut()) {
            (Some(z), Some(r)) => {
                r.1 = x;
                r.2 += z;
                r.3 += 1;
            }
            (Some(z), None) => run = Some((x, x, z, 1)),
            (None, Some(r)) => {
                if (r.1 - r.0).abs() >= NARROWEST {
                    break;
                }
                run = None;
            }
            (None, None) => {}
        }
    }
    let r = run?;
    ((r.1 - r.0).abs() >= NARROWEST).then(|| (r.0, r.1, r.2 / r.3 as f64))
}

/// The footways at one end: `at` the middle of the end (its line), `out` the way out of it,
/// `z_at(x)` the surface `x` metres to its right (looking out), `free(x)` nothing carrying on
/// from it there.
fn ends_across(at: DVec2, out: f64, z_at: &mut dyn FnMut(f64) -> Option<f64>, free: &dyn Fn(f64) -> bool) -> Vec<WalkEnd> {
    let Some(base) = z_at(0.0) else { return Vec::new() };
    let r = roads::right(out);
    let mut found = Vec::new();
    for sign in [1.0, -1.0] {
        if let Some((a, b, top)) = first_run(sign, base, z_at, free) {
            let p = |x: f64| DVec3::new(at.x + r.x * x, at.y + r.y * x, top);
            found.push(WalkEnd { inner: p(a), outer: p(b), out });
        }
    }
    found
}

/// The walking surface of a spline type: (its near edge, its far edge, its height), the widest
/// stretch at the top of its profile; a profile all at one height, all of it. And the side its
/// kerb is on (true: the left), where it steps down at one edge and not the other.
fn own_walk(m: &SplineModel) -> Option<(f64, f64, f64, Option<bool>)> {
    let (a, b, top) = walk_span(m)?;
    let pts = || m.def.profiles.iter().flat_map(|p| p.points.iter()).map(|q| (q.x as f64, q.z as f64));
    let left = pts().any(|(x, z)| x <= a + 0.01 && z < top - 0.05);
    let right = pts().any(|(x, z)| x >= b - 0.01 && z < top - 0.05);
    Some((a, b, top, (left != right).then_some(left)))
}

fn walk_span(m: &SplineModel) -> Option<(f64, f64, f64)> {
    let pts: Vec<(f64, f64)> = m.def.profiles.iter().flat_map(|p| p.points.iter()).map(|q| (q.x as f64, q.z as f64)).collect();
    let top = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    if !top.is_finite() {
        return None;
    }
    let up: Vec<f64> = pts.iter().filter(|p| p.1 >= top - 0.03).map(|p| p.0).collect();
    let (a, b) = (up.iter().cloned().fold(f64::INFINITY, f64::min), up.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
    if b - a >= 0.3 {
        return Some((a, b, top));
    }
    let (a, b) = (pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max));
    Some((a, b, top))
}

/// Where the line of a spline of type `m` goes to lie on `w` (`starting`: it runs out of it,
/// else into it): its walking surface on that footway, its kerb side on the kerb, at its
/// height. Also the point the cursor is measured to.
/// `mirror`: as the spline is (one dragged), else chosen so its own kerb faces the kerb there.
pub(crate) fn place_on(w: &WalkEnd, m: &SplineModel, starting: bool, mirror: Option<bool>) -> Option<(DVec3, DVec3, bool)> {
    let (a, b, top, kerb_left) = own_walk(m)?;
    let travel = if starting { w.out } else { roads::norm_deg(w.out + 180.0) };
    let n = roads::right(travel);
    let n3 = DVec3::new(n.x, n.y, 0.0);
    // (the kerb there to the right of the far side, going this way, or to its left)
    let inner_right = (w.inner - w.outer).truncate().dot(n) > 0.0;
    let mirror = mirror.unwrap_or_else(|| kerb_left.is_some_and(|l| l == inner_right));
    let (a, b) = if mirror { (-b, -a) } else { (a, b) };
    // (the walk's edge on that side on the kerb)
    let line = w.inner - n3 * if inner_right { b } else { a };
    let line = DVec3::new(line.x, line.y, w.inner.z - top);
    Some((line, (w.inner + w.outer) * 0.5, mirror))
}

/// Whether a spline type is a footway for this: it draws, carries no traffic, stands not.
pub(crate) fn walks(m: &SplineModel) -> bool {
    m.def.profiles.iter().any(|p| p.points.len() >= 2) && !m.def.only_editor && !m.def.paths.iter().any(|q| q.kind == 0) && m.top() <= 0.5 && !m.is_track()
}

/// A footway: [`walks`], and stands up off the ground as a kerb does (a plain asphalt strip
/// with no traffic on it is still laid as a road).
pub(crate) fn is_footway(m: &SplineModel) -> bool {
    walks(m) && m.top() >= 0.08
}

/// The top of a junction plate's mesh at `p`, the plate standing at `world` turned `rot`.
fn plate_top(model: &crate::assets::ObjectModel, world: DVec3, rot: [f64; 3], p: DVec2) -> Option<f64> {
    let origin = DVec3::new(p.x, p.y, world.z + 50.0);
    let m = object_matrix(world - origin, rot);
    let h = model.parts.iter().filter_map(|part| omsi_geometry::ray_mesh(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), &part.mesh, &m)).reduce(f32::min)?;
    Some(origin.z - h as f64)
}

impl Editor {
    /// The footway ends round one plate, measured once and kept (a plate moved or rebuilt is
    /// measured again).
    fn plate_walk_ends(&self, assets: &mut Assets, k: TileKey, o: &MapObject) -> Vec<WalkEnd> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let Some(model) = assets.object(&o.file) else { return Vec::new() };
        let world = doc.object_world(k, o, model.abs_height);
        let key = format!("{}|{:.3},{:.3},{:.3}|{:.3},{:.3},{:.3}|{}", o.file.to_lowercase(), world.x, world.y, world.z, o.rot[0], o.rot[1], o.rot[2], std::sync::Arc::as_ptr(&model) as usize);
        if let Some(v) = self.walk_cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
            return v;
        }
        let m = object_matrix(DVec3::ZERO, o.rot);
        let mut out = Vec::new();
        for (h, _) in &model.helpers {
            let q = world + m.transform_point3(Vec3::new(h[0], h[1], h[2])).as_dvec3();
            let heading = roads::norm_deg(h[3] as f64 + o.rot[0]);
            let r = roads::right(heading);
            let f = roads::right(heading - 90.0);
            // (measured a little inside the plate; the road joined at this mouth carries its own
            // footway on where it has one, and that one is no end)
            let inside = q.truncate() - f * 0.4;
            let arm = self.spline_ending_at(assets, q.truncate());
            let free = |x: f64| -> bool {
                let Some((m, base, side)) = &arm else { return true };
                let Some(z0) = *base else { return true };
                profile_z(m, x * side).is_none_or(|z| z <= z0 + RISE)
            };
            let mut z_at = |x: f64| plate_top(&model, world, o.rot, inside + r * x);
            out.extend(ends_across(q.truncate(), heading, &mut z_at, &free));
        }
        if let Ok(mut c) = self.walk_cache.lock() {
            if c.len() > 4096 {
                c.clear();
            }
            c.insert(key, out.clone());
        }
        out
    }

    /// The spline type of a road whose end is at `p`: its model, its profile's height on its
    /// line, and which way its profile's right lies looking out of the plate (1: the same, -1:
    /// the other way, as a road leaving the plate at its start runs out and one at its end in).
    fn spline_ending_at(&self, assets: &mut Assets, p: DVec2) -> Option<(std::sync::Arc<SplineModel>, Option<f64>, f64)> {
        let doc = self.doc.as_ref()?;
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for s in t.tile.splines.iter().filter(|s| !s.deleted) {
                let start = DVec2::new(org.x + s.pos[0], org.y + s.pos[1]);
                if !roads::can_reach(start, s.length, p, 0.6) {
                    continue;
                }
                let c = omsi_geometry::SplineCurve::from_map(s, org);
                let at_start = (c.point_at(0.0).truncate() - p).length() < 0.6;
                let at_end = (c.end_point().truncate() - p).length() < 0.6;
                if !(at_start || at_end) {
                    continue;
                }
                let Some(m) = assets.spline(&s.file) else { continue };
                if m.is_ai_path() {
                    continue;
                }
                let mirror = if s.mirror { -1.0 } else { 1.0 };
                // (leaving the plate at its start, its right is the right looking out)
                let side = if at_start { mirror } else { -mirror };
                let base = profile_z(&m, 0.0);
                return Some((m, base, side));
            }
        }
        None
    }

    /// Footway ends near `p`: round junction plates, and at the free ends of roads that carry a
    /// footway in their profile.
    pub(super) fn walk_ends_near(&self, assets: &mut Assets, p: DVec2, within: f64) -> Vec<WalkEnd> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let mut out = Vec::new();
        let mut plates: Vec<(TileKey, MapObject)> = Vec::new();
        for (k, t) in &doc.tiles {
            if !roads::tile_near(tile_origin(*k), tile_size(), p, within + 60.0) {
                continue;
            }
            for o in t.tile.objects.iter().filter(|o| is_own_junction(&o.file)) {
                let Some(model) = assets.object(&o.file) else { continue };
                let world = doc.object_world(*k, o, model.abs_height);
                if (world.truncate() - p).length() < model.radius() as f64 + within + REACH {
                    plates.push((*k, o.clone()));
                }
            }
        }
        let plate_edges: Vec<DVec2> = plates
            .iter()
            .filter_map(|(k, o)| {
                let model = assets.object(&o.file)?;
                let world = doc.object_world(*k, o, model.abs_height);
                let m = object_matrix(DVec3::ZERO, o.rot);
                Some(model.helpers.iter().map(|(h, _)| (world + m.transform_point3(Vec3::new(h[0], h[1], h[2])).as_dvec3()).truncate()).collect::<Vec<_>>())
            })
            .flatten()
            .collect();
        for (k, o) in &plates {
            out.extend(self.plate_walk_ends(assets, *k, o));
        }
        // (a road's free end, not at a plate: the footway in its profile)
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for s in t.tile.splines.iter().filter(|s| !s.deleted) {
                let start = DVec2::new(org.x + s.pos[0], org.y + s.pos[1]);
                if !roads::can_reach(start, s.length, p, within + REACH) {
                    continue;
                }
                let Some(m) = assets.spline(&s.file) else { continue };
                if m.is_ai_path() || walks(&m) {
                    continue;
                }
                if profile_z(&m, 0.0).is_none() {
                    continue;
                }
                let c = omsi_geometry::SplineCurve::from_map(s, org);
                let mirror = if s.mirror { -1.0 } else { 1.0 };
                for (free, q, out_h, side) in [
                    (s.prev_id == 0, c.point_at(0.0), roads::norm_deg(s.heading + 180.0), -mirror),
                    (s.next_id == 0, c.end_point(), roads::norm_deg(c.heading_at(s.length)), mirror),
                ] {
                    if !free || plate_edges.iter().any(|e| (*e - q.truncate()).length() < 3.0) {
                        continue;
                    }
                    let mut z_at = |x: f64| profile_z(&m, x * side).map(|z| q.z + z);
                    let none = |_: f64| true;
                    out.extend(ends_across(q.truncate(), out_h, &mut z_at, &none));
                }
            }
        }
        out.retain(|w| ((w.inner + w.outer) * 0.5).truncate().distance(p) < within + (w.outer - w.inner).length() * 0.5);
        out
    }

    /// The footway end near `p` a spline of type `rel` is put on (`starting`: it runs out of
    /// it): where its line goes, the way out, and how far the cursor is from it.
    pub(super) fn snap_walk_end(&self, assets: &mut Assets, rel: &str, p: DVec2, within: f64, starting: bool, mirror: Option<bool>) -> Option<(f64, Anchor)> {
        let m = assets.spline(rel)?;
        if !walks(&m) {
            return None;
        }
        let mut best: Option<(f64, Anchor)> = None;
        for w in self.walk_ends_near(assets, p, within) {
            let Some((line, seen, mirrored)) = place_on(&w, &m, starting, mirror) else { continue };
            // (measured to the nearer of its middle and its kerb side: a wide footway is caught
            // anywhere across its end)
            let d = (seen.truncate() - p).length().min((w.inner.truncate() - p).length()).min((w.outer.truncate() - p).length());
            if d < within && best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, Anchor { pos: line, heading: w.out, mirror: Some(mirrored), ..Default::default() }));
            }
        }
        best
    }
}
