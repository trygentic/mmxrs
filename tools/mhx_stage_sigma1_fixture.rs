//! Controlled, private Sigma 1 boss lifecycle fixture. The native stage loader,
//! spawning and boss death routines remain active. Player placement, HP refill,
//! and any HP-one boss probe are explicit fixture controls, never pack behavior.

use mmx_core::{ram, Game, Pads, BTN_B, BTN_LEFT, BTN_RIGHT, BTN_Y};
use serde_json::json;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
fn word(w: &[u8], a: usize) -> u16 {
    u16::from_le_bytes([w[a], w[a + 1]])
}
fn put(w: &mut [u8], a: usize, n: u16) {
    w[a..a + 2].copy_from_slice(&n.to_le_bytes());
}
fn image(bytes: &[u8], w: u32, h: u32, color: png::ColorType, p: &Path) {
    let mut e = png::Encoder::new(std::fs::File::create(p).unwrap(), w, h);
    e.set_color(color);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(bytes).unwrap();
}
fn snapshot(g: &Game, out: &Path, f: usize) {
    let stem = out.join(format!("f{f:06}"));
    let (p, w, h) = g.frame();
    let rgb: Vec<_> = p
        .iter()
        .take(w * h)
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    image(
        &rgb,
        w as u32,
        h as u32,
        png::ColorType::Rgb,
        &stem.with_extension("png"),
    );
    std::fs::write(stem.with_extension("state"), g.save_state()).unwrap();
    std::fs::write(stem.with_extension("wram.bin"), g.wram()).unwrap();
    std::fs::write(stem.with_extension("oam.bin"), g.oam()).unwrap();
    std::fs::write(
        stem.with_extension("vram.bin"),
        g.vram()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
    .unwrap();
    std::fs::write(
        stem.with_extension("cgram.bin"),
        g.cgram()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
    .unwrap();
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let arg = |k: &str| args.windows(2).find(|s| s[0] == k).map(|s| s[1].clone());
    let out = PathBuf::from(
        arg("--out").unwrap_or("mhx/stage_expansion/sigma1_lifecycle_fixture".into()),
    );
    std::fs::create_dir_all(out.join("native_actors")).unwrap();
    let rom = std::fs::read(
        std::env::var_os("MMX_ROM").unwrap_or_else(|| "roms/Mega Man X (USA) (Rev 1).sfc".into()),
    )
    .unwrap();
    let mut g = Game::from_rom(rom).unwrap();
    g.set_npc_audit(true).unwrap();
    if let Some(state) = arg("--load-state") {
        g.load_state(&std::fs::read(state).unwrap()).unwrap();
    } else {
        mmx_core::vs_stages::start_stage(
            &mut g,
            &mmx_core::vs_stages::Arena {
                id: "sigma1-fixture",
                name: "sigma1-fixture",
                stage: 9,
                spawn_offsets: [0; 4],
            },
        )
        .unwrap();
    }
    for f in 0..1800 {
        g.step(Pads {
            p1: if f % 40 < 4 { BTN_Y | BTN_B } else { 0 },
            p2: 0,
        });
        let _ = g.take_audio();
        if f > 180 && g.wram()[ram::wram_index(ram::X_ACTION)] == 0 {
            break;
        }
    }
    snapshot(&g, &out, 0);
    let frames: usize = arg("--frames").unwrap_or("3600".into()).parse().unwrap();
    let walk = args.iter().any(|s| s == "--walk");
    let kill = args.iter().any(|s| s == "--kill-bosses");
    let follow_camera = args.iter().any(|s| s == "--follow-camera");
    // Follow the stage's first outside bridge and short climb to the native
    // Vile room. Four pixels per frame crosses every spawn threshold in order.
    let route = [[96u16,2463],[1660,2463],[1660,1984],[2260,1984],[2260,1740],[2112,1740],[2112,1560],[2112,1430]];
    let mut node = 1usize;
    let mut xy = route[0];
    let mut keys = HashSet::new();
    let mut seen = HashSet::new();
    let mut contacts = Vec::new();
    let mut timeline = Vec::new();
    for f in 1..=frames {
        let mut placement = false;
        if !walk && node < route.len() {
            let target = route[node];
            for a in 0..2 {
                xy[a] = if xy[a] < target[a] {
                    xy[a].saturating_add(4).min(target[a])
                } else {
                    xy[a].saturating_sub(4).max(target[a])
                };
            }
            if xy == target {
                node += 1;
            }
            let w = g.wram_mut();
            put(w, ram::wram_index(ram::X_POS_X), xy[0]);
            put(w, ram::wram_index(ram::X_POS_Y), xy[1]);
            put(w, ram::wram_index(ram::X_VEL_X), 0);
            put(w, ram::wram_index(ram::X_VEL_Y), 0);
            placement = true;
            if follow_camera {
                put(w, ram::wram_index(ram::CAMERA_Y), xy[1].saturating_sub(160));
                put(w, 0x1e5a, 0);
                put(w, 0x1e5c, 2304);
            }
        }
        {
            let w = g.wram_mut();
            w[ram::wram_index(ram::X_HP)] = 0x9c;
            w[ram::wram_index(ram::LIVES)] = 9;
        }
        if kill && f % 180 == 0 {
            let b = word(g.wram(), 0x1f0e) as usize;
            if (0xe68..0x1228).contains(&b)
                && g.wram()[b] != 0
                && [0x31, 0x32].contains(&g.wram()[b + 10])
            {
                g.wram_mut()[b + 0x27] = 1;
                timeline.push(json!({"frame":f,"fixture_probe":"native_boss_hp_one","base":b,"id":g.wram()[b+10]}));
            }
        }
        let horizontal = if walk {
            BTN_RIGHT
        } else {
            if f % 240 < 120 {
                BTN_LEFT
            } else {
                BTN_RIGHT
            }
        };
        let p1 = if placement {
            BTN_RIGHT
        } else {
            horizontal | if f % 30 < 4 { BTN_Y } else { 0 } | if f % 90 < 20 { BTN_B } else { 0 }
        };
        g.step(Pads { p1, p2: 0 });
        let _ = g.take_audio();
        let mut new = false;
        for o in g.npc_live_objects() {
            if seen.insert((o.pool, o.id, o.graphics_set)) {
                println!(
                    "f{f:06} {} id{:02x} set{:02x} state{:?}",
                    o.pool.id(),
                    o.id,
                    o.graphics_set,
                    o.state
                );
                new = true;
            }
            let key = (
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
            if let Some(s) = g.npc_native_frame(o) {
                let file = format!(
                    "{}_id{:02x}_set{:02x}_f{:02x}_s{:02x}{:02x}{:02x}_m{}.png",
                    o.pool.id(),
                    o.id,
                    o.graphics_set,
                    o.frame,
                    o.state[0],
                    o.state[1],
                    o.state[2],
                    u8::from(o.facing_right)
                );
                image(
                    &s.rgba,
                    s.width.into(),
                    s.height.into(),
                    png::ColorType::Rgba,
                    &out.join("native_actors").join(&file),
                );
                contacts.push(json!({"frame":f,"pool":o.pool.id(),"id":o.id,"base":o.base,"layout_set":o.graphics_set,
      "raw_frame":o.frame,"state":o.state,"subtype":o.subtype,"origin":o.origin,"mirror_flag":o.facing_right,
      "slots":format!("{:032x}",o.slots),"size":[s.width,s.height],"pivot":s.pivot,"file":file}));
                keys.insert(key);
            }
        }
        if new || f % 30 == 0 {
            let w = g.wram();
            let actors:Vec<_>=(0xe68..0x1228).step_by(0x40).filter(|&b|w[b]!=0).map(|b|json!({"base":b,"id":w[b+10],"layout_set":w[b+22],"frame":w[b+23],"state":[w[b+1],w[b+2],w[b+3]],"hp":w[b+0x27],"xy":[word(w,b+5),word(w,b+8)]})).collect();
            timeline.push(json!({"frame":f,"mode":[w[0xd1],w[0xd2],w[0xd3]],"player":[word(w,0xbad),word(w,0xbb0)],"camera":[word(w,0x1e4d),word(w,0x1e50)],"boss_ptr":word(w,0x1f0e),"placement":placement,"actors":actors}));
        }
        if new || f % 120 == 0 {
            snapshot(&g, &out, f);
        }
        if f % 600 == 0 {
            println!(
                "progress {f} player{},{} camera{},{}",
                word(g.wram(), 0xbad),
                word(g.wram(), 0xbb0),
                word(g.wram(), 0x1e4d),
                word(g.wram(), 0x1e50)
            );
        }
    }
    std::fs::write(out.join("contacts.json"),serde_json::to_vec_pretty(&json!({"complete":true,"purpose":"controlled native lifecycle identity fixture; not a gameplay recording",
  "stage":9,"player_placement_route":if walk{None}else{Some(route)},"camera_follow_probe":follow_camera,"hp_refill":true,"boss_hp_one_probes":kill,"memory_edits":true,"frames":contacts})).unwrap()).unwrap();
    std::fs::write(
        out.join("timeline.json"),
        serde_json::to_vec_pretty(&timeline).unwrap(),
    )
    .unwrap();
}
