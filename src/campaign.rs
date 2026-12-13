//! Месячная симуляция. Деньги и население учитываются в целых единицах.
pub mod army;
pub mod war;
use crate::{gen::Rng, geography::Connection, map::GameMap, politics::Politics};
use std::collections::{BTreeMap, HashMap};

const LIMIT: u64 = 1_000_000_000;
#[derive(Debug, PartialEq)]
pub struct ProvinceStats {
    owner: usize,
    pub population: u64,
    pub economy: u64,
    pub development: u64,
    pub happiness: u64,
    pub stability: u64,
    pub migration: i64,
    pub births: u64,
    pub origins: BTreeMap<usize, u64>,
    potential: u64,
    neighbors: Vec<u32>,
}
impl ProvinceStats {
    fn appeal(&self) -> u64 {
        self.happiness
            + self.stability / 2
            + self.development / 2
            + (self.economy * 400 / self.population.max(1)).min(100)
    }
    fn majority(&self) -> usize {
        self.origins
            .iter()
            .max_by_key(|(_, count)| *count)
            .map_or(self.owner, |(&id, _)| id)
    }
    fn grow(&mut self, n: &Nation) {
        let b = n.policy;
        self.migration = 0;
        let crowd = (self.population / (self.economy + 100)).min(80);
        let target = (85 + 2 * b.goods + self.development / 5)
            .saturating_sub(b.tax + crowd / 2)
            .min(100);
        self.happiness = approach(self.happiness, target, 3);
        self.stability = approach(
            self.stability,
            (self.happiness + self.development + 60) / 3,
            2,
        );
        let rate = (self.potential + b.goods + self.happiness / 10).saturating_sub(crowd / 2);
        self.births = (self.population * rate / 10000).min(LIMIT - self.population);
        self.population += self.births;
        let origin = self.majority();
        *self.origins.entry(origin).or_default() += self.births;
        let productivity = self.development + self.stability + n.tech();
        let gain = self.economy * b.investment * productivity / 1_000_000;
        self.economy = (self.economy + gain).min(LIMIT);
    }
}
fn approach(value: u64, target: u64, step: u64) -> u64 {
    target.clamp(value.saturating_sub(step), value + step)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Tax,
    Goods,
    Investment,
    Research,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    pub tax: u64,
    pub goods: u64,
    pub investment: u64,
    pub research: u64,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            tax: 50,
            goods: 10,
            investment: 20,
            research: 5,
        }
    }
}
impl Policy {
    pub fn value(&self, item: Item) -> u64 {
        match item {
            Item::Tax => self.tax,
            Item::Goods => self.goods,
            Item::Investment => self.investment,
            Item::Research => self.research,
        }
    }
}
#[derive(Default, Debug, PartialEq)]
pub struct Nation {
    pub population: u64,
    pub economy: u64,
    pub treasury: u64,
    pub debt: u64,
    pub policy: Policy,
    pub science: u64,
    pub soldiers: u64,
    capital: Option<u32>,
    districts: u64,
}
impl Nation {
    pub fn tech(&self) -> u64 {
        (self.science / (1000 * self.districts.max(1))).min(50)
    }
    pub fn gross(&self) -> u64 {
        self.population * self.policy.tax / 50000 + self.economy * (100 + self.tech()) / 10000
    }
    pub fn cost(&self, item: Item) -> u64 {
        self.gross() * self.policy.value(item) / 100
    }
    pub fn administration(&self) -> u64 {
        self.districts * 4 + self.population / 10000
    }
    pub fn interest(&self) -> u64 {
        self.debt / 200
    }
    pub fn upkeep(&self) -> u64 {
        self.soldiers.div_ceil(100)
    }
    pub fn net(&self) -> i64 {
        self.gross() as i64
            - self.upkeep() as i64
            - self.administration() as i64
            - self.interest() as i64
            - self.cost(Item::Goods) as i64
            - self.cost(Item::Investment) as i64
            - self.cost(Item::Research) as i64
    }
    fn settle(&mut self) {
        let balance = self.treasury as i128 - self.debt as i128 + self.net() as i128;
        self.treasury = balance.clamp(0, i64::MAX as i128) as u64;
        self.debt = (-balance).clamp(0, i64::MAX as i128) as u64;
        self.science = self.science.saturating_add(self.cost(Item::Research));
    }
}

#[derive(Debug, PartialEq)]
pub struct Campaign {
    provinces: HashMap<u32, ProvinceStats>,
    ids: Vec<u32>,
    forces: army::Forces,
    wars: BTreeMap<usize, war::War>,
    nations: Vec<Nation>,
    player: Option<usize>,
    elapsed: u32,
}
impl Campaign {
    pub fn new(map: &GameMap, world: &Politics, seed: u64) -> Self {
        let mut nations: Vec<_> = world.countries.iter().map(|_| Nation::default()).collect();
        let mut provinces = HashMap::with_capacity(map.provinces.len());
        for p in &map.provinces {
            let Some(country) = world.owner(p.id) else {
                continue;
            };
            let mut rng = Rng::new(seed ^ (p.id as u64).wrapping_mul(0x9e3779b97f4a7c15));
            let weight = if country.capital == p.id { 2 } else { 1 };
            let population = (10000 + rng.next_u64() % 40001) * weight;
            let economy = (800 + rng.next_u64() % 4201) * weight;
            let n = &mut nations[country.id];
            n.population += population;
            n.economy += economy;
            n.districts += 1;
            provinces.insert(
                p.id,
                ProvinceStats {
                    owner: country.id,
                    population,
                    economy,
                    development: 25 + rng.next_u64() % 56,
                    happiness: 55 + rng.next_u64() % 21,
                    stability: 70,
                    potential: 3 + rng.next_u64() % 10,
                    migration: 0,
                    births: 0,
                    neighbors: world
                        .connections(p.id, Connection::Land)
                        .filter(|&id| world.owner(id).is_some())
                        .collect(),
                    origins: BTreeMap::from([(country.id, population)]),
                },
            );
        }
        let mut ids: Vec<_> = provinces.keys().copied().collect();
        ids.sort_unstable();
        let mut forces = army::Forces::default();
        for c in &world.countries {
            nations[c.id].capital = Some(c.capital);
            forces.add(c.capital, c.id, army::GARRISON);
            nations[c.id].soldiers = army::GARRISON;
        }
        for n in &mut nations {
            n.treasury = n.net().max(0) as u64 * 3;
        }
        Self {
            provinces,
            ids,
            forces,
            wars: BTreeMap::new(),
            nations,
            player: None,
            elapsed: 0,
        }
    }
    pub fn provinces(&self) -> impl Iterator<Item = (u32, &ProvinceStats)> {
        self.provinces.iter().map(|(&id, p)| (id, p))
    }
    pub fn province(&self, id: u32) -> Option<&ProvinceStats> {
        self.provinces.get(&id)
    }
    pub fn nation(&self, id: usize) -> Option<&Nation> {
        self.nations.get(id)
    }
    pub fn player(&self) -> Option<usize> {
        self.player
    }
    pub fn turn(&self) -> u32 {
        self.elapsed + 1
    }
    pub fn date(&self) -> (u32, u32) {
        (1440 + self.elapsed / 12, 1 + self.elapsed % 12)
    }
    pub fn start(&mut self, province: u32) -> bool {
        if self.player.is_some() {
            return false;
        }
        let Some(p) = self.province(province) else {
            return false;
        };
        self.player = Some(p.owner);
        true
    }
    pub fn set_percent(&mut self, item: Item, value: u64) -> bool {
        let Some(id) = self.player else { return false };
        if value > 100 {
            return false;
        }
        let b = &mut self.nations[id].policy;
        match item {
            Item::Tax => b.tax = value,
            Item::Goods => b.goods = value,
            Item::Investment => b.investment = value,
            Item::Research => b.research = value,
        }
        true
    }
    pub fn cycle_investment(&mut self) {
        if let Some(id) = self.player {
            self.set_percent(
                Item::Investment,
                ((self.nations[id].policy.investment / 20 + 1) % 3) * 20,
            );
        }
    }
    fn migrate(&mut self) {
        // Решения по одному снимку. Порядок ID разрешает конкуренцию за последние места.
        let mut moves = Vec::new();
        for &id in &self.ids {
            let p = &self.provinces[&id];
            let Some((score, to)) = p
                .neighbors
                .iter()
                .map(|&j| (self.provinces[&j].appeal(), j))
                .max()
            else {
                continue;
            };
            let gap = score.saturating_sub(p.appeal() + 12);
            if gap == 0 {
                continue;
            }
            let origin = p.majority();
            let count = (p.population * gap.min(60) / 20000).min(p.origins[&origin]);
            if count > 0 {
                moves.push((id, to, origin, count));
            }
        }
        for (from, to, origin, count) in moves {
            let count = count.min(LIMIT - self.provinces[&to].population);
            if count == 0 {
                continue;
            }
            if let Some(p) = self.provinces.get_mut(&from) {
                p.population -= count;
                p.migration -= count as i64;
                if let Some(group) = p.origins.get_mut(&origin) {
                    *group -= count;
                }
            }
            if let Some(p) = self.provinces.get_mut(&to) {
                p.population += count;
                p.migration += count as i64;
                *p.origins.entry(origin).or_default() += count;
            }
        }
    }
    pub fn advance(&mut self) -> bool {
        if self.player.is_none() || self.elapsed >= u32::MAX - 1 {
            return false;
        }
        for n in &mut self.nations {
            n.settle();
            n.population = 0;
            n.economy = 0;
        }
        for p in self.provinces.values_mut() {
            let n = &self.nations[p.owner];
            p.grow(n);
            if (self.elapsed + 1).is_multiple_of(12) {
                p.development = approach(
                    p.development,
                    (25 + n.policy.investment + n.tech() + p.stability / 4).min(100),
                    1,
                );
            }
        }
        self.forces.resolve();
        self.occupy();
        for fight in &self.forces.battles {
            self.nations[fight.attacker].soldiers -= fight.losses;
            self.nations[fight.defender].soldiers -= fight.losses;
        }
        self.migrate();
        for p in self.provinces.values() {
            let n = &mut self.nations[p.owner];
            n.population += p.population;
            n.economy += p.economy;
        }
        self.elapsed += 1;
        true
    }
}
