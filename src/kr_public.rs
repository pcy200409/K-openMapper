//! South Korea's public data for the OSM builder, where OpenStreetMap has little: the
//! building register's outlines (floors, use) read straight from VWorld with the user's key
//! (`LT_C_BLDGINFO`: OpenStreetMap had 12 buildings of a square kilometre of Nonsan, the
//! register 2 762), and the national standard node-link (the transport ministry's road links,
//! `MOCT_LINK.shp` of its.go.kr) filling in OpenStreetMap's lane counts and one-way streets.
//! OpenStreetMap's roads keep their shape and their junctions: only what they say of their
//! lanes changes.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use egui::RichText;
use glam::DVec2;

use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::osm::{Class, Way};
use crate::osm_buildings::Building;
use crate::theme::pal;

// ------------------------------------------------------------------ buildings (VWorld)

/// The boxes (south, west, north, east) a box is asked for in: VWorld answers a box of about a
/// kilometre well, a thousand buildings a page.
pub fn blocks(bbox: [f64; 4], step: f64) -> Vec<[f64; 4]> {
    let [s, w, n, e] = bbox;
    // (counted, not added up: no block of a hair's width at the end)
    let rows = ((n - s) / step - 1e-9).ceil().max(0.0) as usize;
    let cols = ((e - w) / step - 1e-9).ceil().max(0.0) as usize;
    let mut v = Vec::new();
    for i in 0..rows {
        for j in 0..cols {
            let (la, lo) = (s + i as f64 * step, w + j as f64 * step);
            v.push([la, lo, (la + step).min(n), (lo + step).min(e)]);
        }
    }
    v
}

/// The request for one page of the building register in a block.
pub fn building_url(key: &str, b: [f64; 4], page: u32) -> String {
    format!(
        "https://api.vworld.kr/req/data?service=data&request=GetFeature&data=LT_C_BLDGINFO&key={key}&domain=http://localhost&geomFilter=BOX({:.6},{:.6},{:.6},{:.6})&size=1000&page={page}&format=json&crs=EPSG:4326&geometry=true&attribute=true",
        b[1], b[0], b[3], b[2]
    )
}

/// The features of one answer, and how many pages there are. An answer of nothing there is
/// none, not a failure.
pub fn page_features(body: &str) -> Result<(Vec<serde_json::Value>, u32), String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("VWorld: {e}"))?;
    let r = v.get("response").ok_or("VWorld: no answer")?;
    let num = |x: Option<&serde_json::Value>| x.and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))).unwrap_or(0) as u32;
    match r.get("status").and_then(|s| s.as_str()) {
        Some("OK") => {
            let f = r.pointer("/result/featureCollection/features").and_then(|f| f.as_array()).cloned().unwrap_or_default();
            Ok((f, num(r.pointer("/page/total")).max(1)))
        }
        Some("NOT_FOUND") => Ok((Vec::new(), 0)),
        _ => Err(format!("VWorld: {}", r.pointer("/error/text").and_then(|t| t.as_str()).unwrap_or("error"))),
    }
}

/// The register's buildings, one for each place: an outline drawn twice or three times over
/// (an old building and its new one) kept once, the one whose floors are known and newest. One
/// whose floors are not known (a shed, a building not in the register) stands as a house.
pub fn tidy(features: Vec<serde_json::Value>) -> Vec<serde_json::Value> {
    let prop = |f: &serde_json::Value, k: &str| f.pointer(&format!("/properties/{k}")).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| n.to_string()))).unwrap_or_default();
    let num = |f: &serde_json::Value, k: &str| prop(f, k).trim().parse::<f64>().unwrap_or(0.0);
    let centre = |f: &serde_json::Value| -> Option<(i64, i64)> {
        let g = f.get("geometry")?;
        let c = g.get("coordinates")?;
        let ring = if g.get("type")?.as_str()? == "MultiPolygon" { c.get(0)?.get(0)? } else { c.get(0)? };
        let pts: Vec<(f64, f64)> = ring.as_array()?.iter().filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect();
        if pts.is_empty() {
            return None;
        }
        let n = pts.len() as f64;
        // (a grid of about a metre)
        Some(((pts.iter().map(|p| p.0).sum::<f64>() / n * 1e5).round() as i64, (pts.iter().map(|p| p.1).sum::<f64>() / n * 1e5).round() as i64))
    };
    let better = |a: &serde_json::Value, b: &serde_json::Value| (num(a, "grnd_flr") > 0.0, prop(a, "useapr_day")) > (num(b, "grnd_flr") > 0.0, prop(b, "useapr_day"));
    let mut at: HashMap<(i64, i64), usize> = HashMap::new();
    let mut out: Vec<serde_json::Value> = Vec::new();
    for f in features {
        let Some(c) = centre(&f) else { continue };
        match at.get(&c) {
            Some(&i) => {
                if better(&f, &out[i]) {
                    out[i] = f;
                }
            }
            None => {
                at.insert(c, out.len());
                out.push(f);
            }
        }
    }
    for f in &mut out {
        if num(f, "grnd_flr") <= 0.0 && num(f, "height") <= 0.0 {
            if let Some(p) = f.get_mut("properties").and_then(|p| p.as_object_mut()) {
                p.insert("building".into(), "house".into());
            }
        }
    }
    out
}

/// One answer of VWorld, its text (the key is not said in a failure).
fn get(url: &str, key: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().user_agent(crate::geo::fetch::USER_AGENT).timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into();
    let mut r = agent.get(url).call().map_err(|e| format!("VWorld: {}", e.to_string().replace(key, "…")))?;
    let status = r.status().as_u16();
    let body = r.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(|e| format!("VWorld: {}", e.to_string().replace(key, "…")))?;
    if status != 200 {
        return Err(format!("VWorld: HTTP {status}"));
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// The building register's buildings of a box (south, west, north, east), read from VWorld.
pub fn vworld_buildings(key: &str, bbox: [f64; 4]) -> Result<Vec<Building>, String> {
    let mut all = Vec::new();
    for b in blocks(bbox, 0.01) {
        let mut page = 1;
        loop {
            let (f, pages) = page_features(&get(&building_url(key, b, page), key)?)?;
            all.extend(f);
            if page >= pages {
                break;
            }
            page += 1;
        }
    }
    let n = all.len();
    let kept = tidy(all);
    let fc = serde_json::json!({ "type": "FeatureCollection", "features": kept });
    let out = crate::osm_buildings::parse_geojson(&fc.to_string(), Some(bbox))?;
    log::info!("VWorld buildings: {} read, {} kept, {} in the box", n, kept_len(&fc), out.len());
    Ok(out)
}

fn kept_len(fc: &serde_json::Value) -> usize {
    fc.get("features").and_then(|f| f.as_array()).map(|a| a.len()).unwrap_or(0)
}

/// The building models in the order they are tried (each outline given a model of the first
/// group that has one fitting it): the Korean packs, then OMSI's own buildings, then other
/// countries' (`Buildings_*`), then the rest of the folders chosen. `rel`: `Sceneryobjects\\<folder>\\..`.
pub fn building_tiers(pool: &[String]) -> Vec<Vec<String>> {
    const STOCK: &[&str] = &["Generic", "Buildings", "Buildings_MC", "Buildings_RUE", "Buildings_DDR_RUE"];
    let tier = |rel: &str| -> usize {
        let top = rel.split('\\').nth(1).unwrap_or("");
        if STOCK.iter().any(|s| s.eq_ignore_ascii_case(top)) {
            1
        } else if crate::osm_korean::glob("Buildings_*", top) {
            2
        } else if top.to_lowercase().contains("kor") || crate::osm_korean::BUILDING_PACKS.iter().any(|p| crate::osm_korean::glob(p, top)) {
            0
        } else {
            3
        }
    };
    let mut v: Vec<Vec<String>> = vec![Vec::new(); 4];
    for r in pool {
        v[tier(r)].push(r.clone());
    }
    v.retain(|t| !t.is_empty());
    v
}

// ------------------------------------------------------------------ roads (node-link)

/// Latitude, longitude to Korea's EPSG:5186 (GRS80, transverse Mercator about 127° E, 38° N
/// at 200 000, 600 000 m): the node-link's own metres.
pub fn tm5186(lat: f64, lon: f64) -> DVec2 {
    let a = 6_378_137.0;
    let f = 1.0 / 298.257_222_101;
    let e2 = 2.0 * f - f * f;
    let ep2 = e2 / (1.0 - e2);
    let (k0, x0, y0) = (1.0, 200_000.0, 600_000.0);
    let lat0 = 38f64.to_radians();
    let lon0 = 127f64.to_radians();
    let m = |p: f64| {
        let (e4, e6) = (e2 * e2, e2 * e2 * e2);
        a * ((1.0 - e2 / 4.0 - 3.0 * e4 / 64.0 - 5.0 * e6 / 256.0) * p - (3.0 * e2 / 8.0 + 3.0 * e4 / 32.0 + 45.0 * e6 / 1024.0) * (2.0 * p).sin() + (15.0 * e4 / 256.0 + 45.0 * e6 / 1024.0) * (4.0 * p).sin() - (35.0 * e6 / 3072.0) * (6.0 * p).sin())
    };
    let p = lat.to_radians();
    let n = a / (1.0 - e2 * p.sin().powi(2)).sqrt();
    let t = p.tan().powi(2);
    let c = ep2 * p.cos().powi(2);
    let aa = (lon.to_radians() - lon0) * p.cos();
    let x = x0 + k0 * n * (aa + (1.0 - t + c) * aa.powi(3) / 6.0 + (5.0 - 18.0 * t + t * t + 72.0 * c - 58.0 * ep2) * aa.powi(5) / 120.0);
    let y = y0 + k0 * (m(p) - m(lat0) + n * p.tan() * (aa * aa / 2.0 + (5.0 - t + 9.0 * c + 4.0 * c * c) * aa.powi(4) / 24.0 + (61.0 - 58.0 * t + t * t + 600.0 * c - 330.0 * ep2) * aa.powi(6) / 720.0));
    DVec2::new(x, y)
}

/// One link of the node-link: one direction of a road (every road, divided or not, is two
/// links, one each way), its points (EPSG:5186 m) in its direction, its lanes that way.
#[derive(Clone, Debug)]
pub struct Link {
    pub pts: Vec<DVec2>,
    pub lanes: u8,
}

/// `MOCT_LINK.shp` of a file, a folder, or the zip its.go.kr gives (taken out beside it once).
pub fn find_links_file(p: &Path) -> Result<PathBuf, String> {
    let is = |p: &Path, ext: &str| p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case(ext));
    if is(p, "shp") {
        return Ok(p.to_path_buf());
    }
    if is(p, "zip") {
        let dir = p.with_extension("");
        if let Ok(f) = find_links_file(&dir) {
            return Ok(f);
        }
        let file = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", p.display()))?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = f.name().map_err(|e| e.to_string())?.replace('\\', "/");
            let base = name.rsplit('/').next().unwrap_or(&name).to_string();
            let upper = base.to_ascii_uppercase();
            if upper.starts_with("MOCT_LINK.") {
                let mut out = std::fs::File::create(dir.join(&base)).map_err(|e| e.to_string())?;
                std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
            }
        }
        return find_links_file(&dir);
    }
    if p.is_dir() {
        let mut stack = vec![(p.to_path_buf(), 0)];
        while let Some((d, depth)) = stack.pop() {
            for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?.flatten() {
                let q = e.path();
                if q.is_dir() && depth < 3 {
                    stack.push((q, depth + 1));
                } else if q.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("MOCT_LINK.shp")) {
                    return Ok(q);
                }
            }
        }
    }
    Err(format!("{}: {}", p.display(), tr("no MOCT_LINK.shp in it (the national standard node-link of its.go.kr)", "в нём нет MOCT_LINK.shp (национальный стандартный node-link с its.go.kr)")))
}

/// The file beside `shp` with this extension, whatever its case.
fn beside(shp: &Path, ext: &str) -> Option<PathBuf> {
    let stem = shp.file_stem()?.to_str()?.to_string();
    std::fs::read_dir(shp.parent()?).ok()?.flatten().map(|e| e.path()).find(|p| p.file_stem().and_then(|s| s.to_str()) == Some(stem.as_str()) && p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case(ext)))
}

/// The links of a shapefile within `area` (min x, min y, max x, max y, EPSG:5186 m), with their
/// lanes (`LANES`) from its table.
pub fn read_links(shp: &Path, area: [f64; 4]) -> Result<Vec<Link>, String> {
    if let Some(prj) = beside(shp, "prj").and_then(|p| std::fs::read_to_string(p).ok()) {
        if !prj.contains("600000") {
            return Err(format!("{}: {}", shp.display(), tr("not in EPSG:5186 (Korea 2000, central belt 2010) as the node-link is", "не в EPSG:5186 (Korea 2000, центральный пояс 2010), как node-link")));
        }
    }
    let file = std::fs::File::open(shp).map_err(|e| format!("{}: {e}", shp.display()))?;
    let mut f = std::io::BufReader::with_capacity(1 << 20, file);
    let mut head = [0u8; 100];
    f.read_exact(&mut head).map_err(|e| format!("{}: {e}", shp.display()))?;
    if i32::from_be_bytes(head[0..4].try_into().unwrap()) != 9994 {
        return Err(format!("{}: {}", shp.display(), tr("not a shapefile", "не shapefile")));
    }
    let le = |b: &[u8], i: usize| f64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    let li = |b: &[u8], i: usize| i32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let mut kept: Vec<(usize, Vec<Vec<DVec2>>)> = Vec::new();
    let mut i = 0usize;
    let mut rh = [0u8; 8];
    let mut c = Vec::new();
    loop {
        if f.read_exact(&mut rh).is_err() {
            break;
        }
        let len = i32::from_be_bytes(rh[4..8].try_into().unwrap()).max(0) as usize * 2;
        c.resize(len, 0);
        f.read_exact(&mut c).map_err(|e| format!("{}: {e}", shp.display()))?;
        let index = i;
        i += 1;
        if len < 44 || !matches!(li(&c, 0), 3 | 13 | 23) {
            continue;
        }
        let (x0, y0, x1, y1) = (le(&c, 4), le(&c, 12), le(&c, 20), le(&c, 28));
        if x1 < area[0] || x0 > area[2] || y1 < area[1] || y0 > area[3] {
            continue;
        }
        let (np, nq) = (li(&c, 36).max(0) as usize, li(&c, 40).max(0) as usize);
        let at = 44 + 4 * np;
        if c.len() < at + 16 * nq {
            continue;
        }
        let pts: Vec<DVec2> = (0..nq).map(|k| DVec2::new(le(&c, at + 16 * k), le(&c, at + 16 * k + 8))).collect();
        let mut starts: Vec<usize> = (0..np).map(|k| li(&c, 44 + 4 * k).max(0) as usize).collect();
        starts.push(nq);
        let parts: Vec<Vec<DVec2>> = starts.windows(2).filter(|w| w[0] < w[1] && w[1] <= nq).map(|w| pts[w[0]..w[1]].to_vec()).collect();
        kept.push((index, parts));
    }
    // the table: each kept record's lanes
    let dbf = beside(shp, "dbf").ok_or_else(|| format!("{}: {}", shp.display(), tr("its .dbf is missing", "нет его .dbf")))?;
    let mut d = std::fs::File::open(&dbf).map_err(|e| format!("{}: {e}", dbf.display()))?;
    let mut h = [0u8; 32];
    d.read_exact(&mut h).map_err(|e| e.to_string())?;
    let head_len = u16::from_le_bytes([h[8], h[9]]) as u64;
    let rec_len = u16::from_le_bytes([h[10], h[11]]) as usize;
    let mut fields = vec![0u8; head_len as usize - 32];
    d.read_exact(&mut fields).map_err(|e| e.to_string())?;
    let (mut off, mut lanes_at) = (1usize, None);
    for fd in fields.chunks(32).take_while(|fd| fd.len() == 32 && fd[0] != 0x0D) {
        let name = String::from_utf8_lossy(&fd[..11]).trim_end_matches('\0').trim().to_ascii_uppercase();
        let w = fd[16] as usize;
        if name == "LANES" {
            lanes_at = Some((off, w));
        }
        off += w;
    }
    let lanes_at = lanes_at.ok_or_else(|| format!("{}: {}", dbf.display(), tr("no LANES column", "нет столбца LANES")))?;
    let mut rec = vec![0u8; rec_len];
    let mut out = Vec::new();
    for (index, parts) in kept {
        d.seek(SeekFrom::Start(head_len + (index * rec_len) as u64)).map_err(|e| e.to_string())?;
        if d.read_exact(&mut rec).is_err() {
            continue;
        }
        let field = |(o, w): (usize, usize)| String::from_utf8_lossy(&rec[o..(o + w).min(rec.len())]).trim().to_string();
        let lanes = field(lanes_at).parse::<f64>().map(|v| v.round().clamp(0.0, 12.0) as u8).unwrap_or(0);
        for pts in parts {
            out.push(Link { pts, lanes });
        }
    }
    Ok(out)
}

/// What the node-link changed of OpenStreetMap's roads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub looked: usize,
    pub matched: usize,
    pub lanes: usize,
    pub oneway: usize,
    pub reversed: usize,
    pub disputed: usize,
}

impl Report {
    pub fn text(&self, links: usize) -> String {
        format!(
            "{} {links} · {} {}/{} · {} {} · {} {} · {} {}",
            tr("node-link links:", "звеньев node-link:"),
            tr("roads matched", "дорог совпало"),
            self.matched,
            self.looked,
            tr("lanes changed", "полос изменено"),
            self.lanes,
            tr("made one-way", "сделано односторонними"),
            self.oneway + self.reversed,
            tr("one-way the other way in the node-link, left", "одностороннее наоборот в node-link, оставлено"),
            self.disputed
        )
    }
}

/// OpenStreetMap's main roads and streets with their lanes and one-way-ness as the node-link has
/// them: each way followed every 4 m, the links running along it within 10 m (turned no more
/// than 25° from it) found each way. Links both ways: open both ways, their lanes added; links
/// one way only: one-way that way (turned round if OpenStreetMap drew it the other way), unless
/// the other way's links run within 30 m (a divided road drawn as one line: open both ways, its
/// two sides' lanes added). Traffic keeps right: a link this way counts on the line's right only,
/// one the other way on its left (a road beside is not this one). A way is judged on six tenths of it at least; one OpenStreetMap calls one-way stays one-way, its
/// lanes those of its own way. `to_m`: latitude, longitude to the links' metres.
pub fn correct(ways: &[Way], links: &[Link], to_m: impl Fn(f64, f64) -> DVec2) -> (Vec<Way>, Report) {
    const CELL: f64 = 25.0;
    const NEAR: f64 = 10.0;
    // (the other way of a divided road: its carriageways' links some 15 m either side)
    const WIDE: f64 = 30.0;
    let along = 25f64.to_radians().cos();
    let mut grid: HashMap<(i64, i64), Vec<(usize, usize)>> = HashMap::new();
    for (li, l) in links.iter().enumerate() {
        for (si, s) in l.pts.windows(2).enumerate() {
            let (lo, hi) = (s[0].min(s[1]) - DVec2::splat(WIDE), s[0].max(s[1]) + DVec2::splat(WIDE));
            for x in (lo.x / CELL).floor() as i64..=(hi.x / CELL).floor() as i64 {
                for y in (lo.y / CELL).floor() as i64..=(hi.y / CELL).floor() as i64 {
                    grid.entry((x, y)).or_default().push((li, si));
                }
            }
        }
    }
    let mut report = Report::default();
    let median = |v: &mut Vec<u8>| -> u8 {
        v.sort_unstable();
        v.get(v.len() / 2).copied().unwrap_or(0)
    };
    let mut out = Vec::with_capacity(ways.len());
    for w in ways {
        if !matches!(w.class, Class::Main | Class::Street) || w.geometry.len() < 2 {
            out.push(w.clone());
            continue;
        }
        let pts: Vec<DVec2> = w.geometry.iter().map(|p| to_m(p.0, p.1)).collect();
        let total: f64 = pts.windows(2).map(|s| (s[1] - s[0]).length()).sum();
        if total < 20.0 {
            out.push(w.clone());
            continue;
        }
        report.looked += 1;
        let (mut n, mut nf, mut nb, mut nfw, mut nbw) = (0usize, 0usize, 0usize, 0usize, 0usize);
        let (mut lf, mut lb, mut lfw, mut lbw) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut s0 = 0.0;
        for s in pts.windows(2) {
            let seg = s[1] - s[0];
            let len = seg.length();
            if len < 1e-6 {
                continue;
            }
            let d = seg / len;
            let mut t = 0.0;
            while t < len {
                let at = s0 + t;
                // (not at the ends: there the crossing roads' links lie)
                if at > 4.0 && at < total - 4.0 {
                    let p = s[0] + d * t;
                    n += 1;
                    let (mut f, mut b): (Option<(f64, u8, f64)>, Option<(f64, u8, f64)>) = (None, None);
                    let (mut fw, mut bw): (Option<(f64, u8)>, Option<(f64, u8)>) = (None, None);
                    let c = ((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64);
                    for &(li, si) in grid.get(&c).into_iter().flatten() {
                        let (a, bb) = (links[li].pts[si], links[li].pts[si + 1]);
                        let sv = bb - a;
                        let sl = sv.length();
                        if sl < 1e-6 {
                            continue;
                        }
                        let u = sv / sl;
                        let cos = d.dot(u);
                        if cos.abs() < along {
                            continue;
                        }
                        let q = a + u * (p - a).dot(u).clamp(0.0, sl);
                        let dist = (q - p).length();
                        if dist > WIDE {
                            continue;
                        }
                        // (traffic keeps right: a link this way lies on the line's right, one the
                        // other way on its left, give or take 3 m; else it is a road beside)
                        let side = d.perp_dot(q - p);
                        if (cos > 0.0 && side > 3.0) || (cos < 0.0 && side < -3.0) {
                            continue;
                        }
                        let wide = if cos > 0.0 { &mut fw } else { &mut bw };
                        if wide.map(|x| dist < x.0).unwrap_or(true) {
                            *wide = Some((dist, links[li].lanes));
                        }
                        if dist > NEAR {
                            continue;
                        }
                        let slot = if cos > 0.0 { &mut f } else { &mut b };
                        if slot.map(|x| dist < x.0).unwrap_or(true) {
                            *slot = Some((dist, links[li].lanes, side));
                        }
                    }
                    // (both ways on one side, away from it: a road beside this one, the nearer kept)
                    if let (Some(x), Some(y)) = (f, b) {
                        if x.2.signum() == y.2.signum() && x.0 > 3.0 && y.0 > 3.0 {
                            if x.0 < y.0 {
                                b = None;
                            } else {
                                f = None;
                            }
                        }
                    }
                    if let Some(x) = f {
                        nf += 1;
                        if x.1 > 0 {
                            lf.push(x.1);
                        }
                    }
                    if let Some(y) = b {
                        nb += 1;
                        if y.1 > 0 {
                            lb.push(y.1);
                        }
                    }
                    if let Some(x) = fw {
                        nfw += 1;
                        if x.1 > 0 {
                            lfw.push(x.1);
                        }
                    }
                    if let Some(y) = bw {
                        nbw += 1;
                        if y.1 > 0 {
                            lbw.push(y.1);
                        }
                    }
                }
                t += 4.0;
            }
            s0 += len;
        }
        let mut w2 = w.clone();
        if n < 3 {
            out.push(w2);
            continue;
        }
        let (cf, cb) = (nf as f64 / n as f64, nb as f64 / n as f64);
        let (cfw, cbw) = (nfw as f64 / n as f64, nbw as f64 / n as f64);
        let (mf, mb, mfw, mbw) = (median(&mut lf), median(&mut lb), median(&mut lfw), median(&mut lbw));
        if cf >= 0.6 || cb >= 0.6 {
            report.matched += 1;
        }
        let lanes = if w.oneway {
            if cf >= 0.6 {
                Some(mf)
            } else if cb >= 0.6 && cfw < 0.2 {
                report.disputed += 1;
                None
            } else {
                None
            }
        } else if cf >= 0.6 && cb >= 0.6 {
            Some(mf.saturating_add(mb).min(12))
        } else if cf >= 0.6 && cbw >= 0.6 {
            Some(mf.saturating_add(mbw).min(12))
        } else if cb >= 0.6 && cfw >= 0.6 {
            Some(mb.saturating_add(mfw).min(12))
        } else if cf >= 0.6 && cbw < 0.2 {
            w2.oneway = true;
            report.oneway += 1;
            Some(mf)
        } else if cb >= 0.6 && cfw < 0.2 {
            w2.oneway = true;
            w2.nodes.reverse();
            w2.geometry.reverse();
            report.reversed += 1;
            Some(mb)
        } else {
            None
        };
        if let Some(l) = lanes.filter(|l| *l > 0 && *l != w.lanes) {
            w2.lanes = l;
            report.lanes += 1;
        }
        out.push(w2);
    }
    (out, report)
}

/// The box (south, west, north, east) in the node-link's metres, a little wider.
pub fn area_of(bbox: [f64; 4]) -> [f64; 4] {
    let corners = [tm5186(bbox[0], bbox[1]), tm5186(bbox[0], bbox[3]), tm5186(bbox[2], bbox[1]), tm5186(bbox[2], bbox[3])];
    let lo = corners.iter().fold(DVec2::splat(f64::MAX), |a, c| a.min(*c)) - DVec2::splat(100.0);
    let hi = corners.iter().fold(DVec2::splat(f64::MIN), |a, c| a.max(*c)) + DVec2::splat(100.0);
    [lo.x, lo.y, hi.x, hi.y]
}

/// The node-link of a file, folder or zip read for a box and laid onto these ways.
pub fn correct_from(path: &Path, ways: &[Way], bbox: [f64; 4]) -> Result<(Vec<Way>, String), String> {
    let shp = find_links_file(path)?;
    let links = read_links(&shp, area_of(bbox))?;
    if links.is_empty() {
        return Err(tr("The node-link has no road on the map's place (it covers South Korea only)", "В node-link нет дорог на месте карты (он только для Южной Кореи)").into());
    }
    let (w, r) = correct(ways, &links, tm5186);
    log::info!("node-link: {:?} ({} links)", r, links.len());
    Ok((w, r.text(links.len())))
}

// ------------------------------------------------------------------ in the OSM window

/// The OSM window's part for Korean public data: the VWorld key (from the Real place window's
/// keys) and the node-link correction of the roads.
#[derive(Default)]
pub struct KrUi {
    /// The VWorld key, set each frame from the preferences.
    pub key: Option<String>,
    /// OpenStreetMap's ways as downloaded, kept while the node-link's are used.
    pub raw_ways: Option<Vec<Way>>,
    nodelink: Option<PathBuf>,
    nrx: Option<Receiver<Result<(Vec<Way>, String), String>>>,
    /// OpenStreetMap's own ways to go back to, next frame.
    back: Option<Vec<Way>>,
}

impl KrUi {
    /// A correction read: the ways to use, and what it did.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Result<(Vec<Way>, String), String>> {
        if let Some(w) = self.back.take() {
            return Some(Ok((w, tr("Lanes and one-way streets from OpenStreetMap again", "Снова полосы и одностороннее движение из OpenStreetMap").to_string())));
        }
        let rx = self.nrx.as_ref()?;
        match rx.try_recv() {
            Ok(r) => {
                self.nrx = None;
                if r.is_err() {
                    self.nodelink = None;
                }
                Some(r)
            }
            Err(_) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                None
            }
        }
    }

    /// A new download of OpenStreetMap: no correction on it yet.
    pub fn downloaded(&mut self) {
        self.raw_ways = None;
        self.nodelink = None;
    }

    /// The building register from VWorld instead of OpenStreetMap's outlines: Some(the reading
    /// begun) when clicked.
    pub fn buildings_button(&self, ui: &mut egui::Ui, bbox: Option<[f64; 4]>, free: bool) -> Option<Receiver<Result<Vec<Building>, String>>> {
        let r = ui.add_enabled(free && self.key.is_some() && bbox.is_some(), egui::Button::new(icons::labelled(Icon::Public, tr("From VWorld", "Из VWorld"))).small());
        let r = r.on_hover_text(tr("South Korea's building register (VWorld): every building's outline with its floors and use, where OpenStreetMap has few", "Реестр зданий Южной Кореи (VWorld): контур каждого здания с этажностью и назначением, где в OpenStreetMap их мало"));
        let r = r.on_disabled_hover_text(tr("Enter your VWorld key first: Real place > Keys for more sources (issued for http://localhost at vworld.kr)", "Сначала введите ключ VWorld: «Реальное место» > «Ключи для других источников» (выдаётся для http://localhost на vworld.kr)"));
        if !r.clicked() {
            return None;
        }
        let (key, b) = (self.key.clone()?, bbox?);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(vworld_buildings(&key, b));
        });
        Some(rx)
    }

    /// The node-link row: correct the downloaded roads' lanes and one-way streets with it, or
    /// go back to OpenStreetMap's (both come by [`Self::poll`]).
    pub fn roads_row(&mut self, ui: &mut egui::Ui, ways: Option<&Vec<Way>>, bbox: Option<[f64; 4]>) {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(18.0);
            let name = match &self.nodelink {
                Some(p) => format!("{} {}", tr("lanes from", "полосы из"), p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                None => tr("lanes and one-way streets from OpenStreetMap", "полосы и одностороннее движение из OpenStreetMap").to_string(),
            };
            ui.label(RichText::new(name).small().color(if self.nodelink.is_some() { pal().text_strong } else { pal().text_dim }));
            let can = self.nrx.is_none() && ways.is_some() && bbox.is_some();
            let r = ui.add_enabled(can, egui::Button::new(icons::labelled(Icon::Road, tr("From the node-link…", "Из node-link…"))).small());
            let r = r.on_hover_text(tr("South Korea's national standard node-link (its.go.kr, its zip, folder or MOCT_LINK.shp): the roads' lanes and one-way streets as it has them, OpenStreetMap's shapes and junctions kept", "Национальный стандартный node-link Южной Кореи (its.go.kr: его zip, папка или MOCT_LINK.shp): полосы и одностороннее движение дорог как в нём, формы и перекрёстки OpenStreetMap сохраняются"));
            if r.clicked() {
                if let (Some(p), Some(w), Some(b)) = (rfd::FileDialog::new().add_filter("node-link", &["zip", "shp"]).set_title(tr("The national standard node-link (zip or MOCT_LINK.shp)", "Национальный стандартный node-link (zip или MOCT_LINK.shp)")).pick_file(), ways, bbox) {
                    let raw = self.raw_ways.get_or_insert_with(|| w.clone()).clone();
                    let (tx, rx) = channel();
                    let path = p.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(correct_from(&path, &raw, b));
                    });
                    self.nodelink = Some(p);
                    self.nrx = Some(rx);
                }
            }
            if self.nrx.is_some() {
                ui.spinner();
            }
            if self.nodelink.is_some() && self.nrx.is_none() && icons::small(ui, Icon::Close, tr("Back to OpenStreetMap's", "Вернуть из OpenStreetMap")).clicked() {
                self.back = self.raw_ways.take();
                self.nodelink = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_of_korea_is_met_at_its_origin_and_keeps_metres() {
        let o = tm5186(38.0, 127.0);
        assert!((o - DVec2::new(200_000.0, 600_000.0)).length() < 1e-6, "{o}");
        // a degree of latitude at Nonsan about 110.95 km, a degree of longitude 89.9 km
        let a = tm5186(36.0, 127.1);
        let b = tm5186(37.0, 127.1);
        assert!(((b - a).length() - 110_950.0).abs() < 150.0, "{}", (b - a).length());
        let c = tm5186(36.2, 127.6);
        let d = tm5186(36.2, 127.0);
        assert!(((c - d).length() / 0.6 - 89_900.0).abs() < 300.0, "{}", (c - d).length() / 0.6);
        assert!(c.x > 200_000.0 && d.x < 200_000.0 + 1.0);
    }

    #[test]
    fn korean_buildings_are_tried_first_then_omsis_then_other_countries() {
        let pool: Vec<String> = ["Sceneryobjects\\Buildings_Moscow\\a.sco", "Sceneryobjects\\My Town\\b.sco", "Sceneryobjects\\KOR_Apart\\c.sco", "Sceneryobjects\\Generic\\d.sco", "Sceneryobjects\\[Busan]\\e.sco", "Sceneryobjects\\Buildings_MC\\f.sco"].iter().map(|s| s.to_string()).collect();
        let t = building_tiers(&pool);
        let tops: Vec<Vec<&str>> = t.iter().map(|g| g.iter().map(|r| r.split('\\').nth(1).unwrap()).collect()).collect();
        assert_eq!(tops, vec![vec!["KOR_Apart", "[Busan]"], vec!["Generic", "Buildings_MC"], vec!["Buildings_Moscow"], vec!["My Town"]]);
        assert!(building_tiers(&[]).is_empty());
    }

    /// The register of a square kilometre of Nonsan read from VWorld (the key in VWORLD_API_KEY).
    #[test]
    #[ignore]
    fn nonsans_buildings_come_from_vworld() {
        let key = std::env::var("VWORLD_API_KEY").expect("VWORLD_API_KEY");
        let b = vworld_buildings(&key, [36.2015, 127.0835, 36.2095, 127.0935]).unwrap();
        let known = b.iter().filter(|b| b.known).count();
        eprintln!("nonsan: {} buildings, {} of known height", b.len(), known);
        assert!(b.len() > 2000 && known > 1000);
    }

    /// The node-link of NODELINK (its zip) laid onto OpenStreetMap's roads of a square kilometre of
    /// Nonsan; each way before and after written to NODELINK_OUT for a look over the photograph.
    #[test]
    #[ignore]
    fn nonsans_roads_take_the_node_links_lanes() {
        let path = PathBuf::from(std::env::var("NODELINK").expect("NODELINK"));
        let b = [36.2015, 127.0835, 36.2095, 127.0935];
        let t = std::time::Instant::now();
        let shp = find_links_file(&path).unwrap();
        let links = read_links(&shp, area_of(b)).unwrap();
        eprintln!("nonsan: {} links read in {:.1} s", links.len(), t.elapsed().as_secs_f64());
        let ways = crate::osm::parse(&crate::geo::fetch::overpass(&crate::osm::query(b)).unwrap()).unwrap();
        let (out, r) = correct(&ways, &links, tm5186);
        eprintln!("nonsan: {r:?}");
        if let Ok(o) = std::env::var("NODELINK_OUT") {
            let rows: Vec<serde_json::Value> = ways.iter().zip(&out).map(|(a, z)| serde_json::json!({"class": format!("{:?}", a.class), "geometry": a.geometry, "before": [a.lanes, a.oneway], "after": [z.lanes, z.oneway], "turned": a.geometry.first() != z.geometry.first()})).collect();
            let ls: Vec<serde_json::Value> = links.iter().map(|l| serde_json::json!({"lanes": l.lanes, "pts": l.pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()})).collect();
            std::fs::write(o, serde_json::json!({"ways": rows, "links": ls}).to_string()).unwrap();
        }
        assert!(r.matched > 40, "{r:?}");
        // (no road of three lanes or more made one-way: a divided road drawn as one line)
        assert!(ways.iter().zip(&out).all(|(a, z)| a.oneway == z.oneway || a.lanes < 3), "a wide road made one-way");
    }

    #[test]
    fn a_box_is_asked_for_in_blocks_and_pages_are_read() {
        let b = blocks([36.0, 127.0, 36.025, 127.012], 0.01);
        assert_eq!(b.len(), 3 * 2);
        let l = b.last().unwrap();
        assert!((l[0] - 36.02).abs() < 1e-9 && (l[1] - 127.01).abs() < 1e-9 && l[2] == 36.025 && l[3] == 127.012, "{l:?}");
        let url = building_url("K", [36.0, 127.0, 36.01, 127.01], 2);
        assert!(url.contains("BOX(127.000000,36.000000,127.010000,36.010000)") && url.contains("page=2") && url.contains("LT_C_BLDGINFO"));
        let ok = r#"{"response":{"status":"OK","page":{"total":"3","current":"1"},"result":{"featureCollection":{"features":[{"type":"Feature"}]}}}}"#;
        assert_eq!(page_features(ok).map(|(f, p)| (f.len(), p)), Ok((1, 3)));
        assert_eq!(page_features(r#"{"response":{"status":"NOT_FOUND"}}"#).map(|(f, p)| (f.len(), p)), Ok((0, 0)));
        assert!(page_features(r#"{"response":{"status":"ERROR","error":{"text":"인증키 오류"}}}"#).unwrap_err().contains("인증키"));
    }

    fn building(lon: f64, floors: &str, year: &str) -> serde_json::Value {
        serde_json::json!({"type":"Feature","geometry":{"type":"MultiPolygon","coordinates":[[[[lon,36.0],[lon+0.0001,36.0],[lon+0.0001,36.0001],[lon,36.0001],[lon,36.0]]]]},
            "properties":{"grnd_flr":floors,"height":"0","usability":"01000","useapr_day":year}})
    }

    #[test]
    fn an_outline_drawn_twice_is_kept_once_and_one_of_unknown_floors_stands_as_a_house() {
        let kept = tidy(vec![building(127.0, "0", "19800101"), building(127.0, "3", "20100101"), building(127.0, "2", "19900101"), building(127.001, "0", "")]);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0]["properties"]["grnd_flr"], "3", "the one whose floors are known, the newest");
        assert_eq!(kept[1]["properties"]["building"], "house");
        let fc = serde_json::json!({"type":"FeatureCollection","features":kept});
        let b = crate::osm_buildings::parse_geojson(&fc.to_string(), None).unwrap();
        assert_eq!(b.len(), 2);
        assert!((b[0].height - 10.5).abs() < 1e-9 && b[0].known, "three floors: {}", b[0].height);
    }

    fn way(geometry: &[(f64, f64)], oneway: bool, lanes: u8) -> Way {
        Way { class: Class::Street, oneway, rank: 3, lanes, nodes: (1..=geometry.len() as i64).collect(), geometry: geometry.to_vec(), tunnel: false }
    }

    /// Metres east, north about (0, 0) as latitude (y), longitude (x) for the tests' own frame.
    fn m(y: f64, x: f64) -> (f64, f64) {
        (y, x)
    }

    #[test]
    fn the_node_links_lanes_and_one_way_streets_go_onto_openstreetmaps_roads() {
        let id = |la: f64, lo: f64| DVec2::new(lo, la);
        let east = |y: f64, lanes: u8| Link { pts: vec![DVec2::new(-10.0, y), DVec2::new(210.0, y)], lanes };
        let west = |y: f64, lanes: u8| Link { pts: vec![DVec2::new(210.0, y), DVec2::new(-10.0, y)], lanes };
        // a street open both ways: a link each way 3 m either side; one eastbound only; one
        // OpenStreetMap drew westwards that runs eastwards only; one with nothing along it
        let links = vec![east(-3.0, 2), west(3.0, 2), east(100.0, 1), east(200.0, 1)];
        let ways = vec![
            way(&[m(0.0, 0.0), m(0.0, 200.0)], false, 0),
            way(&[m(100.0, 0.0), m(100.0, 200.0)], false, 2),
            way(&[m(200.0, 200.0), m(200.0, 0.0)], false, 0),
            way(&[m(300.0, 0.0), m(300.0, 200.0)], false, 0),
        ];
        let (out, r) = correct(&ways, &links, id);
        assert_eq!((out[0].oneway, out[0].lanes), (false, 4), "both ways: 2 + 2");
        assert_eq!((out[1].oneway, out[1].lanes), (true, 1), "eastbound only: one-way, its lane");
        assert!(out[2].oneway && out[2].geometry[0].1 < out[2].geometry[1].1 && out[2].nodes == vec![2, 1], "turned round to run east");
        assert_eq!((out[3].oneway, out[3].lanes), (false, 0), "nothing along it: as it was");
        assert_eq!(r, Report { looked: 4, matched: 3, lanes: 3, oneway: 1, reversed: 1, disputed: 0 });
    }

    #[test]
    fn a_divided_road_drawn_as_one_line_stays_open_both_ways() {
        let id = |la: f64, lo: f64| DVec2::new(lo, la);
        // a median: the eastbound links 4 m south of the line, the westbound 16 m north
        let links = vec![Link { pts: vec![DVec2::new(-10.0, -4.0), DVec2::new(210.0, -4.0)], lanes: 2 }, Link { pts: vec![DVec2::new(210.0, 16.0), DVec2::new(-10.0, 16.0)], lanes: 2 }];
        let (out, r) = correct(&[way(&[m(0.0, 0.0), m(0.0, 200.0)], false, 4)], &links, id);
        assert_eq!((out[0].oneway, out[0].lanes), (false, 4), "{r:?}");
        assert_eq!(r.oneway + r.reversed, 0);
    }

    #[test]
    fn a_road_beside_a_street_does_not_give_it_its_lanes_and_a_one_way_street_keeps_its_way() {
        let id = |la: f64, lo: f64| DVec2::new(lo, la);
        // a four-lane road's links 7 and 13 m to the north of a lane-less alley
        let links = vec![
            Link { pts: vec![DVec2::new(-10.0, 7.0), DVec2::new(210.0, 7.0)], lanes: 2 },
            Link { pts: vec![DVec2::new(210.0, 13.0), DVec2::new(-10.0, 13.0)], lanes: 2 },
            Link { pts: vec![DVec2::new(210.0, 100.0), DVec2::new(-10.0, 100.0)], lanes: 3 },
        ];
        let ways = vec![way(&[m(0.0, 0.0), m(0.0, 200.0)], false, 0), way(&[m(100.0, 0.0), m(100.0, 200.0)], true, 0)];
        let (out, r) = correct(&ways, &links, id);
        assert_eq!((out[0].oneway, out[0].lanes), (false, 0), "the road beside gives it nothing: {:?}", out[0]);
        assert_eq!((out[1].oneway, &out[1].geometry[0]), (true, &(100.0, 0.0)), "OpenStreetMap's one-way kept as it runs");
        assert_eq!(r.disputed, 1);
    }

    /// A shapefile of two links (EPSG:5186) and its table, written as its.go.kr's is.
    fn write_links(dir: &Path) -> PathBuf {
        let shp = dir.join("MOCT_LINK.shp");
        let recs: Vec<(Vec<DVec2>, &str, &str)> = vec![(vec![DVec2::new(210_000.0, 400_000.0), DVec2::new(210_100.0, 400_000.0)], "2", "104"), (vec![DVec2::new(900_000.0, 900_000.0), DVec2::new(900_100.0, 900_000.0)], "3", "101")];
        let mut body = Vec::new();
        for (i, (pts, _, _)) in recs.iter().enumerate() {
            let mut c = Vec::new();
            c.extend(3i32.to_le_bytes());
            for v in [pts[0].x, pts[0].y, pts[1].x, pts[1].y] {
                c.extend(v.to_le_bytes());
            }
            c.extend(1i32.to_le_bytes());
            c.extend(2i32.to_le_bytes());
            c.extend(0i32.to_le_bytes());
            for p in pts {
                c.extend(p.x.to_le_bytes());
                c.extend(p.y.to_le_bytes());
            }
            body.extend(((i + 1) as i32).to_be_bytes());
            body.extend(((c.len() / 2) as i32).to_be_bytes());
            body.extend(c);
        }
        let mut head = vec![0u8; 100];
        head[0..4].copy_from_slice(&9994i32.to_be_bytes());
        head[24..28].copy_from_slice(&(((100 + body.len()) / 2) as i32).to_be_bytes());
        head[28..32].copy_from_slice(&1000i32.to_le_bytes());
        head[32..36].copy_from_slice(&3i32.to_le_bytes());
        std::fs::write(&shp, [head, body].concat()).unwrap();
        // the table: LINK_ID C10, LANES N2, ROAD_RANK C3
        let fields: [(&str, u8, u8); 3] = [("LINK_ID", b'C', 10), ("LANES", b'N', 2), ("ROAD_RANK", b'C', 3)];
        let rec_len = 1 + fields.iter().map(|f| f.2 as usize).sum::<usize>();
        let head_len = 32 + 32 * fields.len() + 1;
        let mut d = vec![0u8; 32];
        d[0] = 3;
        d[4..8].copy_from_slice(&(recs.len() as u32).to_le_bytes());
        d[8..10].copy_from_slice(&(head_len as u16).to_le_bytes());
        d[10..12].copy_from_slice(&(rec_len as u16).to_le_bytes());
        for (name, t, w) in fields {
            let mut fd = vec![0u8; 32];
            fd[..name.len()].copy_from_slice(name.as_bytes());
            fd[11] = t;
            fd[16] = w;
            d.extend(fd);
        }
        d.push(0x0D);
        for (i, (_, lanes, rank)) in recs.iter().enumerate() {
            d.push(b' ');
            d.extend(format!("{:<10}{:>2}{:<3}", i, lanes, rank).into_bytes());
        }
        d.push(0x1A);
        std::fs::write(dir.join("MOCT_LINK.dbf"), d).unwrap();
        std::fs::write(dir.join("MOCT_LINK.prj"), "PROJCS[\"Korea_2000_Korea_Central_Belt_2010\",PARAMETER[\"False_Easting\",200000.0],PARAMETER[\"False_Northing\",600000.0]]").unwrap();
        shp
    }

    #[test]
    fn the_links_of_the_shapefile_in_the_box_are_read_with_their_lanes() {
        let dir = std::env::temp_dir().join(format!("openmapper-nodelink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        let shp = write_links(&dir.join("inner"));
        assert_eq!(find_links_file(&dir).ok(), Some(shp.clone()), "found in a folder below");
        let got = read_links(&shp, [200_000.0, 390_000.0, 220_000.0, 410_000.0]).unwrap();
        assert_eq!(got.len(), 1, "only the one in the box");
        assert_eq!((got[0].lanes, got[0].pts.len()), (2, 2));
        assert_eq!(got[0].pts[1], DVec2::new(210_100.0, 400_000.0));
        // and out of the zip its.go.kr gives
        let zp = dir.join("NODELINKDATA.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
            for ext in ["shp", "dbf", "prj"] {
                z.start_file(format!("[2026-12-01]NODELINKDATA/MOCT_LINK.{ext}"), zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut z, &std::fs::read(dir.join("inner").join(format!("MOCT_LINK.{ext}"))).unwrap()).unwrap();
            }
            z.finish().unwrap();
        }
        let from_zip = find_links_file(&zp).unwrap();
        assert_eq!(read_links(&from_zip, [200_000.0, 390_000.0, 220_000.0, 410_000.0]).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
