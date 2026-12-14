//! Roads from OpenStreetMap: the streets of the map's place fetched with the Overpass API
//! (the map must lie on the Earth: Satellite and terrain), the ways of one street joined
//! into one road, ordered so a road is built before the ones that end on it (they meet it
//! in its middle: a T junction), and each polyline made of straights and arcs as OMSI's
//! splines are (each corner rounded as wide as its legs allow).

use std::collections::HashMap;

use glam::DVec2;

use crate::roads::{self, Seg};

/// What a road is for, from its `highway` tag (or a track, from its `railway` tag): each
/// class gets a road or track type of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    /// Motorways, trunk, primary and secondary roads (and their links).
    Main,
    /// Tertiary, residential, unclassified and living streets.
    Street,
    /// Service roads (yards, car parks, depots).
    Service,
    /// Tram and light rail tracks.
    Tram,
    /// Railway tracks.
    Rail,
}

impl Class {
    pub const ALL: [Class; 5] = [Class::Main, Class::Street, Class::Service, Class::Tram, Class::Rail];

    /// Tracks: no junctions with what they meet (crossings stay level); a branch gets a
    /// switch with Auto-Switch on.
    pub fn is_track(self) -> bool {
        matches!(self, Class::Tram | Class::Rail)
    }

    pub fn of_railway(railway: &str) -> Option<Class> {
        match railway {
            "tram" | "light_rail" => Some(Class::Tram),
            "rail" => Some(Class::Rail),
            _ => None,
        }
    }

    pub fn of(highway: &str) -> Option<Class> {
        let h = highway.strip_suffix("_link").unwrap_or(highway);
        match h {
            "motorway" | "trunk" | "primary" | "secondary" => Some(Class::Main),
            "tertiary" | "residential" | "unclassified" | "living_street" => Some(Class::Street),
            "service" => Some(Class::Service),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Class::Main => tr("Main roads", "Главные дороги"),
            Class::Street => tr("Streets", "Улицы"),
            Class::Service => tr("Service roads", "Служебные проезды"),
            Class::Tram => tr("Tram tracks", "Трамвайные пути"),
            Class::Rail => tr("Railway tracks", "Железнодорожные пути"),
        }
    }

    pub fn hint(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Class::Main => tr("motorway, trunk, primary, secondary", "магистрали, главные и второстепенные"),
            Class::Street => tr("tertiary, residential, unclassified", "местные и жилые улицы"),
            Class::Service => tr("yards, car parks, depots", "дворы, стоянки, депо"),
            Class::Tram => tr("each track on its own; branches are joined with switches by hand", "каждый путь отдельно; ответвления соединяются стрелками вручную"),
            Class::Rail => tr("main lines without sidings; branches are joined with switches by hand", "магистрали без подъездных; ответвления соединяются стрелками вручную"),
        }
    }

    /// The radius a corner of such a road is rounded with when its legs leave room (m).
    fn corner_radius(self) -> f64 {
        match self {
            Class::Main => 60.0,
            Class::Street => 20.0,
            Class::Service => 10.0,
            Class::Tram => 25.0,
            Class::Rail => 300.0,
        }
    }
}

/// One way of OpenStreetMap: its nodes' ids and where they are (latitude, longitude).
#[derive(Clone, Debug)]
pub struct Way {
    pub class: Class,
    /// Traffic one way only (`oneway`, a roundabout, a motorway): one carriageway of a
    /// dual road, a one-way street.
    pub oneway: bool,
    /// How important it is and how many lanes it has (0: not said): see [`crate::osm_korean`].
    pub rank: u8,
    pub lanes: u8,
    pub nodes: Vec<i64>,
    pub geometry: Vec<(f64, f64)>,
    /// A road in a tunnel (an underpass): built the Korean way dug into the ground, else left
    /// out (see [`without_tunnels`]).
    pub tunnel: bool,
}

/// The ways without the roads in tunnels (they run under the ground the map has).
pub fn without_tunnels(ways: &[Way]) -> Vec<Way> {
    ways.iter().filter(|w| !w.tunnel).cloned().collect()
}

/// A correction of OpenStreetMap's one-way streets: the run of a way from node `from` to
/// node `to` is one way in that direction (`oneway`), or open both ways.
#[derive(Clone, Debug)]
pub struct OnewayFix {
    pub from: i64,
    pub to: i64,
    pub oneway: bool,
    /// Left out altogether (a way OpenStreetMap draws that the place does not have).
    pub drop: bool,
    pub name: String,
}

/// The corrections of a file: `{"runs": [{"from": node, "to": node, "oneway": true, "drop": false, "name": ".."}, ..]}`.
pub fn oneway_fixes(path: &std::path::Path) -> Result<Vec<OnewayFix>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(v.get("runs")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(OnewayFix {
                from: r.get("from")?.as_i64()?,
                to: r.get("to")?.as_i64()?,
                oneway: r.get("oneway").and_then(|o| o.as_bool()).unwrap_or(true),
                drop: r.get("drop").and_then(|o| o.as_bool()).unwrap_or(false),
                name: r.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
            })
        })
        .collect())
}

/// A place to leave empty (a file's `"empty"`): no junction plate made there, no building
/// stood there; its outline (latitude, longitude).
#[derive(Clone, Debug)]
pub struct EmptyArea {
    pub name: String,
    pub poly: Vec<(f64, f64)>,
}

/// The places to leave empty of a file: `{"empty": [{"name": "..", "poly": [[lat, lon], ..]}
/// or {"name": "..", "at": [lat, lon], "radius": m}, ..]}` (a circle as a polygon of 16 sides).
pub fn empty_areas(path: &std::path::Path) -> Result<Vec<EmptyArea>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let pair = |p: &serde_json::Value| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?));
    Ok(v.get("empty")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let name = r.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
            let poly: Vec<(f64, f64)> = match (r.get("poly").and_then(|p| p.as_array()), r.get("at").and_then(pair), r.get("radius").and_then(|x| x.as_f64())) {
                (Some(p), _, _) => p.iter().filter_map(pair).collect(),
                (None, Some((la, lo)), Some(m)) => (0..16)
                    .map(|i| {
                        let a = i as f64 / 16.0 * std::f64::consts::TAU;
                        (la + m * a.sin() / 111_000.0, lo + m * a.cos() / (111_000.0 * la.to_radians().cos()))
                    })
                    .collect(),
                _ => return None,
            };
            (poly.len() >= 3).then_some(EmptyArea { name, poly })
        })
        .collect())
}

/// Whether `p` lies inside the polygon `poly`.
pub fn inside(poly: &[DVec2], p: DVec2) -> bool {
    let mut odd = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

/// The ways with `fixes` made: a way with both nodes of a run cut there, the run between them
/// one way from `from` to `to` (turned round if the way runs the other way), open both ways,
/// or left out.
/// And the runs found on no way.
pub fn fix_oneway(ways: &[Way], fixes: &[OnewayFix]) -> (Vec<Way>, Vec<OnewayFix>) {
    let mut used = vec![false; fixes.len()];
    let mut out = Vec::with_capacity(ways.len());
    for w in ways {
        let pos = |n: i64| w.nodes.iter().position(|&m| m == n);
        // (the runs on this way: its first and last node's places, in the way's order)
        let runs: Vec<(usize, usize, usize)> = fixes.iter().enumerate().filter_map(|(k, f)| Some((k, pos(f.from)?, pos(f.to)?))).filter(|r| r.1 != r.2).collect();
        if runs.is_empty() || w.class.is_track() {
            out.push(w.clone());
            continue;
        }
        let mut cuts: Vec<usize> = runs.iter().flat_map(|r| [r.1, r.2]).chain([0, w.nodes.len() - 1]).collect();
        cuts.sort();
        cuts.dedup();
        for c in cuts.windows(2) {
            let (a, b) = (c[0], c[1]);
            let mut piece = Way { nodes: w.nodes[a..=b].to_vec(), geometry: w.geometry[a..=b].to_vec(), ..w.clone() };
            if let Some(&(k, i, j)) = runs.iter().rev().find(|r| r.1.min(r.2) <= a && b <= r.1.max(r.2)) {
                used[k] = true;
                if fixes[k].drop {
                    continue;
                }
                piece.oneway = fixes[k].oneway;
                if fixes[k].oneway && i > j {
                    piece.nodes.reverse();
                    piece.geometry.reverse();
                }
            }
            out.push(piece);
        }
    }
    let missed = fixes.iter().zip(&used).filter(|u| !u.1).map(|u| u.0.clone()).collect();
    (out, missed)
}

/// The roads in tunnels, in world coordinates.
pub fn tunnels(ways: &[Way], to_world: impl Fn(f64, f64) -> DVec2) -> Vec<Vec<DVec2>> {
    ways.iter().filter(|w| w.tunnel).map(|w| w.geometry.iter().map(|g| to_world(g.0, g.1)).collect()).collect()
}

/// The Overpass query for the roads and bus stops within a box (south, west, north, east).
pub fn query(bbox: [f64; 4]) -> String {
    let b = format!("{:.6},{:.6},{:.6},{:.6}", bbox[0], bbox[1], bbox[2], bbox[3]);
    format!("[out:json][timeout:90];(way[\"railway\"~\"^(tram|light_rail|rail)$\"][\"service\"!~\"^(yard|siding|spur)$\"]({b});way[\"highway\"~\"^(motorway|trunk|primary|secondary|tertiary|unclassified|residential|living_street|service)(_link)?$\"][\"area\"!=\"yes\"]({b});node[\"highway\"=\"bus_stop\"]({b}););out geom;")
}

/// A bus stop of OpenStreetMap: where (latitude, longitude) and its name.
#[derive(Clone, Debug)]
pub struct Stop {
    pub at: (f64, f64),
    pub name: String,
}

/// The bus stops of an Overpass answer.
pub fn parse_stops(body: &str) -> Result<Vec<Stop>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    Ok(v.get("elements")
        .and_then(|e| e.as_array())
        .into_iter()
        .flatten()
        .filter(|e| e.get("type").and_then(|t| t.as_str()) == Some("node"))
        .filter_map(|e| {
            let name = e.get("tags").and_then(|t| t.get("name")).and_then(|n| n.as_str()).unwrap_or("").to_string();
            Some(Stop { at: (e.get("lat")?.as_f64()?, e.get("lon")?.as_f64()?), name })
        })
        .collect())
}

/// The ways of an Overpass answer (`out geom`).
pub fn parse(body: &str) -> Result<Vec<Way>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for e in v.get("elements").and_then(|e| e.as_array()).into_iter().flatten() {
        if e.get("type").and_then(|t| t.as_str()) != Some("way") {
            continue;
        }
        let tag = |k: &str| e.get("tags").and_then(|t| t.get(k)).and_then(|v| v.as_str()).unwrap_or("");
        let Some(class) = Class::of(tag("highway")).or_else(|| Class::of_railway(tag("railway"))) else { continue };
        // (a tunnel runs under the ground the map has: a railway's not built on it, a road's
        // marked, an underpass the Korean way)
        let tunnel = tag("tunnel") == "yes";
        if tunnel && class.is_track() {
            continue;
        }
        let oneway = matches!(tag("oneway"), "yes" | "1" | "true") || tag("junction") == "roundabout" || tag("highway") == "motorway";
        let nodes: Vec<i64> = e.get("nodes").and_then(|n| n.as_array()).into_iter().flatten().filter_map(|n| n.as_i64()).collect();
        let geometry: Vec<(f64, f64)> = e.get("geometry").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|p| Some((p.get("lat")?.as_f64()?, p.get("lon")?.as_f64()?))).collect();
        if nodes.len() < 2 || nodes.len() != geometry.len() {
            continue;
        }
        let rank = if class.is_track() { 4 } else { crate::osm_korean::rank_of(tag("highway")) };
        out.push(Way { class, oneway, rank, lanes: crate::osm_korean::lanes_of(tag("lanes")), nodes, geometry, tunnel });
    }
    Ok(out)
}

/// A road to build: its class and its points (world), in the way OSM runs.
#[derive(Clone, Debug)]
pub struct Road {
    pub class: Class,
    pub oneway: bool,
    pub points: Vec<DVec2>,
    /// How important it is and how many lanes it has (0: not said), for the Korean road types.
    pub rank: u8,
    pub lanes: u8,
}

/// The ways put into world coordinates (`to_world`), the parts outside the map (`inside`)
/// cut off, the ways of one street joined end to end, and ordered: a road others end on is
/// built before them, main roads before streets.
pub fn roads(ways: &[Way], to_world: impl Fn(f64, f64) -> DVec2, inside: impl Fn(DVec2) -> bool) -> Vec<Road> {
    // node → world point
    let mut at: HashMap<i64, DVec2> = HashMap::new();
    for w in ways {
        for (n, g) in w.nodes.iter().zip(&w.geometry) {
            at.entry(*n).or_insert_with(|| to_world(g.0, g.1));
        }
    }
    // the parts of each way within the map: its runs of nodes inside, from and to where it
    // crosses the map's edge (new nodes there, numbered below zero)
    let mut parts: Vec<(Kind, Vec<i64>)> = Vec::new();
    let mut fresh = -1i64;
    let mut edge = |at: &mut HashMap<i64, DVec2>, a: DVec2, b: DVec2| -> i64 {
        // (a inside, b outside: halved down to a centimetre, then a little inside)
        let (mut lo, mut hi) = (a, b);
        for _ in 0..30 {
            let m = (lo + hi) * 0.5;
            if inside(m) { lo = m } else { hi = m }
        }
        let back = (a - lo).normalize_or_zero() * 0.5;
        let id = fresh;
        fresh -= 1;
        at.insert(id, lo + back);
        id
    };
    for w in ways {
        let kind = Kind { class: w.class, oneway: w.oneway, rank: w.rank, lanes: w.lanes };
        let mut run: Vec<i64> = Vec::new();
        for (i, n) in w.nodes.iter().enumerate() {
            let p = at[n];
            let prev = i.checked_sub(1).map(|j| at[&w.nodes[j]]);
            if inside(p) {
                if let Some(q) = prev.filter(|q| !inside(*q)) {
                    run.push(edge(&mut at, p, q));
                }
                run.push(*n);
            } else {
                if let Some(q) = prev.filter(|q| inside(*q)) {
                    run.push(edge(&mut at, q, p));
                }
                if run.len() >= 2 {
                    parts.push((kind, std::mem::take(&mut run)));
                }
                run.clear();
            }
        }
        if run.len() >= 2 {
            parts.push((kind, run));
        }
    }
    let parts = join(parts, &at);
    order(parts, &at)
}

/// What a road is built as: its class, and whether it is one way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kind {
    class: Class,
    oneway: bool,
    rank: u8,
    lanes: u8,
}

/// The heading (degrees) from `a` to `b`.
fn heading(a: DVec2, b: DVec2) -> f64 {
    roads::heading_of(b - a)
}

/// How much the way turns going on from `in_dir` into `out_dir` (degrees, 0..180).
fn turn(in_dir: f64, out_dir: f64) -> f64 {
    (roads::norm_deg(out_dir - in_dir + 180.0) - 180.0).abs()
}

/// Ways of one class meeting end to end joined into one (where several end at a node, the
/// two that run on most nearly straight).
fn join(mut parts: Vec<(Kind, Vec<i64>)>, at: &HashMap<i64, DVec2>) -> Vec<(Kind, Vec<i64>)> {
    loop {
        // the ends at each node
        let mut ends: HashMap<i64, Vec<(usize, bool)>> = HashMap::new();
        for (i, p) in parts.iter().enumerate() {
            if p.1.first() == p.1.last() {
                continue;
            }
            ends.entry(p.1[0]).or_default().push((i, false));
            ends.entry(*p.1.last().unwrap()).or_default().push((i, true));
        }
        let mut best: Option<(f64, usize, bool, usize, bool)> = None;
        let mut nodes: Vec<&i64> = ends.keys().collect();
        nodes.sort();
        for n in nodes {
            let e = &ends[n];
            for a in 0..e.len() {
                for b in a + 1..e.len() {
                    let ((i, ie), (j, je)) = (e[a], e[b]);
                    if i == j || parts[i].0 != parts[j].0 {
                        continue;
                    }
                    // (one-way ways only one after the other, not head to head)
                    if parts[i].0.oneway && ie == je {
                        continue;
                    }
                    // way i arriving at the node, way j leaving it
                    let dir_in = {
                        let p = &parts[i].1;
                        let (x, y) = if ie { (p[p.len() - 2], p[p.len() - 1]) } else { (p[1], p[0]) };
                        heading(at[&x], at[&y])
                    };
                    let dir_out = {
                        let p = &parts[j].1;
                        let (x, y) = if je { (p[p.len() - 1], p[p.len() - 2]) } else { (p[0], p[1]) };
                        heading(at[&x], at[&y])
                    };
                    let t = turn(dir_in, dir_out);
                    if t < 50.0 && best.map(|b| t < b.0).unwrap_or(true) {
                        best = Some((t, i, ie, j, je));
                    }
                }
            }
        }
        let Some((_, i, ie, j, je)) = best else { return parts };
        let mut a = parts[i].1.clone();
        if !ie {
            a.reverse();
        }
        let mut b = parts[j].1.clone();
        if je {
            b.reverse();
        }
        a.extend(b.into_iter().skip(1));
        // (the way kept runs as the first did, when it ran into the joint)
        if !ie {
            a.reverse();
        }
        let class = parts[i].0;
        let (hi, lo) = (i.max(j), i.min(j));
        parts.remove(hi);
        parts.remove(lo);
        parts.push((class, a));
    }
}

/// Built first: the roads others end on in their middle, then main roads, the long first.
fn order(parts: Vec<(Kind, Vec<i64>)>, at: &HashMap<i64, DVec2>) -> Vec<Road> {
    let n = parts.len();
    // where each node lies inside a road (not at its ends)
    let mut interior: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, p) in parts.iter().enumerate() {
        for node in &p.1[1..p.1.len() - 1] {
            interior.entry(*node).or_default().push(i);
        }
    }
    // before[j]: the roads j ends on
    let mut before: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (j, p) in parts.iter().enumerate() {
        for end in [p.1[0], *p.1.last().unwrap()] {
            for &i in interior.get(&end).into_iter().flatten() {
                if i != j && !before[j].contains(&i) {
                    before[j].push(i);
                }
            }
        }
    }
    let length = |p: &(Kind, Vec<i64>)| p.1.windows(2).map(|w| (at[&w[1]] - at[&w[0]]).length()).sum::<f64>();
    let rank: Vec<(Class, i64)> = parts.iter().map(|p| (p.0.class, -(length(p) as i64))).collect();
    let mut done = vec![false; n];
    let mut out: Vec<usize> = Vec::with_capacity(n);
    while out.len() < n {
        // the first in rank whose roads are all built (a ring of them: the first in rank)
        let ready = (0..n).filter(|&i| !done[i] && before[i].iter().all(|&b| done[b])).min_by_key(|&i| rank[i]);
        let next = ready.or_else(|| (0..n).filter(|&i| !done[i]).min_by_key(|&i| rank[i])).unwrap();
        done[next] = true;
        out.push(next);
    }
    out.into_iter()
        .map(|i| {
            let (kind, nodes) = &parts[i];
            Road { class: kind.class, oneway: kind.oneway, points: nodes.iter().map(|n| at[n]).collect(), rank: kind.rank, lanes: kind.lanes }
        })
        .collect()
}

/// Points closer than this to the line through their neighbours are left out (m).
const TOLERANCE: f64 = 0.6;

/// A polyline with the points that add nothing left out (Douglas–Peucker).
pub fn simplify(p: &[DVec2]) -> Vec<DVec2> {
    fn keep(p: &[DVec2], lo: usize, hi: usize, out: &mut Vec<bool>) {
        if hi <= lo + 1 {
            return;
        }
        let (mut far, mut at) = (0.0, lo);
        for i in lo + 1..hi {
            let d = crate::roads::dist_to_segment(p[i], p[lo], p[hi]);
            if d > far {
                far = d;
                at = i;
            }
        }
        if far > TOLERANCE {
            out[at] = true;
            keep(p, lo, at, out);
            keep(p, at, hi, out);
        }
    }
    if p.len() < 3 {
        return p.to_vec();
    }
    let mut k = vec![false; p.len()];
    k[0] = true;
    k[p.len() - 1] = true;
    keep(p, 0, p.len() - 1, &mut k);
    // (and no two points closer than 2 m: a way's nodes doubled at a tile's edge)
    let mut out: Vec<DVec2> = Vec::new();
    for (i, q) in p.iter().enumerate().filter(|(i, _)| k[*i]) {
        match out.last() {
            Some(last) if (*q - *last).length() < 2.0 => {
                // (the last point stays: the road ends where the way does)
                if i == p.len() - 1 && out.len() > 1 {
                    out.pop();
                    out.push(*q);
                }
            }
            _ => out.push(*q),
        }
    }
    out
}

/// The road's shape as straights and arcs. A slight bend (the points along a curve) is
/// rounded as widely as its legs allow, so the curve comes out as one; a corner with the
/// class's radius, or less where its legs are short (one too tight even so stays a corner).
pub fn segments(points: &[DVec2], class: Class) -> Vec<Seg> {
    let p = simplify(points);
    let mut out: Vec<Seg> = Vec::new();
    if p.len() < 2 {
        return out;
    }
    let mut from = p[0];
    for i in 1..p.len() - 1 {
        let (a, v, b) = (p[i - 1], p[i], p[i + 1]);
        let (h_in, h_out) = (heading(a, v), heading(v, b));
        let t = turn(h_in, h_out).to_radians();
        let room = 0.45 * (v - a).length().min((b - v).length());
        // (the room on the incoming leg left after the corner before it)
        let room = room.min(((v - from).length() - 0.01).max(0.0));
        let radius = if t < 35f64.to_radians() { 1000.0 } else { class.corner_radius() };
        let d = (radius * (t * 0.5).tan()).min(room);
        let arc = if t > 0.5f64.to_radians() && d > 0.3 {
            let t1 = v + roads::dir(h_in) * -d;
            let t2 = v + roads::dir(h_out) * d;
            roads::arc_to(t1, h_in, t2).map(|s| (t1, t2, s))
        } else {
            None
        };
        match arc {
            Some((t1, t2, s)) => {
                out.extend(roads::straight(from, t1));
                out.push(s);
                from = t2;
            }
            None => {
                out.extend(roads::straight(from, v));
                from = v;
            }
        }
    }
    out.extend(roads::straight(from, *p.last().unwrap()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_of_a_way_made_one_way() {
        let w = way(Class::Street, &[1, 2, 3, 4, 5], &[(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (0.0, 3.0), (0.0, 4.0)]);
        let fixes = [
            OnewayFix { from: 1, to: 2, oneway: true, drop: false, name: String::new() },
            OnewayFix { from: 5, to: 4, oneway: true, drop: false, name: String::new() },
            OnewayFix { from: 2, to: 4, oneway: false, drop: false, name: String::new() },
            OnewayFix { from: 7, to: 8, oneway: true, drop: false, name: String::new() },
        ];
        let (cut, _) = fix_oneway(&[way(Class::Street, &[1, 2, 3], &[(0.0, 0.0), (0.0, 1.0), (0.0, 2.0)])], &[OnewayFix { from: 2, to: 3, oneway: false, drop: true, name: String::new() }]);
        assert_eq!(cut.iter().map(|w| w.nodes.clone()).collect::<Vec<_>>(), vec![vec![1, 2]], "a run left out");
        let (out, missed) = fix_oneway(&[w], &fixes);
        let runs: Vec<(Vec<i64>, bool)> = out.iter().map(|w| (w.nodes.clone(), w.oneway)).collect();
        assert_eq!(runs, vec![(vec![1, 2], true), (vec![2, 3, 4], false), (vec![5, 4], true)]);
        assert_eq!(missed.len(), 1);
        assert_eq!(out[2].geometry[0], (0.0, 4.0), "turned round with its nodes");
    }

    #[test]
    fn a_place_left_empty_read_as_a_polygon_or_a_circle() {
        let dir = std::env::temp_dir().join(format!("om_empty_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("fix.json");
        std::fs::write(&f, r#"{"empty": [{"name": "a", "poly": [[0, 0], [0, 1], [1, 1]]}, {"name": "b", "at": [36.2, 127.0], "radius": 30}, {"name": "c"}]}"#).unwrap();
        let e = empty_areas(&f).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[1].poly.len(), 16);
        let sq = [DVec2::new(0.0, 0.0), DVec2::new(10.0, 0.0), DVec2::new(10.0, 10.0), DVec2::new(0.0, 10.0)];
        assert!(inside(&sq, DVec2::new(5.0, 5.0)) && !inside(&sq, DVec2::new(15.0, 5.0)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_way_ways_head_to_head_not_joined() {
        let mut a = way(Class::Street, &[1, 2], &[(0.0, 0.0), (0.0, 0.001)]);
        let mut b = way(Class::Street, &[3, 2], &[(0.0, 0.002), (0.0, 0.001)]);
        a.oneway = true;
        b.oneway = true;
        let r = roads(&[a.clone(), b], |la, lo| DVec2::new(lo * 1e5, la * 1e5), |_| true);
        assert_eq!(r.len(), 2);
        let c = way(Class::Street, &[2, 3], &[(0.0, 0.001), (0.0, 0.002)]);
        let c = Way { oneway: true, ..c };
        let r = roads(&[a, c], |la, lo| DVec2::new(lo * 1e5, la * 1e5), |_| true);
        assert_eq!(r.len(), 1);
    }

    fn way(class: Class, nodes: &[i64], pts: &[(f64, f64)]) -> Way {
        // (the "latitude and longitude" here are world metres: the test's to_world is plain)
        Way { class, oneway: false, rank: 3, lanes: 0, nodes: nodes.to_vec(), geometry: pts.to_vec(), tunnel: false }
    }

    #[test]
    fn a_street_in_two_ways_is_one_road_and_the_road_it_ends_on_comes_first() {
        let ways = vec![
            // a side street ending on the main road's middle node 2
            way(Class::Street, &[20, 2], &[(100.0, 200.0), (100.0, 100.0)]),
            // the main road from x 0 to 200 in two ways meeting at node 3
            way(Class::Main, &[1, 2, 3], &[(0.0, 100.0), (100.0, 100.0), (150.0, 100.0)]),
            way(Class::Main, &[3, 4], &[(150.0, 100.0), (200.0, 100.0)]),
        ];
        let r = roads(&ways, |a, b| DVec2::new(a, b), |_| true);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].class, Class::Main);
        assert_eq!(r[0].points.len(), 4);
        assert_eq!(r[1].class, Class::Street);
        // cut where it leaves the map, at the map's edge
        let r = roads(&ways, |a, b| DVec2::new(a, b), |p| p.x <= 160.0);
        assert_eq!(r[0].points.len(), 4);
        assert!((r[0].points[3].x - 159.5).abs() < 0.01, "{:?}", r[0].points);
    }

    #[test]
    fn a_corner_is_rounded_and_the_road_keeps_its_ends() {
        let pts = [DVec2::new(0.0, 0.0), DVec2::new(0.0, 100.0), DVec2::new(100.0, 100.0)];
        let s = segments(&pts, Class::Street);
        assert_eq!(s.len(), 3);
        assert!(s[1].radius > 19.0 && s[1].radius < 21.0, "{:?}", s[1]);
        let end = s.last().unwrap().end();
        assert!((end - pts[2]).length() < 1e-6);
        // each piece starts where the last ended, going on the same way
        for w in s.windows(2) {
            assert!((w[0].end() - w[1].start).length() < 1e-6);
            let h = w[0].curve().heading_at(w[0].length);
            assert!(turn(h, w[1].heading) < 0.01);
        }
        // a polyline along a gentle curve: one point of it per 10 m
        let bend: Vec<DVec2> = (0..=20).map(|i| DVec2::from_angle(i as f64 * 0.04) * 250.0).collect();
        let s = segments(&bend, Class::Main);
        let along: f64 = s.iter().map(|x| x.length).sum();
        assert!((along - 250.0 * 0.8).abs() < 2.0, "{along}");
    }

    #[test]
    fn an_overpass_answer_is_read() {
        let body = r#"{"elements":[{"type":"way","id":7,"nodes":[1,2],"geometry":[{"lat":52.5,"lon":13.4},{"lat":52.501,"lon":13.4}],"tags":{"highway":"residential","name":"Hauptstr"}},{"type":"way","id":8,"nodes":[3,4],"geometry":[{"lat":52.5,"lon":13.4},{"lat":52.501,"lon":13.4}],"tags":{"highway":"footway"}}]}"#;
        let w = parse(body).unwrap();
        assert_eq!(w.len(), 1);
        let body = r#"{"elements":[{"type":"node","id":5,"lat":52.5,"lon":13.4,"tags":{"highway":"bus_stop","name":"Markt"}}]}"#;
        let s = parse_stops(body).unwrap();
        assert_eq!(s[0].name, "Markt");
        assert_eq!(w[0].class, Class::Street);
    }
}
