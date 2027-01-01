use super::*;

fn none(_: &str) -> Option<Vec<u8>> {
    None
}
/// How far it goes along each axis, for a model of which the largest is known.
fn sizes(s: &Solid) -> [i32; 3] {
    let (mut low, mut high) = ([9f32; 3], [-9f32; 3]);
    for c in &s.corners {
        for i in 0..3 {
            (low[i], high[i]) = (low[i].min(c.at[i]), high[i].max(c.at[i]));
        }
    }
    let most = (0..3).map(|i| high[i] - low[i]).fold(0.0, f32::max);
    std::array::from_fn(|i| ((high[i] - low[i]) / most * 100.0).round() as i32)
}
/// Every normal points away from the middle, as it does on a box.
fn outward(s: &Solid) -> bool {
    s.corners.iter().all(|c| dot(c.at, [c.normal[0] as f32, c.normal[1] as f32, c.normal[2] as f32]) > 0.0)
}
const BOX: &str = "v 0 0 0\nv 4 0 0\nv 4 2 0\nv 0 2 0\nv 0 0 1\nv 4 0 1\nv 4 2 1\nv 0 2 1\n";
const SIDES: &str = "f 1 4 3 2\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n";

#[test]
fn boxes_keep_their_edges_and_their_colours() {
    let look = |n: &str| (n == "a.mtl").then(|| b"newmtl red\nKd 1 0 0\nnewmtl glass\nKd 0 0 1\nd 0.5\n".to_vec());
    let s = format!("mtllib a.mtl\n{BOX}usemtl glass\nf 1 4 3 2\nusemtl red\n{}", &SIDES[10..]);
    let m = read("obj", s.as_bytes(), &look).unwrap();
    assert_eq!((m.corners.len(), sizes(&m)), (36, [100, 50, 25]));
    assert!(outward(&m));
    // What can be seen through is drawn last.
    assert_eq!(m.parts.iter().map(|p| (p.from, p.count, p.clear)).collect::<Vec<_>>(), [(0, 30, false), (30, 6, true)]);
    assert_eq!((m.corners[0].color, m.corners[35].color), ([255, 0, 0, 255], [0, 0, 255, 128]));
    // Backwards from the last one, and a place that is not there.
    let m = read("obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\nf 1 2 9\n", &none).unwrap();
    assert_eq!(m.corners.len(), 3);
}
#[test]
fn faces_that_bend_inwards_are_cut_right() {
    // An L: a fan from its first corner would cover what is missing.
    let p = [[0.0, 0.0], [4.0, 0.0], [4.0, 1.0], [1.0, 1.0], [1.0, 4.0], [0.0, 4.0]].map(|p| [p[0], p[1], 0.0]);
    for first in 0..6 {
        let p: Vec<V> = (0..6).map(|i| p[(i + first) % 6]).collect();
        let t = cut(&p);
        let area: f32 = t.iter().map(|t| cross(sub(p[t[1]], p[t[0]]), sub(p[t[2]], p[t[0]]))[2] / 2.0).sum();
        let whole: f32 = t.iter().map(|t| cross(sub(p[t[1]], p[t[0]]), sub(p[t[2]], p[t[0]]))[2].abs() / 2.0).sum();
        assert_eq!((t.len(), area, whole), (4, 7.0, 7.0));
    }
}
#[test]
fn both_kinds_of_stl_say_the_same() {
    let at = [[0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 4.0]];
    let faces = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    let (mut b, mut t) = (b"solid but not really".to_vec(), String::from("solid x\n"));
    b.resize(80, 0);
    b.extend(4u32.to_le_bytes());
    for f in faces {
        b.extend([0; 12]);
        t += "facet normal 0 0 0\nouter loop\n";
        for i in f {
            at[i].iter().for_each(|v| b.extend(v.to_le_bytes()));
            t += &format!("  vertex {} {} {}\n", at[i][0], at[i][1], at[i][2]);
        }
        b.extend([0; 2]);
        t += "endloop\nendfacet\n";
    }
    let (b, t) = (read("stl", &b, &none).unwrap(), read("stl", t.as_bytes(), &none).unwrap());
    assert_eq!(b, t);
    // What is high there is high here.
    assert_eq!(sizes(&b), [25, 100, 50]);
}
#[test]
fn ply_and_off() {
    let head = |f: &str| {
        format!("ply\nformat {f} 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n")
    };
    let a = read("ply", format!("{}0 0 0 255 0 0\n2 0 0 0 255 0\n0 1 0 0 0 255\n3 0 1 2\n", head("ascii")).as_bytes(), &none).unwrap();
    let mut b = head("binary_big_endian").into_bytes();
    for (p, c) in [([0f32, 0.0, 0.0], [255, 0, 0]), ([2.0, 0.0, 0.0], [0, 255, 0]), ([0.0, 1.0, 0.0], [0, 0, 255])] {
        p.iter().for_each(|v| b.extend(v.to_be_bytes()));
        b.extend(c);
    }
    b.push(3);
    [0i32, 1, 2].iter().for_each(|v| b.extend(v.to_be_bytes()));
    assert_eq!(read("ply", &b, &none).unwrap(), a);
    assert_eq!(a.corners[1].color, [0, 255, 0, 255]);
    let o = read("off", b"OFF # a square\n4 1 0\n0 0 0\n2 0 0\n2 2 0\n0 2 0\n4 0 1 2 3 1 0 0\n", &none).unwrap();
    assert_eq!((o.corners.len(), o.corners[0].color), (6, [255, 0, 0, 255]));
}
#[test]
fn gltf_follows_its_nodes() {
    let at: Vec<u8> = [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let text = |uri: &str| {
        format!(
            r#"{{"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"scale":[3,1,1],"children":[1]}},{{"mesh":0,"rotation":[0,0,0.70710678,0.70710678]}}],
            "materials":[{{"pbrMetallicRoughness":{{"baseColorFactor":[1,0,0,1]}}}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],"bufferViews":[{{"buffer":0,"byteLength":36}}],"buffers":[{{"byteLength":36{uri}}}]}}"#
        )
    };
    let beside = read("gltf", text(r#","uri":"a.bin""#).as_bytes(), &|n| (n == "a.bin").then(|| at.clone())).unwrap();
    let mut json = text("").into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut glb = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
    for (kind, b) in [(b"JSON", &json), (b"BIN\0", &at)] {
        glb.extend((b.len() as u32).to_le_bytes());
        glb.extend(kind);
        glb.extend(b);
    }
    assert_eq!(read("glb", &glb, &none).unwrap(), beside);
    // Turned first, then three times as wide.
    assert_eq!((sizes(&beside), beside.corners[0].color), ([100, 33, 0], [255, 0, 0, 255]));
    assert_eq!(gltf_bytes("aGk="), b"hi");
}
fn gltf_bytes(s: &str) -> Vec<u8> {
    super::gltf::letters(s).unwrap()
}
#[test]
fn fbx_packed_and_written() {
    let text = r#"; FBX 7.4.0 project file
GlobalSettings:  { Properties70:  { P: "UpAxis", "int", "Integer", "",2 } }
Objects:  {
	Geometry: 11, "Geometry::a", "Mesh" {
		Vertices: *12 { a: 0,0,0,1,0,0,1,0,
4,0,0,4 }
		PolygonVertexIndex: *4 { a: 0,1,2,-4 }
		LayerElementMaterial: 0 { MappingInformationType: "AllSame"
			Materials: *1 { a: 0 } }
	}
	Model: 12, "Model::a", "Mesh" { Properties70:  { P: "Lcl Scaling", "Lcl Scaling", "", "A",2,1,1 } }
	Model: 14, "Model::UCX_a", "Mesh" { }
	Material: 13, "Material::m", "" { Properties70:  { P: "DiffuseColor", "Color", "", "A",0,1,0 } }
}
Connections:  {
	C: "OO",11,12
	C: "OO",11,14
	C: "OO",13,12
	C: "OO",12,0
}"#;
    let t = read("fbx", text.as_bytes(), &none).unwrap();
    assert_eq!((t.corners.len(), sizes(&t), t.corners[0].color), (6, [50, 100, 0], [0, 255, 0, 255]));

    // The same as programs write it, with one list packed.
    fn node(b: &mut Vec<u8>, name: &str, props: &[Vec<u8>], kids: &dyn Fn(&mut Vec<u8>)) {
        let at = b.len();
        b.extend([0; 4]);
        b.extend((props.len() as u32).to_le_bytes());
        b.extend((props.iter().map(Vec::len).sum::<usize>() as u32).to_le_bytes());
        b.push(name.len() as u8);
        b.extend(name.bytes());
        props.iter().for_each(|p| b.extend(p));
        let from = b.len();
        kids(b);
        if b.len() > from {
            b.extend([0; 13]);
        }
        let end = (b.len() as u32).to_le_bytes();
        b[at..at + 4].copy_from_slice(&end);
    }
    let long = |v: i64| [&b"L"[..], &v.to_le_bytes()].concat();
    let word = |s: &str| [&b"S"[..], &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat();
    let real = |v: f64| [&b"D"[..], &v.to_le_bytes()].concat();
    let at: Vec<u8> = [0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 4.0, 0.0, 0.0, 4.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let small = miniz_oxide::deflate::compress_to_vec_zlib(&at, 6);
    let points = [&b"d"[..], &12u32.to_le_bytes(), &1u32.to_le_bytes(), &(small.len() as u32).to_le_bytes(), &small].concat();
    let index = [&b"i"[..], &4u32.to_le_bytes(), &[0; 4], &16u32.to_le_bytes(), &[0i32, 1, 2, -4].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()].concat();
    let end = |_: &mut Vec<u8>| {};
    let set = |b: &mut Vec<u8>, name: &str, v: &[f64]| {
        node(b, "Properties70", &[], &|b| node(b, "P", &[[word(name), word(""), word(""), word("")].to_vec(), v.iter().map(|v| real(*v)).collect()].concat(), &end))
    };
    let mut b = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    b.extend(7400u32.to_le_bytes());
    node(&mut b, "GlobalSettings", &[], &|b| set(b, "UpAxis", &[2.0]));
    node(&mut b, "Objects", &[], &|b| {
        node(b, "Geometry", &[long(11), word("a\0\x01Geometry"), word("Mesh")], &|b| {
            node(b, "Vertices", std::slice::from_ref(&points), &end);
            node(b, "PolygonVertexIndex", std::slice::from_ref(&index), &end);
        });
        node(b, "Model", &[long(12), word("a\0\x01Model"), word("Mesh")], &|b| set(b, "Lcl Scaling", &[2.0, 1.0, 1.0]));
        node(b, "Material", &[long(13), word("m"), word("")], &|b| set(b, "DiffuseColor", &[0.0, 1.0, 0.0]));
    });
    node(&mut b, "Connections", &[], &|b| [(11, 12), (13, 12), (12, 0)].iter().for_each(|(x, y)| node(b, "C", &[word("OO"), long(*x), long(*y)], &end)));
    assert_eq!(read("fbx", &b, &none).unwrap(), t);
    // Cut off anywhere it is refused or shown in part, and nothing breaks.
    (0..b.len()).step_by(7).for_each(|n| drop(read("fbx", &b[..n], &none)));
}
#[test]
fn collada_follows_its_nodes() {
    let s = r##"<COLLADA><asset><up_axis>Z_UP</up_axis></asset>
    <library_effects><effect id="e"><profile_COMMON><technique><lambert><diffuse><color>0 0 1 1</color></diffuse></lambert></technique></profile_COMMON></effect></library_effects>
    <library_materials><material id="m"><instance_effect url="#e"/></material></library_materials>
    <library_geometries><geometry id="g"><mesh><source id="p"><float_array id="pa" count="12">0 0 0 1 0 0 1 0 4 0 0 4</float_array><technique_common><accessor source="#pa" stride="3"/></technique_common></source>
    <vertices id="v"><input semantic="POSITION" source="#p"/></vertices><polylist material="s" count="1"><input semantic="VERTEX" source="#v" offset="0"/><vcount>4</vcount><p>0 1 2 3</p></polylist></mesh></geometry></library_geometries>
    <library_visual_scenes><visual_scene id="s"><node><scale>2 1 1</scale><instance_geometry url="#g"><bind_material><technique_common><instance_material symbol="s" target="#m"/></technique_common></bind_material></instance_geometry></node></visual_scene></library_visual_scenes>
    <scene><instance_visual_scene url="#s"/></scene></COLLADA>"##;
    let m = read("dae", s.as_bytes(), &none).unwrap();
    assert_eq!((m.corners.len(), sizes(&m), m.corners[0].color), (6, [50, 100, 0], [0, 0, 255, 255]));
}
#[test]
fn nonsense_is_refused() {
    for e in ENDINGS.split_whitespace() {
        for b in [&b""[..], b"hello", b"solid\n", b"glTF\x02\0\0\0\xff\xff\xff\xff\xff\xff\xff\xff", b"Kaydara FBX Binary  \0\x1a\0\xe8\x1c\0\0\xff\xff\0\0", b"PK\x05\x06", &[0xff; 500]] {
            assert!(read(e, b, &none).is_none(), "{e}");
        }
    }
    assert!(read("obj", b"v 1 1 1\nv 1 1 1\nv 1 1 1\nf 1 2 3\n", &none).is_none());
    assert!(read("obj", b"v nan 1 1\nv 1e39 1 1\nv 1 1 1\nf 1 2 3\n", &none).is_none());
}
#[test]
fn places_turn_back() {
    let m = mul(&moved([1.0, 2.0, 3.0]), &mul(&turned([1.0, 1.0, 0.0], 40.0), &stretched([2.0, -3.0, 0.5])));
    let p = put(&inverse(&m).unwrap(), put(&m, [0.3, -0.7, 2.0]));
    assert!(length(sub(p, [0.3, -0.7, 2.0])) < 1e-5);
}
#[test]
fn tga_both_ways() {
    let head = |kind: u8, from: u8| [0, 0, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 24, from];
    let plain = [&head(2, 0)[..], &[1, 1, 1, 2, 2, 2, 3, 3, 3, 3, 3, 3]].concat();
    let packed = [&head(10, 32)[..], &[0x81, 3, 3, 3, 1, 1, 1, 1, 2, 2, 2]].concat();
    let want = [3, 3, 1, 2].iter().flat_map(|v| [*v, *v, *v, 255]).collect::<Vec<u8>>();
    assert_eq!(tga(&plain), Some((2, 2, want.clone())));
    assert_eq!(tga(&packed), Some((2, 2, want)));
    assert!(tga(&packed[..24]).is_none() && tga(b"").is_none());
}
