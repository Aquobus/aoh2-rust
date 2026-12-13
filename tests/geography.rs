use aoh2_rust::{
    gen,
    geography::{Connection, Terrain},
    lod::{self, Detail, Layer},
    map::GameMap,
    politics::Politics,
    topology::Topology,
    view,
};
use std::collections::HashSet;

fn world(n: usize, seed: u64) -> (GameMap, Politics) {
    let mut m = gen::generate(n, seed);
    let topology = Topology::build(&m).unwrap();
    let w = Politics::procedural(&mut m, topology, 50, seed).unwrap();
    (m, w)
}

#[test]
fn generation_is_repeatable_and_keeps_countries_on_land() {
    let (a, w) = world(2000, 42);
    let (b, v) = world(2000, 42);
    assert!(w == v);
    assert_eq!(ron::to_string(&a).unwrap(), ron::to_string(&b).unwrap());
    assert_eq!(w.countries.len(), 50);
    let g = &w.geography;
    assert!(g.wraps() && g.continents > 1 && g.islands > 1 && g.lakes > 0);
    for c in &w.countries {
        assert_eq!(w.owner(c.capital), Some(c));
        assert!(g.terrain(c.capital).land());
    }
    let mut coast_edges = 0;
    for p in &a.provinces {
        let kind = g.terrain(p.id);
        assert_eq!(kind.land(), w.owner(p.id).is_some());
        for &q in w.neighbors(p.id) {
            assert!(w.neighbors(q).contains(&p.id));
            let other = g.terrain(q);
            match g.connection(p.id, q) {
                Connection::Land => assert!(kind.land() && other.land()),
                Connection::Coast => {
                    coast_edges += 1;
                    assert_ne!(kind.land(), other.land());
                }
                Connection::Marine => assert!([kind, other]
                    .iter()
                    .all(|t| matches!(t, Terrain::Ocean | Terrain::Sea))),
                Connection::InlandWater => {
                    assert_eq!((kind, other), (Terrain::Lake, Terrain::Lake))
                }
            }
        }
    }
    assert!(coast_edges > 0);
    let mut reached = HashSet::new();
    let mut stack = vec![
        a.provinces
            .iter()
            .find(|p| g.terrain(p.id) == Terrain::Ocean)
            .unwrap()
            .id,
    ];
    while let Some(id) = stack.pop() {
        if reached.insert(id) {
            stack.extend(w.connections(id, Connection::Marine))
        }
    }
    for p in &a.provinces {
        assert_eq!(
            reached.contains(&p.id),
            matches!(g.terrain(p.id), Terrain::Sea | Terrain::Ocean)
        );
    }
}

#[test]
fn wrapped_camera_and_sea_routes_agree_at_the_meridian() {
    let (m, w) = world(2000, 42);
    let idx = m.index();
    for row in 0..1024 {
        let y = (row as f32 + 0.5) * m.height / 1024.;
        let left = idx
            .province_at(&m, view::wrap_x(m.width, m.width), y)
            .unwrap();
        let right = idx
            .province_at(&m, view::wrap_x(-0.001, m.width), y)
            .unwrap();
        assert!(w.connections(left, Connection::Marine).any(|p| p == right));
    }
    assert_eq!(view::visible_copies(0., m.width, m.width), 0..1);
    assert_eq!(view::visible_copies(-10., 10., m.width), -1..1);
    assert_eq!(view::visible_copies(-m.width, m.width * 2., m.width), -1..2);
    for x in [-12., 0., 42., m.width + 7.] {
        assert_eq!(
            view::wrap_x(x, m.width),
            view::wrap_x(x + 3. * m.width, m.width)
        );
    }
}

#[test]
fn shores_have_no_holes_during_zoom() {
    for seed in [7, 42, 99] {
        let (mut m, w) = world(512, seed);
        let [region, local] = lod::refine(&mut m, &w, seed);
        for (data, scale) in [(m, 0.3), (region, 0.875), (local, 3.5)] {
            let layer = Layer::new(data, Some(&w), Detail::at(scale));
            let mut rng = gen::Rng::new(seed);
            for _ in 0..1000 {
                let x = rng.next_f32() * layer.map.width;
                let y = rng.next_f32() * layer.map.height;
                assert!(
                    layer.pick(x, y, scale).is_some(),
                    "{seed}: {x},{y} zoom {scale}"
                );
            }
        }
    }
}

#[test]
fn shelf_and_open_ocean_use_one_fill_at_every_lod() {
    let (mut map, world) = world(512, 42);
    let [region, local] = lod::refine(&mut map, &world, 42);
    let mut colors = HashSet::new();
    for (mut data, detail) in [
        (map, Detail::Overview),
        (region, Detail::Region),
        (local, Detail::Local),
    ] {
        // Keep the original adjacency graph and select water by ID before
        // triangulation: nearly collinear coastal triangles can round onto land.
        data.provinces
            .retain(|p| matches!(world.geography.terrain(p.id), Terrain::Sea | Terrain::Ocean));
        for kind in [Terrain::Sea, Terrain::Ocean] {
            assert!(data
                .provinces
                .iter()
                .any(|p| world.geography.terrain(p.id) == kind));
        }
        let layer = Layer::new(data, Some(&world), detail);
        assert!(!layer.meshes.fills.is_empty());
        for tile in &layer.meshes.fills {
            colors.extend(tile.mesh.vertices.iter().map(|v| v.color));
        }
        assert_eq!(colors.len(), 1, "{detail:?}");
    }
}
