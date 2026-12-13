//! Процедурная генерация тестовой карты: Voronoi-диаграмма на джиттер-сетке.
//! Алгоритм — half-plane clipping (Sutherland–Hodgman против полуплоскостей):
//! для каждой точки строим многоугольник Перрона, обрезая стартовый квадрат.

use crate::map::{GameMap, Province};

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E3779B97F4A7C15).max(1))
    }
    /// next u64 (splitmix64)
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 33) as f32 / ((1u32 << 31) as f32)
    }
    pub fn next_range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next_f32()
    }
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[(self.next_u64() as usize) % items.len()]
    }
}

/// Генерирует `count` провинций на карте size_x × size_y.
pub fn generate(count: usize, seed: u64) -> GameMap {
    let width = 4096.0_f32;
    let height = 2048.0_f32;
    let mut rng = Rng::new(seed);

    // --- точки: джиттер-сетка (равномерно, без наложений) ---
    let aspect = height / width;
    let cols = ((count as f32 / aspect).sqrt()).ceil() as usize;
    let rows = (count as f32 / cols as f32).ceil() as usize;
    let cell_w = width / cols as f32;
    let cell_h = height / rows as f32;

    let jitter = 0.55; // доля размера ячейки
    let mut seeds: Vec<[f32; 2]> = Vec::with_capacity(count);
    for ry in 0..rows {
        for cx in 0..cols {
            if seeds.len() >= count {
                break;
            }
            let jx = rng.next_range(-0.5, 0.5) * cell_w * jitter;
            let jy = rng.next_range(-0.5, 0.5) * cell_h * jitter;
            let x = (cx as f32 + 0.5) * cell_w + jx;
            let y = (ry as f32 + 0.5) * cell_h + jy;
            seeds.push([x.clamp(0.0, width), y.clamp(0.0, height)]);
        }
    }

    // --- палитра: тёплая палитра "старых карт" ---
    let palette = build_palette();

    // --- для каждой точки строим полигон Перрона ---
    let mut provinces = Vec::with_capacity(seeds.len());
    for i in 0..seeds.len() {
        let poly = clipping_polygon(&seeds, i, width, height, cols, rows);
        if poly.len() < 3 {
            continue;
        }
        let color = palette[(rng.next_u64() as usize) % palette.len()];
        let name = make_name(&mut rng, i);
        provinces.push(Province {
            holes: vec![],
            parts: vec![],
            id: i as u32,
            name,
            color,
            points: poly,
        });
    }

    GameMap {
        width,
        height,
        provinces,
    }
}

// Семена лежат внутри своих ячеек. За пределами просмотренного квадрата
// расстояние не меньше radius * min(cell_w,cell_h), даже при джиттере.
fn nearest_seeds(
    seeds: &[[f32; 2]],
    i: usize,
    cols: usize,
    rows: usize,
    width: f32,
    height: f32,
) -> Vec<(f32, usize, [f32; 2])> {
    let (x, y) = (i % cols, i / cols);
    let cell = (width / cols as f32).min(height / rows as f32);
    let mut candidates = Vec::with_capacity(64);
    for radius in 1..=cols.max(rows) {
        for row in y.saturating_sub(radius)..=(y + radius).min(rows - 1) {
            for col in x.saturating_sub(radius)..=(x + radius).min(cols - 1) {
                if row.abs_diff(y).max(col.abs_diff(x)) != radius {
                    continue;
                }
                let j = row * cols + col;
                if let Some(&[a, b]) = seeds.get(j) {
                    let dx = a - seeds[i][0];
                    let dy = b - seeds[i][1];
                    candidates.push((dx * dx + dy * dy, j, [a, b]));
                }
            }
        }
        if candidates.len() >= 16 {
            candidates.select_nth_unstable_by(15, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            candidates.truncate(16);
            if candidates[15].0 < (cell * radius as f32).powi(2) {
                break;
            }
        }
    }
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    candidates
}

/// Полигон Перрона точки seeds[i], обрезанный прямоугольником [0,width]×[0,height].
fn clipping_polygon(
    seeds: &[[f32; 2]],
    i: usize,
    width: f32,
    height: f32,
    cols: usize,
    rows: usize,
) -> Vec<[f32; 2]> {
    // Round only the final vertices: independently clipped tiny edges must
    // coincide even far from the origin on dense maps.
    let nearest = nearest_seeds(seeds, i, cols, rows, width, height);
    let (width, height) = (width as f64, height as f64);
    let mut poly: Vec<[f64; 2]> = vec![[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]];

    let si = seeds[i].map(f64::from);
    for (_, _, point) in nearest {
        let sj = point.map(f64::from);
        // Полуплоскость: ближе к si чем sj => 2*(sj-si)·p <= |sj|²-|si|²
        let a = 2.0 * (sj[0] - si[0]);
        let b = 2.0 * (sj[1] - si[1]);
        let c = sj[0] * sj[0] + sj[1] * sj[1] - si[0] * si[0] - si[1] * si[1];
        poly = clip_halfplane(&poly, a, b, c);
        if poly.is_empty() {
            return vec![];
        }
    }
    let mut result: Vec<_> = poly
        .into_iter()
        .map(|point| point.map(|x| x as f32))
        .collect();
    result.dedup();
    if result.len() > 1 && result.first() == result.last() {
        result.pop();
    }
    result
}

/// Обрезает полигон полуплоскостью a·x + b·y <= c (Sutherland–Hodgman).
fn clip_halfplane(poly: &[[f64; 2]], a: f64, b: f64, c: f64) -> Vec<[f64; 2]> {
    let n = poly.len();
    if n == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n);
    let eps = 1e-10;
    let mut prev = poly[n - 1];
    let mut prev_in = a * prev[0] + b * prev[1] - c <= eps;
    for cur in poly.iter() {
        let cur_in = a * cur[0] + b * cur[1] - c <= eps;
        if cur_in {
            if !prev_in {
                if let Some(p) = intersect(prev, prev_in, *cur, cur_in, a, b, c) {
                    out.push(p);
                }
            }
            out.push(*cur);
        } else if prev_in {
            if let Some(p) = intersect(prev, prev_in, *cur, cur_in, a, b, c) {
                out.push(p);
            }
        }
        prev = *cur;
        prev_in = cur_in;
    }
    out
}

fn intersect(
    p0: [f64; 2],
    _in0: bool,
    p1: [f64; 2],
    _in1: bool,
    a: f64,
    b: f64,
    c: f64,
) -> Option<[f64; 2]> {
    let d0 = a * p0[0] + b * p0[1] - c;
    let d1 = a * p1[0] + b * p1[1] - c;
    let denom = d0 - d1;
    if denom.abs() < 1e-9 {
        return None;
    }
    let t = d0 / denom;
    Some([p0[0] + t * (p1[0] - p0[0]), p0[1] + t * (p1[1] - p0[1])])
}

/// Палитра в духе исторических карт: тёплые песочные, терракотовые, оливковые тона.
fn build_palette() -> Vec<[f32; 3]> {
    let mut p = Vec::new();
    // базовые тона
    let bases: [[f32; 3]; 8] = [
        [0.86, 0.80, 0.66], // песочный
        [0.82, 0.72, 0.56], // латунь
        [0.88, 0.76, 0.62], // абрикос
        [0.78, 0.76, 0.58], // хаки
        [0.84, 0.68, 0.58], // терракота
        [0.80, 0.82, 0.66], // оливковый
        [0.87, 0.73, 0.70], // розоватый
        [0.76, 0.70, 0.62], // серый бежевый
    ];
    for b in bases {
        for v in [-0.08, -0.03, 0.03, 0.08] {
            p.push([
                (b[0] + v).clamp(0.0, 1.0),
                (b[1] + v * 0.8).clamp(0.0, 1.0),
                (b[2] + v * 0.6).clamp(0.0, 1.0),
            ]);
        }
    }
    p
}

const SYLL_A: &[&str] = &[
    "А", "Э", "Вер", "Мар", "Нор", "Тан", "Кал", "Бел", "Гор", "Син", "Дор", "Ил", "Рост", "За",
    "Ос", "Пол", "Вал", "Лан", "Тер", "Ким",
];
const SYLL_B: &[&str] = &[
    "та", "рия", "ния", "мар", "land", "grad", "бор", "стан", "зия", "вия", "зер", "хат", "ум",
    "бек", "тау", "коль", "горт", "iva", "ния", "рия",
];

fn make_name(rng: &mut Rng, i: usize) -> String {
    let a = rng.pick(SYLL_A);
    let b = rng.pick(SYLL_B);
    let suffix = match rng.next_u64() % 6 {
        0 => format!(" {}", rng.pick(&[" I", " II", " III"])),
        _ => String::new(),
    };
    format!("{}{}{} #{}", a, b, suffix, i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_search_matches_all_pairs() {
        let mut rng = Rng::new(777);
        for (cols, rows, empty) in [(2, 2, 1), (13, 8, 7), (33, 16, 0)] {
            let points: Vec<_> = (0..cols * rows - empty)
                .map(|i| {
                    [
                        (i % cols) as f32 + rng.next_f32(),
                        (i / cols) as f32 + rng.next_f32(),
                    ]
                })
                .collect();
            for (i, p) in points.iter().enumerate() {
                let mut all: Vec<_> = points
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| i != *j)
                    .map(|(j, &q)| {
                        let dx = q[0] - p[0];
                        let dy = q[1] - p[1];
                        (dx * dx + dy * dy, j, q)
                    })
                    .collect();
                all.sort_by(|a, b| a.0.total_cmp(&b.0));
                all.truncate(16);
                assert_eq!(
                    nearest_seeds(&points, i, cols, rows, cols as f32, rows as f32),
                    all
                );
            }
        }
    }
}
