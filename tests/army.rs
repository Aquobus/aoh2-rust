use aoh2_rust::{
    campaign::{army::OrderError, Campaign},
    map::{GameMap, Province},
    politics::Politics,
};

fn line_map(count: u32) -> GameMap {
    GameMap {
        width: count as f32,
        height: 1.,
        provinces: (0..count)
            .map(|id| {
                let x = id as f32;
                Province {
                    id,
                    name: String::new(),
                    color: [0.; 3],
                    points: vec![[x, 0.], [x + 1., 0.], [x + 1., 1.], [x, 1.]],
                    parts: vec![],
                    holes: vec![],
                }
            })
            .collect(),
    }
}
fn line(count: u32, countries: usize) -> (Campaign, Politics) {
    let map = line_map(count);
    let world = Politics::generate(&map, countries, 42).unwrap();
    let mut game = Campaign::new(&map, &world, 42);
    assert!(game.start(0));
    (game, world)
}

#[test]
fn recruiting_conserves_people_and_charges_once() {
    let (mut game, world) = line(2, 2);
    let id = world.owner(0).unwrap().id;
    let before = game.nation(id).unwrap();
    let (money, pop, upkeep) = (before.treasury, before.population, before.upkeep());
    game.recruit(0).unwrap();
    let n = game.nation(id).unwrap();
    assert_eq!(
        (n.treasury, n.population, n.upkeep()),
        (money - 20, pop - 100, upkeep + 1)
    );
    let p = game.province(0).unwrap();
    assert_eq!(p.population, pop - 100);
    assert_eq!(p.origins.values().sum::<u64>(), p.population);
    assert_eq!(game.army(0).unwrap().size, 600);
    assert_eq!(game.recruit(1), Err(OrderError::NotOwned));
    assert_eq!(game.order(1, Some(0)), Err(OrderError::NotOwned));
    while game.nation(id).unwrap().treasury >= 20 {
        game.recruit(0).unwrap();
    }
    let size = game.army(0).unwrap().size;
    assert_eq!(game.recruit(0), Err(OrderError::NoFunds));
    assert_eq!(game.army(0).unwrap().size, size);
}

#[test]
fn cancel_or_invalid_destination_does_not_move_army() {
    let (mut game, _) = line(3, 1);
    game.recruit(0).unwrap();
    game.order(0, Some(1)).unwrap();
    assert_eq!(game.order(0, Some(2)), Err(OrderError::NotAdjacent));
    assert_eq!(game.army(0).unwrap().destination, Some(1));
    game.order(0, None).unwrap();
    let before = *game.army(0).unwrap();
    game.advance();
    assert_eq!(game.army(0), Some(&before));
}

#[test]
fn simultaneous_orders_move_once_then_merge() {
    let (mut game, _) = line(3, 1);
    for id in 0..3 {
        game.recruit(id).unwrap();
    }
    let a = *game.army(0).unwrap();
    let b = game.army(1).unwrap().size;
    let c = game.army(2).unwrap().size;
    game.order(0, Some(1)).unwrap();
    game.order(1, Some(2)).unwrap();
    game.advance();
    assert!(game.army(0).is_none());
    assert_eq!(game.army(1), Some(&a));
    assert_eq!(game.army(2).unwrap().size, b + c);
    assert!(game.battles().is_empty());
    assert_eq!(game.nation(0).unwrap().soldiers, a.size + b + c);
}

#[test]
fn battles_handle_draw_victory_and_empty_foreign_land() {
    for advantage in [0, 1] {
        let (mut game, world) = line(2, 2);
        let player = world.owner(0).unwrap().id;
        let other = world.owner(1).unwrap().id;
        if advantage > 0 {
            game.recruit(0).unwrap();
        }
        game.declare_war(other).unwrap();
        game.order(0, Some(1)).unwrap();
        game.advance();
        assert_eq!(game.battles()[0].losses, 500);
        assert_eq!(game.battles()[0].winner, (advantage > 0).then_some(player));
        assert_eq!(game.nation(other).unwrap().soldiers, 0);
        assert_eq!(game.army(1).map(|a| a.size), (advantage > 0).then_some(100));
        assert_eq!(game.recruit(1), Err(OrderError::NotOwned));
        game.advance();
        assert!(game.battles().is_empty());
    }
    let (mut game, world) = line(2, 2);
    game.declare_war(world.owner(1).unwrap().id).unwrap();
    game.order(0, Some(1)).unwrap();
    game.advance();
    // После ничьей обе провинции пусты.
    game.recruit(0).unwrap();
    game.order(0, Some(1)).unwrap();
    game.advance();
    assert_eq!(game.army(1).unwrap().country, world.owner(0).unwrap().id);
}

#[test]
fn smaller_force_loses_and_defender_keeps_identity() {
    let (mut game, world) = line(8, 2);
    let enemy = world
        .countries
        .iter()
        .find(|c| Some(c.id) != game.player())
        .unwrap();
    game.declare_war(enemy.id).unwrap();
    let target = enemy.capital;
    let defender = *game.army(target).unwrap();
    let mut from = (0..8)
        .find(|&id| {
            game.army(id).is_none()
                && world.owner(id).map(|c| c.id) == game.player()
                && !((id.min(target) + 1)..id.max(target)).any(|p| game.army(p).is_some())
        })
        .unwrap();
    game.recruit(from).unwrap();
    while from != target {
        let to = if from < target { from + 1 } else { from - 1 };
        game.order(from, Some(to)).unwrap();
        game.advance();
        from = to;
    }
    assert_eq!(game.battles()[0].winner, Some(enemy.id));
    assert_eq!(game.army(target).unwrap().id, defender.id);
    assert_eq!(game.army(target).unwrap().size, 400);
    assert_eq!(game.nation(enemy.id).unwrap().soldiers, 400);
}

#[test]
fn split_follows_route_without_taking_local_garrisons() {
    let (mut game, _) = line(4, 1);
    for id in 0..4 {
        game.recruit(id).unwrap();
    }
    let before: Vec<_> = (0..4).map(|i| game.army(i).unwrap().size).collect();
    game.march(&[(0, 37)], 3).unwrap();
    assert_eq!(game.army(0).unwrap().size, before[0]);
    for step in 1..=3 {
        assert_eq!(
            game.route(step - 1).unwrap().steps.len(),
            (4 - step) as usize
        );
        game.advance();
        assert_eq!(game.army(0).unwrap().size, before[0] - 37);
        for id in 1..4 {
            assert_eq!(
                game.army(id).unwrap().size,
                before[id as usize] + if id == step { 37 } else { 0 }
            );
        }
        assert_eq!(
            game.armies().map(|(_, a)| a.size).sum::<u64>(),
            game.nation(0).unwrap().soldiers
        );
    }
    assert!(game.route(3).is_none());
}

#[test]
fn group_orders_are_atomic_and_cancelable() {
    let (mut game, _) = line(5, 1);
    game.recruit(0).unwrap();
    game.recruit(4).unwrap();
    game.march(&[(0, 40), (4, 60)], 2).unwrap();
    assert_eq!(
        game.march(&[(0, 30), (4, 0)], 1),
        Err(OrderError::InvalidCount)
    );
    assert_eq!(game.army(0).unwrap().destination, Some(2));
    assert_eq!(game.march(&[(0, 40)], 99), Err(OrderError::NoRoute));
    game.advance();
    game.order(1, None).unwrap();
    let left = game.army(1).unwrap().size;
    let middle = game.army(2).map_or(0, |a| a.size);
    game.advance();
    assert_eq!(game.army(1).unwrap().size, left);
    assert_eq!(game.army(2).unwrap().size, middle + 60);
}

#[test]
fn defeated_detachment_does_not_move_the_defender() {
    let (mut game, _) = line(3, 3);
    for id in [1, 2] {
        game.declare_war(game.owner(id).unwrap()).unwrap();
    }
    game.march(&[(0, 50)], 2).unwrap();
    game.advance();
    assert_eq!(game.army(1).unwrap().size, 450);
    assert!(game.route(1).is_none());
    game.advance();
    assert_eq!(game.army(2).unwrap().size, 500);
}

#[test]
fn neutrality_blocks_destination_and_transit_even_for_group_orders() {
    use aoh2_rust::campaign::war::WarError;
    let (mut game, _) = line(3, 3);
    let home = game.owner(0).unwrap();
    let middle = game.owner(1).unwrap();
    let end = game.owner(2).unwrap();
    assert_eq!(game.declare_war(home), Err(WarError::InvalidCountry));
    assert_eq!(game.declare_war(usize::MAX), Err(WarError::InvalidCountry));
    assert_eq!(game.order(0, Some(1)), Err(OrderError::Neutral));
    assert_eq!(game.march(&[(0, 100)], 1), Err(OrderError::Neutral));
    game.declare_war(end).unwrap();
    assert_eq!(game.march(&[(0, 100)], 2), Err(OrderError::NoRoute));
    game.declare_war(middle).unwrap();
    assert_eq!(game.declare_war(middle), Err(WarError::AlreadyAtWar));
    game.march(&[(0, 100)], 2).unwrap();
    game.make_peace(middle, &Default::default()).unwrap();
    assert!(game.route(0).is_none());
    assert_eq!(game.army(0).unwrap().destination, None);
    assert!(game.war(end).is_some());
    game.advance();
    assert_eq!(game.army(0).unwrap().size, 500);
}

#[test]
fn occupation_requires_survivors_and_white_peace_returns_troops() {
    for size in [100, 500, 600] {
        let (mut game, _) = line(2, 2);
        let enemy = game.owner(1).unwrap();
        game.declare_war(enemy).unwrap();
        game.recruit(0).unwrap();
        game.march(&[(0, size)], 1).unwrap();
        game.advance();
        assert_eq!(game.occupied(1), size > 500);
        assert_eq!(game.owner(1), Some(enemy));
        game.make_peace(enemy, &Default::default()).unwrap();
        assert!(!game.occupied(1));
        assert_eq!(game.owner(1), Some(enemy));
        assert_eq!(game.army(0).unwrap().size, 600 - size.min(500));
        assert!(!game.can_enter(1));
    }
}

#[test]
fn annexation_transfers_stats_and_recruitment_only_after_signature() {
    use aoh2_rust::campaign::war::WarError;
    let (mut game, _) = line(2, 2);
    let home = game.owner(0).unwrap();
    let enemy = game.owner(1).unwrap();
    game.declare_war(enemy).unwrap();
    game.recruit(0).unwrap();
    game.order(0, Some(1)).unwrap();
    game.advance();
    assert_eq!(game.recruit(1), Err(OrderError::NotOwned));
    assert_eq!(
        game.make_peace(enemy, &[0, 1].into()),
        Err(WarError::InvalidClaim)
    );
    assert_eq!(game.owner(1), Some(enemy));
    assert!(game.occupied(1));
    let pop = game.provinces().map(|(_, p)| p.population).sum::<u64>();
    let economy = game.provinces().map(|(_, p)| p.economy).sum::<u64>();
    game.make_peace(enemy, &[1].into()).unwrap();
    assert_eq!(game.capital(enemy), None);
    assert_eq!(game.nation(enemy).unwrap().population, 0);
    assert_eq!(game.owner(1), Some(home));
    assert_eq!(game.nation(home).unwrap().population, pop);
    assert_eq!(game.nation(home).unwrap().economy, economy);
    assert_eq!(game.declare_war(enemy), Err(WarError::InvalidCountry));
    game.recruit(1).unwrap();
    game.advance();
    assert_eq!(
        game.nation(home).unwrap().population,
        game.provinces().map(|(_, p)| p.population).sum::<u64>()
    );
}

#[test]
fn partial_peace_relocates_capital_and_preserves_unclaimed_land() {
    let (mut game, world) = line(10, 2);
    let home = game.player().unwrap();
    let enemy = world.countries.iter().find(|c| c.id != home).unwrap();
    let start = game.capital(home).unwrap();
    game.recruit(start).unwrap();
    game.declare_war(enemy.id).unwrap();
    game.march(&[(start, 600)], enemy.capital).unwrap();
    for _ in 0..10 {
        game.advance();
    }
    assert!(game.occupied_count() > 1);
    let remaining = game
        .provinces()
        .filter(|(id, _)| game.owner(*id) == Some(enemy.id) && *id != enemy.capital)
        .max_by_key(|(id, p)| (p.population, std::cmp::Reverse(*id)))
        .unwrap()
        .0;
    game.make_peace(enemy.id, &[enemy.capital].into()).unwrap();
    assert_eq!(game.capital(enemy.id), Some(remaining));
    assert_eq!(game.owner(remaining), Some(enemy.id));
    assert_eq!(game.owner(enemy.capital), Some(home));
    assert_eq!(game.occupied_count(), 0);
}

#[test]
fn treaty_updates_border_style_without_moving_vertices() {
    use aoh2_rust::mesh;
    let (mut game, world) = line(2, 2);
    let map = line_map(2);
    let mut meshes = mesh::build_with_politics(&map, Some(&world));
    let vertices = |m: &mesh::MapMeshes| {
        m.borders
            .iter()
            .flat_map(|t| t.mesh.vertices.iter().map(|v| (v.position, v.color)))
            .collect::<Vec<_>>()
    };
    let before = vertices(&meshes);
    let enemy = game.owner(1).unwrap();
    game.declare_war(enemy).unwrap();
    game.recruit(0).unwrap();
    game.order(0, Some(1)).unwrap();
    game.advance();
    meshes.refresh_borders(&game);
    assert_eq!(before, vertices(&meshes));
    game.make_peace(enemy, &[1].into()).unwrap();
    meshes.refresh_borders(&game);
    let unified = Politics::generate(&map, 1, 42).unwrap();
    let reference = mesh::build_with_politics(&map, Some(&unified));
    assert_ne!(before, vertices(&meshes));
    assert_eq!(vertices(&meshes), vertices(&reference));
}
