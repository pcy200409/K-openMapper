//! Buildings no model fits, built from their OpenStreetMap outlines: the outline stood up as
//! walls to the building's height under a flat roof, its walls dressed by what kind of
//! building it is (flats, a house, offices, shops under flats, a shed), with windows that
//! light up at night. The buildings of a tile make one object of the map's own, so a town of
//! thousands of buildings is a few dozen objects; the textures are drawn here, once a map.

use std::path::Path;

use glam::{DVec2, Vec2, Vec3};
use image::{Rgb, RgbImage};
use openmapper_mesh::{Material, Mesh, Model, Part};

use crate::editable::Source;

/// What a building looks like from the street.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Style {
    /// Blocks of flats: wide windows, floor after floor.
    Apartment,
    /// A house: small windows, plaster or brick.
    House,
    /// Offices, schools, halls: glass or stone.
    Office,
    /// Shops: a glass front with signs, offices over it.
    Shop,
    /// Sheds, warehouses, factories: metal sheeting, a strip of high windows.
    Industrial,
    /// Shops on the street, flats over them (most small town buildings).
    Mixed,
}

/// The kind of building from its OpenStreetMap tags and height.
pub fn style_of(tag: &dyn Fn(&str) -> String, height: f64) -> Style {
    let b = tag("building");
    if !tag("shop").is_empty() {
        return if height >= 6.0 { Style::Mixed } else { Style::Shop };
    }
    match b.as_str() {
        "apartments" | "residential" | "dormitory" => Style::Apartment,
        "house" | "detached" | "semidetached_house" | "bungalow" | "terrace" | "farm" | "cabin" | "hut" => Style::House,
        "retail" | "commercial" | "supermarket" | "kiosk" => {
            if height >= 9.0 {
                Style::Shop
            } else {
                Style::Mixed
            }
        }
        "office" | "government" | "public" | "civic" | "school" | "university" | "college" | "hospital" | "hotel" | "train_station" | "transportation" | "church" | "temple" => Style::Office,
        "industrial" | "warehouse" | "factory" | "manufacture" | "garage" | "garages" | "shed" | "roof" | "carport" | "barn" | "greenhouse" | "service" | "storage_tank" => Style::Industrial,
        _ => {
            if height >= 20.0 {
                Style::Apartment
            } else if height >= 6.0 {
                Style::Mixed
            } else {
                Style::House
            }
        }
    }
}

// ------------------------------------------------------------------------------- textures

/// A wall texture covers four bays and two floors.
const BAY: f32 = 3.0;
const FLOOR: f32 = 3.0;
const WALL_W: f32 = BAY * 4.0;
const WALL_H: f32 = FLOOR * 2.0;
/// A shop front: four bays, one tall ground floor.
const SHOP_H: f32 = 4.0;
/// A roof texture covers this many metres each way.
const ROOF: f32 = 8.0;
/// The concrete at the top of a wall over its last floor, at least.
const PARAPET: f32 = 0.6;

/// The materials, by number: their texture's stem, and whether it has a night texture.
const MATS: [(&str, bool); 9] = [
    ("osmb_roof", false),
    ("osmb_apt_a", true),
    ("osmb_apt_b", true),
    ("osmb_house_a", true),
    ("osmb_house_b", true),
    ("osmb_office_a", true),
    ("osmb_office_b", true),
    ("osmb_shop", true),
    ("osmb_ind", false),
];
const M_ROOF: u32 = 0;
const M_SHOP: u32 = 7;

/// A number from 0 to 1 for `i` (the same each time).
fn hash(i: u64) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66;
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x % 10_000) as f32 / 10_000.0
}

fn shade(c: [u8; 3], f: f32) -> Rgb<u8> {
    Rgb(c.map(|v| (v as f32 * f).clamp(0.0, 255.0) as u8))
}

struct Canvas {
    day: RgbImage,
    night: RgbImage,
    /// Pixels a metre, across and up.
    px: f32,
    py: f32,
}

impl Canvas {
    fn new(w: u32, h: u32, metres: (f32, f32), wall: [u8; 3], grain: f32, seed: u64) -> Canvas {
        let mut day = RgbImage::new(w, h);
        for (x, y, p) in day.enumerate_pixels_mut() {
            *p = shade(wall, 1.0 + (hash(seed ^ (x as u64 * 7919 + y as u64 * 104_729)) - 0.5) * grain);
        }
        Canvas { day, night: RgbImage::new(w, h), px: w as f32 / metres.0, py: h as f32 / metres.1 }
    }

    /// A box in metres from the left and from the bottom of the picture.
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (u32, u32, u32, u32) {
        let h = self.day.height() as f32;
        let cx = |v: f32| (v * self.px).round().clamp(0.0, self.day.width() as f32) as u32;
        let cy = |v: f32| (h - v * self.py).round().clamp(0.0, h) as u32;
        (cx(x0), cy(y1), cx(x1), cy(y0))
    }

    fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [u8; 3]) {
        let (a, b, c2, d) = self.rect(x0, y0, x1, y1);
        for y in b..d {
            for x in a..c2 {
                self.day.put_pixel(x, y, Rgb(c));
            }
        }
    }

    fn glow(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [u8; 3]) {
        let (a, b, c2, d) = self.rect(x0, y0, x1, y1);
        for y in b..d {
            for x in a..c2 {
                self.night.put_pixel(x, y, Rgb(c));
            }
        }
    }

    /// A window: frame, glass darker towards the top with a pale reflection, a bar across
    /// the middle; lit at night (warm or cool) if `lit`.
    fn window(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, frame: [u8; 3], glass: [u8; 3], lit: Option<[u8; 3]>, bars: usize) {
        self.fill(x0, y0, x1, y1, frame);
        let f = 0.07;
        let (a, b, c, d) = self.rect(x0 + f, y0 + f, x1 - f, y1 - f);
        for y in b..d {
            let t = (y - b) as f32 / (d - b).max(1) as f32;
            for x in a..c {
                let s = (x - a) as f32 / (c - a).max(1) as f32;
                // (a slanting reflection across the glass)
                let gleam = if ((s * 1.4 + t * 0.6) % 1.0) < 0.18 { 1.35 } else { 1.0 };
                self.day.put_pixel(x, y, shade(glass, (0.75 + t * 0.4) * gleam));
            }
        }
        for i in 1..=bars {
            let x = x0 + (x1 - x0) * i as f32 / (bars + 1) as f32;
            self.fill(x - 0.03, y0, x + 0.03, y1, frame);
        }
        if let Some(l) = lit {
            self.glow(x0 + f, y0 + f, x1 - f, y1 - f, l);
            for i in 1..=bars {
                let x = x0 + (x1 - x0) * i as f32 / (bars + 1) as f32;
                self.glow(x - 0.03, y0 + f, x + 0.03, y1 - f, [0, 0, 0]);
            }
        }
    }

    fn save(&self, dir: &Path, stem: &str, night: bool) -> anyhow::Result<()> {
        self.day.save(dir.join(format!("{stem}.png")))?;
        if night {
            self.night.save(dir.join(format!("{stem}_n.png")))?;
        }
        Ok(())
    }
}

const WARM: [u8; 3] = [255, 214, 150];
const COOL: [u8; 3] = [214, 228, 255];

/// Whether the window of bay `bay` on floor `floor` of texture `seed` is lit at night, and
/// with what light.
fn lit(seed: u64, bay: usize, floor: usize, share: f32) -> Option<[u8; 3]> {
    let h = hash(seed * 131 + bay as u64 * 17 + floor as u64 * 1009);
    (h < share).then(|| if hash(seed + bay as u64 * 3 + floor as u64 * 7 + 99) < 0.7 { WARM } else { COOL })
}

/// A wall of flats: a slab line at each floor, a wide window in every bay with a rail across.
fn flats(wall: [u8; 3], seed: u64) -> Canvas {
    let mut c = Canvas::new(512, 256, (WALL_W, WALL_H), wall, 0.06, seed);
    for f in 0..2 {
        let z = f as f32 * FLOOR;
        c.fill(0.0, z, WALL_W, z + 0.18, [wall[0].saturating_sub(40), wall[1].saturating_sub(40), wall[2].saturating_sub(40)]);
        for b in 0..4 {
            let x = b as f32 * BAY;
            c.window(x + 0.35, z + 0.75, x + BAY - 0.35, z + 2.45, [225, 225, 222], [70, 92, 112], lit(seed, b, f, 0.45), 2);
            // (the balcony's rail)
            c.fill(x + 0.35, z + 0.95, x + BAY - 0.35, z + 1.02, [200, 200, 200]);
        }
    }
    c
}

/// A house wall: small windows, plaster or brick courses.
fn house(wall: [u8; 3], brick: bool, seed: u64) -> Canvas {
    let mut c = Canvas::new(512, 256, (WALL_W, WALL_H), wall, if brick { 0.12 } else { 0.05 }, seed);
    if brick {
        // (a mortar line every 7.5 cm, the joints staggered)
        let (w, h) = (c.day.width(), c.day.height());
        let course = (0.075 * c.py).max(2.0) as u32;
        for y in 0..h {
            let row = y / course;
            for x in 0..w {
                let joint = (x + if row % 2 == 0 { 0 } else { course * 2 }) % (course * 4) == 0;
                if y % course == 0 || joint {
                    c.day.put_pixel(x, y, Rgb([205, 195, 182]));
                }
            }
        }
    }
    for f in 0..2 {
        let z = f as f32 * FLOOR;
        for b in 0..4 {
            if (b + f) % 4 == 3 {
                continue;
            }
            let x = b as f32 * BAY;
            c.window(x + 0.9, z + 1.0, x + 2.1, z + 2.2, [238, 236, 230], [60, 76, 92], lit(seed, b, f, 0.4), 1);
        }
    }
    c
}

/// An office wall: a band of glass on each floor over a dark band (`curtain`), or upright
/// windows in pale stone.
fn office(curtain: bool, seed: u64) -> Canvas {
    let wall = if curtain { [70, 78, 86] } else { [190, 186, 178] };
    let mut c = Canvas::new(512, 256, (WALL_W, WALL_H), wall, 0.04, seed);
    for f in 0..2 {
        let z = f as f32 * FLOOR;
        for b in 0..4 {
            let x = b as f32 * BAY;
            let l = lit(seed, b, f, 0.55).map(|_| COOL);
            if curtain {
                c.window(x + 0.02, z + 0.85, x + BAY - 0.02, z + FLOOR - 0.05, [150, 156, 162], [84, 118, 142], l, 1);
            } else {
                c.window(x + 0.6, z + 0.8, x + BAY - 0.6, z + 2.6, [120, 120, 118], [64, 82, 98], l, 1);
            }
        }
    }
    c
}

/// A row of shop fronts: pillars, big glass, a sign over each, a door in one.
fn shops(seed: u64) -> Canvas {
    let mut c = Canvas::new(512, 256, (WALL_W, SHOP_H), [150, 148, 144], 0.05, seed);
    let signs = [[196, 40, 46], [32, 86, 170], [24, 140, 84], [236, 140, 26]];
    for b in 0..4 {
        let x = b as f32 * BAY;
        let glass_top = 3.0;
        c.window(x + 0.18, 0.05, x + BAY - 0.18, glass_top, [60, 60, 62], [96, 118, 128], Some([255, 236, 196]), if b == 1 { 2 } else { 1 });
        if b == 1 {
            // (the door, a darker leaf in the middle)
            c.fill(x + 1.05, 0.05, x + 1.95, 2.3, [52, 66, 74]);
            c.glow(x + 1.05, 0.05, x + 1.95, 2.3, [200, 180, 140]);
        }
        let s = signs[(b + seed as usize) % 4];
        c.fill(x + 0.1, 3.15, x + BAY - 0.1, 3.85, s);
        c.glow(x + 0.1, 3.15, x + BAY - 0.1, 3.85, s.map(|v| (v as f32 * 0.8) as u8));
        // (the letters: pale blocks of the width of a word)
        let n = 2 + (hash(seed + b as u64) * 3.0) as usize;
        for i in 0..n {
            let lx = x + 0.45 + i as f32 * 0.5;
            c.fill(lx, 3.3, lx + 0.36, 3.7, [250, 250, 245]);
            c.glow(lx, 3.3, lx + 0.36, 3.7, [255, 255, 250]);
        }
    }
    c
}

/// Metal sheeting, its ribs upright, a strip of high windows on the upper floor.
fn shed(seed: u64) -> Canvas {
    let mut c = Canvas::new(512, 256, (WALL_W, WALL_H), [176, 180, 178], 0.03, seed);
    let (w, h) = (c.day.width(), c.day.height());
    for y in 0..h {
        for x in 0..w {
            if x % 8 < 2 {
                let p = c.day.get_pixel(x, y).0;
                c.day.put_pixel(x, y, shade(p, 0.82));
            }
        }
    }
    for b in 0..4 {
        let x = b as f32 * BAY;
        c.window(x + 0.2, FLOOR + 1.6, x + BAY - 0.2, FLOOR + 2.4, [140, 144, 146], [92, 110, 118], None, 2);
    }
    c
}

/// A flat roof: grey concrete, its slabs' joints.
fn roof() -> Canvas {
    let mut c = Canvas::new(256, 256, (ROOF, ROOF), [128, 128, 124], 0.14, 7);
    for i in 0..4 {
        let v = i as f32 * 2.0;
        c.fill(v, 0.0, v + 0.04, ROOF, [104, 104, 100]);
        c.fill(0.0, v, ROOF, v + 0.04, [104, 104, 100]);
    }
    c
}

/// The textures drawn into `dir`, those not there yet.
pub fn write_textures(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (i, (stem, night)) in MATS.iter().enumerate() {
        if dir.join(format!("{stem}.png")).is_file() {
            continue;
        }
        let c = match i {
            0 => roof(),
            1 => flats([236, 234, 226], 11),
            2 => flats([232, 214, 190], 12),
            3 => house([226, 212, 186], false, 13),
            4 => house([150, 72, 54], true, 14),
            5 => office(true, 15),
            6 => office(false, 16),
            7 => shops(17),
            _ => shed(18),
        };
        c.save(dir, stem, *night)?;
    }
    Ok(())
}

fn materials() -> Vec<Material> {
    MATS.iter()
        .map(|(stem, night)| Material {
            name: stem.to_string(),
            color: [1.0, 1.0, 1.0, 1.0],
            texture: Some(format!("{stem}.png")),
            specular: [0.0; 3],
            night_map: night.then(|| format!("{stem}_n.png")),
            ..Default::default()
        })
        .collect()
}

// ---------------------------------------------------------------------------------- mesh

/// A building to put up: its outline (world), the ground's lowest and highest under it, how
/// high it stands over the lowest, and how it looks.
#[derive(Clone, Debug)]
pub struct Plan {
    pub outline: Vec<DVec2>,
    pub ground: (f64, f64),
    pub height: f64,
    pub style: Style,
}

/// The outline without its closing corner, twin corners and corners on a straight side,
/// anticlockwise seen from above. None when nothing with area is left.
pub fn clean(poly: &[DVec2]) -> Option<Vec<DVec2>> {
    let mut pts: Vec<DVec2> = Vec::with_capacity(poly.len());
    for p in poly {
        if pts.last().map_or(true, |q: &DVec2| (*q - *p).length() > 0.05) {
            pts.push(*p);
        }
    }
    while pts.len() > 1 && (pts[0] - pts[pts.len() - 1]).length() <= 0.05 {
        pts.pop();
    }
    // (a corner on a straight side is no corner)
    let mut i = 0;
    while pts.len() > 3 && i < pts.len() {
        let n = pts.len();
        let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        if (b - a).perp_dot(c - b).abs() < 0.02 * (b - a).length() * (c - b).length() && (b - a).dot(c - b) > 0.0 {
            pts.remove(i);
        } else {
            i += 1;
        }
    }
    if pts.len() < 3 {
        return None;
    }
    let area: f64 = (0..pts.len()).map(|i| pts[i].perp_dot(pts[(i + 1) % pts.len()])).sum::<f64>() / 2.0;
    if area.abs() < 2.0 {
        return None;
    }
    if area < 0.0 {
        pts.reverse();
    }
    Some(pts)
}

/// The material of a building's walls (above its shops).
fn wall_material(b: &Plan, seed: u64) -> u32 {
    let pick = |a: u32, c: u32| if hash(seed) < 0.5 { a } else { c };
    match b.style {
        Style::Apartment => pick(1, 2),
        Style::House => pick(3, 4),
        Style::Office | Style::Shop => pick(5, 6),
        Style::Industrial => 8,
        Style::Mixed => match (hash(seed) * 3.0) as u32 {
            0 => 2,
            1 => 3,
            _ => 4,
        },
    }
}

/// One band of wall round the outline from `z0` to `z1`, its texture `metres` wide and
/// `tall` high, the texture's foot at `foot`.
fn band(mesh: &mut Mesh, pts: &[Vec3], z0: f32, z1: f32, m: u32, metres: f32, tall: f32, foot: f32) {
    if z1 - z0 < 0.01 {
        return;
    }
    let n = pts.len();
    let v = |z: f32| 1.0 - (z - foot) / tall;
    let mut along = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (pts[i], pts[j]);
        let len = (b - a).truncate().length();
        let (u0, u1) = (along / metres, (along + len) / metres);
        along += len;
        let q = [mesh.add_vertex(Vec3::new(a.x, a.y, z1)), mesh.add_vertex(Vec3::new(a.x, a.y, z0)), mesh.add_vertex(Vec3::new(b.x, b.y, z0)), mesh.add_vertex(Vec3::new(b.x, b.y, z1))];
        mesh.add_face(q.to_vec(), vec![Vec2::new(u0, v(z1)), Vec2::new(u0, v(z0)), Vec2::new(u1, v(z0)), Vec2::new(u1, v(z1))], m);
    }
}

/// The buildings as one object whose origin is `origin` (world; heights are above sea
/// level). None when none of them makes a building.
pub fn source(buildings: &[Plan], origin: DVec2) -> Option<Source> {
    let mut mesh = Mesh::default();
    let mut made = 0;
    for b in buildings {
        let Some(poly) = clean(&b.outline) else { continue };
        let seed = (poly[0].x.to_bits() ^ poly[0].y.to_bits().rotate_left(17)) >> 3;
        let pts: Vec<Vec3> = poly.iter().map(|p| (*p - origin).as_vec2().extend(0.0)).collect();
        let (lo, hi) = (b.ground.0 as f32, b.ground.1 as f32);
        // (the foot a little into the ground, so no slope shows under it)
        let foot = lo - 0.5;
        let want = (lo + b.height.max(2.5) as f32).max(hi + 2.5);
        let wall = wall_material(b, seed);
        // shops on the street; then whole floors (the height rounded to them), the
        // concrete of the parapet over them
        let mut z = lo;
        if matches!(b.style, Style::Shop | Style::Mixed) {
            band(&mut mesh, &pts, foot, lo + SHOP_H, M_SHOP, WALL_W, SHOP_H, lo);
            z = lo + SHOP_H;
        }
        let floors = ((want - PARAPET - z) / FLOOR).round();
        let top = if floors >= 1.0 {
            let wall_top = z + floors * FLOOR;
            band(&mut mesh, &pts, if z == lo { foot } else { z }, wall_top, wall, WALL_W, WALL_H, z);
            wall_top + PARAPET
        } else if z > lo {
            z + PARAPET
        } else {
            // (a shed lower than a floor: its wall to the roof)
            band(&mut mesh, &pts, foot, want, wall, WALL_W, WALL_H, z);
            want
        };
        if floors >= 1.0 || z > lo {
            band(&mut mesh, &pts, top - PARAPET, top, M_ROOF, ROOF, ROOF, top - PARAPET);
        }
        let roof: Vec<u32> = pts.iter().map(|p| mesh.add_vertex(Vec3::new(p.x, p.y, top))).collect();
        let world = poly.iter().map(|p| Vec2::new((p.x / ROOF as f64).rem_euclid(1024.0) as f32, (p.y / ROOF as f64).rem_euclid(1024.0) as f32)).collect();
        mesh.add_face(roof, world, M_ROOF);
        made += 1;
    }
    (made > 0).then(|| Source {
        name: "OSM buildings".into(),
        model: Model { parts: vec![Part::new("Buildings", mesh)], materials: materials() },
        abs_height: true,
        ..Default::default()
    })
}

// ------------------------------------------------------------------------- onto the map

/// The outlines built and put on the map: those of a tile one object of the map's own (in
/// `Sceneryobjects\openMapper\<map>\OSM_Buildings`, its textures beside them), at the tile's
/// middle. One undo step; how many buildings were put.
pub fn build(doc: &mut crate::doc::Document, history: &mut crate::history::History, roots: &crate::install::Roots, map: &str, outlines: &[crate::osm_buildings::Outline]) -> anyhow::Result<usize> {
    use crate::doc::{tile_of, tile_origin, tile_size};
    let mut by_tile: std::collections::BTreeMap<crate::doc::TileKey, Vec<Plan>> = Default::default();
    for o in outlines {
        let Some(poly) = clean(&o.poly) else { continue };
        let c = poly.iter().copied().sum::<DVec2>() / poly.len() as f64;
        let k = tile_of(c);
        if !doc.tiles.contains_key(&k) {
            continue;
        }
        let mut g = (f64::MAX, f64::MIN);
        for p in poly.iter().chain(std::iter::once(&c)) {
            let h = doc.ground(*p);
            g = (g.0.min(h), g.1.max(h));
        }
        by_tile.entry(k).or_default().push(Plan { outline: poly, ground: g, height: o.height, style: o.style });
    }
    if by_tile.is_empty() {
        return Ok(0);
    }
    let folder = format!("Sceneryobjects\\openMapper\\{}\\OSM_Buildings", crate::editable::safe_name(map));
    let dir = omsi_cfg::resolve_path(&roots.content, &folder);
    write_textures(&dir.join("texture"))?;
    history.begin(crate::i18n::tr("Buildings from their outlines", "Здания по контурам"));
    let mut n = 0;
    for (k, plans) in &by_tile {
        let middle = tile_origin(*k) + DVec2::splat(tile_size() / 2.0);
        let Some(src) = source(plans, middle) else { continue };
        let stem = openmapper_mesh::free_name(&format!("B_{}_{}", k.0, k.1), |s| dir.join(format!("{s}.sco")).exists()).replace('.', "_");
        let rel = format!("{folder}\\{stem}.sco");
        crate::editable::save(roots, &rel, &src)?;
        history.touch_tile(doc, *k);
        let id = doc.new_id();
        let t = doc.tiles.get_mut(k).unwrap();
        let half = tile_size() / 2.0;
        t.tile.objects.push(omsi_map::MapObject { file: rel, id, pos: [half, half, 0.0], rot: [0.0; 3], ..Default::default() });
        t.touch_content();
        n += plans.len();
    }
    if n == 0 {
        history.cancel();
    } else {
        history.touch_global(doc);
        history.commit();
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(w: f64, d: f64) -> Vec<DVec2> {
        vec![DVec2::new(0.0, 0.0), DVec2::new(w, 0.0), DVec2::new(w, d), DVec2::new(0.0, d), DVec2::new(0.0, 0.0)]
    }

    #[test]
    fn an_outline_is_cleaned_anticlockwise() {
        let mut cw = square(10.0, 8.0);
        cw.reverse();
        // (a corner in the middle of a side)
        cw.insert(1, DVec2::new(0.0, 4.0));
        let p = clean(&cw).unwrap();
        assert_eq!(p.len(), 4);
        let area: f64 = (0..4).map(|i| p[i].perp_dot(p[(i + 1) % 4])).sum::<f64>() / 2.0;
        assert!((area - 80.0).abs() < 1e-9);
        assert!(clean(&[DVec2::ZERO, DVec2::X, DVec2::ZERO]).is_none());
    }

    #[test]
    fn a_building_is_closed_walls_under_a_roof_facing_out() {
        let b = Plan { outline: square(12.0, 9.0), ground: (100.0, 100.0), height: 15.0, style: Style::Apartment };
        let src = source(&[b], DVec2::new(6.0, 4.5)).unwrap();
        let mesh = &src.model.parts[0].mesh;
        assert!(src.abs_height);
        let (lo, hi) = mesh.bounds().unwrap();
        // (15 m: five floors and the parapet)
        assert!((hi.z - (100.0 + 15.0 + PARAPET)).abs() < 1e-3 && (lo.z - 99.5).abs() < 1e-3, "{lo} {hi}");
        let centre = (lo + hi) / 2.0;
        for f in 0..mesh.faces.len() {
            let out = mesh.face_center(f) - centre;
            assert!(mesh.face_normal(f).dot(out) > 0.0, "face {f} points in");
        }
        // one roof facing up, walls and a parapet round
        assert_eq!((0..mesh.faces.len()).filter(|f| mesh.face_normal(*f).z > 0.99).count(), 1);
        assert_eq!(mesh.faces.len(), 1 + 4 * 2);
    }

    #[test]
    fn shops_stand_under_the_flats_and_a_slope_is_kept_under_the_walls() {
        let b = Plan { outline: square(20.0, 10.0), ground: (50.0, 53.0), height: 12.0, style: Style::Mixed };
        let src = source(&[b], DVec2::ZERO).unwrap();
        let mesh = &src.model.parts[0].mesh;
        assert!(mesh.faces.iter().any(|f| f.material == M_SHOP));
        let (lo, hi) = mesh.bounds().unwrap();
        assert!(lo.z < 50.0 && hi.z > 60.0, "{lo} {hi}");
        // an L-shaped building: its roof one face with the notch kept
        let l = vec![DVec2::new(0.0, 0.0), DVec2::new(20.0, 0.0), DVec2::new(20.0, 8.0), DVec2::new(8.0, 8.0), DVec2::new(8.0, 20.0), DVec2::new(0.0, 20.0)];
        let src = source(&[Plan { outline: l, ground: (0.0, 0.0), height: 6.0, style: Style::House }], DVec2::ZERO).unwrap();
        let mesh = &src.model.parts[0].mesh;
        let roof = (0..mesh.faces.len()).find(|f| mesh.face_normal(*f).z > 0.99).unwrap();
        assert!((mesh.face_area(roof) - (20.0 * 8.0 + 8.0 * 12.0)).abs() < 1e-2);
    }

    #[test]
    fn the_kind_of_building_comes_from_its_tags() {
        let tags = |b: &'static str, shop: &'static str| move |k: &str| match k {
            "building" => b.to_string(),
            "shop" => shop.to_string(),
            _ => String::new(),
        };
        assert_eq!(style_of(&tags("apartments", ""), 30.0), Style::Apartment);
        assert_eq!(style_of(&tags("yes", "convenience"), 12.0), Style::Mixed);
        assert_eq!(style_of(&tags("warehouse", ""), 8.0), Style::Industrial);
        assert_eq!(style_of(&tags("yes", ""), 40.0), Style::Apartment);
        assert_eq!(style_of(&tags("yes", ""), 4.0), Style::House);
    }

    #[test]
    fn the_textures_are_drawn_once() {
        let dir = std::env::temp_dir().join(format!("om-osmb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_textures(&dir).unwrap();
        for (stem, night) in MATS {
            assert!(dir.join(format!("{stem}.png")).is_file());
            assert_eq!(dir.join(format!("{stem}_n.png")).is_file(), night);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
