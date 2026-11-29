// SPDX-License-Identifier: MIT
//! Plain data types shared by the Snes9x host adapter and `mmx-core`.

/// One RGBA pixel as the host writes it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickEffect {
    None,
    FrameRendered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingMode {
    Ntsc,
    Pal,
}

/// Receives each completed frame.
pub trait Renderer {
    fn render_frame(&mut self, pixels: &[Color], size: FrameSize, fps: f64);
}

/// Receives each stereo sample pair.
pub trait AudioOutput {
    fn push_sample(&mut self, left: f64, right: f64);
}

/// The two controller words for one frame, in SNES pad order
/// (bit 15 B, Y, Select, Start, Up, Down, Left, Right, A, X, L, bit 4 R).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SnesInputs {
    pub p1: u16,
    pub p2: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SnesEmulatorConfig {
    pub forced_timing_mode: Option<TimingMode>,
    pub allow_opposing_joypad_directions: bool,
}

/// 65C816 registers. `p` is the raw status byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Registers {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub pbr: u8,
    pub pc: u16,
    pub dbr: u8,
    pub p: u8,
    pub emulation_mode: bool,
}

/// CPU speed relative to the console. DMA and the PPU keep hardware timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum CpuOverclock {
    #[default]
    Off,
    X1_5,
    X2,
}

impl std::str::FromStr for CpuOverclock {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "off" | "1" | "none" => Ok(Self::Off),
            "1.5" => Ok(Self::X1_5),
            "2" => Ok(Self::X2),
            _ => Err(format!("overclock must be off, 1.5 or 2, not {s:?}")),
        }
    }
}

impl std::fmt::Display for CpuOverclock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::X1_5 => "1.5",
            Self::X2 => "2",
        })
    }
}

/// PPU state latched for one scanline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineRegs {
    pub mode: u8,
    /// Main/sub screen layer bits (bit 4 = OBJ).
    pub main: u8,
    pub sub: u8,
    pub h_scroll: [u16; 4],
    pub v_scroll: [u16; 4],
    pub forced_blank: bool,
    pub brightness: u8,
    /// Colour-math layer bits (bit 4 OBJ, bit 5 backdrop); 0 when math is off.
    pub math: u8,
    pub fixed_color: u16,
    pub backdrop: u16,
}

/// Tile-map cells per widescreen margin map row and column.
pub const MARGIN_MAP_CELLS: usize = 128;

/// A sprite drawn only in the widescreen margins, at a signed X. `attr` is the
/// OAM attribute byte; `page` reads tiles from a shadow page instead of VRAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MarginSprite {
    pub x: i16,
    pub y: u8,
    pub tile: u8,
    pub attr: u8,
    pub large: bool,
    pub page: Option<u8>,
    /// Coloured from `P2Tiles::palette`.
    pub extra_palette: bool,
}

/// `obj_front` value where the visible pixel is not a sprite.
pub const OBJ_COVERAGE_NONE: u8 = 0xFF;

pub const P2_PAGE_WORDS: usize = 768;
pub const P2_PAGE_TILES: u16 = 48;
pub const P2_PAGES: usize = 6;

/// Shadow tile pages and extra palettes for the additional players. The host
/// writes `next_*`; they go live with the game's next OAM upload so the art
/// switches together with the OAM it describes. Field order is the save-state
/// encoding.
#[derive(Debug, Clone, PartialEq, Eq, bincode::Encode, bincode::Decode)]
pub struct P2Tiles {
    pub page: Box<[u16; P2_PAGE_WORDS * P2_PAGES]>,
    pub slots: u128,
    pub next_page: Box<[u16; P2_PAGE_WORDS * P2_PAGES]>,
    pub next_slots: u128,
    pub pending: bool,
    pub page1: u128,
    pub next_page1: u128,
    pub page2: u128,
    pub next_page2: u128,
    pub page4: u128,
    pub next_page4: u128,
    pub pal: u128,
    pub next_pal: u128,
    pub palette: [u16; 16],
    pub next_palette: [u16; 16],
    pub pal3: u128,
    pub next_pal3: u128,
    pub palette3: [u16; 16],
    pub next_palette3: [u16; 16],
    pub pal4: u128,
    pub next_pal4: u128,
    pub palette4: [u16; 16],
    pub next_palette4: [u16; 16],
}

impl Default for P2Tiles {
    fn default() -> Self {
        let page = || Box::new([0; P2_PAGE_WORDS * P2_PAGES]);
        Self {
            page: page(),
            slots: 0,
            next_page: page(),
            next_slots: 0,
            pending: false,
            page1: 0,
            next_page1: 0,
            page2: 0,
            next_page2: 0,
            page4: 0,
            next_page4: 0,
            pal: 0,
            next_pal: 0,
            palette: [0; 16],
            next_palette: [0; 16],
            pal3: 0,
            next_pal3: 0,
            palette3: [0; 16],
            next_palette3: [0; 16],
            pal4: 0,
            next_pal4: 0,
            palette4: [0; 16],
            next_palette4: [0; 16],
        }
    }
}
