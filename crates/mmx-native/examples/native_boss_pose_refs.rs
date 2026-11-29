//! Extract complete native NPC layouts, without playable page limits.
use mmx_core::{boss_data, npc_data, Character};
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
    let mut records = Vec::new();
    for (name, character, set, gfx) in [
        ("penguin", Character::ChillPenguin, 0x67, 0x61),
        ("sigma", Character::Sigma, 0xa1, 0x99),
        // The legacy playable alias names this bank Vile, but the actual
        // cartridge geometry is Hoganmer. Never use it for a Vile NPC.
        ("hoganmer", Character::Vile, 0x50, 0x4e),
        ("velguarder", Character::Velguarder, 0x99, 0x8e),
    ] {
        let palette = boss_data::extract_x1(rom, character)?.palette;
        let folder = out.join(name);
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        for index in 0..npc_data::frame_count(rom, set)? {
            let frame = match npc_data::extract_pose(rom, set, gfx, index as u8, palette) {
                Ok(frame) => frame,
                Err(error) => {
                    records.push(serde_json::json!({"actor":name,"native_frame":index,"error":error,"empty":true}));
                    continue;
                }
            };
            let file = format!("{name}/{index:02x}.png");
            let mut e = png::Encoder::new(
                std::fs::File::create(out.join(&file)).map_err(|e| e.to_string())?,
                u32::from(frame.width),
                u32::from(frame.height),
            );
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header()
                .map_err(|e| e.to_string())?
                .write_image_data(&frame.rgba)
                .map_err(|e| e.to_string())?;
            records.push(serde_json::json!({"actor":name,"native_frame":index,"layout_set":set,"compressed_gfx":gfx,"file":file,
                "size":[frame.width,frame.height],"pivot":frame.pivot}));
        }
    }
    std::fs::write(
        out.join("native_poses.json"),
        serde_json::to_vec_pretty(&records).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("{} native poses -> {}", records.len(), out.display());
    Ok(())
}
