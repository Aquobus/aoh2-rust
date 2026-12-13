//! Terrain belongs to the map. Country assignment only sees land connections.
use crate::{
    gen::Rng,
    map::{GameMap, Point},
    topology::Topology,
};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    Mainland,
    Island,
    Sea,
    Ocean,
    Lake,
}

impl Terrain {
    pub fn land(self) -> bool {
        matches!(self, Self::Mainland | Self::Island)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Mainland => "Материк",
            Self::Island => "Остров",
            Self::Sea => "Море",
            Self::Ocean => "Океан",
            Self::Lake => "Озеро",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Land,
    Marine,
    InlandWater,
    Coast,
}

#[derive(Default, Debug, PartialEq)]
pub struct Geography {
    terrain: HashMap<u32, Terrain>,
    pub continents: usize,
    pub islands: usize,
    pub lakes: usize,
}

impl Geography {
    pub fn terrain(&self, id: u32) -> Terrain {
        self.terrain.get(&id).copied().unwrap_or(Terrain::Mainland)
    }
    pub fn wraps(&self) -> bool {
        !self.terrain.is_empty()
    }
    pub fn connection(&self, a: u32, b: u32) -> Connection {
        let (a, b) = (self.terrain(a), self.terrain(b));
        match (a.land(), b.land()) {
            (true, true) => Connection::Land,
            (false, false) if a == Terrain::Lake && b == Terrain::Lake => Connection::InlandWater,
            (false, false) => Connection::Marine,
            _ => Connection::Coast,
        }
    }

    pub(crate) fn generate(map: &mut GameMap, topology: &mut Topology, seed: u64) -> Self {
        let mut rng = Rng::new(seed ^ 0xf374_6821);
        let phase = rng.next_range(0., 512.);
        let mut land = HashSet::new();
        let mut rim = HashSet::new();
        for p in &map.provinces {
            let [x, y] = p.label_point();
            let at_edge = p
                .points
                .iter()
                .any(|&[x, y]| x == 0. || x == map.width || y == 0. || y == map.height);
            if at_edge {
                rim.insert(p.id);
            } else if elevation(2. * x / map.width, y / map.height, phase) > 0. {
                land.insert(p.id);
            }
        }
        // Keep the old format usable for small hand-authored fixtures.
        if land.is_empty() || rim.is_empty() {
            return Self::default();
        }
        let mut ids: Vec<_> = topology.province_ids().collect();
        ids.sort_unstable();
        // Carve a few basins with at least one full ring of surrounding land.
        let mut basins: Vec<_> = ids
            .iter()
            .copied()
            .filter(|id| {
                land.contains(id) && topology.neighbors(*id).iter().all(|n| land.contains(n))
            })
            .collect();
        for _ in 0..4 {
            if basins.is_empty() {
                break;
            }
            let i = (rng.next_u64() % basins.len() as u64) as usize;
            let id = basins.swap_remove(i);
            land.remove(&id);
            basins.retain(|n| !topology.neighbors(id).contains(n));
        }

        topology.soften_coast(&land);
        let mut result = Self::default();
        let mut seen = HashSet::new();
        for &start in &ids {
            if !seen.insert(start) {
                continue;
            }
            let is_land = land.contains(&start);
            let mut group = vec![start];
            let mut cursor = 0;
            while cursor < group.len() {
                for &n in topology.neighbors(group[cursor]) {
                    if land.contains(&n) == is_land && seen.insert(n) {
                        group.push(n)
                    }
                }
                cursor += 1;
            }
            let kind = if is_land {
                if group.len() * 40 >= ids.len() {
                    result.continents += 1;
                    Terrain::Mainland
                } else {
                    result.islands += 1;
                    Terrain::Island
                }
            } else if group.iter().any(|id| rim.contains(id)) {
                Terrain::Ocean
            } else {
                result.lakes += 1;
                Terrain::Lake
            };
            for id in group {
                result.terrain.insert(id, kind);
            }
        }

        // Coastal shelf depth is a graph distance. Lakes stay isolated.
        let mut depth = HashMap::new();
        let mut queue = VecDeque::new();
        for &id in &ids {
            if land.contains(&id) {
                depth.insert(id, 0usize);
                queue.push_back(id);
            }
        }
        while let Some(id) = queue.pop_front() {
            let next = depth[&id] + 1;
            for &n in topology.neighbors(id) {
                if let std::collections::hash_map::Entry::Vacant(slot) = depth.entry(n) {
                    slot.insert(next);
                    queue.push_back(n);
                }
            }
        }
        let shelf = ((ids.len() as f32 / 2000.).sqrt() * 2.).round().max(1.) as usize;
        for p in &mut map.provinces {
            if land.contains(&p.id) {
                continue;
            }
            let d = depth.get(&p.id).copied().unwrap_or(usize::MAX);
            if result.terrain(p.id) == Terrain::Lake {
                p.color = [0.095, 0.22, 0.30];
                p.name = format!("Озеро №{}", p.id);
            } else {
                if d <= shelf && !rim.contains(&p.id) {
                    result.terrain.insert(p.id, Terrain::Sea);
                }
                p.color = [0.055, 0.12, 0.18];
                p.name = format!("{} №{}", result.terrain(p.id).label(), p.id);
            }
        }
        result
    }
}

// Value noise sampled in the same units along both axes.
fn noise(x: f32, y: f32) -> f32 {
    let sample = |i: i32, j: i32| {
        let mut n = (i as u32).wrapping_mul(0x9e3779b9) ^ (j as u32).wrapping_mul(0x85ebca6b);
        n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
        n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
        (n ^ (n >> 16)) as f32 / u32::MAX as f32 * 2. - 1.
    };
    let (a, b) = (x.floor() as i32, y.floor() as i32);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t * t * (3. - 2. * t);
    let t = x - x.floor();
    mix(
        mix(sample(a, b), sample(a + 1, b), t),
        mix(sample(a, b + 1), sample(a + 1, b + 1), t),
        y - y.floor(),
    )
}

fn elevation(x: f32, y: f32, phase: f32) -> f32 {
    // Broad continental shelves and narrow island arcs, warped independently.
    let u = x + 0.105 * noise(x * 5. + phase, y * 5.) + 0.037 * noise(x * 15., y * 15. + phase);
    let v = y + 0.09 * noise(x * 5., y * 5. + phase) + 0.04 * noise(x * 14. + phase, y * 14.);
    let ellipse =
        |[a, b]: Point, rx: f32, ry: f32| 1. - ((u - a) / rx).powi(2) - ((v - b) / ry).powi(2);
    let mut h = ellipse([0.38, 0.30], 0.30, 0.21)
        .max(ellipse([0.52, 0.54], 0.125, 0.18))
        .max(ellipse([0.61, 0.715], 0.155, 0.19))
        .max(ellipse([1.32, 0.285], 0.47, 0.20))
        .max(ellipse([1.02, 0.53], 0.16, 0.235))
        .max(ellipse([1.52, 0.46], 0.155, 0.15))
        .max(ellipse([1.63, 0.79], 0.196, 0.115));
    for center in [
        [0.21, 0.66],
        [0.27, 0.72],
        [0.32, 0.79],
        [1.30, 0.61],
        [1.38, 0.66],
        [1.46, 0.70],
        [1.86, 0.37],
        [1.83, 0.45],
    ] {
        h = h.max(ellipse(center, 0.043, 0.036));
    }
    h + 0.32 * noise(17. * x + phase, 17. * y) + 0.22 * noise(31. * x, 31. * y + phase)
}

// A shared shoreline is sampled once, in the order of its first province.
// Each sample stays inside the wedge reserved for this edge by both cells.
pub(crate) fn coastlines(
    map: &mut GameMap,
    topology: &Topology,
    geo: &Geography,
    seed: u64,
) -> Result<(), &'static str> {
    let mut centers = HashMap::new();
    for p in &mut map.provinces {
        topology.project(p)?;
        if crate::map::convex(&p.points) {
            centers.insert(p.id, p.label_point());
        }
    }
    let mut shores = HashMap::new();
    for (index, e) in topology.edges().iter().enumerate() {
        let Some((other, _)) = e.second else { continue };
        if geo.connection(e.first.0, other) != Connection::Coast {
            continue;
        }
        let (Some(&c), Some(&d)) = (centers.get(&e.first.0), centers.get(&other)) else {
            continue;
        };
        let [Some(a), Some(b)] = e.ends.map(|v| topology.point(v)) else {
            continue;
        };
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        let count = (length / 7.).ceil().min(12.) as usize;
        if count < 2 {
            continue;
        }
        let room = crate::map::clearance(a, b, c)
            .min(crate::map::clearance(a, b, d))
            .min(length * 0.30);
        let mut rng = Rng::new(seed ^ index as u64);
        let bend = rng.next_range(-0.49, 0.49);
        let mut points = Vec::with_capacity(count - 1);
        for i in 1..count {
            let t = i as f32 / count as f32;
            let height = room * (bend + rng.next_range(-0.46, 0.46)) * 2. * t.min(1. - t) / length;
            points.push([a[0] + t * dx - height * dy, a[1] + t * dy + height * dx]);
        }
        shores.insert(index, points);
    }
    for p in &mut map.provinces {
        if !topology
            .neighbors(p.id)
            .iter()
            .any(|&n| geo.connection(p.id, n) == Connection::Coast)
        {
            continue;
        }
        let mut ring = Vec::with_capacity(p.points.len() * 3);
        for (i, &point) in p.points.iter().enumerate() {
            ring.push(point);
            let (v, edge) = topology.side(p.id, i).ok_or("Не найдено ребро побережья")?;
            if let Some(samples) = shores.get(&edge) {
                if topology.edges()[edge].ends[0] == v {
                    ring.extend(samples)
                } else {
                    ring.extend(samples.iter().rev())
                }
            }
        }
        p.points = ring;
    }
    Ok(())
}
