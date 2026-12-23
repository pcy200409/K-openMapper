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
}

impl Area {
    pub fn contains(&self, p: DVec2) -> bool {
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

/// The ground round `click` that the wall triangles `walls` close in, looked for `reach` m
/// out on a grid of `cell` m; its points inside on the map's own lattice `lattice` m apart
/// (where the ground has its heights).
pub(crate) fn area_round(click: DVec2, walls: &[[DVec2; 3]], reach: f64, cell: f64, lattice: f64) -> Result<Area, Why> {
    let n = (2.0 * reach / cell).ceil() as usize;
    let org = click - DVec2::splat(reach);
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
    // (a cell more round every wall, so a hair's gap where a road meets a plate is shut)
    let grow = |src: &[bool], keep_out: &[bool]| -> Vec<bool> {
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
    };
    let none = vec![false; n * n];
    let shut = grow(&wall, &none);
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
    let region = grow(&region, &wall);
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
    let outer = rings.iter().enumerate().max_by(|a, b| signed_area(a.1).total_cmp(&signed_area(b.1))).map(|(i, _)| i).ok_or(Why::OnRoad)?;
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
    Ok(Area { rings, inner, org, cell, n, region })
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

    /// Lay a surface of `kind` over the ground the roads close in round `at`: an object of
    /// its own (in the map's openMapper folder, its texture beside it), on the ground, one
    /// undo step. What it is, else why not.
    pub fn fill_surface(&mut self, assets: &mut Assets, roots: &crate::install::Roots, at: DVec2, kind: SurfaceKind) -> Result<Sel, String> {
        if self.doc.is_none() {
            return Err(String::new());
        }
        let walls = self.surface_walls(assets, at, 300.0);
        // (the ground's own points, and between them where they are far apart)
        let doc = self.doc.as_ref().unwrap();
        let ground_cell = doc.tiles.values().next().map_or(5.0, |t| crate::doc::tile_size() / t.terrain.cells.max(1) as f64);
        let lattice = ground_cell / (ground_cell / STEP).ceil().max(1.0);
        let area = area_round(at, &walls, 300.0, 0.3, lattice).map_err(|w| {
            match w {
                Why::OnRoad => tr("That is a road: click on the ground between the roads", "Это дорога: кликните по земле между дорогами"),
                Why::Open => tr("The roads do not close the ground in there (or it is more than 600 m across)", "Дороги не замыкают здесь землю (или она шире 600 м)"),
            }
            .to_string()
        })?;
        let (pts, tris) = area_triangles(&area);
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
        let scale = kind.scale() as f64;
        let idx: Vec<u32> = pts.iter().map(|p| mesh.add_vertex((p.extend(doc.ground(*p) + LIFT) - origin).as_vec3())).collect();
        // (the texture by where it lies on the map, so two surfaces side by side run on)
        let uv = |p: DVec2| glam::Vec2::new((p.x / scale).rem_euclid(1024.0) as f32, (p.y / scale).rem_euclid(1024.0) as f32);
        for t in &tris {
            mesh.add_face(t.iter().map(|&i| idx[i]).collect(), t.iter().map(|&i| uv(pts[i])).collect(), 0);
        }
        let map = doc.dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "Shared".into());
        let rel = crate::editable::new_rel(roots, &map, &format!("Surface_{}", kind.key()));
        let (dir, _) = crate::editable::folder_of(roots, &rel);
        let texture = surface_texture(&roots.omsi, kind).and_then(|f| {
            let name = f.file_name()?.to_string_lossy().to_string();
            std::fs::create_dir_all(dir.join("texture")).ok()?;
            std::fs::copy(&f, dir.join("texture").join(&name)).ok()?;
            for ext in ["cfg", "surf"] {
                let side = PathBuf::from(format!("{}.{ext}", f.display()));
                if side.is_file() {
                    let _ = std::fs::copy(&side, dir.join("texture").join(format!("{name}.{ext}")));
                }
            }
            Some(name)
        });
        let c = kind.colour();
        let material = openmapper_mesh::Material {
            name: kind.key().into(),
            color: if texture.is_some() { [1.0; 4] } else { [c[0], c[1], c[2], 1.0] },
            texture,
            specular: [0.0; 3],
            ..Default::default()
        };
        let src = crate::editable::Source {
            name: format!("Surface ({})", kind.key()),
            model: openmapper_mesh::Model { parts: vec![openmapper_mesh::Part::new("Surface", mesh)], materials: vec![material] },
            abs_height: true,
            extra: "[surface]\n".into(),
            ..Default::default()
        };
        crate::editable::save(roots, &rel, &src).map_err(|e| e.to_string())?;
        let k = tile_of(mid);
        let doc = self.doc.as_mut().unwrap();
        if !doc.tiles.contains_key(&k) {
            return Err(tr("The surface lies outside the map", "Поверхность вне карты").into());
        }
        self.history.begin(tr("Fill a surface", "Заполнить поверхность"));
        self.history.touch_tile(doc, k);
        let id = doc.new_id();
        let org = tile_origin(k);
        let t = doc.tiles.get_mut(&k).unwrap();
        t.tile.objects.push(omsi_map::MapObject { file: rel, id, pos: [origin.x - org.x, origin.y - org.y, origin.z], rot: [0.0; 3], ..Default::default() });
        t.touch_content();
        self.history.commit();
        let sel = Sel::Object(k, id);
        self.select(Some(sel));
        self.toast(format!("{} {} ({:.0} m²)", tr("Surface laid:", "Поверхность уложена:"), kind.label(), area.size()));
        Ok(sel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
