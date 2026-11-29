//! Controlled private final-stage fixture. Guest gameplay is unmodified; every
//! player placement/refill/HP probe is explicitly recorded in private receipts.
//! Build as a private scratch main with mmx-core, png and serde_json dependencies.
use mmx_core::{ram, Game, Pads, BTN_B, BTN_LEFT, BTN_RIGHT, BTN_Y};
use serde_json::json;
use std::path::PathBuf;
fn word(w: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([w[o], w[o + 1]])
}
fn setword(w: &mut [u8], o: usize, n: u16) {
    w[o..o + 2].copy_from_slice(&n.to_le_bytes());
}
fn objects(g: &Game) -> Vec<serde_json::Value> {
    let w = g.wram();
    (0xe68..0x1228).step_by(0x40).filter(|&b|w[b]!=0).map(|b|json!({"base":b,"id":w[b+10],"states":[w[b+1],w[b+2],w[b+3]],"set":w[b+0x16],"frame":w[b+0x17],"hp":w[b+0x27],"position":[word(w,b+5),word(w,b+8)]})).collect()
}
fn screenshot(g: &Game, p: &std::path::Path) {
    let (v, w, h) = g.frame();
    let rgb: Vec<u8> = v
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    let mut e = png::Encoder::new(std::fs::File::create(p).unwrap(), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let find = |s: &str| args.windows(2).find(|p| p[0] == s).map(|p| p[1].clone());
    let out =
        PathBuf::from(find("--out").unwrap_or("mhx/stage_expansion/final_boss_fixture".into()));
    std::fs::create_dir_all(&out).unwrap();
    let rom = std::fs::read(
        std::env::var_os("MMX_ROM").unwrap_or_else(|| "roms/Mega Man X (USA) (Rev 1).sfc".into()),
    )
    .unwrap();
    let mut g = Game::from_rom(rom).unwrap();
    g.set_line_record(true);
    g.set_npc_audit(true).unwrap();
    let arena = mmx_core::vs_stages::Arena {
        id: "final-fixture",
        name: "final-fixture",
        stage: 12,
        spawn_offsets: [0; 4],
    };
    mmx_core::vs_stages::start_stage(&mut g, &arena).unwrap();
    for frame in 0..600 {
        g.step(Pads::default());
        let _ = g.take_audio();
        if frame > 100 && g.wram()[ram::wram_index(ram::X_ACTION)] == 0 {
            break;
        }
    }
    std::fs::write(out.join("idle_before_placement.state"), g.save_state()).unwrap();
    let x = find("--x").unwrap_or("128".into()).parse::<u16>().unwrap();
    let y = find("--y").unwrap_or("160".into()).parse::<u16>().unwrap();
    let camera = args.iter().any(|a| a == "--camera-top");
    {
        let w = g.wram_mut();
        setword(w, ram::wram_index(ram::X_POS_X), x);
        setword(w, ram::wram_index(ram::X_POS_Y), y);
        setword(w, ram::wram_index(ram::X_VEL_X), 0);
        setword(w, ram::wram_index(ram::X_VEL_Y), 0);
        w[ram::wram_index(ram::X_ACTION)] = 8;
        w[ram::wram_index(ram::X_HP)] = 0x9c;
        if camera {
            setword(w, ram::wram_index(ram::CAMERA_Y), 0);
            setword(w, 0x1e5a, 0);
            setword(w, 0x1e5c, 0x600);
        }
    }
    let frames = find("--frames")
        .unwrap_or("1800".into())
        .parse::<usize>()
        .unwrap();
    let kill = args.iter().any(|a| a == "--kill-bosses");
    let climb = args.iter().any(|a| a == "--climb");
    let lift = args.iter().any(|a| a == "--lift");
    let mut logs = Vec::new();
    let mut actors = std::collections::BTreeMap::new();
    for f in 0..frames {
        {
            let w = g.wram_mut();
            w[ram::wram_index(ram::X_HP)] = 0x9c;
            w[ram::wram_index(ram::LIVES)] = 9;
            if lift && f < 600 {
                let py = 1695u16.saturating_sub((f * 3).min(1695) as u16);
                setword(
                    w,
                    ram::wram_index(ram::X_POS_X),
                    if f < 550 { 216 } else { 128 },
                );
                setword(w, ram::wram_index(ram::X_POS_Y), py);
                setword(w, ram::wram_index(ram::X_VEL_Y), 0);
            }
        }
        let o = objects(&g);
        for actor in &o {
            let id = actor["id"].as_u64().unwrap() as u8;
            actors.entry(id).or_insert(f);
        }
        if kill && f % 300 == 299 {
            let ptr = word(g.wram(), 0x1f0e) as usize;
            if (0xe68..0x1228).contains(&ptr) && g.wram()[ptr] != 0 {
                g.wram_mut()[ptr + 0x27] = 1;
                logs.push(json!({"frame":f,"probe":"bossHP1","base":ptr,"id":g.wram()[ptr+10]}));
            }
        }
        let horizontal = if climb {
            if f % 120 < 60 {
                BTN_RIGHT
            } else {
                BTN_LEFT
            }
        } else {
            if f % 160 < 80 {
                BTN_RIGHT
            } else {
                BTN_LEFT
            }
        };
        let p1 = horizontal
            | if f % 30 < 4 { BTN_Y } else { 0 }
            | if climb {
                if f % 20 < 8 {
                    BTN_B
                } else {
                    0
                }
            } else {
                if f % 90 < 20 {
                    BTN_B
                } else {
                    0
                }
            };
        g.step(Pads { p1, p2: 0 });
        let _ = g.take_audio();
        if f % 60 == 0 {
            let w = g.wram();
            let id = word(w, 0x1f0e);
            logs.push(json!({"frame":f,"mode":w[0xd2],"phase":w[0xd3],"x_action":w[ram::wram_index(ram::X_ACTION)],"position":[word(w,ram::wram_index(ram::X_POS_X)),word(w,ram::wram_index(ram::X_POS_Y))],"camera":[word(w,ram::wram_index(ram::CAMERA_X)),word(w,ram::wram_index(ram::CAMERA_Y))],"limits":[word(w,0x1e5a),word(w,0x1e5c)],"boss_ptr":id,"objects":o}));
        }
        if f % 120 == 0 || f == frames - 1 {
            let prefix = out.join(format!("f{f:05}"));
            screenshot(&g, &prefix.with_extension("png"));
            std::fs::write(prefix.with_extension("state"), g.save_state()).unwrap();
            std::fs::write(prefix.with_extension("wram.bin"), g.wram()).unwrap();
            std::fs::write(
                prefix.with_extension("vram.bin"),
                g.vram()
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            std::fs::write(
                prefix.with_extension("cgram.bin"),
                g.cgram()
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        }
    }
    println!("actor first frames {actors:?}");
    std::fs::write(out.join("fixture.json"),serde_json::to_string_pretty(&json!({"purpose":"controlled ROM boss transition fixture, not gameplay recording","player_placement":[x,y],"camera_probe":camera,"refill":true,"boss_hp_probe":kill,"frames":frames,"actors":actors,"observations":logs})).unwrap()).unwrap();
}
