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
        let indexed = index.province_at(x, y);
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
            index.province_at(c[0], c[1]),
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
    assert_eq!(index.province_at(-1.0, -1.0), None);
    assert_eq!(index.province_at(-1.0, 10.0), None);
    assert_eq!(index.province_at(m.width + 1.0, 10.0), None);
    assert_eq!(index.province_at(10.0, m.height + 1.0), None);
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
    for chunk in meshes.fills.iter() {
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
    for chunk in meshes.borders.iter() {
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
    for chunk in &meshes.borders {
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
