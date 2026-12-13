mod army_ui;
mod borders;
mod campaign_ui;
mod thematic;
mod war_ui;
use aoh2_rust::campaign::Campaign;
#[cfg(windows)]
mod mouse_capture;
use aoh2_rust::{
    geography::{Connection, Terrain},
    lod::{self, Detail, Layer},
    map, mesh,
    politics::Politics,
    view,
};
const COUNTRIES: usize = 50;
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
    window_settings(std::env::args_os().skip(1).any(|arg| arg == "--vsync"))
}

fn window_settings(vsync: bool) -> Conf {
    Conf {
        window_title: "Age of History 2 — Rust".to_string(),
        window_width: 1280,
        window_height: 760,
        window_resizable: true,
        platform: macroquad::miniquad::conf::Platform {
            swap_interval: Some(i32::from(vsync)),
            ..Default::default()
        },
        ..Default::default()
    }
}

struct App {
    treaty: war_ui::TreatyUi,
    group: army_ui::Selection,
    marching: bool,
    army_note: Option<&'static str>,
    mode: thematic::Mode,
    map_range: Option<thematic::Range>,
    fade_start: Option<f64>,
    budget_open: bool,
    #[cfg(windows)]
    slider_capture: Option<mouse_capture::Capture>,
    pressed_action: Option<campaign_ui::Action>,
    border_material: Option<Material>,
    geometry_error: Option<&'static str>,
    overview: Layer,
    detailed: Option<[Layer; 2]>,
    politics: Option<Politics>,
    campaign: Option<Campaign>,
    capitals: Vec<Vec2>,
    labels: std::collections::HashMap<u32, Vec2>,
    camera: Camera2D,
    /// Пикселей на мировую единицу — текущий (отрисовываемый) масштаб.
    scale: f32,
    /// Масштаб, к которому плавно движется `scale` после прокрутки колеса.
    zoom_target: f32,
    /// Размер экрана на прошлом кадре: при ресайзе окна пересчитываем zoom.
    last_screen: Vec2,
    // Ограничения промежуточного размера окна не меняют выбранный масштаб.
    preferred_scale: f32,
    resize_cursor: Option<Vec2>,
    selected: Option<u32>,
    hovered: Option<u32>,
    pan_drag: Option<PanDrag>,
    coast: Vec2,
    last_click: Option<(f64, Vec2)>,
    reset_zoom: Option<ResetZoom>,
}

/// Допустимый диапазон масштаба относительно «вся карта вписана в экран».
/// 0.5 — можно немного отдалиться, 64 — прилично приблизиться.
const DEFAULT_SCALE_FACTOR: f32 = 8.0;
const MIN_SCALE_FACTOR: f32 = 0.5;
const MAX_SCALE_FACTOR: f32 = 64.0;

/// Время (с), за которое масштаб догоняет цель при плавном зуме.
const ZOOM_SMOOTH_SECONDS: f32 = 0.08;

/// Результат фоновой загрузки: всё, что нужно для игры, кроме окна и ввода.
struct LoadedAssets {
    labels: std::collections::HashMap<u32, Vec2>,
    geometry_error: Option<&'static str>,
    overview: Layer,
    detailed: Option<[Layer; 2]>,
    politics: Option<Politics>,
    campaign: Option<Campaign>,
}

/// Загрузка/генерация карты и построение производных структур.
/// Это чистый CPU-код без обращений к GPU, поэтому вызывается в отдельном
/// потоке, чтобы тяжёлая работа не блокировала главный поток (§3 AGENTS.md).
fn load_assets() -> LoadedAssets {
    let path = asset_path(MAP_FILE);
    let map = map::load_or_generate(&path, PROVINCES, SEED);
    prepare(map)
}

fn prepare(mut map: map::GameMap) -> LoadedAssets {
    use aoh2_rust::topology::Topology;
    let mut geometry_error = None;
    let topology = Topology::build(&map).or_else(|e| {
        geometry_error = Some(e);
        eprintln!(
            "Ошибка геометрии: {e}. Использую временную тестовую карту, исходный файл сохранён."
        );
        map = aoh2_rust::gen::generate(PROVINCES, SEED);
        Topology::build(&map)
    });
    let politics = topology
        .and_then(|t| {
            if std::env::args_os().any(|a| a == "--flat-map") {
                Politics::from_topology(t, COUNTRIES, SEED)
            } else {
                Politics::procedural(&mut map, t, COUNTRIES, SEED)
            }
        })
        .map_err(|e| eprintln!("Политическая карта недоступна: {e}"))
        .ok();
    let detailed = politics.as_ref().map(|world| {
        let [region, local] = lod::refine(&mut map, world, SEED);
        [
            Layer::new(region, Some(world), Detail::Region),
            Layer::new(local, Some(world), Detail::Local),
        ]
    });
    LoadedAssets {
        labels: map
            .provinces
            .iter()
            .filter(|p| politics.as_ref().is_some_and(|w| w.owner(p.id).is_some()))
            .map(|p| (p.id, Vec2::from(p.label_point())))
            .collect(),
        campaign: politics
            .as_ref()
            .map(|world| Campaign::new(&map, world, SEED)),
        geometry_error,
        overview: Layer::new(map, politics.as_ref(), Detail::Overview),
        detailed,
        politics,
    }
}

impl App {
    fn wraps(&self) -> bool {
        self.politics.as_ref().is_some_and(|p| p.geography.wraps())
    }
    fn pick_world(&self, point: Vec2) -> Option<u32> {
        let x = if self.wraps() {
            view::wrap_x(point.x, self.overview.map.width)
        } else {
            point.x
        };
        self.layer().pick(x, point.y, self.contour_scale())
    }
    fn contour_scale(&self) -> f32 {
        if self.border_material.is_some() && self.detailed.is_some() {
            self.scale
        } else {
            0.
        }
    }

    fn highlight(&self, id: u32, color: [u8; 4]) {
        if let Some(p) = self.layer().map.find(id) {
            let scale = self.contour_scale();
            let contour;
            let visible = if !p.complex() && Detail::blend(scale) < 1. {
                contour = map::Province {
                    holes: vec![],
                    parts: vec![],
                    id,
                    name: String::new(),
                    color: p.color,
                    points: (0..p.points.len())
                        .map(|i| lod::contour_point(&p.points, i, scale))
                        .collect(),
                };
                &contour
            } else {
                p
            };
            if let Some(m) = mesh::highlight_mesh(visible, color) {
                draw_mesh(&m);
            }
        }
    }

    fn layer(&self) -> &Layer {
        match (&self.detailed, Detail::at(self.scale)) {
            (Some([region, _]), Detail::Region) => region,
            (Some([_, local]), Detail::Local) => local,
            _ => &self.overview,
        }
    }

    fn from_assets(assets: LoadedAssets) -> Self {
        let screen = vec2(screen_width(), screen_height());
        let scale = DEFAULT_SCALE_FACTOR
            * view::fit_scale(
                vec2(assets.overview.map.width, assets.overview.map.height),
                screen,
            );
        let camera = Camera2D {
            zoom: view::zoom_for_scale(scale, screen),
            target: vec2(
                assets.overview.map.width * 0.5,
                assets.overview.map.height * 0.5,
            ),
            ..Default::default()
        };
        let capitals = assets
            .politics
            .iter()
            .flat_map(|w| &w.countries)
            .filter_map(|c| assets.labels.get(&c.capital).copied())
            .collect();
        Self {
            border_material: borders::material(),
            capitals,
            labels: assets.labels,
            geometry_error: assets.geometry_error,
            overview: assets.overview,
            detailed: assets.detailed,
            politics: assets.politics,
            campaign: assets.campaign,
            #[cfg(windows)]
            slider_capture: None,
            pressed_action: None,
            mode: thematic::Mode::Political,
            map_range: None,
            fade_start: None,
            budget_open: false,
            group: Default::default(),
            treaty: Default::default(),
            marching: false,
            army_note: None,
            camera,
            scale,
            zoom_target: scale,
            last_screen: screen,
            preferred_scale: scale,
            resize_cursor: None,
            selected: None,
            hovered: None,
            pan_drag: None,
            coast: Vec2::ZERO,
            last_click: None,
            reset_zoom: None,
        }
    }

    /// Допустимые пределы масштаба для текущего размера окна.
    fn fit_scale(&self) -> f32 {
        let screen = vec2(screen_width(), screen_height());
        view::fit_scale(
            vec2(self.overview.map.width, self.overview.map.height),
            screen,
        )
    }

    fn scale_limits(&self) -> (f32, f32) {
        let fit = self.fit_scale();
        (fit * MIN_SCALE_FACTOR, fit * MAX_SCALE_FACTOR)
    }

    /// Применяет масштаб (пикселей на мировую единицу) с ограничением
    /// и пересчитывает компоненты zoom под текущий размер окна.
    /// Возвращает фактически применённый масштаб.
    fn set_scale(&mut self, scale: f32) -> f32 {
        let (lo, hi) = self.scale_limits();
        let applied = scale.clamp(lo, hi);
        let screen = vec2(screen_width(), screen_height());
        self.preferred_scale = applied;
        self.scale = applied;
        self.camera.zoom = view::zoom_for_scale(applied, screen);
        applied
    }

    /// Меняет масштаб так, чтобы мировая точка под `anchor` (экранные пиксели)
    /// осталась на месте.
    fn zoom_about(&mut self, anchor: Vec2, new_scale: f32) {
        let before = self.camera.screen_to_world(anchor);
        self.set_scale(new_scale);
        let after = self.camera.screen_to_world(anchor);
        self.camera.target += before - after;
    }

    /// Запрос зума от колеса: `notches` в делениях, положительное — приближение.
    /// Меняет только цель; сам масштаб догоняет её в `update_zoom`.
    fn zoom_request(&mut self, notches: f32) {
        let (lo, hi) = self.scale_limits();
        if self.reset_zoom.take().is_some() {
            self.zoom_target = self.scale;
        }
        self.zoom_target = view::scale_after_wheel(self.zoom_target, notches).clamp(lo, hi);
    }

    /// Плавно ведёт масштаб к цели, удерживая точку под курсором.
    fn update_zoom(&mut self, dt: f32, anchor: Vec2) {
        if let Some(reset) = self.reset_zoom {
            let (scale, done) = reset.sample(get_time(), self.zoom_target);
            self.zoom_about(reset.anchor, scale);
            if done {
                self.reset_zoom = None;
            }
            return;
        }
        let delta = self.zoom_target - self.scale;
        // Разница меньше 0.1% не видна — не тратим кадры на бесконечное сближение.
        if delta.abs() <= self.zoom_target * 1e-3 {
            return;
        }
        let k = view::smoothing_factor(dt, ZOOM_SMOOTH_SECONDS);
        self.zoom_about(anchor, self.scale + delta * k);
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
            self.coast = Vec2::ZERO;
            let wpp = view::world_per_px(self.camera.zoom, vec2(screen_width(), screen_height()));
            self.camera.target += dir.normalize() * (800.0 * dt) * wpp;
        }
    }

    fn resize(&mut self, screen: Vec2, mouse: Vec2) {
        if screen != self.last_screen {
            self.coast = Vec2::ZERO;
            self.last_screen = screen;
            self.reset_zoom = None;
            self.last_click = None;
            let fit = view::fit_scale(
                vec2(self.overview.map.width, self.overview.map.height),
                screen,
            );
            // Не отдаляем карту из-за временного уменьшения высоты до нескольких пикселей.
            self.scale = self.preferred_scale.max(fit * MIN_SCALE_FACTOR);
            self.hovered = None;
            self.resize_cursor = Some(mouse);
            self.camera.zoom = view::zoom_for_scale(self.scale, screen);
            self.zoom_target = self.scale;
        } else if self.resize_cursor.is_some_and(|old| old != mouse) {
            self.resize_cursor = None;
        }
    }

    fn update(&mut self, dt: f32) {
        let screen = vec2(screen_width(), screen_height());
        let mouse: Vec2 = mouse_position().into();
        self.resize(screen, mouse);
        self.pan(dt);

        let over_panel = self.campaign_input(mouse);

        // Зум колесом к курсору. wheel_notches: Windows отдаёт ±120 за щелчок,
        // без нормализации один щелчок упирал масштаб в предел.
        let (_, wheel) = mouse_wheel();
        if wheel != 0.0 && !over_panel {
            self.coast = Vec2::ZERO;
            self.last_click = None;
            self.zoom_request(view::wheel_notches(wheel));
        }
        self.update_zoom(dt, mouse);
        if std::env::var_os("AOH2_ZOOM_LOG").is_some() {
            eprintln!("ZOOM {:.4} -> {:.4}", self.scale, self.zoom_target);
        }

        for button in [MouseButton::Left, MouseButton::Right] {
            if !over_panel && is_mouse_button_pressed(button) && self.pan_drag.is_none() {
                self.coast = Vec2::ZERO;
                self.pan_drag = PanDrag::begin(button, mouse);
                if button == MouseButton::Left
                    && (self.group.frame
                        || is_key_down(KeyCode::LeftShift)
                        || is_key_down(KeyCode::RightShift))
                    && self.campaign.as_ref().and_then(|g| g.player()).is_some()
                {
                    if let Some(drag) = &mut self.pan_drag {
                        drag.box_start = Some(mouse);
                    }
                }
            }
        }
        #[cfg(windows)]
        if cancel_lost_drag(&mut self.pan_drag, mouse_capture::Capture::active) {
            self.last_click = None;
            self.coast = Vec2::ZERO;
        }
        let mut select = false;
        let mut cancel = false;
        let mut frame = None;
        if let Some(drag) = &mut self.pan_drag {
            let released = is_mouse_button_released(drag.button);
            if released || is_mouse_button_down(drag.button) {
                if let Some(start) = drag.box_start {
                    if released {
                        frame = Some(army_ui::frame_rect(start, mouse));
                    }
                } else {
                    drag.track(mouse, dt);
                    if let Some(last) = drag.advance(mouse) {
                        self.last_click = None;
                        self.camera.target +=
                            self.camera.screen_to_world(last) - self.camera.screen_to_world(mouse);
                    }
                    select = released && drag.is_click();
                    if released {
                        cancel = drag.button == MouseButton::Right && !drag.moving;
                        self.coast = drag.release_velocity();
                    }
                }
            }
            if released || !is_mouse_button_down(drag.button) {
                self.pan_drag = None;
            }
        } else if self.coast != Vec2::ZERO {
            let shift = coast_step(&mut self.coast, dt);
            self.camera.target +=
                self.camera.screen_to_world(mouse) - self.camera.screen_to_world(mouse + shift);
        }

        if self.wraps() {
            self.camera.target.x = view::wrap_x(self.camera.target.x, self.overview.map.width);
        }
        if let Some(area) = frame {
            self.select_armies(self.armies_in(area, true));
            return;
        }
        if cancel {
            self.group.frame = false;
            self.marching = false;
            self.army_note = None;
            self.last_click = None;
        }
        // Наведение и выбор провинции.
        let under = if over_panel || (self.resize_cursor.is_some() && !select) {
            None
        } else {
            self.pick_world(self.camera.screen_to_world(mouse))
        };
        let badge = if !over_panel && (select || (self.marching && self.resize_cursor.is_none())) {
            self.armies_in(Rect::new(mouse.x, mouse.y, 0.1, 0.1), false)
                .last()
                .copied()
        } else {
            None
        };
        let under = badge.or(under);
        self.hovered = under;
        self.preview_target(under);

        if select && !over_panel {
            self.treaty.confirm = None;
            if self.marching {
                self.choose_target(under);
                return;
            }
            if let Some(id) = badge {
                if self
                    .campaign
                    .as_ref()
                    .is_some_and(|g| g.army(id).is_some_and(|a| Some(a.country) == g.player()))
                {
                    self.select_armies(vec![id]);
                    return;
                }
            }
            self.army_note = None;
            self.selected = under;
            let now = get_time();
            if double_click(&mut self.last_click, now, mouse) {
                self.zoom_target = self.fit_scale() * DEFAULT_SCALE_FACTOR;
                self.reset_zoom = Some(ResetZoom {
                    start: now,
                    from: self.scale,
                    anchor: mouse,
                });
            }
        }
        if is_key_pressed(KeyCode::Escape) {
            if self.treaty.confirm.take().is_some() {
                return;
            }
            if !self.marching && !self.group.frame {
                self.selected = None;
            }
            self.group.frame = false;
            if self
                .pan_drag
                .as_ref()
                .is_some_and(|d| d.box_start.is_some())
            {
                self.pan_drag = None;
            }
            self.marching = false;
            self.army_note = None;
            self.last_click = None;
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

        if let Some(e) = self.geometry_error {
            fail(&mut report, &mut ok, format!("Ошибка исходной карты: {e}"));
        } else if let Some(world) = &self.politics {
            let t = &world.topology;
            let shared = t.edges().iter().filter(|e| e.second.is_some()).count();
            pass(
                &mut report,
                format!(
                    "Топология: {} вершин, {} рёбер, {} общих",
                    t.vertex_count(),
                    t.edges().len(),
                    shared
                ),
            );
        }
        match borders::check(self.border_material.as_ref()) {
            Ok(msg) => pass(&mut report, msg),
            Err(msg) => fail(&mut report, &mut ok, msg),
        }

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

        if let Some(world) = &self.politics {
            let g = &world.geography;
            let land = self
                .overview
                .map
                .provinces
                .iter()
                .filter(|p| g.terrain(p.id).land())
                .count();
            if g.wraps() {
                pass(
                    &mut report,
                    format!(
                        "Материки {}, острова {}, озёра {}, суша {}, вода {}",
                        g.continents,
                        g.islands,
                        g.lakes,
                        land,
                        self.overview.map.provinces.len() - land
                    ),
                );
            }
            if world.countries.len() == COUNTRIES.min(land)
                && world
                    .countries
                    .iter()
                    .all(|c| world.owner(c.capital) == Some(c))
                && self
                    .overview
                    .map
                    .provinces
                    .iter()
                    .all(|p| world.owner(p.id).is_some() == g.terrain(p.id).land())
            {
                pass(
                    &mut report,
                    format!(
                        "Государств: {}, вся суша распределена, вода нейтральна",
                        world.countries.len()
                    ),
                );
            } else {
                fail(
                    &mut report,
                    &mut ok,
                    "Ошибка распределения территорий".into(),
                );
            }
        } else {
            fail(&mut report, &mut ok, "Нет политической карты".into());
        }

        // 1. Целостность мешей.
        let mut max_chunk = 0usize;
        let mut max_indices = 0usize;
        let mut total_tris = 0usize;
        let mut bad_idx = 0usize;
        let mut tiles = 0;
        for tile in std::iter::once(&self.overview)
            .chain(self.detailed.iter().flatten())
            .flat_map(|l| l.meshes.fills.iter().chain(&l.meshes.borders))
        {
            tiles += 1;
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
                    max_chunk, total_tris, tiles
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
                next_f(&mut rng) * self.overview.map.width,
                next_f(&mut rng) * self.overview.map.height,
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
            let indexed = self
                .overview
                .index
                .province_at(&self.overview.map, wp.x, wp.y);
            let brute = self
                .overview
                .map
                .provinces
                .iter()
                .find(|p| p.contains(wp.x, wp.y))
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

        // 4. Для невыпуклых контуров и отверстий центроид может оказаться снаружи.
        let mut centroid_bad = 0usize;
        for p in &self.overview.map.provinces {
            let (center, area) = map::GameMap::centroid(&p.points);
            let c = if !p.complex() && lod::convex(&p.points) {
                center
            } else {
                p.label_point()
            };
            if area <= 0.0 {
                continue;
            }
            if self
                .overview
                .index
                .province_at(&self.overview.map, c[0], c[1])
                != Some(p.id)
            {
                centroid_bad += 1;
            }
        }
        if centroid_bad > 0 {
            fail(
                &mut report,
                &mut ok,
                format!("Внутренняя точка не найдена в {} провинциях", centroid_bad),
            );
        } else {
            pass(
                &mut report,
                format!(
                    "Проверены центроиды и внутренние точки всех {} провинций",
                    self.overview.map.provinces.len()
                ),
            );
        }

        // 5. Зум к курсору сохраняет точку под курсором.
        let saved_zoom = self.camera.zoom;
        let saved_target = self.camera.target;
        let saved_scale = self.scale;
        let saved_zoom_target = self.zoom_target;
        let sp = vec2(w * 0.5, h * 0.5);
        let before = self.camera.screen_to_world(sp);
        // Один щелчок колеса: ровно тот же путь, что проходит реальный ввод.
        self.zoom_request(view::wheel_notches(-view::WHEEL_NOTCH));
        self.update_zoom(1.0, sp); // догнать цель в одном кадре
        let after = self.camera.screen_to_world(sp);
        let zoom_err = (after - before).length();
        let zoomed_out = self.scale < saved_scale;
        // Один щелчок обязан менять масштаб примерно на ZOOM_PER_NOTCH, а не
        // прыгать в предел: именно это и было багом «либо 100%, либо 0».
        let step = saved_scale / self.scale;
        self.preferred_scale = saved_scale;
        self.scale = saved_scale;
        self.zoom_target = saved_zoom_target;
        self.camera.zoom = saved_zoom;
        self.camera.target = saved_target;
        if zoom_err > 0.5 {
            fail(
                &mut report,
                &mut ok,
                format!("зум к курсору: смещение {:.2} world ед.", zoom_err),
            );
        } else if !zoomed_out {
            fail(
                &mut report,
                &mut ok,
                "зум колесом: прокрутка вниз не уменьшила масштаб".to_string(),
            );
        } else if !(1.05..=1.35).contains(&step) {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "зум колесом: один щелчок изменил масштаб в {:.2} раза (ожидалось ~{:.2}) — сырая дельта колеса не нормализована?",
                    step,
                    view::ZOOM_PER_NOTCH
                ),
            );
        } else {
            pass(
                &mut report,
                format!(
                    "зум к курсору: смещение {:.4} world ед., шаг щелчка x{:.2}",
                    zoom_err, step
                ),
            );
        }

        // 6. Плавность зума: первый кадр проходит лишь часть пути, за ~0.6 с
        // масштаб доходит до цели. Без сглаживания «прыжок» был бы за 1 кадр.
        let saved_scale = self.scale;
        let saved_zoom_target = self.zoom_target;
        let saved_target = self.camera.target;
        self.zoom_request(1.0); // один щелчок вверх — приближение
        let goal = self.zoom_target;
        let dt = 1.0 / 60.0;
        self.update_zoom(dt, sp);
        let first_frame = self.scale;
        let first_share = (first_frame - saved_scale) / (goal - saved_scale);
        for _ in 0..36 {
            self.update_zoom(dt, sp); // ещё 0.6 с
        }
        let converged = (self.scale - goal).abs() <= goal * 1e-3;
        self.preferred_scale = saved_scale;
        self.scale = saved_scale;
        self.zoom_target = saved_zoom_target;
        self.camera.target = saved_target;
        self.camera.zoom = view::zoom_for_scale(saved_scale, vec2(w, h));
        if !(0.05..0.45).contains(&first_share) {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "плавный зум: за первый кадр пройдено {:.0}% пути — рывок",
                    first_share * 100.0
                ),
            );
        } else if !converged {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "плавный зум: за 0.6 с масштаб {:.4} не дошёл до цели {:.4}",
                    self.scale, goal
                ),
            );
        } else {
            pass(
                &mut report,
                format!(
                    "плавный зум: первый кадр {:.0}% пути, за 0.6 с дошёл до цели",
                    first_share * 100.0
                ),
            );
        }

        // 7. Проверяем и обзор всей карты, и стартовое приближение.
        let overview = view::visible_world(view::zoom_for_scale(self.fit_scale(), vec2(w, h)));
        if overview.x + 1.0 < self.overview.map.width || overview.y + 1.0 < self.overview.map.height
        {
            fail(
                &mut report,
                &mut ok,
                "обзор: карта не помещается в окно".to_string(),
            );
        } else {
            pass(
                &mut report,
                "обзор: вся карта помещается в окно".to_string(),
            );
        }
        let visible = view::visible_world(self.camera.zoom);
        let wpp = view::world_per_px(self.camera.zoom, vec2(w, h));
        if (overview / visible - Vec2::splat(8.0)).abs().max_element() > 1e-3 {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "стартовый вид ×8: видно {:.0}x{:.0}, карта {:.0}x{:.0}",
                    visible.x, visible.y, self.overview.map.width, self.overview.map.height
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
                    "стартовый вид ×8: видно {:.0}x{:.0} при карте {:.0}x{:.0}",
                    visible.x, visible.y, self.overview.map.width, self.overview.map.height
                ),
            );
        }

        if self.wraps() {
            let width = self.overview.map.width;
            let mut good = true;
            for p in &self.overview.map.provinces {
                let [x, y] = p.label_point();
                for offset in [-width, width] {
                    if self.pick_world(vec2(x + offset, y)) != Some(p.id) {
                        good = false;
                        break;
                    }
                }
            }
            if good {
                pass(
                    &mut report,
                    "Выбор на обеих копиях мира совпал с исходной картой".into(),
                )
            } else {
                fail(
                    &mut report,
                    &mut ok,
                    "Нарушена циклическая прокрутка мира".into(),
                )
            }
        }

        let first = self
            .politics
            .as_ref()
            .and_then(|w| w.countries.first())
            .map(|c| (c.id, c.capital));
        if let Some((id, capital)) = first {
            self.selected = Some(capital);
            self.act(campaign_ui::Action::Start);
            self.act(campaign_ui::Action::Quick);
            let forecast = self
                .campaign
                .as_ref()
                .and_then(|game| game.nation(id))
                .map(|n| n.treasury.saturating_add_signed(n.net()));
            self.act(campaign_ui::Action::Next);
            if self.campaign.as_ref().is_some_and(|game| {
                game.player() == Some(id)
                    && game.turn() == 2
                    && game.date() == (1440, 2)
                    && game
                        .nation(id)
                        .is_some_and(|n| n.policy.investment == 40 && Some(n.treasury) == forecast)
            }) {
                pass(
                    &mut report,
                    "Старт партии, инвестиции, доход и календарь проверены".into(),
                );
            } else {
                fail(&mut report, &mut ok, "Ошибка первого хода".into());
            }
        } else {
            fail(&mut report, &mut ok, "Нет страны для начала партии".into());
        }

        if let Some((id, capital)) = first {
            let target = self.campaign.as_ref().and_then(|g| {
                g.land_neighbors(capital)
                    .iter()
                    .copied()
                    .find(|&id| g.can_enter(id))
            });
            self.act(campaign_ui::Action::Recruit);
            if let Some(to) = target {
                self.act(campaign_ui::Action::March);
                if self.marching {
                    self.choose_target(Some(to));
                }
            }
            if self.campaign.as_ref().is_some_and(|game| {
                game.army(capital)
                    .is_some_and(|a| a.country == id && a.size == 600 && a.destination == target)
            }) {
                pass(
                    &mut report,
                    "Пополнение и назначение перехода проверены".into(),
                );
            } else {
                fail(&mut report, &mut ok, "Ошибка пополнения или приказа".into());
            }
        }
        if let Some((_, capital)) = first {
            let original_target = self.camera.target;
            if let Some(&center) = self.labels.get(&capital) {
                self.camera.target = center;
                let marker = self.camera.world_to_screen(center) + vec2(0., 15.);
                let hit = self.armies_in(Rect::new(marker.x, marker.y, 1., 1.), false);
                let frame = self.armies_in(
                    army_ui::frame_rect(marker + Vec2::splat(22.), marker - Vec2::splat(22.)),
                    true,
                );
                if hit.contains(&capital) && frame == [capital] {
                    pass(
                        &mut report,
                        "Попадание по численности и выбор рамкой проверены".into(),
                    );
                } else {
                    fail(&mut report, &mut ok, "Ошибка выбора армии".into());
                }
                self.camera.target = original_target;
            }
        }
        let original_screen = self.last_screen;
        let original_scale = self.scale;
        let original_target = self.camera.target;
        let cursor = vec2(50., 50.);
        self.hovered = Some(0);
        let mut hidden = true;
        for size in [vec2(w, 1.), vec2(1., 1.), vec2(w, 12.), original_screen] {
            self.resize(size, cursor);
            hidden &= self.hovered.is_none();
        }
        self.resize(original_screen, cursor);
        hidden &= self.resize_cursor.is_some();
        self.resize(original_screen, cursor + Vec2::X);
        hidden &= self.resize_cursor.is_none();
        if self.scale != original_scale
            || self.camera.target != original_target
            || self.zoom_target != original_scale
            || !hidden
        {
            fail(
                &mut report,
                &mut ok,
                format!(
                    "Ресайз: масштаб {original_scale} -> {}, наведение скрыто: {hidden}",
                    self.scale
                ),
            );
        } else {
            pass(
                &mut report,
                "Ресайз через 1×1 сохраняет масштаб и центр, скрывает наведение".into(),
            );
        }

        let frontier = self.campaign.as_ref().and_then(|g| {
            g.provinces()
                .filter(|(id, _)| g.owner(*id) == g.player())
                .flat_map(|(id, _)| g.land_neighbors(id).iter().map(move |&to| (id, to)))
                .filter(|&(_, to)| !g.can_enter(to) && g.army(to).is_none())
                .min()
        });
        if let Some((from, to)) = frontier {
            if self.check_treaty(from, to) {
                pass(
                    &mut report,
                    "Война, оккупация и передача провинции на всех LOD".into(),
                );
            } else {
                fail(
                    &mut report,
                    &mut ok,
                    "Ошибка при проверке мирного договора".into(),
                );
            }
        } else {
            report.push("[SKIP] Нет незанятого иностранного соседа для проверки договора".into());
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

    fn check_treaty(&mut self, from: u32, to: u32) -> bool {
        use war_ui::WarAction;
        let Some(game) = &mut self.campaign else {
            return false;
        };
        let Some(enemy) = game.owner(to) else {
            return false;
        };
        if game.recruit(from).is_err() {
            return false;
        }
        self.selected = Some(to);
        self.war_action(WarAction::Declare);
        if self
            .campaign
            .as_ref()
            .is_none_or(|g| g.war(enemy).is_some())
        {
            return false;
        }
        self.war_action(WarAction::Declare);
        if self
            .campaign
            .as_mut()
            .is_none_or(|g| g.march(&[(from, 100)], to).is_err())
        {
            return false;
        }
        self.act(campaign_ui::Action::Next);
        let marked = |app: &Self, alpha: u8| {
            std::iter::once(&app.overview)
                .chain(app.detailed.iter().flatten())
                .all(|layer| {
                    layer
                        .meshes
                        .fills
                        .iter()
                        .flat_map(|tile| &tile.mesh.vertices)
                        .find(|v| v.normal.w.to_bits() == to)
                        .is_some_and(|v| v.color[3] == alpha)
                })
        };
        if !marked(self, 254) {
            return false;
        }
        self.war_action(WarAction::Toggle);
        self.war_action(WarAction::Peace);
        if self.campaign.as_ref().is_none_or(|g| !g.occupied(to)) {
            return false;
        }
        self.war_action(WarAction::Peace);

        marked(self, 255)
            && self
                .campaign
                .as_ref()
                .is_some_and(|g| g.owner(to) == g.player() && g.war(enemy).is_none())
    }

    fn draw(&mut self) {
        clear_background(Color::new(0.04, 0.05, 0.08, 1.0));
        let tl = self.camera.screen_to_world(Vec2::ZERO);
        let br = self
            .camera
            .screen_to_world(vec2(screen_width(), screen_height()));
        let vis = view::visible_rect(tl, br);
        let width = self.overview.map.width;
        let copies = if self.wraps() {
            view::visible_copies(vis[0], vis[2], width)
        } else {
            0..1
        };
        let original = self.camera.target;
        for copy in copies {
            let dx = copy as f32 * width;
            self.camera.target.x = original.x - dx;
            set_camera(&self.camera);
            self.draw_copy([vis[0] - dx, vis[1], vis[2] - dx, vis[3]]);
        }
        self.camera.target = original;
        set_default_camera();
        self.draw_ui();
    }

    fn draw_copy(&self, vis: [f32; 4]) {
        borders::draw(
            &self.layer().meshes,
            vis,
            self.scale,
            self.border_material
                .as_ref()
                .filter(|_| self.politics.is_some()),
            self.fade(),
        );

        // Подсветка наведения.
        if let Some(h) = self.hovered {
            if Some(h) != self.selected {
                self.highlight(h, [255, 255, 255, 70]);
            }
        }
        if let Some(s) = self.selected {
            self.highlight(s, [255, 220, 80, 120]);
            if self.marching {
                if let Some(game) = &self.campaign {
                    for &id in game
                        .land_neighbors(s)
                        .iter()
                        .filter(|&&id| game.can_enter(id))
                    {
                        self.highlight(id, [110, 255, 190, 115]);
                    }
                }
            }
        }

        for &center in &self.capitals {
            if center.x >= vis[0] && center.x <= vis[2] && center.y >= vis[1] && center.y <= vis[3]
            {
                draw_circle(
                    center.x,
                    center.y,
                    4.6 / self.scale,
                    Color::from_rgba(22, 29, 39, 255),
                );
                draw_circle(center.x, center.y, 2.8 / self.scale, GOLD);
            }
        }
    }

    fn draw_ui(&self) {
        self.draw_armies();
        self.draw_campaign();
        // Во время выбора цели оставляем карту открытой для предпросмотра пути.
        if let Some(s) = self.selected.filter(|_| !self.marching) {
            if let Some(p) = self.overview.map.find(s) {
                let ([cx, cy], _) = map::GameMap::centroid(&p.points);
                let w = 360_f32.min(screen_width() - 24.);
                let x = screen_width() - w - 12.;
                let y = if screen_width() < 684. && self.campaign.is_some() {
                    self.panel().h + 24.
                } else {
                    12.
                };
                let stats = self.campaign.as_ref().and_then(|game| game.province(s));
                let extra = if stats.is_some() { 96. } else { 0. };
                let neighbors = self
                    .politics
                    .as_ref()
                    .map_or(&[][..], |world| world.neighbors(s));
                let cols = ((w - 24.) / 57.).max(1.) as usize;
                let rows = neighbors.len().div_ceil(cols);
                draw_rectangle(
                    x,
                    y,
                    w,
                    152. + extra + rows as f32 * 21.,
                    Color::new(0.045, 0.07, 0.11, 0.94),
                );
                let x = x + 12.;
                draw_text(&p.name, x, y + 30., 26., WHITE);
                draw_text(
                    format!("ID {}   |   центр ({cx:.0}, {cy:.0})", p.id),
                    x,
                    y + 53.,
                    17.,
                    LIGHTGRAY,
                );
                if let Some(world) = &self.politics {
                    let terrain = world.geography.terrain(s);
                    let coasts = world.connections(s, Connection::Coast).count();
                    if let Some(c) = self
                        .campaign
                        .as_ref()
                        .and_then(|g| g.owner(s))
                        .and_then(|i| world.countries.get(i))
                    {
                        let capital = self.campaign.as_ref().and_then(|g| g.capital(c.id));
                        let [r, g, b] = c.color;
                        draw_rectangle(x, y + 68., 14., 14., Color::new(r, g, b, 1.));
                        draw_text(&c.name, x + 23., y + 82., 23., WHITE);
                        if capital == Some(s) {
                            draw_text("Столица государства", x, y + 107., 19., GOLD);
                        } else if let Some(cap) = capital.and_then(|id| self.overview.map.find(id))
                        {
                            draw_text(
                                format!("Столица: {}", cap.name),
                                x,
                                y + 107.,
                                18.,
                                LIGHTGRAY,
                            );
                        }
                        if world.geography.wraps() {
                            draw_text(terrain.label(), x + w - 115., y + 81., 18., LIGHTGRAY);
                        }
                    } else {
                        let [r, g, b] = p.color;
                        draw_rectangle(x, y + 68., 14., 14., Color::new(r, g, b, 1.));
                        draw_text("Нейтральные воды", x + 23., y + 82., 22., WHITE);
                        let routes = world.connections(s, Connection::Marine).count();
                        let info = if terrain == Terrain::Lake {
                            format!("Озеро  ·  Береговых соседей: {coasts}")
                        } else {
                            format!("Морских соседей: {routes}  ·  Береговых: {coasts}")
                        };
                        draw_text(info, x, y + 107., 18., LIGHTGRAY);
                    }
                    if let Some(stats) = stats {
                        draw_text(
                            format!(
                                "Население {}   ·   Экономика {}",
                                stats.population, stats.economy
                            ),
                            x,
                            y + 133.,
                            18.,
                            WHITE,
                        );
                        draw_text(
                            format!(
                                "Развитие {}   ·   Счастье {}   ·   Стаб. {}",
                                stats.development, stats.happiness, stats.stability
                            ),
                            x,
                            y + 157.,
                            17.,
                            WHITE,
                        );
                        draw_text(
                            format!(
                                "Прирост +{}   ·   Миграция {:+}",
                                stats.births, stats.migration
                            ),
                            x,
                            y + 181.,
                            17.,
                            WHITE,
                        );
                        if let Some((&id, &count)) = stats.origins.iter().max_by_key(|(_, n)| *n) {
                            if let Some(country) = world.countries.get(id) {
                                draw_text(
                                    format!(
                                        "{} {}%   ·   Групп {}",
                                        country.name,
                                        100 * count / stats.population.max(1),
                                        stats.origins.len()
                                    ),
                                    x,
                                    y + 205.,
                                    17.,
                                    GOLD,
                                );
                            }
                        }
                    }
                    let y = y + extra;
                    draw_text("Соседние провинции", x, y + 135., 18., LIGHTGRAY);
                    for (i, &id) in neighbors.iter().enumerate() {
                        let left = x + (i % cols) as f32 * 57.;
                        let top = y + 156. + (i / cols) as f32 * 21.;
                        if let Some(other) = self
                            .campaign
                            .as_ref()
                            .and_then(|g| g.owner(id))
                            .and_then(|i| world.countries.get(i))
                        {
                            let [r, g, b] = other.color;
                            draw_rectangle(left, top - 10., 7., 10., Color::new(r, g, b, 1.));
                        } else if let Some(water) = self.overview.map.find(id) {
                            let [r, g, b] = water.color;
                            draw_rectangle(left, top - 10., 7., 10., Color::new(r, g, b, 1.));
                        }
                        draw_text(format!("#{id}"), left + 10., top, 16., WHITE);
                    }
                }
            }
        }

        self.draw_war();
        // HUD: подсказки и счётчик кадров.
        draw_rectangle(
            0.,
            screen_height() - 36.,
            screen_width(),
            36.,
            Color::new(0.025, 0.055, 0.09, 0.82),
        );
        draw_text(
            "Клик — выбор | Двойной клик — зум ×8 | ЛКМ/ПКМ/WASD — панорама | Колесо — зум | Esc — снять выбор",
            16.0,
            screen_height() - 16.0,
            18.0,
            LIGHTGRAY,
        );
        draw_text(
            format!("FPS: {}", get_fps()).as_str(),
            screen_width() - 110.0,
            screen_height() - 16.0,
            18.0,
            if get_fps() >= 50 { GREEN } else { YELLOW },
        );
    }
}

async fn benchmark_frames(stress: bool) {
    let sizes: &[usize] = if stress {
        &[2000, 5000, 10000, 20000]
    } else {
        &[0]
    };
    for &count in sizes {
        let start = std::time::Instant::now();
        let mut app = App::from_assets(if count == 0 {
            load_assets()
        } else {
            prepare(aoh2_rust::gen::generate(count, SEED))
        });
        println!(
            "{} provinces {}x{} load={:?}",
            app.overview.map.provinces.len(),
            screen_width(),
            screen_height(),
            start.elapsed()
        );
        let fit = app.scale;
        for zoom in [1., 0.875 / fit, 4., 3.5 / fit, 16.] {
            app.set_scale(fit * zoom);
            let mut times = Vec::new();
            let mut submit = Vec::new();
            for frame in 0..120 {
                let t = std::time::Instant::now();
                app.draw();
                let draw = t.elapsed();
                next_frame().await;
                if frame >= 20 {
                    times.push(t.elapsed());
                    submit.push(draw);
                }
            }
            let fps = times.len() as f64 / times.iter().sum::<std::time::Duration>().as_secs_f64();
            times.sort_unstable();
            submit.sort_unstable();
            println!(
                "zoom={zoom} lod={:?} avg_fps={fps:.1} draw={:?} median={:?} p95={:?}",
                Detail::at(app.scale),
                submit[49],
                times[49],
                times[94]
            );
        }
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
        Ok(font) => {
            // Резервируем глифы HUD до первого кадра, чтобы атлас не менялся в середине панели.
            let glyphs: Vec<_> = ('А'..='я').chain("Ёё0123456789−+% .·".chars()).collect();
            for size in [16, 17, 18, 19, 20, 21, 23, 26, 27] {
                font.populate_font_cache(&glyphs, size);
            }
            set_default_font(font)
        }
        Err(e) => eprintln!("Не удалось загрузить шрифт {:?}: {}", font_path, e),
    }

    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--bench-frames") {
        benchmark_frames(args.iter().any(|a| a == "--stress")).await;
        return;
    }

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
        if screen_width() <= 0. || screen_height() <= 0. {
            next_frame().await;
            continue;
        }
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

fn double_click(previous: &mut Option<(f64, Vec2)>, now: f64, mouse: Vec2) -> bool {
    if previous
        .take()
        .is_some_and(|(time, pos)| now - time <= 0.35 && pos.distance_squared(mouse) <= 36.0)
    {
        return true;
    }
    *previous = Some((now, mouse));
    false
}

#[derive(Clone, Copy)]
struct ResetZoom {
    start: f64,
    from: f32,
    anchor: Vec2,
}

impl ResetZoom {
    fn sample(self, now: f64, target: f32) -> (f32, bool) {
        const DURATION: f64 = 0.10;
        if now >= self.start + DURATION {
            return (target, true);
        }
        let t = ((now - self.start) / DURATION) as f32;
        // В логарифмической шкале одинаковые шаги дают одинаковое относительное увеличение.
        let eased = t * t * (3.0 - 2.0 * t);
        (self.from * (target / self.from).powf(eased), false)
    }
}

#[test]
fn reset_duration_is_independent_of_zoom_distance() {
    for from in [0.5, 1.01, 32.0] {
        let reset = ResetZoom {
            start: 0.,
            from,
            anchor: Vec2::ZERO,
        };
        assert_eq!(reset.sample(0., 1.), (from, false));
        assert!((reset.sample(0.05, 1.).0 - from.sqrt()).abs() < 1e-5);
        assert!(!reset.sample(0.099, 1.).1);
        assert_eq!(reset.sample(0.10, 1.), (1., true));
        assert_eq!(reset.sample(0.5, 1.), (1., true));
    }
}

#[test]
fn double_click_requires_nearby_releases_and_consumes_pair() {
    let mut last = None;
    assert!(!double_click(&mut last, 0., Vec2::ZERO));
    assert!(!double_click(&mut last, 0.5, Vec2::ZERO));
    assert!(!double_click(&mut last, 0.6, vec2(20., 0.)));
    assert!(double_click(&mut last, 0.8, vec2(21., 1.)));
    assert!(!double_click(&mut last, 0.9, vec2(21., 1.)));
}

// Интеграл экспоненциально затухающей скорости в экранных пикселях.
fn coast_step(velocity: &mut Vec2, dt: f32) -> Vec2 {
    const TAU: f32 = 0.14;
    let fraction = -(-dt / TAU).exp_m1();
    let shift = *velocity * (TAU * fraction);
    *velocity *= 1.0 - fraction;
    if velocity.length_squared() < 25.0 {
        *velocity = Vec2::ZERO;
    }
    shift
}

#[cfg(any(windows, test))]
fn cancel_lost_drag(drag: &mut Option<PanDrag>, active: impl FnOnce() -> bool) -> bool {
    if drag.is_some() && !active() {
        *drag = None;
        return true;
    }
    false
}

#[test]
fn returning_after_capture_loss_requires_a_new_press() {
    for button in [MouseButton::Left, MouseButton::Right] {
        let mut drag = Some(PanDrag::new(button, Vec2::ZERO));
        assert!(!cancel_lost_drag(&mut drag, || true));
        assert!(drag.is_some());
        assert!(cancel_lost_drag(&mut drag, || false));
        assert!(!cancel_lost_drag(&mut drag, || true));
        assert!(drag.is_none());
    }
}

struct PanDrag {
    #[cfg(windows)]
    _capture: Option<mouse_capture::Capture>,
    box_start: Option<Vec2>,
    sample: Vec2,
    velocity: Vec2,
    button: MouseButton,
    last: Vec2,
    moving: bool,
}

impl PanDrag {
    fn begin(button: MouseButton, mouse: Vec2) -> Option<Self> {
        let drag = Self::new(button, mouse);
        #[cfg(windows)]
        let drag = Self {
            _capture: Some(mouse_capture::Capture::begin()?),
            ..drag
        };
        Some(drag)
    }

    fn new(button: MouseButton, mouse: Vec2) -> Self {
        Self {
            button,
            last: mouse,
            #[cfg(windows)]
            _capture: None,
            box_start: None,
            sample: mouse,
            velocity: Vec2::ZERO,
            moving: false,
        }
    }

    // Учитываем и неподвижные кадры, чтобы пауза перед отпусканием гасила бросок.
    fn track(&mut self, mouse: Vec2, dt: f32) {
        if dt > 0.0 {
            let instant = (mouse - self.sample) / dt;
            self.velocity = self.velocity.lerp(instant, -(-dt / 0.035).exp_m1());
            self.sample = mouse;
        }
    }

    fn release_velocity(&self) -> Vec2 {
        const MIN_SPEED: f32 = 350.0;
        if self.moving && self.velocity.length_squared() >= MIN_SPEED * MIN_SPEED {
            self.velocity.clamp_length_max(4000.0)
        } else {
            Vec2::ZERO
        }
    }

    fn advance(&mut self, mouse: Vec2) -> Option<Vec2> {
        const THRESHOLD_PX: f32 = 4.0;
        if !self.moving && self.last.distance_squared(mouse) < THRESHOLD_PX.powi(2) {
            return None;
        }
        self.moving = true;
        Some(std::mem::replace(&mut self.last, mouse))
    }

    fn is_click(&self) -> bool {
        self.button == MouseButton::Left && !self.moving
    }
}

#[test]
fn only_fast_drag_without_pause_coasts() {
    for button in [MouseButton::Left, MouseButton::Right] {
        let mut drag = PanDrag::new(button, Vec2::ZERO);
        for x in [5., 10., 110.] {
            let pos = vec2(x, 0.);
            drag.track(pos, 0.05);
            drag.advance(pos);
            if x < 110. {
                assert_eq!(drag.release_velocity(), Vec2::ZERO);
            }
        }
        assert!(drag.release_velocity().x > 0.);
        drag.track(drag.last, 0.15);
        assert_eq!(drag.release_velocity(), Vec2::ZERO);
    }
}

#[test]
fn coast_is_frame_rate_independent_and_stops() {
    let mut velocity = vec2(-800., 600.);
    let mut single = velocity;
    let expected = coast_step(&mut single, 0.2);
    let mut shift = Vec2::ZERO;
    for _ in 0..100 {
        shift += coast_step(&mut velocity, 0.002);
    }
    assert!(shift.distance(expected) < 0.01);
    assert!(shift.x < 0. && shift.y > 0.);
    coast_step(&mut velocity, 1.);
    assert_eq!(velocity, Vec2::ZERO);
}

#[test]
fn click_tolerates_jitter() {
    let mut drag = PanDrag::new(MouseButton::Left, Vec2::ZERO);
    assert_eq!(drag.advance(vec2(2., 2.)), None);
    assert!(drag.is_click());
    assert!(!PanDrag::new(MouseButton::Right, Vec2::ZERO).is_click());
}

#[test]
fn drag_returning_to_origin_does_not_select() {
    let mut drag = PanDrag::new(MouseButton::Left, Vec2::ZERO);
    assert_eq!(drag.advance(vec2(3., 0.)), None);
    assert_eq!(drag.advance(vec2(4., 0.)), Some(Vec2::ZERO));
    assert_eq!(drag.advance(Vec2::ZERO), Some(vec2(4., 0.)));
    assert!(!drag.is_click());
}

#[cfg(test)]
mod tests {
    #[test]
    fn swap_interval_is_zero_unless_vsync_is_requested() {
        assert_eq!(
            super::window_settings(false).platform.swap_interval,
            Some(0)
        );
        assert_eq!(super::window_settings(true).platform.swap_interval, Some(1));
    }
}
