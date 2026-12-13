use aoh2_rust::{
    lod::{self, Detail, Layer},
    map::{GameMap, Part, Province, Ring},
    mesh,
    politics::Politics,
    topology::Topology,
};

fn rect(a: f32, b: f32, x: f32, y: f32) -> Ring {
    vec![[a, b], [x, b], [x, y], [a, y]]
}
fn province(id: u32, points: Ring) -> Province {
    Province {
        id,
        points,
        ..Default::default()
    }
}
fn map(provinces: Vec<Province>) -> GameMap {
    GameMap {
        width: 512.,
        height: 256.,
        provinces,
    }
}
fn islands() -> GameMap {
    let mut mainland = province(91, rect(0., 0., 100., 100.));
    mainland.holes.push(rect(25., 25., 75., 75.));
    mainland.parts.push(Part {
        points: rect(300., 0., 350., 50.),
        holes: vec![rect(310., 10., 320., 20.)],
    });
    map(vec![
        mainland,
        province(4, rect(25., 25., 75., 75.)),
        province(12, rect(350., 0., 400., 50.)),
    ])
}
fn area(m: &macroquad::models::Mesh) -> f32 {
    m.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.map(|i| m.vertices[i as usize].position.truncate());
            (b - a).perp_dot(c - a).abs() * 0.5
        })
        .sum()
}
#[test]
fn enclaves_and_islands_roundtrip_render_and_pick_at_every_zoom() {
    let data = ron::to_string(&islands()).unwrap();
    let mut m: GameMap = ron::from_str(&data).unwrap();
    let w = Politics::generate(&m, 3, 7).unwrap();
    assert_eq!(w.neighbors(91), &[4, 12]);
    assert_eq!(w.neighbors(4), &[91]);
    assert_eq!(w.topology.edges().len(), 19);
    assert_eq!(w.topology.vertex_count(), 18);
    let [region, local] = lod::refine(&mut m, &w, 42);
    for (m, scale) in [(m, 0.3), (region, 0.875), (local, 3.5)] {
        let layer = Layer::new(m, Some(&w), Detail::at(scale));
        for (x, y, expected) in [
            (50., 50., Some(4)),
            (20., 50., Some(91)),
            (325., 25., Some(91)),
            (315., 15., None),
            (360., 15., Some(12)),
            (200., 25., None),
        ] {
            assert_eq!(layer.pick(x, y, scale), expected);
        }
        let p = layer.map.find(91).unwrap();
        let [x, y] = p.label_point();
        assert_eq!(layer.pick(x, y, scale), Some(91));
        let highlight = mesh::highlight_mesh(p, [255; 4]).unwrap();
        assert!((area(&highlight) - 9900.).abs() < 0.1);
        let total: f32 = layer.meshes.fills.iter().map(|t| area(&t.mesh)).sum();
        assert!((total - 14900.).abs() < 0.1);
    }
}
#[test]
fn edit_shared_corner_updates_all_incident_faces_or_none() {
    let mut m = map(vec![
        province(7, rect(0., 0., 50., 50.)),
        province(19, rect(50., 0., 100., 50.)),
        province(3, rect(0., 50., 50., 100.)),
        province(89, rect(50., 50., 100., 100.)),
    ]);
    let mut topo = Topology::build(&m).unwrap();
    assert_eq!(topo.vertex_count(), 9);
    assert_eq!(topo.edges().len(), 12);
    assert_eq!(topo.neighbors(7), &[3, 19]);
    let (v, e) = topo.side(7, 2).unwrap();
    assert_eq!(v, topo.side(89, 0).unwrap().0);
    assert_eq!(e, topo.side(3, 0).unwrap().1);
    let ids = topo.move_vertex(&mut m, v, [55., 57.]).unwrap();
    assert_eq!(ids.len(), 4);
    assert!(m.provinces.iter().all(|p| p.points.contains(&[55., 57.])));
    assert_eq!(topo, Topology::build(&m).unwrap());
    let saved = ron::to_string(&m).unwrap();
    for invalid in [[0., 0.], [102., 65.], [f32::NAN, 0.], [-1., 5.]] {
        assert!(topo.move_vertex(&mut m, v, invalid).is_err());
        assert_eq!(topo.point(v), Some([55., 57.]));
        assert_eq!(ron::to_string(&m).unwrap(), saved);
    }
}
#[test]
fn invalid_topology_is_rejected() {
    let mut bad = province(1, rect(0., 0., 30., 30.));
    bad.holes.push(rect(40., 40., 45., 45.));
    for provinces in [
        vec![bad],
        vec![province(
            1,
            vec![[0., 0.], [50., 40.], [0., 40.], [40., 0.]],
        )],
        vec![
            province(1, rect(0., 0., 50., 50.)),
            province(2, rect(5., 5., 20., 20.)),
        ],
        vec![
            province(1, rect(0., 0., 50., 50.)),
            province(2, rect(50., 0., 80., 25.)),
        ],
        vec![
            province(1, rect(0., 0., 50., 50.)),
            province(2, rect(30., 35., 80., 70.)),
        ],
        vec![
            province(1, rect(0., 0., 10., 10.)),
            province(2, rect(10., 0., 20., 10.)),
            province(3, rect(10., 0., 30., 10.)),
        ],
    ] {
        assert!(Topology::build(&map(provinces)).is_err())
    }
}

#[test]
fn old_ron_needs_no_migration() {
    let m:GameMap=ron::from_str(r#"(width:20.0,height:20.0,provinces:[(id:5,name:"Old",color:(0.1,0.2,0.3),points:[(0.,0.),(10.,0.),(10.,10.)])])"#).unwrap();
    assert!(!m.provinces[0].complex());
    assert_eq!(Topology::build(&m).unwrap().edges().len(), 3);
}

#[test]
fn polygon_with_all_vertices_on_an_outer_boundary_is_not_an_enclave() {
    let outer = province(
        10,
        vec![
            [0., 40.],
            [40., 0.],
            [80., 0.],
            [120., 40.],
            [80., 80.],
            [40., 80.],
        ],
    );
    let inner = province(21, vec![[0., 40.], [80., 0.], [80., 80.]]);
    assert!(Topology::build(&map(vec![outer, inner])).is_err());
}

#[test]
fn enclave_vertex_updates_both_rings() {
    let mut m = islands();
    let mut t = Topology::build(&m).unwrap();
    let (v, e) = t.side(91, 4).unwrap();
    assert_eq!(t.side(4, 0), Some((v, e)));
    assert_eq!(t.move_vertex(&mut m, v, [30., 25.]).unwrap(), vec![91, 4]);
    assert_eq!(m.provinces[0].holes[0], m.provinces[1].points);
    assert_eq!(t, Topology::build(&m).unwrap());
    assert!(t.move_vertex(&mut m, v, [105., 25.]).is_err());
}
