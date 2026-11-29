//! Private reference fixture: traverse native stage event locations while
//! supplying player positions, velocity, health and a stable gameplay phase.
//! NPC initialization, AI and OAM
//! remain original ROM routines. This is not a gameplay recording.
use mmx_core::{ram, Game, Pads};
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
        return Err("ROM LOADED_STAGE_STATE OUT [FRAMES]".into());
    }
    let rom = std::fs::read(&args[0]).map_err(|e| e.to_string())?;
    let art = if rom.len() % 32768 == 512 {
        &rom[512..]
    } else {
        &rom[..]
    };
    let mut game = Game::from_rom(rom.clone()).map_err(|e| e.to_string())?;
    game.set_npc_audit(true)?;
    game.load_state(&std::fs::read(&args[1]).map_err(|e| e.to_string())?)?;
    let spawns = mmx_core::npc_data::stage_spawns(art, game.wram())?;
    let targets: Vec<_> = spawns.iter().filter(|s| s.kind == 3).collect();
    let out = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let frames = args
        .get(3)
        .map_or(Ok(2800), |s| s.parse::<u64>())
        .map_err(|e| e.to_string())?;
    let mut seen = BTreeSet::new();
    let mut captures = Vec::new();
    let mut x = 96u16;
    for tick in 0..frames {
        let target = targets
            .iter()
            .min_by_key(|s| s.position[0].abs_diff(x))
            .unwrap();
        let y = target.position[1].saturating_sub(24);
        let w = game.wram_mut();
        let p = ram::wram_index(ram::X_BASE);
        w[p + 5..p + 7].copy_from_slice(&x.to_le_bytes());
        w[p + 8..p + 10].copy_from_slice(&y.to_le_bytes());
        w[p + 0x27] = 0x90;
        w[p + 0x6b] = 0x7f;
        w[p + 2] = 0;
        w[p + 0x1a..p + 0x20].fill(0);
        w[ram::wram_index(ram::STAGE_PHASE)] = 4;
        game.step(Pads::default());
        game.take_audio();
        for o in game.npc_live_objects().to_vec() {
            if o.pool != mmx_core::npc_art::Pool::Enemy {
                continue;
            }
            let key = (
                o.id,
                o.subtype,
                o.graphics_set,
                o.frame,
                o.state,
                o.facing_right,
            );
            if !seen.insert(key) {
                continue;
            }
            let Some(f) = game.npc_native_frame(&o) else {
                continue;
            };
            let name = format!(
                "id{:02x}_sub{:02x}_set{:02x}_frame{:02x}_s{:02x}_{:02x}_{:02x}_flip{}.png",
                o.id,
                o.subtype,
                o.graphics_set,
                o.frame,
                o.state[0],
                o.state[1],
                o.state[2],
                u8::from(o.facing_right)
            );
            png(
                &out.join(&name),
                u32::from(f.width),
                u32::from(f.height),
                &f.rgba,
            )?;
            captures.push(serde_json::json!({"tick":tick,"fixture_player_position":[x,y],"file":name,"stage":o.stage,"id":o.id,"subtype":o.subtype,
                "layout_set":o.graphics_set,"frame":o.frame,"state":o.state,"mirror_flag":o.facing_right,"size":[f.width,f.height],"pivot":f.pivot}));
        }
        x = x.saturating_add(3).min(7800);
    }
    let report = serde_json::json!({"format":"mmxrs-native-stage-contact-fixture-v1","complete":true,"player_position_fixture":true,
        "rom":args[0],"state":args[1],"frames":frames,"fixture_overrides":["player_position","player_velocity","player_health","player_action","stage_gameplay_phase"],"captures":captures});
    std::fs::write(
        out.join("contacts.json"),
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("{}: {} native selections", out.display(), captures.len());
    Ok(())
}
