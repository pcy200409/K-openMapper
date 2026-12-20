//! Objects with lanes of their own (a signal cube: one short `[path]` the light holds back)
//! set into the lanes about them, as OMSI 2's editor sets them with Ctrl: one of the object's
//! path ends put on a lane end near the cursor, the object turned so its path goes on the way
//! that lane does. A Korean junction is built so: the approach road stops at the stop line,
//! a cube's 1 m path fills the gap to the lanes through the junction, and both its ends meet
//! a lane end to the centimetre (three quarters and more of the cubes of Yulcheon, Uirim,
//! Jinju and Namcheon). With no lane end near, the object stands on the nearest lane, along
//! its traffic.

use super::*;
use crate::lanes::{object_path_curve, LaneTip};
use crate::place::Pose;

/// Where an object stands set into the lanes, and what the view draws to show it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LaneSnap {
    /// The object's position (world; its height as the map's own, see `place_object`).
    pub pos: DVec3,
    pub heading: f64,
    /// The lane end (or lane point) it was set on.
    pub on: DVec3,
}

/// One end of one of the object's own paths, in its own frame.
struct OwnEnd {
    pos: DVec3,
    /// Out of the path through this end (ground plane).
    out: DVec2,
    kind: i32,
    /// Traffic leaves the path here, comes into it here.
    leaves: bool,
    enters: bool,
}

fn own_ends(model: &crate::assets::ObjectModel) -> Vec<OwnEnd> {
    let mut v = Vec::new();
    for p in &model.paths {
        let c = object_path_curve(p);
        if !(c.length > 0.05) {
            continue;
        }
        let d = 0.25_f64.min(c.length * 0.5);
        let (a0, a1) = (c.point_at(0.0), c.point_at(d));
        let (b1, b0) = (c.point_at(c.length - d), c.point_at(c.length));
        // (direction 0: along the path, 1: against it, 2: both ways)
        let (fwd, back) = (p.direction != 1, p.direction != 0);
        v.push(OwnEnd { pos: a0, out: (a0 - a1).truncate(), kind: p.kind, leaves: back, enters: fwd });
        v.push(OwnEnd { pos: b0, out: (b0 - b1).truncate(), kind: p.kind, leaves: fwd, enters: back });
    }
    v
}

/// The middle of the object's first path of `kind` (its own frame) and the way it runs there.
fn own_middle(model: &crate::assets::ObjectModel) -> Option<(DVec3, DVec2, i32, i32)> {
    let p = model.paths.iter().find(|p| p.kind == 0).or(model.paths.first())?;
    let c = object_path_curve(p);
    if !(c.length > 0.05) {
        return None;
    }
    let m = c.length * 0.5;
    let e = 0.25_f64.min(m);
    Some((c.point_at(m), (c.point_at(m + e) - c.point_at(m - e)).truncate(), p.kind, p.direction))
}

/// The world offset of a point `local` of an object turned `heading` (and not tilted).
fn turned(local: DVec3, heading: f64) -> DVec3 {
    Pose::of_object(DVec3::ZERO, [heading, 0.0, 0.0]).rot.transform_vector3(local.as_vec3()).as_dvec3()
}

/// The heading that turns the object's own way `local` (ground plane) to `world`.
fn heading_turning(local: DVec2, world: DVec2) -> f64 {
    let probe = turned(DVec3::new(local.x, local.y, 0.0), 0.0).truncate();
    roads::norm_deg(roads::heading_of(world) - roads::heading_of(probe))
}

/// Traffic leaves the lane through tip `t`, comes into it through it.
fn tip_flow(t: &LaneTip) -> (bool, bool) {
    let (fwd, back) = (t.direction != 1, t.direction != 0);
    if t.at_end { (fwd, back) } else { (back, fwd) }
}

/// Whether an object with these paths is set into the lanes (rather than turned to face a road).
pub(crate) fn takes_lanes(model: &crate::assets::ObjectModel) -> bool {
    !model.paths.is_empty() && model.helpers.is_empty() && model.tree.is_none()
}

/// The object `model` set into the lanes near `near` (ground plane): a path end of it on a
/// lane end within `reach` m of where it stands, else along the nearest lane of its kind
/// within `reach`. `skip`: the object itself, already on the map.
pub(crate) fn lane_snap(doc: &Document, assets: &mut Assets, model: &crate::assets::ObjectModel, near: DVec2, reach: f64, skip: Option<(TileKey, i64)>) -> Option<LaneSnap> {
    let ends = own_ends(model);
    if ends.is_empty() {
        return None;
    }
    let size = ends.iter().map(|e| e.pos.truncate().length()).fold(0.0_f64, f64::max);
    let tips = crate::lanes::tips_skipping(doc, assets, near, reach + size, skip);
    let mut best: Option<(f64, LaneSnap)> = None;
    for t in &tips {
        let into = if t.at_end { -t.along } else { t.along }.truncate();
        if into.length() < 1e-9 {
            continue;
        }
        let (t_leaves, t_enters) = tip_flow(t);
        for e in ends.iter().filter(|e| e.kind == t.kind && e.out.length() > 1e-9) {
            // (traffic goes on from one into the other)
            if !((e.leaves && t_enters) || (e.enters && t_leaves)) {
                continue;
            }
            let heading = heading_turning(e.out, into);
            let pos = t.pos - turned(e.pos, heading);
            let d = (pos.truncate() - near).length();
            if d <= reach && best.map(|b| d < b.0).unwrap_or(true) {
                best = Some((d, LaneSnap { pos, heading, on: t.pos }));
            }
        }
    }
    if let Some((_, s)) = best {
        return Some(s);
    }
    // no lane end near: along the nearest lane, with its traffic
    let (mid, way, kind, own_dir) = own_middle(model)?;
    let (lanes, _) = crate::lanes::near_skipping(doc, assets, near, reach + 10.0, skip);
    let (q, h, _, _, dir) = lanes
        .iter()
        .filter(|l| l.kind == kind)
        .filter_map(|l| l.nearest(near).map(|n| (n.0, n.1, n.2, n.3, l.direction)))
        .filter(|n| n.2 <= reach)
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
    let flow = if dir == 1 { roads::norm_deg(h + 180.0) } else { h };
    let along = roads::dir(flow);
    // (an object path laid against its own direction runs the other way round)
    let way = if own_dir == 1 { -way } else { way };
    let heading = heading_turning(way, along);
    Some(LaneSnap { pos: q - turned(mid, heading), heading, on: q })
}

/// Where an object with lanes of its own stands (position, heading) so traffic leaving a lane
/// at `at` goes on into it: the end of its car path that traffic comes into put on `at`, the
/// path going on the way `into` points (out of the lane, on ahead).
pub(super) fn set_after(model: &crate::assets::ObjectModel, at: DVec3, ahead: DVec2) -> Option<(DVec3, f64)> {
    let e = own_ends(model).into_iter().find(|e| e.kind == 0 && e.enters && e.out.length() > 1e-9)?;
    // (that end's outside points back into the lane)
    let heading = heading_turning(e.out, -ahead);
    Some((at - turned(e.pos, heading), heading))
}

impl Editor {
    /// The selected free objects with lanes of their own set into the lanes about them (see
    /// `lane_snap`), one undo step. How many were set.
    pub fn snap_selected_to_lanes(&mut self, assets: &mut Assets) -> usize {
        let sels = self.selection();
        let reach = (self.align_reach * 0.48).max(3.0);
        let Some(doc) = self.doc.as_ref() else { return 0 };
        let mut moves: Vec<(selection::Origin, LaneSnap, bool)> = Vec::new();
        for s in &sels {
            let Sel::Object(k, id) = *s else { continue };
            let Some(o) = doc.object(k, id).filter(|o| o.parent_id.is_none()) else { continue };
            let Some(model) = assets.object(&o.file) else { continue };
            if !takes_lanes(&model) {
                continue;
            }
            let world = doc.object_world(k, o, model.abs_height);
            let Some(snap) = lane_snap(doc, assets, &model, world.truncate(), reach, Some((k, id))) else { continue };
            let Some(from) = selection::origin_of(doc, *s) else { continue };
            moves.push((from, snap, model.abs_height));
        }
        if moves.is_empty() {
            return 0;
        }
        let Some(doc) = self.doc.as_mut() else { return 0 };
        self.history.begin(tr("Set into the lanes", "Вставить в полосы"));
        let mut now = Vec::new();
        for (from, snap, abs) in &moves {
            let deg = roads::norm_deg(snap.heading - from.heading);
            let moved = selection::transform(doc, &mut self.history, &[*from], from.pos, deg, snap.pos.truncate() - from.pos);
            for s in &moved {
                if let Sel::Object(k, id) = *s {
                    let ground = doc.ground(snap.pos.truncate());
                    if let Some(o) = doc.object_mut(k, id) {
                        o.rot[0] = snap.heading;
                        o.pos[2] = if *abs { snap.pos.z } else { let up = snap.pos.z - ground; if up.abs() > 0.05 { up } else { 0.0 } };
                    }
                    doc.tiles.get_mut(&k).map(|t| t.touch_content());
                }
            }
            now.extend(moved);
        }
        self.history.commit();
        let n = moves.len();
        self.set_selection(now);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::{add_spline, flat_map};

    /// A road north from (100, 100) to (100, 150), and from (100, 151) on the lanes through a
    /// junction: a 1 m gap at the stop line, as Korean junctions leave it for a signal cube.
    /// Its lanes: 1.75 m right of the line going north, 1.75 m left going south.
    struct Junction {
        dir: std::path::PathBuf,
        ed: Editor,
        assets: Assets,
        lib: crate::library::Library,
    }

    const CUBE: &str = "Sceneryobjects\\Cube\\Main.sco";

    fn junction(name: &str) -> Junction {
        let dir = std::env::temp_dir().join(format!("openmapper-lane-snap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Splines")).unwrap();
        std::fs::create_dir_all(dir.join("Sceneryobjects").join("Cube")).unwrap();
        std::fs::write(
            dir.join("Splines").join("road.sli"),
            "[texture]\r\na.bmp\r\n[profile]\r\n0\r\n[profilepnt]\r\n-4\r\n0\r\n0\r\n0.2\r\n[profilepnt]\r\n4\r\n0\r\n1\r\n0.2\r\n[path]\r\n0\r\n1.75\r\n0\r\n3\r\n0\r\n[path]\r\n0\r\n-1.75\r\n0\r\n3\r\n1\r\n",
        )
        .unwrap();
        // (KOR_CrossSet_Custom's Main.sco: an editor-only cube, a light, one 1 m path through it)
        std::fs::write(
            dir.join("Sceneryobjects").join("Cube").join("Main.sco"),
            "[onlyeditor]\r\n\r\n[absheight]\r\n\r\n[traffic_lights_group]\r\n100\r\n\r\n[traffic_light]\r\nMain1\r\n\r\n[path]\r\n0\r\n-0.5\r\n0.8\r\n0\r\n0\r\n1\r\n0\r\n0\r\n0\r\n2.5\r\n0\r\n1\r\n\r\n[use_traffic_light]\r\n0\r\n",
        )
        .unwrap();
        let mut doc = flat_map(1);
        add_spline(&mut doc, (0, 0), 1, 100.0, 100.0, 0.0, 50.0, 0, 0);
        add_spline(&mut doc, (0, 0), 2, 100.0, 151.0, 0.0, 20.0, 0, 0);
        let mut ed = Editor::default();
        ed.open(doc);
        ed.set_tool(Tool::Objects);
        ed.object_type = Some(CUBE.into());
        let mut assets = Assets::new(dir.clone(), dir.clone());
        assert!(assets.spline_wait("Splines\\road.sli", 5000).is_some(), "the road is read");
        let cube = assets.object_wait(CUBE, 5000).expect("the cube is read");
        assert_eq!(cube.paths.len(), 1);
        assert!(takes_lanes(&cube), "a cube with a path of its own is set into the lanes");
        Junction { dir, ed, assets, lib: crate::library::Library::default() }
    }

    impl Drop for Junction {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The lane ends about the junction (world): all of them, and the roads' alone (the
    /// cube's own are the rest; set into the gap they lie on the roads' to the millimetre).
    fn ends(j: &mut Junction, id: i64) -> (Vec<DVec3>, Vec<DVec3>) {
        let doc = j.ed.doc.as_ref().unwrap();
        let all = crate::lanes::tips_skipping(doc, &mut j.assets, DVec2::new(125.0, 125.0), 100.0, None);
        let roads = crate::lanes::tips_skipping(doc, &mut j.assets, DVec2::new(125.0, 125.0), 100.0, Some(((0, 0), id)));
        assert_eq!(all.len(), roads.len() + 2, "the cube's path has two ends");
        (all.iter().map(|t| t.pos).collect(), roads.iter().map(|t| t.pos).collect())
    }

    fn placed(j: &mut Junction, at: DVec3) -> (i64, MapObject) {
        j.ed.cursor = Some(at);
        j.ed.place_now(&mut j.assets, &j.lib);
        let doc = j.ed.doc.as_ref().unwrap();
        let o = doc.tiles[&(0, 0)].tile.objects.last().expect("the cube is placed").clone();
        (o.id, o)
    }

    /// A cube's path end and a road's lane end both lie on `p` (to the centimetre).
    fn meets(all: &[DVec3], roads: &[DVec3], p: DVec2) -> bool {
        let at = |v: &[DVec3]| v.iter().filter(|q| (q.truncate() - p).length() < 0.01).count();
        at(roads) >= 1 && at(all) > at(roads)
    }

    /// Put down near the stop line, the cube fills the gap: its path's ends on the approach
    /// lane's end and the junction lane's start, to the centimetre, facing north, at the
    /// lanes' height.
    #[test]
    fn a_signal_cube_fills_the_gap_at_the_stop_line() {
        let mut j = junction("north");
        let (id, o) = placed(&mut j, DVec3::new(101.2, 149.6, 0.0));
        assert!(o.rot[0].abs() < 0.01 || (o.rot[0] - 360.0).abs() < 0.01, "facing north: {:?}", o.rot);
        assert!((o.pos[0] - 101.75).abs() < 0.01 && (o.pos[1] - 150.5).abs() < 0.01, "in the gap: {:?}", o.pos);
        let (own, roads) = ends(&mut j, id);
        assert!(meets(&own, &roads, DVec2::new(101.75, 150.0)), "on the approach lane's end: {own:?}");
        assert!(meets(&own, &roads, DVec2::new(101.75, 151.0)), "on the junction lane's start: {own:?}");
        assert!(own.iter().all(|p| p.z.abs() < 0.01), "at the lanes' height (the lanes lie at 0): {own:?}");
    }

    /// "Signal cubes" on the road's end at the stop line: a cube on the one lane leaving it,
    /// the turn-across one of the set of the cube chosen last, in the gap as Ctrl sets it; a
    /// second time none.
    #[test]
    fn a_row_of_cubes_goes_on_the_lanes_leaving_the_road_end() {
        let mut j = junction("row");
        std::fs::copy(j.dir.join("Sceneryobjects").join("Cube").join("Main.sco"), j.dir.join("Sceneryobjects").join("Cube").join("Main_Left.sco")).unwrap();
        let (n, there) = j.ed.cubes_at_road_end(&mut j.assets, (0, 0), 1, DVec2::new(100.0, 148.0), true);
        assert_eq!((n, there), (1, 0));
        let o = j.ed.doc.as_ref().unwrap().tiles[&(0, 0)].tile.objects.last().unwrap().clone();
        assert_eq!(o.file, "Sceneryobjects\\Cube\\Main_Left.sco");
        assert!((o.pos[0] - 101.75).abs() < 0.01 && (o.pos[1] - 150.5).abs() < 0.01, "in the gap: {:?}", o.pos);
        assert!(o.rot[0].abs() < 0.01 || (o.rot[0] - 360.0).abs() < 0.01, "facing north: {:?}", o.rot);
        assert_eq!(j.ed.cubes_at_road_end(&mut j.assets, (0, 0), 1, DVec2::new(100.0, 148.0), true), (0, 1));
        j.ed.undo();
        assert!(j.ed.doc.as_ref().unwrap().tiles[&(0, 0)].tile.objects.is_empty());
    }

    /// The lane going the other way takes a cube turned round, its traffic going on through it.
    #[test]
    fn a_cube_on_the_lane_going_south_is_turned_round() {
        let mut j = junction("south");
        let (id, o) = placed(&mut j, DVec3::new(98.6, 150.7, 0.0));
        assert!((o.rot[0] - 180.0).abs() < 0.01, "facing south: {:?}", o.rot);
        let (own, roads) = ends(&mut j, id);
        assert!(meets(&own, &roads, DVec2::new(98.25, 151.0)) && meets(&own, &roads, DVec2::new(98.25, 150.0)), "{own:?}");
    }

    /// Far from a lane end the cube stands on the nearest lane, along its traffic; Shift puts
    /// it down where it is.
    #[test]
    fn away_from_lane_ends_it_stands_along_a_lane_and_shift_puts_it_freely() {
        let mut j = junction("along");
        let (_, o) = placed(&mut j, DVec3::new(101.0, 125.0, 0.0));
        assert!((o.pos[0] - 101.75).abs() < 0.01 && (o.pos[1] - 125.0).abs() < 0.6, "on the lane: {:?}", o.pos);
        assert!(o.rot[0].abs() < 0.01, "{:?}", o.rot);
        j.ed.shift_held = true;
        let (_, o) = placed(&mut j, DVec3::new(101.0, 149.0, 0.0));
        assert!((o.pos[0] - 101.0).abs() < 1e-6 && (o.pos[1] - 149.0).abs() < 1e-6, "where it was put: {:?}", o.pos);
    }

    /// With lining up switched off a cube goes down where it is put, unless Ctrl is held, as
    /// in OMSI 2's editor.
    #[test]
    fn ctrl_sets_a_cube_into_the_lanes_with_lining_up_off() {
        let mut j = junction("ctrl");
        j.ed.align_to_road = false;
        // (the free one well away from the stop line: a path end of it is a lane end too)
        let (_, o) = placed(&mut j, DVec3::new(101.2, 120.0, 0.0));
        assert!((o.pos[0] - 101.2).abs() < 1e-6 && (o.pos[1] - 120.0).abs() < 1e-6, "free: {:?}", o.pos);
        j.ed.ctrl_held = true;
        let (_, o) = placed(&mut j, DVec3::new(101.2, 149.6, 0.0));
        assert!((o.pos[0] - 101.75).abs() < 0.01 && (o.pos[1] - 150.5).abs() < 0.01, "set into the gap: {:?}", o.pos);
    }

    /// A cube already on the map, put down roughly by hand, is set into the lane ends by the
    /// menu's command (one undo step).
    #[test]
    fn the_menu_sets_a_cube_on_the_map_into_the_lane_ends() {
        let mut j = junction("menu");
        j.ed.shift_held = true;
        let (id, _) = placed(&mut j, DVec3::new(101.3, 150.2, 0.0));
        j.ed.shift_held = false;
        if let Some(o) = j.ed.doc.as_mut().unwrap().object_mut((0, 0), id) {
            o.rot[0] = 25.0;
        }
        j.ed.select(Some(Sel::Object((0, 0), id)));
        assert_eq!(j.ed.snap_selected_to_lanes(&mut j.assets), 1);
        let (own, roads) = ends(&mut j, id);
        assert!(meets(&own, &roads, DVec2::new(101.75, 150.0)) && meets(&own, &roads, DVec2::new(101.75, 151.0)), "{own:?}");
        j.ed.undo();
        let o = j.ed.doc.as_ref().unwrap().object((0, 0), id).unwrap().clone();
        assert!((o.pos[0] - 101.3).abs() < 1e-6 && (o.rot[0] - 25.0).abs() < 1e-6, "undone: {:?} {:?}", o.pos, o.rot);
    }

    /// A cube put down facing north beside an east-west road's stop line, taken with G and
    /// Ctrl held, is turned and set into the gap. The heading test of the moves of other
    /// things (within 45 degrees) took it for none before.
    #[test]
    fn g_with_ctrl_sets_a_cube_turned_the_wrong_way_into_the_lanes() {
        let mut j = junction("grab");
        // (the road east from (100, 100) to (150, 100), the junction lanes from (151, 100))
        {
            let doc = j.ed.doc.as_mut().unwrap();
            let t = doc.tiles.get_mut(&(0, 0)).unwrap();
            for s in t.tile.splines.iter_mut() {
                s.heading = 90.0;
                if s.id == 2 {
                    s.pos = [151.0, 100.0, 0.0];
                }
            }
            t.touch_content();
        }
        j.ed.shift_held = true;
        let (id, o) = placed(&mut j, DVec3::new(150.4, 97.0, 0.0));
        assert!(o.rot[0].abs() < 1e-9, "put down facing north: {:?}", o.rot);
        j.ed.shift_held = false;
        j.ed.snap_grid = false;
        j.ed.set_tool(Tool::Select);
        j.ed.select(Some(Sel::Object((0, 0), id)));
        j.ed.cursor = Some(DVec3::new(150.4, 97.0, 0.0));
        assert!(j.ed.grab_begin((0.0, 0.0)));
        j.ed.ctrl_held = true;
        j.ed.grab_follow_with(Some(&mut j.assets), DVec3::new(150.4, 98.5, 0.0), (1.0, 1.0));
        assert!(j.ed.grab_confirm());
        let o = j.ed.doc.as_ref().unwrap().object((0, 0), id).unwrap().clone();
        assert!((o.rot[0] - 90.0).abs() < 0.01, "turned east: {:?}", o.rot);
        // (east: the lane right of the line is 1.75 m south of it)
        let (all, roads) = ends(&mut j, id);
        assert!(meets(&all, &roads, DVec2::new(150.0, 98.25)) && meets(&all, &roads, DVec2::new(151.0, 98.25)), "{all:?}");
    }
}
