//! Private final Sigma native death-phase evidence. HP/placement probes are
//! explicitly recorded; this helper never installs art or changes pack logic.
use mmx_core::{ram, Game, Pads, BTN_B, BTN_LEFT, BTN_RIGHT, BTN_Y};
use serde_json::json;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
fn word(w: &[u8], a: usize) -> u16 {
    u16::from_le_bytes([w[a], w[a + 1]])
}
fn snap(g: &Game, p: &Path) {
    let (v, w, h) = g.frame();
    let bytes: Vec<_> = v
        .iter()
        .take(w * h)
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    let mut e = png::Encoder::new(
        std::fs::File::create(p.with_extension("png")).unwrap(),
        w as u32,
        h as u32,
    );
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&bytes).unwrap();
    std::fs::write(p.with_extension("state"), g.save_state()).unwrap();
    std::fs::write(p.with_extension("wram.bin"), g.wram()).unwrap();
    std::fs::write(p.with_extension("oam.bin"), g.oam()).unwrap();
    std::fs::write(
        p.with_extension("vram.bin"),
        g.vram()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
    .unwrap();
    std::fs::write(
        p.with_extension("cgram.bin"),
        g.cgram()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
    .unwrap();
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let a = |k: &str| args.windows(2).find(|v| v[0] == k).map(|v| v[1].clone());
    let input =
        a("--state").unwrap_or("mhx/stage_expansion/final_lifecycle_fixture/f04800.state".into());
    let out =
        PathBuf::from(a("--out").unwrap_or("mhx/stage_expansion/final_death_hp_fixture".into()));
    std::fs::create_dir_all(&out).unwrap();
    let rom = std::fs::read(
        std::env::var_os("MMX_ROM").unwrap_or_else(|| "roms/Mega Man X (USA) (Rev 1).sfc".into()),
    )
    .unwrap();
    let mut g = Game::from_rom(rom).unwrap();
    g.load_state(&std::fs::read(&input).unwrap()).unwrap();
    g.set_npc_audit(true).unwrap();
    g.set_line_record(true);
    let zero = args.iter().any(|v| v == "--hp-zero");
    let aim = args.iter().any(|v| v == "--aim");
    let frames: usize = a("--frames").unwrap_or("1200".into()).parse().unwrap();
    let mut seen = HashSet::new();
    let mut records = Vec::new();
    let weapon: u8 = a("--weapon").unwrap_or("0".into()).parse().unwrap();
    for f in 1..=frames {
        let b = word(g.wram(), 0x1f0e) as usize;
        if f == 1 && (0xe68..0x1228).contains(&b) {
            g.wram_mut()[b + 0x27] = if zero { 0 } else { 1 };
        }
        {
            let w = g.wram_mut();
            w[ram::wram_index(ram::X_HP)] = 0x9c;
            w[ram::wram_index(ram::LIVES)] = 9;
            if f == 1 {
                w[ram::wram_index(ram::X_WEAPON)] = weapon;
                w[0x1f99] |= 15;
            }
            if aim {
                for b in 0x1f88..0x1f98 {
                    w[b] = 28;
                }
            }
            if aim && f <= 240 {
                for (at, value) in [
                    (ram::X_POS_X, 76u16),
                    (ram::X_POS_Y, 48),
                    (ram::X_VEL_X, 0),
                    (ram::X_VEL_Y, 0),
                ] {
                    let a = ram::wram_index(at);
                    w[a..a + 2].copy_from_slice(&value.to_le_bytes());
                }
                w[ram::wram_index(ram::X_IFRAMES)] = 255;
            }
        }
        let horizontal = if aim || f % 240 < 120 {
            BTN_RIGHT
        } else {
            BTN_LEFT
        };
        let fire = if weapon == 0 {
            f % 240 < 180
        } else {
            f % 30 < 4
        };
        let p1 =
            horizontal | if !aim && f % 90 < 20 { BTN_B } else { 0 } | if fire { BTN_Y } else { 0 };
        g.step(Pads { p1, p2: 0 });
        let _ = g.take_audio();
        let w = g.wram();
        let b = word(w, 0x1f0e) as usize;
        let actors:Vec<_>=(0xe68..0x1228).step_by(0x40).filter(|&b|w[b]!=0).map(|b|json!({"base":b,"id":w[b+10],"layout":w[b+22],"frame":w[b+23]&127,"state":[w[b+1],w[b+2],w[b+3]],"hp":w[b+0x27],"world":[word(w,b+5),word(w,b+8)]})).collect();
        let controller = actors.iter().find(|o| o["id"] == 0x65);
        let key = controller.map(|c| {
            (
                c["state"].to_string(),
                c["layout"].as_u64().unwrap(),
                c["frame"].as_u64().unwrap(),
            )
        });
        let new = key.as_ref().is_some_and(|k| seen.insert(k.clone()));
        if new {
            println!("f{f:05} controller{}", controller.unwrap());
        }
        let nonzero_bg_colors = g.cgram()[0..128]
            .iter()
            .filter(|&&c| c & 0x7fff != 0)
            .count();
        records.push(json!({"frame":f,"controller":controller,"actors":actors,"boss_ptr":b,"mode":[w[0xd1],w[0xd2],w[0xd3]],"player_action":w[0xbaa],"nonzero_bg_palette_words":nonzero_bg_colors,
    "emitters":g.npc_live_objects().iter().filter(|o|[0x65,0x6b].contains(&o.id)).map(|o|json!({"pool":o.pool.id(),"id":o.id,"layout":o.graphics_set,"frame":o.frame,"state":o.state,"slots":format!("{:032x}",o.slots),"origin":o.origin})).collect::<Vec<_>>() }));
        if new || f <= 12 || f % 30 == 0 {
            snap(&g, &out.join(format!("f{f:05}")));
        }
    }
    std::fs::write(out.join("death_phase_receipt.json"),serde_json::to_vec_pretty(&json!({"format":"mmx-final-native-death-fixture-v1","source_state":input,"frames":frames,"art_installed":false,"memory_edits":true,
   "fixture_controls":{"initial_boss_hp":if zero{0}else{1},"player_hp_refill":true,"player_aim_placement":aim,"aim_invincibility":aim,"weapon_energy_refill":aim,"weapon_id_probe":weapon,"full_armor_probe":true,"native_charge_fire":true},"timeline":records})).unwrap()).unwrap();
}
