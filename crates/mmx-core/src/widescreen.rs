//! Widescreen (docs/widescreen.md): the PPU draws `margin` extra pixels each
//! side of the 256-px picture; this module picks the margin and feeds the
//! PPU the stage's real tiles for the margins. Display only.

use crate::{ram, Game};
use mmx_snes9x::api::MARGIN_MAP_CELLS;

/// A widescreen setting: margin per side in whole 8-px tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Widescreen(pub u8);

impl Widescreen {
    pub const OFF: Self = Self(0);
    /// 368x224 (1.64; 16:10 = 358 px, rounded up to a tile).
    pub const W16_10: Self = Self(7);
    /// 400x224 (1.79; 16:9 = 398 px).
    pub const W16_9: Self = Self(9);
    /// 528x224 (2.36; 21:9 = 523 px).
    pub const W21_9: Self = Self(17);
    pub const PRESETS: [(&'static str, Self); 4] =
        [("off", Self::OFF), ("16:10", Self::W16_10), ("16:9", Self::W16_9), ("21:9", Self::W21_9)];
    /// Tiles per side the PPU accepts (`MAX_WIDE_MARGIN` / 8).
    pub const MAX_TILES: u8 = 24;

    /// `off`, `16:10`, `16:9`, `21:9` or `N` tiles per side (0-24).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        if let Some((_, w)) = Self::PRESETS.iter().find(|(n, _)| *n == s) {
            return Some(*w);
        }
        s.parse::<u8>().ok().filter(|&n| n <= Self::MAX_TILES).map(Self)
    }

    pub fn name(self) -> String {
        Self::PRESETS.iter().find(|(_, w)| *w == self).map_or_else(|| self.0.to_string(), |(n, _)| (*n).to_string())
    }

    /// The next preset (F10 cycles them); a custom N goes to `off`.
    pub fn next(self) -> Self {
        let i = Self::PRESETS.iter().position(|(_, w)| *w == self).map_or(0, |i| (i + 1) % Self::PRESETS.len());
        Self::PRESETS[i].1
    }

    pub fn margin_px(self) -> u16 {
        u16::from(self.0) * 8
    }

    /// Output width (height stays 224 or 239).
    pub fn width(self) -> usize {
        256 + 2 * usize::from(self.margin_px())
    }
}

/// Per layout BG (BG1 terrain, BG2 backdrop): the screen map (32x32 screens
/// of 256 px, one byte each: the screen number), the screens (16x16 maps of
/// 16 px, `u16` map numbers, `$200` bytes per screen), the camera (X, Y).
/// The map number indexes the stage's map table at the long pointer
/// `$0B95` (`$99:8000` on the Highway): 4 tilemap entries per map, TL TR BL BR.
const SCREEN_MAP: [usize; 2] = [0xE800, 0xEC00];
const SCREENS: [usize; 2] = [0x2000, 0xA600];
const MAP_TILES_PTR: usize = 0x0B95;
const CAMERA: [(u32, u32); 2] = [(ram::CAMERA_X, ram::CAMERA_Y), (0x7E1E8D, 0x7E1E90)];

fn read8(g: &Game, a: u32) -> u8 {
    match (a >> 16) & 0xFF {
        0x7E | 0x7F => g.wram()[(a as usize - 0x7E_0000) & 0x1FFFF],
        _ => g.rom_read(a),
    }
}

/// The tilemap entry the stage layout holds for layout BG `bg` (0 = BG1,
/// 1 = BG2) at level pixel `(x, y)`; `None` outside the 8192x8192 map.
pub fn layout_entry(g: &Game, bg: usize, x: i32, y: i32) -> Option<u16> {
    if !(0..8192).contains(&x) || !(0..8192).contains(&y) {
        return None;
    }
    let (x, y) = (x as usize, y as usize);
    let w = g.wram();
    let screen = usize::from(w[SCREEN_MAP[bg] + (y >> 8) * 32 + (x >> 8)]);
    let o = (SCREENS[bg] + screen * 0x200 + ((y >> 4) & 15) * 32 + ((x >> 4) & 15) * 2) & 0x1FFFF;
    let map = u32::from(u16::from_le_bytes([w[o], w[(o + 1) & 0x1FFFF]]));
    let p = u32::from_le_bytes([w[MAP_TILES_PTR], w[MAP_TILES_PTR + 1], w[MAP_TILES_PTR + 2], 0]);
    let a = p + map * 8 + (((y >> 3) & 1) * 2 + ((x >> 3) & 1)) as u32 * 2;
    Some(u16::from_le_bytes([read8(g, a), read8(g, a + 1)]))
}

/// The layout BG's camera (level pixel of the picture's top-left).
pub fn camera(g: &Game, bg: usize) -> (i32, i32) {
    let w = g.wram();
    let r = |a: u32| i32::from(u16::from_le_bytes([w[ram::wram_index(a)], w[ram::wram_index(a) + 1]]));
    (r(CAMERA[bg].0), r(CAMERA[bg].1))
}

/// Share of the on-screen cells (8-px grid over 256x224 from the camera)
/// where the layout decoder gives the same tilemap entry as VRAM, in percent.
pub fn agreement(g: &Game, bg: usize) -> u32 {
    let (cx, cy) = camera(g, bg);
    let (mut ok, mut n) = (0, 0);
    for sy in (0..224).step_by(8) {
        for sx in (0..256).step_by(8) {
            let (x, y) = (cx + sx, cy + sy);
            n += 1;
            ok += u32::from(layout_entry(g, bg, x, y) == Some(g.bg_map_entry(bg, x as u16, y as u16)));
        }
    }
    ok * 100 / n
}

/// `$1F0E`: the boss object (0 = none); with one the OAM build starts at
/// slot `$18` and slots 16..23 are the boss bar.
const BOSS: u32 = 0x7E1F0E;

/// The HUD's OAM slots in a stage, shifted to the wide picture's edges by
/// the margin (so each keeps its inset: X 8 / 24 from the left edge, the
/// boss bar's 232 = 24 from the right). Slots 0..15 are X's bar (0..6, slot
/// 0 the icon, a Zero P1's Z too) and the weapon bar (7..15): the OAM build
/// never writes them (cursor from `$10`), the pause menu leaves them hidden
/// (`Y $E0`). 16..23 are the boss bar while `$1F0E` names a boss. P2's bar:
/// the slots coop_hud put it in this step. Pure.
pub fn hud_slots(wram: &[u8; 0x20000], p2_bar: u128) -> (u128, u128) {
    let boss = wram[ram::wram_index(BOSS)] | wram[ram::wram_index(BOSS + 1)] != 0;
    (crate::display::slots(0, 16) | p2_bar, if boss { crate::display::slots(16, 24) } else { 0 })
}

/// What the margins of the next rendered frame black out, set by
/// [`update_margin_tiles`] after each step: the frame a step renders shows
/// the scroll the NMI at its start uploaded, the one the previous step's
/// game state computed. `all`: both margins, every pixel (no stage on
/// screen: boot, copyright, title, stage select, pause menu, ...).
/// Otherwise `left` / `right` px from each outer edge lie off the stage
/// layout (left of x 0 at a stage's start): only their backdrop pixels go
/// black, so the HUD and anything else drawn there stays. Display only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MarginBlank {
    pub all: bool,
    pub left: u16,
    pub right: u16,
}

impl MarginBlank {
    /// The margins for game state `g` with margin `m`. Pure.
    pub fn for_state(g: &Game, m: u16) -> Self {
        if m == 0 {
            return Self::default();
        }
        let w = g.wram();
        let in_stage = w[ram::wram_index(ram::MODE_D2)] == 4 && w[ram::wram_index(ram::STAGE_PHASE)] != 0;
        // The pause / weapon menu redraws the BGs; `agreement` catches it and
        // any other in-stage scene that is not the layout (weapon get, ...).
        let paused = w[ram::wram_index(ram::PAUSE)] != 0;
        if !in_stage || paused || agreement(g, 0) < 90 {
            return Self { all: true, left: m, right: m };
        }
        let (cx, _) = camera(g, 0);
        let mi = i32::from(m);
        let left = (mi - cx).clamp(0, mi) as u16;
        let right = (cx + 256 + mi - 8192).clamp(0, mi) as u16;
        Self { all: false, left, right }
    }

    /// Black out the margins of a `width` x `height` frame (0x00RRGGBB, the
    /// 256-px picture centred). Off the layout, per line, a pixel is the
    /// backdrop when it has the colour of the line's outermost pixel (no
    /// object or HUD piece reaches the outer edge there: the HUD keeps an
    /// 8-px inset, and objects do not exist left of x 0).
    pub fn apply(self, px: &mut [u32], width: usize, height: usize) {
        let m = width.saturating_sub(256) / 2;
        if m == 0 || (!self.all && self.left == 0 && self.right == 0) {
            return;
        }
        for row in px.chunks_exact_mut(width).take(height) {
            if self.all {
                row[..m].fill(0);
                row[width - m..].fill(0);
                continue;
            }
            let l = usize::from(self.left).min(m);
            if l > 0 {
                let bg = row[0];
                row[..l].iter_mut().filter(|p| **p == bg).for_each(|p| *p = 0);
            }
            let r = usize::from(self.right).min(m);
            if r > 0 {
                let bg = row[width - 1];
                row[width - r..].iter_mut().filter(|p| **p == bg).for_each(|p| *p = 0);
            }
        }
    }
}

/// After each step with widescreen on: give the PPU the stage layout's
/// tiles around the camera for BG1 and BG2 (keyed by level position mod
/// 1024, which is BG scroll space: MMX scrolls each BG by its camera), so
/// the margins show the real stage where the 64-column VRAM ring is stale.
/// Off the layout (left of x 0 at a stage's start) BG1 is blank and BG2 is
/// VRAM's wrap. Only in a stage, and only for a BG whose decoded on-screen cells agree
/// with VRAM (>= 90%); otherwise the margins use VRAM as is. Display only.
pub fn update_margin_tiles(g: &mut Game) {
    let w = g.wram();
    let in_stage = w[ram::wram_index(ram::MODE_D2)] == 4 && w[ram::wram_index(ram::STAGE_PHASE)] != 0;
    let m = i32::from(g.wide_margin());
    g.margin.blank = MarginBlank::for_state(g, g.wide_margin());
    if !in_stage {
        g.set_margin_sprites(Vec::new()); // no stage, no margin objects
    }
    // The HUD to the wide edges (the OAM this step built goes up next).
    let p2_bar = std::mem::take(&mut g.margin.p2_bar);
    let (l, r) = if in_stage { hud_slots(g.wram(), p2_bar) } else { (0, 0) };
    g.set_hud_shift(l, r);
    for bg in 0..2 {
        if !in_stage || agreement(g, bg) < 90 {
            g.set_margin_tiles(bg, None);
            continue;
        }
        let (cx, cy) = camera(g, bg);
        let n = MARGIN_MAP_CELLS;
        let mut cells = vec![0u32; n * n];
        for y in ((cy - 32) & !7..cy + 256).step_by(8) {
            for x in ((cx - m - 32) & !7..cx + 256 + m + 32).step_by(8) {
                let cell = ((y & 1023) / 8) as usize * n + ((x & 1023) / 8) as usize;
                // Off the map both are blank (VRAM's wrap there is some
                // other part of the stage); `MarginBlank` blacks it out.
                cells[cell] = match layout_entry(g, bg, x, y) {
                    Some(e) => 0x1_0000 | u32::from(e),
                    None => 0x1_0000,
                };
            }
        }
        g.set_margin_tiles(bg, Some(&cells));
    }
}

#[cfg(test)]
mod tests {
    use super::MarginBlank;

    const W: usize = 256 + 2 * 16;

    fn frame() -> Vec<u32> {
        // Backdrop 0x404080, a HUD pixel at x 8 and a stage pixel at x 20.
        let mut px = vec![0x40_40_80; W * 2];
        for row in px.chunks_exact_mut(W) {
            row[8] = 0xFF_FF_FF;
            row[20] = 0x00_80_00;
            row[W - 1 - 8] = 0xFF_00_00;
        }
        px
    }

    #[test]
    fn all_blacks_out_both_margins_only() {
        let mut px = frame();
        MarginBlank { all: true, left: 16, right: 16 }.apply(&mut px, W, 2);
        for row in px.chunks_exact(W) {
            assert!(row[..16].iter().chain(&row[W - 16..]).all(|&p| p == 0));
            assert!(row[16..W - 16].iter().all(|&p| p != 0));
        }
    }

    #[test]
    fn off_layout_keeps_hud_and_stage() {
        let mut px = frame();
        MarginBlank { all: false, left: 12, right: 0 }.apply(&mut px, W, 2);
        for row in px.chunks_exact(W) {
            assert!(row[..8].iter().chain(&row[9..12]).all(|&p| p == 0));
            assert_eq!(row[8], 0xFF_FF_FF, "HUD kept");
            assert_eq!(row[12], 0x40_40_80, "on the layout: untouched");
            assert_eq!(row[W - 1], 0x40_40_80, "right side untouched");
        }
    }

    #[test]
    fn nothing_without_a_margin() {
        let mut px = vec![7u32; 256 * 2];
        MarginBlank { all: true, left: 0, right: 0 }.apply(&mut px, 256, 2);
        assert!(px.iter().all(|&p| p == 7));
    }
}
