use macroquad::color::Color;
use macroquad::models::{Mesh, Vertex};

use crate::lod::{self, Detail};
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
    // Порядок совпадает с четвёрками вершин границ во всех тайлах.
    border_ids: Vec<[u32; 2]>,
}

/// Пересекаются ли прямоугольники [minx, miny, maxx, maxy].
pub fn bounds_intersect(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

fn color_to_rgba(c: [f32; 3]) -> [u8; 4] {
    let conv = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    [conv(c[0]), conv(c[1]), conv(c[2]), 255]
}

use crate::map::triangulate;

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
    build_with_politics(map, None)
}

pub fn build_with_politics(
    map: &GameMap,
    politics: Option<&crate::politics::Politics>,
) -> MapMeshes {
    build_level(map, politics, Detail::Overview)
}

// Store each polygon in one tile and grow its bounds to cover the complete
// geometry. Reuse polygon vertices across triangles instead of expanding them.
fn append_polygon(
    chunks: &mut Vec<TileMesh>,
    points: &[[f32; 2]],
    indices: &[usize],
    color: [u8; 4],
    detail: Detail,
    contour_len: usize,
    id: u32,
) {
    if chunks.last().is_none_or(|t| {
        t.mesh.vertices.len() + points.len() > MAX_CHUNK_VERTS
            || t.mesh.indices.len() + indices.len() > MAX_CHUNK_VERTS
    }) {
        chunks.push(TileMesh {
            bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            mesh: Mesh {
                vertices: vec![],
                indices: vec![],
                texture: None,
            },
        });
    }
    if let Some(tile) = chunks.last_mut() {
        let base = tile.mesh.vertices.len();
        for (i, &[x, y]) in points.iter().enumerate() {
            let [u, v] = if i == contour_len {
                [x, y]
            } else {
                lod::parent(&points[..contour_len], i, detail)
            };
            tile.bounds[0] = tile.bounds[0].min(x);
            tile.bounds[1] = tile.bounds[1].min(y);
            tile.bounds[2] = tile.bounds[2].max(x);
            tile.bounds[3] = tile.bounds[3].max(y);
            let mut vertex = Vertex::new(x, y, 0., u, v, color.into());
            // Заливка не использует нормаль. Храним точный ID для смены палитры без триангуляции.
            vertex.normal.w = f32::from_bits(id);
            tile.mesh.vertices.push(vertex);
        }
        tile.mesh
            .indices
            .extend(indices.iter().map(|&i| (base + i) as u16));
    }
}

pub fn build_level(
    map: &GameMap,
    politics: Option<&crate::politics::Politics>,
    detail: Detail,
) -> MapMeshes {
    let tiles_x = ((map.width / TILE_SIZE).ceil() as usize).max(1);
    let tiles_y = ((map.height / TILE_SIZE).ceil() as usize).max(1);
    let n_tiles = tiles_x * tiles_y;

    let mut indexed: Vec<Vec<TileMesh>> = (0..n_tiles).map(|_| vec![]).collect();
    let mut fill_verts: Vec<Vec<Vertex>> = vec![Vec::new(); n_tiles];
    let mut border_quads: Vec<Vec<[Vertex; 4]>> = vec![Vec::new(); n_tiles];
    let mut ids = vec![Vec::<[u32; 2]>::new(); n_tiles];
    let border_color = Color::new(0.92, 0.92, 0.92, 1.0);

    for p in &map.provinces {
        let detail = if p.complex() {
            Detail::Overview
        } else {
            detail
        };
        let stride = detail.segments();
        for (outer, holes) in p.polygons() {
            let n = outer.len();
            // Ear clipping can produce diagonals outside an intermediate shape.
            // On refined Voronoi cells, connect each segment to a fixed center.
            let mut fan = Vec::new();
            if politics.is_some() && stride > 1 && n >= 3 * stride && n * 3 <= MAX_CHUNK_VERTS {
                let base: Vec<_> = outer.iter().step_by(stride).copied().collect();
                if lod::convex(&base) {
                    let sum = base
                        .iter()
                        .fold([0., 0.], |s, p| [s[0] + p[0], s[1] + p[1]]);
                    fan.extend_from_slice(outer);
                    fan.push(sum.map(|x| x / base.len() as f32));
                }
            }
            let (flat, tris) = if fan.is_empty() {
                triangulate(outer, holes)
            } else {
                (vec![], (0..n).flat_map(|i| [n, i, (i + 1) % n]).collect())
            };
            let rgba = color_to_rgba(
                politics
                    .and_then(|w| w.owner(p.id))
                    .map_or(p.color, |c| c.color),
            );

            if politics.is_some()
                && holes.is_empty()
                && !tris.is_empty()
                && tris.len() <= MAX_CHUNK_VERTS
                && outer.len() <= MAX_CHUNK_VERTS
            {
                let [x, y] = outer[0];
                let tx = ((x / TILE_SIZE) as usize).min(tiles_x - 1);
                let ty = ((y / TILE_SIZE) as usize).min(tiles_y - 1);
                let points = if fan.is_empty() { outer } else { &fan };
                append_polygon(
                    &mut indexed[ty * tiles_x + tx],
                    points,
                    &tris,
                    rgba,
                    detail,
                    n,
                    p.id,
                );
            } else {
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
                    let (mut minx, mut miny, mut maxx, mut maxy) =
                        (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                    for [x, y] in pts {
                        minx = minx.min(x);
                        miny = miny.min(y);
                        maxx = maxx.max(x);
                        maxy = maxy.max(y);
                    }
                    for t in tiles_for(minx, miny, maxx, maxy, tiles_x, tiles_y) {
                        for [x, y] in pts {
                            let mut vertex = Vertex::new(x, y, 0., x, y, rgba.into());
                            vertex.normal.w = f32::from_bits(p.id);
                            fill_verts[t].push(vertex);
                        }
                    }
                }
            }
        }
        let mut offset = 0;
        for ring in p.rings() {
            let n = ring.len();
            for i in 0..n {
                let [x0, y0] = ring[i];
                let j = (i + 1) % n;
                let [x1, y1] = ring[j];
                let (dx, dy) = (x1 - x0, y1 - y0);
                let len_sq = dx * dx + dy * dy;
                if len_sq < 1e-12 {
                    continue;
                }
                if let Some(world) = politics {
                    let edge = offset + i / stride;
                    if world
                        .opposite(p.id, edge)
                        .is_some_and(|(other, _)| other < p.id)
                    {
                        continue;
                    }
                    let color = if let Some((other, _)) = world.opposite(p.id, edge) {
                        use crate::geography::Connection;
                        match world.geography.connection(p.id, other) {
                            Connection::Marine => Color::new(0.65, 0.87, 0.94, 0.108),
                            Connection::InlandWater => continue,
                            Connection::Coast => Color::new(0.04, 0.13, 0.18, 0.93),
                            Connection::Land => land_border(world.internal(p.id, edge)),
                        }
                    } else if world.geography.wraps() {
                        continue;
                    } else {
                        Color::new(0.08, 0.11, 0.16, 1.)
                    };
                    // Both endpoints are required to rotate the screen-space
                    // normal during interpolation. z=1..4 identifies the corner.
                    let [ax, ay] = lod::parent(ring, i, detail);
                    let [bx, by] = lod::parent(ring, j, detail);
                    let quad = std::array::from_fn(|k| {
                        let mut v = Vertex::new(ax, ay, (k + 1) as f32, bx, by, color);
                        v.normal = macroquad::math::vec4(x0, y0, x1, y1);
                        v
                    });
                    let tx = ((x0 / TILE_SIZE) as usize).min(tiles_x - 1);
                    let ty = ((y0 / TILE_SIZE) as usize).min(tiles_y - 1);
                    let other = world.opposite(p.id, edge).map_or(p.id, |(id, _)| id);
                    ids[ty * tiles_x + tx].push([p.id, other]);
                    border_quads[ty * tiles_x + tx].push(quad);
                } else {
                    let w = 1.5 / len_sq.sqrt();
                    let (nx, ny) = (-dy * w, dx * w);
                    let pts = [[x0, y0], [x1, y1], [x1 + nx, y1 + ny], [x0 + nx, y0 + ny]];
                    let quad = pts.map(|[x, y]| Vertex::new(x, y, 0., 0., 0., border_color));
                    for t in tiles_for(
                        x0.min(x1) + nx.min(0.),
                        y0.min(y1) + ny.min(0.),
                        x0.max(x1) + nx.max(0.),
                        y0.max(y1) + ny.max(0.),
                        tiles_x,
                        tiles_y,
                    ) {
                        border_quads[t].push(quad);
                    }
                }
            }

            offset += n / stride;
        }
    }

    let mut fills: Vec<_> = indexed.into_iter().flatten().collect();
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
                let mut bounds = bounds;
                if politics.is_some() {
                    for [v, _, _, _] in &border_quads[t] {
                        for [x, y] in [
                            [v.normal.x, v.normal.y],
                            [v.normal.z, v.normal.w],
                            [v.position.x, v.position.y],
                            [v.uv.x, v.uv.y],
                        ] {
                            bounds[0] = bounds[0].min(x);
                            bounds[1] = bounds[1].min(y);
                            bounds[2] = bounds[2].max(x);
                            bounds[3] = bounds[3].max(y);
                        }
                    }
                }
                borders.extend(build_border_meshes(&border_quads[t], bounds));
            }
        }
    }

    MapMeshes {
        fills,
        borders,
        border_ids: ids.into_iter().flatten().collect(),
    }
}

/// Полупрозрачная подсветка полигона (кадры hover/selection) — строится на лету.
pub fn highlight_mesh(province: &Province, rgba: [u8; 4]) -> Option<Mesh> {
    let mut vertices = Vec::new();
    for (outer, holes) in province.polygons() {
        let (flat, tris) = triangulate(outer, holes);
        if tris.is_empty() || vertices.len() + tris.len() > u16::MAX as usize {
            return None;
        }
        vertices.reserve(tris.len());
        for vi in tris {
            vertices.push(Vertex::new(
                flat[vi * 2],
                flat[vi * 2 + 1],
                0.,
                0.,
                0.,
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

impl MapMeshes {
    // Мирный договор меняет только цвет и толщину линий, геометрия остаётся прежней.
    pub fn refresh_borders(&mut self, game: &crate::campaign::Campaign) {
        let quads = self
            .borders
            .iter_mut()
            .flat_map(|tile| tile.mesh.vertices.as_chunks_mut::<4>().0.iter_mut());
        for (&[a, b], quad) in self.border_ids.iter().zip(quads) {
            if a == b {
                continue;
            }
            if let (Some(left), Some(right)) = (game.owner(a), game.owner(b)) {
                let color = land_border(left == right);
                for v in quad {
                    v.color = color.into();
                }
            }
        }
    }
}

fn land_border(internal: bool) -> Color {
    if internal {
        Color::new(0.16, 0.19, 0.23, 0.52)
    } else {
        Color::new(0.08, 0.11, 0.16, 1.)
    }
}
