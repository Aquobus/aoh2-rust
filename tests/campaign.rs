use aoh2_rust::{
    campaign::{Campaign, Item},
    gen,
    map::GameMap,
    politics::Politics,
    topology::Topology,
};

fn fixture() -> (GameMap, Politics, Campaign) {
    let mut map = gen::generate(400, 42);
    let topology = Topology::build(&map).unwrap();
    let world = Politics::procedural(&mut map, topology, 8, 42).unwrap();
    let game = Campaign::new(&map, &world, 42);
    (map, world, game)
}

#[test]
fn only_owned_land_starts_a_party_once() {
    let (map, world, mut game) = fixture();
    assert!(!game.advance());
    assert!(!game.start(u32::MAX));
    let water = map
        .provinces
        .iter()
        .find(|p| world.owner(p.id).is_none())
        .unwrap();
    assert!(game.province(water.id).is_none());
    assert!(!game.start(water.id));
    assert_eq!(game.date(), (1440, 1));
    for c in &world.countries {
        let mut party = Campaign::new(&map, &world, 42);
        assert!(party.start(c.capital));
        assert!(!party.start(world.countries[0].capital));
        assert_eq!(party.player(), Some(c.id));
    }
}

#[test]
fn twelve_turns_pay_forecast_and_keep_totals_in_sync() {
    let (map, world, mut game) = fixture();
    assert!(game.start(world.countries[0].capital));
    for _ in 0..12 {
        let balances: Vec<_> = world
            .countries
            .iter()
            .map(|c| {
                let n = game.nation(c.id).unwrap();
                let districts = map
                    .provinces
                    .iter()
                    .filter(|p| world.owner(p.id) == Some(c))
                    .count() as u64;
                let tech = (n.science / (1000 * districts)).min(50);
                let gross = n.population / 1000 + n.economy * (100 + tech) / 10000;
                n.treasury + gross
                    - gross / 5
                    - gross / 10
                    - gross / 20
                    - 4 * districts
                    - n.population / 10000
                    - n.debt / 200
                    - 5 // содержание стартового гарнизона из 500 человек
            })
            .collect();
        assert!(game.advance());
        for c in &world.countries {
            let n = game.nation(c.id).unwrap();
            assert_eq!(balances[c.id], n.treasury);
            let mut pop = 0;
            let mut economy = 0;
            for p in &map.provinces {
                if world.owner(p.id) == Some(c) {
                    let stats = game.province(p.id).unwrap();
                    pop += stats.population;
                    economy += stats.economy;
                }
            }
            assert_eq!((pop, economy), (n.population, n.economy));
        }
    }
    assert_eq!(game.turn(), 13);
    assert_eq!(game.date(), (1441, 1));
}

#[test]
fn investment_trades_cash_for_growth_only_for_player() {
    let (map, world, mut high) = fixture();
    let mut low = Campaign::new(&map, &world, 42);
    let cap = world.countries[0].capital;
    for game in [&mut high, &mut low] {
        assert!(game.start(cap));
        game.cycle_investment();
    }
    low.cycle_investment();
    let before = low.nation(0).unwrap().economy;
    let population = low.province(cap).unwrap().population;
    high.advance();
    low.advance();
    assert_eq!(low.nation(0).unwrap().economy, before);
    assert_eq!(
        low.province(cap).unwrap().population,
        (population + low.province(cap).unwrap().births)
            .checked_add_signed(low.province(cap).unwrap().migration)
            .unwrap()
    );
    assert!(high.nation(0).unwrap().economy > before);
    assert!(high.nation(0).unwrap().treasury < low.nation(0).unwrap().treasury);
    assert_eq!(low.nation(1), high.nation(1));
}

#[test]
fn replay_is_independent_of_province_order() {
    let (mut map, world, mut a) = fixture();
    map.provinces.reverse();
    let mut b = Campaign::new(&map, &world, 42);
    for game in [&mut a, &mut b] {
        assert!(game.start(world.countries[2].capital));
        for turn in 0..120 {
            if turn % 7 == 0 {
                game.cycle_investment();
            }
            game.advance();
        }
    }
    assert_eq!(a, b);
}

#[test]
fn migration_preserves_people_and_country_of_origin() {
    let (map, world, mut game) = fixture();
    game.start(world.countries[0].capital);
    let mut total: u64 = world
        .countries
        .iter()
        .map(|c| game.nation(c.id).unwrap().population)
        .sum();
    let mut mixed = false;
    for _ in 0..24 {
        game.advance();
        let mut balance = 0;
        let mut actual = 0;
        for p in &map.provinces {
            let Some(stats) = game.province(p.id) else {
                continue;
            };
            total += stats.births;
            actual += stats.population;
            balance += stats.migration;
            assert_eq!(stats.origins.values().sum::<u64>(), stats.population);
            mixed |= stats.origins.len() > 1;
        }
        assert_eq!(total, actual);
        assert_eq!(balance, 0);
    }
    assert!(mixed);
}

#[test]
fn deficit_borrows_then_surplus_repays_before_saving() {
    let (_, world, mut game) = fixture();
    assert!(!game.set_percent(Item::Tax, 10));
    game.start(world.countries[0].capital);
    assert!(!game.set_percent(Item::Goods, 101));
    for item in [Item::Goods, Item::Investment, Item::Research] {
        assert!(game.set_percent(item, 100));
    }
    game.advance();
    let n = game.nation(0).unwrap();
    assert!(n.debt > 0 && n.treasury == 0 && n.interest() > 0);
    for item in [Item::Goods, Item::Investment, Item::Research] {
        game.set_percent(item, 0);
    }
    for _ in 0..6 {
        let n = game.nation(0).unwrap();
        let expected = n.treasury as i64 - n.debt as i64 + n.net();
        game.advance();
        let n = game.nation(0).unwrap();
        assert_eq!(n.treasury as i64 - n.debt as i64, expected);
        assert!(n.treasury == 0 || n.debt == 0);
    }
    assert!(game.nation(0).unwrap().treasury > 0);
}

#[test]
fn policy_changes_living_conditions_and_technology() {
    let (map, world, mut high) = fixture();
    let mut low = Campaign::new(&map, &world, 42);
    let cap = world.countries[0].capital;
    for game in [&mut high, &mut low] {
        game.start(cap);
    }
    low.set_percent(Item::Investment, 0);
    high.set_percent(Item::Investment, 60);
    low.set_percent(Item::Tax, 100);
    low.set_percent(Item::Research, 0);
    low.set_percent(Item::Goods, 0);
    high.set_percent(Item::Tax, 30);
    high.set_percent(Item::Research, 37);
    high.set_percent(Item::Goods, 21);
    for _ in 0..60 {
        low.advance();
        high.advance();
    }
    let a = high.province(cap).unwrap();
    let b = low.province(cap).unwrap();
    assert!(a.happiness > b.happiness && a.stability > b.stability);
    assert!(a.development > b.development);
    assert!(high.nation(0).unwrap().tech() > low.nation(0).unwrap().tech());
}
