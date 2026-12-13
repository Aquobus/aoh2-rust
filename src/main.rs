use aoh2_rust::{map, mesh, view};
use macroquad::prelude::*;
use std::path::PathBuf;

const MAP_FILE: &str = "assets/map.ron";
const FONT_FILE: &str = "assets/PTSans-Regular.ttf";
const PROVINCES: usize = 2000;
const SEED: u64 = 42;

/// Путь к файлу относительно исполняемого файла (exe в target/... — там нет assets/).
fn asset_path(rel: &str) -> PathBuf {
    let p = PathBuf::from(rel);
    if p.exists() {
        return p;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(rel);
            if candidate.exists() {
                return candidate;
            }
        }
    }
    p
}

fn window_conf() -> Conf {
    Conf {
        window_title: "Age of History 2 — Rust".to_string(),
        window_width: 1280,
        window_height: 760,
        window_resizable: true,
        ..Default::default()
    }
}

struct App {
    map: map::GameMap,
    index: map::MapIndex,
    meshes: mesh::MapMeshes,
    camera: Camera2D,
    /// Пикселей на мировую единицу — единственный источник правды о масштабе.
    scale: f32,
    /// Размер экрана на прошлом кадре: при ресайзе окна пересчитываем zoom.
    last_screen: Vec2,
    selected: Option<u32>,
    hovered: Option<u32>,
    pan_drag: Option<Vec2>,
}

/// Допустимый диапазон масштаба относительно «вся карта вписана в экран».
/// 0.5 — можно немного отдалиться, 64 — прилично приблизиться.
const MIN_SCALE_FACTOR: f32 = 0.5;
const MAX_SCALE_FACTOR: f32 = 64.0;

/// Результат фоновой загрузки: всё, что нужно для игры, кроме окна и ввода.
struct LoadedAssets {
    map: map::GameMap,
    index: map::MapIndex,
    meshes: mesh::MapMeshes,
}

/// Загрузка/генерация карты и построение производных структур.
/// Это чистый CPU-код без обращений к GPU, поэтому вызывается в отдельном
/// потоке, чтобы тяжёлая работа не блокировала главный поток (§3 AGENTS.md).
fn load_assets() -> LoadedAssets {
    let path = asset_path(MAP_FILE);
    let map = map::load_or_generate(&path, PROVINCES, SEED);
    let meshes = mesh::build(&map);
    let index = map.index();
    LoadedAssets { map, index, meshes }
}

impl App {
    fn from_assets(assets: LoadedAssets) -> Self {
        let screen = vec2(screen_width(), screen_height());
        let scale = view::fit_scale(vec2(assets.map.width, assets.map.height), screen);
        let camera = Camera2D {
            zoom: view::zoom_for_scale(scale, screen),
            target: vec2(assets.map.width * 0.5, assets.map.height * 0.5),
            ..Default::default()
        };
        Self {
            map: assets.map,
            index: assets.index,
            meshes: assets.meshes,
            camera,
            scale,
            last_screen: screen,
            selected: None,
            hovered: None,
            pan_drag: None,
        }
    }

    /// Применяет масштаб (пикселей на мировую единицу) с ограничением
    /// и пересчитывает компоненты zoom под текущий размер окна.
    fn apply_scale(&mut self, scale: f32) {
        let screen = vec2(screen_width(), screen_height());
        let fit = view::fit_scale(vec2(self.map.width, self.map.height), screen);
        self.scale = scale.clamp(fit * MIN_SCALE_FACTOR, fit * MAX_SCALE_FACTOR);
        self.camera.zoom = view::zoom_for_scale(self.scale, screen);
    }

    fn zoom_at(&mut self, mouse: Vec2, delta: f32) {
        let before = self.camera.screen_to_world(mouse);
        // mouse_wheel: положительное при прокрутке вниз = отдаление.
        self.apply_scale(self.scale * (-delta * 0.1).exp());
        let after = self.camera.screen_to_world(mouse);
        self.camera.target += before - after;
    }

    fn pan(&mut self, dt: f32) {
        let mut dir = vec2(0.0, 0.0);
        if is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) {
            dir.y -= 1.0;
        }
        if is_key_down(KeyCode::S) || is_key_down(KeyCode::Down) {
            dir.y += 1.0;
        }
        if is_key_down(KeyCode::A) || is_key_down(KeyCode::Left) {
            dir.x -= 1.0;
        }
        if is_key_down(KeyCode::D) || is_key_down(KeyCode::Right) {
            dir.x += 1.0;
        }
        if dir != vec2(0.0, 0.0) {
            // 800 пикселей/сек в мировых единицах.
            let wpp = view::world_per_px(self.camera.zoom, vec2(screen_width(), screen_height()));
            self.camera.target += dir.normalize() * (800.0 * dt) * wpp;
        }
    }

    fn update(&mut self, dt: f32) {
        // Ресайз окна: сохраняем масштаб (пикселей на единицу), а не zoom.
        let screen = vec2(screen_width(), screen_height());
        if screen != self.last_screen {
            self.last_screen = screen;
            self.apply_scale(self.scale);
        }

        self.pan(dt);

        // Экранные пиксели курсора — именно их ждёт screen_to_world
        // (mouse_position_local даёт [-1..1], с ним выбор был кривым).
        let (mx, my) = mouse_position();
        let mouse = vec2(mx, my);

        // Зум колесом к курсору.
        let (_, wheel) = mouse_wheel();
        if wheel != 0.0 {
            self.zoom_at(mouse, wheel);
        }

        // Панорама правой кнопкой: world-точка под курсором прижата к курсору.
        if is_mouse_button_pressed(MouseButton::Right) {
            self.pan_drag = Some(mouse);
        }
        if is_mouse_button_down(MouseButton::Right) {
            if let Some(last) = self.pan_drag {
                let world_last = self.camera.screen_to_world(last);
                let world_now = self.camera.screen_to_world(mouse);
                self.camera.target += world_last - world_now;
                self.pan_drag = Some(mouse);
            }
        } else {
            self.pan_drag = None;
        }

        // Наведение и выбор провинции.
        let world = self.camera.screen_to_world(mouse);
        let under = self.index.province_at(&self.map, world.x, world.y);
        self.hovered = under;

        if is_mouse_button_pressed(MouseButton::Left) {
            self.selected = under;
        }
        if is_key_pressed(KeyCode::Escape) {
            self.selected = None;
        }
    }

    /// Скриптовые проверки без участия человека: вызывается с `--selftest`,
    /// результаты пишутся в selftest.log. Возвращает true, если всё ок.
    fn run_selftest(&mut self) -> bool {
        let mut report: Vec<String> = Vec::new();
        let mut ok = true;
        let fail = |report: &mut Vec<String>, ok: &mut bool, msg: String| {
            eprintln!("[FAIL] {}", msg);
            report.push(format!("[FAIL] {}", msg));
            *ok = false;
        };
        let pass = |report: &mut Vec<String>, msg: String| {
            println!("[ok] {}", msg);
            report.push(format!("[ok] {}", msg));
        };

        // Простой детерминированный ГПСЧ (LCG).
        let mut rng: u64 = 0x9E3779B97F4A7C15;
        let next_f = |rng: &mut u64| -> f32 {
            *rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            // Делим на 2^31 (а не на u32::MAX), чтобы получить [0, 1):
            // с прежним делителем «случайные» точки занимали лишь четверть карты.
            ((*rng >> 33) as f32) / ((1u64 << 31) as f32)
        };

        // 1. Целостность мешей.
        let mut max_chunk = 0usize;
        let mut max_indices = 0usize;
        let mut total_tris = 0usize;
        let mut bad_idx = 0usize;
        for tile in self.meshes.fills.iter().chain(self.meshes.borders.iter()) {
            let m = &tile.mesh;
            max_chunk = max_chunk.max(m.vertices.len());
            max_indices = max_indices.max(m.indices.len());
            total_tris += m.indices.len() / 3;
            for &i in &m.indices {
                if i as usize >= m.vertices.len() {
                    bad_idx += 1;
                }
            }
        }
        if bad_idx > 0 {
            fail(
                &mut report,
                &mut ok,
                format!("меши: {} индексов вне диапазона вершин", bad_idx),
            );
        } else {
            pass(
                &mut report,
                format!(
                    "меши: макс. чанк {} вершин, всего {} треугольников, {} тайлов",
                    max_chunk,
                    total_tris,
                    self.meshes.fills.len() + self.meshes.borders.len()
                ),
            );
        }
        if max_chunk > 65_535 || max_indices > 65_535 {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "чанк превышает лимит macroquad: {} вершин, {} индексов",
                    max_chunk, max_indices
                ),
            );
        }

        // 2. Round-trip камеры: world -> screen -> world.
        let w = screen_width();
        let h = screen_height();
        let mut worst_rt = 0.0_f32;
        for _ in 0..200 {
            let wp = vec2(
                next_f(&mut rng) * self.map.width,
                next_f(&mut rng) * self.map.height,
            );
            let sp = self.camera.world_to_screen(wp);
            let back = self.camera.screen_to_world(sp);
            worst_rt = worst_rt.max((back - wp).length());
        }
        if worst_rt > 0.5 {
            fail(
                &mut report,
                &mut ok,
                format!("round-trip камеры: ошибка {:.2} world ед.", worst_rt),
            );
        } else {
            pass(
                &mut report,
                format!("round-trip камеры: ошибка {:.4} world ед.", worst_rt),
            );
        }

        // 3. Выбор: индекс против полного перебора (провинции не пересекаются).
        let mut pick_bad = 0usize;
        let mut pick_checked = 0usize;
        for _ in 0..300 {
            let sp = vec2(next_f(&mut rng) * w, next_f(&mut rng) * h);
            let wp = self.camera.screen_to_world(sp);
            let indexed = self.index.province_at(&self.map, wp.x, wp.y);
            let brute = self
                .map
                .provinces
                .iter()
                .find(|p| map::point_in_polygon(wp.x, wp.y, &p.points))
                .map(|p| p.id);
            pick_checked += 1;
            if indexed != brute {
                pick_bad += 1;
                if pick_bad <= 5 {
                    eprintln!("[pick mismatch] screen ({:.0},{:.0}) world ({:.1},{:.1}): индекс {:?}, перебор {:?}",
                        sp.x, sp.y, wp.x, wp.y, indexed, brute);
                }
            }
        }
        if pick_bad > 0 {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "выбор: {} из {} точек не совпало с перебором",
                    pick_bad, pick_checked
                ),
            );
        } else {
            pass(
                &mut report,
                format!(
                    "выбор: {} случайных точек — совпало с перебором",
                    pick_checked
                ),
            );
        }

        // 4. Центроиды провинций должны попадать в свои провинции.
        let mut centroid_bad = 0usize;
        for p in &self.map.provinces {
            let (c, area) = map::GameMap::centroid(&p.points);
            if area <= 0.0 {
                continue;
            }
            if self.index.province_at(&self.map, c[0], c[1]) != Some(p.id) {
                centroid_bad += 1;
            }
        }
        if centroid_bad > 0 {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "центроиды: {} провинций не находит свой центроид",
                    centroid_bad
                ),
            );
        } else {
            pass(
                &mut report,
                format!(
                    "центроиды: все {} провинций находятся по центру",
                    self.map.provinces.len()
                ),
            );
        }

        // 5. Зум к курсору сохраняет точку под курсором.
        let saved_zoom = self.camera.zoom;
        let saved_target = self.camera.target;
        let saved_scale = self.scale;
        let sp = vec2(w * 0.5, h * 0.5);
        let before = self.camera.screen_to_world(sp);
        self.zoom_at(sp, 1.0); // отдаление
        let after = self.camera.screen_to_world(sp);
        let zoom_err = (after - before).length();
        self.apply_scale(saved_scale);
        self.camera.zoom = saved_zoom;
        self.camera.target = saved_target;
        if zoom_err > 0.5 {
            fail(
                &mut report,
                &mut ok,
                format!("зум к курсору: смещение {:.2} world ед.", zoom_err),
            );
        } else {
            pass(
                &mut report,
                format!("зум к курсору: смещение {:.4} world ед.", zoom_err),
            );
        }

        // 6. Стартовый вид: вся карта должна помещаться в окно, пиксели квадратные.
        let visible = view::visible_world(self.camera.zoom);
        let wpp = view::world_per_px(self.camera.zoom, vec2(w, h));
        if visible.x + 1.0 < self.map.width || visible.y + 1.0 < self.map.height {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "стартовый вид: видно {:.0}x{:.0}, карта {:.0}x{:.0}",
                    visible.x, visible.y, self.map.width, self.map.height
                ),
            );
        } else if (wpp.x - wpp.y).abs() > 1e-3 {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "стартовый вид: пиксели растянуты ({:.5} против {:.5} world/px)",
                    wpp.x, wpp.y
                ),
            );
        } else {
            pass(
                &mut report,
                format!(
                    "стартовый вид: видно {:.0}x{:.0} при карте {:.0}x{:.0}",
                    visible.x, visible.y, self.map.width, self.map.height
                ),
            );
        }

        let summary = if ok {
            "SELFTEST: PASS"
        } else {
            "SELFTEST: FAIL"
        };
        println!("{}", summary);
        report.push(summary.to_string());
        let _ = std::fs::write("selftest.log", report.join("\n"));
        ok
    }

    fn draw(&mut self) {
        clear_background(Color::new(0.04, 0.05, 0.08, 1.0));
        set_camera(&self.camera);

        // Видимая область мира — рисуем только пересекающиеся тайлы.
        let tl = self.camera.screen_to_world(vec2(0.0, 0.0));
        let br = self
            .camera
            .screen_to_world(vec2(screen_width(), screen_height()));
        let vis = view::visible_rect(tl, br);

        // Заполнение провинций.
        for tile in &self.meshes.fills {
            if mesh::bounds_intersect(tile.bounds, vis) {
                draw_mesh(&tile.mesh);
            }
        }
        // Границы.
        for tile in &self.meshes.borders {
            if mesh::bounds_intersect(tile.bounds, vis) {
                draw_mesh(&tile.mesh);
            }
        }

        // Подсветка наведения.
        if let Some(h) = self.hovered {
            if Some(h) != self.selected {
                if let Some(p) = self.map.find(h) {
                    if let Some(m) = mesh::highlight_mesh(p, [255, 255, 255, 70]) {
                        draw_mesh(&m);
                    }
                }
            }
        }
        // Подсветка выбора.
        if let Some(s) = self.selected {
            if let Some(p) = self.map.find(s) {
                if let Some(m) = mesh::highlight_mesh(p, [255, 220, 80, 120]) {
                    draw_mesh(&m);
                }
            }
        }

        set_default_camera();
        self.draw_ui();
    }

    fn draw_ui(&self) {
        // Инфо-панель выбранной провинции.
        if let Some(s) = self.selected {
            if let Some(p) = self.map.find(s) {
                let ([cx, cy], _) = map::GameMap::centroid(&p.points);
                let w = 360.0;
                let h = 96.0;
                let x = screen_width() - w - 16.0;
                let y = 16.0;
                draw_rectangle(
                    x - 8.0,
                    y - 8.0,
                    w + 16.0,
                    h + 16.0,
                    Color::new(0.0, 0.0, 0.0, 0.55),
                );
                draw_text(&p.name, x, y + 28.0, 30.0, WHITE);
                draw_text(
                    format!("ID {}  |  центр ({:.0}, {:.0})", p.id, cx, cy).as_str(),
                    x,
                    y + 62.0,
                    20.0,
                    LIGHTGRAY,
                );
            }
        }

        // HUD: подсказки и счётчик кадров.
        draw_text(
            "ЛКМ — выбрать провинцию | ПКМ/WASD — панорама | колесо — зум | Esc — снять выбор",
            16.0,
            screen_height() - 16.0,
            18.0,
            GRAY,
        );
        draw_text(
            format!("FPS: {}", get_fps()).as_str(),
            screen_width() - 90.0,
            screen_height() - 16.0,
            18.0,
            if get_fps() >= 50 { GREEN } else { YELLOW },
        );
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    // Лимит батча по умолчанию 10k вершин / 5k индексов на draw call —
    // наши меши больше, macroquad резал их и спамил предупреждениями.
    gl_set_drawcall_buffer_capacity(65_535, 65_535);

    // Шрифт с кириллицей.
    let font_path = asset_path(FONT_FILE);
    let font_path_str = font_path.to_string_lossy();
    match load_ttf_font(&font_path_str).await {
        Ok(font) => set_default_font(font),
        Err(e) => eprintln!("Не удалось загрузить шрифт {:?}: {}", font_path, e),
    }

    let args: Vec<String> = std::env::args().collect();

    // Режим бенчмарков: замерить ключевые этапы, записать bench.log и выйти.
    // До загрузки игры, чтобы не мерить лишнее и не греть кэш чужой работой.
    if args.iter().any(|a| a == "--bench") {
        let report = aoh2_rust::bench::run(PROVINCES, SEED);
        std::process::exit(if report.ok { 0 } else { 1 });
    }

    // Режим автотеста: карту грузим синхронно (проверки не должны ждать
    // кадров анимации), прогоняем проверки, пишем selftest.log и выходим.
    if args.iter().any(|a| a == "--selftest") {
        let mut app = App::from_assets(load_assets());
        let ok = app.run_selftest();
        std::process::exit(if ok { 0 } else { 1 });
    }

    // Обычный запуск: тяжёлую загрузку — в фоновый поток, окно показывает
    // экран прогресса и остаётся отзывчивым.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Если приёмник уже закрыт — это не ошибка, просто некому отдать.
        let _ = tx.send(load_assets());
    });
    let mut stage = Stage::Loading {
        rx,
        since: std::time::Instant::now(),
    };

    loop {
        match &mut stage {
            Stage::Loading { rx, since } => {
                draw_loading(since.elapsed().as_secs_f32());
                if let Ok(assets) = rx.try_recv() {
                    stage = Stage::Ready(Box::new(App::from_assets(assets)));
                }
            }
            Stage::Ready(app) => {
                let dt = get_frame_time();
                app.update(dt);
                app.draw();
            }
        }
        next_frame().await
    }
}

/// Стадия запуска приложения: асинхронная загрузка карты или уже готовая игра.
enum Stage {
    Loading {
        rx: std::sync::mpsc::Receiver<LoadedAssets>,
        since: std::time::Instant,
    },
    Ready(Box<App>),
}

/// Экран прогресса, пока фоновый поток грузит/генерирует карту.
fn draw_loading(elapsed: f32) {
    clear_background(Color::new(0.04, 0.05, 0.08, 1.0));
    let w = screen_width();
    let h = screen_height();
    let text = "Загрузка карты";
    let font_size = 30.0;
    let dims = measure_text(text, None, font_size as u16, 1.0);
    draw_text(text, (w - dims.width) * 0.5, h * 0.5, font_size, LIGHTGRAY);
    // Анимированные точки — простой индикатор, что работа идёт.
    let dots = ".".repeat((elapsed * 2.0) as usize % 4);
    if !dots.is_empty() {
        draw_text(&dots, (w + dims.width) * 0.5, h * 0.5, font_size, LIGHTGRAY);
    }
}
