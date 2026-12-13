use super::App;
use aoh2_rust::{campaign::Campaign, campaign::ProvinceStats, mesh::MapMeshes, politics::Politics};
use macroquad::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Political,
    Population,
    Economy,
    Development,
    Happiness,
    Stability,
}
pub const MODES: [Mode; 6] = [
    Mode::Political,
    Mode::Population,
    Mode::Economy,
    Mode::Development,
    Mode::Happiness,
    Mode::Stability,
];
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Political => "Политическая",
            Self::Population => "Население",
            Self::Economy => "Экономика",
            Self::Development => "Развитие",
            Self::Happiness => "Счастье",
            Self::Stability => "Стабильность",
        }
    }
    pub fn range(self, game: &Campaign) -> Option<Range> {
        if self == Mode::Political {
            return None;
        }
        Range::measure(game.provinces().map(|(_, p)| self.value(p)))
    }
    fn value(self, p: &ProvinceStats) -> u64 {
        match self {
            Self::Population => p.population,
            Self::Economy => p.economy,
            Self::Development => p.development,
            Self::Happiness => p.happiness,
            Self::Stability => p.stability,
            Self::Political => 0,
        }
    }
    pub fn shade(self, t: f32) -> [u8; 4] {
        let base = match self {
            Self::Political => unreachable!("Политическая карта использует цвета государств"),
            Self::Population => [30., 91., 203.],
            Self::Economy => [229., 127., 12.],
            Self::Development => [132., 55., 191.],
            Self::Happiness => [37., 163., 66.],
            Self::Stability => [9., 143., 151.],
        };
        let tint = 0.06 + 0.84 * t.clamp(0., 1.);
        let [r, g, b] = base.map(|c| (255. - (255. - c) * tint).round() as u8);
        [r, g, b, 255]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub min: u64,
    pub max: u64,
}
impl Range {
    fn measure(mut values: impl Iterator<Item = u64>) -> Option<Self> {
        let first = values.next()?;
        Some(values.fold(
            Self {
                min: first,
                max: first,
            },
            |r, v| Self {
                min: r.min.min(v),
                max: r.max.max(v),
            },
        ))
    }
    fn normalize(self, v: u64) -> f32 {
        if self.max == self.min {
            0.5
        } else {
            (v.clamp(self.min, self.max) - self.min) as f32 / (self.max - self.min) as f32
        }
    }
}
fn paint(
    meshes: &mut MapMeshes,
    game: &Campaign,
    world: &Politics,
    mode: Mode,
    range: Option<Range>,
    blend: f32,
) {
    for tile in &mut meshes.fills {
        let mut last = None;
        let mut color = [0; 4];
        for v in &mut tile.mesh.vertices {
            let id = v.normal.w.to_bits();
            if last != Some(id) {
                last = Some(id);
                color = match (
                    game.owner(id).and_then(|owner| world.countries.get(owner)),
                    game.province(id),
                ) {
                    (Some(c), Some(p)) => {
                        if let Some(range) = range {
                            mode.shade(range.normalize(mode.value(p)))
                        } else {
                            let [r, g, b] = c.color.map(|x| (255. * x) as u8);
                            [r, g, b, if game.occupied(id) { 254 } else { 255 }]
                        }
                    }
                    _ => v.color,
                };
            }
            for j in 0..3 {
                v.normal[j] += (v.color[j] as f32 - v.normal[j]) * blend;
            }
            v.color = color;
        }
    }
}

impl App {
    pub fn fade(&self) -> f32 {
        self.fade_start.map_or(1., |start| {
            ((get_time() - start) / 0.18).clamp(0., 1.) as f32
        })
    }
    pub fn paint_mode(&mut self, mode: Mode) {
        let (Some(game), Some(world)) = (&self.campaign, &self.politics) else {
            return;
        };
        let blend = self.fade();
        self.map_range = mode.range(game);
        for layer in std::iter::once(&mut self.overview).chain(self.detailed.iter_mut().flatten()) {
            paint(&mut layer.meshes, game, world, mode, self.map_range, blend);
        }
        self.mode = mode;
        self.fade_start = Some(get_time());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thematic_colors_progress_from_near_white_to_one_saturated_hue() {
        for mode in &MODES[1..] {
            let light = mode.shade(0.);
            let dark = mode.shade(1.);
            assert!(light[..3].iter().all(|&c| (239..255).contains(&c)));
            assert!(dark[..3].iter().any(|&c| c < 100));
            let mut previous = light;
            for step in 1..=100 {
                let t = step as f32 / 100.;
                let shade = mode.shade(t);
                assert_eq!(shade[3], 255);
                for i in 0..3 {
                    assert!(shade[i] <= previous[i]);
                    let expected = light[i] as f32 * (1. - t) + dark[i] as f32 * t;
                    assert!((shade[i] as f32 - expected).abs() <= 1.);
                }
                previous = shade;
            }
        }
    }
    use aoh2_rust::{gen, mesh, topology::Topology};
    #[test]
    fn modes_preserve_water_and_restore_original_fills() {
        let mut map = gen::generate(400, 42);
        let t = Topology::build(&map).unwrap();
        let world = Politics::procedural(&mut map, t, 8, 42).unwrap();
        let campaign = Campaign::new(&map, &world, 42);
        let mut meshes = mesh::build_with_politics(&map, Some(&world));
        let colors = |m: &MapMeshes| {
            m.fills
                .iter()
                .flat_map(|t| t.mesh.vertices.iter().map(|v| v.color))
                .collect::<Vec<_>>()
        };
        let original = colors(&meshes);
        for mode in &MODES[1..] {
            paint(
                &mut meshes,
                &campaign,
                &world,
                *mode,
                mode.range(&campaign),
                1.,
            );
            assert_ne!(original, colors(&meshes));
            for (v, before) in meshes
                .fills
                .iter()
                .flat_map(|t| &t.mesh.vertices)
                .zip(&original)
            {
                if world.owner(v.normal.w.to_bits()).is_none() {
                    assert_eq!(v.color, *before);
                }
            }
        }
        paint(&mut meshes, &campaign, &world, Mode::Political, None, 1.);
        assert_eq!(original, colors(&meshes));
    }

    #[test]
    fn actual_bounds_handle_uniform_and_empty_maps() {
        assert_eq!(Range::measure(std::iter::empty()), None);
        let same = Range::measure([71, 71].into_iter()).unwrap();
        assert_eq!(same.normalize(71), 0.5);
        let range = Range::measure([81000, 90100, 80100].into_iter()).unwrap();
        assert_eq!(range.normalize(80100), 0.);
        assert_eq!(range.normalize(85100), 0.5);
        assert_eq!(range.normalize(90100), 1.);
        for (i, mode) in MODES.iter().enumerate().skip(1) {
            for other in &MODES[i + 1..] {
                assert_ne!(mode.shade(0.5), other.shade(0.5));
            }
        }
    }

    #[test]
    fn ranges_follow_campaign_instead_of_camera() {
        let mut map = gen::generate(400, 42);
        let t = Topology::build(&map).unwrap();
        let world = Politics::procedural(&mut map, t, 8, 42).unwrap();
        let mut game = Campaign::new(&map, &world, 42);
        game.start(world.countries[0].capital);
        for _ in 0..12 {
            for mode in &MODES[1..] {
                let mut reference: Vec<_> = map
                    .provinces
                    .iter()
                    .filter_map(|p| game.province(p.id))
                    .map(|p| mode.value(p))
                    .collect();
                reference.sort_unstable();
                let r = mode.range(&game).unwrap();
                assert_eq!(
                    (r.min, r.max),
                    (reference[0], reference[reference.len() - 1])
                );
            }
            game.advance();
        }
    }
}
