//! Optional HD replacements of the cartridge's live 8x8 background characters.
//!
//! Tile maps, scrolling, palette animation, priority and collision remain ROM
//! data. A replacement is selected only when its exact native pattern matches.
//! The PPU's visible OBJ mask and original composed colour protect sprites and
//! unusual window/colour-math effects from this display-only compositor.

use crate::{ram, Game};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct StageTile {
    /// Canonical unflipped RGBA tile; side = 8 * pack.render_scale.
    pub rgba: Vec<u8>,
    /// Original CGRAM ramp used when the replacement texture was generated.
    pub source_palette: [u16; 16],
}

#[derive(Debug, Clone)]
pub struct StageSet {
    /// Native BG1/BG2 character base addresses in VRAM words.
    pub chr_base: [u16; 2],
    /// (native character number, palette number, FNV1a64 of raw 4bpp bytes).
    pub tiles: HashMap<(u16, u8, u64), StageTile>,
}

#[derive(Debug, Clone)]
pub struct StagePack {
    pub render_scale: u8,
    pub stages: HashMap<u8, StageSet>,
    pub background_bosses: Vec<BackgroundBoss>,
    pub background_props: Vec<BackgroundProp>,
}

/// A native one-shot actor stamp that subsequently belongs to the stage map.
/// Its exact metatile arrangement selects a fixed source pose without keeping
/// host event state or relying on an enemy that the cartridge already deleted.
#[derive(Debug, Clone)]
pub struct BackgroundProp {
    pub id: String,
    pub stage: u8,
    pub bg: usize,
    /// (offset X, offset Y, native 16x16 metatile number).
    pub cells: Vec<([i16; 2], u16)>,
    pub source_tiles: HashSet<(u16, u8, u64)>,
    pub origin_offset: [i16; 2],
    pub render_scale: u8,
    pub frame: crate::bone_animation::BoneFrame,
    /// Verified native fixed-color subtraction, as used by the Highway wreck.
    pub fixed_subtract: bool,
}

#[derive(Debug, Clone)]
pub struct BackgroundBoss {
    pub id: String,
    pub stage: u8,
    pub object_id: u8,
    pub layout_set: u8,
    pub main_states: Vec<u8>,
    pub bg: usize,
    pub source_tiles: HashSet<(u16, u8, u64)>,
    /// Offset from the native controller's world coordinate to model origin.
    pub origin_offset: [i16; 2],
    /// Fixed native world origin for background geometry whose controller can
    /// detach and move during death (the final Sigma head falls independently).
    pub world_origin: Option<[i16; 2]>,
    /// Palette of the verified active native body, used to carry its native
    /// palette dimming into the independently painted 3D background render.
    pub source_palette: Option<[u16; 128]>,
    pub render_scale: u8,
    pub fps: f32,
    pub frames: Vec<crate::bone_animation::BoneFrame>,
}

impl StagePack {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.render_scale, 1 | 2 | 4 | 8) {
            return Err("stage render_scale must be 1, 2, 4 or 8".into());
        }
        if self.stages.is_empty() {
            return Err("stage pack has no stages".into());
        }
        let side = 8 * usize::from(self.render_scale);
        for (&stage, set) in &self.stages {
            if stage > 0x0c || set.tiles.is_empty() {
                return Err(format!("stage {stage:02x}: invalid id or empty tile set"));
            }
            for (&(number, palette, _), tile) in &set.tiles {
                if number >= 1024
                    || palette >= 8
                    || tile.rgba.len() != side * side * 4
                    || tile.rgba.chunks_exact(4).any(|p| !matches!(p[3], 0 | 255))
                {
                    return Err(format!(
                        "stage {stage:02x}: malformed tile {number}/{palette}"
                    ));
                }
            }
        }
        for boss in &self.background_bosses {
            let set = self
                .stages
                .get(&boss.stage)
                .ok_or("background boss references missing stage")?;
            if boss.bg > 1
                || boss.main_states.is_empty()
                || boss.source_tiles.is_empty()
                || boss.frames.is_empty()
                || !matches!(boss.render_scale, 1 | 2 | 4 | 8)
                || !boss.fps.is_finite()
                || boss.fps <= 0.0
                || boss.fps > 60.0
            {
                return Err(format!("{}: incomplete background boss", boss.id));
            }
            if boss
                .source_tiles
                .iter()
                .any(|key| !set.tiles.contains_key(key))
            {
                return Err(format!("{}: unverified background pattern", boss.id));
            }
            for frame in &boss.frames {
                crate::bone_animation::validate_frame(frame)?;
            }
        }
        for prop in &self.background_props {
            let set = self
                .stages
                .get(&prop.stage)
                .ok_or("background prop references missing stage")?;
            if prop.bg > 1
                || prop.cells.is_empty()
                || prop.cells.len() > 64
                || prop
                    .cells
                    .iter()
                    .any(|(offset, _)| offset.iter().any(|v| *v < 0 || *v > 512 || *v % 16 != 0))
                || prop.source_tiles.is_empty()
                || prop
                    .source_tiles
                    .iter()
                    .any(|key| !set.tiles.contains_key(key))
                || !matches!(prop.render_scale, 1 | 2 | 4 | 8)
            {
                return Err(format!("{}: incomplete background prop", prop.id));
            }
            crate::bone_animation::validate_frame(&prop.frame)?;
        }
        Ok(())
    }
}

impl Game {
    pub fn set_stage_pack(&mut self, pack: StagePack) -> Result<(), String> {
        pack.validate()?;
        self.stage_pack = Some(Arc::new(pack));
        self.emu.set_line_record(true);
        self.emu.set_obj_coverage(true);
        Ok(())
    }

    /// Inspect the native-pattern selection of the current rendered frame.
    /// This does not modify emulator state or presentation pixels.
    pub fn stage_art_report(&self) -> StageReport {
        self.stage_art_report
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct StageReport {
    pub stage: u8,
    pub native_background_pixels: usize,
    pub replaced_background_pixels: usize,
    pub missing_pattern_pixels: usize,
    pub protected_sprite_pixels: usize,
    pub protected_composition_pixels: usize,
    pub suppressed_boss_pixels: usize,
    pub background_boss_pixels: usize,
    pub suppressed_prop_pixels: usize,
    pub background_prop_pixels: usize,
}

/// Stable native character fingerprint; changing graphics DMA never selects
/// an old replacement with the same numeric tile ID.
pub fn pattern_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

fn pattern(game: &Game, base: u16, tile: u16) -> ([u8; 32], u64) {
    let vram = game.vram();
    let mut bytes = [0; 32];
    let first = usize::from(base.wrapping_add(tile * 16));
    for i in 0..16 {
        bytes[i * 2..i * 2 + 2].copy_from_slice(&vram[(first + i) & 0x7fff].to_le_bytes());
    }
    let hash = pattern_hash(&bytes);
    (bytes, hash)
}

fn color_index(raw: &[u8; 32], x: usize, y: usize) -> usize {
    let bit = 7 - x;
    usize::from((raw[y * 2] >> bit) & 1)
        | (usize::from((raw[y * 2 + 1] >> bit) & 1) << 1)
        | (usize::from((raw[16 + y * 2] >> bit) & 1) << 2)
        | (usize::from((raw[17 + y * 2] >> bit) & 1) << 3)
}

fn native_rgb(word: u16, brightness: u8) -> [i32; 3] {
    [0, 5, 10].map(|shift| {
        (f64::from((word >> shift) & 31) * f64::from(brightness) * 255.0 / (31.0 * 15.0))
            .round_ties_even() as i32
    })
}

struct Sample {
    key: (u16, u8, u64),
    x: usize,
    y: usize,
    rgb: [i32; 3],
    color_index: usize,
    native_color: u16,
    flip: [bool; 2],
    priority: u8,
}

fn sample(
    game: &Game,
    set: &StageSet,
    bg: usize,
    sx: i32,
    sy: usize,
    line: &mmx_snes9x::api::LineRegs,
    cgram: &[u16; 256],
    cache: Option<&mut [Option<([u8; 32], u64)>]>,
) -> Option<Sample> {
    if line.main & (1 << bg) == 0 {
        return None;
    }
    let x = sx.wrapping_add(i32::from(line.h_scroll[bg])) as u16;
    let y = (sy as u16 + 1).wrapping_add(line.v_scroll[bg]);
    let entry = if (0..256).contains(&sx) {
        game.bg_map_entry(bg, x, y)
    } else {
        // The ordinary PPU uses the host's complete native layout in margins,
        // because its streamed VRAM ring does not extend to wide screen edges.
        let (cx, cy) = crate::widescreen::camera(game, bg);
        crate::widescreen::layout_entry(game, bg, cx + sx, cy + sy as i32 + 1).unwrap_or_else(
            || {
                if bg == 0 {
                    0
                } else {
                    game.bg_map_entry(bg, x, y)
                }
            },
        )
    };
    let number = entry & 1023;
    let palette = ((entry >> 10) & 7) as u8;
    let at = bg * 1024 + usize::from(number);
    let (bytes, hash) = match cache {
        Some(cache) => *cache[at].get_or_insert_with(|| pattern(game, set.chr_base[bg], number)),
        None => pattern(game, set.chr_base[bg], number),
    };
    let tx = if entry & 0x4000 != 0 {
        7 - usize::from(x & 7)
    } else {
        usize::from(x & 7)
    };
    let ty = if entry & 0x8000 != 0 {
        7 - usize::from(y & 7)
    } else {
        usize::from(y & 7)
    };
    let index = color_index(&bytes, tx, ty);
    if index == 0 {
        return None;
    }
    let color = cgram[usize::from(palette) * 16 + index];
    Some(Sample {
        key: (number, palette, hash),
        x: tx,
        y: ty,
        rgb: native_rgb(color, line.brightness),
        color_index: index,
        native_color: color,
        flip: [entry & 0x4000 != 0, entry & 0x8000 != 0],
        priority: if entry & 0x2000 != 0 {
            6 - bg as u8
        } else {
            2 - bg as u8
        },
    })
}

fn active(game: &Game) -> Option<(Arc<StagePack>, u8)> {
    let w = game.wram();
    if w[ram::wram_index(ram::MODE_D2)] != 4
        || w[ram::wram_index(ram::PAUSE)] != 0
        || w[ram::wram_index(ram::STAGE_PHASE)] == 0
    {
        return None;
    }
    let stage = w[ram::wram_index(ram::LEVEL_ID)];
    let pack = game.stage_pack.as_ref()?.clone();
    pack.stages.contains_key(&stage).then_some((pack, stage))
}

/// BG3 is the ROM's 2bpp text/overlay layer in these Mode-1 stages.
fn bg3_opaque(game: &Game, line: &mmx_snes9x::api::LineRegs, sx: i32, sy: usize) -> bool {
    if line.main & 4 == 0 {
        return false;
    }
    let x = sx.wrapping_add(i32::from(line.h_scroll[2])) as u16;
    let y = (sy as u16 + 1).wrapping_add(line.v_scroll[2]);
    let entry = game.bg_map_entry(2, x, y);
    let tx = if entry & 0x4000 != 0 {
        7 - (x & 7)
    } else {
        x & 7
    };
    let ty = if entry & 0x8000 != 0 {
        7 - (y & 7)
    } else {
        y & 7
    };
    let word = game.vram()[((entry & 1023) as usize * 8 + ty as usize) & 0x7fff];
    ((word >> (7 - tx)) & 1) | ((word >> (15 - tx)) & 1) != 0
}

fn background_sample(game: &Game, sx: i32, sy: usize) -> Option<(Sample, u8)> {
    let w = game.wram();
    if w[ram::wram_index(ram::MODE_D2)] != 4 || w[ram::wram_index(ram::PAUSE)] != 0 {
        return None;
    }
    let line = game.line_regs().get(sy)?;
    if line.mode != 1
        || line.forced_blank
        || line.brightness == 0
        || line.main & 0x08 != 0
        || line.sub != 0
        || line.fixed_color != 0
    {
        return None;
    }
    if bg3_opaque(game, line, sx, sy) {
        return None;
    }
    let stage = w[ram::wram_index(ram::LEVEL_ID)];
    let fallback = StageSet {
        chr_base: [4096; 2],
        tiles: HashMap::new(),
    };
    let set = game
        .stage_pack
        .as_ref()
        .and_then(|p| p.stages.get(&stage))
        .unwrap_or(&fallback);
    let cgram = game.cgram();
    let a = sample(game, set, 0, sx, sy, line, &cgram, None);
    let b = sample(game, set, 1, sx, sy, line, &cgram, None);
    let sample = match (a, b) {
        (Some(a), Some(b)) => {
            if a.priority >= b.priority {
                a
            } else {
                b
            }
        }
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => Sample {
            key: (0, 0, 0),
            x: 0,
            y: 0,
            rgb: native_rgb(line.backdrop, line.brightness),
            color_index: 0,
            native_color: line.backdrop,
            flip: [false; 2],
            priority: 0,
        },
    };
    Some((sample, line.brightness))
}

/// Logical SNES coordinates (negative X extends into the left wide margin).
/// Returns native RGB and the lowest OBJ priority that can beat this Mode-1
/// background: 3 for a high-priority BG and 2 for a low-priority BG.
pub(crate) fn native_background_pixel(game: &Game, sx: i32, sy: usize) -> Option<(u32, u8)> {
    let (s, _) = background_sample(game, sx, sy)?;
    Some((
        ((s.rgb[0] as u32) << 16) | ((s.rgb[1] as u32) << 8) | s.rgb[2] as u32,
        if s.priority >= 5 {
            3
        } else if s.priority == 0 {
            0
        } else {
            2
        },
    ))
}

/// Sub-coordinates are output framebuffer pixels within one source game
/// pixel. Native pixels are returned if a registered HD pattern is absent.
pub(crate) fn hd_background_pixel(
    game: &Game,
    sx: i32,
    sy: usize,
    sub_x: usize,
    sub_y: usize,
) -> Option<u32> {
    let (s, brightness) = background_sample(game, sx, sy)?;
    let native = ((s.rgb[0] as u32) << 16) | ((s.rgb[1] as u32) << 8) | s.rgb[2] as u32;
    let Some((pack, stage)) = active(game) else {
        return Some(native);
    };
    let Some(tile) = pack.stages[&stage].tiles.get(&s.key) else {
        return Some(native);
    };
    let source_scale = usize::from(pack.render_scale);
    let output_scale = usize::from(game.video.scale);
    if output_scale < source_scale || sub_x >= output_scale || sub_y >= output_scale {
        return None;
    }
    let factor = output_scale / source_scale;
    let ox = if s.flip[0] {
        source_scale - 1 - sub_x / factor
    } else {
        sub_x / factor
    };
    let oy = if s.flip[1] {
        source_scale - 1 - sub_y / factor
    } else {
        sub_y / factor
    };
    let at = ((s.y * source_scale + oy) * (8 * source_scale) + s.x * source_scale + ox) * 4;
    if tile.rgba[at + 3] == 0 {
        return Some(native);
    }
    let original = native_rgb(tile.source_palette[s.color_index], 15);
    let live = native_rgb(s.native_color, 15);
    let rgb: [u32; 3] = std::array::from_fn(|c| {
        let value = (i32::from(tile.rgba[at + c]) + live[c] - original[c]).clamp(0, 255) as u32;
        (value * u32::from(brightness) + 7) / 15
    });
    Some((rgb[0] << 16) | (rgb[1] << 8) | rgb[2])
}

fn visit(
    game: &Game,
    set: &StageSet,
    mut callback: impl FnMut(usize, usize, &Sample, &StageTile, u8),
    report: &mut StageReport,
) {
    let scale = usize::from(game.video.scale);
    let width = game.video.width / scale;
    let height = game.video.height / scale;
    let margin = (width.saturating_sub(256) / 2) as i32;
    let mut cache = vec![None; 2048];
    let front = game.emu.obj_front();
    let cgram = game.cgram();
    for sy in 0..height {
        let Some(line) = game.line_regs().get(sy) else {
            continue;
        };
        // Preserve native BG3 text separately. Other modes retain the PPU image.
        if line.mode != 1 || line.forced_blank || line.brightness == 0 || line.main & 0x08 != 0 {
            continue;
        }
        for screen_x in 0..width {
            let sx = screen_x as i32 - margin;
            if bg3_opaque(game, line, sx, sy) {
                report.protected_composition_pixels += 1;
                continue;
            }
            if (0..256).contains(&sx)
                && front
                    .and_then(|f| f.get(sy * 256 + sx as usize))
                    .is_some_and(|&o| o != mmx_snes9x::api::OBJ_COVERAGE_NONE)
            {
                report.protected_sprite_pixels += 1;
                continue;
            }
            let a = sample(game, set, 0, sx, sy, line, &cgram, Some(&mut cache));
            let b = sample(game, set, 1, sx, sy, line, &cgram, Some(&mut cache));
            let sample = match (a, b) {
                (Some(a), Some(b)) => {
                    if a.priority >= b.priority {
                        a
                    } else {
                        b
                    }
                }
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => continue,
            };
            report.native_background_pixels += 1;
            // Exact source-colour agreement also protects wide-margin sprites,
            // colour windows and HDMA palette writes not in the final CGRAM.
            let pixel = game.video.pixels[(sy * scale) * game.video.width + screen_x * scale];
            let rgb = [(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8];
            if rgb
                .into_iter()
                .zip(sample.rgb)
                .any(|(v, expected)| (i32::from(v) - expected).abs() > 1)
            {
                report.protected_composition_pixels += 1;
                continue;
            }
            let Some(tile) = set.tiles.get(&sample.key) else {
                report.missing_pattern_pixels += 1;
                continue;
            };
            report.replaced_background_pixels += 1;
            callback(screen_x, sy, &sample, tile, line.brightness);
        }
    }
}

pub(crate) fn draw(game: &mut Game) {
    let Some((pack, stage)) = active(game) else {
        game.stage_art_report = StageReport::default();
        return;
    };
    let backgrounds = active_backgrounds(game, &pack, stage);
    let props = active_props(game, &pack, stage);
    let original = (!backgrounds.is_empty() || !props.is_empty()).then(|| {
        (
            game.video.pixels.clone(),
            game.video.width,
            usize::from(game.video.scale),
        )
    });
    let source_scale = usize::from(pack.render_scale);
    let output_scale = usize::from(
        backgrounds
            .iter()
            .map(|(index, _)| pack.background_bosses[*index].render_scale)
            .max()
            .unwrap_or(1)
            .max(
                props
                    .iter()
                    .map(|(index, _)| pack.background_props[*index].render_scale)
                    .max()
                    .unwrap_or(1),
            )
            .max(pack.render_scale)
            .max(game.video.scale),
    );
    // Build references before upscaling; visit only reads the original PPU
    // image and can therefore reject every non-background composed pixel.
    let mut samples = Vec::new();
    let mut report = StageReport {
        stage,
        ..StageReport::default()
    };
    visit(
        game,
        &pack.stages[&stage],
        |x, y, s, _, b| {
            samples.push((
                x,
                y,
                s.x,
                s.y,
                s.flip,
                s.key,
                s.color_index,
                s.native_color,
                b,
            ));
        },
        &mut report,
    );
    game.stage_art_report = report;
    game.video.upscale(output_scale as u8);
    let side = 8 * source_scale;
    let factor = output_scale / source_scale;
    for (x, y, tx, ty, flip, key, color_index, native_color, brightness) in samples {
        let tile = &pack.stages[&stage].tiles[&key];
        let original_ramp = native_rgb(tile.source_palette[color_index], 15);
        let live_ramp = native_rgb(native_color, 15);
        for oy in 0..output_scale {
            for ox in 0..output_scale {
                let dx = if flip[0] {
                    source_scale - 1 - ox / factor
                } else {
                    ox / factor
                };
                let dy = if flip[1] {
                    source_scale - 1 - oy / factor
                } else {
                    oy / factor
                };
                let p = ((ty * source_scale + dy) * side + tx * source_scale + dx) * 4;
                if tile.rgba[p + 3] == 0 {
                    continue;
                }
                let rgb: [u32; 3] = std::array::from_fn(|channel| {
                    let value = (i32::from(tile.rgba[p + channel]) + live_ramp[channel]
                        - original_ramp[channel])
                        .clamp(0, 255) as u32;
                    (value * u32::from(brightness) + 7) / 15
                });
                let at = (y * output_scale + oy) * game.video.width + x * output_scale + ox;
                game.video.pixels[at] = (rgb[0] << 16) | (rgb[1] << 8) | rgb[2];
            }
        }
    }
    if let Some((pixels, width, scale)) = original {
        for (index, origin) in backgrounds {
            draw_background(
                game,
                &pack,
                &pack.background_bosses[index],
                origin,
                &pixels,
                width,
                scale,
            );
        }
        for (index, anchor) in props {
            draw_prop(
                game,
                &pack,
                &pack.background_props[index],
                anchor,
                &pixels,
                width,
                scale,
            );
        }
    }
}

fn metatile(game: &Game, bg: usize, x: i32, y: i32) -> Option<u16> {
    if !(0..8192).contains(&x) || !(0..8192).contains(&y) {
        return None;
    }
    let (x, y) = (x as usize, y as usize);
    let w = game.wram();
    let screen = usize::from(w[[0xe800, 0xec00][bg] + (y >> 8) * 32 + (x >> 8)]);
    let at = ([0x2000, 0xa600][bg] + screen * 512 + ((y >> 4) & 15) * 32 + ((x >> 4) & 15) * 2)
        & 0x1ffff;
    Some(u16::from_le_bytes([w[at], w[(at + 1) & 0x1ffff]]))
}

fn active_props(game: &Game, pack: &StagePack, stage: u8) -> Vec<(usize, [i32; 2])> {
    let mut result = Vec::new();
    let width = game.video.width / usize::from(game.video.scale);
    let height = game.video.height / usize::from(game.video.scale);
    let margin = width.saturating_sub(256) / 2;
    for (index, prop) in pack
        .background_props
        .iter()
        .enumerate()
        .filter(|(_, p)| p.stage == stage)
    {
        let (cx, cy) = crate::widescreen::camera(game, prop.bg);
        let (first_offset, first_map) = prop.cells[0];
        let padding =
            i32::from(prop.frame.width.max(prop.frame.height)) / i32::from(prop.render_scale) + 32;
        let mut verified_patterns = HashMap::new();
        for y in ((cy - padding).max(0) / 16)..=((cy + height as i32 + padding).min(8191) / 16) {
            for x in ((cx - margin as i32 - padding).max(0) / 16)
                ..=((cx + width as i32 - margin as i32 + padding).min(8191) / 16)
            {
                if metatile(game, prop.bg, x * 16, y * 16) != Some(first_map) {
                    continue;
                }
                let anchor = [
                    x * 16 - i32::from(first_offset[0]),
                    y * 16 - i32::from(first_offset[1]),
                ];
                let exact = prop.cells.iter().all(|(offset, map)| {
                    let at = [
                        anchor[0] + i32::from(offset[0]),
                        anchor[1] + i32::from(offset[1]),
                    ];
                    if metatile(game, prop.bg, at[0], at[1]) != Some(*map) {
                        return false;
                    }
                    for dy in [0, 8] {
                        for dx in [0, 8] {
                            let Some(entry) = crate::widescreen::layout_entry(
                                game,
                                prop.bg,
                                at[0] + dx,
                                at[1] + dy,
                            ) else {
                                return false;
                            };
                            let tile = entry & 1023;
                            let palette = ((entry >> 10) & 7) as u8;
                            let (nonempty, hash) =
                                *verified_patterns.entry(tile).or_insert_with(|| {
                                    let (raw, hash) =
                                        pattern(game, pack.stages[&stage].chr_base[prop.bg], tile);
                                    (raw.iter().any(|&v| v != 0), hash)
                                });
                            if nonempty && !prop.source_tiles.contains(&(tile, palette, hash)) {
                                return false;
                            }
                        }
                    }
                    true
                });
                if exact {
                    result.push((index, anchor));
                }
            }
        }
    }
    result
}

fn draw_prop(
    game: &mut Game,
    pack: &StagePack,
    prop: &BackgroundProp,
    anchor: [i32; 2],
    original: &[u32],
    original_width: usize,
    original_scale: usize,
) {
    let scale = usize::from(game.video.scale);
    let width = game.video.width / scale;
    let height = game.video.height / scale;
    let margin = (width.saturating_sub(256) / 2) as i32;
    let (cx, cy) = crate::widescreen::camera(game, prop.bg);
    let frame = &prop.frame;
    let factor = scale / usize::from(prop.render_scale);
    let origin = [
        anchor[0] + i32::from(prop.origin_offset[0]),
        anchor[1] + i32::from(prop.origin_offset[1]),
    ];
    let left = (origin[0] - cx + margin) * scale as i32 - i32::from(frame.pivot[0]) * factor as i32;
    let top = (origin[1] - cy) * scale as i32 - i32::from(frame.pivot[1]) * factor as i32;
    let set = &pack.stages[&prop.stage];
    let cgram = game.cgram();
    let mut cache = vec![None; 2048];
    let mut allowed = vec![false; width * height];
    let suppressed_before = game.stage_art_report.suppressed_prop_pixels;
    let in_stamp = |wx: i32, wy: i32| {
        prop.cells.iter().any(|(offset, _)| {
            let x = anchor[0] + i32::from(offset[0]);
            let y = anchor[1] + i32::from(offset[1]);
            (x..x + 16).contains(&wx) && (y..y + 16).contains(&wy)
        })
    };
    for sy in 0..height {
        let Some(line) = game.line_regs().get(sy).copied() else {
            continue;
        };
        if line.mode != 1
            || line.main & (1 << prop.bg) == 0
            || line.forced_blank
            || line.brightness == 0
            || line.sub != 0
        {
            continue;
        }
        for screen_x in 0..width {
            let sx = screen_x as i32 - margin;
            if bg3_opaque(game, &line, sx, sy)
                || ((0..256).contains(&sx)
                    && game
                        .emu
                        .obj_front()
                        .and_then(|f| f.get(sy * 256 + sx as usize))
                        .is_some_and(|&o| o != mmx_snes9x::api::OBJ_COVERAGE_NONE))
            {
                continue;
            }
            let front = sample(game, set, prop.bg, sx, sy, &line, &cgram, Some(&mut cache));
            let corpse = front.as_ref().is_some_and(|s| {
                prop.source_tiles.contains(&s.key) && in_stamp(cx + sx, cy + sy as i32 + 1)
            });
            // Other terrain keeps its native priority, including the bridge.
            if front.is_some() && !corpse {
                continue;
            }
            let back = sample(
                game,
                set,
                1 - prop.bg,
                sx,
                sy,
                &line,
                &cgram,
                Some(&mut cache),
            );
            let expected = if corpse {
                front.as_ref()
            } else {
                back.as_ref()
            };
            let layer = if corpse { prop.bg } else { 1 - prop.bg };
            let fixed = if line.math & (1 << layer) != 0 {
                native_rgb(line.fixed_color, 15)
            } else {
                [0; 3]
            };
            let full = native_rgb(expected.map_or(line.backdrop, |s| s.native_color), 15);
            let composed: [i32; 3] = std::array::from_fn(|c| {
                let value = if prop.fixed_subtract {
                    (full[c] - fixed[c]).max(0)
                } else {
                    (full[c] + fixed[c]).min(255)
                };
                (value * i32::from(line.brightness) + 7) / 15
            });
            let native =
                original[(sy * original_scale) * original_width + screen_x * original_scale];
            if [(native >> 16) as u8, (native >> 8) as u8, native as u8]
                .into_iter()
                .zip(composed)
                .any(|(a, b)| (i32::from(a) - b).abs() > 2)
            {
                continue;
            }
            allowed[sy * width + screen_x] = true;
            if !corpse {
                continue;
            }
            // Expose the actual underlying layer, using its registered HD tile.
            for oy in 0..scale {
                for ox in 0..scale {
                    let color = if let Some(ref back) = back {
                        let rgb = if let Some(tile) = set.tiles.get(&back.key) {
                            let source_scale = usize::from(pack.render_scale);
                            let r = scale / source_scale;
                            let dx = if back.flip[0] {
                                source_scale - 1 - ox / r
                            } else {
                                ox / r
                            };
                            let dy = if back.flip[1] {
                                source_scale - 1 - oy / r
                            } else {
                                oy / r
                            };
                            let p = ((back.y * source_scale + dy) * 8 * source_scale
                                + back.x * source_scale
                                + dx)
                                * 4;
                            let reference = native_rgb(tile.source_palette[back.color_index], 15);
                            let live = native_rgb(back.native_color, 15);
                            std::array::from_fn(|c| {
                                (i32::from(tile.rgba[p + c]) + live[c] - reference[c]).clamp(0, 255)
                            })
                        } else {
                            native_rgb(back.native_color, 15)
                        };
                        rgb
                    } else {
                        native_rgb(line.backdrop, 15)
                    };
                    let rgb: [u32; 3] =
                        color.map(|v| ((v * i32::from(line.brightness) + 7) / 15) as u32);
                    game.video.pixels
                        [(sy * scale + oy) * game.video.width + screen_x * scale + ox] =
                        (rgb[0] << 16) | (rgb[1] << 8) | rgb[2];
                }
            }
            game.stage_art_report.suppressed_prop_pixels += 1;
        }
    }
    // WRAM's stage edit can precede its completed-frame tilemap DMA. Wait
    // until actual native corpse pixels have appeared before showing the prop.
    if game.stage_art_report.suppressed_prop_pixels == suppressed_before {
        return;
    }
    for y in 0..usize::from(frame.height) * factor {
        let dy = top + y as i32;
        if dy < 0 || dy >= game.video.height as i32 {
            continue;
        }
        let line = game.line_regs()[dy as usize / scale];
        let fixed = if line.math & (1 << prop.bg) != 0 {
            native_rgb(line.fixed_color, 15)
        } else {
            [0; 3]
        };
        for x in 0..usize::from(frame.width) * factor {
            let dx = left + x as i32;
            if dx < 0
                || dx >= game.video.width as i32
                || !allowed[(dy as usize / scale) * width + dx as usize / scale]
            {
                continue;
            }
            let p = ((y / factor) * usize::from(frame.width) + x / factor) * 4;
            if frame.rgba[p + 3] == 0 {
                continue;
            }
            let rgb: [u32; 3] = std::array::from_fn(|c| {
                let v = if prop.fixed_subtract {
                    (i32::from(frame.rgba[p + c]) - fixed[c]).max(0)
                } else {
                    (i32::from(frame.rgba[p + c]) + fixed[c]).min(255)
                };
                ((v * i32::from(line.brightness) + 7) / 15) as u32
            });
            game.video.pixels[dy as usize * game.video.width + dx as usize] =
                (rgb[0] << 16) | (rgb[1] << 8) | rgb[2];
            game.stage_art_report.background_prop_pixels += 1;
        }
    }
}

fn active_backgrounds(game: &Game, pack: &StagePack, stage: u8) -> Vec<(usize, [i32; 2])> {
    let w = game.wram();
    let mut result = Vec::new();
    for (index, boss) in pack
        .background_bosses
        .iter()
        .enumerate()
        .filter(|(_, b)| b.stage == stage)
    {
        for base in (0xe68..0x1228).step_by(0x40) {
            if w[base] != 0
                && w[base + 10] == boss.object_id
                && w[base + 0x16] == boss.layout_set
                && boss.main_states.contains(&w[base + 1])
            {
                let word = |offset| {
                    i32::from(u16::from_le_bytes([w[base + offset], w[base + offset + 1]]))
                };
                let origin = boss.world_origin.map(|p| p.map(i32::from)).unwrap_or([
                    word(5) + i32::from(boss.origin_offset[0]),
                    word(8) + i32::from(boss.origin_offset[1]),
                ]);
                result.push((index, origin));
                break;
            }
        }
    }
    result
}

fn draw_background(
    game: &mut Game,
    pack: &StagePack,
    boss: &BackgroundBoss,
    origin: [i32; 2],
    original: &[u32],
    original_width: usize,
    original_scale: usize,
) {
    let set = &pack.stages[&boss.stage];
    let scale = usize::from(game.video.scale);
    let width = game.video.width / scale;
    let height = game.video.height / scale;
    let margin = (width.saturating_sub(256) / 2) as i32;
    let mut cache = vec![None; 2048];
    let cgram = game.cgram();
    let luma = |c: u16| -> u64 {
        u64::from(c & 31) * 54 + u64::from((c >> 5) & 31) * 183 + u64::from((c >> 10) & 31) * 19
    };
    let mut reference_luma = 0u64;
    let mut live_luma = 0u64;
    let mut clear = Vec::new();
    let mut allowed = vec![false; width * height];
    for sy in 0..height {
        let Some(line) = game.line_regs().get(sy) else {
            continue;
        };
        if line.mode != 1
            || line.main & (1 << boss.bg) == 0
            || line.forced_blank
            || line.brightness == 0
            || line.sub != 0
        {
            continue;
        }
        for screen_x in 0..width {
            let sx = screen_x as i32 - margin;
            if bg3_opaque(game, line, sx, sy) {
                continue;
            }
            if (0..256).contains(&sx)
                && game
                    .emu
                    .obj_front()
                    .and_then(|v| v.get(sy * 256 + sx as usize))
                    .is_some_and(|&v| v != mmx_snes9x::api::OBJ_COVERAGE_NONE)
            {
                continue;
            }
            // The torso belongs behind BG1 terrain and all native OBJ parts.
            let fg = sample(
                game,
                set,
                1 - boss.bg,
                sx,
                sy,
                line,
                &cgram,
                Some(&mut cache),
            );
            if fg.is_some() {
                continue;
            }
            allowed[sy * width + screen_x] = true;
            let Some(body) = sample(game, set, boss.bg, sx, sy, line, &cgram, Some(&mut cache))
            else {
                continue;
            };
            if !boss.source_tiles.contains(&body.key) {
                continue;
            }
            let native =
                original[(sy * original_scale) * original_width + screen_x * original_scale];
            let rgb = [(native >> 16) as u8, (native >> 8) as u8, native as u8];
            let fixed = if line.math & (1 << boss.bg) != 0 {
                native_rgb(line.fixed_color, 15)
            } else {
                [0; 3]
            };
            // Final Sigma's original death uses fixed-color addition. Admit
            // it only where the actual native composed pixel proves that
            // equation; subtract/half/window cases retain native composition.
            let native_full = native_rgb(body.native_color, 15);
            let composed: [i32; 3] = std::array::from_fn(|c| {
                ((native_full[c] + fixed[c]).min(255) * i32::from(line.brightness) + 7) / 15
            });
            if rgb
                .into_iter()
                .zip(composed)
                .any(|(a, b)| (i32::from(a) - b).abs() > 2)
            {
                allowed[sy * width + screen_x] = false;
                continue;
            }
            if let Some(source) = boss.source_palette.as_ref() {
                reference_luma += luma(source[usize::from(body.key.1) * 16 + body.color_index]);
                live_luma += luma(body.native_color);
            }
            let mut back = native_rgb(line.backdrop, 15);
            if line.math & 32 != 0 {
                let fixed = native_rgb(line.fixed_color, 15);
                for c in 0..3 {
                    back[c] = (back[c] + fixed[c]).min(255);
                }
            }
            for c in &mut back {
                *c = (*c * i32::from(line.brightness) + 7) / 15;
            }
            let color = ((back[0] as u32) << 16) | ((back[1] as u32) << 8) | back[2] as u32;
            clear.push((screen_x, sy, color));
        }
    }
    let color_gain = if reference_luma == 0 {
        1.0
    } else {
        (live_luma as f32 / reference_luma as f32).clamp(0.0, 4.0)
    };
    for (x, y, color) in clear {
        for oy in 0..scale {
            for ox in 0..scale {
                game.video.pixels[(y * scale + oy) * game.video.width + x * scale + ox] = color;
            }
        }
        game.stage_art_report.suppressed_boss_pixels += 1;
    }
    let index =
        (game.frame_count() as f64 * f64::from(boss.fps) / game.fps()) as usize % boss.frames.len();
    let frame = &boss.frames[index];
    let source_scale = usize::from(boss.render_scale);
    let factor = scale / source_scale;
    let (camera_x, camera_y) = crate::widescreen::camera(game, 0);
    let left =
        (origin[0] - camera_x + margin) * scale as i32 - i32::from(frame.pivot[0]) * factor as i32;
    let top = (origin[1] - camera_y) * scale as i32 - i32::from(frame.pivot[1]) * factor as i32;
    for y in 0..usize::from(frame.height) * factor {
        let dy = top + y as i32;
        if dy < 0 || dy >= game.video.height as i32 {
            continue;
        }
        let line = game.line_regs().get(dy as usize / scale);
        let brightness = line.map_or(0, |l| l.brightness);
        let fixed = line
            .filter(|l| l.math & (1 << boss.bg) != 0)
            .map_or([0; 3], |l| native_rgb(l.fixed_color, 15));
        for x in 0..usize::from(frame.width) * factor {
            let dx = left + x as i32;
            if dx < 0 || dx >= game.video.width as i32 {
                continue;
            }
            if !allowed[(dy as usize / scale) * width + dx as usize / scale] {
                continue;
            }
            let p = ((y / factor) * usize::from(frame.width) + x / factor) * 4;
            let alpha = u32::from(frame.rgba[p + 3]);
            if alpha == 0 {
                continue;
            }
            let rgb: [u32; 3] = std::array::from_fn(|c| {
                let full = ((f32::from(frame.rgba[p + c]) * color_gain).round() as i32 + fixed[c])
                    .clamp(0, 255);
                ((full * i32::from(brightness) + 7) / 15) as u32
            });
            let color = (rgb[0] << 16) | (rgb[1] << 8) | rgb[2];
            let at = dy as usize * game.video.width + dx as usize;
            if alpha == 255 {
                game.video.pixels[at] = color;
            } else {
                let before = game.video.pixels[at];
                game.video.pixels[at] = [16, 8, 0].into_iter().fold(0, |acc, s| {
                    acc | (((((color >> s) & 255) * alpha + ((before >> s) & 255) * (255 - alpha))
                        / 255)
                        << s)
                });
            }
            game.stage_art_report.background_boss_pixels += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pattern_identity_and_bitplanes() {
        assert_eq!(pattern_hash(&[0; 32]), 0x0c8210784d8af5a5);
        let mut data = [0; 32];
        data[0] = 0x80;
        data[1] = 0x40;
        data[16] = 0x20;
        data[17] = 0x10;
        assert_eq!(
            (0..8).map(|x| color_index(&data, x, 0)).collect::<Vec<_>>(),
            [1, 2, 4, 8, 0, 0, 0, 0]
        );
        assert_ne!(pattern_hash(&data), pattern_hash(&[0; 32]));
    }
}
