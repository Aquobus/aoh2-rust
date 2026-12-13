use aoh2_rust::{
    gen,
    map::{GameMap, Province},
    mesh,
    politics::Politics,
};
use std::collections::HashSet;

#[test]
fn shared_edges_exclude_corner_contacts() {
    let square = |id, x: f32, y: f32| Province {
        holes: vec![],
        parts: vec![],
        id,
        name: String::new(),
        color: [0.; 3],
        points: vec![[x, y], [x + 1., y], [x + 1., y + 1.], [x, y + 1.]],
    };
    let map = GameMap {
        width: 2.,
        height: 2.,
        provinces: vec![square(90, 0., 0.), square(7, 1., 0.), square(21, 1., 1.)],
    };
    let one = Politics::generate(&map, 1, 1).unwrap();
    assert_eq!(one.neighbors(90), &[7]);
    assert_eq!(one.neighbors(7), &[21, 90]);
    assert!(one.internal(90, 1));
    assert!(!one.internal(90, 0));
    let many = Politics::generate(&map, 50, 1).unwrap();
    assert_eq!(many.countries.len(), 3);
    assert!(!many.internal(90, 1));
    let colors = |world| {
        mesh::build_with_politics(&map, Some(world))
            .fills
            .into_iter()
            .flat_map(|t| t.mesh.vertices)
            .map(|v| v.color)
            .collect::<HashSet<_>>()
    };
    assert_eq!(colors(&one).len(), 1);
    assert_eq!(colors(&many).len(), 3);
}

#[test]
fn political_world_is_connected_and_repeatable() {
    let map = gen::generate(2000, 42);
    let world = Politics::generate(&map, 50, 42).unwrap();
    assert_eq!(world.countries.len(), 50);
    assert!(world == Politics::generate(&map, 50, 42).unwrap());
    let mut reached = HashSet::new();
    for c in &world.countries {
        assert_eq!(world.owner(c.capital), Some(c));
        let mut stack = vec![c.capital];
        while let Some(p) = stack.pop() {
            if !reached.insert(p) {
                continue;
            }
            for &q in world.neighbors(p) {
                assert!(world.neighbors(q).contains(&p));
                if world.owner(q) == Some(c) {
                    stack.push(q)
                }
            }
        }
    }
    assert_eq!(reached.len(), map.provinces.len());
    let mut missing = 0;
    for p in &map.provinces {
        let interior = p
            .points
            .iter()
            .zip(p.points.iter().cycle().skip(1))
            .filter(|(a, b)| {
                !(a[0] == b[0] && (a[0] == 0. || a[0] == map.width)
                    || a[1] == b[1] && (a[1] == 0. || a[1] == map.height))
            })
            .count();
        missing += interior.saturating_sub(world.neighbors(p.id).len());
    }
    assert_eq!(missing, 0);
}
