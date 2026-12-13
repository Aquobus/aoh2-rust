use aoh2_rust::{
    gen,
    lod::{self, Detail, Layer},
    politics::Politics,
};
use std::time::Instant;
fn main() {
    for count in [2000, 5000, 10000, 20000] {
        let t = Instant::now();
        let mut map = gen::generate(count, 42);
        let generation = t.elapsed();
        let p = Politics::generate(&map, 50, 42).unwrap();
        let mut unmatched = 0;
        for prov in &map.provinces {
            for (i, &a) in prov.points.iter().enumerate() {
                let b = prov.points[(i + 1) % prov.points.len()];
                if p.opposite(prov.id, i).is_none()
                    && !(a[0] == b[0] && (a[0] == 0. || a[0] == map.width)
                        || a[1] == b[1] && (a[1] == 0. || a[1] == map.height))
                {
                    unmatched += 1
                }
            }
        }
        let [region, local] = lod::refine(&mut map, &p, 42);
        let layers = [
            Layer::new(map, Some(&p), Detail::Overview),
            Layer::new(region, Some(&p), Detail::Region),
            Layer::new(local, Some(&p), Detail::Local),
        ];
        println!(
            "{count}: gen={generation:?} total={:?} unmatched={unmatched}",
            t.elapsed()
        );
        for layer in &layers {
            let meshes = &layer.meshes;
            let tiles = meshes.fills.iter().chain(&meshes.borders);
            let bytes: usize = tiles
                .clone()
                .map(|t| {
                    std::mem::size_of_val(t.mesh.vertices.as_slice()) + t.mesh.indices.len() * 2
                })
                .sum();
            let tris: usize = tiles.map(|t| t.mesh.indices.len() / 3).sum();
            println!("mesh={bytes} tris={tris}");
        }
    }
}
