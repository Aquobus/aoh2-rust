//! Математика камеры, не зависящая от ввода и окна.
//!
//! macroquad `Camera2D` работает так: `zoom` — это доля NDC на мировую единицу,
//! то есть `пикселей_на_единицу = zoom * размер_экрана / 2`. Если задать
//! `zoom.x == zoom.y` при непрямоугольном окне, карта растягивается. Поэтому
//! храним единственную величину — масштаб в пикселях на мировую единицу —
//! и считаем из него обе компоненты zoom.

use macroquad::math::{vec2, Vec2};

/// Пикселей на мировую единицу при zoom-компонентах и размере экрана.
pub fn scale_of(zoom: Vec2, screen: Vec2) -> f32 {
    // Обе компоненты должны совпадать, если пиксели квадратные.
    zoom.x * screen.x / 2.0
}

/// Компоненты `Camera2D::zoom` для нужного масштаба (квадратные пиксели).
pub fn zoom_for_scale(scale: f32, screen: Vec2) -> Vec2 {
    vec2(
        2.0 * scale / screen.x.max(1.0),
        2.0 * scale / screen.y.max(1.0),
    )
}

/// Масштаб, при котором карта целиком помещается в экран.
pub fn fit_scale(map_size: Vec2, screen: Vec2) -> f32 {
    let sx = screen.x / map_size.x.max(1.0);
    let sy = screen.y / map_size.y.max(1.0);
    sx.min(sy).max(1e-6)
}

/// Мировых единиц на пиксель по каждой оси (для скорости панорамы).
pub fn world_per_px(zoom: Vec2, screen: Vec2) -> Vec2 {
    vec2(2.0 / (screen.x * zoom.x), 2.0 / (screen.y * zoom.y))
}

/// Видимый прямоугольник мира в мировых единицах.
pub fn visible_world(zoom: Vec2) -> Vec2 {
    vec2(2.0 / zoom.x, 2.0 / zoom.y)
}

/// Прямоугольник [minx, miny, maxx, maxy] по двум углам (порядок не важен).
pub fn visible_rect(corner_a: Vec2, corner_b: Vec2) -> [f32; 4] {
    [
        corner_a.x.min(corner_b.x),
        corner_a.y.min(corner_b.y),
        corner_a.x.max(corner_b.x),
        corner_a.y.max(corner_b.y),
    ]
}

/// Стандартный шаг колеса Windows (`WHEEL_DELTA`). miniquad на Windows отдаёт
/// из `WM_MOUSEWHEEL` именно эти единицы (±120 за щелчок), а не «один щелчок»,
/// поэтому сырое значение нельзя подставлять в формулу зума напрямую.
pub const WHEEL_NOTCH: f32 = 120.0;

/// Во сколько раз меняется масштаб за один щелчок колеса.
/// 1.15 — примерно как в картографических приложениях: заметно, но плавно.
pub const ZOOM_PER_NOTCH: f32 = 1.15;

/// Переводит сырое значение `mouse_wheel()` в деления колеса.
/// Дробные значения (тачпады, точные колёса) остаются дробными — зум
/// получается плавнее, чем при округлении.
pub fn wheel_notches(raw: f32) -> f32 {
    raw / WHEEL_NOTCH
}

/// Масштаб после прокрутки на `notches` делений. Положительное значение —
/// прокрутка вверх, то есть приближение.
pub fn scale_after_wheel(scale: f32, notches: f32) -> f32 {
    scale * ZOOM_PER_NOTCH.powf(notches)
}

/// Доля пути к целевому масштабу за кадр `dt`: экспоненциальная сходимость,
/// не зависящая от FPS. `tau` — характерное время в секундах.
pub fn smoothing_factor(dt: f32, tau: f32) -> f32 {
    if tau <= 0.0 {
        return 1.0;
    }
    1.0 - (-dt / tau).exp()
}

/// Return the horizontal copies intersecting the camera, excluding an
/// exactly touching edge. Coordinates stay near the origin while panning.
pub fn visible_copies(left: f32, right: f32, width: f32) -> std::ops::Range<i32> {
    (left / width).floor() as i32..(right / width).ceil() as i32
}

pub fn wrap_x(x: f32, width: f32) -> f32 {
    let wrapped = x.rem_euclid(width);
    if wrapped >= width {
        0.
    } else {
        wrapped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: Vec2 = Vec2::new(4096.0, 2048.0);
    const SCREEN: Vec2 = Vec2::new(1280.0, 760.0);

    #[test]
    fn fit_scale_shows_whole_map() {
        let z = zoom_for_scale(fit_scale(MAP, SCREEN), SCREEN);
        let vis = visible_world(z);
        assert!(
            vis.x + 1e-3 >= MAP.x && vis.y + 1e-3 >= MAP.y,
            "видно {:.1}x{:.1}, карта {:.1}x{:.1}",
            vis.x,
            vis.y,
            MAP.x,
            MAP.y
        );
        // Хотя бы по одной оси карта должна занимать экран целиком.
        let fills_width = (vis.x - MAP.x).abs() < 1e-3;
        let fills_height = (vis.y - MAP.y).abs() < 1e-3;
        assert!(
            fills_width || fills_height,
            "карта вписана с произвольными отступами по обеим осям"
        );
    }

    #[test]
    fn fit_scale_keeps_pixels_square() {
        let z = zoom_for_scale(fit_scale(MAP, SCREEN), SCREEN);
        let wpp = world_per_px(z, SCREEN);
        assert!(
            (wpp.x - wpp.y).abs() < 1e-9,
            "пиксели растянуты: {:.9} против {:.9}",
            wpp.x,
            wpp.y
        );
        assert!((scale_of(z, SCREEN) - fit_scale(MAP, SCREEN)).abs() < 1e-3);
    }

    #[test]
    fn zoom_for_scale_roundtrip() {
        for scale in [0.01_f32, 0.31, 1.0, 20.0] {
            let z = zoom_for_scale(scale, SCREEN);
            assert!((scale_of(z, SCREEN) - scale).abs() < 1e-3);
        }
    }

    #[test]
    fn zooming_out_reveals_more_world() {
        let fit = fit_scale(MAP, SCREEN);
        let near = visible_world(zoom_for_scale(fit, SCREEN));
        let far = visible_world(zoom_for_scale(fit * 0.5, SCREEN));
        assert!(far.x > near.x && far.y > near.y);
    }

    #[test]
    fn visible_rect_normalizes_corners() {
        let a = visible_rect(vec2(100.0, 50.0), vec2(-20.0, 300.0));
        assert_eq!(a, [-20.0, 50.0, 100.0, 300.0]);
        let b = visible_rect(vec2(0.0, 0.0), vec2(10.0, 10.0));
        assert_eq!(b, [0.0, 0.0, 10.0, 10.0]);
    }

    /// Регрессия: сырое значение `mouse_wheel()` на Windows — ±120 за щелчок.
    /// Раньше оно уходило прямо в `exp(-delta * 0.1)`, то есть exp(±12):
    /// один щелчок мгновенно упирал масштаб в предел («либо 100%, либо 0»).
    #[test]
    fn raw_wheel_delta_does_not_collapse_zoom() {
        let mut scale = 1.0_f32;
        for _ in 0..3 {
            scale = scale_after_wheel(scale, wheel_notches(-120.0));
        }
        assert!(
            scale > 0.5 && scale < 1.0,
            "три щелчка колеса обрушили масштаб до {:.4}",
            scale
        );

        let mut up = 1.0_f32;
        for _ in 0..3 {
            up = scale_after_wheel(up, wheel_notches(120.0));
        }
        assert!(
            up > 1.0 && up < 2.0,
            "три щелчка вверх увели масштаб до {:.4}",
            up
        );
    }

    #[test]
    fn wheel_notches_normalizes_units() {
        assert_eq!(wheel_notches(120.0), 1.0);
        assert_eq!(wheel_notches(-120.0), -1.0);
        assert_eq!(wheel_notches(0.0), 0.0);
        // Точные колёса/тачпады присылают доли деления.
        assert!((wheel_notches(30.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn zoom_per_notch_is_gentle_and_reversible() {
        let s = 1.0;
        let out = scale_after_wheel(s, -1.0);
        assert!(
            out < s && out > s * 0.8,
            "один щелчок меняет масштаб на {:.1}% — слишком резко",
            (1.0 - out) * 100.0
        );
        // Прокрутка вперёд-назад возвращает исходный масштаб.
        assert!((scale_after_wheel(out, 1.0) - s).abs() < 1e-5);
    }

    #[test]
    fn smoothing_converges_without_overshoot() {
        // При любом dt доля пути в [0, 1) — нет перелёта и нет нуля.
        for dt in [0.004_f32, 0.016, 0.1, 0.5] {
            let k = smoothing_factor(dt, 0.08);
            assert!(k > 0.0 && k < 1.0, "dt {}: доля {:.3}", dt, k);
        }
        assert!(smoothing_factor(1.0, 0.08) > 0.999);
        assert_eq!(smoothing_factor(0.016, 0.0), 1.0);
    }
}
