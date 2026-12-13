//! K-openMapper: a line map (File > Export a line map): one bus line - or all of them - on a
//! page of its own, over the map's roads or the line and its stops alone, framed round the
//! line's way. Made with the plan's own gathering and drawing (`gather`, `scene`), in its
//! Transit map style.

use std::path::{Path, PathBuf};

use glam::DVec2;

use super::scene::{self, Area, Item, Scene};
use super::style::{self, Background, Layer, Orientation, Paper, PlanStyle, Rgba};
use super::PlanData;
use crate::i18n::tr;

/// How far a stop may stand from the line's way and still be its stop (m).
const STOP_REACH: f64 = 30.0;

/// The page of line `line` (None: every line on one page) as drawn from the map's plan `d`:
/// over its roads, or the line and its stops alone. None when the line has no way.
pub fn scene(d: &PlanData, line: Option<&str>, over_roads: bool) -> Option<Scene> {
    let mut d = d.clone();
    // (each line keeps the colour it has on the whole map's plan)
    let colours: Vec<(String, Rgba)> = d.lines.iter().enumerate().map(|(i, (n, _))| (n.clone(), style::PlanStyle::default().line_colour(i))).collect();
    if let Some(l) = line {
        d.lines.retain(|(n, _)| n.eq_ignore_ascii_case(l));
    }
    d.lines.retain(|(_, w)| w.iter().any(|w| w.len() >= 2));
    let ways: Vec<&Vec<DVec2>> = d.lines.iter().flat_map(|(_, w)| w.iter()).filter(|w| w.len() >= 2).collect();
    let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    for p in ways.iter().flat_map(|w| w.iter()) {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    if ways.is_empty() {
        return None;
    }
    // the line's stops only: those beside its way
    let near = |p: DVec2| ways.iter().any(|w| w.windows(2).any(|s| seg_dist(p, s[0], s[1]) < STOP_REACH));
    d.stops.retain(|(_, p)| near(*p));
    let mut st = if over_roads { style::transit() } else { lines_alone() };
    st.line_colours = d.lines.iter().map(|(n, _)| colours.iter().find(|(m, _)| m == n).map(|c| c.1).unwrap_or(Rgba::rgb(0x1b78c8))).collect();
    st.page = Paper::A4;
    st.orientation = Orientation::Auto;
    st.scale = 0;
    st.title = match line {
        Some(l) => format!("{} {l} · {}", line_word(), d.name),
        None => format!("{} · {}", tr("Lines", "Маршруты"), d.name),
    };
    // (a little round the way, more for a short line)
    let size = (hi - lo).max_element();
    let pad = DVec2::splat((size * 0.08).max(80.0));
    let (mut lo, hi) = (lo - pad, hi + pad);
    // (the key stands in the frame's lower left corner: where the line runs under it, the
    // area grows that way by the key's size, until the line is clear of it)
    let mut sc = scene::compose(&d, &st, &Area::Rect(lo, hi));
    for _ in 0..4 {
        let Some(key) = layer_box(&sc, Layer::Legend) else { break };
        let under = sc.layers.iter().filter(|l| l.id == Layer::Lines.id()).flat_map(|l| l.items.iter()).any(|it| match it {
            Item::Path { rings, .. } => rings.iter().any(|r| r.windows(2).any(|s| seg_in_box(s[0], s[1], key))),
            _ => false,
        });
        if !under {
            break;
        }
        // (page millimetres to metres: the key's width to the left or its height below,
        // whichever is less, and a little more)
        let (kw, kh) = ((key.1.x - key.0.x) / sc.k, (key.1.y - key.0.y) / sc.k);
        if kw * (hi.y - lo.y) < kh * (hi.x - lo.x) {
            lo.x -= kw * 1.1;
        } else {
            lo.y -= kh * 1.1;
        }
        sc = scene::compose(&d, &st, &Area::Rect(lo, hi));
    }
    Some(sc)
}

/// The box round a layer's shapes on the page (mm).
fn layer_box(sc: &Scene, l: Layer) -> Option<(DVec2, DVec2)> {
    let mut pts = Vec::new();
    for it in sc.layers.iter().filter(|x| x.id == l.id()).flat_map(|x| x.items.iter()) {
        match it {
            Item::Path { rings, .. } => pts.extend(rings.iter().flatten().copied()),
            Item::Circle { c, r, .. } => pts.extend([*c - DVec2::splat(*r), *c + DVec2::splat(*r)]),
            Item::Text { at, .. } => pts.push(*at),
        }
    }
    let first = *pts.first()?;
    Some(pts.iter().fold((first, first), |(a, b), p| (a.min(*p), b.max(*p))))
}

/// Does the segment pass through the box? (Sampled: a line's width is far more than a step.)
fn seg_in_box(a: DVec2, b: DVec2, bx: (DVec2, DVec2)) -> bool {
    let n = ((b - a).length() / 0.5).ceil().max(1.0) as usize;
    (0..=n).any(|i| {
        let p = a + (b - a) * (i as f64 / n as f64);
        p.x >= bx.0.x && p.x <= bx.1.x && p.y >= bx.0.y && p.y <= bx.1.y
    })
}

/// The style of a line map without the map: the lines, their stops and their names, the key,
/// the scale, north and the title on white.
fn lines_alone() -> PlanStyle {
    let mut s = style::transit();
    s.background = Background::Solid;
    s.paper = Rgba::rgb(0xffffff);
    for (l, ls) in s.layers.iter_mut() {
        ls.on = matches!(l, Layer::Lines | Layer::Stops | Layer::StopNames | Layer::Legend | Layer::Scale | Layer::North | Layer::Title);
    }
    s
}

/// "Line" as a bus line's word (in Korean 노선: the table's 선 is a drawn line's, also used
/// for a line of code and a road marking).
pub fn line_word() -> &'static str {
    match crate::i18n::get() {
        crate::i18n::Lang::Ko => "노선",
        _ => tr("Line", "Линия"),
    }
}

fn seg_dist(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = if ab.length_squared() < 1e-9 { 0.0 } else { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) };
    (a + ab * t - p).length()
}

/// The pages wanted, written as `<stem>.svg` and `.png` (the one of the lines alone marked
/// " (lines alone)" when both are made): the files written.
pub fn write(d: &PlanData, line: Option<&str>, stem: &Path, over_roads: bool, alone: bool) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    for (on, roads, mark) in [(over_roads, true, ""), (alone, false, if over_roads { tr(" (lines alone)", " (только маршруты)") } else { "" })] {
        if !on {
            continue;
        }
        let Some(sc) = scene(d, line, roads) else { continue };
        let svg = PathBuf::from(format!("{}{mark}.svg", stem.display()));
        std::fs::write(&svg, super::svg::write(&sc)).map_err(|e| format!("{}: {e}", svg.display()))?;
        written.push(svg);
        let png = PathBuf::from(format!("{}{mark}.png", stem.display()));
        let bytes = super::raster::png(&sc, 192.0)?;
        std::fs::write(&png, bytes).map_err(|e| format!("{}: {e}", png.display()))?;
        written.push(png);
    }
    Ok(written)
}

/// A line's name as part of a file name.
pub fn file_part(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c }).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PlanData {
        PlanData {
            name: "Test".into(),
            ts: 300.0,
            tiles: vec![(0, 0), (1, 0)],
            stops: vec![("Rathaus".into(), DVec2::new(100.0, 105.0)), ("Far away".into(), DVec2::new(500.0, 250.0))],
            lines: vec![("5".into(), vec![vec![DVec2::new(10.0, 100.0), DVec2::new(290.0, 100.0)]]), ("7".into(), vec![vec![DVec2::new(400.0, 50.0), DVec2::new(580.0, 250.0)]])],
            ..Default::default()
        }
    }

    #[test]
    fn a_line_map_holds_its_line_and_its_stops_only() {
        let d = sample();
        let sc = scene(&d, Some("5"), false).unwrap();
        let lines = sc.layers.iter().find(|l| l.id == Layer::Lines.id()).unwrap();
        assert_eq!(lines.items.len(), 1);
        let stops = sc.layers.iter().find(|l| l.id == Layer::Stops.id()).unwrap();
        assert_eq!(stops.items.len(), 1);
        // (the lines alone: no roads, no ground)
        assert!(sc.layers.iter().all(|l| l.id != Layer::Roads.id()));
        assert!(scene(&d, Some("9"), true).is_none());
        // every line on one page
        let all = scene(&d, None, true).unwrap();
        assert_eq!(all.layers.iter().find(|l| l.id == Layer::Lines.id()).unwrap().items.len(), 2);
    }

    #[test]
    fn the_key_does_not_cover_the_line() {
        // a line running into the lower left corner, where the key stands
        let mut d = sample();
        d.lines = vec![("5".into(), vec![vec![DVec2::new(10.0, 10.0), DVec2::new(290.0, 290.0)]])];
        let sc = scene(&d, Some("5"), true).unwrap();
        let key = layer_box(&sc, Layer::Legend).unwrap();
        let lines = sc.layers.iter().find(|l| l.id == Layer::Lines.id()).unwrap();
        assert!(!lines.items.iter().any(|it| match it {
            Item::Path { rings, .. } => rings.iter().any(|r| r.windows(2).any(|s| seg_in_box(s[0], s[1], key))),
            _ => false,
        }));
    }

    #[test]
    fn names_make_file_names() {
        assert_eq!(file_part("N1/N2 <Nacht>"), "N1_N2 _Nacht_");
    }
}
