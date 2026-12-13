//! Бенчмарки производительности ключевых этапов запуска.
//! Вызываются из бинарника с `--bench`, результаты пишутся в bench.log.
//!
//! Пороги (`*_MAX`) — НЕ целевые показатели, а очень грубые предохранители:
//! они ловят только многократные регрессии (скачок в разы), но не шум.
//! Базовые значения замерены на машине разработчика и умножены на запас.
//! Любая оптимизация/регрессия должна сопровождаться обновлением
//! bench.log, чтобы пороги оставались осмысленными.

use std::time::Instant;

use crate::{gen, mesh};

/// Пороги-предохранители от многократных регрессий. Запас тройной:
/// замеряли в debug-сборке (1200 мс на машине разработчика), порог
/// должен ловить регрессию в разы, а не шум от другой машины.
const GEN_MS_MAX: u128 = 4_000;
const SERIALIZE_MS_MAX: u128 = 2_000;
const INDEX_MS_MAX: u128 = 1_000;
const MESH_MS_MAX: u128 = 2_000;
/// Среднее время одного pick-запроса, микросекунды.
const PICK_AVG_US_MAX: u128 = 500;

/// Сколько точек прогоняем через индекс при замере pick.
const PICK_SAMPLES: u64 = 200_000;

pub struct BenchReport {
    pub lines: Vec<String>,
    pub ok: bool,
}

pub fn run(provinces: usize, seed: u64) -> BenchReport {
    let mut lines: Vec<String> = Vec::new();
    let mut ok = true;

    let check = |lines: &mut Vec<String>, ok: &mut bool, cond: bool, msg: String| {
        if cond {
            println!("[ok] {}", msg);
            lines.push(format!("[ok] {}", msg));
        } else {
            eprintln!("[FAIL] {}", msg);
            lines.push(format!("[FAIL] {}", msg));
            *ok = false;
        }
    };

    // 1. Генерация карты.
    let t = Instant::now();
    let m = gen::generate(provinces, seed);
    let gen_ms = t.elapsed().as_millis();
    check(
        &mut lines,
        &mut ok,
        gen_ms <= GEN_MS_MAX,
        format!(
            "генерация {} провинций: {} мс (порог {})",
            provinces, gen_ms, GEN_MS_MAX
        ),
    );

    // 2. Сериализация в RON.
    let t = Instant::now();
    let ron = ron::ser::to_string(&m).unwrap_or_default();
    let ser_ms = t.elapsed().as_millis();
    check(
        &mut lines,
        &mut ok,
        ser_ms <= SERIALIZE_MS_MAX,
        format!(
            "сериализация RON: {} мс, {} КБ (порог {})",
            ser_ms,
            ron.len() / 1024,
            SERIALIZE_MS_MAX
        ),
    );

    // 3. Построение пространственного индекса.
    let t = Instant::now();
    let index = m.index();
    let index_ms = t.elapsed().as_millis();
    check(
        &mut lines,
        &mut ok,
        index_ms <= INDEX_MS_MAX,
        format!(
            "построение индекса: {} мс (порог {})",
            index_ms, INDEX_MS_MAX
        ),
    );

    // 4. Построение мешей.
    let t = Instant::now();
    let meshes = mesh::build(&m);
    let mesh_ms = t.elapsed().as_millis();
    let tiles = meshes.fills.len() + meshes.borders.len();
    check(
        &mut lines,
        &mut ok,
        mesh_ms <= MESH_MS_MAX,
        format!(
            "построение мешей: {} мс, {} тайлов (порог {})",
            mesh_ms, tiles, MESH_MS_MAX
        ),
    );

    // 5. Pick-запросы через индекс: детерминированные точки (LCG).
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_f = || -> f32 {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        // Делим на 2^31, а не на u32::MAX: иначе точки занимают лишь четверть карты.
        ((rng >> 33) as f32) / ((1u64 << 31) as f32)
    };
    let mut hits = 0usize;
    let t = Instant::now();
    for _ in 0..PICK_SAMPLES {
        let x = next_f() * m.width;
        let y = next_f() * m.height;
        if index.province_at(&m, x, y).is_some() {
            hits += 1;
        }
    }
    let total_us = t.elapsed().as_micros();
    let avg_us = total_us / PICK_SAMPLES as u128;
    check(
        &mut lines,
        &mut ok,
        avg_us <= PICK_AVG_US_MAX,
        format!(
            "pick: {} запросов за {} мкс, в среднем {} мкс/запрос, попаданий {} (порог {} мкс)",
            PICK_SAMPLES, total_us, avg_us, hits, PICK_AVG_US_MAX
        ),
    );
    // Быстрый индекс не должен терять точки: замерено 199 999 попаданий из 200 000.
    check(
        &mut lines,
        &mut ok,
        hits as u64 * 100 >= PICK_SAMPLES * 99,
        format!(
            "pick-попадания: {} из {} (ожидается не меньше 99%)",
            hits, PICK_SAMPLES
        ),
    );

    let summary = if ok { "BENCH: PASS" } else { "BENCH: FAIL" };
    println!("{}", summary);
    lines.push(summary.to_string());
    let _ = std::fs::write("bench.log", lines.join("\n"));

    BenchReport { lines, ok }
}
