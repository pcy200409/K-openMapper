//! Surface fill: a click on ground the roads close in, and a surface (grass, paving blocks,
//! gravel...) laid over all of it up to the roads' edges, lying on the ground - the space a
//! block leaves between its streets, filled in one go where the corners of a polygon would
//! each have to be put by hand.
//!
//! The ground the roads close in is found on a fine grid: the roads (their whole width, the
//! footways with it) and junction plates are walls, the ground round the click is flooded up
//! to them, and the outline of what was reached is the surface's.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

use super::*;

/// What a surface is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceKind {
    Grass,
    Paving,
    Gravel,
    Dirt,
    Sand,
    Concrete,
    Asphalt,
}

impl SurfaceKind {
    pub const ALL: [SurfaceKind; 7] = [SurfaceKind::Grass, SurfaceKind::Paving, SurfaceKind::Gravel, SurfaceKind::Dirt, SurfaceKind::Sand, SurfaceKind::Concrete, SurfaceKind::Asphalt];

    pub fn label(self) -> &'static str {
        match self {
            SurfaceKind::Grass => tr("Lawn", "Газон"),
            SurfaceKind::Paving => tr("Paving blocks", "Тротуарная плитка"),
            SurfaceKind::Gravel => tr("Gravel", "Гравий"),
            SurfaceKind::Dirt => tr("Dirt", "Земля"),
            SurfaceKind::Sand => tr("Sand", "Песок"),
            SurfaceKind::Concrete => tr("Concrete slabs", "Бетонные плиты"),
            SurfaceKind::Asphalt => tr("Asphalt", "Асфальт"),
        }
    }

    /// Its name in the MCP tools and in the object's file name.
    pub fn key(self) -> &'static str {
        match self {
            SurfaceKind::Grass => "grass",
            SurfaceKind::Paving => "paving",
            SurfaceKind::Gravel => "gravel",
            SurfaceKind::Dirt => "dirt",
            SurfaceKind::Sand => "sand",
            SurfaceKind::Concrete => "concrete",
            SurfaceKind::Asphalt => "asphalt",
        }
    }

    pub fn from_key(s: &str) -> Option<SurfaceKind> {
        SurfaceKind::ALL.into_iter().find(|k| k.key().eq_ignore_ascii_case(s.trim()))
    }

    /// How many metres its texture covers before it repeats.
    fn scale(self) -> f32 {
        match self {
            SurfaceKind::Grass => 3.0,
            SurfaceKind::Paving => 2.4,
            SurfaceKind::Gravel => 3.0,
            SurfaceKind::Dirt => 4.0,
            SurfaceKind::Sand => 4.0,
            SurfaceKind::Concrete => 2.0,
            SurfaceKind::Asphalt => 4.0,
        }
    }

    /// Its colour where no texture is found.
    fn colour(self) -> [f32; 3] {
        match self {
            SurfaceKind::Grass => [0.33, 0.45, 0.22],
            SurfaceKind::Paving => [0.62, 0.60, 0.58],
            SurfaceKind::Gravel => [0.58, 0.56, 0.52],
            SurfaceKind::Dirt => [0.42, 0.33, 0.24],
            SurfaceKind::Sand => [0.76, 0.69, 0.52],
            SurfaceKind::Concrete => [0.66, 0.66, 0.64],
            SurfaceKind::Asphalt => [0.24, 0.24, 0.25],
        }
    }

    /// The Korean road pack's own textures for it (the files its urban roads have), first;
    /// then words of the names of the installation's `Texture` folder.
    fn wanted(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            SurfaceKind::Grass => (&[], &["grass", "gras", "rasen"]),
            SurfaceKind::Paving => (&["path_only.bmp"], &["betonplatten", "pflaster", "paving", "tile"]),
            SurfaceKind::Gravel => (&[], &["gravel", "kies", "schotter"]),
            SurfaceKind::Dirt => (&[], &["dirt", "erde"]),
            SurfaceKind::Sand => (&[], &["sand"]),
            SurfaceKind::Concrete => (&["Concrete.bmp"], &["beton", "concrete"]),
            SurfaceKind::Asphalt => (&["asphalt.bmp"], &["asphalt"]),
        }
    }
}

/// The texture a surface of `kind` gets: the Korean road pack's first, else the one of the
/// `Texture` folder named most plainly for it (a name that is just the word, then any with it).
pub(crate) fn surface_texture(omsi: &Path, kind: SurfaceKind) -> Option<PathBuf> {
    let (kr, words) = kind.wanted();
    let sorted = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        v.sort();
        v
    };
    // (the grey granite pavement's first, as most of the pack's town roads have it, before the
    // red clay one's)
    let urban = omsi.join("Splines").join("Korean Road Package").join("Urban");
    let mut dirs = sorted(&urban);
    dirs.sort_by_key(|d| !d.to_string_lossy().to_lowercase().contains("granite"));
    for name in kr {
        for d in &dirs {
            let f = d.join("texture").join(name);
            if f.is_file() {
                return Some(f);
            }
        }
    }
    let tex = std::fs::read_dir(omsi).ok()?.flatten().map(|e| e.path()).find(|p| p.is_dir() && p.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case("texture")))?;
    let files: Vec<PathBuf> = sorted(&tex)
        .into_iter()
        .filter(|p| {
            let l = p.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
            p.is_file() && [".bmp", ".dds", ".jpg", ".png", ".tga"].iter().any(|x| l.ends_with(x)) && !["night", "_nm", "normal", "spec", "mask", "alpha", "_det"].iter().any(|w| l.contains(w))
        })
        .collect();
    let stem = |p: &PathBuf| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    for w in words {
        if let Some(f) = files.iter().find(|p| stem(p) == *w) {
            return Some(f.clone());
        }
        if let Some(f) = files.iter().find(|p| stem(p).contains(w)) {
            return Some(f.clone());
        }
    }
    None
}

/// A surface's look as the menus and the MCP tools name it: one of the kinds (`grass`,
/// `paving`, …) or a picture a road on the map is drawn with (`tex:u0,u1,across,along:path`),
/// with its words in the menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub key: String,
    pub label: String,
}

impl Look {
    pub fn kind(k: SurfaceKind) -> Look {
        Look { key: k.key().into(), label: k.label().into() }
    }

    /// The kinds, then the pictures of the roads round the click.
    pub fn all(spline: &[Look]) -> Vec<Look> {
        SurfaceKind::ALL.iter().map(|k| Look::kind(*k)).chain(spline.iter().cloned()).collect()
    }
}

/// A look made ready to lay: its picture (if any), the part of it across (`u0`..`u1`, the
/// whole of it when 0..1) that `across` m of ground take, and how many metres the picture
/// takes the other way (`along`).
pub(crate) struct LookTex {
    pub texture: Option<PathBuf>,
    pub u0: f64,
    pub u1: f64,
    pub across: f64,
    pub along: f64,
    pub colour: [f32; 3],
    /// For the object's name and its material.
    pub name: String,
}

impl LookTex {
    /// Only a part of the picture is repeated (the paving of a footway's picture that has its
    /// kerb beside it): the surface is cut into strips that each take that part once.
    fn partial(&self) -> bool {
        self.u0 > 0.01 || self.u1 < 0.99
    }
}

/// The look a key names, ready to lay.
pub(crate) fn look_tex(omsi: &Path, key: &str) -> Option<LookTex> {
    if let Some(rest) = key.strip_prefix("tex:") {
        let (nums, path) = rest.split_once(':')?;
        let v: Vec<f64> = nums.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if v.len() != 4 || v[2] <= 0.01 || v[3] <= 0.01 {
            return None;
        }
        let texture = PathBuf::from(path);
        let name = texture.file_stem()?.to_string_lossy().to_string();
        return Some(LookTex { texture: texture.is_file().then_some(texture), u0: v[0].min(v[1]), u1: v[0].max(v[1]), across: v[2], along: v[3], colour: [0.5; 3], name });
    }
    let kind = SurfaceKind::from_key(key)?;
    let s = kind.scale() as f64;
    Some(LookTex { texture: surface_texture(omsi, kind), u0: 0.0, u1: 1.0, across: s, along: s, colour: kind.colour(), name: kind.key().into() })
}

/// The flat surfaces a spline is drawn with, each as a look: a strip of its profile lying
/// flat, half a metre wide and more, with an opaque picture.
fn spline_looks_of(model: &crate::assets::SplineModel, file: &str) -> Vec<(Look, f64)> {
    let mut out = Vec::new();
    let stem = file.rsplit(['\\', '/']).next().unwrap_or(file);
    let stem = stem.rsplit_once('.').map_or(stem, |s| s.0);
    for p in &model.def.profiles {
        let Some(mat) = model.materials.get(p.texture) else { continue };
        let Some(tex) = mat.texture.as_ref().filter(|t| t.is_file()) else { continue };
        if mat.alpha != crate::assets::Alpha::Opaque {
            continue;
        }
        for w in p.points.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            let width = (b.x - a.x).abs() as f64;
            let du = (b.u - a.u).abs() as f64;
            let v = ((a.v_scale + b.v_scale) * 0.5) as f64;
            if width < 0.5 || (b.z - a.z).abs() as f64 > 0.05 * width + 0.01 || du < 0.05 || v <= 1e-4 {
                continue;
            }
            // (a strip that runs over the whole picture or more repeats it as it is; one that
            // takes a part of it has that part repeated)
            let (u0, u1, across) = if du >= 0.95 { (0.0, 1.0, width / du) } else { (a.u.min(b.u) as f64, a.u.max(b.u) as f64, width) };
            let pic = tex.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let key = format!("tex:{u0:.3},{u1:.3},{across:.3},{:.3}:{}", 1.0 / v, tex.display());
            out.push((Look { key, label: format!("{pic} · {stem}") }, width));
        }
    }
    out
}

/// Why no ground was found round the click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// The click is on a road or a plate.
    OnRoad,
    /// The ground round it runs out of reach: the roads do not close it in.
    Open,
}

/// Ground closed in by walls, as found on the grid: its outline (outer ring anticlockwise,
/// then the holes clockwise), points inside to lay it on the ground by, and the grid to tell
/// what is in it.
pub(crate) struct Area {
    pub rings: Vec<Vec<DVec2>>,
    pub inner: Vec<DVec2>,
    org: DVec2,
    cell: f64,
    n: usize,
    region: Vec<bool>,
    /// A polygon nothing cut into: it is its own outline, and what is in it goes by it.
    exact: Option<Vec<DVec2>>,
}

impl Area {
    pub fn contains(&self, p: DVec2) -> bool {
        if let Some(r) = &self.exact {
            return inside(r, p);
        }
        let q = (p - self.org) / self.cell;
        let (i, j) = (q.x.floor(), q.y.floor());
        i >= 0.0 && j >= 0.0 && (i as usize) < self.n && (j as usize) < self.n && self.region[j as usize * self.n + i as usize]
    }

    /// Its area (m²): the outer ring less the holes.
    pub fn size(&self) -> f64 {
        self.rings.iter().map(|r| signed_area(r)).sum()
    }
}

fn signed_area(r: &[DVec2]) -> f64 {
    (0..r.len()).map(|i| r[i].perp_dot(r[(i + 1) % r.len()])).sum::<f64>() * 0.5
}

/// The cells of a grid of `n` × `n` cells of `cell` m from `org` whose middle a wall
/// triangle covers.
fn wall_cells(walls: &[[DVec2; 3]], org: DVec2, cell: f64, n: usize) -> Vec<bool> {
    let at = |i: usize, j: usize| org + DVec2::new((i as f64 + 0.5) * cell, (j as f64 + 0.5) * cell);
    // the walls: cells whose middle is in a triangle
    let mut wall = vec![false; n * n];
    for t in walls {
        let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
        let i0 = (((lo.x - org.x) / cell - 0.5).ceil().max(0.0)) as usize;
        let j0 = (((lo.y - org.y) / cell - 0.5).ceil().max(0.0)) as usize;
        let i1 = (((hi.x - org.x) / cell - 0.5).floor()).min(n as f64 - 1.0);
        let j1 = (((hi.y - org.y) / cell - 0.5).floor()).min(n as f64 - 1.0);
        if i1 < 0.0 || j1 < 0.0 {
            continue;
        }
        let d = (t[1] - t[0]).perp_dot(t[2] - t[0]);
        if d.abs() < 1e-9 {
            continue;
        }
        for j in j0..=j1 as usize {
            for i in i0..=i1 as usize {
                let p = at(i, j);
                let s = d.signum();
                if (t[1] - t[0]).perp_dot(p - t[0]) * s >= 0.0 && (t[2] - t[1]).perp_dot(p - t[1]) * s >= 0.0 && (t[0] - t[2]).perp_dot(p - t[2]) * s >= 0.0 {
                    wall[j * n + i] = true;
                }
            }
        }
    }
    wall
}

/// A cell more round every cell of `src`, but not into `keep_out`.
fn grow(src: &[bool], keep_out: &[bool], n: usize) -> Vec<bool> {
    let mut out = src.to_vec();
    for j in 0..n {
        for i in 0..n {
            if src[j * n + i] || keep_out[j * n + i] {
                continue;
            }
            let near = (j.saturating_sub(1)..=(j + 1).min(n - 1)).any(|y| (i.saturating_sub(1)..=(i + 1).min(n - 1)).any(|x| src[y * n + x]));
            if near {
                out[j * n + i] = true;
            }
        }
    }
    out
}

/// The ground round `click` that the wall triangles `walls` close in, looked for `reach` m
/// out on a grid of `cell` m; its points inside on the map's own lattice `lattice` m apart
/// (where the ground has its heights).
pub(crate) fn area_round(click: DVec2, walls: &[[DVec2; 3]], reach: f64, cell: f64, lattice: f64) -> Result<Area, Why> {
    let n = (2.0 * reach / cell).ceil() as usize;
    let org = click - DVec2::splat(reach);
    let wall = wall_cells(walls, org, cell, n);
    // (a cell more round every wall, so a hair's gap where a road meets a plate is shut)
    let none = vec![false; n * n];
    let shut = grow(&wall, &none, n);
    // the cell clicked, or the nearest free one a step off (a click at a kerb's foot)
    let (ci, cj) = (((click.x - org.x) / cell) as usize, ((click.y - org.y) / cell) as usize);
    if wall[cj * n + ci] {
        return Err(Why::OnRoad);
    }
    let start = (0..=3usize)
        .flat_map(|r| {
            let r = r as i64;
            (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| (ci as i64 + dx, cj as i64 + dy)))
        })
        .find(|&(i, j)| i >= 0 && j >= 0 && (i as usize) < n && (j as usize) < n && !shut[j as usize * n + i as usize])
        .ok_or(Why::OnRoad)?;
    // flooded from there
    let mut region = vec![false; n * n];
    let mut queue = VecDeque::from([(start.0 as usize, start.1 as usize)]);
    region[start.1 as usize * n + start.0 as usize] = true;
    while let Some((i, j)) = queue.pop_front() {
        if i == 0 || j == 0 || i + 1 == n || j + 1 == n {
            return Err(Why::Open);
        }
        for (x, y) in [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)] {
            let k = y * n + x;
            if !region[k] && !shut[k] {
                region[k] = true;
                queue.push_back((x, y));
            }
        }
    }
    // back out to the walls themselves
    let region = grow(&region, &wall, n);
    area_of(region, org, cell, n, lattice).ok_or(Why::OnRoad)
}

/// The outline and the points inside of the cells `region` of a grid of `n` × `n` cells of
/// `cell` m from `org` (None: nothing in it).
fn area_of(region: Vec<bool>, org: DVec2, cell: f64, n: usize, lattice: f64) -> Option<Area> {
    // the outline: each side of a cell in it with one out of it beside, the inside on the
    // left; joined at their corners into rings
    let corner = |i: usize, j: usize| j * (n + 1) + i;
    let mut from: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let inr = |i: i64, j: i64| i >= 0 && j >= 0 && (i as usize) < n && (j as usize) < n && region[j as usize * n + i as usize];
    for j in 0..n {
        for i in 0..n {
            if !region[j * n + i] {
                continue;
            }
            let (x, y) = (i as i64, j as i64);
            if !inr(x, y - 1) {
                edges.push((corner(i, j), corner(i + 1, j)));
            }
            if !inr(x + 1, y) {
                edges.push((corner(i + 1, j), corner(i + 1, j + 1)));
            }
            if !inr(x, y + 1) {
                edges.push((corner(i + 1, j + 1), corner(i, j + 1)));
            }
            if !inr(x - 1, y) {
                edges.push((corner(i, j + 1), corner(i, j)));
            }
        }
    }
    for (e, (a, _)) in edges.iter().enumerate() {
        from.entry(*a).or_default().push(e);
    }
    let pos = |c: usize| org + DVec2::new((c % (n + 1)) as f64 * cell, (c / (n + 1)) as f64 * cell);
    let mut used = vec![false; edges.len()];
    let mut rings: Vec<Vec<DVec2>> = Vec::new();
    for e0 in 0..edges.len() {
        if used[e0] {
            continue;
        }
        let mut ring = Vec::new();
        let mut e = e0;
        loop {
            used[e] = true;
            let (a, b) = edges[e];
            ring.push(pos(a));
            let dir = pos(b) - pos(a);
            // (where two cells touch only at a corner: the turn to the left, keeping each to
            // its own ring)
            let next = from.get(&b).and_then(|v| {
                v.iter().copied().filter(|&x| !used[x]).max_by(|&x, &y| {
                    let turn = |x: usize| dir.perp_dot(pos(edges[x].1) - pos(edges[x].0));
                    turn(x).total_cmp(&turn(y))
                })
            });
            match next {
                Some(x) => e = x,
                None => break,
            }
        }
        let ring = simplify_ring(&ring, cell * 0.8);
        if ring.len() >= 3 && signed_area(&ring).abs() >= 1.0 {
            rings.push(ring);
        }
    }
    // the outer ring first (the largest, anticlockwise)
    let outer = rings.iter().enumerate().max_by(|a, b| signed_area(a.1).total_cmp(&signed_area(b.1))).map(|(i, _)| i)?;
    let o = rings.remove(outer);
    rings.insert(0, o);
    // points inside on the lattice, kept a metre and more off the outline
    let off = (1.0 / cell).ceil() as i64;
    let mut inner = Vec::new();
    let (l0, l1) = ((org / lattice).ceil(), ((org + DVec2::splat(n as f64 * cell)) / lattice).floor());
    for ly in l0.y as i64..=l1.y as i64 {
        for lx in l0.x as i64..=l1.x as i64 {
            let p = DVec2::new(lx as f64, ly as f64) * lattice;
            let (i, j) = (((p.x - org.x) / cell) as i64, ((p.y - org.y) / cell) as i64);
            if (j - off..=j + off).all(|y| (i - off..=i + off).all(|x| inr(x, y))) {
                inner.push(p);
            }
        }
    }
    Some(Area { rings, inner, org, cell, n, region, exact: None })
}

/// Whether `p` is inside the ring `r` (even-odd).
fn inside(r: &[DVec2], p: DVec2) -> bool {
    let mut c = false;
    for k in 0..r.len() {
        let (a, b) = (r[k], r[(k + 1) % r.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            c = !c;
        }
    }
    c
}

/// How far `p` is from the ring `r`'s sides.
fn ring_distance(r: &[DVec2], p: DVec2) -> f64 {
    (0..r.len())
        .map(|k| {
            let (a, b) = (r[k], r[(k + 1) % r.len()]);
            let ab = b - a;
            let t = if ab.length_squared() < 1e-12 { 0.0 } else { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) };
            (a + ab * t - p).length()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The ground inside the ring `poly` (its corners as drawn), less what the wall triangles
/// `walls` cover: a corner put a little over a road's edge stops at the edge, and the round
/// corner of a junction's kerb is followed. Its points inside on the lattice. None: nothing
/// is left of it.
pub(crate) fn area_in_polygon(poly: &[DVec2], walls: &[[DVec2; 3]], lattice: f64) -> Option<Area> {
    let mut ring: Vec<DVec2> = Vec::new();
    for p in poly {
        if ring.last().map_or(true, |q| (*q - *p).length() > 0.05) {
            ring.push(*p);
        }
    }
    while ring.len() > 1 && (ring[0] - ring[ring.len() - 1]).length() <= 0.05 {
        ring.pop();
    }
    if ring.len() < 3 || signed_area(&ring).abs() < 0.5 {
        return None;
    }
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    let (mut lo, mut hi) = (ring[0], ring[0]);
    for p in &ring {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let size = (hi - lo).max_element();
    let cell = (size / 1800.0).max(0.15);
    let org = lo - DVec2::splat(2.0 * cell);
    let n = (size / cell).ceil() as usize + 4;
    let at = |i: usize, j: usize| org + DVec2::new((i as f64 + 0.5) * cell, (j as f64 + 0.5) * cell);
    let wall = wall_cells(walls, org, cell, n);
    let mut region = vec![false; n * n];
    let mut cut = false;
    for j in 0..n {
        for i in 0..n {
            if inside(&ring, at(i, j)) {
                if wall[j * n + i] {
                    cut = true;
                } else {
                    region[j * n + i] = true;
                }
            }
        }
    }
    if cut {
        return area_of(region, org, cell, n, lattice);
    }
    // (nothing cut into it: the corners as they were put)
    let mut inner = Vec::new();
    let (l0, l1) = ((lo / lattice).ceil(), (hi / lattice).floor());
    for ly in l0.y as i64..=l1.y as i64 {
        for lx in l0.x as i64..=l1.x as i64 {
            let p = DVec2::new(lx as f64, ly as f64) * lattice;
            if inside(&ring, p) && ring_distance(&ring, p) >= 1.0 {
                inner.push(p);
            }
        }
    }
    Some(Area { rings: vec![ring.clone()], inner, org, cell, n, region, exact: Some(ring) })
}

/// A ring with the corners that add nothing taken out (Douglas-Peucker, `tol` m).
fn simplify_ring(r: &[DVec2], tol: f64) -> Vec<DVec2> {
    if r.len() < 4 {
        return r.to_vec();
    }
    // (cut at its first point and the one farthest from it, each half done as a line)
    let far = (1..r.len()).max_by(|&a, &b| (r[a] - r[0]).length_squared().total_cmp(&(r[b] - r[0]).length_squared())).unwrap_or(1);
    let mut a: Vec<DVec2> = r[..=far].to_vec();
    let mut b: Vec<DVec2> = r[far..].to_vec();
    b.push(r[0]);
    a = simplify_line(&a, tol);
    b = simplify_line(&b, tol);
    a.pop();
    b.pop();
    a.extend(b);
    a
}

fn simplify_line(p: &[DVec2], tol: f64) -> Vec<DVec2> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let (a, b) = (p[0], p[p.len() - 1]);
    let ab = b - a;
    let len = ab.length();
    let dist = |q: DVec2| if len < 1e-9 { (q - a).length() } else { ab.perp_dot(q - a).abs() / len };
    let (k, d) = (1..p.len() - 1).map(|k| (k, dist(p[k]))).max_by(|x, y| x.1.total_cmp(&y.1)).unwrap();
    if d <= tol {
        return vec![a, b];
    }
    let mut left = simplify_line(&p[..=k], tol);
    let right = simplify_line(&p[k..], tol);
    left.pop();
    left.extend(right);
    left
}

/// The area cut into triangles (anticlockwise from above): its points (outline and inside)
/// and the triangles that lie in it.
pub(crate) fn area_triangles(area: &Area) -> (Vec<DVec2>, Vec<[usize; 3]>) {
    let mut cdt: ConstrainedDelaunayTriangulation<Point2<f64>> = ConstrainedDelaunayTriangulation::new();
    for r in &area.rings {
        // (a corner every 2.5 m along it, so its edge lies on the ground as the inside does,
        // not straight over a rise from one end of a long road's edge to the other)
        let mut dense = Vec::new();
        for k in 0..r.len() {
            let (a, b) = (r[k], r[(k + 1) % r.len()]);
            let n = ((b - a).length() / STEP).ceil().max(1.0) as usize;
            dense.extend((0..n).map(|i| a.lerp(b, i as f64 / n as f64)));
        }
        let hs: Vec<_> = dense.iter().filter_map(|p| cdt.insert(Point2::new(p.x, p.y)).ok()).collect();
        for k in 0..hs.len() {
            let (a, b) = (hs[k], hs[(k + 1) % hs.len()]);
            if a != b && cdt.can_add_constraint(a, b) {
                cdt.add_constraint(a, b);
            }
        }
    }
    for p in &area.inner {
        let _ = cdt.insert(Point2::new(p.x, p.y));
    }
    let pts: Vec<DVec2> = cdt.vertices().map(|v| DVec2::new(v.position().x, v.position().y)).collect();
    let mut tris = Vec::new();
    for f in cdt.inner_faces() {
        let v = f.vertices().map(|v| v.fix().index());
        let mid = (pts[v[0]] + pts[v[1]] + pts[v[2]]) / 3.0;
        if area.contains(mid) {
            tris.push(v);
        }
    }
    (pts, tris)
}

/// How far over the ground a surface lies (m), so it does not flicker with it.
const LIFT: f64 = 0.05;

/// How far apart its points lie (m), the ground's height taken at each.
const STEP: f64 = 2.5;

impl Editor {
    /// The walls round `at`, `reach` m and less: every road's and path's whole width (its
    /// footways too) and every junction's plate, as triangles.
    fn surface_walls(&self, assets: &mut Assets, at: DVec2, reach: f64) -> Vec<[DVec2; 3]> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let mut walls = Vec::new();
        let near = |p: DVec2, r: f64| (p - at).abs().max_element() <= reach + r;
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for sp in t.tile.splines.iter().filter(|s| !s.deleted) {
                if !near(org + DVec2::new(sp.pos[0], sp.pos[1]), sp.length + 20.0) {
                    continue;
                }
                let Some(m) = assets.spline(&sp.file) else { continue };
                let (x0, x1, _, _) = m.surface_span();
                let (x0, x1) = if sp.mirror { (-(x1 as f64), -(x0 as f64)) } else { (x0 as f64, x1 as f64) };
                if x1 - x0 < 0.3 {
                    continue;
                }
                let c = omsi_geometry::SplineCurve::from_map(sp, org);
                // (a metre apart, closer on a tight bend)
                let turn = if c.radius == 0.0 { 0.0 } else { (c.length / c.radius).abs().to_degrees() };
                let n = (c.length.max(turn / 5.0)).ceil().clamp(1.0, 2000.0) as usize;
                let edge = |i: usize| {
                    let s = c.length * i as f64 / n as f64;
                    (omsi_geometry::skewed_point(&c, s, x0, 0.0).0.truncate(), omsi_geometry::skewed_point(&c, s, x1, 0.0).0.truncate())
                };
                let mut last = edge(0);
                for i in 1..=n {
                    let e = edge(i);
                    walls.push([last.0, e.0, e.1]);
                    walls.push([last.0, e.1, last.1]);
                    last = e;
                }
            }
            for o in &t.tile.objects {
                let world = DVec3::new(org.x + o.pos[0], org.y + o.pos[1], o.pos[2]);
                if !near(world.truncate(), 60.0) {
                    continue;
                }
                let Some(m) = assets.object(&o.file) else { continue };
                if !(is_own_junction(&o.file) || (m.surface && !m.paths.is_empty())) {
                    continue;
                }
                // (its mesh as it stands, seen from above; near `at` for f32's sake)
                let mat = crate::render::object_matrix(world - at.extend(0.0), o.rot);
                for part in &m.parts {
                    let mesh = &part.mesh;
                    for tri in mesh.indices.chunks_exact(3) {
                        let p = |i: u32| at + mat.transform_point3(mesh.positions[i as usize]).truncate().as_dvec2();
                        walls.push([p(tri[0]), p(tri[1]), p(tri[2])]);
                    }
                }
            }
        }
        walls
    }

    /// Lay a surface of the look `key` over the ground the roads close in round `at`: an
    /// object of its own (in the map's openMapper folder, its texture beside it), on the
    /// ground, one undo step. What it is, else why not.
    pub fn fill_surface(&mut self, assets: &mut Assets, roots: &crate::install::Roots, at: DVec2, key: &str) -> Result<Sel, String> {
        if self.doc.is_none() {
            return Err(String::new());
        }
        let look = look_tex(&roots.omsi, key).ok_or_else(|| format!("{}: {key}", tr("No such surface", "Нет такой поверхности")))?;
        let walls = self.surface_walls(assets, at, 300.0);
        let area = area_round(at, &walls, 300.0, 0.3, self.surface_lattice()).map_err(|w| {
            match w {
                Why::OnRoad => tr("That is a road: click on the ground between the roads", "Это дорога: кликните по земле между дорогами"),
                Why::Open => tr("The roads do not close the ground in there (or it is more than 600 m across)", "Дороги не замыкают здесь землю (или она шире 600 м)"),
            }
            .to_string()
        })?;
        self.lay_surface(roots, &area, &look, tr("Fill a surface", "Заполнить поверхность"))
    }

    /// Lay a surface of the look `key` inside the ring `ring` (the corners drawn, the bends
    /// of the road edges they follow put in), cut back to the roads' and junction plates'
    /// edges where it runs over them. One undo step.
    pub fn draw_surface(&mut self, assets: &mut Assets, roots: &crate::install::Roots, ring: &[DVec2], key: &str) -> Result<Sel, String> {
        if self.doc.is_none() || ring.len() < 3 {
            return Err(tr("A polygon needs three corners", "Для многоугольника нужны три угла").into());
        }
        let look = look_tex(&roots.omsi, key).ok_or_else(|| format!("{}: {key}", tr("No such surface", "Нет такой поверхности")))?;
        let (mut lo, mut hi) = (ring[0], ring[0]);
        for p in ring {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let mid = (lo + hi) * 0.5;
        let walls = self.surface_walls(assets, mid, (hi - lo).max_element() * 0.5 + 5.0);
        let area = area_in_polygon(ring, &walls, self.surface_lattice()).ok_or_else(|| tr("Nothing is left of it off the roads", "Вне дорог от него ничего не остаётся").to_string())?;
        self.lay_surface(roots, &area, &look, tr("Draw a surface", "Нарисовать поверхность"))
    }

    /// Where the ground's heights are, and between them where they are far apart.
    fn surface_lattice(&self) -> f64 {
        let ground_cell = self.doc.as_ref().and_then(|d| d.tiles.values().next()).map_or(5.0, |t| crate::doc::tile_size() / t.terrain.cells.max(1) as f64);
        ground_cell / (ground_cell / STEP).ceil().max(1.0)
    }

    /// The area laid as a surface object of `look`, lying on the ground.
    fn lay_surface(&mut self, roots: &crate::install::Roots, area: &Area, look: &LookTex, what: &'static str) -> Result<Sel, String> {
        let (pts, tris) = area_triangles(area);
        if tris.is_empty() {
            return Err(tr("No ground to fill there", "Здесь нечего заполнять").into());
        }
        let doc = self.doc.as_ref().unwrap();
        let (mut lo, mut hi) = (pts[0], pts[0]);
        for p in &pts {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let mid = (lo + hi) * 0.5;
        let origin = mid.extend(doc.ground(mid));
        let mut mesh = openmapper_mesh::Mesh::default();
        // (the points shared by the faces, each made once)
        let mut made: HashMap<(i64, i64), u32> = HashMap::new();
        let mut vertex = |mesh: &mut openmapper_mesh::Mesh, p: DVec2| -> u32 {
            let q = ((p.x * 1000.0).round() as i64, (p.y * 1000.0).round() as i64);
            *made.entry(q).or_insert_with(|| mesh.add_vertex((p.extend(doc.ground(p) + LIFT) - origin).as_vec3()))
        };
        // (the texture by where it lies on the map, so two surfaces side by side run on)
        let v_of = |p: DVec2| (p.y / look.along).rem_euclid(1024.0) as f32;
        for t in &tris {
            let tri = [pts[t[0]], pts[t[1]], pts[t[2]]];
            if !look.partial() {
                let idx: Vec<u32> = tri.iter().map(|p| vertex(&mut mesh, *p)).collect();
                let uv = tri.iter().map(|p| glam::Vec2::new((p.x / look.across).rem_euclid(1024.0) as f32, v_of(*p))).collect();
                mesh.add_face(idx, uv, 0);
                continue;
            }
            // (a strip `across` m wide takes the part of the picture once: the triangle cut
            // where one strip ends and the next begins)
            let (x0, x1) = (tri.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), tri.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max));
            let (k0, k1) = ((x0 / look.across).floor() as i64, (x1 / look.across).floor() as i64);
            for k in k0..=k1 {
                let (a, b) = (k as f64 * look.across, (k + 1) as f64 * look.across);
                let piece = clip_x(&clip_x(&tri, a, true), b, false);
                if piece.len() < 3 || signed_area(&piece).abs() < 1e-6 {
                    continue;
                }
                let u = |p: DVec2| (look.u0 + ((p.x - a) / look.across).clamp(0.0, 1.0) * (look.u1 - look.u0)) as f32;
                // (a fan of the piece, which is convex)
                for f in 1..piece.len() - 1 {
                    let three = [piece[0], piece[f], piece[f + 1]];
                    let idx: Vec<u32> = three.iter().map(|p| vertex(&mut mesh, *p)).collect();
                    let uv = three.iter().map(|p| glam::Vec2::new(u(*p), v_of(*p))).collect();
                    mesh.add_face(idx, uv, 0);
                }
            }
        }
        let map = doc.dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "Shared".into());
        let rel = crate::editable::new_rel(roots, &map, &format!("Surface_{}", crate::editable::safe_name(&look.name)));
        let (dir, _) = crate::editable::folder_of(roots, &rel);
        let texture = look.texture.as_ref().and_then(|f| {
            let name = f.file_name()?.to_string_lossy().to_string();
            std::fs::create_dir_all(dir.join("texture")).ok()?;
            std::fs::copy(f, dir.join("texture").join(&name)).ok()?;
            for ext in ["cfg", "surf"] {
                let side = PathBuf::from(format!("{}.{ext}", f.display()));
                if side.is_file() {
                    let _ = std::fs::copy(&side, dir.join("texture").join(format!("{name}.{ext}")));
                }
            }
            Some(name)
        });
        let c = look.colour;
        let material = openmapper_mesh::Material {
            name: look.name.clone(),
            color: if texture.is_some() { [1.0; 4] } else { [c[0], c[1], c[2], 1.0] },
            texture,
            specular: [0.0; 3],
            ..Default::default()
        };
        let src = crate::editable::Source {
            name: format!("Surface ({})", look.name),
            model: openmapper_mesh::Model { parts: vec![openmapper_mesh::Part::new("Surface", mesh)], materials: vec![material] },
            abs_height: true,
            extra: "[surface]\n".into(),
            ..Default::default()
        };
        let k = tile_of(mid);
        if !doc.tiles.contains_key(&k) {
            return Err(tr("The surface lies outside the map", "Поверхность вне карты").into());
        }
        crate::editable::save(roots, &rel, &src).map_err(|e| e.to_string())?;
        let doc = self.doc.as_mut().unwrap();
        self.history.begin(what);
        self.history.touch_tile(doc, k);
        let id = doc.new_id();
        let org = tile_origin(k);
        let t = doc.tiles.get_mut(&k).unwrap();
        t.tile.objects.push(omsi_map::MapObject { file: rel, id, pos: [origin.x - org.x, origin.y - org.y, origin.z], rot: [0.0; 3], ..Default::default() });
        t.touch_content();
        self.history.commit();
        let sel = Sel::Object(k, id);
        self.select(Some(sel));
        self.toast(format!("{} {} ({:.0} m²)", tr("Surface laid:", "Поверхность уложена:"), look.name, area.size()));
        Ok(sel)
    }

    /// The pictures the roads round `at` are drawn with, as looks: the nearest roads' first,
    /// each picture once.
    pub fn spline_looks(&self, assets: &mut Assets, at: DVec2) -> Vec<Look> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let mut files: HashMap<String, f64> = HashMap::new();
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for sp in t.tile.splines.iter().filter(|s| !s.deleted) {
                let d = (org + DVec2::new(sp.pos[0], sp.pos[1]) - at).length();
                let e = files.entry(sp.file.clone()).or_insert(f64::INFINITY);
                *e = e.min(d);
            }
        }
        let mut files: Vec<(String, f64)> = files.into_iter().collect();
        files.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let mut out: Vec<Look> = Vec::new();
        for (f, _) in files {
            let Some(m) = assets.spline(&f) else { continue };
            if m.is_ai_path() || m.surface_span().3 {
                continue;
            }
            for (l, _) in spline_looks_of(&m, &f) {
                // (the same picture, the same way, from another road, or of another strip of
                // the same road that only repeats it a little longer: once)
                if !out.iter().any(|o| o.key == l.key || o.label == l.label) {
                    out.push(l);
                }
            }
            if out.len() >= 24 {
                break;
            }
        }
        out.truncate(24);
        out
    }

    /// The edges of roads (their drawn ribbons' sides, footways and all) `within` m of `p`,
    /// nearest first, the nearest place of each: where on it, and the point.
    pub fn surface_edges_near(&self, assets: &mut Assets, p: DVec2, within: f64) -> Vec<(EdgeRef, DVec2)> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let mut all: Vec<(f64, EdgeRef, DVec2)> = Vec::new();
        for (k, t) in &doc.tiles {
            let org = tile_origin(*k);
            for sp in t.tile.splines.iter().filter(|s| !s.deleted) {
                if (org + DVec2::new(sp.pos[0], sp.pos[1]) - p).abs().max_element() > sp.length + within + 30.0 {
                    continue;
                }
                let Some(m) = assets.spline(&sp.file) else { continue };
                if m.is_ai_path() {
                    continue;
                }
                let (x0, x1, _, standing) = m.surface_span();
                if standing {
                    continue;
                }
                let (x0, x1) = if sp.mirror { (-(x1 as f64), -(x0 as f64)) } else { (x0 as f64, x1 as f64) };
                let c = omsi_geometry::SplineCurve::from_map(sp, org);
                let n = edge_steps(&c);
                for x in [x0, x1] {
                    let at = |i: usize| omsi_geometry::skewed_point(&c, c.length * i as f64 / n as f64, x, 0.0).0.truncate();
                    let mut best: Option<(f64, EdgeRef, DVec2)> = None;
                    let mut a = at(0);
                    for i in 1..=n {
                        let b = at(i);
                        let ab = b - a;
                        let f = if ab.length_squared() < 1e-12 { 0.0 } else { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) };
                        let q = a + ab * f;
                        let d = (q - p).length();
                        if d <= within && best.as_ref().map_or(true, |b| d < b.0) {
                            let s = c.length * (i as f64 - 1.0 + f) / n as f64;
                            best = Some((d, EdgeRef { tile: *k, id: sp.id, x, s }, q));
                        }
                        a = b;
                    }
                    all.extend(best);
                }
            }
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|b| (b.1, b.2)).collect()
    }

    /// Where the next corner of a surface goes near `p`: on the corner two road edges make
    /// by it (holding both), else on the edge nearest, else at `p` itself.
    pub fn surface_hold_near(&self, assets: &mut Assets, p: DVec2, within: f64) -> (DVec2, Vec<EdgeRef>) {
        let near = self.surface_edges_near(assets, p, within);
        let mut corner: Option<(f64, DVec2, EdgeRef, EdgeRef)> = None;
        for (i, a) in near.iter().take(6).enumerate() {
            for b in near.iter().take(6).skip(i + 1) {
                if self.one_edge(&a.0, &b.0) {
                    continue;
                }
                if let Some((q, ea, eb)) = self.edge_crossing(&a.0, &b.0, p, within) {
                    let d = (q - p).length();
                    if corner.as_ref().map_or(true, |c| d < c.0) {
                        corner = Some((d, q, ea, eb));
                    }
                }
            }
        }
        match (corner, near.into_iter().next()) {
            (Some((_, q, ea, eb)), _) => (q, vec![ea, eb]),
            (None, Some((e, q))) => (q, vec![e]),
            (None, None) => (p, Vec::new()),
        }
    }

    /// Two places on one road edge: the same side of the same road, or of pieces joined on.
    fn one_edge(&self, a: &EdgeRef, b: &EdgeRef) -> bool {
        (a.tile, a.id) == (b.tile, b.id) || ((a.x - b.x).abs() <= 0.3 && self.edge_between(a, b).is_some())
    }

    /// The road edge `e` is on (its spline and the pieces joined on, a few each way) where it
    /// comes within `radius` m of `centre`: runs of points, each with its place on the edge.
    fn edge_runs(&self, e: &EdgeRef, centre: DVec2, radius: f64) -> Vec<Vec<(DVec2, EdgeRef)>> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let chain = Self::spline_chain(doc, e.tile, e.id);
        let Some(i) = chain.iter().position(|c| *c == (e.tile, e.id)) else { return Vec::new() };
        let mut out = Vec::new();
        for &(k, id) in &chain[i.saturating_sub(3)..(i + 4).min(chain.len())] {
            let Some(sp) = doc.spline(k, id) else { continue };
            let c = omsi_geometry::SplineCurve::from_map(sp, tile_origin(k));
            let n = edge_steps(&c);
            let mut run = Vec::new();
            for j in 0..=n {
                let s = c.length * j as f64 / n as f64;
                let q = omsi_geometry::skewed_point(&c, s, e.x, 0.0).0.truncate();
                // (a step past the circle either side, so a crossing on its rim is not lost)
                if (q - centre).length() <= radius + c.length / n as f64 {
                    run.push((q, EdgeRef { tile: k, id, x: e.x, s }));
                } else if run.len() > 1 {
                    out.push(std::mem::take(&mut run));
                } else {
                    run.clear();
                }
            }
            if run.len() > 1 {
                out.push(run);
            }
        }
        out
    }

    /// Where the road edges `a` and `b` are on cross, the crossing nearest `centre` and
    /// `radius` m from it at most: the point, and the place on each edge.
    pub fn edge_crossing(&self, a: &EdgeRef, b: &EdgeRef, centre: DVec2, radius: f64) -> Option<(DVec2, EdgeRef, EdgeRef)> {
        let (ra, rb) = (self.edge_runs(a, centre, radius), self.edge_runs(b, centre, radius));
        let mut best: Option<(f64, DVec2, EdgeRef, EdgeRef)> = None;
        for sa in ra.iter().flat_map(|r| r.windows(2)) {
            for sb in rb.iter().flat_map(|r| r.windows(2)) {
                let Some((t, u)) = seg_cross(sa[0].0, sa[1].0, sb[0].0, sb[1].0) else { continue };
                // (a corner turns: two pieces of one road meeting end to end, or edges running
                // side by side, make none)
                let (da, db) = ((sa[1].0 - sa[0].0).normalize_or_zero(), (sb[1].0 - sb[0].0).normalize_or_zero());
                if da.perp_dot(db).abs() < 0.34 {
                    continue;
                }
                let q = sa[0].0.lerp(sa[1].0, t);
                let d = (q - centre).length();
                if d <= radius && best.as_ref().map_or(true, |b| d < b.0) {
                    let ea = EdgeRef { s: sa[0].1.s + (sa[1].1.s - sa[0].1.s) * t, ..sa[0].1.clone() };
                    let eb = EdgeRef { s: sb[0].1.s + (sb[1].1.s - sb[0].1.s) * u, ..sb[0].1.clone() };
                    best = Some((d, q, ea, eb));
                }
            }
        }
        best.map(|b| (b.1, b.2, b.3))
    }

    /// The points between two corners of a surface along the road edges they hold: round
    /// the bends of the edge both are on; or, when they are on two edges that cross between
    /// them, along the one to the corner the two make and along the other on from it. The
    /// shortest way, if there are several; None: a straight side.
    fn edge_link(&self, (pa, ea): &(DVec2, Vec<EdgeRef>), (pb, eb): &(DVec2, Vec<EdgeRef>)) -> Option<Vec<DVec2>> {
        let length = |mid: &[DVec2]| {
            let mut l = 0.0;
            let mut at = *pa;
            for q in mid.iter().chain(std::iter::once(pb)) {
                l += (*q - at).length();
                at = *q;
            }
            l
        };
        let mut best: Option<(f64, Vec<DVec2>)> = None;
        let take = |mid: Vec<DVec2>, best: &mut Option<(f64, Vec<DVec2>)>| {
            let l = length(&mid);
            if best.as_ref().map_or(true, |b| l < b.0) {
                *best = Some((l, mid));
            }
        };
        for a in ea {
            for b in eb {
                if let Some(mid) = self.edge_between(a, b) {
                    take(mid, &mut best);
                }
            }
        }
        if best.is_some() {
            return best.map(|b| b.1);
        }
        // (two edges: where they cross, no further from either corner than the two are apart)
        let d = (*pb - *pa).length();
        if d < 0.5 {
            return None;
        }
        for a in ea {
            for b in eb {
                if (a.tile, a.id) == (b.tile, b.id) {
                    continue;
                }
                let Some((q, xa, xb)) = self.edge_crossing(a, b, (*pa + *pb) * 0.5, d) else { continue };
                if (q - *pa).length() > d || (q - *pb).length() > d {
                    continue;
                }
                let (Some(mut mid), Some(rest)) = (self.edge_between(a, &xa), self.edge_between(&xb, b)) else { continue };
                mid.push(q);
                mid.extend(rest);
                take(mid, &mut best);
            }
        }
        best.map(|b| b.1)
    }

    /// The points between two on the same road edge, following it round its bends, over
    /// the pieces of the road joined on (a few at most); None: they are not on one edge.
    pub fn edge_between(&self, a: &EdgeRef, b: &EdgeRef) -> Option<Vec<DVec2>> {
        let doc = self.doc.as_ref()?;
        if (a.x - b.x).abs() > 0.3 {
            return None;
        }
        let chain = Self::spline_chain(doc, a.tile, a.id);
        let ia = chain.iter().position(|c| *c == (a.tile, a.id))?;
        let ib = chain.iter().position(|c| *c == (b.tile, b.id))?;
        if ia.abs_diff(ib) > 6 {
            return None;
        }
        let curve = |i: usize| doc.spline(chain[i].0, chain[i].1).map(|sp| omsi_geometry::SplineCurve::from_map(sp, tile_origin(chain[i].0)));
        let (lo, hi) = (ia.min(ib), ia.max(ib));
        let curves: Vec<omsi_geometry::SplineCurve> = (lo..=hi).map(curve).collect::<Option<_>>()?;
        // (the pieces have to run on end to start, the same way)
        for w in curves.windows(2) {
            if (w[0].point_at(w[0].length) - w[1].point_at(0.0)).truncate().length() > 0.5 {
                return None;
            }
        }
        // (from the lower piece's point to the higher's, turned round after if `a` is higher)
        let (s_lo, s_hi) = if ia <= ib { (a.s, b.s) } else { (b.s, a.s) };
        let mut out = Vec::new();
        for (j, c) in curves.iter().enumerate() {
            let from = if j == 0 { s_lo } else { 0.0 };
            let to = if j + 1 == curves.len() { s_hi } else { c.length };
            let n = ((edge_steps(c) as f64 * (to - from).abs() / c.length.max(1e-6)).ceil() as usize).max(1);
            for i in 0..=n {
                // (the two ends are the corners themselves)
                if (j == 0 && i == 0) || (j + 1 == curves.len() && i == n) {
                    continue;
                }
                let s = from + (to - from) * i as f64 / n as f64;
                let q = omsi_geometry::skewed_point(c, s, a.x, 0.0).0.truncate();
                if out.last().map_or(true, |l: &DVec2| (*l - q).length() > 0.05) {
                    out.push(q);
                }
            }
        }
        if ia > ib {
            out.reverse();
        }
        Some(out)
    }

    /// The outline of the surface being drawn: its corners, the road edges between two on
    /// them put in (`edge_link`), and `more` after the last corner.
    pub fn surface_outline(&self, more: Option<(DVec2, Vec<EdgeRef>)>, closed: bool) -> Vec<DVec2> {
        let none = Vec::new();
        let mut c: Vec<(DVec2, Vec<EdgeRef>)> = self.poly_pts.iter().zip(self.poly_edges.iter().chain(std::iter::repeat(&none))).map(|(p, e)| (p.truncate(), e.clone())).collect();
        if let Some(m) = more {
            c.push(m);
        }
        let mut out = Vec::new();
        let n = c.len();
        for i in 0..n {
            out.push(c[i].0);
            if i + 1 == n && !closed {
                break;
            }
            let j = (i + 1) % n;
            if let Some(mid) = self.edge_link(&c[i], &c[j]) {
                out.extend(mid);
            }
        }
        out
    }
}

/// A place on a road's edge: the spline, how far right of its line the edge is (m), and how
/// far along.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeRef {
    pub tile: TileKey,
    pub id: i64,
    pub x: f64,
    pub s: f64,
}

/// How many pieces a spline's edge is followed in: a metre each, closer on a tight bend.
fn edge_steps(c: &omsi_geometry::SplineCurve) -> usize {
    let turn = if c.radius == 0.0 { 0.0 } else { (c.length / c.radius).abs().to_degrees() };
    (c.length.max(turn / 5.0)).ceil().clamp(1.0, 2000.0) as usize
}

/// Where the segments `a`-`b` and `c`-`d` cross: how far along each (0..1); None: they do not.
fn seg_cross(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Option<(f64, f64)> {
    let (r, s) = (b - a, d - c);
    let den = r.perp_dot(s);
    if den.abs() < 1e-12 {
        return None;
    }
    let t = (c - a).perp_dot(s) / den;
    let u = (c - a).perp_dot(r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

/// The part of the convex polygon `p` east of `x` (`east`) or west of it.
fn clip_x(p: &[DVec2], x: f64, east: bool) -> Vec<DVec2> {
    let keep = |q: DVec2| if east { q.x >= x } else { q.x <= x };
    let mut out = Vec::new();
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if keep(a) {
            out.push(a);
        }
        if keep(a) != keep(b) {
            let t = (x - a.x) / (b.x - a.x);
            out.push(DVec2::new(x, a.y + (b.y - a.y) * t));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_crossing_sides_meet_where_they_cross_and_parallel_or_short_ones_do_not() {
        let v = |x, y| DVec2::new(x, y);
        let (t, u) = seg_cross(v(0.0, 0.0), v(10.0, 0.0), v(4.0, -2.0), v(4.0, 6.0)).unwrap();
        assert!((t - 0.4).abs() < 1e-9 && (u - 0.25).abs() < 1e-9);
        assert!(seg_cross(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 1.0), v(10.0, 1.0)).is_none());
        assert!(seg_cross(v(0.0, 0.0), v(3.0, 0.0), v(4.0, -2.0), v(4.0, 6.0)).is_none());
    }

    /// A strip from `a` to `b`, `w` m wide, as two triangles.
    fn strip(a: DVec2, b: DVec2, w: f64) -> [[DVec2; 3]; 2] {
        let n = (b - a).normalize().perp() * (w / 2.0);
        [[a - n, b - n, b + n], [a - n, b + n, a + n]]
    }

    /// Four roads round a block 60 × 40 m (inside their edges 52 × 32), their ends not quite
    /// meeting at one corner.
    fn block() -> Vec<[DVec2; 3]> {
        let (w, h) = (60.0, 40.0);
        let mut v = Vec::new();
        v.extend(strip(DVec2::new(-4.0, 0.0), DVec2::new(w + 4.0, 0.0), 8.0));
        v.extend(strip(DVec2::new(w, -4.0), DVec2::new(w, h + 4.0), 8.0));
        v.extend(strip(DVec2::new(w + 4.0, h), DVec2::new(-4.0, h), 8.0));
        // (stops a hand's breadth short of the first)
        v.extend(strip(DVec2::new(0.0, h + 4.0), DVec2::new(0.0, 4.1), 8.0));
        v
    }

    #[test]
    fn the_ground_a_block_of_roads_closes_in_is_found_up_to_their_edges() {
        let walls = block();
        let a = area_round(DVec2::new(30.0, 20.0), &walls, 100.0, 0.3, 2.5).expect("closed in");
        assert_eq!(a.rings.len(), 1, "no holes");
        let want = 52.0 * 32.0;
        assert!((a.size() - want).abs() < want * 0.03, "{} m² for {want}", a.size());
        // (the outline lies along the roads' edges, within a cell or so)
        for p in &a.rings[0] {
            let off = [(p.x - 4.0).abs(), (p.x - 56.0).abs(), (p.y - 4.0).abs(), (p.y - 36.0).abs()].into_iter().fold(f64::MAX, f64::min);
            assert!(off < 0.45, "{p} is {off} m off the edges");
        }
        let (pts, tris) = area_triangles(&a);
        let sum: f64 = tris.iter().map(|t| (pts[t[1]] - pts[t[0]]).perp_dot(pts[t[2]] - pts[t[0]]) * 0.5).sum();
        assert!(tris.iter().all(|t| (pts[t[1]] - pts[t[0]]).perp_dot(pts[t[2]] - pts[t[0]]) > 0.0), "all face up");
        assert!((sum - a.size()).abs() < 1.0, "the triangles cover it: {sum} for {}", a.size());
        assert!(pts.len() > a.rings[0].len() + 50, "points inside to follow the ground by");
    }

    #[test]
    fn ground_the_roads_leave_open_or_a_click_on_a_road_finds_none() {
        let walls = block();
        assert_eq!(area_round(DVec2::new(30.0, 0.0), &walls, 100.0, 0.3, 2.5).err(), Some(Why::OnRoad));
        assert_eq!(area_round(DVec2::new(30.0, -20.0), &walls, 100.0, 0.3, 2.5).err(), Some(Why::Open));
        // (one road taken away: open)
        assert_eq!(area_round(DVec2::new(30.0, 20.0), &walls[2..], 100.0, 0.3, 2.5).err(), Some(Why::Open));
    }

    #[test]
    fn a_roundabouts_middle_inside_the_block_is_left_as_a_hole() {
        let mut walls = block();
        // (a little square of road in the middle)
        for (a, b) in [((25.0, 15.0), (35.0, 15.0)), ((35.0, 15.0), (35.0, 25.0)), ((35.0, 25.0), (25.0, 25.0)), ((25.0, 25.0), (25.0, 15.0))] {
            walls.extend(strip(DVec2::new(a.0, a.1), DVec2::new(b.0, b.1), 2.0));
        }
        let a = area_round(DVec2::new(10.0, 10.0), &walls, 100.0, 0.3, 2.5).unwrap();
        assert_eq!(a.rings.len(), 2, "the outline and the hole round the square");
        assert!(signed_area(&a.rings[1]) < 0.0, "a hole runs the other way");
        assert!(!a.contains(DVec2::new(30.0, 20.0)), "the square's middle is not in it");
    }

    #[test]
    fn a_polygon_off_the_roads_is_laid_as_drawn_and_one_over_a_road_is_cut_back_to_its_edge() {
        // (drawn clockwise: it is turned round)
        let square = [DVec2::new(0.0, 0.0), DVec2::new(0.0, 20.0), DVec2::new(20.0, 20.0), DVec2::new(20.0, 0.0)];
        let a = area_in_polygon(&square, &[], 2.5).unwrap();
        assert_eq!(a.rings.len(), 1);
        assert!((a.size() - 400.0).abs() < 1e-6, "as drawn: {}", a.size());
        assert!(a.rings[0].iter().all(|p| square.contains(p)), "its own corners");
        // a road 6 m wide along x = 20, over the polygon's east side
        let road = strip(DVec2::new(20.0, -50.0), DVec2::new(20.0, 50.0), 6.0);
        let a = area_in_polygon(&square, &road, 2.5).unwrap();
        assert!((a.size() - 340.0).abs() < 4.0, "cut back to the road's edge at x = 17: {}", a.size());
        assert!(a.rings.iter().flatten().all(|p| p.x <= 17.2), "nothing on the road");
        assert!(!a.contains(DVec2::new(18.0, 10.0)) && a.contains(DVec2::new(16.0, 10.0)));
        // (all of it on the road: nothing left)
        let wide = strip(DVec2::new(10.0, -50.0), DVec2::new(10.0, 50.0), 40.0);
        assert!(area_in_polygon(&square, &wide, 2.5).is_none());
    }

    #[test]
    fn a_triangle_cut_into_strips_keeps_its_area() {
        let tri = [DVec2::new(0.3, 0.0), DVec2::new(7.9, 1.0), DVec2::new(2.0, 6.0)];
        let whole = signed_area(&tri);
        let mut sum = 0.0;
        for k in 0..4 {
            let (a, b) = (k as f64 * 2.5, (k + 1) as f64 * 2.5);
            let piece = clip_x(&clip_x(&tri, a, true), b, false);
            assert!(piece.iter().all(|p| p.x >= a - 1e-9 && p.x <= b + 1e-9));
            if piece.len() >= 3 {
                sum += signed_area(&piece);
            }
        }
        assert!((sum - whole).abs() < 1e-9, "{sum} of {whole}");
    }

    #[test]
    fn a_road_picture_names_the_part_of_it_repeated() {
        let dir = std::env::temp_dir().join("om_surface_look");
        std::fs::create_dir_all(&dir).unwrap();
        let pic = dir.join("Path.bmp");
        std::fs::write(&pic, b"x").unwrap();
        let key = format!("tex:0.323,0.945,2.850,5.000:{}", pic.display());
        let t = look_tex(Path::new("."), &key).unwrap();
        assert!(t.partial() && (t.across - 2.85).abs() < 1e-9 && (t.along - 5.0).abs() < 1e-9);
        assert_eq!(t.texture.as_deref(), Some(pic.as_path()));
        assert_eq!(t.name, "Path");
        let g = look_tex(Path::new("."), "grass").unwrap();
        assert!(!g.partial());
        assert!(look_tex(Path::new("."), "tex:1,2:x").is_none());
    }
}
