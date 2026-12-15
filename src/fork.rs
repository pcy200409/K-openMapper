//! A fork: one road splitting in two at a free end, a Y or a slip road leaving the road
//! (a motorway exit), made in one step. Two branch roads are laid side by side out of the
//! end, their kerbs meeting at a narrow gore so that nothing of one lies over the other (no
//! two roadways drawn on one another flicker), and the gap between the road's end and theirs
//! is filled by a junction plate of its own (see [`crate::junction::Options::fork`]): its
//! asphalt, kerbs and markings carried on from the roads, and an AI path for every lane, each
//! going on into the branch on its side, the blinker set for the branch that turns off.
//! The branches are short stubs: the Roads tool draws on from their free ends.

use glam::{DVec2, DVec3};

use crate::assets::Assets;
use crate::doc::{tile_origin, Document, TileKey};
use crate::editor::Editor;
use crate::i18n::tr;
use crate::roads::{self, Anchor, Seg};

/// How the road splits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    /// Both branches turn away, one each side.
    #[default]
    Y,
    /// The road goes on straight; a branch leaves it to the right.
    ExitRight,
    /// The road goes on straight; a branch leaves it to the left.
    ExitLeft,
}

/// What the fork tool lays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    pub shape: Shape,
    /// Between the two branches (degrees).
    pub angle: f64,
    /// How long each branch stub is (m).
    pub branch: f64,
    /// How long the fork's plate is, from the road's end to the branches' (m; 0: as long as
    /// a taper of 1 in 4 needs for the branches to come apart).
    pub length: f64,
    /// The slip road of an exit has the Roads tool's chosen road type (else the road's own).
    pub slip_type: bool,
}

impl Default for Params {
    fn default() -> Self {
        Params { shape: Shape::Y, angle: 30.0, branch: 30.0, length: 0.0, slip_type: true }
    }
}

/// The gap left between the two branches' kerbs where they start (m).
const GORE: f64 = 1.0;

/// Where a branch starts and how it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Branch {
    pub start: DVec2,
    pub heading: f64,
    pub half: f64,
}

/// The two branches out of a road end at `end` running `ahead` (its way on), the left one
/// `left` and the right one `right` metres wide each side of their middle: (the plate's
/// length, the left branch, the right branch).
pub fn layout(end: DVec2, ahead: f64, left: f64, right: f64, p: &Params) -> (f64, Branch, Branch) {
    let angle = p.angle.clamp(5.0, 90.0);
    // (across the way on, right of it positive: their middles, their headings)
    let (xl, xr, hl, hr) = match p.shape {
        Shape::Y => (-(left + GORE / 2.0), right + GORE / 2.0, ahead - angle / 2.0, ahead + angle / 2.0),
        Shape::ExitRight => (0.0, left + right + GORE, ahead, ahead + angle),
        Shape::ExitLeft => (-(left + right + GORE), 0.0, ahead - angle, ahead),
    };
    let apart = xl.abs().max(xr.abs());
    let length = if p.length > 0.5 { p.length.clamp(5.0, 150.0) } else { (apart * 4.0).clamp(15.0, 80.0) };
    let at = |x: f64| end + roads::dir(ahead) * length + roads::right(ahead) * x;
    (length, Branch { start: at(xl), heading: roads::norm_deg(hl), half: left }, Branch { start: at(xr), heading: roads::norm_deg(hr), half: right })
}

/// A road end: (tile, spline, at its end rather than its start, the point, the way on out
/// of it).
type RoadEnd = (TileKey, i64, bool, DVec3, f64);

/// A free road end near `p`, within its road's half width and a few metres more.
fn free_end_near(doc: &Document, assets: &mut Assets, p: DVec2) -> Option<RoadEnd> {
    let mut best: Option<(f64, RoadEnd)> = None;
    for (k, t) in &doc.tiles {
        let org = tile_origin(*k);
        for s in t.tile.splines.iter().filter(|s| !s.deleted && (s.prev_id == 0 || s.next_id == 0)) {
            let start = org + DVec2::new(s.pos[0], s.pos[1]);
            if (start - p).length() > s.length + 30.0 {
                continue;
            }
            let c = omsi_geometry::SplineCurve::from_map(s, org);
            for (free, q, at_end, on) in [(s.prev_id == 0, c.point_at(0.0), false, roads::norm_deg(s.heading + 180.0)), (s.next_id == 0, c.end_point(), true, roads::norm_deg(c.heading_at(s.length)))] {
                let d = (q.truncate() - p).length();
                if !free || d > 12.0 || best.as_ref().is_some_and(|b| d >= b.0) {
                    continue;
                }
                let Some(m) = assets.spline_wait(&s.file, 1000) else { continue };
                if !m.joinable() || m.is_track() || d > m.half_width as f64 + 4.0 {
                    continue;
                }
                best = Some((d, (*k, s.id, at_end, q, on)));
            }
        }
    }
    best.map(|b| b.1)
}

impl Editor {
    /// The fork tool's click: the road end nearest the cursor splits in two as `self.fork`
    /// says, the branches and the plate in one undo step.
    pub fn fork_click(&mut self, assets: &mut Assets) {
        let Some(c) = self.cursor else { return };
        let Some(doc) = self.doc.as_ref() else { return };
        let Some((k, id, at_end, end, ahead)) = free_end_near(doc, assets, c.truncate()) else {
            self.toast(tr("Press on a road's free end", "Нажмите на свободный конец дороги"));
            return;
        };
        let Some(trunk_file) = doc.spline(k, id).map(|s| s.file.clone()) else { return };
        let (Some(content), asphalt) = (self.content_dir.clone(), self.asphalt.clone()) else {
            self.error(tr("The fork's plate needs a content folder to be written into", "Для площадки развилки нужна папка контента"));
            return;
        };
        let p = self.fork;
        // (an exit's slip road: the road type chosen in the Roads tool, when it is one a
        // junction can join)
        let slip = self.road_type.clone().filter(|t| p.slip_type && p.shape != Shape::Y && !t.eq_ignore_ascii_case(&trunk_file)).filter(|t| assets.spline_wait(t, 3000).is_some_and(|m| m.joinable() && !m.is_track()));
        let (left_file, right_file) = match p.shape {
            Shape::Y => (trunk_file.clone(), trunk_file.clone()),
            Shape::ExitRight => (trunk_file.clone(), slip.unwrap_or_else(|| trunk_file.clone())),
            Shape::ExitLeft => (slip.unwrap_or_else(|| trunk_file.clone()), trunk_file.clone()),
        };
        let half = |f: &str, a: &mut Assets| a.spline_wait(f, 3000).map(|m| m.half_width as f64);
        let (Some(hl), Some(hr)) = (half(&left_file, assets), half(&right_file, assets)) else {
            self.error(tr("The road type could not be read", "Не удалось прочитать тип дороги"));
            return;
        };
        let (_, bl, br) = layout(end.truncate(), ahead, hl, hr, &p);
        if [bl, br].iter().any(|b| !doc.tiles.contains_key(&crate::doc::tile_of(b.start + roads::dir(b.heading) * p.branch))) {
            self.error(tr("The fork leaves the map: add tiles there first", "Развилка выходит за карту: сначала добавьте тайлы"));
            return;
        }
        let Some(doc) = self.doc.as_mut() else { return };
        self.history.begin(tr("Fork", "Развилка"));
        let keys: Vec<TileKey> = doc.tiles.keys().copied().collect();
        for key in keys {
            self.history.touch_tile(doc, key);
        }
        self.history.touch_global(doc);
        match self.fork_from(assets, (k, id, at_end, end, ahead), &p, &left_file, &right_file, (hl, hr), &content, asphalt.as_deref()) {
            Ok(_) => {
                self.history.commit();
                self.toast(tr("Fork made: draw on from the branches' ends with the Roads tool", "Развилка сделана: продолжайте дороги от концов ветвей инструментом «Дороги»"));
            }
            Err(e) => {
                // (no branches left without their plate)
                if let Some(doc) = self.doc.as_mut() {
                    self.history.rollback(doc);
                }
                self.error(e);
            }
        }
    }

    /// The branches and the plate of a fork out of the road end `trunk` (within a step
    /// begun by the caller): the branches' splines, left and right. On an error nothing of it
    /// is left.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fork_from(&mut self, assets: &mut Assets, trunk: RoadEnd, p: &Params, left_file: &str, right_file: &str, (hl, hr): (f64, f64), content: &std::path::Path, asphalt: Option<&std::path::Path>) -> Result<[(TileKey, i64); 2], String> {
        let (k, id, at_end, end, ahead) = trunk;
        let (_, bl, br) = layout(end.truncate(), ahead, hl, hr, p);
        let z = end.z;
        let mut arms = vec![crate::junction::Arm { key: k, id, at_end }];
        let mut laid: Vec<(TileKey, i64)> = Vec::new();
        let mut branches = Vec::new();
        for (b, file) in [(bl, left_file), (br, right_file)] {
            let Some(seg) = roads::straight(b.start, b.start + roads::dir(b.heading) * p.branch.clamp(5.0, 500.0)) else { continue };
            let Some(doc) = self.doc.as_ref() else { break };
            let z1 = if self.auto_terrain && !self.keep_height { doc.ground(seg.end()) } else { z };
            let start = Anchor { pos: DVec3::new(b.start.x, b.start.y, z), heading: b.heading, ..Default::default() };
            let pieces: Vec<Seg> = roads::split(&[seg], 50.0);
            let Some(made) = self.lay_road(assets, file, &pieces, z, z1, start, None, b.half) else { continue };
            arms.push(crate::junction::Arm { key: made[0].0, id: made[0].1, at_end: false });
            branches.push(*made.last().unwrap());
            laid.extend(made);
        }
        let Some(doc) = self.doc.as_mut() else { return Err(String::new()) };
        let unlay = |doc: &mut Document| {
            for (k, id) in &laid {
                if let Some(s) = doc.tiles.get_mut(k).and_then(|t| t.tile.splines.iter_mut().find(|s| s.id == *id)) {
                    s.deleted = true;
                }
            }
        };
        if arms.len() < 3 {
            unlay(doc);
            return Err(tr("The branches could not be laid", "Не удалось проложить ветви").to_string());
        }
        let ends: Vec<DVec3> = [end, DVec3::new(bl.start.x, bl.start.y, z), DVec3::new(br.start.x, br.start.y, z)].into();
        let centre = ends.iter().sum::<DVec3>() / 3.0;
        let opts = crate::junction::Options { fork: true, ..Default::default() };
        match crate::junction::make_with(doc, assets, content, asphalt, centre, &arms, &opts) {
            Ok(_) => Ok([branches[0], branches[1]]),
            Err(e) => {
                unlay(doc);
                Err(format!("{}: {e}", tr("The fork's plate could not be made", "Не удалось сделать площадку развилки")))
            }
        }
    }

    /// A Y where three roads end round `centre` (the Korean way, in place of a junction
    /// plate that would tangle): the one the other two leave from is forked, and each branch
    /// joined to its road by a curve. Whether it was made.
    pub(crate) fn fork_three(&mut self, assets: &mut Assets, centre: DVec2, within: f64) -> bool {
        let Some(doc) = self.doc.as_ref() else { return false };
        // the free road ends round it
        let mut ends: Vec<RoadEnd> = Vec::new();
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for s in t.tile.splines.iter().filter(|s| !s.deleted && (s.prev_id == 0 || s.next_id == 0)) {
                let Some(m) = assets.spline_wait(&s.file, 1000) else { continue };
                if !m.joinable() || m.is_track() {
                    continue;
                }
                let c = omsi_geometry::SplineCurve::from_map(s, org);
                for (free, q, at_end, on) in [(s.prev_id == 0, c.point_at(0.0), false, roads::norm_deg(s.heading + 180.0)), (s.next_id == 0, c.end_point(), true, roads::norm_deg(c.heading_at(s.length)))] {
                    if free && (q.truncate() - centre).length() <= within {
                        ends.push((*k, s.id, at_end, q, on));
                    }
                }
            }
        }
        if ends.len() != 3 {
            log::info!("osm: Y at {centre:.0?}: {} road ends round it, not 3", ends.len());
            return false;
        }
        let off = |a: f64, b: f64| (roads::norm_deg(a - b + 180.0) - 180.0).abs();
        let to = |a: &RoadEnd, b: DVec2| roads::heading_of(b - a.3.truncate());
        // the trunk: it heads for the other two, and they head back for it
        let score = |i: usize| {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let mid = (ends[j].3.truncate() + ends[k].3.truncate()) * 0.5;
            off(ends[i].4, to(&ends[i], mid)) + off(ends[j].4, to(&ends[j], ends[i].3.truncate())) + off(ends[k].4, to(&ends[k], ends[i].3.truncate()))
        };
        let t = (0..3).min_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap();
        let trunk = ends[t];
        let (mut a, mut b) = (ends[(t + 1) % 3], ends[(t + 2) % 3]);
        // (a the left branch's road: left of the way on out of the trunk)
        let side = |e: &RoadEnd| roads::right(trunk.4).dot(e.3.truncate() - trunk.3.truncate());
        if side(&a) > side(&b) {
            std::mem::swap(&mut a, &mut b);
        }
        let Some(file) = doc.spline(trunk.0, trunk.1).map(|s| s.file.clone()) else { return false };
        let file_of = |e: &RoadEnd| doc.spline(e.0, e.1).map(|s| s.file.clone()).unwrap_or_else(|| file.clone());
        let (fa, fb) = (file_of(&a), file_of(&b));
        let half = |f: &str, x: &mut Assets| x.spline_wait(f, 3000).map(|m| m.half_width as f64).unwrap_or(4.0);
        let (ha, hb) = (half(&fa, assets), half(&fb, assets));
        let Some(content) = self.content_dir.clone() else { return false };
        let asphalt = self.asphalt.clone();
        // (the branches part as the roads they lead to lie, seen from the trunk's end)
        let spread = off(to(&trunk, a.3.truncate()), to(&trunk, b.3.truncate()));
        let p = Params { shape: Shape::Y, angle: spread.clamp(10.0, 40.0), branch: 8.0, length: 0.0, slip_type: false };
        let made = match self.fork_from(assets, trunk, &p, &fa, &fb, (ha, hb), &content, asphalt.as_deref()) {
            Ok(m) => m,
            Err(e) => {
                log::info!("osm: Y at {centre:.0?}: {e}");
                return false;
            }
        };
        // each branch on to its road
        let mut joined = 0;
        for ((bk, bid), (e, f, h)) in made.into_iter().zip([(a, &fa, ha), (b, &fb, hb)]) {
            let Some(doc) = self.doc.as_ref() else { break };
            let Some(sp) = doc.spline(bk, bid) else { continue };
            let c = omsi_geometry::SplineCurve::from_map(sp, tile_origin(bk));
            let (p0, h0) = (c.end_point(), roads::norm_deg(c.heading_at(sp.length)));
            let Some(segs) = crate::reshape::fit(crate::reshape::End { pos: p0.truncate(), heading: Some(h0) }, crate::reshape::End { pos: e.3.truncate(), heading: Some(roads::norm_deg(e.4 + 180.0)) }) else { continue };
            let pieces = roads::split(&segs, 50.0);
            let start = Anchor { pos: p0, heading: h0, spline: Some((bk, bid, true)), ..Default::default() };
            let end = Anchor { pos: e.3, heading: e.4, spline: Some((e.0, e.1, e.2)), ..Default::default() };
            if self.lay_road(assets, f, &pieces, p0.z, e.3.z, start, Some(end), h).is_some() {
                joined += 1;
            }
        }
        log::info!("osm: Y at {centre:.0?} forked, {joined} of 2 branches joined to their roads");
        joined == 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::{add_spline, flat_map};

    /// A road of two lanes, one each way, 8 m wide.
    fn two_way() -> crate::assets::SplineModel {
        let lane = |x: f32, direction: i32| omsi_scenery::PathDef { kind: 0, start: [x, 0.0, 0.0], width: 3.0, direction, ..Default::default() };
        crate::assets::SplineModel {
            def: omsi_scenery::Spline {
                profiles: vec![omsi_scenery::SplineProfile {
                    texture: 0,
                    points: vec![omsi_scenery::SplineProfilePoint { x: -4.0, z: 0.0, ..Default::default() }, omsi_scenery::SplineProfilePoint { x: 4.0, z: 0.0, ..Default::default() }],
                }],
                paths: vec![lane(2.0, 0), lane(-2.0, 1)],
                ..Default::default()
            },
            materials: Vec::new(),
            half_width: 4.0,
        }
    }

    /// A click by a road's free end lays two branches and a fork plate between, in one undo
    /// step: the plate says it is a fork, its paths lead into both branches and none from one
    /// branch into the other.
    #[test]
    fn a_click_on_a_road_end_splits_it_in_two_in_one_step() {
        let roots = crate::doc::tests::scratch("fork-tool");
        let content = roots.content.clone();
        std::fs::create_dir_all(content.join("Sceneryobjects")).unwrap();
        let mut assets = Assets::new(roots.omsi.clone(), content.clone());
        assets.splines.insert("splines\\road.sli".into(), crate::assets::Slot::Ready(std::sync::Arc::new(two_way())));
        let mut doc = flat_map(1);
        doc.dir = content.join("maps").join("fork");
        // (north from (100, 50) to (100, 90))
        add_spline(&mut doc, (0, 0), 3, 100.0, 50.0, 0.0, 40.0, 0, 0);
        let mut ed = Editor::default();
        ed.content_dir = Some(content.clone());
        ed.follow_ground = false;
        ed.open(doc);
        ed.set_tool(crate::editor::Tool::Roads);
        ed.fork_tool = true;
        ed.cursor = Some(DVec3::new(101.0, 89.0, 0.0));
        ed.fork_click(&mut assets);
        let doc = ed.doc.as_ref().unwrap();
        let t = &doc.tiles[&(0, 0)].tile;
        let plates: Vec<_> = t.objects.iter().filter(|o| o.file.contains("junction_")).collect();
        assert_eq!(plates.len(), 1, "{:?}", t.objects);
        assert_eq!(t.splines.iter().filter(|s| !s.deleted).count(), 3);
        let (len, l, r) = layout(DVec2::new(100.0, 90.0), 0.0, 4.0, 4.0, &Params::default());
        for b in [l, r] {
            let s = t.splines.iter().find(|s| s.id != 3 && (DVec2::new(s.pos[0], s.pos[1]) - b.start).length() < 1e-6).expect("a branch starts there");
            assert!((roads::norm_deg(s.heading - b.heading + 180.0) - 180.0).abs() < 1e-6);
        }
        assert!(len > 10.0);
        // (the plate: a fork, paths into both branches and back, blinking each its way)
        let sco = std::fs::read(omsi_cfg::resolve_path(&content, &plates[0].file)).unwrap();
        let sco = omsi_cfg::decode_text(&sco);
        assert!(sco.contains("fork=1"), "{sco}");
        let mut blinkers = std::collections::BTreeSet::new();
        let lines: Vec<&str> = sco.lines().map(str::trim).collect();
        for (i, _) in lines.iter().enumerate().filter(|(_, l)| **l == "[path]") {
            if lines[i + 9] == "0" {
                blinkers.insert(lines[i + 12].to_string());
            }
        }
        assert_eq!(blinkers, ["0", "2", "3"].into_iter().map(String::from).collect(), "in: right and left; back: none");
        // (made again, as when a road of it moves: still a fork, its branches where they were)
        let before: Vec<[f64; 3]> = t.splines.iter().filter(|s| !s.deleted).map(|s| s.pos).collect();
        assert_eq!(ed.remake_all_junctions(), 1);
        ed.tick(&mut assets, 0.0, false);
        let doc = ed.doc.as_ref().unwrap();
        let t = &doc.tiles[&(0, 0)].tile;
        let plates: Vec<_> = t.objects.iter().filter(|o| o.file.contains("junction_")).collect();
        assert_eq!(plates.len(), 1);
        let sco = omsi_cfg::decode_text(&std::fs::read(omsi_cfg::resolve_path(&content, &plates[0].file)).unwrap());
        assert!(sco.contains("fork=1"));
        let after: Vec<[f64; 3]> = t.splines.iter().filter(|s| !s.deleted).map(|s| s.pos).collect();
        assert_eq!(after, before);
        // (one step undoes all of it)
        ed.undo();
        ed.undo();
        let doc = ed.doc.as_ref().unwrap();
        let t = &doc.tiles[&(0, 0)].tile;
        assert_eq!(t.splines.iter().filter(|s| !s.deleted).count(), 1);
        assert!(!t.objects.iter().any(|o| o.file.contains("junction_")));
    }

    /// A Y: the branches start side by side a gore apart, turned half the angle each way;
    /// an exit: the road goes on straight and the slip road starts beside it.
    #[test]
    fn branches_start_side_by_side_a_gore_apart() {
        let p = Params { angle: 30.0, ..Default::default() };
        let (len, l, r) = layout(DVec2::ZERO, 0.0, 4.0, 4.0, &p);
        assert!(len >= 15.0, "{len}");
        assert!((l.start - DVec2::new(-4.5, len)).length() < 1e-9 && (r.start - DVec2::new(4.5, len)).length() < 1e-9, "{l:?} {r:?}");
        assert_eq!((l.heading, r.heading), (345.0, 15.0));
        let (len, main, slip) = layout(DVec2::ZERO, 90.0, 5.0, 3.0, &Params { shape: Shape::ExitRight, angle: 20.0, ..Default::default() });
        assert!((main.start - DVec2::new(len, 0.0)).length() < 1e-9, "{main:?}");
        // (east, its right is south)
        assert!((slip.start - DVec2::new(len, -9.0)).length() < 1e-9, "{slip:?}");
        assert_eq!((main.heading, slip.heading), (90.0, 110.0));
        // (the kerbs do not meet anywhere along the branches: they part from the gore on)
        for d in [0.0, 5.0, 20.0] {
            let inner_main = main.start + roads::dir(main.heading) * d + roads::right(main.heading) * main.half;
            let inner_slip = slip.start + roads::dir(slip.heading) * d - roads::right(slip.heading) * slip.half;
            assert!((inner_main - inner_slip).length() >= GORE - 1e-9, "{d}");
        }
    }
}

