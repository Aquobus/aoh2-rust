use super::{campaign_ui::Action, App};
use aoh2_rust::campaign::army::Route;
use aoh2_rust::campaign::army::{OrderError, PRICE, RECRUITS};
use macroquad::prelude::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Selection {
    pub frame: bool,
    pub sources: Vec<u32>,
    pub share: f32,
    target: Option<u32>,
    preview: BTreeMap<u32, Route>,
}
pub fn frame_button() -> Rect {
    Rect::new(screen_width() * 0.5 - 93., screen_height() - 86., 186., 36.)
}
fn split_bar() -> Rect {
    let r = panel();
    Rect::new(r.x + 18., r.y + 51., 152., 28.)
}
fn marker(pos: Vec2, size: u64) -> Rect {
    let w = measure_text(size.to_string(), None, 16, 1.).width + 14.;
    Rect::new(pos.x - w / 2., pos.y + 6., w, 20.)
}
pub fn frame_rect(a: Vec2, b: Vec2) -> Rect {
    let start = a.min(b);
    let size = (a - b).abs();
    Rect::new(start.x, start.y, size.x, size.y)
}
fn arrow(a: Vec2, b: Vec2, color: Color) {
    let delta = b - a;
    if delta.length_squared() < 1. {
        return;
    }
    let d = delta.normalize();
    let side = vec2(-d.y, d.x);
    let len = delta.length().min(14.);
    let base = b - d * len;
    draw_line(a.x, a.y, base.x, base.y, 2.6, color);
    draw_triangle(b, base + side * len * 0.43, base - side * len * 0.43, color);
}

pub fn panel() -> Rect {
    Rect::new(screen_width() - 372., screen_height() - 174., 360., 128.)
}
fn buttons() -> [(Rect, Action); 2] {
    let r = panel();
    [
        (Rect::new(r.x + 12., r.y + 47., 164., 36.), Action::Recruit),
        (Rect::new(r.x + 184., r.y + 47., 164., 36.), Action::March),
    ]
}
fn message(err: OrderError) -> &'static str {
    match err {
        OrderError::Neutral => "Сначала объявите войну владельцу",
        OrderError::NotOwned => "Нужна своя провинция без чужих войск",
        OrderError::NoRoute => "Нет сухопутного пути",
        OrderError::InvalidCount => "Проверьте численность",
        OrderError::NoArmy => "Здесь нет армии",
        OrderError::NotAdjacent => "Нужна соседняя провинция на суше",
        OrderError::NoFunds => "Недостаточно денег в казне",
        OrderError::NoPopulation => "Недостаточно жителей",
    }
}
impl App {
    pub fn army_panel_visible(&self) -> bool {
        self.campaign.as_ref().is_some_and(|game| {
            game.player().is_some() && self.selected.and_then(|id| game.province(id)).is_some()
        })
    }
    pub fn army_hit(&self, mouse: Vec2) -> Option<Action> {
        if self.campaign.as_ref()?.player().is_some() && frame_button().contains(mouse) {
            return Some(Action::Frame);
        }
        if self.marching && split_bar().contains(mouse) {
            return Some(Action::Split);
        }
        if !self.army_panel_visible() {
            return None;
        }
        buttons()
            .into_iter()
            .find(|(r, a)| r.contains(mouse) && (!self.marching || *a != Action::Recruit))
            .map(|(_, a)| a)
    }
    pub fn army_action(&mut self, action: Action) {
        let (Some(game), Some(id)) = (&mut self.campaign, self.selected) else {
            return;
        };
        if game.player().is_none() {
            return;
        }
        self.army_note = None;
        match action {
            Action::Recruit => {
                self.army_note = Some(match game.recruit(id) {
                    Ok(()) => "Пополнение зачислено",
                    Err(e) => message(e),
                });
                if self.mode == super::thematic::Mode::Population {
                    self.paint_mode(self.mode);
                }
            }
            Action::March => {
                if self.marching {
                    self.marching = false;
                    return;
                }
                let Some(a) = game.army(id).filter(|a| Some(a.country) == game.player()) else {
                    self.army_note = Some("Здесь нет вашей армии");
                    return;
                };
                if a.destination.is_some() {
                    self.army_note = Some(match game.order(id, None) {
                        Ok(()) => "Приказ отменён",
                        Err(e) => message(e),
                    });
                } else if game.land_neighbors(id).is_empty() {
                    self.army_note = Some("Нет сухопутных соседей");
                } else {
                    self.select_armies(vec![id]);
                }
            }
            _ => {}
        }
    }
    pub fn select_armies(&mut self, ids: Vec<u32>) {
        self.last_click = None;
        self.army_note = None;
        self.marching = !ids.is_empty();
        self.selected = ids.first().copied();
        self.group = Selection {
            sources: ids,
            share: 1.,
            ..Default::default()
        };
    }
    fn units(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.group.sources.iter().filter_map(|&id| {
            self.campaign.as_ref()?.army(id).map(|a| {
                (
                    id,
                    ((self.group.share * a.size as f32).round() as u64).clamp(1, a.size),
                )
            })
        })
    }
    pub fn split_at(&mut self, x: f32) {
        let bar = split_bar();
        self.group.share = ((x - bar.x) / bar.w).clamp(0., 1.);
    }
    pub fn preview_target(&mut self, target: Option<u32>) {
        if !self.marching || target == self.group.target {
            return;
        }
        self.group.target = target;
        self.group.preview = target
            .and_then(|to| {
                self.campaign
                    .as_ref()?
                    .plan(&self.units().collect::<Vec<_>>(), to)
                    .ok()
            })
            .unwrap_or_default();
    }
    pub fn choose_target(&mut self, target: Option<u32>) {
        let units: Vec<_> = self.units().collect();
        let Some(game) = &mut self.campaign else {
            return;
        };
        let result = target
            .ok_or(OrderError::NoRoute)
            .and_then(|to| game.march(&units, to));
        match result {
            Ok(()) => {
                self.marching = false;
                self.army_note = Some("Приказ принят");
            }
            Err(e) => self.army_note = Some(message(e)),
        }
    }
    // Геометрия клика и рамки учитывает все видимые копии одной и той же армии.
    pub fn armies_in(&self, area: Rect, own_only: bool) -> Vec<u32> {
        let Some(game) = &self.campaign else {
            return vec![];
        };
        let Some(player) = game.player() else {
            return vec![];
        };
        let period = self.overview.map.width * self.scale;
        let mut ids = Vec::new();
        for (id, a) in game.armies() {
            if (own_only && player != a.country) || (self.scale < 1.2 && self.selected != Some(id))
            {
                continue;
            }
            let Some(&p) = self.labels.get(&id) else {
                continue;
            };
            let mut center = self.camera.world_to_screen(p);
            if self.wraps() {
                center.x += ((area.center().x - center.x) / period).round() * period;
            }
            if center.y + 26. < area.y || center.y + 6. > area.y + area.h {
                continue;
            }
            if marker(center, a.size).overlaps(&area) {
                ids.push(id);
            }
        }
        ids
    }
    fn draw_route(&self, mut from: u32, route: &Route, color: Color) {
        let period = self.overview.map.width * self.scale;
        for &to in &route.steps {
            let (Some(a), Some(b)) = (self.labels.get(&from), self.labels.get(&to)) else {
                return;
            };
            let start = self.camera.world_to_screen(*a);
            let mut end = self.camera.world_to_screen(*b);
            if self.wraps() {
                end.x -= ((end.x - start.x) / period).round() * period;
            }
            let copies = if self.wraps() {
                ((-start.x.max(end.x) - 12.) / period).ceil() as i32
                    ..=((screen_width() - start.x.min(end.x) + 12.) / period).floor() as i32
            } else {
                0..=0
            };
            for copy in copies {
                let dx = vec2(copy as f32 * period, 0.);
                arrow(start + dx, end + dx, color);
            }
            from = to;
        }
    }
    pub fn draw_armies(&self) {
        let (Some(game), Some(world)) = (&self.campaign, &self.politics) else {
            return;
        };
        let Some(player) = game.player() else { return };
        let button = frame_button();
        draw_rectangle(
            button.x,
            button.y,
            button.w,
            button.h,
            if self.group.frame {
                DARKGREEN
            } else {
                Color::from_rgba(10, 19, 32, 240)
            },
        );
        draw_text(
            if self.group.frame {
                "Обведите армии"
            } else {
                "Рамка   [Shift + ЛКМ]"
            },
            button.x + 14.,
            button.y + 24.,
            18.,
            WHITE,
        );
        if let Some(start) = self.pan_drag.as_ref().and_then(|d| d.box_start) {
            let r = frame_rect(start, mouse_position().into());
            draw_rectangle(r.x, r.y, r.w, r.h, Color::new(0.35, 0.93, 0.8, 0.15));
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 2., WHITE);
        }
        if self.marching {
            for (&from, route) in &self.group.preview {
                self.draw_route(from, route, WHITE);
            }
        }
        let width = self.overview.map.width;
        let period = width * self.scale;
        let screen = vec2(screen_width(), screen_height());
        for (id, a) in game.armies() {
            let picked = self.marching && self.group.sources.contains(&id);
            if let Some(route) = game.route(id) {
                if !picked || self.group.preview.is_empty() {
                    self.draw_route(id, route, GOLD);
                }
            }
            if self.scale < 1.2 && self.selected != Some(id) {
                continue;
            }
            let Some(&p) = self.labels.get(&id) else {
                continue;
            };
            let pos = self.camera.world_to_screen(p);
            if pos.y < -25. || pos.y > screen.y + 25. {
                continue;
            }
            let copies = if self.wraps() {
                ((-pos.x - 30.) / period).ceil() as i32
                    ..=((screen.x - pos.x + 30.) / period).floor() as i32
            } else {
                0..=0
            };
            for copy in copies {
                let center = pos + vec2(copy as f32 * period, 0.);
                if center.x < -30. || center.x > screen.x + 30. {
                    continue;
                }
                let [r, g, b] = world.countries[a.country].color;
                let ink = if a.country == player {
                    GOLD
                } else {
                    Color::new(r, g, b, 1.)
                };
                let rect = marker(center, a.size);
                if picked {
                    draw_rectangle_lines(
                        rect.x - 2.,
                        rect.y - 2.,
                        rect.w + 4.,
                        rect.h + 4.,
                        3.,
                        WHITE,
                    );
                }
                let text = a.size.to_string();
                let w = rect.w;
                draw_rectangle(
                    center.x - w / 2.,
                    center.y + 6.,
                    w,
                    20.,
                    Color::from_rgba(12, 21, 34, 236),
                );
                draw_rectangle(center.x - w / 2., center.y + 6., 4., 20., ink);
                draw_text(text, center.x - w / 2. + 9., center.y + 21., 16., WHITE);
            }
        }
        let Some(n) = game.nation(player) else { return };
        if let Some(fight) = game.battles().last() {
            let result = match fight.winner {
                Some(w) if w == player => "Победа",
                None => "Ничья",
                _ => "Поражение",
            };
            let text = format!(
                "Боёв: {}   ·   {} в #{}   ·   Всего потерь: {}",
                game.battles().len(),
                result,
                fight.province,
                game.battles().iter().map(|b| b.losses).sum::<u64>()
            );
            let x = (screen.x - measure_text(&text, None, 18, 1.).width) * 0.5;
            draw_rectangle(x - 10., 12., screen.x - 2. * x + 20., 32., BLACK);
            draw_text(text, x, 34., 18., GOLD);
        }
        if !self.army_panel_visible() {
            return;
        }
        let Some(id) = self.selected else { return };
        let r = panel();
        draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(10, 19, 32, 246));
        let army = game.army(id);
        let title = army.map_or_else(
            || "Нет гарнизона".to_owned(),
            |a| format!("{}   ·   {}", world.countries[a.country].name, a.size),
        );
        let title = if self.marching {
            let total: u64 = self.units().map(|(_, n)| n).sum();
            format!("Отрядов {}  ·  {}", self.group.sources.len(), total)
        } else {
            title
        };
        draw_text(title, r.x + 12., r.y + 28., 21., WHITE);
        draw_text(
            format!("Всего {}  (−{})", n.soldiers, n.upkeep()),
            r.x + 211.,
            r.y + 28.,
            17.,
            LIGHTGRAY,
        );
        for (b, action) in buttons() {
            if self.marching && action == Action::Recruit {
                let bar = split_bar();
                let length = bar.w * self.group.share;
                draw_rectangle(bar.x, bar.y + 12., bar.w, 4., GRAY);
                draw_rectangle(bar.x, bar.y + 12., length, 4., GOLD);
                draw_circle(bar.x + length, bar.y + 14., 7., WHITE);
                continue;
            }
            let own = army.is_some_and(|a| a.country == player);
            let enabled = if action == Action::Recruit {
                game.owner(id) == Some(player) && (army.is_none() || own)
            } else {
                own
            };
            let label = if action == Action::Recruit {
                format!("+{RECRUITS} за {PRICE}   [R]")
            } else if self.marching || army.is_some_and(|a| a.destination.is_some()) {
                "Отмена   [M]".into()
            } else {
                "Движение   [M]".into()
            };
            draw_rectangle(
                b.x,
                b.y,
                b.w,
                b.h,
                if !enabled {
                    Color::from_rgba(34, 44, 55, 255)
                } else if b.contains(mouse_position().into()) {
                    GOLD
                } else {
                    Color::from_rgba(245, 204, 120, 255)
                },
            );
            let w = measure_text(&label, None, 18, 1.).width;
            draw_text(
                label,
                b.x + (b.w - w) / 2.,
                b.y + 24.,
                18.,
                if enabled { BLACK } else { GRAY },
            );
        }
        let prompt = if self.marching {
            if let Some(turns) = self.group.preview.values().map(|r| r.steps.len()).max() {
                format!("Ходов до цели: {}   ·   ПКМ — отмена", turns)
            } else if self
                .group
                .target
                .is_some_and(|id| game.owner(id).is_some() && !game.can_enter(id))
            {
                "Граница закрыта. Сначала объявите войну".into()
            } else if self.group.target.is_some() {
                "Нет сухопутного пути".into()
            } else {
                self.army_note
                    .unwrap_or("Задайте численность и выберите цель")
                    .to_owned()
            }
        } else if let Some(route) = game.route(id) {
            format!(
                "{} в #{}   ·   Осталось ходов: {}",
                route.count,
                army.and_then(|a| a.destination).unwrap_or(id),
                route.steps.len()
            )
        } else {
            self.army_note
                .unwrap_or("Нажмите на численность армии на карте")
                .to_owned()
        };
        draw_text(prompt, r.x + 12., r.y + 109., 17., LIGHTGRAY);
    }
}

#[test]
fn selection_box_works_in_either_direction() {
    assert_eq!(
        frame_rect(vec2(120., 50.), vec2(20., 90.)),
        Rect::new(20., 50., 100., 40.)
    );
    assert_eq!(
        frame_rect(vec2(20., 90.), vec2(120., 50.)),
        Rect::new(20., 50., 100., 40.)
    );
}
