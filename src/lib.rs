//! Библиотечная часть игры: генерация карты, пространственный индекс,
//! меши, бенчмарки. Не зависит от окна — всё это тестируется через `cargo test`.
//! Бинарник (`main.rs`) добавляет только macroquad-обвязку (ввод, отрисовку).

pub mod bench;
pub mod campaign;
pub mod gen;
pub mod geography;
pub mod lod;
pub mod map;
pub mod mesh;
pub mod politics;
pub mod topology;
pub mod view;
