use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::gen;

pub type Point = [f32; 2];
pub type Ring = Vec<Point>;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Part {
    pub points: Ring,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Ring>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Province {
    pub id: u32,
    pub name: String,
    pub color: [f32; 3],
    /// Точки полигона [x, y] — обход по периметру.
    pub points: Ring,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Ring>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

impl Province {
    pub fn complex(&self) -> bool {
        !self.holes.is_empty() || !self.parts.is_empty()
    }
    pub fn polygons(&self) -> impl Iterator<Item = (&Ring, &[Ring])> {
        std::iter::once((&self.points, self.holes.as_slice()))
            .chain(self.parts.iter().map(|p| (&p.points, p.holes.as_slice())))
    }
    pub fn rings(&self) -> impl Iterator<Item = &Ring> {
        self.polygons()
            .flat_map(|(outer, holes)| std::iter::once(outer).chain(holes))
    }
    pub(crate) fn rings_mut(&mut self) -> impl Iterator<Item = &mut Ring> {
        std::iter::once(&mut self.points)
            .chain(&mut self.holes)
            .chain(
                self.parts
                    .iter_mut()
                    .flat_map(|p| std::iter::once(&mut p.points).chain(&mut p.holes)),
            )
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.polygons().any(|(outer, holes)| {
            point_in_polygon(x, y, outer) && !holes.iter().any(|h| point_in_polygon(x, y, h))
        })
    }

    /// The area centroid can lie in water or inside an enclave.
    pub fn label_point(&self) -> Point {
        let (c, _) = GameMap::centroid(&self.points);
        if self.contains(c[0], c[1]) {
            return c;
        }
        let mut largest = 0.;
        let mut label = c;
        for (outer, holes) in self.polygons() {
            let (flat, indices) = triangulate(outer, holes);
            for &[i, j, k] in indices.as_chunks::<3>().0 {
                let [a, b, c] = [i, j, k].map(|i| [flat[2 * i], flat[2 * i + 1]]);
                let area = ((a[0] - c[0]) * (b[1] - c[1]) - (a[1] - c[1]) * (b[0] - c[0])).abs();
                if area > largest {
                    largest = area;
                    label = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.);
                }
            }
        }
        label
    }
}

pub fn triangulate(outer: &[Point], holes: &[Ring]) -> (Vec<f32>, Vec<usize>) {
    let mut flat: Vec<_> = outer.iter().flatten().copied().collect();
    let mut starts = Vec::with_capacity(holes.len());
    for h in holes {
        starts.push(flat.len() / 2);
        flat.extend(h.iter().flatten().copied());
    }
    let indices = earcutr::earcut::<f32>(&flat, &starts, 2).unwrap_or_default();
    (flat, indices)
}

#[derive(Serialize, Deserialize)]
pub struct GameMap {
    pub width: f32,
    pub height: f32,
    pub provinces: Vec<Province>,
}

/// Равномерная сетка для быстрого поиска провинции под курсором.
/// Геометрию не хранит: слоты ссылаются на `GameMap::provinces`,
/// поэтому индекс валиден, пока карта не изменялась.
pub struct MapIndex {
    cell_size: f32,
    cells_w: usize,
    cells_h: usize,
    /// cell -> список id провинций, чей bbox пересекает ячейку
    cell_provinces: Vec<Vec<u32>>,
    /// id -> позиция в `GameMap::provinces` (иначе поиск был бы O(n) на кандидата)
    slot_by_id: HashMap<u32, usize>,
}

impl GameMap {
    pub fn index(&self) -> MapIndex {
        let cell_size = 128.0_f32;
        let cells_w = ((self.width / cell_size).ceil() as usize).max(1);
        let cells_h = ((self.height / cell_size).ceil() as usize).max(1);
        let mut cell_provinces = vec![Vec::new(); cells_w * cells_h];
        let mut slot_by_id = HashMap::with_capacity(self.provinces.len());

        for (slot, p) in self.provinces.iter().enumerate() {
            slot_by_id.insert(p.id, slot);
            for (outer, _) in p.polygons() {
                let mut minx = f32::MAX;
                let mut miny = f32::MAX;
                let mut maxx = f32::MIN;
                let mut maxy = f32::MIN;
                for pt in outer {
                    minx = minx.min(pt[0]);
                    miny = miny.min(pt[1]);
                    maxx = maxx.max(pt[0]);
                    maxy = maxy.max(pt[1]);
                }
                let x0 = (minx / cell_size).floor().max(0.0) as usize;
                let y0 = (miny / cell_size).floor().max(0.0) as usize;
                let x1 = (maxx / cell_size).floor().min((cells_w - 1) as f32) as usize;
                let y1 = (maxy / cell_size).floor().min((cells_h - 1) as f32) as usize;
                for cy in y0..=y1 {
                    for cx in x0..=x1 {
                        let ids = &mut cell_provinces[cy * cells_w + cx];
                        if ids.last() != Some(&p.id) {
                            ids.push(p.id);
                        }
                    }
                }
            }
        }
        MapIndex {
            cell_size,
            cells_w,
            cells_h,
            cell_provinces,
            slot_by_id,
        }
    }

    pub fn find(&self, id: u32) -> Option<&Province> {
        self.provinces.iter().find(|p| p.id == id)
    }

    pub fn centroid(points: &[[f32; 2]]) -> ([f32; 2], f32) {
        // Центр масс полигона + его площадь (для сортировки/отладки)
        let n = points.len();
        if n < 3 {
            return (points.first().copied().unwrap_or([0.0; 2]), 0.0);
        }
        let mut cx = 0.0;
        let mut cy = 0.0;
        let mut area2 = 0.0;
        for i in 0..n {
            let [x0, y0] = points[i];
            let [x1, y1] = points[(i + 1) % n];
            let cross = x0 * y1 - x1 * y0;
            area2 += cross;
            cx += (x0 + x1) * cross;
            cy += (y0 + y1) * cross;
        }
        if area2.abs() < 1e-6 {
            // вырожденный полигон — среднее арифметическое
            let sx: f32 = points.iter().map(|p| p[0]).sum();
            let sy: f32 = points.iter().map(|p| p[1]).sum();
            return ([sx / n as f32, sy / n as f32], 0.0);
        }
        (
            [cx / (3.0 * area2), cy / (3.0 * area2)],
            (area2.abs() / 2.0).abs(),
        )
    }
}

impl MapIndex {
    /// Возвращает id провинции под точкой или None.
    /// `map` — та же карта, для которой строился индекс.
    pub fn province_at(&self, map: &GameMap, x: f32, y: f32) -> Option<u32> {
        self.pick_with(map, x, y, |points| point_in_polygon(x, y, points))
    }

    pub(crate) fn pick_with(
        &self,
        map: &GameMap,
        x: f32,
        y: f32,
        contains: impl Fn(&[[f32; 2]]) -> bool,
    ) -> Option<u32> {
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let cx = (x / self.cell_size) as usize;
        let cy = (y / self.cell_size) as usize;
        if cx >= self.cells_w || cy >= self.cells_h {
            return None;
        }
        let ids = &self.cell_provinces[cy * self.cells_w + cx];
        // последняя добавленная — сверху по порядку отрисовки
        for &id in ids.iter().rev() {
            if let Some(&slot) = self.slot_by_id.get(&id) {
                let p = &map.provinces[slot];
                let hit = if p.complex() {
                    p.contains(x, y)
                } else {
                    contains(&p.points)
                };
                if hit {
                    return Some(p.id);
                }
            }
        }
        None
    }
}

/// Точка внутри полигона (ray casting).
pub fn point_in_polygon(x: f32, y: f32, poly: &[[f32; 2]]) -> bool {
    contains_point(x, y, poly.len(), |i| poly[i])
}

pub(crate) fn contains_point(x: f32, y: f32, n: usize, point: impl Fn(usize) -> [f32; 2]) -> bool {
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let [mut xj, mut yj] = point(n - 1);
    for i in 0..n {
        let [xi, yi] = point(i);
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        [xj, yj] = [xi, yi];
    }
    inside
}

/// Загружает карту из RON; если файла нет или он битый — генерирует новую.
pub fn load_or_generate(path: &Path, provinces_count: usize, seed: u64) -> GameMap {
    if path.exists() {
        if let Ok(data) = std::fs::read_to_string(path) {
            if let Ok(m) = ron::from_str::<GameMap>(&data) {
                if !m.provinces.is_empty() {
                    println!(
                        "Карта загружена: {} ({} провинций)",
                        path.display(),
                        m.provinces.len()
                    );
                    return m;
                }
            } else {
                eprintln!("{} повреждена — генерирую новую", path.display());
            }
        }
    }
    println!("Генерирую тестовую карту: {} провинций...", provinces_count);
    let map = gen::generate(provinces_count, seed);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(s) = ron::ser::to_string_pretty(&map, ron::ser::PrettyConfig::default()) {
        if std::fs::write(path, s).is_ok() {
            println!("Карта сохранена: {}", path.display());
        }
    }
    map
}

// Limit bends to the triangle between an edge and the interior of its
// convex Voronoi cell. A disk around the midpoint fits inside the two
// side half-planes. Its radius decreases linearly towards the endpoints.
pub(crate) fn clearance(a: Point, b: Point, c: Point) -> f32 {
    let area = ((a[0] - c[0]) * (b[1] - c[1]) - (a[1] - c[1]) * (b[0] - c[0])).abs();
    let longest = (a[0] - c[0])
        .hypot(a[1] - c[1])
        .max((b[0] - c[0]).hypot(b[1] - c[1]));
    area * 0.5 / longest.max(f32::EPSILON)
}

pub fn convex(points: &[Point]) -> bool {
    let mut sign = 0.;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let c = points[(i + 2) % points.len()];
        let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if cross * sign < 0. {
            return false;
        }
        if cross != 0. {
            sign = cross;
        }
    }
    sign != 0.
}
