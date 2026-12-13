use macroquad::color::Color;
use macroquad::models::{Mesh, Vertex};

use crate::map::{GameMap, Province};

/// Запас ниже лимита u16-индексов (65535) — режем меши на чанки.
const MAX_CHUNK_VERTS: usize = 60_000;

/// macroquad обрезает geometry() с `indices.len() >= max_indices` (по умолчанию
/// буфер 65 535 индексов). Квад границы — 4 вершины и 6 индексов, поэтому чанк
/// границ режем по 10 000 квадов: 40 000 вершин и 60 000 индексов.
const BORDER_QUADS_PER_CHUNK: usize = 10_000;

/// Статическая геометрия карты: заливки по цветам + полоски границ.
/// Индексы macroquad — u16, поэтому каждый меж ограничен MAX_CHUNK_VERTS.
pub struct MapMeshes {
    pub fills: Vec<Mesh>,
    pub borders: Vec<Mesh>,
}

fn color_to_rgba(c: [f32; 3]) -> [u8; 4] {
    let conv = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    [conv(c[0]), conv(c[1]), conv(c[2]), 255]
}

/// Триангуляция полигона провинции (earcutr, без дыр).
/// Возвращает плоский список XY и индексы треугольников.
fn triangulate(points: &[[f32; 2]]) -> (Vec<f32>, Vec<usize>) {
    let flat: Vec<f32> = points.iter().flat_map(|p| [p[0], p[1]]).collect();
    let indices = earcutr::earcut::<f32>(&flat, &[], 2).unwrap_or_default();
    (flat, indices)
}

pub fn build(map: &GameMap) -> MapMeshes {
    // Группируем треугольники по цвету, чтобы минимизировать число межей.
    let mut by_color: std::collections::HashMap<[u8; 4], Vec<[f32; 2]>> =
        std::collections::HashMap::new();
    let mut border_points: Vec<[f32; 2]> = Vec::new();

    for p in &map.provinces {
        let (flat, tris) = triangulate(&p.points);
        let rgba = color_to_rgba(p.color);
        let group = by_color.entry(rgba).or_default();
        for &vi in &tris {
            // earcutr отдаёт индексы вершин входного плоского списка
            let base = vi * 2;
            if base + 1 < flat.len() {
                group.push([flat[base], flat[base + 1]]);
            }
        }

        // границы: квад на каждое ребро
        let n = p.points.len();
        if n >= 3 {
            let w = 1.5_f32; // полутолщина границы
            for i in 0..n {
                let [x0, y0] = p.points[i];
                let [x1, y1] = p.points[(i + 1) % n];
                let dx = x1 - x0;
                let dy = y1 - y0;
                let len = (dx * dx + dy * dy).sqrt();
                if len < 1e-6 {
                    continue;
                }
                let nx = -dy / len * w;
                let ny = dx / len * w;
                border_points.push([x0, y0]);
                border_points.push([x1, y1]);
                border_points.push([x1 + nx, y1 + ny]);
                border_points.push([x0 + nx, y0 + ny]);
            }
        }
    }

    let mut fills = Vec::new();
    for (rgba, pts) in by_color {
        // точки идут тройками (треугольниками) — режем кратно 3
        let chunk_pts = (MAX_CHUNK_VERTS / 3) * 3;
        for chunk in pts.chunks(chunk_pts) {
            let indices: Vec<u16> = (0..chunk.len() as u16).collect();
            let vertices = chunk
                .iter()
                .map(|pt| Vertex::new(pt[0], pt[1], 0.0, 0.0, 0.0, rgba.into()))
                .collect();
            fills.push(Mesh {
                vertices,
                indices,
                texture: None,
            });
        }
    }

    let mut borders = Vec::new();
    for chunk in border_points.chunks(BORDER_QUADS_PER_CHUNK * 4) {
        // Каждая четвёрка вершин — квад ребра границы: [a, b, b+n, a+n].
        // Разбивка (0,1,2)+(0,2,3); последовательные индексы (3,4,5) вторым
        // треугольником растянули бы серую полосу через соседние рёбра.
        let mut indices: Vec<u16> = Vec::with_capacity(chunk.len() / 4 * 6);
        for q in 0..chunk.len() / 4 {
            let n = (q * 4) as u16;
            indices.extend_from_slice(&[n, n + 1, n + 2, n, n + 2, n + 3]);
        }
        let vertices = chunk
            .iter()
            .map(|pt| {
                Vertex::new(
                    pt[0],
                    pt[1],
                    0.0,
                    0.0,
                    0.0,
                    Color::new(0.92, 0.92, 0.92, 1.0),
                )
            })
            .collect();
        borders.push(Mesh {
            vertices,
            indices,
            texture: None,
        });
    }

    MapMeshes { fills, borders }
}

/// Полупрозрачная подсветка полигона (кадры hover/selection) — строится на лету.
pub fn highlight_mesh(province: &Province, rgba: [u8; 4]) -> Option<Mesh> {
    let (flat, tris) = triangulate(&province.points);
    if tris.is_empty() {
        return None;
    }
    let mut vertices = Vec::with_capacity(tris.len());
    for &vi in &tris {
        let base = vi * 2;
        if base + 1 < flat.len() {
            vertices.push(Vertex::new(
                flat[base],
                flat[base + 1],
                0.0,
                0.0,
                0.0,
                rgba.into(),
            ));
        }
    }
    let indices: Vec<u16> = (0..vertices.len() as u16).collect();
    Some(Mesh {
        vertices,
        indices,
        texture: None,
    })
}
