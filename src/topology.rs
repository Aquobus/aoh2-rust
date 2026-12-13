//! Stable handles within one editable map. A side is numbered in RON order:
//! main outline, its holes, then each additional outline and its holes.
use crate::map::{point_in_polygon, GameMap, Point, Province, Ring};
use std::collections::{HashMap, HashSet};

pub type VertexId = usize;
pub type EdgeId = usize;
type Side = (u32, usize);
type Key = [u32; 2];

#[derive(Debug, PartialEq)]
struct Vertex {
    point: Point,
    incidents: Vec<u32>,
}
#[derive(Debug, PartialEq)]
pub struct Edge {
    pub ends: [VertexId; 2],
    pub first: Side,
    pub second: Option<Side>,
}
#[derive(Debug, PartialEq)]
struct Face {
    slot: usize,
    // Vertex at the start of the directed edge and the shared edge ID.
    sides: Vec<(VertexId, EdgeId)>,
    neighbors: Vec<u32>,
    lengths: Vec<usize>,
}
#[derive(Debug, PartialEq)]
pub struct Topology {
    vertices: Vec<Vertex>,
    edges: Vec<Edge>,
    faces: HashMap<u32, Face>,
    size: Point,
}

fn key(p: Point) -> Key {
    p.map(|x| if x == 0. { 0 } else { x.to_bits() })
}
fn root(mut k: Key, links: &HashMap<Key, Key>) -> Key {
    while let Some(&next) = links.get(&k) {
        k = next
    }
    k
}

// Legacy caches round the ends of the same Voronoi segment independently.
// Only weld a pair when both ends match, never a single nearby point.
fn aliases(map: &GameMap) -> HashMap<Key, Key> {
    let mut links = HashMap::new();
    type Candidate = (u32, Point, Point);
    let mut buckets: HashMap<(i64, i64), Vec<Candidate>> = HashMap::new();
    let tolerance = (map.width.max(map.height) * 0.00004).min(1.);
    let distance = |a: Point, b: Point| (a[0] - b[0]).hypot(a[1] - b[1]);
    for p in &map.provinces {
        for ring in p.rings() {
            for (i, &a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let eps = tolerance.min(distance(a, b) * 0.2);
                let [x, y] = [0, 1].map(|j| ((a[j] + b[j]) * 0.5).floor() as i64);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        if let Some(list) =
                            buckets.get(&(x.saturating_add(dx), y.saturating_add(dy)))
                        {
                            for &(id, c, d) in list {
                                if p.id == id || (a == c && b == d) || (a == d && b == c) {
                                    continue;
                                }
                                let pair = if distance(a, c) <= eps && distance(b, d) <= eps {
                                    [c, d]
                                } else if distance(a, d) <= eps && distance(b, c) <= eps {
                                    [d, c]
                                } else {
                                    continue;
                                };
                                for (u, v) in [a, b].into_iter().zip(pair) {
                                    let x = root(key(u), &links);
                                    let y = root(key(v), &links);
                                    if x != y {
                                        links.insert(x.max(y), x.min(y));
                                    }
                                }
                            }
                        }
                    }
                }
                buckets.entry((x, y)).or_default().push((p.id, a, b));
            }
        }
    }
    links
}

impl Topology {
    pub fn build(map: &GameMap) -> Result<Self, &'static str> {
        let size = [map.width, map.height];
        if map.provinces.is_empty() || size.iter().any(|x| !x.is_finite() || *x <= 0.) {
            return Err("Пустая карта или неверный размер");
        }
        let mut topo = Self {
            vertices: vec![],
            edges: vec![],
            faces: HashMap::new(),
            size,
        };
        let links = aliases(map);
        let mut vertices = HashMap::new();
        let mut edges = HashMap::new();
        for (slot, p) in map.provinces.iter().enumerate() {
            let mut face = Face {
                slot,
                sides: vec![],
                neighbors: vec![],
                lengths: vec![],
            };
            for ring in p.rings() {
                if ring.len() < 3 {
                    return Err("В контуре меньше трёх точек");
                }
                face.lengths.push(ring.len());
                let mut ids = Vec::with_capacity(ring.len());
                for &pt in ring {
                    if !topo.in_bounds(pt) {
                        return Err("Вершина вне карты");
                    }
                    let k = root(key(pt), &links);
                    let v = *vertices.entry(k).or_insert_with(|| {
                        topo.vertices.push(Vertex {
                            point: k.map(f32::from_bits),
                            incidents: vec![],
                        });
                        topo.vertices.len() - 1
                    });
                    let uses = &mut topo.vertices[v].incidents;
                    if uses.last() == Some(&p.id) {
                        return Err("Повтор вершины внутри провинции");
                    }
                    uses.push(p.id);
                    ids.push(v);
                }
                for (i, &v) in ids.iter().enumerate() {
                    let end = ids[(i + 1) % ids.len()];
                    let pair = (v.min(end), v.max(end));
                    let side = (p.id, face.sides.len());
                    let edge = match edges.get(&pair) {
                        Some(&idx) => {
                            let edge: &mut Edge = &mut topo.edges[idx];
                            if edge.second.replace(side).is_some() {
                                return Err("У ребра больше двух провинций");
                            }
                            face.neighbors.push(edge.first.0);
                            if let Some(other) = topo.faces.get_mut(&edge.first.0) {
                                other.neighbors.push(p.id)
                            }
                            idx
                        }
                        None => {
                            let idx = topo.edges.len();
                            topo.edges.push(Edge {
                                ends: [v, end],
                                first: side,
                                second: None,
                            });
                            edges.insert(pair, idx);
                            idx
                        }
                    };
                    face.sides.push((v, edge));
                }
            }
            if topo.faces.insert(p.id, face).is_some() {
                return Err("Повтор ID провинции");
            }
        }
        for f in topo.faces.values_mut() {
            f.neighbors.sort_unstable();
            f.neighbors.dedup();
        }
        let mut welded = HashMap::new();
        if !links.is_empty() {
            for p in &map.provinces {
                if p.rings().flatten().any(|&v| links.contains_key(&key(v))) {
                    let mut copy = p.clone();
                    topo.project(&mut copy)?;
                    welded.insert(p.id, copy);
                }
            }
        }
        validate(map.provinces.iter().map(|p| welded.get(&p.id).unwrap_or(p)))?;
        Ok(topo)
    }

    fn in_bounds(&self, p: Point) -> bool {
        (0.0..=self.size[0]).contains(&p[0]) && (0.0..=self.size[1]).contains(&p[1])
    }
    pub fn point(&self, id: VertexId) -> Option<Point> {
        self.vertices.get(id).map(|v| v.point)
    }
    pub fn province_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.faces.keys().copied()
    }
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
    pub fn side(&self, id: u32, index: usize) -> Option<(VertexId, EdgeId)> {
        self.faces.get(&id)?.sides.get(index).copied()
    }
    /// Relax the coastline towards each pair of adjacent shore points.
    /// Only accept a move when the three incident cells keep their winding.
    pub(crate) fn soften_coast(&mut self, land: &HashSet<u32>) {
        let mut coast = vec![[None; 2]; self.vertices.len()];
        for e in &self.edges {
            let Some((id, _)) = e.second else { continue };
            if land.contains(&id) == land.contains(&e.first.0) {
                continue;
            }
            for [v, w] in [e.ends, [e.ends[1], e.ends[0]]] {
                let slot = usize::from(coast[v][0].is_some());
                coast[v][slot] = Some(self.vertices[w].point);
            }
        }
        for (v, pair) in coast.into_iter().enumerate() {
            let [Some(u), Some(w)] = pair else { continue };
            if self.vertices[v].incidents.len() != 3 {
                continue;
            }
            let from = self.vertices[v].point;
            let to = [u[0].midpoint(w[0]), u[1].midpoint(w[1])];
            let length = (to[0] - from[0]).hypot(to[1] - from[1]);
            for amount in [0.58, 0.29, 0.145, 0.07] {
                let target = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * amount);
                let safe = self.vertices[v].incidents.iter().all(|id| {
                    let face = &self.faces[id];
                    if face.lengths.len() != 1 {
                        return false;
                    }
                    let ring = &face.sides;
                    let len = ring.len();
                    let Some(k) = ring.iter().position(|&(start, _)| start == v) else {
                        return false;
                    };
                    let at = |i: usize| self.vertices[ring[i % len].0].point;
                    let (a, b, c, d) = (at(k + len - 2), at(k + len - 1), at(k + 1), at(k + 2));
                    let sign = side(b, from, c).signum();
                    let near = (a[0] - from[0]).hypot(a[1] - from[1]);
                    length * amount < near
                        && [side(a, b, target), side(b, target, c), side(target, c, d)]
                            .into_iter()
                            .all(|s| s * sign > 0.)
                });
                if safe {
                    self.vertices[v].point = target;
                    break;
                }
            }
        }
    }

    // The clipped Voronoi cells on opposite sides have different breakpoints.
    // Connect intervals of positive overlap without welding unrelated vertices.
    pub(crate) fn join_meridian(&mut self) {
        let mut west = vec![];
        let mut east = vec![];
        for e in &self.edges {
            if e.second.is_some() {
                continue;
            }
            let [a, b] = e.ends.map(|v| self.vertices[v].point);
            if a[0] != b[0] {
                continue;
            }
            let span = (a[1].min(b[1]), a[1].max(b[1]), e.first.0);
            if a[0] == 0. {
                west.push(span)
            }
            if a[0] == self.size[0] {
                east.push(span)
            }
        }
        west.sort_by(|a, b| a.0.total_cmp(&b.0));
        east.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut i, mut j) = (0, 0);
        while i < west.len() && j < east.len() {
            let (lo, hi, a) = west[i];
            let (bottom, top, b) = east[j];
            if a != b && lo.max(bottom) < hi.min(top) {
                for (id, neighbor) in [(a, b), (b, a)] {
                    if let Some(face) = self.faces.get_mut(&id) {
                        if let Err(k) = face.neighbors.binary_search(&neighbor) {
                            face.neighbors.insert(k, neighbor);
                        }
                    }
                }
            }
            if hi <= top {
                i += 1
            }
            if top <= hi {
                j += 1
            }
        }
    }

    pub fn neighbors(&self, id: u32) -> &[u32] {
        self.faces.get(&id).map_or(&[], |f| &f.neighbors)
    }
    pub fn opposite(&self, id: u32, index: usize) -> Option<Side> {
        let (_, e) = self.side(id, index)?;
        let edge = &self.edges[e];
        if edge.first.0 == id {
            edge.second
        } else {
            Some(edge.first)
        }
    }

    pub fn project(&self, p: &mut Province) -> Result<(), &'static str> {
        let f = self.faces.get(&p.id).ok_or("Неизвестная провинция")?;
        if !p.rings().map(Vec::len).eq(f.lengths.iter().copied()) {
            return Err("Контуры не соответствуют топологии");
        }
        for (pt, &(v, _)) in p.rings_mut().flatten().zip(&f.sides) {
            *pt = self.vertices[v].point;
        }
        Ok(())
    }

    /// Update the source contours atomically. Callers invalidate derived tiles
    /// and picking indexes for the returned province IDs.
    pub fn move_vertex(
        &mut self,
        map: &mut GameMap,
        v: VertexId,
        target: Point,
    ) -> Result<Vec<u32>, &'static str> {
        if !self.in_bounds(target) || self.size != [map.width, map.height] {
            return Err("Неверные координаты или размер карты");
        }
        let vertex = self.vertices.get(v).ok_or("Неизвестная вершина")?;
        if vertex.point == target {
            return Ok(vec![]);
        }
        if self.vertices.iter().any(|w| w.point == target) {
            return Err("Слияние вершин требует отдельной операции");
        }
        let affected = vertex.incidents.clone();
        let mut changes = Vec::new();
        for &id in &affected {
            let face = &self.faces[&id];
            let mut p = map
                .provinces
                .get(face.slot)
                .filter(|p| p.id == id)
                .ok_or("Карта не соответствует топологии")?
                .clone();
            self.project(&mut p)?;
            for (pt, &(start, _)) in p.rings_mut().flatten().zip(&face.sides) {
                if start == v {
                    *pt = target
                }
            }
            check_province(&p)?;
            changes.push((face.slot, p));
        }
        for (i, (_, p)) in changes.iter().enumerate() {
            let bounds = bbox(p);
            for (_, q) in &changes[..i] {
                check_pair(p, q)?
            }
            for q in &map.provinces {
                if !affected.contains(&q.id) && touch(bounds, bbox(q)) {
                    check_pair(p, q)?
                }
            }
        }
        for (slot, p) in changes {
            map.provinces[slot] = p
        }
        self.vertices[v].point = target;
        Ok(affected)
    }
}

fn segments(r: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    r.iter().copied().zip(r.iter().copied().cycle().skip(1))
}
fn side(a: Point, b: Point, c: Point) -> f64 {
    let [x, y] = a.map(f64::from);
    (b[0] as f64 - x) * (c[1] as f64 - y) - (b[1] as f64 - y) * (c[0] as f64 - x)
}
fn area(r: &[Point]) -> f64 {
    segments(r).map(|(a, b)| side([0.; 2], a, b)).sum()
}
fn on(a: Point, b: Point, c: Point) -> bool {
    a[0].min(b[0]) <= c[0]
        && c[0] <= a[0].max(b[0])
        && a[1].min(b[1]) <= c[1]
        && c[1] <= a[1].max(b[1])
        && side(a, b, c) == 0.
}
fn crosses(a: Point, b: Point, c: Point, d: Point) -> bool {
    if a[0].max(b[0]) < c[0].min(d[0])
        || c[0].max(d[0]) < a[0].min(b[0])
        || a[1].max(b[1]) < c[1].min(d[1])
        || c[1].max(d[1]) < a[1].min(b[1])
    {
        return false;
    }
    if a == c || a == d || b == c || b == d {
        return (a != c && a != d && on(c, d, a))
            || (b != c && b != d && on(c, d, b))
            || (c != a && c != b && on(a, b, c))
            || (d != a && d != b && on(a, b, d));
    }
    side(a, b, c) * side(a, b, d) <= 0. && side(c, d, a) * side(c, d, b) <= 0.
}

fn check_province(p: &Province) -> Result<(), &'static str> {
    for (i, r) in p.rings().enumerate() {
        if area(r) == 0. {
            return Err("Нулевая площадь контура");
        }
        for (j, (a, b)) in segments(r).enumerate() {
            if segments(r).take(j).any(|(c, d)| crosses(a, b, c, d)) {
                return Err("Самопересечение контура");
            }
            if p.rings()
                .take(i)
                .any(|q| segments(q).any(|(c, d)| crosses(a, b, c, d)))
            {
                return Err("Пересечение контуров провинции");
            }
        }
    }
    for (i, (r, holes)) in p.polygons().enumerate() {
        for (j, h) in holes.iter().enumerate() {
            if !point_in_polygon(h[0][0], h[0][1], r)
                || holes
                    .iter()
                    .enumerate()
                    .any(|(k, q)| j != k && point_in_polygon(h[0][0], h[0][1], q))
            {
                return Err("Отверстие вне внешнего контура или внутри другого отверстия");
            }
        }
        let [x, y] = r[0];
        if p.polygons().enumerate().any(|(k, (q, hs))| {
            k != i && point_in_polygon(x, y, q) && !hs.iter().any(|h| point_in_polygon(x, y, h))
        }) {
            return Err("Наложение частей провинции");
        }
    }
    Ok(())
}

fn inside(p: &Province, [x, y]: Point) -> bool {
    p.contains(x, y)
        && !p
            .rings()
            .any(|r| segments(r).any(|(a, b)| on(a, b, [x, y])))
}
fn boundaries(p: &Province) -> impl Iterator<Item = (&Ring, bool)> {
    p.polygons()
        .flat_map(|(r, h)| std::iter::once((r, false)).chain(h.iter().map(|q| (q, true))))
}
fn check_pair(p: &Province, q: &Province) -> Result<(), &'static str> {
    for (r, hole) in boundaries(p) {
        for (s, other_hole) in boundaries(q) {
            for (a, b) in segments(r) {
                for (c, d) in segments(s) {
                    if (a == c && b == d) || (a == d && b == c) {
                        let same_side = ((area(r) > 0.) ^ hole) == ((area(s) > 0.) ^ other_hole);
                        if same_side == (a == c) {
                            return Err("Наложение провинций у общего ребра");
                        }
                    } else if crosses(a, b, c, d) {
                        return Err("Границы пересекаются или разбиты на разные отрезки");
                    }
                }
            }
        }
    }
    for (a, b) in [(p, q), (q, p)] {
        for (ring, _) in a.polygons() {
            // A chord can pass through a different province even when
            // both ends coincide with existing junctions on its outline.
            for (u, v) in segments(ring) {
                if inside(b, u) {
                    return Err("Наложение провинций");
                }
                if b.rings().any(|r| {
                    r.contains(&u)
                        && r.contains(&v)
                        && !segments(r).any(|(x, y)| (x == u && y == v) || (x == v && y == u))
                }) {
                    let mid = [u[0].midpoint(v[0]), u[1].midpoint(v[1])];
                    if inside(b, mid) {
                        return Err("Ребро проходит внутри другой провинции");
                    }
                }
            }
        }
    }
    Ok(())
}

fn bbox(p: &Province) -> [f32; 4] {
    p.polygons()
        .flat_map(|(r, _)| r)
        .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, &[x, y]| {
            [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
        })
}
fn touch(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

// Sweep in x to avoid testing all pairs of provinces.
fn validate<'a>(provinces: impl Iterator<Item = &'a Province>) -> Result<(), &'static str> {
    let mut list: Vec<_> = provinces.map(|p| (bbox(p), p)).collect();
    list.sort_unstable_by(|(a, _), (b, _)| a[0].total_cmp(&b[0]));
    for (i, &(bounds, p)) in list.iter().enumerate() {
        check_province(p)?;
        for &(other, q) in &list[i + 1..] {
            if other[0] > bounds[2] {
                break;
            }
            if touch(bounds, other) {
                check_pair(p, q)?
            }
        }
    }
    Ok(())
}
