//! Render geometry stays separate from simulation topology. Each side of a
//! boundary reads the same samples in opposite order, including for picking.
use crate::{
    gen::Rng,
    map::{GameMap, MapIndex, Province},
    mesh::{self, MapMeshes},
    politics::Politics,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    Overview,
    Region,
    Local,
}

impl Detail {
    const REGION_START: f32 = 0.7;
    const LOCAL_START: f32 = 2.8;

    // The finer layer starts exactly on its parent's contour. Complete
    // the transition over the next 50% of zoom, in either direction.
    pub fn blend(scale: f32) -> f32 {
        let start = match Self::at(scale) {
            Self::Overview => return 1.,
            Self::Region => Self::REGION_START,
            Self::Local => Self::LOCAL_START,
        };
        let t = ((scale - start) * 2. / start).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    pub fn at(scale: f32) -> Self {
        if scale < Self::REGION_START {
            Self::Overview
        } else if scale < Self::LOCAL_START {
            Self::Region
        } else {
            Self::Local
        }
    }
    pub fn segments(self) -> usize {
        match self {
            Self::Overview => 1,
            Self::Region => 2,
            Self::Local => 6,
        }
    }
}

// Weighted sums give bit-identical shared points in either winding.
pub(crate) fn parent(points: &[Point], i: usize, detail: Detail) -> Point {
    let stride = match detail {
        Detail::Overview => 1,
        Detail::Region => 2,
        Detail::Local => 3,
    };
    let k = i % stride;
    if k == 0 {
        return points[i];
    }
    let a = points[i - k];
    let b = points[(i - k + stride) % points.len()];
    std::array::from_fn(|j| (a[j] * (stride - k) as f32 + b[j] * k as f32) / stride as f32)
}

pub fn contour_point(points: &[Point], i: usize, scale: f32) -> Point {
    let t = Detail::blend(scale);
    if t == 1. {
        return points[i];
    }
    let a = parent(points, i, Detail::at(scale));
    std::array::from_fn(|j| a[j] * (1. - t) + points[i][j] * t)
}

pub struct Layer {
    pub map: GameMap,
    pub index: MapIndex,
    pub meshes: MapMeshes,
}
impl Layer {
    pub fn pick(&self, x: f32, y: f32, scale: f32) -> Option<u32> {
        if Detail::blend(scale) == 1. {
            return self.index.province_at(&self.map, x, y);
        }
        self.index.pick_with(&self.map, x, y, |points| {
            crate::map::contains_point(x, y, points.len(), |i| contour_point(points, i, scale))
        })
    }

    pub fn new(map: GameMap, world: Option<&Politics>, detail: Detail) -> Self {
        let meshes = mesh::build_level(&map, world, detail);
        let index = map.index();
        Self { map, index, meshes }
    }
}

type Point = [f32; 2];

use crate::map::clearance;

pub use crate::map::convex;

pub fn refine(map: &mut GameMap, world: &Politics, seed: u64) -> [GameMap; 2] {
    for p in &mut map.provinces {
        if let Err(e) = world.topology.project(p) {
            eprintln!("Провинция {}: {e}", p.id);
        }
    }
    let centers: HashMap<_, _> = map
        .provinces
        .iter()
        .filter(|p| !p.complex() && convex(&p.points))
        .map(|p| {
            let n = p.points.len() as f32;
            let sum = p
                .points
                .iter()
                .fold([0., 0.], |s, p| [s[0] + p[0], s[1] + p[1]]);
            (p.id, [sum[0] / n, sum[1] / n])
        })
        .collect();
    let mut curves = HashMap::new();
    for p in &map.provinces {
        for (i, &a) in p.points.iter().enumerate() {
            let Some((other, _)) = world.opposite(p.id, i) else {
                continue;
            };
            if p.id >= other {
                continue;
            }
            let (Some(&c), Some(&d)) = (centers.get(&p.id), centers.get(&other)) else {
                continue;
            };
            let b = p.points[(i + 1) % p.points.len()];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            if len < 0.01 {
                continue;
            }
            let mut rng =
                Rng::new(seed ^ ((p.id as u64) << 32) ^ other as u64 ^ (i as u64).rotate_left(17));
            let amplitude = clearance(a, b, c)
                .min(clearance(a, b, d))
                .min(len * 0.16)
                .min(
                    if world.geography.connection(p.id, other)
                        == crate::geography::Connection::Coast
                    {
                        10.
                    } else {
                        4.
                    },
                );
            let bend = rng.next_range(-0.65, 0.65);
            let mut samples: [Point; 5] = std::array::from_fn(|j| {
                let t = (j + 1) as f32 / 6.;
                let offset =
                    (bend + rng.next_range(-0.34, 0.34)) * amplitude * 2. * t.min(1. - t) / len;
                [a[0] + t * dx - offset * dy, a[1] + t * dy + offset * dx]
            });
            // A fan anchored at either cell center must keep its winding
            // throughout the morph. All displacements are perpendicular to AB,
            // so signed triangle area varies linearly between the two levels.
            for _ in 0..12 {
                let chain = [
                    a, samples[0], samples[1], samples[2], samples[3], samples[4], b,
                ];
                if chain.windows(2).all(|pair| {
                    [c, d].iter().all(|center| {
                        let side = |u: Point, v: Point| {
                            (v[0] - u[0]) * (center[1] - u[1]) - (v[1] - u[1]) * (center[0] - u[0])
                        };
                        side(pair[0], pair[1]) * side(a, b) >= 0.
                    })
                }) {
                    break;
                }
                for (j, p) in samples.iter_mut().enumerate() {
                    let t = (j + 1) as f32 / 6.;
                    *p = [(p[0] + a[0] + dx * t) * 0.5, (p[1] + a[1] + dy * t) * 0.5];
                }
            }
            curves.insert((p.id, i), (a, samples));
        }
    }
    [Detail::Region, Detail::Local].map(|detail| {
        let n = detail.segments();
        let provinces = map
            .provinces
            .iter()
            .map(|p| {
                if p.complex() {
                    return p.clone();
                }
                let mut points = Vec::with_capacity(n * p.points.len());
                for (i, &a) in p.points.iter().enumerate() {
                    points.push(a);
                    let b = p.points[(i + 1) % p.points.len()];
                    let key = (p.id, i);
                    let source = world.opposite(p.id, i).map_or(key, |pair| key.min(pair));
                    if let Some((start, samples)) = curves.get(&source) {
                        if n == 2 {
                            points.push(samples[2])
                        } else if *start == a {
                            points.extend(samples)
                        } else {
                            points.extend(samples.iter().rev())
                        }
                    } else {
                        for j in 1..n {
                            let t = j as f32 / n as f32;
                            points.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                        }
                    }
                }
                Province {
                    holes: vec![],
                    parts: vec![],
                    id: p.id,
                    name: p.name.clone(),
                    color: p.color,
                    points,
                }
            })
            .collect();
        GameMap {
            width: map.width,
            height: map.height,
            provinces,
        }
    })
}
