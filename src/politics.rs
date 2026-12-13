use crate::{
    gen::Rng,
    geography::{Connection, Geography, Terrain},
    map::GameMap,
    topology::Topology,
};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, PartialEq)]
pub struct Country {
    pub id: usize,
    pub name: String,
    pub capital: u32,
    pub color: [f32; 3],
}

#[derive(Debug, PartialEq)]
pub struct Politics {
    pub countries: Vec<Country>,
    owners: HashMap<u32, usize>,
    pub topology: Topology,
    pub geography: Geography,
}

impl Politics {
    pub fn owner(&self, id: u32) -> Option<&Country> {
        self.countries.get(*self.owners.get(&id)?)
    }
    pub fn neighbors(&self, id: u32) -> &[u32] {
        self.topology.neighbors(id)
    }
    pub fn connections(&self, id: u32, kind: Connection) -> impl Iterator<Item = u32> + '_ {
        self.neighbors(id)
            .iter()
            .copied()
            .filter(move |&n| self.geography.connection(id, n) == kind)
    }
    pub fn opposite(&self, id: u32, edge: usize) -> Option<(u32, usize)> {
        self.topology.opposite(id, edge)
    }
    pub fn internal(&self, id: u32, edge: usize) -> bool {
        self.opposite(id, edge).is_some_and(|(other, _)| {
            self.owners
                .get(&id)
                .is_some_and(|owner| self.owners.get(&other) == Some(owner))
        })
    }
    pub fn generate(map: &GameMap, count: usize, seed: u64) -> Result<Self, &'static str> {
        Self::from_topology(Topology::build(map)?, count, seed)
    }
    pub fn from_topology(
        topology: Topology,
        count: usize,
        seed: u64,
    ) -> Result<Self, &'static str> {
        Self::distribute(topology, Geography::default(), count, seed)
    }
    pub fn procedural(
        map: &mut GameMap,
        mut topology: Topology,
        count: usize,
        seed: u64,
    ) -> Result<Self, &'static str> {
        if map.provinces.iter().any(|p| p.complex()) {
            return Self::from_topology(topology, count, seed);
        }
        let geography = Geography::generate(map, &mut topology, seed);
        if geography.wraps() {
            crate::geography::coastlines(map, &topology, &geography, seed)?;
            topology = Topology::build(map)?;
            topology.join_meridian();
        }
        Self::distribute(topology, geography, count, seed)
    }
    fn distribute(
        topology: Topology,
        geography: Geography,
        count: usize,
        seed: u64,
    ) -> Result<Self, &'static str> {
        let mut world = Self {
            geography,
            countries: vec![],
            owners: HashMap::new(),
            topology,
        };
        let mut ids: Vec<_> = world
            .topology
            .province_ids()
            .filter(|&id| world.geography.terrain(id).land())
            .collect();
        ids.sort_unstable();
        if ids.is_empty() || count == 0 {
            return Err("Нет провинций или государств");
        }
        let mut rng = Rng::new(seed);
        let mainland: Vec<_> = ids
            .iter()
            .copied()
            .filter(|&id| world.geography.terrain(id) == Terrain::Mainland)
            .collect();
        let candidates = if mainland.len() >= count {
            &mainland
        } else {
            &ids
        };
        let mut capital = *rng.pick(candidates);
        let mut distances: HashMap<_, _> = ids.iter().map(|&id| (id, usize::MAX)).collect();
        // Каждая следующая столица максимально удалена от уже выбранных.
        // BFS меняет владельца только при сокращении пути до столицы.
        for id in 0..count.min(ids.len()) {
            world.countries.push(country(id, capital));
            let mut queue = VecDeque::from([capital]);
            distances.insert(capital, 0);
            while let Some(p) = queue.pop_front() {
                world.owners.insert(p, id);
                let d = distances[&p] + 1;
                for next in world.connections(p, Connection::Land) {
                    if distances[&next] > d {
                        distances.insert(next, d);
                        queue.push_back(next);
                    }
                }
            }
            capital = *candidates
                .iter()
                .max_by_key(|p| distances[p])
                .ok_or("Пустая карта")?;
        }
        if world.geography.wraps() && world.owners.len() != ids.len() {
            world.assign_islands(&ids);
        }
        if world.owners.len() != ids.len() {
            return Err("Изолированных областей больше, чем государств");
        }
        Ok(world)
    }

    // Multi-source 0-1 BFS. Land traversal is free, marine edges cost one.
    // The first wave reaching an island claims it without owning any sea cell.
    fn assign_islands(&mut self, ids: &[u32]) {
        let mut frontier: VecDeque<_> = ids
            .iter()
            .filter_map(|&id| self.owners.get(&id).map(|&country| (id, country)))
            .collect();
        let mut seen = std::collections::HashSet::new();
        while let Some((id, country)) = frontier.pop_front() {
            if !seen.insert(id) {
                continue;
            }
            if self.geography.terrain(id).land() {
                self.owners.entry(id).or_insert(country);
            }
            for &n in self.neighbors(id) {
                if seen.contains(&n)
                    || self.owners.contains_key(&n)
                    || self.geography.terrain(n) == Terrain::Lake
                {
                    continue;
                }
                if self.geography.connection(id, n) == Connection::Land {
                    frontier.push_front((n, country))
                } else {
                    frontier.push_back((n, country))
                }
            }
        }
    }
}

fn country(id: usize, capital: u32) -> Country {
    let roots = [
        "Аль", "Вель", "Кор", "Дал", "Эр", "Фар", "Гал", "Лор", "Мир", "Нор",
    ];
    let endings = ["ания", "ория", "вия", "енсия", "истан"];
    let mut name = format!("{}{}", roots[id % 10], endings[id / 10 % 5]);
    if id >= 50 {
        name.push_str(&format!(" {}", id / 50 + 1));
    }
    let hue = (id as f32 * 0.618034).fract() * 6.;
    let channel = |offset: f32| {
        let k = (hue + offset) % 6.;
        0.32 + 0.07 * (id % 3) as f32 + 0.43 * ((k - 3.).abs() - 1.).clamp(0., 1.)
    };
    Country {
        id,
        name,
        capital,
        color: [channel(0.), channel(4.), channel(2.)],
    }
}
