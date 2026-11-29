//! Uncapped, private pose references from native cartridge layout/graphics banks.
use mmx_core::npc_data;
use std::path::PathBuf;

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        return Err("ROM OUT".into());
    }
    let bytes = std::fs::read(&args[0]).map_err(|e| e.to_string())?;
    let rom = if bytes.len() % 32768 == 512 {
        &bytes[512..]
    } else {
        &bytes[..]
    };
    let out = PathBuf::from(&args[1]);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut refs = Vec::new();
    let wanted = [
        0x04, 0x0b, 0x0f, 0x11, 0x15, 0x19, 0x22, 0x27, 0x29, 0x2d, 0x2f, 0x30, 0x32, 0x36, 0x3a,
        0x51, 0x53, 0x54, 0x57, 0x68,
    ];
    let gray = std::array::from_fn(|i| if i == 0 { 0 } else { 0x7fff });
    let mut sources: Vec<_> = npc_data::object_catalog(rom)?
        .into_iter()
        .filter(|s| wanted.contains(&s.object_id))
        .collect();
    sources.push(npc_data::ObjectSource {
        object_id: 0x48,
        layout_set: 0x4a,
        graphics_set: 0x49,
    });
    for source in sources {
        // Bat variants share the resident graphics bank but select set4B live.
        let set = if source.object_id == 0x2d {
            0x4b
        } else {
            source.layout_set
        };
        let folder = out.join(format!("id{:02x}_set{set:02x}", source.object_id));
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        for raw in 0..npc_data::frame_count(rom, set)? {
            let f = match npc_data::extract_pose(rom, set, source.graphics_set, raw as u8, gray) {
                Ok(f) => f,
                Err(error) => {
                    refs.push(serde_json::json!({"id":source.object_id,"set":set,"frame":raw,"error":error}));
                    continue;
                }
            };
            let file = folder.join(format!("{raw:02x}.png"));
            let mut e = png::Encoder::new(
                std::fs::File::create(&file).map_err(|e| e.to_string())?,
                u32::from(f.width),
                u32::from(f.height),
            );
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header()
                .map_err(|e| e.to_string())?
                .write_image_data(&f.rgba)
                .map_err(|e| e.to_string())?;
            refs.push(serde_json::json!({"id":source.object_id,"set":set,"gfx":source.graphics_set,"frame":raw,"file":file,"pivot":f.pivot,"size":[f.width,f.height]}));
        }
    }
    std::fs::write(
        out.join("refs.json"),
        serde_json::to_vec_pretty(&refs).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("{} private native pose records", refs.len());
    Ok(())
}
