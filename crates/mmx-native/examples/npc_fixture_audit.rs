//! Audit real ROM NPC emitters from a private saved gameplay fixture.
use mmx_core::{Game, Pads};
use std::{collections::BTreeSet, path::PathBuf};

fn png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let mut e = png::Encoder::new(
        std::fs::File::create(path).map_err(|e| e.to_string())?,
        w,
        h,
    );
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()
        .map_err(|e| e.to_string())?
        .write_image_data(rgba)
        .map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        return Err("ROM STATE OUT [FRAMES]".into());
    }
    let mut game = Game::from_rom(std::fs::read(&args[0]).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    game.set_npc_audit(true)?;
    game.load_state(&std::fs::read(&args[1]).map_err(|e| e.to_string())?)?;
    let out = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let frames = args
        .get(3)
        .map_or(Ok(120), |s| s.parse::<u64>())
        .map_err(|e| e.to_string())?;
    let mut seen = BTreeSet::new();
    let mut captures = Vec::new();
    let mut snapshots = Vec::new();
    for tick in 0..frames {
        game.step(Pads::default());
        game.take_audio();
        let objects = game.npc_live_objects().to_vec();
        for o in &objects {
            let key = (
                o.pool,
                o.base,
                o.id,
                o.graphics_set,
                o.frame,
                o.state,
                o.facing_right,
            );
            if !seen.insert(key) {
                continue;
            }
            let mut record = serde_json::json!({"tick":tick,"stage":o.stage,"pool":o.pool.id(),"base":o.base,"id":o.id,"subtype":o.subtype,
                "layout_set":o.graphics_set,"frame":o.frame,"state":o.state,"mirror_flag":o.facing_right,
                "origin":o.origin,"slots":format!("{:032x}",o.slots)});
            if let Some(frame) = game.npc_native_frame(o) {
                let name = format!(
                    "{}_base{:04x}_id{:02x}_set{:02x}_frame{:02x}_flip{}.png",
                    o.pool.id(),
                    o.base,
                    o.id,
                    o.graphics_set,
                    o.frame,
                    u8::from(o.facing_right)
                );
                png(
                    &out.join(&name),
                    u32::from(frame.width),
                    u32::from(frame.height),
                    &frame.rgba,
                )?;
                record["file"] = serde_json::json!(name);
                record["size"] = serde_json::json!([frame.width, frame.height]);
                record["pivot"] = serde_json::json!(frame.pivot);
            }
            captures.push(record);
        }
        if tick == 0 || tick + 1 == frames {
            let (px, w, h) = game.frame();
            let rgba: Vec<_> = px
                .iter()
                .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                .collect();
            let name = format!("game_{tick:05}.png");
            png(&out.join(&name), w as u32, h as u32, &rgba)?;
            snapshots.push(name);
        }
    }
    let observations:Vec<_>=game.npc_observations().iter().map(|o|serde_json::json!({"stage":o.stage,"pool":o.pool.id(),
        "base":o.base,"id":o.id,"subtype":o.subtype,"layout_set":o.graphics_set,"frame":o.frame,"state":o.state,"mirror_flag":o.facing_right,
        "origin":o.origin,"slots":format!("{:032x}",o.slots)})).collect();
    let p1 = &game.wram()[mmx_core::ram::wram_index(mmx_core::ram::X_BASE)..][..0x20];
    let machine = &game.wram()[0xe18..][..0x20];
    let report = serde_json::json!({"format":"mmxrs-native-npc-fixture-audit-v1","complete":true,"rom":args[0],"state":args[1],
        "frames":frames,"captures":captures,"observations":observations,"screenshots":snapshots,
        "p1_bytes":p1,"machine_bytes":machine,"mode":game.wram()[mmx_core::ram::wram_index(mmx_core::ram::MODE_D2)],
        "phase":game.wram()[mmx_core::ram::wram_index(mmx_core::ram::STAGE_PHASE)],"pause":game.wram()[mmx_core::ram::wram_index(mmx_core::ram::PAUSE)],
        "cpu_pc":game.regs().pbr_pc(),"frame_counter":game.frame_count()});
    std::fs::write(
        out.join("audit.json"),
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!(
        "{}: {} distinct native selections",
        out.display(),
        seen.len()
    );
    Ok(())
}
