use super::Campaign;
use std::collections::{BTreeMap, HashMap, VecDeque};

pub const RECRUITS: u64 = 100;
pub const PRICE: u64 = 20;
pub const GARRISON: u64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Army {
    pub id: u64,
    pub country: usize,
    pub size: u64,
    pub destination: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battle {
    pub province: u32,
    pub attacker: usize,
    pub defender: usize,
    pub losses: u64,
    pub winner: Option<usize>,
}

#[derive(Debug, PartialEq)]
pub struct Route {
    pub steps: VecDeque<u32>,
    pub count: u64,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Forces {
    pub(super) stacks: BTreeMap<u32, Army>,
    next_id: u64,
    routes: BTreeMap<u32, Route>,
    pub(super) battles: Vec<Battle>,
}

impl Forces {
    pub(super) fn withdraw(&mut self, player: usize, home: u32, closed: impl Fn(u32) -> bool) {
        self.routes
            .retain(|&id, route| !closed(id) && !route.steps.iter().any(|&p| closed(p)));
        let mut returning = 0;
        self.stacks.retain(|&id, a| {
            if !self.routes.contains_key(&id) {
                a.destination = None;
            }
            if a.country == player && closed(id) {
                returning += a.size;
                false
            } else {
                true
            }
        });
        if returning > 0 {
            self.add(home, player, returning);
        }
    }

    pub(super) fn add(&mut self, province: u32, country: usize, size: u64) {
        if let Some(a) = self.stacks.get_mut(&province) {
            a.size += size;
        } else {
            self.stacks.insert(
                province,
                Army {
                    id: self.next_id,
                    country,
                    size,
                    destination: None,
                },
            );
            self.next_id += 1;
        }
    }

    // Сначала все отряды покидают исходные клетки. Союзные подкрепления
    // объединяются до боя, поэтому цепочка приказов не даёт второго шага.
    pub(super) fn resolve(&mut self) {
        self.battles.clear();
        let mut arrivals = BTreeMap::<u32, (Army, Route)>::new();
        for (from, mut route) in std::mem::take(&mut self.routes) {
            let Some(to) = route.steps.pop_front() else {
                continue;
            };
            let Some(mut army) = self.stacks.remove(&from) else {
                continue;
            };
            army.destination = None;
            if route.count < army.size {
                army.size -= route.count;
                self.stacks.insert(from, army);
                army.id = self.next_id;
                self.next_id += 1;
                army.size = route.count;
            }
            arrivals
                .entry(to)
                .and_modify(|(a, r)| {
                    a.size += army.size;
                    r.count += army.size;
                    // При конфликте разных маршрутов объединённый отряд ждёт нового приказа.
                    if r.steps != route.steps {
                        r.steps.clear();
                    }
                })
                .or_insert((army, route));
        }
        for (to, (mut army, mut route)) in arrivals {
            if let Some(mut other) = self.stacks.remove(&to) {
                if other.country == army.country {
                    other.size += army.size;
                    army = other;
                } else {
                    let losses = army.size.min(other.size);
                    self.battles.push(Battle {
                        province: to,
                        attacker: army.country,
                        defender: other.country,
                        losses,
                        winner: match army.size.cmp(&other.size) {
                            std::cmp::Ordering::Greater => Some(army.country),
                            std::cmp::Ordering::Less => Some(other.country),
                            std::cmp::Ordering::Equal => None,
                        },
                    });
                    route.count = army.size.saturating_sub(losses);
                    if army.size < other.size {
                        army = other;
                    }
                    army.size -= losses;
                }
            }
            if army.size > 0 {
                if route.count > 0 && !route.steps.is_empty() {
                    army.destination = route.steps.back().copied();
                    self.routes.insert(to, route);
                }
                self.stacks.insert(to, army);
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum OrderError {
    NoArmy,
    NotOwned,
    NotAdjacent,
    NoFunds,
    NoPopulation,
    NoRoute,
    Neutral,
    InvalidCount,
}

impl Campaign {
    pub fn armies(&self) -> impl Iterator<Item = (u32, &Army)> {
        self.forces.stacks.iter().map(|(&id, a)| (id, a))
    }
    pub fn army(&self, id: u32) -> Option<&Army> {
        self.forces.stacks.get(&id)
    }
    pub fn battles(&self) -> &[Battle] {
        &self.forces.battles
    }
    pub fn recruit(&mut self, id: u32) -> Result<(), OrderError> {
        let player = self.player.ok_or(OrderError::NotOwned)?;
        if self.army(id).is_some_and(|a| a.country != player) {
            return Err(OrderError::NotOwned);
        }
        let p = self
            .provinces
            .get_mut(&id)
            .filter(|p| p.owner == player)
            .ok_or(OrderError::NotOwned)?;
        let n = &mut self.nations[player];
        if n.treasury < PRICE {
            return Err(OrderError::NoFunds);
        }
        if p.population <= RECRUITS {
            return Err(OrderError::NoPopulation);
        }
        let mut remaining = RECRUITS;
        while remaining > 0 {
            let origin = p.majority();
            let count = remaining.min(p.origins[&origin]);
            remaining -= count;
            *p.origins.entry(origin).or_default() -= count;
            if p.origins[&origin] == 0 {
                p.origins.remove(&origin);
            }
        }
        p.population -= RECRUITS;
        n.population -= RECRUITS;
        n.treasury -= PRICE;
        n.soldiers += RECRUITS;
        self.forces.add(id, player, RECRUITS);
        Ok(())
    }
    pub fn land_neighbors(&self, id: u32) -> &[u32] {
        self.province(id).map_or(&[], |p| &p.neighbors)
    }
    pub fn order(&mut self, from: u32, to: Option<u32>) -> Result<(), OrderError> {
        if to.is_some_and(|id| !self.land_neighbors(from).contains(&id)) {
            return Err(OrderError::NotAdjacent);
        }
        if to.is_some_and(|id| !self.can_enter(id)) {
            return Err(OrderError::Neutral);
        }
        let a = self
            .forces
            .stacks
            .get_mut(&from)
            .ok_or(OrderError::NoArmy)?;
        if Some(a.country) != self.player {
            return Err(OrderError::NotOwned);
        }
        a.destination = to;
        if let Some(target) = to {
            self.forces.routes.insert(
                from,
                Route {
                    steps: VecDeque::from([target]),
                    count: a.size,
                },
            );
        } else {
            self.forces.routes.remove(&from);
        }
        Ok(())
    }

    pub fn route(&self, from: u32) -> Option<&Route> {
        self.forces.routes.get(&from)
    }
    // Один обход в ширину от общей цели даёт кратчайшие пути для всей группы.
    pub fn plan(
        &self,
        units: &[(u32, u64)],
        target: u32,
    ) -> Result<BTreeMap<u32, Route>, OrderError> {
        if self.province(target).is_none() {
            return Err(OrderError::NoRoute);
        }
        if !self.can_enter(target) {
            return Err(OrderError::Neutral);
        }
        if units.is_empty() {
            return Err(OrderError::NoArmy);
        }
        let mut next = HashMap::from([(target, target)]);
        let mut queue = VecDeque::from([target]);
        let mut result = BTreeMap::new();
        for &(from, count) in units {
            let a = self.army(from).ok_or(OrderError::NoArmy)?;
            if Some(a.country) != self.player {
                return Err(OrderError::NotOwned);
            }
            if count == 0 || count > a.size || result.contains_key(&from) {
                return Err(OrderError::InvalidCount);
            }
            while !next.contains_key(&from) {
                let id = queue.pop_front().ok_or(OrderError::NoRoute)?;
                for &adj in self.land_neighbors(id) {
                    if !self.can_enter(adj) {
                        continue;
                    }
                    if let std::collections::hash_map::Entry::Vacant(slot) = next.entry(adj) {
                        slot.insert(id);
                        queue.push_back(adj);
                    }
                }
            }
            let mut steps = VecDeque::new();
            let mut at = from;
            while at != target {
                at = next[&at];
                steps.push_back(at);
            }
            result.insert(from, Route { steps, count });
        }
        Ok(result)
    }

    pub fn march(&mut self, units: &[(u32, u64)], target: u32) -> Result<(), OrderError> {
        let orders = self.plan(units, target)?;
        for (from, route) in orders {
            if let Some(army) = self.forces.stacks.get_mut(&from) {
                army.destination = route.steps.back().copied();
                if route.steps.is_empty() {
                    self.forces.routes.remove(&from);
                } else {
                    self.forces.routes.insert(from, route);
                }
            }
        }
        Ok(())
    }
}
