use aoh2_rust::{gen, politics::Politics};

#[test]
fn dense_map_has_no_orphan_interior_edges() {
    let map = gen::generate(20000, 42);
    let world = Politics::generate(&map, 50, 42).unwrap();
    for p in &map.provinces {
        for (i, &a) in p.points.iter().enumerate() {
            let b = p.points[(i + 1) % p.points.len()];
            if a[0] == b[0] && (a[0] == 0. || a[0] == map.width)
                || a[1] == b[1] && (a[1] == 0. || a[1] == map.height)
            {
                continue;
            }
            let pair = world
                .opposite(p.id, i)
                .unwrap_or_else(|| panic!("unpaired {} {a:?} {b:?}", p.id));
            assert_eq!(world.opposite(pair.0, pair.1), Some((p.id, i)));
        }
    }
}

use aoh2_rust::{
    lod::{self, Detail, Layer},
    map::point_in_polygon,
};

#[test]
fn shared_samples_and_picking_follow_visible_detail() {
    let mut map = gen::generate(300, 42);
    let world = Politics::generate(&map, 20, 42).unwrap();
    let [region, local] = lod::refine(&mut map, &world, 42);
    for (r, l) in region.provinces.iter().zip(&local.provinces) {
        assert!(r.points.iter().eq(l.points.iter().step_by(3)));
    }
    let mut previous = 0;
    for (scale, level) in [(0.3, map), (1.2, region), (5., local)] {
        let detail = Detail::at(scale);
        let n = detail.segments();
        let layer = Layer::new(level, Some(&world), detail);
        let tris: usize = layer
            .meshes
            .fills
            .iter()
            .chain(&layer.meshes.borders)
            .map(|tile| {
                assert!(tile
                    .mesh
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < tile.mesh.vertices.len()));
                tile.mesh.indices.len() / 3
            })
            .sum();
        for tile in &layer.meshes.fills {
            let [x, y, xx, yy] = tile.bounds;
            assert!(tile
                .mesh
                .vertices
                .iter()
                .all(|v| (x..=xx).contains(&v.position.x) && (y..=yy).contains(&v.position.y)));
        }
        assert!(tris > previous);
        previous = tris;
        for p in &layer.map.provinces {
            for i in 0..p.points.len() / n {
                if let Some((id, j)) = world.opposite(p.id, i) {
                    let q = layer.map.find(id).unwrap();
                    for k in 0..=n {
                        assert_eq!(
                            p.points[(i * n + k) % p.points.len()],
                            q.points[(j * n + n - k) % q.points.len()]
                        );
                    }
                }
            }
        }
        let mut rng = gen::Rng::new(212);
        for _ in 0..500 {
            let x = rng.next_f32() * layer.map.width;
            let y = rng.next_f32() * layer.map.height;
            let hits: Vec<_> = layer
                .map
                .provinces
                .iter()
                .filter(|p| point_in_polygon(x, y, &p.points))
                .collect();
            assert_eq!(hits.len(), 1);
            assert_eq!(layer.index.province_at(&layer.map, x, y), Some(hits[0].id));
        }
    }
}

#[test]
fn legacy_rounding_and_mixed_winding_share_a_single_curve() {
    use aoh2_rust::map::{GameMap, Province};
    let square = |id, x: f32| Province {
        holes: vec![],
        parts: vec![],
        id,
        name: String::new(),
        color: [0.; 3],
        points: vec![[x, 0.], [x + 10., 0.], [x + 10., 10.], [x, 10.]],
    };
    let mut right = square(7, 10.0001);
    right.points.reverse();
    let mut map = GameMap {
        width: 20.0001,
        height: 10.,
        provinces: vec![square(90, 0.), right],
    };
    let world = Politics::generate(&map, 2, 1).unwrap();
    let [_, local] = lod::refine(&mut map, &world, 42);
    for k in 0..=6 {
        assert_eq!(
            local.provinces[0].points[6 + k],
            local.provinces[1].points[(18 + k) % 24]
        );
    }
}

#[test]
fn moving_edges_agree_with_picking_and_fill_in_both_directions() {
    let mut map = gen::generate(256, 42);
    let world = Politics::generate(&map, 12, 42).unwrap();
    let [region, local] = lod::refine(&mut map, &world, 42);
    let mut previous = map;
    for (fine, threshold, stride) in [(region, 0.7, 2), (local, 2.8, 3)] {
        let layer = Layer::new(fine, Some(&world), Detail::at(threshold));
        let mut moved = 0;
        for (coarse, p) in previous.provinces.iter().zip(&layer.map.provinces) {
            for (i, &to) in p.points.iter().enumerate() {
                let a = coarse.points[i / stride];
                let b = coarse.points[(i / stride + 1) % coarse.points.len()];
                let t = (i % stride) as f32 / stride as f32;
                for (j, &target) in to.iter().enumerate() {
                    let from = a[j] + (b[j] - a[j]) * t;
                    let halfway = (from + target) * 0.5;
                    if (target - from).abs() > 0.1 {
                        moved += 1
                    }
                    for (zoom, expected) in [
                        (1., from),
                        (1.25, halfway),
                        (1.5, target),
                        (1.25, halfway),
                        (1., from),
                    ] {
                        assert!(
                            (lod::contour_point(&p.points, i, threshold * zoom)[j] - expected)
                                .abs()
                                < 0.001
                        );
                    }
                }
            }
        }
        assert!(moved > 0);
        for zoom in [1., 1.1, 1.25, 1.4, 1.5] {
            let scale = threshold * zoom;
            let t = Detail::blend(scale);
            for tile in &layer.meshes.fills {
                for tri in tile.mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| {
                        let v = tile.mesh.vertices[i as usize];
                        v.uv * (1. - t) + v.position.truncate() * t
                    });
                    assert!((b - a).perp_dot(c - a) >= -0.01, "inverted fill at {scale}");
                    let probe = (a + b + c) / 3.;
                    let id = layer.pick(probe.x, probe.y, scale).unwrap();
                    let color = world.owner(id).unwrap().color.map(|c| (c * 255.) as u8);
                    assert_eq!(color, tile.mesh.vertices[tri[0] as usize].color[..3]);
                }
            }
        }
        previous = layer.map;
    }
}
