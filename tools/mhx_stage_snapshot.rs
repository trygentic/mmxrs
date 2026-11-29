//! Dump private tile provenance through the cartridge's normal stage loader.
//!
//! Compile as the main source of an ignored scratch crate depending on mmx-core
//! and png 0.18, then run from the workspace root with MMX_ROM pointing at the
//! user's dump. MHX_STAGE_SOURCES overrides the ignored default output folder.
use mmx_core::{vs_stages::Arena, Game, Pads};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn main() {
    let output = std::env::var_os("MHX_STAGE_SOURCES")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("mhx/stage_expansion/sources"));
    let rom =
        std::fs::read(std::env::var_os("MMX_ROM").expect("MMX_ROM must point at the private ROM"))
            .unwrap();
    for stage in [0u8, 8, 9, 10, 11, 12] {
        let mut game = Game::from_rom(rom.clone()).unwrap();
        game.set_line_record(true);
        let arena = Arena {
            id: "stage-source-probe",
            name: "stage-source-probe",
            stage,
            spawn_offsets: [0; 4],
        };
        mmx_core::vs_stages::start_stage(&mut game, &arena).unwrap();
        let path = output.join(format!("stage_{stage:02x}"));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("boot.state"), game.save_state()).unwrap();
        for phase in 0..8 {
            for _ in 0..15 {
                game.step(Pads::default());
                let _ = game.take_audio();
            }
            std::fs::write(
                path.join(format!("vram_{phase:02}.bin")),
                game.vram()
                    .iter()
                    .flat_map(|w| w.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            std::fs::write(
                path.join(format!("cgram_{phase:02}.bin")),
                game.cgram()
                    .iter()
                    .flat_map(|w| w.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        }
        let wram = game.wram();
        std::fs::write(path.join("wram.bin"), wram).unwrap();
        let pointer = u32::from_le_bytes([wram[0xb95], wram[0xb96], wram[0xb97], 0]);
        let mut maps = BTreeSet::new();
        for bg in 0..2 {
            let screen_map = [0xe800usize, 0xec00][bg];
            let screens = [0x2000usize, 0xa600][bg];
            for &screen in &wram[screen_map..screen_map + 1024] {
                for cell in 0..256 {
                    let at = (screens + usize::from(screen) * 512 + cell * 2) & 0x1ffff;
                    maps.insert(u16::from_le_bytes([wram[at], wram[(at + 1) & 0x1ffff]]));
                }
            }
        }
        let mut data = Vec::new();
        for map in maps {
            data.extend_from_slice(&map.to_le_bytes());
            for byte in 0..8u32 {
                data.push(game.rom_read(pointer + u32::from(map) * 8 + byte));
            }
        }
        std::fs::write(path.join("maps.bin"), data).unwrap();
        std::fs::write(path.join("registers.txt"), game.ppu_registers_debug()).unwrap();
        std::fs::write(path.join("lines.txt"), format!("{:#?}", game.line_regs())).unwrap();
        let (pixels, width, height) = game.frame();
        let rgb: Vec<u8> = pixels
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
            .collect();
        let mut encoder = png::Encoder::new(
            std::fs::File::create(path.join("native.png")).unwrap(),
            width as u32,
            height as u32,
        );
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgb)
            .unwrap();
        println!(
            "stage {stage:02x} loaded and inventoried at frame {}",
            game.frame_count()
        );
    }
}
