use crate::{army_ui, campaign_ui::Action, App};
use macroquad::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct TreatyUi {
    claims: BTreeMap<usize, BTreeSet<u32>>,
    pub confirm: Option<(usize, u32)>,
}
#[derive(Clone, Copy, PartialEq)]
pub enum WarAction {
    Declare,
    Toggle,
    All,
    Peace,
    Cancel,
}

fn button_rect(panel: Rect, index: usize) -> Rect {
    let (x, w) = match index {
        0 => (12., 164.),
        1 => (184., 164.),
        _ => (12., 336.),
    };
    Rect::new(
        panel.x + x,
        panel.y + if index == 2 { 82. } else { 42. },
        w,
        33.,
    )
}

impl App {
    fn foreign(&self) -> Option<(u32, usize)> {
        if self.marching {
            return None;
        }
        let game = self.campaign.as_ref()?;
        let id = self.selected?;
        let enemy = game.owner(id)?;
        (enemy != game.player()?).then_some((id, enemy))
    }
    pub fn war_panel(&self) -> Option<Rect> {
        let (id, _) = self.foreign()?;
        let mut r = army_ui::panel();
        let game = self.campaign.as_ref()?;
        if game
            .army(id)
            .is_some_and(|a| Some(a.country) == game.player())
        {
            r.y -= 136.;
        }
        Some(r)
    }
    fn war_actions(&self) -> [Option<WarAction>; 3] {
        let mut actions = [None; 3];
        let Some((id, enemy)) = self.foreign() else {
            return actions;
        };
        let Some(game) = &self.campaign else {
            return actions;
        };
        if self.treaty.confirm == Some((enemy, id)) {
            actions[0] = Some(WarAction::Cancel);
            actions[1] = Some(if game.war(enemy).is_some() {
                WarAction::Peace
            } else {
                WarAction::Declare
            });
        } else if let Some(w) = game.war(enemy) {
            if w.occupied.contains(&id) {
                actions[0] = Some(WarAction::Toggle);
            }
            if !w.occupied.is_empty() {
                actions[1] = Some(WarAction::All);
            }
            actions[2] = Some(WarAction::Peace);
        } else {
            actions[2] = Some(WarAction::Declare);
        }
        actions
    }
    pub fn war_hit(&self, mouse: Vec2) -> Option<Action> {
        let panel = self.war_panel()?;
        self.war_actions()
            .into_iter()
            .enumerate()
            .find_map(|(i, a)| {
                a.filter(|_| button_rect(panel, i).contains(mouse))
                    .map(Action::War)
            })
    }
    pub fn war_action(&mut self, action: WarAction) {
        let Some((id, enemy)) = self.foreign() else {
            return;
        };
        let Some(game) = &mut self.campaign else {
            return;
        };
        let claims = self.treaty.claims.entry(enemy).or_default();
        match action {
            WarAction::Cancel => self.treaty.confirm = None,
            WarAction::Toggle => {
                if game.occupied(id) && !claims.remove(&id) {
                    claims.insert(id);
                }
            }
            WarAction::All => {
                if let Some(w) = game.war(enemy) {
                    if claims == &w.occupied {
                        claims.clear()
                    } else {
                        claims.clone_from(&w.occupied);
                    }
                }
            }
            WarAction::Declare | WarAction::Peace => {
                if self.treaty.confirm.take() != Some((enemy, id)) {
                    self.treaty.confirm = Some((enemy, id));
                    return;
                }
                if action == WarAction::Declare {
                    if let Err(e) = game.declare_war(enemy) {
                        eprintln!("Объявление войны: {e:?}");
                    }
                    return;
                }
                if let Err(e) = game.make_peace(enemy, claims) {
                    eprintln!("Мирный договор: {e:?}");
                    return;
                }
                self.treaty.claims.remove(&enemy);
                self.capitals = self
                    .politics
                    .iter()
                    .flat_map(|w| &w.countries)
                    .filter_map(|c| game.capital(c.id))
                    .filter_map(|p| self.labels.get(&p).copied())
                    .collect();
                for layer in
                    std::iter::once(&mut self.overview).chain(self.detailed.iter_mut().flatten())
                {
                    layer.meshes.refresh_borders(game);
                }
                self.army_note = Some("Подписан мирный договор");
                self.paint_mode(self.mode);
            }
        }
    }

    pub fn draw_war(&self) {
        let (Some((id, enemy)), Some(panel), Some(game), Some(world)) = (
            self.foreign(),
            self.war_panel(),
            &self.campaign,
            &self.politics,
        ) else {
            return;
        };
        let name = &world.countries[enemy].name;
        let war = game.war(enemy);
        let claims = self.treaty.claims.get(&enemy);
        let count = claims.map_or(0, BTreeSet::len);
        let confirm = self.treaty.confirm == Some((enemy, id));
        let title = if confirm {
            if war.is_none() {
                format!("Объявить войну?   ·   {name}")
            } else if count == 0 {
                "Белый мир без передачи земель?".into()
            } else {
                format!("Подписать мир?   ·   Земель к передаче: {count}")
            }
        } else if let Some(w) = war {
            format!("Война   ·   {name}   ·   Занято: {}", w.occupied.len())
        } else {
            format!("{name}   ·   Нейтралитет")
        };
        draw_rectangle(
            panel.x,
            panel.y,
            panel.w,
            panel.h,
            Color::from_rgba(10, 19, 32, 248),
        );
        draw_text(title, panel.x + 12., panel.y + 27., 20., WHITE);
        if !confirm && war.is_none() {
            draw_text(
                "Проход армии через границу закрыт",
                panel.x + 12.,
                panel.y + 61.,
                17.,
                LIGHTGRAY,
            );
        } else if !confirm && !game.occupied(id) {
            draw_text("Не занята", panel.x + 14., panel.y + 64., 17., LIGHTGRAY);
        }
        for (i, action) in self.war_actions().into_iter().enumerate() {
            let Some(a) = action else { continue };
            let r = button_rect(panel, i);
            let text = match a {
                WarAction::Cancel => "Отмена".into(),
                WarAction::Declare if confirm => "Объявить".into(),
                WarAction::Declare => "Объявить войну".into(),
                WarAction::Peace if confirm => "Подписать".into(),
                WarAction::Peace if count == 0 => "Белый мир".into(),
                WarAction::Peace => format!("Заключить мир   ·   Получить: {count}"),
                WarAction::Toggle if claims.is_some_and(|c| c.contains(&id)) => {
                    "Убрать из условий".into()
                }
                WarAction::Toggle => format!("Забрать #{id}"),
                WarAction::All if war.is_some_and(|w| w.occupied.len() == count) => {
                    "Снять все".into()
                }
                WarAction::All => "Забрать все".into(),
            };
            let bg = match a {
                WarAction::Declare => Color::from_rgba(198, 74, 63, 255),
                WarAction::Peace => Color::from_rgba(31, 130, 107, 255),
                _ => Color::from_rgba(44, 68, 88, 255),
            };
            draw_rectangle(r.x, r.y, r.w, r.h, bg);
            if r.contains(mouse_position().into()) {
                draw_rectangle_lines(r.x, r.y, r.w, r.h, 2., GOLD);
            }
            let width = measure_text(&text, None, 17, 1.).width;
            draw_text(text, r.x + (r.w - width) * 0.5, r.y + 22., 17., WHITE);
        }
    }
}
