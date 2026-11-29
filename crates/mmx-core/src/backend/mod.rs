//! Emulator boundary shared by all game mods: the Snes9x host image. Every
//! plain emulator call goes straight to [`mmx_snes9x::Native`] through `Deref`.
use mmx_snes9x::api::SnesEmulatorConfig;
use mmx_snes9x::Native;
pub use mmx_snes9x::CpuSnapshot;

const STATE_ID: &str = "snes9x-1bcc369-host1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    Snes9x,
}
impl BackendKind {
    pub fn name(self) -> &'static str {
        "snes9x"
    }
}

pub struct Emulator {
    native: Box<Native>,
    config: SnesEmulatorConfig,
    audio_hz: f64,
}

impl std::ops::Deref for Emulator {
    type Target = Native;
    fn deref(&self) -> &Native {
        &self.native
    }
}
impl std::ops::DerefMut for Emulator {
    fn deref_mut(&mut self) -> &mut Native {
        &mut self.native
    }
}

impl Emulator {
    pub fn create(rom: Vec<u8>, config: SnesEmulatorConfig) -> Result<Self, String> {
        Ok(Self {
            native: Box::new(Native::new(&rom, &config)?),
            config,
            audio_hz: 32040.0,
        })
    }
    pub fn kind(&self) -> BackendKind {
        BackendKind::Snes9x
    }
    pub fn identity(&self) -> &'static str {
        mmx_snes9x::BUILD_ID
    }
    pub fn sync_traps(&mut self, t: &crate::TrapTable) {
        self.native
            .sync_traps(t.revision(), t.addrs().filter(|&a| t.get(a).is_some()))
    }
    pub fn set_voice_mute(mask: u8) {
        mmx_snes9x::set_voice_mute(mask);
    }
    pub fn reload_config(&mut self, c: &SnesEmulatorConfig) {
        self.config = *c;
        self.native.reload_config(c);
    }
    pub fn update_audio_output_frequency(&mut self, hz: f64) {
        self.audio_hz = hz;
        self.native.update_audio_output_frequency(hz);
    }
    pub fn encode_prefix(&self, frame: u64, fired: Option<u32>) -> Vec<u8> {
        let mut v = b"SNX1".to_vec();
        v.extend(
            bincode::encode_to_vec(
                (STATE_ID, self.native.save(), frame, fired),
                bincode::config::standard(),
            )
            .expect("state encodes"),
        );
        v
    }
    fn decode(s: &[u8]) -> Result<((String, Vec<u8>, u64, Option<u32>), usize), String> {
        let s = s
            .strip_prefix(b"SNX1")
            .ok_or("unsupported save state (states from builds before the Snes9x core no longer load)")?;
        let (state, n): ((String, Vec<u8>, u64, Option<u32>), _) =
            bincode::decode_from_slice(s, bincode::config::standard())
                .map_err(|e| e.to_string())?;
        if state.0 != STATE_ID {
            return Err(format!("incompatible Snes9x state {}", state.0));
        }
        Ok((state, n + 4))
    }
    pub fn prefix_info(s: &[u8]) -> Result<(u64, Option<u32>, usize), String> {
        let ((_, _, frame, fired), n) = Self::decode(s)?;
        Ok((frame, fired, n))
    }
    pub fn load_prefix(&mut self, s: &[u8]) -> Result<(u64, Option<u32>, usize), String> {
        let ((_, state, frame, fired), n) = Self::decode(s)?;
        let wide = self.wide_margin();
        let clock = self.cpu_overclock();
        let hz = self.audio_hz;
        self.native.load(&state)?;
        self.set_wide_margin(wide);
        self.set_cpu_overclock(clock);
        self.update_audio_output_frequency(hz);
        Ok((frame, fired, n))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Game, Pads, TrapReturn, BTN_B, BTN_RIGHT, BTN_START};
    fn game() -> Option<Game> {
        let path = std::env::var_os("MMX_ROM")?;
        let rom = std::fs::read(path).expect("MMX_ROM must be readable");
        Some(Game::from_rom(rom).unwrap())
    }
    fn boot(g: &mut Game, frames: usize) {
        for f in 1..=frames {
            let start = [200, 400, 600, 800, 1000]
                .iter()
                .any(|&at| (at..at + 4).contains(&f));
            g.step(Pads {
                p1: if start { BTN_START } else { 0 },
                p2: 0,
            });
            g.take_audio();
        }
    }
    #[test]
    fn native_instances_are_independent_and_states_round_trip() {
        let Some(mut a) = game() else {
            return;
        };
        let mut b = game().unwrap();
        a.wram_mut()[0x1234] = 12;
        b.wram_mut()[0x1234] = 34;
        assert_eq!(a.wram()[0x1234], 12);
        assert_eq!(b.wram()[0x1234], 34);
        boot(&mut a, 30);
        let saved = a.save_state();
        assert!(saved.starts_with(b"SNX1"));
        boot(&mut a, 20);
        a.load_state(&saved).unwrap();
        assert_eq!(a.frame_count(), 30);
        assert!(a.load_state(b"not a state").is_err());
    }
    #[test]
    fn native_isolated_dma_preserves_emulated_time() {
        let Some(mut g) = game() else {
            return;
        };
        boot(&mut g, 10);
        let mut code = Vec::new();
        for (address, value) in [
            (0x2115u16, 0x80u8),
            (0x2116, 0),
            (0x2117, 0x40),
            (0x4300, 1),
            (0x4301, 0x18),
            (0x4302, 0),
            (0x4303, 0x30),
            (0x4304, 0x7e),
            (0x4305, 32),
            (0x4306, 0),
            (0x420b, 1),
        ] {
            code.extend([0xa9, value, 0x8d, address as u8, (address >> 8) as u8]);
        }
        code.push(0x60);
        g.wram_mut()[0x2000..0x2000 + code.len()].copy_from_slice(&code);
        for i in 0..32 {
            g.wram_mut()[0x3000 + i] = i as u8;
        }
        let mut r = g.regs();
        r.p = (r.p | 0x20) & !0x18;
        r.dbr = 0;
        r.d = 0;
        g.set_regs(r);
        let before = (g.regs(), g.master_cycles(), g.ppu_position());
        g.call_isolated_ret(0x7e2000, TrapReturn::Rts);
        assert_eq!((g.regs(), g.master_cycles(), g.ppu_position()), before);
        assert_eq!(g.vram()[0x4000], 0x0100);
        assert_eq!(g.vram()[0x400f], 0x1f1e);
    }
    #[test]
    fn native_four_player_save_replay() {
        let Some(mut g) = game() else {
            return;
        };
        g.coop.enabled = true;
        g.set_local_players(4);
        crate::coop::register_coop_traps(&mut g).unwrap();
        for (slot, character) in [
            crate::Character::Zero,
            crate::Character::Sigma,
            crate::Character::Vile,
        ]
        .into_iter()
        .enumerate()
        {
            let art = crate::boss_data::extract_x1(g.rom_bytes(), character).unwrap();
            g.set_boss_set(character, art);
            g.set_player_character(slot + 1, character);
        }
        g.set_widescreen(crate::Widescreen::W16_9);
        g.set_overclock(crate::Overclock::X2);
        g.set_wide_gameplay(true);
        boot(&mut g, 1800);
        assert!(!g.coop.p2_hidden, "P2 never spawned");
        assert!(
            g.visible_extra_player_object(1).is_some(),
            "P4 never spawned"
        );
        let snapshot = g.save_state();
        let replay = |g: &mut Game| {
            for f in 0..90 {
                g.set_extra_pads([BTN_RIGHT, if f < 60 { crate::BTN_Y } else { BTN_B }]);
                g.step(Pads {
                    p1: BTN_RIGHT,
                    p2: if f < 30 { BTN_B } else { 0 },
                });
                g.take_audio();
            }
        };
        replay(&mut g);
        let expected = g.save_state();
        let pixels = g.frame().0.to_vec();
        g.load_state(&snapshot).unwrap();
        replay(&mut g);
        assert_eq!(
            g.save_state(),
            expected,
            "native co-op rollback state diverged"
        );
        assert_eq!(g.frame().0, pixels, "native co-op rollback video diverged");
    }
}
