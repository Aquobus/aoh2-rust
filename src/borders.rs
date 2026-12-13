use aoh2_rust::{
    lod::{self, Detail, Layer},
    map::{GameMap, Province},
    mesh,
    politics::Politics,
    view,
};
use macroquad::prelude::*;

use macroquad::miniquad::{BlendFactor, BlendState, BlendValue, Equation};

const VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec4 normal;
attribute vec4 color0;
attribute vec2 texcoord;
uniform mat4 Model;
uniform mat4 Projection;
uniform vec4 Stroke;
uniform float Morph;
uniform float Palette;
varying lowp vec4 ink;
varying mediump vec4 line;
void main(){
    ink = color0 / 255.0;
    if(position.z < 0.5){
        ink.rgb = mix(normal.xyz / 255.0, ink.rgb, Palette);
        gl_Position = Projection * Model * vec4(mix(texcoord,position.xy,Morph),0.0,1.0);
        // Alpha 254 marks occupied land in political mode only.
        line = vec4(0.0,0.0,color0.a == 254.0 ? -1.0 : 0.0,1.0);
        return;
    }
    bool internal = color0.a < 200.0;
    float radius = 0.5 * (internal ? Stroke.y : Stroke.z);
    if(!internal && color0.a<250.0) radius *= 0.68;
    float extent = radius + 0.5;
    vec2 a = mix(position.xy,normal.xy,Morph);
    vec2 b = mix(texcoord,normal.zw,Morph);
    float len = length(b-a);
    vec2 tangent = (b-a)/max(len,0.000001);
    bool atEnd = position.z==2.0 || position.z==3.0;
    float endSign = atEnd ? 1.0 : -1.0;
    float side = position.z<2.5 ? -1.0 : 1.0;
    vec2 offset = endSign*tangent + side*vec2(-tangent.y,tangent.x);
    vec2 p = (atEnd ? b : a) + offset * (extent / Stroke.x);
    gl_Position = Projection * Model * vec4(p,0.0,1.0);
    float halfLength = len*Stroke.x*0.5;
    line = vec4(endSign*(halfLength+extent),side*extent,halfLength,radius);
    // Marine boundaries have a lower base opacity than land divisions.
    if(color0.a < 50.0) ink.a *= smoothstep(0.55, 1.2, Stroke.x);
    else if(internal) ink.a *= Stroke.w;
}
"#;

const FRAGMENT: &str = r#"#version 100
precision mediump float;
varying lowp vec4 ink;
varying mediump vec4 line;
void main(){
    if(line.z < -0.5){
        float stripe = smoothstep(0.25,0.38,abs(fract((gl_FragCoord.x+gl_FragCoord.y)/14.0)-0.5));
        gl_FragColor=vec4(mix(ink.rgb,vec3(1.0,0.9,0.62),stripe*0.74),1.0);
        return;
    }
    // Distance to a segment with round caps, in screen pixels.
    float d = length(vec2(max(abs(line.x)-line.z,0.0),line.y));
    float coverage = clamp(line.w+0.5-d,0.0,1.0)-clamp(0.5-line.w-d,0.0,1.0);
    gl_FragColor = vec4(ink.rgb,ink.a*coverage);
}
"#;

pub fn material() -> Option<Material> {
    let params = MaterialParams {
        pipeline_params: PipelineParams {
            color_blend: Some(BlendState::new(
                Equation::Add,
                BlendFactor::Value(BlendValue::SourceAlpha),
                BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
            )),
            ..Default::default()
        },
        uniforms: vec![
            UniformDesc::new("Stroke", UniformType::Float4),
            UniformDesc::new("Morph", UniformType::Float1),
            UniformDesc::new("Palette", UniformType::Float1),
        ],
        ..Default::default()
    };
    load_material(
        ShaderSource::Glsl {
            vertex: VERTEX,
            fragment: FRAGMENT,
        },
        params,
    )
    .map_err(|e| eprintln!("Не удалось загрузить шейдер границ, использую обычные меши: {e}"))
    .ok()
}

fn stroke(scale: f32) -> Vec4 {
    // Six doublings from the reference overview (1280 px / 4096 units).
    // One world unit always has the same style, independent of the LOD.
    let zoom = ((scale / 0.3125).log2() / 6.).clamp(0., 1.);
    let fade = ((scale - 0.16) / 0.22).clamp(0., 1.);
    vec4(
        scale,
        0.7 + 0.8 * zoom,
        2. + 2. * zoom,
        fade * fade * (3. - 2. * fade),
    )
}

pub fn draw(
    meshes: &mesh::MapMeshes,
    vis: [f32; 4],
    scale: f32,
    material: Option<&Material>,
    palette: f32,
) {
    if let Some(m) = material {
        m.set_uniform("Palette", palette);
        m.set_uniform("Morph", Detail::blend(scale));
        gl_use_material(m);
    }
    for t in &meshes.fills {
        if mesh::bounds_intersect(t.bounds, vis) {
            draw_mesh(&t.mesh);
        }
    }
    draw_lines(&meshes.borders, vis, scale, material);
}

fn draw_lines(
    tiles: &[mesh::TileMesh],
    mut vis: [f32; 4],
    scale: f32,
    material: Option<&Material>,
) {
    if let Some(m) = material {
        let style = stroke(scale);
        let pad = (style.z + 1.) * 0.5 / scale;
        vis = [vis[0] - pad, vis[1] - pad, vis[2] + pad, vis[3] + pad];
        m.set_uniform("Morph", Detail::blend(scale));
        m.set_uniform("Stroke", style);
        gl_use_material(m);
    }
    for tile in tiles {
        if mesh::bounds_intersect(tile.bounds, vis) {
            if material.is_none()
                && tile
                    .mesh
                    .vertices
                    .first()
                    .is_some_and(|v| v.position.z > 0.)
            {
                for quad in tile.mesh.vertices.as_chunks::<4>().0 {
                    let v = quad[0];
                    if v.color[3] < 50 && scale <= 0.55 {
                        continue;
                    }
                    let (width, color) = if v.color[3] < 200 {
                        (1., Color::from(v.color))
                    } else {
                        (2.5, Color::from(v.color))
                    };
                    draw_line(
                        v.normal.x,
                        v.normal.y,
                        v.normal.z,
                        v.normal.w,
                        width / scale,
                        color,
                    );
                }
            } else {
                draw_mesh(&tile.mesh);
            }
        }
    }
    if material.is_some() {
        gl_use_default_material();
    }
}

// A synthetic bend moves 12 world units. Test a cross-section at its
// vertex so the expected half-way point is independent of the shader.
fn check_moving_edge(
    map: &mut GameMap,
    world: &Politics,
    material: Option<&Material>,
) -> Result<(), String> {
    for p in &mut map.provinces {
        for point in &mut p.points {
            if point[0] == 100. && (point[1] - 100. / 3.).abs() < 0.01 {
                point[0] = 112.;
            }
        }
    }
    let meshes = mesh::build_level(map, Some(world), Detail::Local);
    for (scale, x) in [(2.8, 100.), (3.5, 106.), (4.2, 112.), (3.5, 106.)] {
        let camera = Camera2D {
            target: vec2(x, 100. / 3.),
            zoom: view::zoom_for_scale(scale, vec2(screen_width(), screen_height())),
            ..Default::default()
        };
        clear_background(WHITE);
        set_camera(&camera);
        draw(&meshes, [0., 0., 200., 100.], scale, material, 1.);
        set_default_camera();
        let image = get_screen_data();
        let (cx, cy) = (image.width as u32 / 2, image.height as u32 / 2);
        if cx < 9 {
            return Err("Слишком узкое окно для проверки LOD".into());
        }
        let center = image.get_pixel(cx, cy);
        if center.r > 0.25 || center.g > 0.25 || center.b > 0.25 {
            return Err(format!("LOD {scale}: граница смещена относительно x={x}"));
        }
        for (id, col) in [(0, cx - 8), (1, cx + 8)] {
            let pixel = image.get_pixel(col, cy);
            let expected = world
                .owner(id)
                .ok_or("Нет владельца тестовой провинции")?
                .color;
            if [pixel.r, pixel.g, pixel.b]
                .into_iter()
                .zip(expected)
                .any(|(a, b)| (a - b).abs() > 0.03)
            {
                return Err(format!("LOD {scale}: заливка не совпадает с границей"));
            }
        }
    }
    Ok(())
}

// Read actual GPU coverage across a straight shared edge at a fixed screen
// position. Isolate stroke width from any changes in the curve itself.
pub fn check(material: Option<&Material>) -> Result<String, String> {
    if material.is_none() {
        return Err("Шейдер границ не загружен".into());
    }
    let mut measurements = vec![];
    for count in [1, 2] {
        let mut map = GameMap {
            width: 200.,
            height: 100.,
            provinces: (0..2)
                .map(|id| {
                    let x = id as f32 * 100.;
                    Province {
                        holes: vec![],
                        parts: vec![],
                        id,
                        name: String::new(),
                        color: [1.; 3],
                        points: vec![[x, 0.], [x + 100., 0.], [x + 100., 100.], [x, 100.]],
                    }
                })
                .collect(),
        };
        let world = Politics::generate(&map, count, 42)?;
        let [mut region, mut local] = lod::refine(&mut map, &world, 42);
        for layer in [&mut region, &mut local] {
            for p in &mut layer.provinces {
                for point in &mut p.points {
                    if (point[0] - 100.).abs() < 5. {
                        point[0] = 100.;
                    }
                }
            }
        }
        if count == 2 {
            check_moving_edge(&mut local, &world, material)?;
            for p in &mut local.provinces {
                for point in &mut p.points {
                    if point[0] == 112. {
                        point[0] = 100.;
                    }
                }
            }
        }
        let layers = [
            Layer::new(map, Some(&world), Detail::Overview),
            Layer::new(region, Some(&world), Detail::Region),
            Layer::new(local, Some(&world), Detail::Local),
        ];
        for threshold in [0.7, 2.8] {
            let [before, after] = [threshold - 0.0001, threshold + 0.0001].map(|scale| {
                let level = match Detail::at(scale) {
                    Detail::Overview => 0,
                    Detail::Region => 1,
                    Detail::Local => 2,
                };
                let camera = Camera2D {
                    target: vec2(100., 40.),
                    zoom: view::zoom_for_scale(scale, vec2(screen_width(), screen_height())),
                    ..Default::default()
                };
                clear_background(WHITE);
                set_camera(&camera);
                draw_lines(
                    &layers[level].meshes.borders,
                    [0., 0., 200., 100.],
                    scale,
                    material,
                );
                set_default_camera();
                let image = get_screen_data();
                let x = image.width as u32 / 2;
                (x.saturating_sub(12)..(x + 12).min(image.width as u32))
                    .map(|col| 1. - image.get_pixel(col, image.height as u32 / 2).r)
                    .sum::<f32>()
            });
            measurements.push(format!("{before:.2}/{after:.2}"));
            if before < 0.15 || (before - after).abs() > 0.05 {
                return Err(format!(
                    "Скачок покрытия границы при {threshold}: {before:.2} -> {after:.2}"
                ));
            }
        }
    }
    Ok(format!(
        "Переход геометрии и заливки проверен, покрытие границ до/после LOD: {}",
        measurements.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::stroke;
    #[test]
    fn screen_width_and_fade_are_continuous_across_zoom() {
        let mut last = stroke(0.1);
        assert_eq!(last.w, 0.);
        for step in 1..=8000 {
            let next = stroke(0.1 * 2_f32.powf(step as f32 / 1000.));
            assert!((0.7..=1.5).contains(&next.y));
            assert!((2.0..=4.0).contains(&next.z));
            for delta in [next.y - last.y, next.z - last.z, next.w - last.w] {
                assert!((-1e-6..0.003).contains(&delta));
            }
            last = next;
        }
        assert_eq!(last.w, 1.);
    }
}
