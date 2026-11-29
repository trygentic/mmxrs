//! Private source-identity fixture: replay an existing power-on movie without
//! memory edits, and record the native OAM emitters used by the completed frame.
//! Build from an ignored scratch Cargo package with mmx-core, mmx-verify, png,
//! serde_json and sha2 dependencies. No pack installation is performed here.

use mmx_core::{npc_art::Observation, Game};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|v| v[0] == key).map(|v| v[1].clone())
}
fn png(
    bytes: &[u8],
    width: u32,
    height: u32,
    color: png::ColorType,
    path: &Path,
) -> Result<(), String> {
    let mut enc = png::Encoder::new(
        std::fs::File::create(path).map_err(|e| e.to_string())?,
        width,
        height,
    );
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .map_err(|e| e.to_string())?
        .write_image_data(bytes)
        .map_err(|e| e.to_string())
}
fn capture(game: &Game, path: &Path) -> Result<(), String> {
    let (p, w, h) = game.frame();
    let bytes: Vec<_> = p
        .iter()
        .take(w * h)
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    png(&bytes, w as u32, h as u32, png::ColorType::Rgb, path)
}
fn obs(o: &Observation) -> serde_json::Value {
    json!({"stage":o.stage,"pool":o.pool.id(),"base":o.base,"id":o.id,"subtype":o.subtype,
        "state":o.state,"layout_set":o.graphics_set,"raw_frame":o.frame,
        "mirror_flag":o.facing_right,"origin":o.origin,"slots":format!("{:032x}",o.slots)})
}
fn sim(game: &Game) -> String {
    let mut h = Sha256::new();
    h.update(game.wram());
    h.update(game.oam());
    for v in game.vram() {
        h.update(v.to_le_bytes());
    }
    for v in game.cgram() {
        h.update(v.to_le_bytes());
    }
    h.update(game.master_cycles().to_le_bytes());
    format!("{:x}", h.finalize())
}
fn snapshot(game: &Game, out: &Path, frame: usize) -> Result<(), String> {
    let stem = out.join(format!("f{frame:06}"));
    std::fs::write(stem.with_extension("state"), game.save_state()).map_err(|e| e.to_string())?;
    std::fs::write(stem.with_extension("wram.bin"), game.wram()).map_err(|e| e.to_string())?;
    std::fs::write(stem.with_extension("oam.bin"), game.oam()).map_err(|e| e.to_string())?;
    std::fs::write(
        stem.with_extension("vram.bin"),
        game.vram()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        stem.with_extension("cgram.bin"),
        game.cgram()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
    .map_err(|e| e.to_string())?;
    capture(game, &stem.with_extension("png"))
}
fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let rom_path = arg(&args, "--rom").ok_or("--rom required")?;
    let movie_path = arg(&args, "--movie").ok_or("--movie required")?;
    let out = PathBuf::from(arg(&args, "--out").ok_or("--out required")?);
    let frames: usize = arg(&args, "--frames")
        .unwrap_or_else(|| "9000".into())
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())?;
    let start: usize = arg(&args, "--start-frame")
        .unwrap_or_else(|| "0".into())
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())?;
    let loaded_state = arg(&args, "--load-state");
    let dense = args.iter().any(|v| v == "--dense");
    let rom = std::fs::read(&rom_path).map_err(|e| e.to_string())?;
    let movie_bytes = std::fs::read(&movie_path).map_err(|e| e.to_string())?;
    let movie = mmx_verify::movie_bk2::parse_bk2(&movie_bytes)?;
    if movie.from_snapshot || !movie.resets.is_empty() {
        return Err("power-on movie with no resets required".into());
    }
    if start + frames > movie.pads.len() {
        return Err("requested frames exceed movie length".into());
    }
    if start != 0 && loaded_state.is_none() {
        return Err("--start-frame requires --load-state".into());
    }
    std::fs::create_dir_all(out.join("native_actors")).map_err(|e| e.to_string())?;
    let mut game = Game::from_rom(rom.clone()).map_err(|e| e.to_string())?;
    let mut baseline = Game::from_rom(rom.clone()).map_err(|e| e.to_string())?;
    game.set_allow_opposing_directions(true);
    baseline.set_allow_opposing_directions(true);
    if let Some(path) = loaded_state.as_ref() {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        game.load_state(&bytes)?;
        baseline.load_state(&bytes)?;
        if game.frame_count() != start as u64 {
            return Err("loaded state frame count differs from --start-frame".into());
        }
    }
    game.set_npc_audit(true)?;
    let mut keys = HashSet::new();
    let mut identities = HashSet::new();
    let mut contacts = Vec::new();
    let mut timeline = Vec::new();
    let mut last_mode = [255; 4];
    for (i, pad) in movie.pads.iter().skip(start).take(frames).enumerate() {
        let f = start + i + 1;
        game.step(*pad);
        baseline.step(*pad);
        let _ = game.take_audio();
        let _ = baseline.take_audio();
        if game.wram() != baseline.wram()
            || game.oam() != baseline.oam()
            || game.vram() != baseline.vram()
            || game.cgram() != baseline.cgram()
            || game.master_cycles() != baseline.master_cycles()
        {
            return Err(format!(
                "audit changed native guest state at movie frame {f}: {} != {}",
                sim(&game),
                sim(&baseline)
            ));
        }
        let mode = [
            game.wram()[0xD1],
            game.wram()[0xD2],
            game.wram()[0xD3],
            game.wram()[0x1F7A],
        ];
        let mut new_identity = false;
        for o in game.npc_live_objects() {
            if identities.insert((o.stage, o.pool, o.id, o.graphics_set)) {
                println!(
                    "f{f:06} stage{:02x} {} id{:02x} set{:02x} state{:?}",
                    o.stage,
                    o.pool.id(),
                    o.id,
                    o.graphics_set,
                    o.state
                );
                new_identity = true;
            }
            let key = (
                o.stage,
                o.pool,
                o.id,
                o.subtype,
                o.graphics_set,
                o.frame,
                o.state,
                o.facing_right,
            );
            if keys.contains(&key) {
                continue;
            }
            let Some(sprite) = game.npc_native_frame(o) else {
                continue;
            };
            let file = format!(
                "s{:02x}_{}_id{:02x}_sub{:02x}_set{:02x}_f{:02x}_s{:02x}{:02x}{:02x}_m{}.png",
                o.stage,
                o.pool.id(),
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
                &sprite.rgba,
                sprite.width.into(),
                sprite.height.into(),
                png::ColorType::Rgba,
                &out.join("native_actors").join(&file),
            )?;
            let mut record = obs(o);
            record["movie_frame"] = json!(f);
            record["file"] = json!(format!("native_actors/{file}"));
            record["size"] = json!([sprite.width, sprite.height]);
            record["pivot"] = json!(sprite.pivot);
            contacts.push(record);
            keys.insert(key);
        }
        if mode != last_mode || new_identity || f % 15 == 0 {
            let w = game.wram();
            let word = |at| u16::from_le_bytes([w[at], w[at + 1]]);
            timeline.push(
                json!({"movie_frame":f,"mode":mode,"player":[word(0xBAD),word(0xBB0)],
                "camera":[word(0x1E4D),word(0x1E50)],"hp":w[0xBCF],"boss_ptr":word(0x1F0E),
                "emitters":game.npc_live_objects().iter().map(obs).collect::<Vec<_>>() }),
            );
        }
        if (dense || mode != last_mode || new_identity || f % 120 == 0) && f >= 500 && mode[1] == 4
        {
            snapshot(&game, &out, f)?;
        }
        if f % 600 == 0 {
            println!("progress f{f:06} mode{:?} contacts{}", mode, contacts.len());
        }
        last_mode = mode;
    }
    std::fs::write(out.join("contacts.json"),serde_json::to_vec_pretty(&json!({"format":"mmx-native-movie-contacts-v1",
        "complete":true,"power_on":start==0,"loaded_state":loaded_state,"start_frame":start,"memory_edits":false,"guest_twins_identical_frames":frames,
        "rom":rom_path,"rom_sha256":format!("{:x}",Sha256::digest(&rom)),
        "movie":movie_path,"movie_sha256":format!("{:x}",Sha256::digest(&movie_bytes)),"frames":contacts})).unwrap()).map_err(|e|e.to_string())?;
    std::fs::write(
        out.join("timeline.json"),
        serde_json::to_vec_pretty(&timeline).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    println!(
        "done {frames} frames, {} colored source contacts, unchanged guest twins",
        contacts.len()
    );
    Ok(())
}
