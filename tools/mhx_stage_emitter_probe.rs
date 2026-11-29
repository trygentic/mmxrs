//! Read-only native emitter call evidence for a saved private ROM state.
//! Observe traps record the P1 machine's temporary fields and exact OAM slots.
use mmx_core::{hooks::HookId, Game, Pads, TrapReturn};
use serde_json::json;
use std::{cell::RefCell, path::PathBuf};
#[derive(Default)]
struct Probe {
    pending: Option<(usize, serde_json::Value)>,
    records: Vec<serde_json::Value>,
}
thread_local! {static PROBE:RefCell<Probe>=RefCell::new(Probe::default());}
fn cursor(g: &Game) -> usize {
    if g.wram()[0xe3] == 128 || g.wram()[0xe4] == 128 {
        128
    } else {
        usize::from(g.wram()[0xe4] & 127)
    }
}
fn begin(g: &mut Game) {
    let r = g.regs();
    if !(0x0ba8..0x1d08).contains(&r.x) {
        return;
    }
    let w = g.wram();
    let b = r.x as usize;
    let u = |a| u16::from_le_bytes([w[a], w[a + 1]]);
    let fields: Vec<_> = [0, 1, 2, 3, 10, 11, 22, 23, 17]
        .iter()
        .map(|&o| json!({"offset":o,"byte":w[b+o]}))
        .collect();
    let rec = json!({"frame_count":g.frame_count(),"entry_pc":r.pbr_pc(),"x":r.x,"d":r.d,"y":r.y,"a":r.a,
   "object_fields":fields,"world_origin":[u(b+5),u(b+8)],"camera":[u(0x1e4d),u(0x1e50)],"first_slot":cursor(g)});
    PROBE.with(|p| p.borrow_mut().pending = Some((cursor(g), rec)));
}
fn end(g: &mut Game) {
    PROBE.with(|p| {
        let mut p = p.borrow_mut();
        let Some((first, mut rec)) = p.pending.take() else {
            return;
        };
        let next = cursor(g);
        let w = g.wram();
        let slots: Vec<_> = (first..next)
            .map(|slot| {
                let raw = w[0x700 + slot * 4..0x704 + slot * 4].to_vec();
                let ext = w[0x900 + slot / 4] >> (slot % 4 * 2) & 3;
                json!({"slot":slot,"oam":raw,"high":ext})
            })
            .collect();
        rec["return_pc"] = json!(g.regs().pbr_pc());
        rec["next_slot"] = json!(next);
        rec["pieces"] = json!(slots);
        p.records.push(rec);
    });
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let a = |k: &str| args.windows(2).find(|v| v[0] == k).map(|v| v[1].clone());
    let state = a("--state").expect("--state required");
    let out =
        PathBuf::from(a("--out").unwrap_or("mhx/stage_expansion/mounted_emitter_probe".into()));
    let frames: usize = a("--frames").unwrap_or("4".into()).parse().unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let rom =
        std::fs::read(a("--rom").unwrap_or("roms/Mega Man X (USA) (Rev 1).sfc".into())).unwrap();
    let mut g = Game::from_rom(rom.clone()).unwrap();
    let mut twin = Game::from_rom(rom).unwrap();
    let state_bytes = std::fs::read(&state).unwrap();
    g.load_state(&state_bytes).unwrap();
    g.set_line_record(true);
    twin.load_state(&state_bytes).unwrap();
    let at = g.hook(HookId::PlayerOam) + 8;
    let emitter =
        (at & 0xff0000) | u32::from(u16::from_le_bytes([g.rom_read(at), g.rom_read(at + 1)]));
    g.traps
        .register(emitter, "private_emitter_begin", TrapReturn::Observe, begin);
    let mut returns = Vec::new();
    for pc in g.hook(HookId::OamBuild)..emitter + 0x20 {
        if g.rom_read(pc) == 0x20
            && u16::from_le_bytes([g.rom_read(pc + 1), g.rom_read(pc + 2)]) == emitter as u16
        {
            returns.push(pc + 3);
            g.traps
                .register(pc + 3, "private_emitter_end", TrapReturn::Observe, end);
        }
    }
    for _ in 0..frames {
        g.step(Pads::default());
        twin.step(Pads::default());
        let _ = g.take_audio();
        let _ = twin.take_audio();
        assert_eq!(g.wram(), twin.wram());
        assert_eq!(g.oam(), twin.oam());
        assert_eq!(g.vram(), twin.vram());
        assert_eq!(g.cgram(), twin.cgram());
        assert_eq!(g.master_cycles(), twin.master_cycles());
    }
    let records = PROBE.with(|p| std::mem::take(&mut p.borrow_mut().records));
    std::fs::write(out.join("emitter_calls.json"),serde_json::to_vec_pretty(&json!({"source_state":state,"memory_edits":false,"emitter":emitter,"returns":returns,"guest_twins_identical_frames":frames,"representative_line":format!("{:?}",g.line_regs().get(100)),"ppu_registers":g.ppu_registers_debug(),"calls":records})).unwrap()).unwrap();
    println!("emitter {emitter:06x}: {} player calls", records.len());
}
