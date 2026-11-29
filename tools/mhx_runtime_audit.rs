//! Actual-ROM presentation audit for private enemy and stage art packs.
//! Built through mhx_runtime_audit.py in an ignored working directory.

#[path = "../crates/mmx-native/src/bone_sheets.rs"]
mod bone_sheets;
#[path = "../crates/mmx-native/src/npc_art.rs"]
mod npc_art;
#[path = "../crates/mmx-native/src/stage_art.rs"]
mod stage_art;

mod headless {
    pub fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

use mmx_core::{ram, Game, Pads, Character};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::collections::{HashSet, BTreeMap, BTreeSet};

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|pair| pair[0] == key).map(|pair| pair[1].clone())
}

fn sim_hash(game: &Game) -> String {
    let mut hash = Sha256::new();
    hash.update(game.wram());
    hash.update(game.oam());
    for value in game.vram() { hash.update(value.to_le_bytes()); }
    for value in game.cgram() { hash.update(value.to_le_bytes()); }
    hash.update(game.master_cycles().to_le_bytes());
    format!("{:x}", hash.finalize())
}

fn screenshot(game: &Game, path: &Path) -> Result<[usize; 2], String> {
    let (pixels, width, height) = game.frame();
    let bytes: Vec<_> = pixels.iter().take(width * height).flat_map(|pixel|
        [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8]).collect();
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().map_err(|e| e.to_string())?.write_image_data(&bytes).map_err(|e| e.to_string())?;
    Ok([width, height])
}

fn live_objects(game: &Game) -> Vec<serde_json::Value> {
    let w = game.wram();
    (0x0E68usize..0x1928).step_by(0x40).filter(|base| w[*base] != 0).map(|base| {
        let word = |offset| u16::from_le_bytes([w[base + offset], w[base + offset + 1]]);
        json!({"base": format!("{base:04x}"), "active": w[base], "state": [w[base+1],w[base+2],w[base+3]],
               "id": w[base+0xA], "graphics_set": w[base+0x16], "frame": w[base+0x17],
               "flags": w[base+0x11], "position": [word(5),word(8)]})
    }).collect()
}

fn sprite_png(frame: &mmx_core::bone_animation::BoneFrame, path: &Path) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e|e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file),u32::from(frame.width),u32::from(frame.height));
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().map_err(|e|e.to_string())?.write_image_data(&frame.rgba).map_err(|e|e.to_string())
}

fn export_native_poses(rom: &[u8], output: &Path) -> Result<(), String> {
    std::fs::create_dir_all(output).map_err(|e|e.to_string())?;
    let source = if rom.len() % 32768 == 512 { &rom[512..] } else { rom };
    let catalog = mmx_core::npc_data::object_catalog(source)?;
    let mut records = Vec::new();
    for actor in catalog {
        let count = mmx_core::npc_data::frame_count(source,actor.layout_set).ok();
        let indices: Vec<u8> = if [0x02,0x22,0x26,0x30,0x64,0x65,0x66,0x67,0x68,0x69].contains(&actor.object_id) {
            (0..count.unwrap_or(1)).map(|n|n as u8).collect()
        } else { vec![0] };
        let mut frames = Vec::new();
        for index in indices {
            match mmx_core::npc_data::extract_pose(source,actor.layout_set,actor.graphics_set,index,[0x7fff;16]) {
                Ok(sprite) => {
                    let path = output.join(format!("id{:02x}_g{:02x}_gfx{:02x}_f{index:02x}_alpha.png",
                        actor.object_id,actor.layout_set,actor.graphics_set));
                    sprite_png(&sprite,&path)?;
                    frames.push(json!({"frame":index,"path":path,"size":[sprite.width,sprite.height],"pivot":sprite.pivot}));
                },
                Err(error) => frames.push(json!({"frame":index,"error":error})),
            }
        }
        records.push(json!({"object_id":actor.object_id,"layout_set":actor.layout_set,
                            "graphics_set":actor.graphics_set,"frame_count":count,"frames":frames}));
    }
    std::fs::write(output.join("native_pose_catalog.json"),serde_json::to_vec_pretty(&json!({
        "format":"mmxrs-native-uncapped-pose-catalog-v1","complete":true,"alpha_exact":true,
        "palette":"white silhouette only","actors":records})).unwrap()).map_err(|e|e.to_string())?;
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let rom_path = arg(&args, "--rom").ok_or("--rom required")?;
    let output = PathBuf::from(arg(&args, "--out").ok_or("--out required")?);
    let pack = arg(&args, "--pack").map(PathBuf::from);
    let loaded_state = arg(&args,"--load-state").map(PathBuf::from);
    let movie_path = arg(&args,"--movie").map(PathBuf::from);
    let movie = movie_path.as_ref().map(|path| {
        let bytes=std::fs::read(path).map_err(|e|e.to_string())?;
        let movie=mmx_verify::movie_bk2::parse_bk2(&bytes)?;
        if movie.from_snapshot || !movie.resets.is_empty() {
            return Err("audit requires a power-on movie with no resets".to_string());
        }
        Ok(movie)
    }).transpose()?;
    if movie.is_some() && loaded_state.is_some() { return Err("movie and loaded state are separate fixtures".into()); }
    let wide = arg(&args,"--wide").map(|value|mmx_core::Widescreen::parse(&value)
        .ok_or_else(||"invalid --wide preset".to_string())).transpose()?;
    let wide_gameplay = args.iter().any(|value|value=="--wide-gameplay");
    let stages: Vec<_> = if movie.is_some() { vec![0] } else { arg(&args, "--stages").unwrap_or_else(|| "00,08,09,0a,0b,0c".into())
        .split(',').map(|s| u8::from_str_radix(s.trim(),16).map_err(|e| e.to_string())).collect::<Result<_,_>>()?
    };
    let frames: usize = arg(&args, "--frames").unwrap_or_else(|| "600".into()).parse().map_err(|e: std::num::ParseIntError|e.to_string())?;
    if movie.as_ref().is_some_and(|m| m.pads.len()<frames) { return Err("audit exceeds movie length".into()); }
    let sweep = arg(&args, "--sweep").map(|s| s.parse::<usize>()).transpose().map_err(|e| e.to_string())?;
    let walk = args.iter().any(|a| a == "--walk");
    let wall_climb = args.iter().any(|a| a == "--wall-climb");
    let place = arg(&args,"--place").map(|text|text.split(',').map(|v|v.parse::<u16>())
        .collect::<Result<Vec<_>,_>>()).transpose().map_err(|e|e.to_string())?;
    let rom = std::fs::read(&rom_path).map_err(|e|e.to_string())?;
    std::fs::create_dir_all(&output).map_err(|e|e.to_string())?;
    if args.iter().any(|a|a=="--export-poses") { return export_native_poses(&rom,&output); }
    let mut receipt = json!({"format":"mmxrs-actual-rom-hd-audit-v1","complete":false,
        "rom_sha256":format!("{:x}",Sha256::digest(&rom)), "pack":pack, "stages":[],
        "fixture":{"walk":walk,"wall_climb":wall_climb,"place":place,"sweep":sweep,
            "refill":args.iter().any(|a|a=="--refill"),"loaded_state":loaded_state,
            "widescreen":arg(&args,"--wide"),"wide_gameplay":wide_gameplay,
            "movie":movie_path,"movie_power_on":movie.is_some()}});
    for stage in stages {
        let mut baseline = Game::from_rom(rom.clone()).map_err(|e|e.to_string())?;
        let arena = mmx_core::vs_stages::Arena { id:"private-art-audit",name:"Private art audit",stage,spawn_offsets:[0,24,-24,48] };
        if let Some(path)=loaded_state.as_ref() {
            baseline.load_state(&std::fs::read(path).map_err(|e|e.to_string())?)?;
            if baseline.wram()[ram::wram_index(ram::LEVEL_ID)]!=stage {
                return Err(format!("loaded state does not contain requested stage{stage:02x}"));
            }
        } else if movie.is_none() { mmx_core::vs_stages::start_stage(&mut baseline,&arena)?; }
        baseline.set_allow_opposing_directions(movie.is_some());
        if let Some(wide)=wide { baseline.set_widescreen(wide); }
        baseline.set_wide_gameplay(wide_gameplay);
        if let Some(position) = place.as_ref() {
            if position.len()!=2 { return Err("--place requires x,y".into()); }
            for (address,value) in [(ram::X_POS_X,position[0]),(ram::X_POS_Y,position[1])] {
                let ix=ram::wram_index(address);
                baseline.wram_mut()[ix..ix+2].copy_from_slice(&value.to_le_bytes());
            }
            if args.iter().any(|a|a=="--camera-top") {
                let w=baseline.wram_mut();
                for (address,value) in [(0x1E50usize,0u16),(0x1E5A,0),(0x1E5C,1536)] {
                    w[address..address+2].copy_from_slice(&value.to_le_bytes());
                }
            }
        }
        let state = baseline.save_state();
        std::fs::write(output.join(format!("stage_{stage:02x}_loaded.state")), &state).map_err(|e|e.to_string())?;
        let mut rendered = Game::from_rom(rom.clone()).map_err(|e|e.to_string())?;
        if let Some(wide)=wide { rendered.set_widescreen(wide); }
        rendered.set_wide_gameplay(wide_gameplay);
        rendered.load_state(&state)?;
        rendered.set_allow_opposing_directions(movie.is_some());
        rendered.set_npc_audit(true)?;
        let mut loaded = json!({"characters":false,"enemies":0,"stages":0});
        if let Some(root) = pack.as_ref() {
            if root.join("manifest.json").is_file() {
                // Keep the approved character presentation identical in both
                // consoles; this audit isolates the enemy/environment expansion.
                bone_sheets::install(&mut baseline,root,&[Character::X])?;
                bone_sheets::install(&mut rendered,root,&[Character::X])?;
                loaded["characters"] = json!(true);
                loaded["baseline_characters"] = json!(true);
            }
            if root.join("enemy_pack.json").is_file() {
                loaded["enemies"] = json!(npc_art::install(&mut rendered,root)?);
            }
            if root.join("stage_pack.json").is_file() {
                loaded["stages"] = json!(stage_art::install(&mut rendered,root)?);
            }
        }
        let mut captures = Vec::new();
        let mut observations = Vec::new();
        let mut sprites = Vec::new();
        let mut sprite_keys = HashSet::new();
        let mut animation_frames: BTreeMap<(String,String),BTreeSet<usize>>=BTreeMap::new();
        let mut actual_stages=BTreeSet::new();
        let sprite_directory = output.join("native_actors");
        std::fs::create_dir_all(&sprite_directory).map_err(|e|e.to_string())?;
        for frame in 1..=frames {
            if args.iter().any(|a|a=="--refill") {
                for game in [&mut baseline,&mut rendered] { game.wram_mut()[ram::wram_index(ram::X_HP)]=32; }
            }
            // Sweep is an explicit verification fixture. Both consoles receive
            // identical camera-position probes; collision and object spawning
            // continue to run in the actual cartridge.
            if let Some(stride) = sweep {
                if frame == 1 || frame % 120 == 0 {
                    let x = ((frame / 120 + 1) * stride).min(65535) as u16;
                    for game in [&mut baseline,&mut rendered] {
                        let w = game.wram_mut();
                        let ix = ram::wram_index(ram::X_POS_X);
                        w[ix..ix+2].copy_from_slice(&x.to_le_bytes());
                    }
                }
            }
            let pads = if let Some(movie)=movie.as_ref() { movie.pads[frame-1] } else { Pads { p1: if wall_climb {
                mmx_core::BTN_RIGHT | if frame % 20 < 8 { mmx_core::BTN_B } else { 0 }
            } else if walk {
                mmx_core::BTN_RIGHT | mmx_core::BTN_Y |
                    if (frame % 90) >= 60 { mmx_core::BTN_B } else { 0 }
            } else { 0 }, p2: 0 } };
            baseline.step(pads);
            rendered.step(pads);
            let _ = baseline.take_audio();
            let _ = rendered.take_audio();
            let before = sim_hash(&baseline);
            let after = sim_hash(&rendered);
            if before != after {
                return Err(format!("stage {stage:02x} frame {frame}: presentation changed emulator state {before} != {after}"));
            }
            if rendered.wram()[0xD2]==4 { actual_stages.insert(rendered.wram()[ram::wram_index(ram::LEVEL_ID)]); }
            for draw in rendered.npc_draw_info() {
                if !draw.blocked_shared_tiles {
                    animation_frames.entry((draw.id.clone(),draw.clip.clone())).or_default().insert(draw.frame);
                }
            }
            if frame == 1 || frame % 60 == 0 {
                observations.push(json!({"frame":frame,"objects":live_objects(&rendered),
                    "runtime":npc_art::audit_json(&rendered)}));
            }
            for actor in rendered.npc_live_objects() {
                let key = (actor.pool,actor.id,actor.graphics_set,actor.subtype,actor.frame,actor.facing_right);
                if !sprite_keys.contains(&key) {
                    if let Some(sprite) = rendered.npc_native_frame(actor) {
                        let path = sprite_directory.join(format!("s{stage:02x}_{}_id{:02x}_g{:02x}_sub{:02x}_f{:02x}_m{}.png",
                            actor.pool.id(),actor.id,actor.graphics_set,actor.subtype,actor.frame,u8::from(actor.facing_right)));
                        sprite_png(&sprite,&path)?;
                        sprites.push(json!({"path":path,"pool":actor.pool.id(),"object_id":actor.id,
                            "graphics_set":actor.graphics_set,"subtype":actor.subtype,"frame":actor.frame,"state":actor.state,
                            "mirror_flag":actor.facing_right,"size":[sprite.width,sprite.height],"pivot":sprite.pivot}));
                        sprite_keys.insert(key);
                    }
                }
            }
            let capture_interval=if movie.is_some(){600}else{120};
            if frame == 1 || frame % capture_interval == 0 || frame == frames {
                let before_path = output.join(format!("stage_{stage:02x}_{frame:05}_original.png"));
                let after_path = output.join(format!("stage_{stage:02x}_{frame:05}_hd.png"));
                let original_size = screenshot(&baseline,&before_path)?;
                let hd_size = screenshot(&rendered,&after_path)?;
                captures.push(json!({"frame":frame,"original":before_path,"hd":after_path,
                    "original_size":original_size,"hd_size":hd_size,"simulation_sha256":after}));
            }
        }
        let stage_report = json!({"stage":stage,"frames_verified":frames,
            "presentation_only":true,"loaded":loaded,"captures":captures,"observations":observations,
            "native_actor_frames":sprites,"actual_stages":actual_stages,
            "rendered_animation_frames":animation_frames.iter().map(|((id,clip),frames)|json!({
                "id":id,"clip":clip,"unique_frames":frames.len(),"first_frame":frames.first(),
                "last_frame":frames.last()})).collect::<Vec<_>>()});
        receipt["stages"].as_array_mut().unwrap().push(stage_report);
        std::fs::write(output.join("audit_receipt.json"),serde_json::to_vec_pretty(&receipt).unwrap()).map_err(|e|e.to_string())?;
        println!("stage {stage:02x}: {frames} actual ROM frames, simulation unchanged");
    }
    receipt["complete"] = json!(true);
    std::fs::write(output.join("audit_receipt.json"),serde_json::to_vec_pretty(&receipt).unwrap()).map_err(|e|e.to_string())?;
    Ok(())
}
