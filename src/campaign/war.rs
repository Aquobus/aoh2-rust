//! Войны игрока. Владение провинцией меняется только при подписании мира.
use super::Campaign;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq)]
pub struct War {
    pub started: u32,
    pub occupied: BTreeSet<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum WarError {
    InvalidCountry,
    AlreadyAtWar,
    NotAtWar,
    InvalidClaim,
}

impl Campaign {
    pub fn owner(&self, id: u32) -> Option<usize> {
        self.province(id).map(|p| p.owner)
    }
    pub fn capital(&self, country: usize) -> Option<u32> {
        self.nation(country)?.capital
    }
    pub fn occupied_count(&self) -> usize {
        self.wars.values().map(|w| w.occupied.len()).sum()
    }
    pub fn war(&self, country: usize) -> Option<&War> {
        self.wars.get(&country)
    }
    pub fn occupied(&self, id: u32) -> bool {
        self.owner(id)
            .and_then(|owner| self.war(owner))
            .is_some_and(|w| w.occupied.contains(&id))
    }
    pub fn can_enter(&self, id: u32) -> bool {
        self.owner(id)
            .is_some_and(|c| Some(c) == self.player || self.wars.contains_key(&c))
    }
    pub fn declare_war(&mut self, country: usize) -> Result<(), WarError> {
        if self.player.is_none() || self.player == Some(country) || self.capital(country).is_none()
        {
            return Err(WarError::InvalidCountry);
        }
        if self.wars.contains_key(&country) {
            return Err(WarError::AlreadyAtWar);
        }
        self.wars.insert(
            country,
            War {
                started: self.turn(),
                occupied: BTreeSet::new(),
            },
        );
        Ok(())
    }
    pub(super) fn occupy(&mut self) {
        for (&id, army) in &self.forces.stacks {
            if Some(army.country) == self.player {
                if let Some(war) = self.wars.get_mut(&self.provinces[&id].owner) {
                    war.occupied.insert(id);
                }
            }
        }
    }
    pub fn make_peace(&mut self, enemy: usize, claims: &BTreeSet<u32>) -> Result<(), WarError> {
        let war = self.war(enemy).ok_or(WarError::NotAtWar)?;
        if !claims.is_subset(&war.occupied) {
            return Err(WarError::InvalidClaim);
        }
        let player = self.player.ok_or(WarError::InvalidCountry)?;
        let home = self.capital(player).ok_or(WarError::InvalidCountry)?;
        // Все условия проверены до изменения данных.
        for &id in claims {
            if let Some(p) = self.provinces.get_mut(&id) {
                p.owner = player;
                let old = &mut self.nations[enemy];
                old.population -= p.population;
                old.economy -= p.economy;
                old.districts -= 1;
                let new = &mut self.nations[player];
                new.population += p.population;
                new.economy += p.economy;
                new.districts += 1;
            }
        }
        if self.capital(enemy).is_some_and(|id| claims.contains(&id)) {
            self.nations[enemy].capital = self
                .ids
                .iter()
                .copied()
                .filter(|&id| self.owner(id) == Some(enemy))
                .max_by_key(|id| (self.provinces[id].population, std::cmp::Reverse(*id)));
        }
        self.wars.remove(&enemy);
        self.forces
            .withdraw(player, home, |id| self.provinces[&id].owner == enemy);
        Ok(())
    }
}
