//! Buildings from OpenStreetMap: each building's outline filled with the model of a chosen
//! catalogue folder whose ground plan comes nearest to it, standing with its front to the
//! nearest road (or along the outline's longest side where no road is near).

use glam::DVec2;

use crate::roads;

pub fn query(bbox: [f64; 4]) -> String {
    format!("[out:json][timeout:90];way[\"building\"]({:.6},{:.6},{:.6},{:.6});out geom;", bbox[0], bbox[1], bbox[2], bbox[3])
}

/// A building of OpenStreetMap: its outline (latitude, longitude; closed) and how high it
/// is (m) and whether OSM says so (else guessed from what kind of building it is).
#[derive(Clone, Debug)]
pub struct Building {
    pub outline: Vec<(f64, f64)>,
    pub height: f64,
    pub known: bool,
    /// What it looks like (for one built from its outline).
    pub style: crate::osm_extrude::Style,
}

/// A building's outline on the map (world), how high it is, whether OSM says so, and what
/// it looks like.
#[derive(Clone, Debug)]
pub struct Outline {
    pub poly: Vec<DVec2>,
    pub height: f64,
    pub known: bool,
    pub style: crate::osm_extrude::Style,
}

impl Building {
    /// Its outline on the map, by `world` (latitude, longitude to world).
    pub fn on_map(&self, world: impl Fn(f64, f64) -> DVec2) -> Outline {
        Outline { poly: self.outline.iter().map(|p| world(p.0, p.1)).collect(), height: self.height, known: self.known, style: self.style }
    }
}

/// How high a building is: its `height`, or its storeys, or what its kind usually is.
fn height_of(tag: &dyn Fn(&str) -> String) -> (f64, bool) {
    let num = |k: &str| tag(k).trim().trim_end_matches('m').trim().replace(',', ".").parse::<f64>().ok().filter(|v| *v > 0.0);
    if let Some(h) = num("height") {
        return (h, true);
    }
    if let Some(l) = num("building:levels") {
        return (l * 3.0 + num("roof:levels").unwrap_or(0.0) * 2.5 + 1.5, true);
    }
    let guess = match tag("building").as_str() {
        "house" | "detached" | "semidetached_house" | "bungalow" | "farm" | "terrace" => 8.0,
        "garage" | "garages" | "shed" | "hut" | "carport" | "kiosk" | "roof" => 3.5,
        "apartments" | "residential" => 15.0,
        "industrial" | "warehouse" | "retail" | "supermarket" => 8.0,
        _ => 11.0,
    };
    (guess, false)
}

pub fn parse(body: &str) -> Result<Vec<Building>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    Ok(v.get("elements")
        .and_then(|e| e.as_array())
        .into_iter()
        .flatten()
        .filter(|e| e.get("type").and_then(|t| t.as_str()) == Some("way"))
        .filter_map(|e| {
            let outline: Vec<(f64, f64)> = e.get("geometry").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|p| Some((p.get("lat")?.as_f64()?, p.get("lon")?.as_f64()?))).collect();
            if outline.len() < 4 || outline.first() != outline.last() {
                return None;
            }
            let tag = |k: &str| e.get("tags").and_then(|t| t.get(k)).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let (height, known) = height_of(&tag);
            let style = crate::osm_extrude::style_of(&tag, height);
            Some(Building { outline, height, known, style })
        })
        .collect())
}

/// Buildings of a GeoJSON file (a FeatureCollection, or a list of features): each polygon's
/// outer ring (longitude, latitude) a building, how high from `height` (m) or its floors
/// (`grnd_flr`, `building:levels`), what kind from `building` or the Korean register's use
/// (`usability`: 공동주택, 단독주택, 근린생활시설...). Those in `bbox` (south, west, north,
/// east) only, when given.
pub fn parse_geojson(body: &str, bbox: Option<[f64; 4]>) -> Result<Vec<Building>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let features: Vec<&serde_json::Value> = match v.get("features").and_then(|f| f.as_array()) {
        Some(f) => f.iter().collect(),
        None => v.as_array().map(|a| a.iter().collect()).unwrap_or_default(),
    };
    let mut out = Vec::new();
    for f in features {
        let Some(g) = f.get("geometry") else { continue };
        let props = f.get("properties");
        let tag = |k: &str| -> String {
            match props.and_then(|p| p.get(k)) {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(serde_json::Value::Number(n)) => n.to_string(),
                _ => String::new(),
            }
        };
        let polys: Vec<&serde_json::Value> = match g.get("type").and_then(|t| t.as_str()) {
            Some("Polygon") => g.get("coordinates").into_iter().collect(),
            Some("MultiPolygon") => g.get("coordinates").and_then(|c| c.as_array()).into_iter().flatten().collect(),
            _ => continue,
        };
        let num = |k: &str| tag(k).trim().replace(',', ".").parse::<f64>().ok().filter(|v| *v > 0.0);
        let (height, known) = match (num("height"), num("grnd_flr").or_else(|| num("building:levels"))) {
            (Some(h), _) => (h, true),
            (None, Some(l)) => (l * 3.0 + 1.5, true),
            (None, None) => height_of(&tag),
        };
        let style = style_of_use(&tag("usability"), height).unwrap_or_else(|| crate::osm_extrude::style_of(&tag, height));
        for poly in polys {
            let ring: Vec<(f64, f64)> = poly.get(0).and_then(|r| r.as_array()).into_iter().flatten().filter_map(|p| Some((p.get(1)?.as_f64()?, p.get(0)?.as_f64()?))).collect();
            if ring.len() < 3 {
                continue;
            }
            if let Some(b) = bbox {
                let (la, lo) = ring[0];
                if !(b[0] <= la && la <= b[2] && b[1] <= lo && lo <= b[3]) {
                    continue;
                }
            }
            let mut outline = ring;
            if outline.first() != outline.last() {
                outline.push(outline[0]);
            }
            if outline.len() < 4 {
                continue;
            }
            out.push(Building { outline, height, known, style });
        }
    }
    Ok(out)
}

/// Buildings of a GeoJSON file, or of every `.json` / `.geojson` file in a folder (the
/// Korean building register cut in pieces, say), those in `bbox` only.
pub fn load(path: &std::path::Path, bbox: Option<[f64; 4]>) -> Result<Vec<Building>, String> {
    let files: Vec<std::path::PathBuf> = if path.is_dir() {
        let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(path).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("json") || x.eq_ignore_ascii_case("geojson"))).collect();
        v.sort();
        v
    } else {
        vec![path.to_path_buf()]
    };
    let mut out = Vec::new();
    let mut read = 0;
    for f in &files {
        let Ok(body) = std::fs::read_to_string(f) else { continue };
        // (a piece with nothing near the map's box: no need to read it through)
        if let Some(b) = bbox {
            if !near_box(&body, b) {
                continue;
            }
        }
        match parse_geojson(&body, bbox) {
            Ok(v) => {
                read += 1;
                out.extend(v);
            }
            Err(e) => log::debug!("buildings {}: {e}", f.display()),
        }
    }
    if read == 0 && !files.is_empty() && bbox.is_none() {
        return Err(format!("{}: no GeoJSON", path.display()));
    }
    log::info!("buildings: {} from {} of {} files in {}", out.len(), read, files.len(), path.display());
    Ok(out)
}

/// Whether the first coordinate pair of a GeoJSON text lies within a kilometre or so of `b`.
fn near_box(body: &str, b: [f64; 4]) -> bool {
    let Some(i) = body.find("\"coordinates\"") else { return false };
    let rest = &body[i..];
    let Some(s) = rest.find(|c: char| c.is_ascii_digit() || c == '-') else { return false };
    let mut nums = rest[s..].split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e' || c == 'E')).filter(|x| !x.is_empty()).filter_map(|x| x.parse::<f64>().ok());
    let (Some(lo), Some(la)) = (nums.next(), nums.next()) else { return true };
    let m = 0.02;
    b[0] - m <= la && la <= b[2] + m && b[1] - m <= lo && lo <= b[3] + m
}

/// The kind of building from the Korean building register's use (`usability`), if it says.
fn style_of_use(u: &str, height: f64) -> Option<crate::osm_extrude::Style> {
    use crate::osm_extrude::Style;
    let has = |w: &str| u.contains(w);
    if u.trim().is_empty() {
        return None;
    }
    // (the register's use code: 01 detached house, 02 flats, 03/04 neighbourhood shops,
    // 07 shops, 17 factory, 18 warehouse, 19-22 dangerous goods, cars, animals, waste)
    if let Some(code) = u.trim().get(..2).filter(|c| c.chars().all(|ch| ch.is_ascii_digit())) {
        return Some(match code {
            "01" => Style::House,
            "02" => Style::Apartment,
            "03" | "04" | "07" => {
                if height >= 6.0 {
                    Style::Mixed
                } else {
                    Style::Shop
                }
            }
            "17" | "18" | "19" | "20" | "21" | "22" => Style::Industrial,
            _ => Style::Office,
        });
    }
    Some(if has("공동주택") || has("아파트") || has("연립") || has("다세대") {
        Style::Apartment
    } else if has("단독주택") || has("다가구") {
        Style::House
    } else if has("근린생활") || has("판매") || has("상가") {
        if height >= 6.0 {
            Style::Mixed
        } else {
            Style::Shop
        }
    } else if has("공장") || has("창고") || has("동식물") || has("자동차") || has("위험물") || has("발전") || has("분뇨") || has("쓰레기") {
        Style::Industrial
    } else {
        Style::Office
    })
}

/// An outline seen standing with heading `h` (front towards `dir(h)`): its middle, its
/// width across (x) and its depth (y).
pub fn footprint(poly: &[DVec2], h: f64) -> (DVec2, f64, f64) {
    let (x, y) = (roads::right(h), roads::dir(h));
    let c = poly.iter().copied().sum::<DVec2>() / poly.len().max(1) as f64;
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in poly {
        let d = *p - c;
        let (a, b) = (d.dot(x), d.dot(y));
        x0 = x0.min(a);
        x1 = x1.max(a);
        y0 = y0.min(b);
        y1 = y1.max(b);
    }
    (c + x * (x0 + x1) * 0.5 + y * (y0 + y1) * 0.5, x1 - x0, y1 - y0)
}

/// The heading an outline stands with where no road is near: along its longest side.
pub fn own_heading(poly: &[DVec2]) -> f64 {
    let longest = poly.windows(2).max_by(|a, b| (a[1] - a[0]).length().total_cmp(&(b[1] - b[0]).length()));
    // (the front across the long side: the long side is the width)
    longest.map(|w| roads::norm_deg(roads::heading_of(w[1] - w[0]) + 90.0)).unwrap_or(0.0)
}

/// How far a model of `size` (width, depth, height) is from a building (0: the same); None
/// when its ground plan is too far off to stand there. The height counts less, and less
/// still when it is only guessed (`known` false).
pub fn misfit(size: (f64, f64, f64), want: (f64, f64, f64), known: bool) -> Option<f64> {
    let (rx, ry) = (size.0 / want.0.max(0.1), size.1 / want.1.max(0.1));
    let ok = |r: f64| (0.6..=1.7).contains(&r);
    let rz = (size.2 / want.2.max(1.0)).ln().abs();
    (ok(rx) && ok(ry)).then(|| rx.ln().abs() + ry.ln().abs() + rz * if known { 0.8 } else { 0.4 })
}

/// [`misfit`], only for a model that fits well: its ground plan within a fifth of the
/// building's each way, and its height within half again of it (twice, when only guessed).
/// What fits less well is built from its outline instead.
pub fn misfit_strict(size: (f64, f64, f64), want: (f64, f64, f64), known: bool) -> Option<f64> {
    let ok = |r: f64| (0.8..=1.25).contains(&r);
    let tall = size.2 / want.2.max(1.0);
    let tall_ok = if known { (0.67..=1.5).contains(&tall) } else { (0.5..=2.0).contains(&tall) };
    (ok(size.0 / want.0.max(0.1)) && ok(size.1 / want.1.max(0.1)) && tall_ok).then(|| misfit(size, want, known)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outline_is_measured_across_its_front() {
        // 20 m along x, 10 m along y, its middle at (110, 205)
        let sq = vec![DVec2::new(100.0, 200.0), DVec2::new(120.0, 200.0), DVec2::new(120.0, 210.0), DVec2::new(100.0, 210.0), DVec2::new(100.0, 200.0)];
        // facing north (+y): 20 across, 10 deep
        let (c, w, d) = footprint(&sq, 0.0);
        assert!((c - DVec2::new(110.0, 205.0)).length() < 1e-9 && (w - 20.0).abs() < 1e-9 && (d - 10.0).abs() < 1e-9);
        // facing east: the other way round
        let (_, w, d) = footprint(&sq, 90.0);
        assert!((w - 10.0).abs() < 1e-9 && (d - 20.0).abs() < 1e-9);
        assert!((own_heading(&sq) % 180.0 - 90.0).abs() < 1e-9 || (own_heading(&sq) % 180.0).abs() < 1e-9);
        assert!(misfit((19.0, 11.0, 9.0), (20.0, 10.0, 9.0), true).unwrap() < 0.2);
        assert!(misfit((40.0, 10.0, 9.0), (20.0, 10.0, 9.0), true).is_none());
        // (strictly: a quarter wider, or a block twice as high, is built from the outline)
        assert!(misfit_strict((21.0, 10.5, 9.0), (20.0, 10.0, 9.0), true).is_some());
        assert!(misfit_strict((26.0, 10.0, 9.0), (20.0, 10.0, 9.0), true).is_none());
        assert!(misfit_strict((20.0, 10.0, 20.0), (20.0, 10.0, 9.0), true).is_none());
        // a tower where a house stands: further than a house of the same plan
        assert!(misfit((20.0, 10.0, 60.0), (20.0, 10.0, 8.0), false).unwrap() > misfit((20.0, 10.0, 9.0), (20.0, 10.0, 8.0), false).unwrap() + 0.5);
        let body = r#"{"elements":[{"type":"way","tags":{"building":"yes","building:levels":"4"},"geometry":[{"lat":0,"lon":0},{"lat":0,"lon":1},{"lat":1,"lon":1},{"lat":0,"lon":0}]}]}"#;
        let b = parse(body).unwrap();
        assert!(b[0].known && (b[0].height - 13.5).abs() < 1e-9);
        // the Korean building register as GeoJSON: floors and use, a multipolygon, a box
        let gj = r#"[{"type":"Feature","geometry":{"type":"MultiPolygon","coordinates":[[[[127.0,36.0],[127.001,36.0],[127.001,36.001],[127.0,36.0]]]]},"properties":{"usability":"공동주택","grnd_flr":"5","height":"0"}},
            {"type":"Feature","geometry":{"type":"Polygon","coordinates":[[[128.0,37.0],[128.001,37.0],[128.001,37.001],[128.0,37.0]]]},"properties":{"usability":"제1종근린생활시설","grnd_flr":"1"}}]"#;
        let all = parse_geojson(gj, None).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all[0].known && (all[0].height - 16.5).abs() < 1e-9 && all[0].style == crate::osm_extrude::Style::Apartment);
        assert_eq!(all[1].style, crate::osm_extrude::Style::Shop);
        assert_eq!(all[0].outline[0], (36.0, 127.0));
        assert_eq!(parse_geojson(gj, Some([35.9, 126.9, 36.1, 127.1])).unwrap().len(), 1);
        assert_eq!(style_of_use("02000", 9.0), Some(crate::osm_extrude::Style::Apartment));
        assert_eq!(style_of_use("17000", 6.0), Some(crate::osm_extrude::Style::Industrial));
    }
}
