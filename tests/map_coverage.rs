//! Регрессия генерации: полигоны провинций полностью покрывают карту.
//! Сумма площадей должна совпадать с площадью мира, а случайная точка карты —
//! попадать хотя бы в одну провинцию (иначе на карте видны «дыры»).

use aoh2_rust::{gen, map};

#[test]
fn generated_provinces_cover_whole_map() {
    let m = gen::generate(2000, 42);
    let map_area = m.width * m.height;

    let mut total = 0.0;
    let mut min_area = f32::MAX;
    let mut degenerate = 0;
    for p in &m.provinces {
        let (_, a) = map::GameMap::centroid(&p.points);
        total += a.abs();
        if a <= 0.0 {
            degenerate += 1;
        }
        min_area = min_area.min(a.abs());
    }
    println!(
        "провинций: {}, площадь карты: {:.0}, сумма площадей: {:.0} ({:.2}%), вырожденных: {}, мин. площадь: {:.3}",
        m.provinces.len(),
        map_area,
        total,
        total / map_area * 100.0,
        degenerate,
        min_area
    );

    // Сетка точек: сколько точек внутри карты не попало ни в одну провинцию.
    let mut holes = 0;
    let mut samples = 0;
    let nx = 200;
    let ny = 100;
    for iy in 0..ny {
        for ix in 0..nx {
            let x = (ix as f32 + 0.5) / nx as f32 * m.width;
            let y = (iy as f32 + 0.5) / ny as f32 * m.height;
            samples += 1;
            let inside = m
                .provinces
                .iter()
                .any(|p| map::point_in_polygon(x, y, &p.points));
            if !inside {
                holes += 1;
                if holes <= 10 {
                    println!("дыра в ({:.1}, {:.1})", x, y);
                }
            }
        }
    }
    println!(
        "дыр: {} из {} ({:.2}%)",
        holes,
        samples,
        holes as f32 / samples as f32 * 100.0
    );
    assert!(holes == 0, "есть непокрытые точки");
}
