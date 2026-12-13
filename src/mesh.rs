use macroquad::color::Color;
use macroquad::models::{Mesh, Vertex};

use crate::map::{GameMap, Province};

/// Запас ниже лимита u16-индексов (65535) — режем меши на чанки.
const MAX_CHUNK_VERTS: usize = 60_000;

/// macroquad обрезает geometry() с `indices.len() >= max_indices` (по умолчанию
/// буфер 65 535 индексов). Квад границы — 4 вершины и 6 индексов, поэтому чанк
/// границ режем по 10 000 квадов: 40 000 вершин и 60 000 индексов.
const BORDER_QUADS_PER_CHUNK: usize = 10_000;

/// Размер пространственного тайла в мировых единицах. Меши строятся по тайлам,
/// чтобы рисовать только пересекающие экран участки карты (culling).
const TILE_SIZE: f32 = 512.0;

/// Меш одного участка карты.
pub struct TileMesh {
    /// [minx, miny, maxx, maxy] в мировых координатах.
    pub bounds: [f32; 4],
    pub mesh: Mesh,
}

/// Статическая геометрия карты, разбитая на тайлы: заливки + полоски границ.
/// Индексы macroquad — u16, поэтому каждый меш ограничен MAX_CHUNK_VERTS.
pub struct MapMeshes {
    pub fills: Vec<TileMesh>,
    pub borders: Vec<TileMesh>,
}

/// Пересекаются ли прямоугольники [minx, miny, maxx, maxy].
pub fn bounds_intersect(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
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

fn tile_bounds(tx: usize, ty: usize) -> [f32; 4] {
    let x = tx as f32 * TILE_SIZE;
    let y = ty as f32 * TILE_SIZE;
    [x, y, x + TILE_SIZE, y + TILE_SIZE]
}

/// Индексы тайлов, которые пересекает bbox [minx, miny, maxx, maxy].
fn tiles_for(
    minx: f32,
    miny: f32,
    maxx: f32,
    maxy: f32,
    tiles_x: usize,
    tiles_y: usize,
) -> Vec<usize> {
    let clamp_x = |v: f32| (v / TILE_SIZE).floor().clamp(0.0, (tiles_x - 1) as f32) as usize;
    let clamp_y = |v: f32| (v / TILE_SIZE).floor().clamp(0.0, (tiles_y - 1) as f32) as usize;
    let (x0, x1) = (clamp_x(minx), clamp_x(maxx));
    let (y0, y1) = (clamp_y(miny), clamp_y(maxy));
    let mut out = Vec::with_capacity((x1 - x0 + 1) * (y1 - y0 + 1));
    for ty in y0..=y1 {
        for tx in x0..=x1 {
            out.push(ty * tiles_x + tx);
        }
    }
    out
}

fn build_fill_meshes(verts: Vec<Vertex>, bounds: [f32; 4]) -> Vec<TileMesh> {
    // Треугольники идут тройками — режем кратно 3.
    let chunk_pts = (MAX_CHUNK_VERTS / 3) * 3;
    verts
        .chunks(chunk_pts)
        .map(|chunk| TileMesh {
            bounds,
            mesh: Mesh {
                vertices: chunk.to_vec(),
                indices: (0..chunk.len() as u16).collect(),
                texture: None,
            },
        })
        .collect()
}

fn build_border_meshes(quads: &[[Vertex; 4]], bounds: [f32; 4]) -> Vec<TileMesh> {
    quads
        .chunks(BORDER_QUADS_PER_CHUNK)
        .map(|chunk| {
            // Разбивка квада (0,1,2)+(0,2,3); последовательные индексы (3,4,5)
            // растянули бы второй треугольник через соседние рёбра.
            let mut vertices = Vec::with_capacity(chunk.len() * 4);
            let mut indices = Vec::with_capacity(chunk.len() * 6);
            for (q, quad) in chunk.iter().enumerate() {
                let n = (q * 4) as u16;
                vertices.extend_from_slice(quad);
                indices.extend_from_slice(&[n, n + 1, n + 2, n, n + 2, n + 3]);
            }
            TileMesh {
                bounds,
                mesh: Mesh {
                    vertices,
                    indices,
                    texture: None,
                },
            }
        })
        .collect()
}

pub fn build(map: &GameMap) -> MapMeshes {
    let tiles_x = ((map.width / TILE_SIZE).ceil() as usize).max(1);
    let tiles_y = ((map.height / TILE_SIZE).ceil() as usize).max(1);
    let n_tiles = tiles_x * tiles_y;

    let mut fill_verts: Vec<Vec<Vertex>> = vec![Vec::new(); n_tiles];
    let mut border_quads: Vec<Vec<[Vertex; 4]>> = vec![Vec::new(); n_tiles];
    let border_color = Color::new(0.92, 0.92, 0.92, 1.0);

    for p in &map.provinces {
        let (flat, tris) = triangulate(&p.points);
        let rgba = color_to_rgba(p.color);

        // Заливка: каждый треугольник добавляем во все тайлы, которых
        // касается его bbox (треугольник на стыке тайлов не потеряется).
        for tri in tris.chunks(3) {
            if tri.len() < 3 {
                break;
            }
            let mut pts = [[0.0_f32; 2]; 3];
            let mut ok = true;
            for (k, &vi) in tri.iter().enumerate() {
                let base = vi * 2;
                if base + 1 >= flat.len() {
                    ok = false;
                    break;
                }
                pts[k] = [flat[base], flat[base + 1]];
            }
            if !ok {
                continue;
            }
            let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for [x, y] in pts {
                minx = minx.min(x);
                miny = miny.min(y);
                maxx = maxx.max(x);
                maxy = maxy.max(y);
            }
            for t in tiles_for(minx, miny, maxx, maxy, tiles_x, tiles_y) {
                for [x, y] in pts {
                    fill_verts[t].push(Vertex::new(x, y, 0.0, 0.0, 0.0, rgba.into()));
                }
            }
        }

        // Границы: квад на каждое ребро, в тайлы, пересекающие его bbox.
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
                let pts = [[x0, y0], [x1, y1], [x1 + nx, y1 + ny], [x0 + nx, y0 + ny]];
                let (mut minx, mut miny, mut maxx, mut maxy) =
                    (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for [x, y] in pts {
                    minx = minx.min(x);
                    miny = miny.min(y);
                    maxx = maxx.max(x);
                    maxy = maxy.max(y);
                }
                let quad = pts.map(|[x, y]| Vertex::new(x, y, 0.0, 0.0, 0.0, border_color));
                for t in tiles_for(minx, miny, maxx, maxy, tiles_x, tiles_y) {
                    border_quads[t].push(quad);
                }
            }
        }
    }

    let mut fills = Vec::new();
    let mut borders = Vec::new();
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let t = ty * tiles_x + tx;
            let bounds = tile_bounds(tx, ty);
            if !fill_verts[t].is_empty() {
                fills.extend(build_fill_meshes(
                    std::mem::take(&mut fill_verts[t]),
                    bounds,
                ));
            }
            if !border_quads[t].is_empty() {
                borders.extend(build_border_meshes(&border_quads[t], bounds));
            }
        }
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
