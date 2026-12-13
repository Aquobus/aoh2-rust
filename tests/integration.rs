//! Интеграционные тесты игровой логики (без окна, через `cargo test`).
//!
//! Все тесты детерминированы: фиксированные seed'ы, фиксированные ГПСЧ.
//! Регрессионные тесты помечены комментарием «регрессия»: они ловят
//! конкретно те баги, которые уже были найдены и исправлены.

use aoh2_rust::{gen, map, mesh};

/// Детерминированный ГПСЧ (LCG), идентичный использованию в bench/selftest.
struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Lcg(seed)
    }
    fn next_f32(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        // 2^31, а не u32::MAX: иначе значения лежат в [0, 0.5), и точки
        // покрывают лишь четверть карты.
        ((self.0 >> 33) as f32) / ((1u64 << 31) as f32)
    }
}

/// Полный перебор: какая провинция «содержит» точку по простому ray casting.
/// Эталонная реализация для сверки с ускоренным индексом.
fn brute_force_at(m: &map::GameMap, x: f32, y: f32) -> Option<u32> {
    m.provinces
        .iter()
        .find(|p| map::point_in_polygon(x, y, &p.points))
        .map(|p| p.id)
}

// ---------------------------------------------------------------------------
// Детерминированность генерации
// ---------------------------------------------------------------------------

#[test]
fn generation_is_deterministic_for_same_seed() {
    let a = gen::generate(300, 42);
    let b = gen::generate(300, 42);
    let sa = ron::ser::to_string(&a).expect("сериализация A");
    let sb = ron::ser::to_string(&b).expect("сериализация B");
    assert_eq!(
        sa, sb,
        "одинаковый seed должен давать побитово одинаковую карту"
    );
}

#[test]
fn different_seeds_produce_different_maps() {
    let a = gen::generate(100, 1);
    let b = gen::generate(100, 2);
    assert_ne!(
        ron::ser::to_string(&a).unwrap(),
        ron::ser::to_string(&b).unwrap(),
        "разные seed'ы должны давать разные карты"
    );
}

// ---------------------------------------------------------------------------
// Инварианты карты
// ---------------------------------------------------------------------------

#[test]
fn provinces_are_valid_polygons_within_bounds() {
    let m = gen::generate(500, 42);
    assert!(!m.provinces.is_empty());
    for p in &m.provinces {
        assert!(
            p.points.len() >= 3,
            "провинция {} имеет меньше 3 точек",
            p.id
        );
        for pt in &p.points {
            assert!(
                pt[0] >= 0.0 && pt[0] <= m.width && pt[1] >= 0.0 && pt[1] <= m.height,
                "провинция {} вышла за границы карты: {:?}",
                p.id,
                pt
            );
        }
        let (_, area) = map::GameMap::centroid(&p.points);
        assert!(area > 0.0, "провинция {} вырождена (площадь 0)", p.id);
    }
}

#[test]
fn ids_are_unique() {
    let m = gen::generate(500, 7);
    let mut ids: Vec<u32> = m.provinces.iter().map(|p| p.id).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "id провинций должны быть уникальными");
}

// ---------------------------------------------------------------------------
// Выбор провинции: индекс против эталонного перебора
// ---------------------------------------------------------------------------

#[test]
fn index_pick_matches_brute_force_on_random_points() {
    // Сверяем ускоренный индекс с полным перебором на детерминированных
    // случайных точках. Провинции не пересекаются, поэтому ответы обязаны
    // совпадать (включая None вне карты).
    let m = gen::generate(500, 42);
    let index = m.index();
    let mut rng = Lcg::new(0xDEAD_BEEF);

    let mut checked = 0usize;
    let mut mismatches = 0usize;
    for _ in 0..3000 {
        // Точки и внутри карты, и вокруг неё (проверка отказов за границей).
        let x = (rng.next_f32() * 1.2 - 0.1) * m.width;
        let y = (rng.next_f32() * 1.2 - 0.1) * m.height;
        let indexed = index.province_at(&m, x, y);
        let brute = if x >= 0.0 && y >= 0.0 && x < m.width && y < m.height {
            brute_force_at(&m, x, y)
        } else {
            None
        };
        checked += 1;
        if indexed != brute {
            mismatches += 1;
            eprintln!(
                "mismatch at ({}, {}): индекс {:?}, перебор {:?}",
                x, y, indexed, brute
            );
        }
    }
    assert_eq!(
        mismatches, 0,
        "{} из {} точек не совпало с перебором",
        mismatches, checked
    );
}

#[test]
fn every_centroid_picks_its_own_province() {
    let m = gen::generate(500, 42);
    let index = m.index();
    for p in &m.provinces {
        let (c, area) = map::GameMap::centroid(&p.points);
        if area <= 0.0 {
            continue;
        }
        assert_eq!(
            index.province_at(&m, c[0], c[1]),
            Some(p.id),
            "центроид провинции {} не выбирает её саму",
            p.id
        );
    }
}

#[test]
fn points_outside_map_return_none() {
    let m = gen::generate(100, 42);
    let index = m.index();
    assert_eq!(index.province_at(&m, -1.0, -1.0), None);
    assert_eq!(index.province_at(&m, -1.0, 10.0), None);
    assert_eq!(index.province_at(&m, m.width + 1.0, 10.0), None);
    assert_eq!(index.province_at(&m, 10.0, m.height + 1.0), None);
}

// ---------------------------------------------------------------------------
// Меши
// ---------------------------------------------------------------------------

/// Регрессия: раньше меши на 60k вершин подавались в macroquad одним draw
/// call и обрезались лимитом батча (10k вершин) — карта рисовалась неполной,
/// консоль спамила предупреждениями. Лимиты подняты, чанки режутся;
/// тест гарантирует, что ни один чанк не превышает лимит u16-индексов.
#[test]
fn mesh_chunks_fit_u16_indices() {
    let m = gen::generate(2000, 42);
    let meshes = mesh::build(&m);
    assert!(!meshes.fills.is_empty());
    assert!(!meshes.borders.is_empty());

    let mut total_tris = 0usize;
    for tile in &meshes.fills {
        let chunk = &tile.mesh;
        assert!(
            chunk.vertices.len() <= 65_535,
            "чанк заливки на {} вершин превышает лимит u16-индексов",
            chunk.vertices.len()
        );
        assert_eq!(chunk.indices.len() % 3, 0, "индексы заливки не кратны 3");
        total_tris += chunk.indices.len() / 3;
        for &i in &chunk.indices {
            assert!(
                (i as usize) < chunk.vertices.len(),
                "индекс {} вне диапазона вершин ({})",
                i,
                chunk.vertices.len()
            );
        }
    }
    for tile in &meshes.borders {
        let chunk = &tile.mesh;
        assert!(
            chunk.vertices.len() <= 65_535,
            "чанк границ на {} вершин превышает лимит u16-индексов",
            chunk.vertices.len()
        );
        assert!(
            chunk.indices.len() <= 65_535,
            "чанк границ на {} индексов превышает лимит macroquad — индексы будут обрезаны",
            chunk.indices.len()
        );
        for &i in &chunk.indices {
            assert!(
                (i as usize) < chunk.vertices.len(),
                "индекс границ {} вне диапазона вершин ({})",
                i,
                chunk.vertices.len()
            );
        }
    }
    assert!(total_tris > 0, "меши не содержат ни одного треугольника");
}

/// Регрессия: полоски границ строились из квадов [a,b,c,d], но индексы шли
/// последовательными (0,1,2),(3,4,5),... — второй треугольник квада получался
/// (d, a_next, b_next) и растягивался светлой серой полосой через соседние
/// рёбра, закрашивая заливки. Правильная разбивка квада: (0,1,2) и (0,2,3).
#[test]
fn border_mesh_quads_triangulated_correctly() {
    let m = gen::generate(200, 42);
    let meshes = mesh::build(&m);

    let mut quads = 0usize;
    for tile in &meshes.borders {
        let chunk = &tile.mesh;
        let n = chunk.vertices.len();
        assert_eq!(n % 4, 0, "вершин границ должно быть кратно 4 (квады)");
        assert_eq!(
            chunk.indices.len() % 6,
            0,
            "на квад должно приходиться 2 треугольника (6 индексов)"
        );
        for (q, pair) in chunk.indices.chunks(6).enumerate() {
            let base = (q * 4) as u16;
            assert_eq!(
                pair,
                &[base, base + 1, base + 2, base, base + 2, base + 3][..],
                "квад {} разложен неправильно (последовательные индексы?)",
                q
            );
            quads += 1;
        }
    }
    // 200 провинций у джиттер-сетки — заведомо больше нуля квадов.
    assert!(quads > 0, "меши границ пусты");
}

/// Culling не должен терять видимую геометрию: если bbox примитива пересекает
/// видимую область, примитив обязан присутствовать хотя бы в одном из
/// выбранных для отрисовки тайлов.
#[test]
fn culling_keeps_all_visible_triangles() {
    use std::collections::HashSet;

    fn tri_key(t: &[macroquad::models::Vertex]) -> [u32; 6] {
        [
            t[0].position.x.to_bits(),
            t[0].position.y.to_bits(),
            t[1].position.x.to_bits(),
            t[1].position.y.to_bits(),
            t[2].position.x.to_bits(),
            t[2].position.y.to_bits(),
        ]
    }

    let m = gen::generate(300, 42);
    let meshes = mesh::build(&m);

    // Эталон: все треугольники заливки с их bbox.
    let mut expected: Vec<([f32; 4], [u32; 6])> = Vec::new();
    for tile in &meshes.fills {
        let verts = &tile.mesh.vertices;
        assert_eq!(verts.len() % 3, 0, "вершины заливки должны идти тройками");
        for t in verts.chunks(3) {
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for v in t {
                b[0] = b[0].min(v.position.x);
                b[1] = b[1].min(v.position.y);
                b[2] = b[2].max(v.position.x);
                b[3] = b[3].max(v.position.y);
            }
            expected.push((b, tri_key(t)));
        }
    }
    assert!(!expected.is_empty());

    let mut rng = Lcg::new(0xC0FFEE);
    let mut rects: Vec<[f32; 4]> = vec![
        [0.0, 0.0, m.width, m.height], // вся карта
        [0.0, 0.0, 50.0, 50.0],        // угол
        [m.width - 50.0, m.height - 50.0, m.width, m.height],
        [
            m.width * 0.5 - 200.0,
            m.height * 0.5 - 100.0,
            m.width * 0.5 + 200.0,
            m.height * 0.5 + 100.0,
        ],
    ];
    for _ in 0..8 {
        let w = 100.0 + rng.next_f32() * 600.0;
        let h = 80.0 + rng.next_f32() * 400.0;
        let x = rng.next_f32() * (m.width - w);
        let y = rng.next_f32() * (m.height - h);
        rects.push([x, y, x + w, y + h]);
    }

    for rect in rects {
        let selected: Vec<&mesh::TileMesh> = meshes
            .fills
            .iter()
            .filter(|t| mesh::bounds_intersect(t.bounds, rect))
            .collect();
        assert!(
            !selected.is_empty(),
            "видимый прямоугольник {:?} без тайлов",
            rect
        );
        let present: HashSet<[u32; 6]> = selected
            .iter()
            .flat_map(|t| t.mesh.vertices.chunks(3))
            .map(tri_key)
            .collect();
        let mut lost = 0usize;
        let mut visible = 0usize;
        for (bbox, key) in &expected {
            if !mesh::bounds_intersect(*bbox, rect) {
                continue;
            }
            visible += 1;
            if !present.contains(key) {
                lost += 1;
            }
        }
        assert_eq!(
            lost, 0,
            "в области {:?} потеряно {} из {} видимых треугольников",
            rect, lost, visible
        );
    }
}

/// Разбивка заливок по тайлам не должна терять треугольники: каждый
/// треугольник эталонной триангуляции (earcutr напрямую) обязан встречаться
/// хотя бы в одном тайле — побитово теми же координатами.
#[test]
fn tile_meshes_preserve_all_triangles() {
    use std::collections::HashSet;

    fn vertex_key(v: &macroquad::models::Vertex) -> [u32; 2] {
        [v.position.x.to_bits(), v.position.y.to_bits()]
    }
    fn tri_key(a: [u32; 2], b: [u32; 2], c: [u32; 2]) -> [u32; 6] {
        [a[0], a[1], b[0], b[1], c[0], c[1]]
    }

    let m = gen::generate(300, 42);
    let meshes = mesh::build(&m);

    // Что реально есть в тайлах.
    let mut present: HashSet<[u32; 6]> = HashSet::new();
    for tile in &meshes.fills {
        let verts = &tile.mesh.vertices;
        assert_eq!(verts.len() % 3, 0, "вершины заливки должны идти тройками");
        for tri in verts.chunks(3) {
            present.insert(tri_key(
                vertex_key(&tri[0]),
                vertex_key(&tri[1]),
                vertex_key(&tri[2]),
            ));
        }
    }

    // Эталон: триангулируем каждую провинцию независимо от mesh::build.
    let mut expected = 0usize;
    let mut missing = 0usize;
    for p in &m.provinces {
        let flat: Vec<f32> = p.points.iter().flat_map(|q| [q[0], q[1]]).collect();
        let idx = earcutr::earcut::<f32>(&flat, &[], 2).unwrap_or_default();
        for tri in idx.chunks(3) {
            expected += 1;
            let mut key = [0u32; 6];
            for (k, &vi) in tri.iter().enumerate() {
                key[k * 2] = flat[vi * 2].to_bits();
                key[k * 2 + 1] = flat[vi * 2 + 1].to_bits();
            }
            if !present.contains(&key) {
                missing += 1;
            }
        }
    }
    assert!(expected > 0);
    assert_eq!(
        missing, 0,
        "{} из {} треугольников потеряны при разбивке по тайлам",
        missing, expected
    );
}

#[test]
fn bounds_intersect_basic_cases() {
    let a = [0.0, 0.0, 10.0, 10.0];
    assert!(
        mesh::bounds_intersect(a, [5.0, 5.0, 15.0, 15.0]),
        "пересечение"
    );
    assert!(
        mesh::bounds_intersect(a, [10.0, 10.0, 20.0, 20.0]),
        "касание углом"
    );
    assert!(mesh::bounds_intersect(a, [-5.0, -5.0, 1.0, 1.0]));
    assert!(
        !mesh::bounds_intersect(a, [11.0, 0.0, 20.0, 10.0]),
        "справа"
    );
    assert!(!mesh::bounds_intersect(a, [0.0, 11.0, 10.0, 20.0]), "снизу");
    assert!(!mesh::bounds_intersect(a, [-5.0, -5.0, -1.0, -1.0]));
}

#[test]
fn highlight_mesh_matches_polygon_vertices() {
    let m = gen::generate(50, 42);
    let p = &m.provinces[0];
    let hm = mesh::highlight_mesh(p, [255, 255, 255, 128]).expect("подсветка должна строиться");
    // Для выпуклого полигона Перрона число треугольников = n-2, вершин = 3*(n-2).
    assert_eq!(hm.vertices.len(), 3 * (p.points.len() - 2));
    assert_eq!(hm.indices.len(), hm.vertices.len());
}

// ---------------------------------------------------------------------------
// Сериализация
// ---------------------------------------------------------------------------

#[test]
fn load_or_generate_reads_saved_map() {
    let dir = std::env::temp_dir().join(format!("aoh2_rust_load_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("создание временной папки");
    let path = dir.join("map.ron");
    let m = gen::generate(80, 11);
    let s = ron::ser::to_string_pretty(&m, ron::ser::PrettyConfig::default())
        .expect("сериализация карты");
    std::fs::write(&path, s).expect("запись карты");

    // Параметры генерации другие — но файл есть, должна загрузиться именно карта из него.
    let loaded = map::load_or_generate(&path, 500, 1);
    assert_eq!(
        loaded.provinces.len(),
        m.provinces.len(),
        "должна загрузиться сохранённая карта, а не сгенерироваться заново"
    );
    assert_eq!(loaded.provinces[0].id, m.provinces[0].id);
    assert_eq!(loaded.provinces[0].points, m.provinces[0].points);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_or_generate_recovers_from_corrupt_file() {
    let dir = std::env::temp_dir().join(format!("aoh2_rust_corrupt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("создание временной папки");
    let path = dir.join("map.ron");
    std::fs::write(&path, "это точно не RON-карта").expect("запись мусора");

    let m = map::load_or_generate(&path, 60, 5);
    assert_eq!(
        m.provinces.len(),
        60,
        "повреждённый файл должен заменяться сгенерированной картой"
    );
    let rewritten = std::fs::read_to_string(&path).expect("файл перезаписан");
    assert!(
        ron::from_str::<map::GameMap>(&rewritten).is_ok(),
        "после восстановления файл должен быть валидным RON"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ron_roundtrip_preserves_map() {
    let m = gen::generate(200, 42);
    let s = ron::ser::to_string(&m).expect("сериализация");
    let back: map::GameMap = ron::from_str(&s).expect("десериализация");
    assert_eq!(back.width, m.width);
    assert_eq!(back.height, m.height);
    assert_eq!(back.provinces.len(), m.provinces.len());
    for (a, b) in m.provinces.iter().zip(back.provinces.iter()) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.name, b.name);
        assert_eq!(a.color, b.color);
        assert_eq!(a.points, b.points);
    }
}

// ---------------------------------------------------------------------------
// Базовая геометрия
// ---------------------------------------------------------------------------

#[test]
fn point_in_polygon_basic_cases() {
    // Квадрат 0..2 x 0..2.
    let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
    assert!(map::point_in_polygon(1.0, 1.0, &square));
    assert!(!map::point_in_polygon(3.0, 1.0, &square));
    assert!(!map::point_in_polygon(-1.0, 1.0, &square));

    // Вырожденные полигоны.
    assert!(!map::point_in_polygon(1.0, 1.0, &[]));
    assert!(!map::point_in_polygon(1.0, 1.0, &[[0.0, 0.0], [2.0, 2.0]]));

    // Треугольник: гипотенуза — прямая x + y = 4.
    let tri = [[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]];
    assert!(map::point_in_polygon(1.0, 1.0, &tri));
    assert!(
        map::point_in_polygon(3.0, 0.5, &tri),
        "3 + 0.5 < 4 — внутри"
    );
    assert!(
        !map::point_in_polygon(3.0, 1.5, &tri),
        "3 + 1.5 > 4 — снаружи"
    );
}

#[test]
fn centroid_of_square_is_center() {
    let square = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
    let (c, area) = map::GameMap::centroid(&square);
    assert!((c[0] - 2.0).abs() < 1e-4, "cx = {}", c[0]);
    assert!((c[1] - 2.0).abs() < 1e-4, "cy = {}", c[1]);
    assert!((area - 16.0).abs() < 1e-3, "area = {}", area);
}
