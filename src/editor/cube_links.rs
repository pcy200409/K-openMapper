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

/// The cube set a row of cubes is put from when none has been placed: KOR_CrossSet_Custom's
/// six-lane four-way set, as the Korean maps most use.
pub(crate) const CUBE_SET: &str = "Sceneryobjects\\KOR_CrossSet_Custom\\6Lane\\4way\\(2)\\";

/// The cube files of a row across `lanes` lanes, the lane nearest the middle of the road
/// first: the turn-across cube (`_Left`) on that one, the plain one on the rest. `main`: the
/// major road's cubes (`Main`), else the minor's (`Side`).
pub(crate) fn row_files(folder: &str, main: bool, lanes: usize) -> Vec<String> {
    let base = if main { "Main" } else { "Side" };
    (0..lanes).map(|i| format!("{folder}{base}{}.sco", if i == 0 { "_Left" } else { "" })).collect()
}

/// The folder of a cube set: that of `last` (the object chosen last) when it is one of a set's
/// cubes (Main, Side and their _Left), else [`CUBE_SET`].
pub(crate) fn set_folder(last: Option<&str>) -> String {
    last.and_then(|f| {
        let (dir, name) = f.rsplit_once('\\')?;
        let stem = name.to_lowercase();
        ["main.sco", "main_left.sco", "side.sco", "side_left.sco"].contains(&stem.as_str()).then(|| format!("{dir}\\"))
    })
    .unwrap_or_else(|| CUBE_SET.to_string())
}

/// A crossing a signal head could take its light from ([`Editor::light_holder`]): where it
/// stands and, for a signal cube, where its lane leaves it, the way its traffic goes and
/// whether its light is for the turn across.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Holder {
    pub pos: DVec2,
    pub way: Option<(DVec2, f64, bool)>,
    /// A pedestrian crossing's cube ([`crate::library::Asset::walk_light`]).
    pub walk: bool,
}

/// Whether a signal head's file is a pedestrian head: a word of its path begins `ped` or
/// `fussg` (`Korean Traffic light v4\...\Ped\Steel\Ped_Steel1.sco`, `Fussgaengerampel`).
pub(crate) fn walk_head(file: &str) -> bool {
    file.split(|c: char| !c.is_alphanumeric()).map(|w| w.to_lowercase()).any(|w| w.starts_with("ped") || w.starts_with("fussg") || w.starts_with("fußg"))
}

/// Which crossing a signal head at `head` takes its light from. A head stands across the
/// junction from the lane it is for, over it or beside it: the cube whose traffic comes at
/// the head, of the head's kind (a turn-across arrow head for the turn-across cube), the
/// nearest such; with no cube facing it, the nearest crossing within 40 m as before (a
/// junction plate's program). A pedestrian head (`walk`) takes the nearest pedestrian
/// crossing's cube within 30 m first; no other head takes one.
pub(crate) fn holder_for(head: DVec2, across: bool, walk: bool, holders: &[Holder]) -> Option<usize> {
    if walk {
        let near = holders.iter().enumerate().filter(|(_, h)| h.walk).map(|(i, h)| (i, (h.pos - head).length())).filter(|c| c.1 < 30.0).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = near {
            return Some(i);
        }
    }
    let facing: Vec<(usize, f64, bool)> = holders
        .iter()
        .enumerate()
        .filter(|(_, h)| !h.walk)
        .filter_map(|(i, h)| {
            let (p, way, turn) = h.way?;
            let d = head - p;
            let (ahead, lat) = (d.dot(roads::dir(way)), d.dot(roads::right(way)));
            (ahead > 3.0 && ahead < 50.0 && lat.abs() < 12.0).then_some((i, lat.abs() + ahead * 0.05, turn))
        })
        .collect();
    let best = |v: &mut dyn Iterator<Item = &(usize, f64, bool)>| v.min_by(|a, b| a.1.total_cmp(&b.1)).map(|f| f.0);
    best(&mut facing.iter().filter(|f| f.2 == across))
        .or_else(|| best(&mut facing.iter()))
        .or_else(|| holders.iter().enumerate().filter(|(_, h)| !h.walk).map(|(i, h)| (i, (h.pos - head).length())).filter(|c| c.1 < 40.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|c| c.0))
}

impl Editor {
    /// The crossing a signal head of `file` put at `head` takes its light from (see
    /// [`holder_for`]): its IDCode and name. A cube's traffic goes the way it faces (its
    /// path runs along its +y, as KOR_CrossSet_Custom's do, and as "Into the lane ends" sets
    /// it; a cube has a path or two, a junction plate many); only free objects hold lights.
    pub(crate) fn light_holder(&self, lib: &crate::library::Library, head: DVec2, file: &str) -> Option<(i64, String, Option<f64>)> {
        let doc = self.doc.as_ref()?;
        let left_hand = doc.global.left_hand_traffic;
        let mut found: Vec<(i64, String, Holder)> = Vec::new();
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for o in &t.tile.objects {
                let p = org + DVec2::new(o.pos[0], o.pos[1]);
                if (p - head).length() > 70.0 {
                    continue;
                }
                let Some(a) = lib.find(&o.file).filter(|a| a.light_program) else { continue };
                let way = (a.paths > 0 && a.paths <= 2).then(|| (p, roads::norm_deg(o.rot[0]), turns_across(&o.file, left_hand)));
                found.push((o.id, a.name.clone(), Holder { pos: p, way, walk: a.walk_light }));
            }
        }
        let holders: Vec<Holder> = found.iter().map(|f| f.2).collect();
        let i = holder_for(head, turns_across(file, left_hand), walk_head(file), &holders)?;
        Some((found[i].0, found[i].1.clone(), found[i].2.way.map(|w| w.1)))
    }

    /// A signal cube on each lane leaving road `id` at its end nearer `click` (the approach to a
    /// junction, stopped at the stop line), set on the lane's end as "Into the lane ends" sets
    /// one: `_Left` on the lane nearest the middle of the road (on a left-hand map, nearest
    /// it too: the lane turning across), `Main` or `Side` on the others. From the set of the
    /// cube chosen last, else [`CUBE_SET`]. A lane with a cube on it already is left; one undo
    /// step. How many were put, and how many lanes had one.
    pub fn cubes_at_road_end(&mut self, assets: &mut Assets, k: TileKey, id: i64, click: DVec2, main: bool) -> (usize, usize) {
        let Some(doc) = self.doc.as_ref() else { return (0, 0) };
        let Some(s) = doc.spline(k, id).filter(|s| !s.deleted) else { return (0, 0) };
        let curve = omsi_geometry::SplineCurve::from_map(s, tile_origin(k));
        let (p0, p1) = (curve.point_at(0.0), curve.point_at(s.length));
        let end = if (p0.truncate() - click).length() <= (p1.truncate() - click).length() { p0 } else { p1 };
        let (lanes, _) = crate::lanes::near(doc, assets, end.truncate(), 25.0);
        // traffic leaving this road at that end, the way it goes on
        let mut out: Vec<(DVec3, DVec2)> = Vec::new();
        for l in lanes.iter().filter(|l| l.kind == 0 && l.spline.map(|(sk, sid, _)| (sk, sid) == (k, id)).unwrap_or(false)) {
            for e in l.ends() {
                if e.exit && (e.pos.truncate() - end.truncate()).length() < 15.0 {
                    out.push((e.pos, roads::dir(e.heading)));
                }
            }
        }
        if out.is_empty() {
            return (0, 0);
        }
        // the lane nearest the middle first: leftmost going on (rightmost on a left-hand map)
        let ahead = out[0].1;
        let side = if doc.global.left_hand_traffic { -1.0 } else { 1.0 };
        let across = DVec2::new(ahead.y, -ahead.x);
        out.sort_by(|a, b| (a.0.truncate().dot(across) * side).total_cmp(&(b.0.truncate().dot(across) * side)));
        out.dedup_by(|a, b| (a.0 - b.0).truncate().length() < 0.3);
        let folder = set_folder(self.object_type.as_deref());
        let files = row_files(&folder, main, out.len());
        // where each goes, and whether a cube stands there already
        let mut put: Vec<(String, DVec3, f64, bool)> = Vec::new();
        let mut there = 0;
        for ((at, way), file) in out.iter().zip(files) {
            // (once, on a click: the set's cubes may not be read yet)
            let Some(model) = assets.object_wait(&file, 5000) else { continue };
            let Some((pos, heading)) = super::path_snap::set_after(&model, *at, *way) else { continue };
            let taken = doc.tiles.iter().any(|(tk, t)| {
                let org = tile_origin(*tk);
                t.tile.objects.iter().any(|o| (org + DVec2::new(o.pos[0], o.pos[1]) - pos.truncate()).length() < 0.5 && assets.object(&o.file).map(|m| super::path_snap::takes_lanes(&m)).unwrap_or(false))
            });
            if taken {
                there += 1;
                continue;
            }
            put.push((file, pos, heading, model.abs_height));
        }
        if put.is_empty() {
            return (0, there);
        }
        let Some(doc) = self.doc.as_mut() else { return (0, there) };
        self.history.begin(tr("Signal cubes", "Кубы светофора"));
        self.history.touch_global(doc);
        let mut made = Vec::new();
        for (file, pos, heading, abs) in &put {
            let tk = tile_of(pos.truncate());
            if !doc.tiles.contains_key(&tk) {
                continue;
            }
            self.history.touch_tile(doc, tk);
            let org = tile_origin(tk);
            let z = if *abs { pos.z } else { let up = pos.z - doc.ground(pos.truncate()); if up.abs() > 0.05 { up } else { 0.0 } };
            let id = doc.new_id();
            let t = doc.tiles.get_mut(&tk).unwrap();
            t.tile.objects.push(MapObject { file: file.clone(), id, pos: [pos.x - org.x, pos.y - org.y, z], rot: [*heading, 0.0, 0.0], ..Default::default() });
            t.touch_content();
            made.push(Sel::Object(tk, id));
        }
        self.history.commit();
        let n = made.len();
        self.set_selection(made);
        (n, there)
    }

    /// The nearest point within `reach` of `at` (across the ground) of a free object that
    /// things hang on (a signal pole, a frame), with nothing hanging on it yet: the object,
    /// the point and where it is.
    pub(crate) fn free_point_near(&self, assets: &mut Assets, at: DVec2, reach: f64) -> Option<(TileKey, i64, usize, DVec3)> {
        let doc = self.doc.as_ref()?;
        let mut best: Option<(f64, TileKey, i64, usize, DVec3)> = None;
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for o in &t.tile.objects {
                if (org + DVec2::new(o.pos[0], o.pos[1]) - at).length() > 40.0 {
                    continue;
                }
                let Some(m) = assets.object(&o.file) else { continue };
                if m.attachments.is_empty() {
                    continue;
                }
                let pose = crate::place::Pose::of_object(doc.object_world(*k, o, m.abs_height), o.rot);
                for (i, a) in m.attachments.iter().enumerate() {
                    if t.tile.attach_objects.iter().any(|h| h.parent_id == Some(o.id) && h.attach_index == i) {
                        continue;
                    }
                    let p = pose.attached(a, [0.0; 3]).pos;
                    let d = (p.truncate() - at).length();
                    if d < reach && best.map(|b| d < b.0).unwrap_or(true) {
                        best = Some((d, *k, o.id, i, p));
                    }
                }
            }
        }
        best.map(|b| (b.1, b.2, b.3, b.4))
    }

    /// A signal head `file` hung on point `at` of `parent` and linked to the crossing
    /// `holder`, as one undo step; it is selected.
    pub(super) fn hang_head(&mut self, k: TileKey, parent: i64, at: usize, file: &str, holder: Option<(i64, String, Option<f64>)>) -> Option<Sel> {
        let doc = self.doc.as_mut()?;
        self.history.begin(tr("Hang an object", "Подвесить объект"));
        self.history.touch_tile(doc, k);
        self.history.touch_global(doc);
        let id = doc.new_id();
        let mut o = MapObject { file: file.to_string(), id, parent_id: Some(parent), attach_index: at, ..Default::default() };
        if let Some((pid, _, _)) = &holder {
            o.var_parent = Some(*pid);
            o.extra = vec!["0".into()];
            o.flag = 1;
        }
        let t = doc.tiles.get_mut(&k)?;
        t.tile.attach_objects.push(o);
        t.touch_content();
        self.history.commit();
        match holder {
            Some((_, n, _)) => self.toast(format!("{} «{n}»: {}", tr("Hung and linked to", "Подвешен и связан с"), tr("choose its light in its properties", "сигнал выберите в его свойствах"))),
            None => self.toast(tr("Hung on the pole", "Подвешен на мачту")),
        }
        Some(Sel::Object(k, id))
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

    /// Heads over the lanes across the junction: each takes the light of the approach coming
    /// at it, the arrow head the turn-across cube's - not the cubes it stands nearest to.
    #[test]
    fn a_head_across_the_junction_takes_the_light_of_the_lanes_coming_at_it() {
        let (cubes, _) = junction();
        let holders: Vec<Holder> = cubes.iter().map(|c| Holder { pos: c.pos.truncate(), way: Some((c.pos.truncate(), c.heading, c.across)), walk: false }).collect();
        // over the lanes going south, on the south side (6 m beyond the south stop line)
        assert_eq!(holder_for(DVec2::new(-4.0, -22.0), false, false, &holders), Some(1));
        assert_eq!(holder_for(DVec2::new(-2.0, -22.0), true, false, &holders), Some(0));
        // the west approach's (going east), over its lanes on the east side
        assert_eq!(holder_for(DVec2::new(22.0, -4.0), false, false, &holders), Some(7));
        // nothing facing it: the nearest within 40 m, as for a junction plate
        let plate = [Holder { pos: DVec2::new(100.0, 0.0), way: None, walk: false }];
        assert_eq!(holder_for(DVec2::new(110.0, 5.0), false, false, &plate), Some(0));
        assert_eq!(holder_for(DVec2::new(160.0, 5.0), false, false, &plate), None);
    }

    /// A pedestrian head takes the pedestrian crossing's cube (K_PedCross) - not the car
    /// cube at the stop line it stands across from; a car head never takes that cube; with
    /// no pedestrian cube near, a pedestrian head takes a car cube as Korean junctions do.
    #[test]
    fn a_pedestrian_head_takes_the_light_of_the_pedestrian_crossing() {
        assert!(walk_head("Sceneryobjects\\Korean Traffic light v4\\LED Type\\Pattern Type 1\\Ped\\Steel\\Black\\Ped_Steel1.sco"));
        assert!(walk_head("Sceneryobjects\\Ampel\\Fussgaengerampel.sco"));
        assert!(!walk_head("Sceneryobjects\\Korean Traffic light v4\\LED Type\\Pattern Type 1\\3\\TrafficLight_3.sco"));
        assert!(!walk_head("Sceneryobjects\\X\\Speedlight.sco"));
        // a mid-block crossing: car cubes at the stop lines (going north at y -5, south at +5),
        // the pedestrian cube in the middle across the road
        let holders = [
            Holder { pos: DVec2::new(2.0, -5.0), way: Some((DVec2::new(2.0, -5.0), 0.0, false)), walk: false },
            Holder { pos: DVec2::new(-2.0, 5.0), way: Some((DVec2::new(-2.0, 5.0), 180.0, false)), walk: false },
            Holder { pos: DVec2::new(0.0, 0.0), way: Some((DVec2::new(0.0, 0.0), 90.0, false)), walk: true },
        ];
        // pedestrian heads on both kerbs
        assert_eq!(holder_for(DVec2::new(11.6, 2.5), false, true, &holders), Some(2));
        assert_eq!(holder_for(DVec2::new(-11.6, -2.5), false, true, &holders), Some(2));
        // a car head beyond the crossing on the right of the lanes going north, and one in
        // line with the pedestrian cube's path
        assert_eq!(holder_for(DVec2::new(6.0, 10.0), false, false, &holders), Some(0));
        assert_eq!(holder_for(DVec2::new(15.0, 0.5), false, false, &holders), Some(0));
        // no pedestrian cube within 30 m: the car cube as before
        assert_eq!(holder_for(DVec2::new(6.0, 10.0), false, true, &holders[..2]), Some(0));
    }

    #[test]
    fn a_row_of_cubes_is_put_from_the_set_of_the_cube_chosen_last() {
        assert_eq!(row_files("S\\", true, 3), vec!["S\\Main_Left.sco", "S\\Main.sco", "S\\Main.sco"]);
        assert_eq!(row_files("S\\", false, 2), vec!["S\\Side_Left.sco", "S\\Side.sco"]);
        assert_eq!(set_folder(Some("Sceneryobjects\\X\\4Lane\\Side_Left.sco")), "Sceneryobjects\\X\\4Lane\\");
        assert_eq!(set_folder(Some("Sceneryobjects\\tree.sco")), CUBE_SET);
        assert_eq!(set_folder(None), CUBE_SET);
    }

    #[test]
    fn the_left_turn_cube_is_known_by_its_name() {
        assert!(turns_across("Sceneryobjects\\KOR_CrossSet_Custom\\6Lane\\4way\\(2)\\Main_Left.sco", false));
        assert!(turns_across("Sceneryobjects\\KOR_CrossSet_Custom\\2step_1str_1lft&1ped\\Main_left(60s).sco", false));
        assert!(!turns_across("Sceneryobjects\\KOR_CrossSet_Custom\\6Lane\\4way\\(2)\\Side.sco", false));
        assert!(turns_across("Sceneryobjects\\X\\Main_Right.sco", true));
    }
}
