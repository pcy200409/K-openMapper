//! Buildings along a road, for someone who has laid roads and does not know what to put by
//! them: each side of the selected roads lined with buildings of the kind such a street has
//! (shops and offices on a main road, shops and houses on a town street, houses in a lane),
//! the Korean packs first, then OMSI's own and the rest. Each stands back from the road's
//! edge, its front to the road, clear of every road, junction plate and building there is:
//! a real town's buildings put in first (OpenStreetMap or the public building register) are
//! kept, and only the gaps between them are filled.

use std::collections::HashMap;

use super::*;
use crate::osm_extrude::Style;
use crate::osm_korean::{model_kind, suits, ModelKind};

/// The undo step's name (and how "Pick again" knows its last fill).
pub(crate) fn fill_label() -> &'static str {
    tr("Buildings along the road", "Здания вдоль дороги")
}

/// What a street is, from its half width: a main road (four lanes or more), a town street, a
/// lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Street {
    Main,
    Town,
    Lane,
}

pub(crate) fn street_of(half_width: f64) -> Street {
    if half_width >= 7.5 {
        Street::Main
    } else if half_width >= 4.5 {
        Street::Town
    } else {
        Street::Lane
    }
}

/// The kind of building wanted on such a street, `r` a draw 0..1.
pub(crate) fn wanted(street: Street, r: f64) -> Style {
    match street {
        Street::Main if r < 0.55 => Style::Shop,
        Street::Main if r < 0.75 => Style::Office,
        Street::Main => Style::Apartment,
        Street::Town if r < 0.5 => Style::Mixed,
        Street::Town => Style::House,
        Street::Lane if r < 0.85 => Style::House,
        Street::Lane => Style::Mixed,
    }
}

/// How far a building of the kind stands back from the road's edge (m): shops on the
/// pavement, houses behind a yard, flats behind their car park.
pub(crate) fn setback(s: Style) -> f64 {
    match s {
        Style::Shop | Style::Mixed => 0.8,
        Style::House => 2.0,
        Style::Office => 3.0,
        Style::Apartment => 8.0,
        Style::Industrial => 4.0,
    }
}

/// A building model to choose from: its file, its width (along its front) and depth, its
/// ground plan's middle, its height and what kind it is.
#[derive(Clone, Debug)]
pub(crate) struct Cand {
    pub rel: String,
    pub w: f64,
    pub d: f64,
    pub mid: DVec2,
    pub tall: f64,
    pub kind: ModelKind,
}

/// The candidates of a kind of building among `cands`, best suited first: those that suit it
/// best (its own kind) and stand on a plot a street has (no wider than 40 m, a house no taller
/// than 12 m).
pub(crate) fn suited<'a>(cands: &'a [Cand], want: Style) -> Vec<&'a Cand> {
    let ok: Vec<(f64, &Cand)> = cands
        .iter()
        .filter(|c| c.w <= 40.0 && c.d <= 40.0 && (want != Style::House || c.tall <= 12.0))
        .filter_map(|c| Some((suits(want, c.kind, c.tall)?, c)))
        .collect();
    let Some(best) = ok.iter().map(|o| o.0).min_by(|a, b| a.total_cmp(b)) else { return Vec::new() };
    ok.into_iter().filter(|o| o.0 <= best + 1e-9).map(|o| o.1).collect()
}

/// The corners of a ground plan `w` wide (along `heading`'s right) and `d` deep, its middle at
/// `c`.
pub(crate) fn corners(c: DVec2, heading: f64, w: f64, d: f64) -> [DVec2; 4] {
    let (x, y) = (roads::right(heading) * (w * 0.5), roads::dir(heading) * (d * 0.5));
    [c - x - y, c + x - y, c + x + y, c - x + y]
}

/// Points on a ground plan's edges and inside it, every 2 m or closer.
pub(crate) fn samples(q: &[DVec2; 4]) -> Vec<DVec2> {
    let mut v = Vec::new();
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let n = ((b - a).length() / 2.0).ceil().max(1.0) as usize;
        v.extend((0..n).map(|k| a + (b - a) * (k as f64 / n as f64)));
    }
    let (u, w) = (q[1] - q[0], q[3] - q[0]);
    let (nu, nw) = ((u.length() / 2.0).ceil().max(1.0) as usize, (w.length() / 2.0).ceil().max(1.0) as usize);
    for i in 1..nu {
        for k in 1..nw {
            v.push(q[0] + u * (i as f64 / nu as f64) + w * (k as f64 / nw as f64));
        }
    }
    v
}

fn inside(q: &[DVec2], p: DVec2) -> bool {
    crate::mapgen::buildings::inside(q, p)
}

/// Two ground plans overlap (one's points inside the other).
pub(crate) fn overlap(a: &[DVec2; 4], b: &[DVec2]) -> bool {
    samples(a).iter().any(|p| inside(b, *p)) || b.iter().any(|p| inside(a, *p))
}

/// The buildings the packs have, Korean first ([`crate::kr_public::building_tiers`]).
pub fn building_pool(lib: &crate::library::Library) -> Vec<String> {
    crate::ui_osm::pool_of(lib, crate::osm_korean::BUILDING_PACKS)
}

impl Editor {
    /// The models of `pool` read (up to `secs`), each a building: no tree, no helper, nothing
    /// flat or small, nothing its name says is no building.
    fn building_cands(&self, assets: &mut Assets, pool: &[String], secs: u64) -> Vec<Cand> {
        let t0 = Instant::now();
        let mut out = Vec::new();
        // (and none of what stands in a street but is no building to line it with: a subway
        // entrance, a transfer centre's shelters, a car park's frame)
        const NOT_A_FRONT: &[&str] = &["sign", "billboard", "subway", "enturance", "entrance", "transfer", "stair", "canopy", "parking", "carpark", "shelter", "underpass", "overpass", "ramp"];
        let mut waiting: Vec<&String> = pool.iter().filter(|r| model_kind(r) != ModelKind::NoBuilding && !NOT_A_FRONT.iter().any(|w| r.to_lowercase().contains(w))).collect();
        while !waiting.is_empty() && t0.elapsed().as_secs() < secs {
            assets.poll();
            waiting.retain(|rel| match assets.object(rel) {
                Some(m) => {
                    let (w, d, tall) = ((m.hi.x - m.lo.x) as f64, (m.hi.y - m.lo.y) as f64, (m.hi.z - m.lo.z) as f64);
                    if m.tree.is_none() && !m.technical && w > 4.0 && d > 4.0 && tall > 3.0 {
                        let mid = DVec2::new(((m.lo.x + m.hi.x) * 0.5) as f64, ((m.lo.y + m.hi.y) * 0.5) as f64);
                        out.push(Cand { rel: (*rel).clone(), w, d, mid, tall, kind: model_kind(rel) });
                    }
                    false
                }
                None => !assets.object_failed(rel),
            });
            if !waiting.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        out
    }

    /// "Buildings along the road" on the selected roads (else `clicked`); `again`: the last
    /// fill undone and done again with another draw. A note of how many were put.
    pub fn fill_street_selected(&mut self, assets: &mut Assets, lib: &Library, clicked: Option<(TileKey, i64)>, again: bool) -> usize {
        let mut targets: Vec<(TileKey, i64)> = self.selection().iter().filter_map(|s| if let Sel::Spline(k, id) = s { Some((*k, *id)) } else { None }).collect();
        if again && self.history.undo_label() == Some(fill_label()) {
            if let Some(last) = self.street_fill_last.clone() {
                self.undo();
                targets = last;
            }
        }
        if targets.is_empty() {
            targets.extend(clicked);
        }
        let tiers = crate::kr_public::building_tiers(&building_pool(lib));
        let seed = (self.plant_rng.next() * u64::MAX as f64) as u64;
        let n = self.fill_street(assets, &targets, &tiers, seed);
        self.street_fill_last = (n > 0).then_some(targets);
        if n == 0 {
            self.toast(tr("No room by the road, or no building models", "У дороги нет места или нет моделей зданий"));
        } else {
            self.toast(format!("{} {n}", tr("Buildings put along the road:", "Зданий вдоль дороги:")));
        }
        n
    }

    /// The last "Buildings along the road" can be drawn again (it is the step undo would
    /// take back).
    pub fn can_fill_street_again(&self) -> bool {
        self.street_fill_last.is_some() && self.history.undo_label() == Some(fill_label())
    }

    /// Lines both sides of the roads `targets` with buildings, the models taken from `tiers`
    /// (the first that has one of the kind wanted), drawn by `seed`. One undo step; how many
    /// were put.
    pub fn fill_street(&mut self, assets: &mut Assets, targets: &[(TileKey, i64)], tiers: &[Vec<String>], seed: u64) -> usize {
        let Some(doc) = self.doc.as_ref() else { return 0 };
        let mut rng = crate::plants::Rng::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1));
        // every road and path there is, every 2 m with its half width (kept clear, half a
        // metre more), in 20 m cells
        let cell = |p: DVec2| ((p.x / 20.0).floor() as i64, (p.y / 20.0).floor() as i64);
        let mut roads_at: HashMap<(i64, i64), Vec<(DVec2, f64)>> = Default::default();
        for (k, t) in &doc.tiles {
            for sp in t.tile.splines.iter().filter(|s| !s.deleted) {
                let Some(m) = assets.spline(&sp.file) else { continue };
                let hw = m.half_width as f64;
                if hw < 0.3 {
                    continue;
                }
                let c = omsi_geometry::SplineCurve::from_map(sp, tile_origin(*k));
                let n = (sp.length / 2.0).ceil().max(1.0) as usize;
                for i in 0..=n {
                    let q = c.point_at(sp.length * i as f64 / n as f64).truncate();
                    roads_at.entry(cell(q)).or_default().push((q, hw));
                }
            }
        }
        let clear_of_roads = |pts: &[DVec2]| {
            pts.iter().all(|p| {
                let (cx, cy) = cell(*p);
                (cx - 2..=cx + 2).all(|x| (cy - 2..=cy + 2).all(|y| roads_at.get(&(x, y)).is_none_or(|v| v.iter().all(|(q, hw)| (*q - *p).length() > hw + 0.5))))
            })
        };
        // what stands there already: each object's ground plan (buildings, junction plates,
        // stops; not trees or small things)
        let mut taken: Vec<Vec<DVec2>> = Vec::new();
        for (k, t) in &doc.tiles {
            for o in &t.tile.objects {
                let Some(m) = assets.object(&o.file) else { continue };
                let (w, d) = ((m.hi.x - m.lo.x) as f64, (m.hi.y - m.lo.y) as f64);
                if m.tree.is_some() || (w < 1.5 && d < 1.5) {
                    continue;
                }
                let at = tile_origin(*k) + DVec2::new(o.pos[0], o.pos[1]);
                let h = o.rot[0];
                let mid = DVec2::new(((m.lo.x + m.hi.x) * 0.5) as f64, ((m.lo.y + m.hi.y) * 0.5) as f64);
                let c = at + roads::right(h) * mid.x + roads::dir(h) * mid.y;
                taken.push(corners(c, h, w, d).to_vec());
            }
        }
        // the roads to line, each side
        let mut lines: Vec<(omsi_geometry::SplineCurve, f64, f64)> = Vec::new();
        for (k, id) in targets {
            let Some(sp) = doc.spline(*k, *id) else { continue };
            let Some(m) = assets.spline(&sp.file) else { continue };
            // (roads that carry traffic; a footway or a wall has no buildings of its own)
            if !m.joinable() || crate::editor::walk_ends::is_footway(&m) {
                continue;
            }
            lines.push((omsi_geometry::SplineCurve::from_map(sp, tile_origin(*k)), sp.length, m.half_width as f64));
        }
        if lines.is_empty() {
            return 0;
        }
        // the models, a tier read when one is wanted (the Korean packs first)
        let mut cands: Vec<Option<Vec<Cand>>> = vec![None; tiers.len()];
        let mut textured: HashMap<String, bool> = Default::default();
        let mut planned: Vec<(Cand, DVec2, f64, [DVec2; 4])> = Vec::new();
        for (c, len, hw) in &lines {
            let street = street_of(*hw);
            for side in [1.0, -1.0] {
                let mut s = 1.0;
                let mut want = wanted(street, rng.next());
                let mut misses = 0;
                while s < len - 4.0 {
                    // a model of the kind wanted, from the first tier that has one
                    let mut pick: Option<Cand> = None;
                    for (i, tier) in tiers.iter().enumerate() {
                        if cands[i].is_none() {
                            cands[i] = Some(self.building_cands(assets, tier, 60));
                        }
                        let all = cands[i].as_ref().unwrap();
                        let mut ok: Vec<&Cand> = suited(all, want);
                        ok.retain(|m| {
                            *textured.entry(m.rel.clone()).or_insert_with(|| {
                                let roots = assets.roots();
                                let Some(path) = roots.iter().map(|r| omsi_cfg::resolve_path(r, &m.rel)).find(|p| omsi_cfg::vfs::is_file(p)) else { return false };
                                crate::check::missing_textures(&path, false, &roots).is_empty()
                            })
                        });
                        if !ok.is_empty() {
                            pick = Some(ok[(rng.next() * ok.len() as f64) as usize % ok.len()].clone());
                            break;
                        }
                    }
                    let Some(m) = pick else {
                        // (none of this kind anywhere: another kind)
                        misses += 1;
                        if misses > 6 {
                            break;
                        }
                        want = wanted(street, rng.next());
                        continue;
                    };
                    // its front on the road at s .. s + its width, standing back from the edge
                    let at = (s + m.w * 0.5).min(*len);
                    let h = c.heading_at(at);
                    let n = roads::right(h) * side;
                    let face = roads::norm_deg(h + if side > 0.0 { 270.0 } else { 90.0 });
                    let back = setback(want) + rng.next() * 0.6;
                    let mid = c.point_at(at).truncate() + n * (hw + back + m.d * 0.5);
                    let q = corners(mid, face, m.w, m.d);
                    let on_map = doc.tiles.contains_key(&tile_of(mid)) && q.iter().all(|p| doc.tiles.contains_key(&tile_of(*p)));
                    let free = on_map && clear_of_roads(&samples(&q)) && !taken.iter().any(|t| overlap(&q, t)) && !planned.iter().any(|p| overlap(&q, &p.3));
                    if free && s + m.w <= *len {
                        planned.push((m.clone(), mid, face, q));
                        s += m.w + 1.0 + rng.next() * 2.0;
                        want = wanted(street, rng.next());
                        misses = 0;
                    } else {
                        s += 2.0;
                    }
                }
            }
        }
        if planned.is_empty() {
            return 0;
        }
        self.history.begin(fill_label());
        let mut n = 0;
        for (m, mid, face, q) in planned {
            let at = mid - roads::right(face) * m.mid.x - roads::dir(face) * m.mid.y;
            let k = tile_of(at);
            let Some(doc) = self.doc.as_mut() else { break };
            // (on a slope: down to the lowest ground under it, sunk into the slope rather than
            // standing on air on its lower side)
            let g0 = doc.ground(at);
            let low = samples(&q).iter().map(|p| doc.ground(*p)).fold(g0, f64::min) - g0;
            let low = if low < -0.05 { low } else { 0.0 };
            self.history.touch_tile(doc, k);
            let id = doc.new_id();
            let org = tile_origin(k);
            let o = MapObject { file: m.rel.clone(), id, pos: [at.x - org.x, at.y - org.y, low], rot: [face, 0.0, 0.0], ..Default::default() };
            let t = doc.tiles.get_mut(&k).unwrap();
            t.tile.objects.push(o);
            t.touch_content();
            n += 1;
        }
        self.history.touch_global(self.doc.as_ref().unwrap());
        self.history.commit();
        n
    }
}
