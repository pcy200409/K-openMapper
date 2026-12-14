//! A town from OpenStreetMap built the Korean way: each road of the Korean Road Package for
//! how many lanes it has, the buildings from the Korean building packs where one fits well
//! (the rest built from their outlines), and a junction only where it is simple (three or
//! four arms, a road going straight through, the others across it): a complex one is left
//! empty, its roads cut back, for the author to make by hand.

use glam::DVec2;

/// The Korean Road Package's cross-sections this uses.
const URBAN: &str = "Splines\\Korean Road Package\\Urban\\Asphalt_dark-Granite path_type1\\";
const ALLEY: &str = "Splines\\Korean Road Package\\Rural\\Black\\7m(l1l1l)YW.sli";
/// A two-lane road out of town: no pavements.
const RURAL: &str = "Splines\\Korean Road Package\\Rural\\Black\\8m(l1l1l)YW.sli";

/// How important a road is, from its `highway` tag: 0 trunk and primary roads, 1 secondary,
/// 2 tertiary, 3 residential and other streets, 4 service roads (and tracks).
pub fn rank_of(highway: &str) -> u8 {
    match highway.strip_suffix("_link").unwrap_or(highway) {
        "motorway" | "trunk" | "primary" => 0,
        "secondary" => 1,
        "tertiary" => 2,
        "residential" | "unclassified" | "living_street" => 3,
        _ => 4,
    }
}

/// The lanes OSM gives a road (`lanes`, both ways together), 0 when it does not say.
pub fn lanes_of(tag: &str) -> u8 {
    tag.split(';').next().and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(0)
}

/// The road type for a road of this rank, lanes (0: not known) and way, in a town (a city or
/// an eup: built up, its streets with pavements) or out of one.
pub fn road_type(rank: u8, lanes: u8, oneway: bool, town: bool) -> String {
    // (a service road or track: a lane with no pavements, in town as out of it)
    if rank >= 4 || (rank == 3 && !town) {
        return ALLEY.to_string();
    }
    // (one way first: a street of the town's lesser kind one way, as 중앙로480번길, was
    // built with a lane each way)
    if oneway {
        return format!("{URBAN}2lane(2[oneway])_path(3m).sli");
    }
    if rank == 3 {
        return format!("{URBAN}2lane(1+1)_path(3m).sli");
    }
    let lanes = match lanes {
        0 => match rank {
            0 => 4,
            _ => 2,
        },
        n => n,
    };
    let file = match lanes {
        0..=2 => "2lane(1+1)_path(3m).sli",
        3..=4 => "4lane(2+2)_path(4m).sli",
        5..=6 => "6lane(3+3)_path(4m).sli",
        _ => "8lane(4+4)_path(5m).sli",
    };
    if !town && lanes <= 2 {
        return RURAL.to_string();
    }
    format!("{URBAN}{file}")
}

/// Every road type [`road_type`] gives (to load them before building).
pub fn road_types() -> Vec<String> {
    let mut v: Vec<String> = ["2lane(1+1)_path(3m).sli", "2lane(2[oneway])_path(3m).sli", "4lane(2+2)_path(4m).sli", "6lane(3+3)_path(4m).sli", "8lane(4+4)_path(5m).sli"].iter().map(|f| format!("{URBAN}{f}")).collect();
    v.push(ALLEY.to_string());
    v.push(RURAL.to_string());
    v
}

/// Where a town is: the 100 m squares with ten buildings or more within the nine around them
/// (from the buildings' middles). None at all known: everywhere counts as town.
pub struct Towns {
    cells: std::collections::HashMap<(i64, i64), u32>,
}

impl Towns {
    pub fn new(buildings: &[DVec2]) -> Self {
        let mut cells: std::collections::HashMap<(i64, i64), u32> = Default::default();
        for b in buildings {
            *cells.entry(((b.x / 100.0).floor() as i64, (b.y / 100.0).floor() as i64)).or_default() += 1;
        }
        Towns { cells }
    }

    pub fn at(&self, p: DVec2) -> bool {
        if self.cells.is_empty() {
            return true;
        }
        let (cx, cy) = ((p.x / 100.0).floor() as i64, (p.y / 100.0).floor() as i64);
        let n: u32 = (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))).filter_map(|c| self.cells.get(&c)).sum();
        n >= 10
    }

    /// Whether most of a road lies in town.
    pub fn road(&self, points: &[DVec2]) -> bool {
        let n = points.iter().filter(|p| self.at(**p)).count();
        n * 2 >= points.len()
    }
}

/// The folders below `Sceneryobjects` buildings are taken from the Korean way (with what is
/// below them; `*` stands for any letters): the Korean packs, and the others that suit a Korean
/// town. What in them is no building (trees, helpers, flat things, small props) is left out
/// by its size and kind, and a model is used only where it fits the outline well.
pub const BUILDING_PACKS: &[&str] = &[
    "[618]", "[Busan]", "[Dodam]", "[Factories]", "[Gookbap]", "[Gyeongnam]", "[INCHEON]",
    "[Jinju Custom Crossway]", "[Jinju]", "[JSKOR]OmsiOBJ", "[KoreaRoute]", "[Meranzoa_s *]",
    "[Onsemiro City]", "[Royal Capital of Gaya]", "_praseod", "A_GHBC", "1", "181", "APT_SET",
    "CU", "Daewoo", "DavidM*", "Buildings", "Buildings_*", "Generic", "KOR_*", "KORApart",
    "KORApart(Sketchup)", "Koreamap_Specialobject", "Korean *", "Mcdonalds", "Namcheon Map Object",
    "Narae Bus", "NCCR_Generic", "sad_o_seza", "SereNity Object", "Suya Object", "Suya_s objects",
    "Suya's objects", "YC",
];

/// What a model of the building packs is, from its folder and file name: no building at all
/// (traffic lights, poles, road pieces, stops, signs...), or what kind of building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelKind {
    NoBuilding,
    Flats,
    House,
    Shop,
    Industrial,
    Office,
    /// A building the name says nothing more of.
    Unknown,
}

/// The kind of the model at `rel` (its path below the content folder).
pub fn model_kind(rel: &str) -> ModelKind {
    let n = rel.to_lowercase().replace('\\', "/");
    let file = n.rsplit('/').next().unwrap_or(&n);
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let file_has = |words: &[&str]| words.iter().any(|w| file.contains(w));
    // (a word on its own: `part` is no `apartment`)
    let token = |w: &str| n.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == w);
    if has(&["traffic", "ampel", "pole", "mast", "tfl", "signal", "streetlight", "lamp", "tollgate", "highway", "roadset", "roadmark", "asphalt", "junction", "crossing", "crossset", "crossway", "interchange", "intersection", "busstop", "bus_stop", "haltestelle", "tunnel", "bridge", "soundbarrier", "barrier", "fence", "zaun", "wegweiser", "schild", "streetfurniture", "directionsignal", "tree", "baum", "gasstation", "tankstelle", "platform", "bahnsteig", "ubahn", "railway", "stadium", "baseball", "doom", "dome", "airport", "terminal", "billboard", "kiosk", "bench", "toilet", "guard", "gate", "tower_crane", "kraftfahrt", "yonge", "median", "bollard"])
        || ["sign", "signs", "led", "wall", "tank", "road", "lane", "path", "attach", "rq", "car", "bus", "stop", "pylon"].iter().any(|w| token(w))
    {
        return ModelKind::NoBuilding;
    }
    if has(&["apt", "apart", "jugong", "prugio", "ipark", "hillstate", "raemian", "xii", "publichousing", "phousing", "housing", "wohnblock", "plattenbau", "아파트", "주공"]) {
        return ModelKind::Flats;
    }
    if file_has(&["sanga", "sangga", "shop", "store", "mart", "market", "mall", "plaza", "cafe", "restaurant", "gookbap", "bakery", "pharmacy", "department", "homeplus", "costco", "mcdonald", "gs25", "seven", "상가", "가게", "식당"]) || has(&["/cu/", "mcdonalds", "gookbap"]) || token("cu") {
        return ModelKind::Shop;
    }
    if has(&["house", "haus", "villa", "sanzip", "poddol", "hanok", "jutaek", "cottage", "주택", "빌라", "한옥"]) {
        return ModelKind::House;
    }
    if has(&["factory", "fabrik", "garage", "repair", "warehouse", "lager", "halle", "shed", "industr", "plant", "공장", "창고"]) {
        return ModelKind::Industrial;
    }
    if has(&["bank", "office", "buero", "corp", "univ", "school", "schule", "hospital", "clinic", "church", "insurance", "hotel", "center", "centre", "public", "police", "fire", "tower", "hall", "building", "학교", "병원", "교회", "은행"]) {
        return ModelKind::Office;
    }
    ModelKind::Unknown
}

/// How far from the right kind a model of this kind and height (m) is for a building of this
/// kind: 0 the right kind, more for a building the name says nothing of, None for one that
/// does not suit at all (a house for flats, anything but a factory for a factory: those are
/// built from their outlines instead).
pub fn suits(want: crate::osm_extrude::Style, kind: ModelKind, tall: f64) -> Option<f64> {
    use crate::osm_extrude::Style;
    use ModelKind::*;
    match (want, kind) {
        (_, NoBuilding) => None,
        (Style::Apartment, Flats) => Some(0.0),
        (Style::Apartment, Unknown) if tall >= 12.0 => Some(0.15),
        (Style::House, House) => Some(0.0),
        (Style::House, Unknown) if tall <= 10.0 => Some(0.15),
        (Style::House, Shop) if tall <= 8.0 => Some(0.3),
        (Style::Shop | Style::Mixed, Shop) => Some(0.0),
        (Style::Shop | Style::Mixed, Unknown) => Some(0.15),
        (Style::Shop | Style::Mixed, Office) if tall <= 20.0 => Some(0.25),
        (Style::Industrial, Industrial) => Some(0.0),
        (Style::Office, Office) => Some(0.0),
        (Style::Office, Unknown) => Some(0.15),
        (Style::Office, Shop) => Some(0.25),
        _ => None,
    }
}

/// The query for the ways the bus routes within a box run along, with their geometry.
pub fn bus_query(bbox: [f64; 4]) -> String {
    format!("[out:json][timeout:90];rel[\"route\"=\"bus\"]({:.6},{:.6},{:.6},{:.6});way(r);out geom;", bbox[0], bbox[1], bbox[2], bbox[3])
}

/// The lines (latitude, longitude) of a GeoJSON text (each LineString, MultiLineString's part)
/// or of an Overpass answer (each way's geometry): the ways buses go.
pub fn parse_lines(body: &str) -> Result<Vec<Vec<(f64, f64)>>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let pair = |p: &serde_json::Value| Some((p.get(1)?.as_f64()?, p.get(0)?.as_f64()?));
    if let Some(els) = v.get("elements").and_then(|e| e.as_array()) {
        for e in els {
            let g: Vec<(f64, f64)> = e.get("geometry").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|p| Some((p.get("lat")?.as_f64()?, p.get("lon")?.as_f64()?))).collect();
            if g.len() >= 2 {
                out.push(g);
            }
        }
        return Ok(out);
    }
    let features: Vec<&serde_json::Value> = match v.get("features").and_then(|f| f.as_array()) {
        Some(f) => f.iter().collect(),
        None => v.as_array().map(|a| a.iter().collect()).unwrap_or_default(),
    };
    for f in features {
        let Some(g) = f.get("geometry") else { continue };
        let parts: Vec<&serde_json::Value> = match g.get("type").and_then(|t| t.as_str()) {
            Some("LineString") => g.get("coordinates").into_iter().collect(),
            Some("MultiLineString") => g.get("coordinates").and_then(|c| c.as_array()).into_iter().flatten().collect(),
            _ => continue,
        };
        for part in parts {
            let line: Vec<(f64, f64)> = part.as_array().into_iter().flatten().filter_map(pair).collect();
            if line.len() >= 2 {
                out.push(line);
            }
        }
    }
    Ok(out)
}

/// The buses of a place from a GeoJSON file of one's own (the TAGO data, say): the ways they
/// go (LineStrings), their stops (Points, `name`) and each route's stops in order, one way of
/// it a MultiPoint (`route` its number, `name` its own).
#[derive(Clone, Debug, Default)]
pub struct Transit {
    pub lines: Vec<Vec<(f64, f64)>>,
    pub stops: Vec<crate::osm::Stop>,
    pub routes: Vec<crate::osm_lines::Route>,
}

pub fn parse_transit(body: &str) -> Result<Transit, String> {
    let mut t = Transit { lines: parse_lines(body)?, ..Default::default() };
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let pair = |p: &serde_json::Value| Some((p.get(1)?.as_f64()?, p.get(0)?.as_f64()?));
    for f in v.get("features").and_then(|f| f.as_array()).into_iter().flatten() {
        let Some(g) = f.get("geometry") else { continue };
        let prop = |k: &str| f.get("properties").and_then(|p| p.get(k)).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_default();
        match g.get("type").and_then(|t| t.as_str()) {
            Some("Point") => {
                if let Some(at) = g.get("coordinates").and_then(pair) {
                    t.stops.push(crate::osm::Stop { at, name: prop("name") });
                }
            }
            Some("MultiPoint") => {
                let stops: Vec<(f64, f64)> = g.get("coordinates").and_then(|c| c.as_array()).into_iter().flatten().filter_map(pair).collect();
                if stops.len() >= 2 {
                    let number = [prop("route"), prop("ref")].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
                    t.routes.push(crate::osm_lines::Route { number, name: prop("name"), stops });
                }
            }
            _ => {}
        }
    }
    Ok(t)
}

/// The buses of a GeoJSON file.
pub fn load_transit(path: &std::path::Path) -> Result<Transit, String> {
    let body = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_transit(&body)
}

/// An underpass (an OSM road in a tunnel, under a railway mostly): the road runs this far
/// below the ground where the tunnel is, coming down to it and up from it over ramps this
/// long, between concrete walls whose tops are flush with the ground.
pub const UNDERPASS_DEPTH: f64 = 4.5;
pub const UNDERPASS_RAMP: f64 = 50.0;
pub const WALL: &str = "Splines\\Korean Wallset\\ConcreteWall(5m).sli";
/// How far the wall's top stands above its line (`ConcreteWall(5m)`: 0.4 m up, 4.6 m down).
pub const WALL_TOP: f64 = 0.4;

/// A line's length.
pub fn line_length(line: &[DVec2]) -> f64 {
    line.windows(2).map(|w| (w[1] - w[0]).length()).sum()
}

/// Where along the line `p` is nearest to it: (metres along, metres off).
pub fn project(line: &[DVec2], p: DVec2) -> (f64, f64) {
    let mut best = (0.0, f64::MAX);
    let mut acc = 0.0;
    for w in line.windows(2) {
        let d = w[1] - w[0];
        let l = d.length();
        let t = if l > 1e-9 { ((p - w[0]).dot(d) / (l * l)).clamp(0.0, 1.0) } else { 0.0 };
        let off = (w[0] + d * t - p).length();
        if off < best.1 {
            best = (acc + t * l, off);
        }
        acc += l;
    }
    best
}

/// The point `s` metres along the line, and the way it runs there.
pub fn point_at(line: &[DVec2], s: f64) -> (DVec2, DVec2) {
    let mut acc = 0.0;
    for w in line.windows(2) {
        let d = w[1] - w[0];
        let l = d.length();
        if acc + l >= s && l > 1e-9 {
            return (w[0] + d * ((s - acc) / l).clamp(0.0, 1.0), d / l);
        }
        acc += l;
    }
    let n = line.len();
    let d = if n >= 2 { (line[n - 1] - line[n - 2]).normalize_or_zero() } else { DVec2::X };
    (line.last().copied().unwrap_or_default(), d)
}

/// Where a tunnel runs along a road (metres along it, from and to), when every point of
/// it lies on the road.
pub fn tunnel_along(road: &[DVec2], tunnel: &[DVec2]) -> Option<(f64, f64)> {
    if road.len() < 2 || tunnel.len() < 2 || tunnel.iter().any(|p| project(road, *p).1 > 4.0) {
        return None;
    }
    let (a, b) = (project(road, tunnel[0]).0, project(road, *tunnel.last().unwrap()).0);
    (a - b).abs().gt(&1.0).then(|| (a.min(b), a.max(b)))
}

/// How far below the ground the road runs `s` metres along it, the tunnel from `s0` to `s1`.
pub fn underpass_depth(s: f64, s0: f64, s1: f64) -> f64 {
    let out = if s < s0 { s0 - s } else if s > s1 { s - s1 } else { 0.0 };
    UNDERPASS_DEPTH * (1.0 - out / UNDERPASS_RAMP).max(0.0)
}

/// The Korean stop: the stop itself (the game's), and the shelter and the road marking that
/// stand with it, as the Korean maps have them: (model, right of it, ahead of it, turned by).
pub const STOP: &str = "Sceneryobjects\\Generic\\bus_stop.sco";
pub const STOP_DRESS: &[(&str, f64, f64, f64)] = &[
    ("Sceneryobjects\\KOR_Poddol\\BusStop_Shelter_2.sco", 3.3, -1.5, 90.0),
    ("Sceneryobjects\\Korean Sceneryobject\\Roadmark\\roadmark_busstop.sco", -1.4, -4.4, 0.0),
];

/// The bus routes' lines on the map, to ask how far a place is from them.
pub struct Along {
    cells: std::collections::HashMap<(i64, i64), Vec<(DVec2, DVec2)>>,
}

const CELL: f64 = 25.0;

impl Along {
    pub fn new(lines: &[Vec<DVec2>]) -> Self {
        let mut cells: std::collections::HashMap<(i64, i64), Vec<(DVec2, DVec2)>> = Default::default();
        for l in lines {
            for w in l.windows(2) {
                let (lo, hi) = (w[0].min(w[1]), w[0].max(w[1]));
                for x in (lo.x / CELL).floor() as i64..=(hi.x / CELL).floor() as i64 {
                    for y in (lo.y / CELL).floor() as i64..=(hi.y / CELL).floor() as i64 {
                        cells.entry((x, y)).or_default().push((w[0], w[1]));
                    }
                }
            }
        }
        Along { cells }
    }

    /// How far `p` is from the nearest route, looked for within `within` (beyond: infinite).
    pub fn dist(&self, p: DVec2, within: f64) -> f64 {
        let r = (within / CELL).ceil() as i64;
        let (cx, cy) = ((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64);
        let mut best = f64::INFINITY;
        for x in cx - r..=cx + r {
            for y in cy - r..=cy + r {
                for (a, b) in self.cells.get(&(x, y)).into_iter().flatten() {
                    let ab = *b - *a;
                    let t = if ab.length_squared() > 0.0 { ((p - *a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                    best = best.min((*a + ab * t - p).length());
                }
            }
        }
        if best <= within { best } else { f64::INFINITY }
    }
}

/// The parts of the roads that run along a bus route (within `within` m of it): a gap shorter
/// than 25 m between two such parts kept with them, a part shorter than 15 m left out.
pub fn roads_along(roads: &[crate::osm::Road], along: &Along, within: f64) -> Vec<crate::osm::Road> {
    let mut out = Vec::new();
    for r in roads {
        // the road every 4 m at most (its own points kept), each said near a route or not
        let mut pts: Vec<(DVec2, bool, f64)> = Vec::new();
        let mut run = 0.0;
        for (i, w) in r.points.windows(2).enumerate() {
            let n = ((w[1] - w[0]).length() / 4.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let p = w[0] + (w[1] - w[0]) * (k as f64 / n as f64);
                if let Some(last) = pts.last() {
                    run += (p - last.0).length();
                }
                let _ = i;
                pts.push((p, along.dist(p, within).is_finite(), run));
            }
        }
        if let Some(p) = r.points.last() {
            run += pts.last().map(|l| (*p - l.0).length()).unwrap_or(0.0);
            pts.push((*p, along.dist(*p, within).is_finite(), run));
        }
        // (a short gap between two parts along a route: the same street, kept)
        let mut i = 0;
        while i < pts.len() {
            if !pts[i].1 {
                let j = (i..pts.len()).find(|&j| pts[j].1).unwrap_or(pts.len());
                if i > 0 && j < pts.len() && pts[j].2 - pts[i - 1].2 < 25.0 {
                    for p in &mut pts[i..j] {
                        p.1 = true;
                    }
                }
                i = j;
            } else {
                i += 1;
            }
        }
        // the parts, of their points
        let mut i = 0;
        while i < pts.len() {
            if !pts[i].1 {
                i += 1;
                continue;
            }
            let j = (i..pts.len()).find(|&j| !pts[j].1).unwrap_or(pts.len());
            // (a short road kept when the route runs along all of it: a link between two)
            if pts[j - 1].2 - pts[i].2 >= 15.0 || (i == 0 && j == pts.len() && run > 3.0) {
                let mut points: Vec<DVec2> = vec![pts[i].0];
                // (the road's own points within, and the part's ends)
                for p in r.points.iter() {
                    let at = pts.iter().find(|q| (q.0 - *p).length() < 1e-6).map(|q| q.2);
                    if at.is_some_and(|a| a > pts[i].2 && a < pts[j - 1].2) {
                        points.push(*p);
                    }
                }
                points.push(pts[j - 1].0);
                out.push(crate::osm::Road { points, ..r.clone() });
            }
            i = j;
        }
    }
    out
}

/// Whether `name` is matched by `pat`, `*` standing for any letters (case ignored).
pub fn glob(pat: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pat.to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    // (the classic two-pointer match, going back to the last star on a miss)
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && p[i] != '*' && p[i] == n[j] {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// Why a junction whose arms leave it at these headings (degrees) is too complex to make on its
/// own; None when it is simple: three or four arms, none closer than 30° to the next, two
/// going on straight through (within 30° of a line) and the others across them within 50°
/// of a right angle (two across: in line with each other within 60°); or three arms well
/// apart (a Y, no two closer than 60°).
pub fn complexity(outs: &[f64]) -> Option<&'static str> {
    use crate::i18n::tr;
    let n = outs.len();
    if n > 4 {
        return Some(tr("more than four arms", "больше четырёх ветвей"));
    }
    if n < 3 {
        return None;
    }
    let diff = |a: f64, b: f64| (crate::roads::norm_deg(a - b + 180.0) - 180.0).abs();
    let mut hd: Vec<f64> = outs.iter().map(|h| crate::roads::norm_deg(*h)).collect();
    hd.sort_by(|a, b| a.total_cmp(b));
    let gap = (0..n).map(|i| crate::roads::norm_deg(hd[(i + 1) % n] - hd[i])).fold(360.0f64, f64::min);
    if gap < 30.0 {
        return Some(tr("two arms too close together", "две ветви слишком близко"));
    }
    // the two going on most nearly straight through
    let mut best: Option<(f64, usize, usize)> = None;
    for i in 0..n {
        for k in i + 1..n {
            let d = diff(outs[i], outs[k]);
            if d >= 150.0 && best.map_or(true, |b| d > b.0) {
                best = Some((d, i, k));
            }
        }
    }
    let Some((_, i, k)) = best else {
        return if n == 3 && gap >= 60.0 { None } else { Some(tr("no road goes straight through", "нет сквозной дороги")) };
    };
    let side: Vec<usize> = (0..n).filter(|s| *s != i && *s != k).collect();
    for s in &side {
        let across = diff(outs[*s], outs[i]);
        if (across - 90.0).abs() > 50.0 {
            return Some(tr("an arm meets at a slant", "ветвь примыкает под углом"));
        }
    }
    if side.len() == 2 && diff(outs[side[0]], outs[side[1]]) < 120.0 {
        return Some(tr("the side roads do not line up", "боковые дороги не на одной линии"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_road_gets_the_korean_type_for_its_lanes() {
        // (in town every street has its pavements; out of town a lane, a two-lane road none)
        assert!(road_type(3, 0, false, true).ends_with("2lane(1+1)_path(3m).sli"));
        assert!(road_type(3, 0, false, false).ends_with("7m(l1l1l)YW.sli"));
        assert!(road_type(4, 0, false, true).ends_with("7m(l1l1l)YW.sli"));
        assert!(road_type(1, 0, false, false).ends_with("8m(l1l1l)YW.sli"));
        assert!(road_type(0, 0, false, true).ends_with("4lane(2+2)_path(4m).sli"));
        assert!(road_type(1, 0, false, true).ends_with("2lane(1+1)_path(3m).sli"));
        assert!(road_type(0, 6, false, true).ends_with("6lane(3+3)_path(4m).sli"));
        assert!(road_type(0, 10, false, true).ends_with("8lane(4+4)_path(5m).sli"));
        assert!(road_type(0, 3, true, true).contains("oneway"));
        assert!(road_type(3, 0, true, true).contains("oneway"), "a lesser street one way");
        let town = Towns::new(&(0..12).map(|i| DVec2::new(i as f64 * 8.0, 20.0)).collect::<Vec<_>>());
        assert!(town.at(DVec2::new(50.0, 50.0)) && !town.at(DVec2::new(900.0, 900.0)));
        assert!(Towns::new(&[]).at(DVec2::new(900.0, 900.0)));
        assert_eq!(lanes_of("4"), 4);
        assert_eq!(lanes_of("2;3"), 2);
        assert_eq!(lanes_of(""), 0);
        assert_eq!(rank_of("primary_link"), 0);
        assert_eq!(rank_of("living_street"), 3);
        assert!(glob("KOR_*", "KOR_sanzip") && glob("Korean *", "korean PublicHousing") && glob("[Meranzoa_s *]", "[Meranzoa_s Buildings]"));
        assert!(!glob("KOR_*", "KORApart") && !glob("Buildings", "Buildings_MC") && glob("Buildings_*", "Buildings_MC"));
        assert_eq!(model_kind("Sceneryobjects\\KOR_Building\\JugongAPT_1.sco"), ModelKind::Flats);
        assert_eq!(model_kind("Sceneryobjects\\KOR_Building\\Sanga3.sco"), ModelKind::Shop);
        assert_eq!(model_kind("Sceneryobjects\\KOR_Building\\Factory_Blue.sco"), ModelKind::Industrial);
        assert_eq!(model_kind("Sceneryobjects\\KOR_Building\\KBbank.sco"), ModelKind::Office);
        assert_eq!(model_kind("Sceneryobjects\\KOR_sanzip\\a1.sco"), ModelKind::House);
        assert_eq!(model_kind("Sceneryobjects\\KOR_Building\\KOR_Busstop1-1.sco"), ModelKind::NoBuilding);
        assert_eq!(model_kind("Sceneryobjects\\[INCHEON]\\Trafficlight\\pole_a.sco"), ModelKind::NoBuilding);
        assert_eq!(model_kind("Sceneryobjects\\[Busan]\\b12.sco"), ModelKind::Unknown);
        use crate::osm_extrude::Style;
        assert_eq!(suits(Style::Apartment, ModelKind::Flats, 30.0), Some(0.0));
        assert_eq!(suits(Style::Apartment, ModelKind::House, 8.0), None);
        assert_eq!(suits(Style::Industrial, ModelKind::Shop, 6.0), None);
        for t in road_types() {
            assert!(t.starts_with("Splines\\Korean Road Package\\"));
        }
    }

    #[test]
    fn only_the_roads_along_a_bus_route_are_kept() {
        use crate::osm::{Class, Road};
        // a route along the x axis from 0 to 200; a road along it then turning away, and a
        // road far off
        let along = Along::new(&[vec![DVec2::new(0.0, 0.0), DVec2::new(200.0, 0.0)]]);
        let road = Road { class: Class::Main, oneway: false, points: vec![DVec2::new(-50.0, 3.0), DVec2::new(100.0, 3.0), DVec2::new(100.0, 150.0)], rank: 0, lanes: 4 };
        let far = Road { points: vec![DVec2::new(0.0, 80.0), DVec2::new(200.0, 80.0)], ..road.clone() };
        let kept = roads_along(&[road, far], &along, 15.0);
        assert_eq!(kept.len(), 1);
        let p = &kept[0].points;
        assert!(p[0].x > -15.0 && p[0].x < -8.0 && p.iter().any(|q| *q == DVec2::new(100.0, 3.0)));
        assert!(p.last().unwrap().y <= 16.0 && kept[0].lanes == 4);
        let lines = parse_lines(r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"LineString","coordinates":[[127.0,36.0],[127.1,36.1]]}}]}"#).unwrap();
        assert_eq!(lines, vec![vec![(36.0, 127.0), (36.1, 127.1)]]);
        let road = vec![DVec2::new(0.0, 0.0), DVec2::new(200.0, 0.0)];
        assert_eq!(tunnel_along(&road, &[DVec2::new(120.0, 1.0), DVec2::new(90.0, -1.0)]), Some((90.0, 120.0)));
        assert_eq!(tunnel_along(&road, &[DVec2::new(120.0, 9.0), DVec2::new(90.0, 9.0)]), None);
        assert_eq!(underpass_depth(100.0, 90.0, 120.0), UNDERPASS_DEPTH);
        assert!((underpass_depth(65.0, 90.0, 120.0) - UNDERPASS_DEPTH * 0.5).abs() < 1e-9);
        assert_eq!(underpass_depth(10.0, 90.0, 120.0), 0.0);
        let t = parse_transit(r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"route":"101","name":"a→b"},"geometry":{"type":"MultiPoint","coordinates":[[127.0,36.0],[127.1,36.1]]}},{"type":"Feature","properties":{"name":"논산역"},"geometry":{"type":"Point","coordinates":[127.09,36.2]}}]}"#).unwrap();
        assert_eq!(t.routes.len(), 1);
        assert_eq!(t.routes[0].number, "101");
        assert_eq!(t.stops[0].name, "논산역");
        assert!(t.lines.is_empty());
    }

    #[test]
    fn only_a_simple_junction_is_made() {
        // a crossroads, a T, a Y: simple
        assert_eq!(complexity(&[0.0, 90.0, 180.0, 270.0]), None);
        assert_eq!(complexity(&[0.0, 180.0, 95.0]), None);
        assert_eq!(complexity(&[0.0, 120.0, 240.0]), None);
        // five arms; two arms 20° apart; a side road at a slant; side roads out of line
        assert!(complexity(&[0.0, 72.0, 144.0, 216.0, 288.0]).is_some());
        assert!(complexity(&[0.0, 20.0, 180.0]).is_some());
        assert!(complexity(&[0.0, 180.0, 30.0 + 5.0]).is_some());
        assert!(complexity(&[0.0, 180.0, 60.0, 120.0]).is_some());
        // (two roads crossing at 70°: still a crossroads)
        assert_eq!(complexity(&[0.0, 70.0, 180.0, 250.0]), None);
    }
}
