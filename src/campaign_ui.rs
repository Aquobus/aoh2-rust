use super::{
    thematic::{Mode, MODES},
    App,
};
use aoh2_rust::campaign::{Item, Nation};
use macroquad::prelude::*;
const ROWS: [(Item, &str); 4] = [
    (Item::Tax, "Налоги"),
    (Item::Goods, "Товары"),
    (Item::Investment, "Инвестиции"),
    (Item::Research, "Наука"),
];
fn slider(i: usize) -> Rect {
    Rect::new(30., 258. + i as f32 * 43., 252., 20.)
}
fn slider_value(r: Rect, x: f32) -> u64 {
    ((x - r.x) / r.w * 100.).clamp(0., 100.).round() as u64
}
fn map_box() -> Rect {
    Rect::new(12., screen_height() - 111., 288., 65.)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    War(crate::war_ui::WarAction),
    Start,
    Next,
    Budget,
    Mode(Mode),
    Slider(usize),
    Quick,
    Frame,
    Split,
    Recruit,
    March,
}

const GOLD_INK: Color = Color::from_rgba(247, 205, 119, 255);
const MINT: Color = Color::from_rgba(122, 224, 190, 255);

impl App {
    fn country_id(&self) -> Option<usize> {
        let game = self.campaign.as_ref()?;
        game.player().or_else(|| game.owner(self.selected?))
    }

    pub(super) fn panel(&self) -> Rect {
        let height = if self.country_id().is_none() {
            76.
        } else if self.campaign.as_ref().and_then(|c| c.player()).is_some() {
            if self.budget_open {
                520.
            } else {
                304.
            }
        } else {
            218.
        };
        Rect::new(12., 12., 288., height)
    }

    fn button(&self, action: Action) -> Rect {
        let r = self.panel();
        Rect::new(
            r.x + 12.,
            r.y + r.h - if action == Action::Budget { 94. } else { 50. },
            r.w - 24.,
            38.,
        )
    }

    fn action_at(&self, mouse: Vec2) -> Option<Action> {
        if self.war_panel().is_some_and(|r| r.contains(mouse)) {
            return self.war_hit(mouse);
        }
        if let Some(hit) = self.army_hit(mouse) {
            return Some(hit);
        }
        if self.modes_visible() && map_box().contains(mouse) {
            return Some(Action::Mode(MODES[(self.mode as usize + 1) % MODES.len()]));
        }
        if self.budget_open {
            for i in 0..4 {
                if slider(i).contains(mouse) {
                    return Some(Action::Slider(i));
                }
            }
        }
        self.country_id()?;
        let running = self.campaign.as_ref()?.player().is_some();
        let main = if running { Action::Next } else { Action::Start };
        if self.button(main).contains(mouse) {
            Some(main)
        } else if running && self.button(Action::Budget).contains(mouse) {
            Some(Action::Budget)
        } else {
            None
        }
    }

    pub(super) fn act(&mut self, action: Action) {
        let Some(game) = &mut self.campaign else {
            return;
        };
        match action {
            Action::War(a) => self.war_action(a),
            Action::Start => {
                if let Some(id) = self.selected {
                    game.start(id);
                }
            }
            Action::Frame => {
                self.group.frame = !self.group.frame;
                self.marching = false;
                self.army_note = None;
            }
            Action::Split => {}
            Action::Recruit | Action::March => self.army_action(action),
            Action::Next => {
                self.group.frame = false;
                self.marching = false;
                self.army_note = None;
                self.treaty.confirm = None;
                let occupied = game.occupied_count();
                if game.advance()
                    && (self.mode != Mode::Political || game.occupied_count() != occupied)
                {
                    self.paint_mode(self.mode);
                }
            }
            Action::Quick => game.cycle_investment(),
            Action::Budget => {
                self.budget_open = !self.budget_open;
                self.pressed_action = None;
                #[cfg(windows)]
                {
                    self.slider_capture = None;
                }
            }
            Action::Mode(mode) => self.paint_mode(mode),
            Action::Slider(_) => {}
        }
    }

    pub(super) fn campaign_input(&mut self, mouse: Vec2) -> bool {
        let Some(game) = &self.campaign else {
            return false;
        };
        let running = game.player().is_some();
        let over = self.war_panel().is_some_and(|r| r.contains(mouse))
            || (running && super::army_ui::frame_button().contains(mouse))
            || self.panel().contains(mouse)
            || (self.army_panel_visible() && super::army_ui::panel().contains(mouse))
            || (self.modes_visible() && map_box().contains(mouse));
        let hit = self.action_at(mouse);
        let mut action = None;
        if is_mouse_button_pressed(MouseButton::Left) {
            self.pressed_action = hit;
            #[cfg(windows)]
            if matches!(hit, Some(Action::Slider(_) | Action::Split)) {
                self.slider_capture = crate::mouse_capture::Capture::begin();
            }
            if over {
                self.coast = Vec2::ZERO;
                self.last_click = None;
            }
        }
        #[cfg(windows)]
        if matches!(self.pressed_action, Some(Action::Slider(_) | Action::Split))
            && (self.slider_capture.is_none() || !crate::mouse_capture::Capture::active())
        {
            self.pressed_action = None;
        }
        if self.pressed_action == Some(Action::Split) {
            self.split_at(mouse.x);
        }
        if let Some(Action::Slider(i)) = self.pressed_action {
            let r = slider(i);
            let value = slider_value(r, mouse.x);
            if let Some(c) = &mut self.campaign {
                c.set_percent(ROWS[i].0, value);
            }
        }
        if is_mouse_button_released(MouseButton::Left) {
            if self.pressed_action.take() == hit {
                action = hit;
            }
        } else if !is_mouse_button_down(MouseButton::Left) {
            self.pressed_action = None;
        }
        #[cfg(windows)]
        if !matches!(self.pressed_action, Some(Action::Slider(_) | Action::Split)) {
            self.slider_capture = None;
        }
        if action.is_none() {
            if !running && is_key_pressed(KeyCode::Enter) {
                action = Some(Action::Start)
            } else if running && is_key_pressed(KeyCode::Space) {
                action = Some(Action::Next)
            }
        }
        for (i, key) in [
            KeyCode::Key1,
            KeyCode::Key2,
            KeyCode::Key3,
            KeyCode::Key4,
            KeyCode::Key5,
            KeyCode::Key6,
        ]
        .iter()
        .enumerate()
        {
            if is_key_pressed(*key) {
                action = Some(Action::Mode(MODES[i]));
            }
        }
        if running && is_key_pressed(KeyCode::B) {
            action = Some(Action::Budget);
        }
        if running && is_key_pressed(KeyCode::I) {
            action = Some(Action::Quick);
        }
        if running && is_key_pressed(KeyCode::R) {
            action = Some(Action::Recruit);
        }
        if running && is_key_pressed(KeyCode::M) {
            action = Some(Action::March);
        }
        if let Some(a) = action {
            self.act(a);
        }
        over
    }

    fn draw_action(&self, a: Action, label: &str) {
        let r = self.button(a);
        let hover = r.contains(mouse_position().into());
        let bg = if a == Action::Budget {
            if hover {
                DARKGRAY
            } else {
                Color::from_rgba(40, 61, 79, 255)
            }
        } else if hover {
            WHITE
        } else {
            GOLD_INK
        };
        draw_rectangle(r.x, r.y, r.w, r.h, bg);
        let width = measure_text(label, None, 19, 1.).width;
        draw_text(
            label,
            r.x + (r.w - width) * 0.5,
            r.y + 25.,
            19.,
            if a == Action::Budget { WHITE } else { BLACK },
        );
    }

    pub(super) fn draw_campaign(&self) {
        let (Some(game), Some(world)) = (&self.campaign, &self.politics) else {
            return;
        };
        if self.modes_visible() {
            self.draw_modes();
        }
        let r = self.panel();
        draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(10, 19, 32, 246));
        let x = r.x + 15.;
        let y = r.y;
        let Some(id) = self.country_id() else {
            draw_text("Новая партия", x, y + 30., 25., GOLD_INK);
            draw_text("Выберите провинцию на суше", x, y + 56., 19., WHITE);
            return;
        };
        let (Some(c), Some(n)) = (world.countries.get(id), game.nation(id)) else {
            return;
        };
        let [red, g, b] = c.color;
        draw_rectangle(r.x, y, 4., r.h, Color::new(red, g, b, 1.));
        let (year, month) = game.date();
        let running = game.player().is_some();
        let title = if running {
            format!("Ход {}    /    {month:02}.{year}", game.turn())
        } else {
            format!("Выбор страны    /    {month:02}.{year}")
        };
        draw_text(title, x, y + 24., 18., GOLD_INK);
        draw_text(&c.name, x, y + 54., 27., WHITE);
        for (i, (label, value, color)) in [
            ("Население", n.population.to_string(), WHITE),
            ("Экономика", n.economy.to_string(), WHITE),
            ("Казна", n.treasury.to_string(), GOLD_INK),
            (
                "За месяц",
                format!("{:+}", n.net()),
                if n.net() < 0 {
                    Color::from_rgba(255, 131, 110, 255)
                } else {
                    MINT
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + 81. + i as f32 * 23.;
            draw_text(label, x, top, 19., LIGHTGRAY);
            let width = measure_text(&value, None, 20, 1.).width;
            draw_text(value, r.x + r.w - 16. - width, top, 20., color);
        }
        if running {
            draw_text(
                format!("Долг {}   ·   Технологии {} / 50", n.debt, n.tech()),
                x,
                y + 176.,
                18.,
                WHITE,
            );
            draw_text(
                format!(
                    "Наука {}   ·   Инвестиции {}%",
                    n.science, n.policy.investment
                ),
                x,
                y + 197.,
                17.,
                LIGHTGRAY,
            );
            if self.budget_open {
                self.draw_budget(n);
            }
            self.draw_action(
                Action::Budget,
                if self.budget_open {
                    "Свернуть бюджет   [B]"
                } else {
                    "Бюджет   [B]"
                },
            );
            self.draw_action(Action::Next, "Следующий ход   [Пробел]");
        } else {
            self.draw_action(Action::Start, "Начать игру   [Enter]");
        }
    }

    fn draw_budget(&self, n: &Nation) {
        draw_text(
            format!(
                "Доход {}   ·   Управление −{}",
                n.gross(),
                n.administration()
            ),
            27.,
            233.,
            17.,
            GOLD_INK,
        );
        for (i, (item, label)) in ROWS.into_iter().enumerate() {
            let r = slider(i);
            let value = n.policy.value(item);
            let amount = if item == Item::Tax {
                format!("+{}", n.population * value / 50000)
            } else {
                format!("−{}", n.cost(item))
            };
            draw_text(format!("{label}   {value}%"), 27., r.y - 2., 18., WHITE);
            let width = measure_text(&amount, None, 17, 1.).width;
            draw_text(amount, 284. - width, r.y - 2., 17., LIGHTGRAY);
            let len = r.w * value as f32 / 100.;
            draw_rectangle(r.x, r.y + 8., r.w, 4., DARKGRAY);
            draw_rectangle(r.x, r.y + 8., len, 4., MINT);
            draw_circle(r.x + len, r.y + 10., 6., WHITE);
        }
        draw_text(
            format!("Проценты по долгу   −{}", n.interest()),
            27.,
            422.,
            17.,
            LIGHTGRAY,
        );
    }
    fn modes_visible(&self) -> bool {
        self.panel().h + 16. <= map_box().y
    }
    fn draw_modes(&self) {
        let r = map_box();
        draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(10, 19, 32, 246));
        draw_text(self.mode.label(), 26., r.y + 25., 21., WHITE);
        draw_text("1–6   ›", 236., r.y + 25., 18., GOLD_INK);
        if let Some(range) = self.map_range {
            let (lo, hi) = (range.min.to_string(), range.max.to_string());
            let left = 32. + measure_text(&lo, None, 16, 1.).width;
            let right = 280. - measure_text(&hi, None, 16, 1.).width;
            let step = (right - left) / 48.;
            for i in 0..48 {
                let t = if range.min == range.max {
                    0.5
                } else {
                    i as f32 / 47.
                };
                draw_rectangle(
                    left + i as f32 * step,
                    r.y + 39.,
                    step + 0.1,
                    9.,
                    self.mode.shade(t).into(),
                );
            }
            draw_text(lo, 26., r.y + 49., 16., WHITE);
            draw_text(hi, right + 6., r.y + 49., 16., WHITE);
        } else if self.mode == Mode::Political {
            draw_text("Нажмите для смены карты", 26., r.y + 49., 17., LIGHTGRAY);
        } else {
            draw_text("Нет данных", 26., r.y + 49., 17., LIGHTGRAY);
        }
    }
}

#[test]
fn slider_supports_every_percent_and_clamps_outside_window() {
    for i in 0..ROWS.len() {
        let r = slider(i);
        for value in 0..=100 {
            assert_eq!(slider_value(r, r.x + r.w * value as f32 / 100.), value);
        }
        assert_eq!(slider_value(r, -100.), 0);
        assert_eq!(slider_value(r, 3000.), 100);
    }
}
