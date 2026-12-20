//! The lanes through a junction from its signal cubes, laid at one go as a person lays them
//! with AI paths, two clicks each: from the end of a cube's path to the start of a lane
//! leaving the junction. A Korean junction is built so (KOR_CrossSet_Custom and its like):
//! each lane at the stop line has a cube whose light holds it, and invisible streets go on
//! from the cube - straight on to the lane across, a turn from the cube of the turning lane
//! (`Main_Left`, `Side_Left`) to the inner lane of the road on that side, and the turn into
//! the near side road from the cube of the kerb lane, to that road's outer lane.

use super::*;
use crate::lanes::LaneEnd;

/// What a person lays them with when no AI path type is chosen.
const INVIS: &str = "Splines\\Marcel\\invis_street.sli";

/// One cube's lane, where its traffic leaves it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CubeExit {
    pub pos: DVec3,
    /// The way its traffic goes on.
    pub heading: f64,
    /// Its light is for the turn across the other traffic (`_Left` on a right-hand map).
    pub across: bool,
}

/// A lane leaving the junction, where traffic comes into it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Exit {
    pub pos: DVec3,
    /// Away from the lane (as [`LaneEnd`]): its traffic goes the other way.
    pub heading: f64,
}

impl Exit {
    fn way(&self) -> f64 {
        roads::norm_deg(self.heading + 180.0)
    }
}

/// Whether a cube's file names the turn across the traffic: the left turn on a right-hand map,
/// the right turn on a left-hand one.
pub(crate) fn turns_across(file: &str, left_hand: bool) -> bool {
    let name = file.rsplit('\\').next().unwrap_or(file).to_ascii_lowercase();
    let stem = name.trim_end_matches(".sco");
    let word = if left_hand { "right" } else { "left" };
    stem.contains(word) || stem.ends_with(if left_hand { "_r" } else { "_l" })
}

/// Which exit each cube in `chosen` is joined to (cube, exit), from all the cubes about and the
/// lanes leaving the junction. Cubes go together by approach: the same way, their ends at one
/// stop line; on it the kerb lane's cube is the one farthest to the kerb side that does not
/// turn across.
pub(crate) fn plan(cubes: &[CubeExit], chosen: &[usize], exits: &[Exit], left_hand: bool) -> Vec<(usize, usize)> {
    // (+1: the kerb side and the turn into it are to the right on a right-hand map)
    let side = if left_hand { -1.0 } else { 1.0 };
    let mut out = Vec::new();
    for &i in chosen {
        let c = cubes[i];
        let (fwd, right) = (roads::dir(c.heading), roads::right(c.heading));
        let lat = |p: DVec3| (p - c.pos).truncate().dot(right);
        let ahead = |p: DVec3| (p - c.pos).truncate().dot(fwd);
        let dist = |p: DVec3| (p - c.pos).truncate().length();
        // (the lanes of a road leaving, nearest first: by how far ahead, to half a metre, then
        // the nearest place on each)
        let order = |a: &Exit, b: &Exit| ((ahead(a.pos) / 0.5).round() as i64).cmp(&((ahead(b.pos) / 0.5).round() as i64)).then(dist(a.pos).total_cmp(&dist(b.pos)));
        // its approach: the cubes going its way with their ends on its stop line
        let group: Vec<usize> = (0..cubes.len())
            .filter(|&j| roads::signed_deg(cubes[j].heading - c.heading).abs() < 10.0 && ahead(cubes[j].pos).abs() < 3.0 && lat(cubes[j].pos).abs() < 30.0)
            .collect();
        let turn = |e: &Exit| roads::signed_deg(e.way() - c.heading) * side;
        let near: Vec<usize> = (0..exits.len()).filter(|&j| ahead(exits[j].pos) > 1.0 && (exits[j].pos - c.pos).truncate().length() < 90.0).collect();
        if c.across {
            // the turning lanes, from the inner one, to the lanes of the road on that side,
            // from its inner one (the nearest ahead)
            let mut turning: Vec<usize> = group.iter().copied().filter(|&j| cubes[j].across).collect();
            turning.sort_by(|&a, &b| (lat(cubes[a].pos) * side).total_cmp(&(lat(cubes[b].pos) * side)));
            let rank = turning.iter().position(|&j| j == i).unwrap_or(0);
            let mut to: Vec<usize> = near.iter().copied().filter(|&j| (-150.0..-30.0).contains(&turn(&exits[j]))).collect();
            to.sort_by(|&a, &b| order(&exits[a], &exits[b]));
            // (one lane each: the nearest place on it, not its joints farther on)
            to.dedup_by(|a, b| (ahead(exits[*a].pos) - ahead(exits[*b].pos)).abs() < 0.3);
            if let Some(&j) = to.get(rank).or(to.last()) {
                out.push((i, j));
            }
            continue;
        }
        // straight on: the lane across most nearly in line with it
        let on = near
            .iter()
            .copied()
            .filter(|&j| turn(&exits[j]).abs() < 30.0 && ahead(exits[j].pos) > 5.0 && lat(exits[j].pos).abs() < 6.0)
            .min_by(|&a, &b| (lat(exits[a].pos).abs() * 10.0 + ahead(exits[a].pos)).total_cmp(&(lat(exits[b].pos).abs() * 10.0 + ahead(exits[b].pos))));
        if let Some(j) = on {
            out.push((i, j));
        }
        // the kerb lane also turns into the near side road, to its outer lane
        let kerb = group.iter().copied().filter(|&j| !cubes[j].across).max_by(|&a, &b| (lat(cubes[a].pos) * side).total_cmp(&(lat(cubes[b].pos) * side)));
        if kerb == Some(i) {
            let to = near
                .iter()
                .copied()
                .filter(|&j| (30.0..150.0).contains(&turn(&exits[j])))
                .min_by(|&a, &b| order(&exits[a], &exits[b]));
            if let Some(j) = to {
                out.push((i, j));
            }
        }
    }
    out
}

impl Editor {
    /// From the selected signal cubes (objects with lanes of their own), the lanes through the
    /// junction to the lanes leaving it, laid with the AI path type (an invisible street when
    /// none is chosen), one undo step. Ways already laid are left. (laid, already there).
    pub fn link_selected_cubes(&mut self, assets: &mut Assets) -> (usize, usize) {
        let Some(doc) = self.doc.as_ref() else { return (0, 0) };
        let left_hand = doc.global.left_hand_traffic;
        let picked: Vec<(TileKey, i64)> = self.selection().iter().filter_map(|s| if let Sel::Object(k, id) = *s { Some((k, id)) } else { None }).collect();
        let is_cube = |assets: &mut Assets, k: TileKey, id: i64| doc.object(k, id).and_then(|o| assets.object(&o.file)).map(|m| path_snap::takes_lanes(&m)).unwrap_or(false);
        let chosen_objects: Vec<(TileKey, i64)> = picked.into_iter().filter(|&(k, id)| is_cube(assets, k, id)).collect();
        if chosen_objects.is_empty() {
            return (0, 0);
        }
        let centre = chosen_objects.iter().filter_map(|&(k, id)| doc.object(k, id).map(|o| doc.object_world(k, o, false).truncate())).fold(DVec2::ZERO, |a, b| a + b) / chosen_objects.len() as f64;
        let (lanes, _) = crate::lanes::near(doc, assets, centre, 150.0);
        let rel = self.path_type.clone().filter(|r| assets.spline(r).map(|m| m.is_ai_path()).unwrap_or(false)).unwrap_or_else(|| INVIS.to_string());
        // the cubes about and the lanes leaving the junction
        let mut cubes: Vec<CubeExit> = Vec::new();
        let mut owner: Vec<(TileKey, i64)> = Vec::new();
        let mut exits: Vec<Exit> = Vec::new();
        // (where one piece of a road goes on into the next: not a lane leaving the junction)
        let mut joints: Vec<DVec2> = Vec::new();
        for l in lanes.iter().filter(|l| l.kind == 0 && l.pts.len() > 1) {
            let ends = l.ends();
            match l.object {
                Some((k, id)) if is_cube(assets, k, id) => {
                    let file = doc.object(k, id).map(|o| o.file.clone()).unwrap_or_default();
                    for e in ends.iter().filter(|e| e.exit) {
                        cubes.push(CubeExit { pos: e.pos, heading: e.heading, across: turns_across(&file, left_hand) });
                        owner.push((k, id));
                    }
                }
                _ => {
                    // (not the AI paths through the junction: a lane leaving it is a road's)
                    let path = l.spline.and_then(|(k, id, _)| doc.spline(k, id)).and_then(|s| assets.spline(&s.file)).map(|m| m.is_ai_path()).unwrap_or(false);
                    if !path {
                        exits.extend(ends.iter().filter(|e| e.entry).map(|e: &LaneEnd| Exit { pos: e.pos, heading: e.heading }));
                        joints.extend(ends.iter().filter(|e| e.exit).map(|e| e.pos.truncate()));
                    }
                }
            }
        }
        exits.retain(|e| !joints.iter().any(|j| (*j - e.pos.truncate()).length() < 0.05));
        let chosen: Vec<usize> = (0..cubes.len()).filter(|&i| chosen_objects.contains(&owner[i])).collect();
        let ways = plan(&cubes, &chosen, &exits, left_hand);
        // (a way already laid, in one piece or more, is left as it is)
        let laid = |from: DVec3, to: DVec3| -> bool {
            let mut at = vec![from];
            for _ in 0..8 {
                let mut next = Vec::new();
                for p in &at {
                    for l in lanes.iter().filter(|l| l.kind == 0 && l.object.is_none() && l.pts.len() > 1) {
                        if (l.pts[0] - *p).truncate().length() < 0.05 {
                            let end = *l.pts.last().unwrap();
                            if (end - to).truncate().length() < 0.05 {
                                return true;
                            }
                            next.push(end);
                        }
                    }
                }
                if next.is_empty() {
                    return false;
                }
                at = next;
            }
            false
        };
        let todo: Vec<(CubeExit, Exit)> = ways.iter().map(|&(i, j)| (cubes[i], exits[j])).filter(|(c, e)| !laid(c.pos, e.pos)).collect();
        let there = ways.len() - todo.len();
        if todo.is_empty() {
            return (0, there);
        }
        let Some(model) = assets.spline(&rel).or_else(|| assets.spline_wait(&rel, 3000)) else {
            self.error(tr("The AI path type is not read yet: try again", "Тип ИИ-пути ещё не прочитан: попробуйте ещё раз"));
            return (0, there);
        };
        let half = model.half_width as f64;
        let Some(doc) = self.doc.as_mut() else { return (0, there) };
        self.history.begin(tr("Lanes out of the junction", "Полосы из перекрёстка"));
        let keys: Vec<TileKey> = doc.tiles.keys().copied().collect();
        for k in keys {
            self.history.touch_tile(doc, k);
        }
        self.history.touch_global(doc);
        let mut n = 0;
        for (c, e) in todo {
            let start = roads::Anchor { pos: c.pos, heading: c.heading, ..Default::default() };
            let end = roads::Anchor { pos: e.pos, heading: e.heading, ..Default::default() };
            let Some(segs) = roads::plan(&start, true, e.pos.truncate(), Some(&end)) else { continue };
            let pieces = roads::split(&segs, 50.0);
            if self.lay_road(assets, &rel, &pieces, c.pos.z, e.pos.z, start, Some(end), half).is_some() {
                n += 1;
            }
        }
        self.history.commit();
        (n, there)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4-way junction: roads stop 16 m from the middle, two lanes each way 1.975 m and
    /// 5.725 m from the line (KOR_Road4line_SW), a cube on each lane coming in.
    fn junction() -> (Vec<CubeExit>, Vec<Exit>) {
        let mut cubes = Vec::new();
        let mut exits = Vec::new();
        for out in [0.0_f64, 90.0, 180.0, 270.0] {
            let u = roads::dir(out);
            let comes = roads::norm_deg(out + 180.0);
            let r = roads::right(comes);
            for (off, across) in [(1.975, true), (5.725, false)] {
                let p = u * 15.0 + r * off;
                cubes.push(CubeExit { pos: DVec3::new(p.x, p.y, 0.1), heading: comes, across });
                let q = u * 16.0 - r * off;
                exits.push(Exit { pos: DVec3::new(q.x, q.y, 0.1), heading: comes });
            }
        }
        (cubes, exits)
    }

    #[test]
    fn each_approach_goes_straight_on_left_and_right_as_korean_junctions_do() {
        let (cubes, exits) = junction();
        let all: Vec<usize> = (0..cubes.len()).collect();
        let ways = plan(&cubes, &all, &exits, false);
        assert_eq!(ways.len(), 12, "{ways:?}");
        // from the north (cubes 0, 1, going south)
        let to = |i: usize| ways.iter().filter(|w| w.0 == i).map(|w| exits[w.1].pos.truncate()).collect::<Vec<_>>();
        let near = |v: &[DVec2], p: DVec2| v.iter().any(|q| (*q - p).length() < 1e-6);
        // the left turn lane to the east road's inner lane
        assert_eq!(to(0).len(), 1);
        assert!(near(&to(0), DVec2::new(16.0, -1.975)), "{:?}", to(0));
        // the kerb lane straight on to the south road's outer lane, and right to the west road's outer lane
        assert_eq!(to(1).len(), 2);
        assert!(near(&to(1), DVec2::new(-5.725, -16.0)), "{:?}", to(1));
        assert!(near(&to(1), DVec2::new(-16.0, 5.725)), "{:?}", to(1));
    }

    /// Places farther along the lanes leaving (where their pieces join, should one be taken
    /// for a start) are passed over for the nearest.
    #[test]
    fn the_nearest_place_on_a_lane_out_is_taken() {
        let (cubes, mut exits) = junction();
        let far: Vec<Exit> = exits.iter().map(|e| {
            let out = roads::dir(e.way());
            Exit { pos: e.pos + DVec3::new(out.x, out.y, 0.0) * 35.0, heading: e.heading }
        }).collect();
        exits = far.into_iter().chain(exits).collect();
        let all: Vec<usize> = (0..cubes.len()).collect();
        let ways = plan(&cubes, &all, &exits, false);
        assert_eq!(ways.len(), 12, "{ways:?}");
        assert!(ways.iter().all(|w| exits[w.1].pos.truncate().length() < 17.0), "{:?}", ways.iter().map(|w| exits[w.1].pos).collect::<Vec<_>>());
    }

    #[test]
    fn only_the_chosen_cubes_are_joined_and_the_kerb_is_known_from_the_others() {
        let (cubes, exits) = junction();
        // the kerb cube of the north approach alone: still straight on and right
        let ways = plan(&cubes, &[1], &exits, false);
        assert_eq!(ways.len(), 2);
        // the inner one alone, taken for a straight-on lane: straight only, no right turn
        let mut plain = cubes.clone();
        plain[0].across = false;
        let ways = plan(&plain, &[0], &exits, false);
        assert_eq!(ways.len(), 1);
        assert!((exits[ways[0].1].pos.truncate() - DVec2::new(-1.975, -16.0)).length() < 1e-6);
    }

    #[test]
    fn the_left_turn_cube_is_known_by_its_name() {
        assert!(turns_across("Sceneryobjects\\KOR_CrossSet_Custom\\6Lane\\4way\\(2)\\Main_Left.sco", false));
        assert!(turns_across("Sceneryobjects\\KOR_CrossSet_Custom\\2step_1str_1lft&1ped\\Main_left(60s).sco", false));
        assert!(!turns_across("Sceneryobjects\\KOR_CrossSet_Custom\\6Lane\\4way\\(2)\\Side.sco", false));
        assert!(turns_across("Sceneryobjects\\X\\Main_Right.sco", true));
    }
}
