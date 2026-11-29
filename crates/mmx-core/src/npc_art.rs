//! Optional art for ROM-controlled enemies and bosses. No NPC becomes a player.
//!
//! Bindings use the object pool, native object ID, stage, graphics set and
//! animation frame/state. Missing poses retain cartridge art. Native object
//! emitters supply exact OAM ownership; rendering never writes emulated memory.

use crate::bone_animation::BoneSheet;
use crate::ram::{self, wram_index as ix};
use crate::Game;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pool {
    Enemy,
    Projectile,
    Object,
    Effect,
    /// The cartridge's reserved occupied Ride Armor object; P1 remains separate.
    /// This is a display binding, not an added playable character.
    PlayerMachine,
}

impl Pool {
    pub fn id(self) -> &'static str {
        match self {
            Self::Enemy => "enemy",
            Self::Projectile => "projectile",
            Self::Object => "object",
            Self::Effect => "effect",
            Self::PlayerMachine => "player_machine",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "enemy" => Some(Self::Enemy),
            "projectile" => Some(Self::Projectile),
            "object" => Some(Self::Object),
            "effect" => Some(Self::Effect),
            "player_machine" => Some(Self::PlayerMachine),
            _ => None,
        }
    }
}

fn pool(base: u16) -> Option<Pool> {
    if base == 0x0e18 {
        Some(Pool::PlayerMachine)
    } else if (0x0E68..0x1228).contains(&base) && (base - 0x0E68).is_multiple_of(0x40) {
        Some(Pool::Enemy)
    } else if (0x1228..0x1428).contains(&base) && (base - 0x1228).is_multiple_of(0x40) {
        Some(Pool::Projectile)
    } else if ((0x1428..0x1628).contains(&base) && (base - 0x1428).is_multiple_of(0x40))
        || ((0x1628..0x1928).contains(&base) && (base - 0x1628).is_multiple_of(0x30))
    {
        Some(Pool::Object)
    } else if (0x1928..0x1D08).contains(&base) && (base - 0x1928).is_multiple_of(0x20) {
        Some(Pool::Effect)
    } else {
        None
    }
}

fn machinery_eligible(stage: u8, id: u8, set: u8, player_action: u8) -> bool {
    stage == 8
        && set == 0x4a
        && (matches!(id, 0x00 | 0x08) || (matches!(id, 0x40 | 0x48) && player_action == 0x2c))
}

#[derive(Debug, Clone)]
pub struct Motion {
    /// Raw +$17 & $7F pose numbers. Empty permits every pose.
    pub frames: Vec<u8>,
    /// Native +$01, +$02, +$03 state bytes; None is a wildcard.
    pub states: [Option<u8>; 3],
    pub clip: String,
    /// Optional absolute game-pixel offset overriding the entry anchor.
    pub origin_offset: Option<[i16; 2]>,
    /// Optional native erasure rectangle [left,top,right,bottom], in game
    /// pixels relative to the original emitter. Keeps surrounding native FX.
    pub native_bounds: Option<[i16; 4]>,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub stages: Vec<u8>,
    pub pool: Pool,
    pub object_ids: Vec<u8>,
    /// Native +$16 layout set, distinct from the compressed graphics ID.
    pub graphics_sets: Vec<u8>,
    /// Optional native +$0B subtype. For final Sigma hands, 0=right,128=left.
    pub subtypes: Vec<u8>,
    /// Direction of the unmirrored native layout (+$11 bit 6 clear).
    pub native_faces_right: bool,
    /// Game pixels added to the ROM emitter's origin. Pivots are source pixels.
    pub origin_offset: [i16; 2],
    pub motions: Vec<Motion>,
    pub sheet: BoneSheet,
}

#[derive(Debug, Clone, Default)]
pub struct NpcPack {
    pub entries: Vec<Entry>,
}

impl Entry {
    fn matches(&self, o: &Observation) -> bool {
        self.pool == o.pool
            && self.stages.contains(&o.stage)
            && self.object_ids.contains(&o.id)
            && (self.subtypes.is_empty() || self.subtypes.contains(&o.subtype))
            && (self.graphics_sets.is_empty() || self.graphics_sets.contains(&o.graphics_set))
    }

    fn motion(&self, o: &Observation) -> Option<&Motion> {
        self.motions.iter().find(|m| {
            (m.frames.is_empty() || m.frames.contains(&o.frame))
                && m.states
                    .iter()
                    .zip(o.state)
                    .all(|(want, got)| want.is_none_or(|want| want == got))
        })
    }

    fn clip(&self, o: &Observation) -> Option<usize> {
        let name = self
            .motion(o)
            .map(|m| m.clip.clone())
            .unwrap_or_else(|| format!("frame_{:02x}", o.frame));
        // A reference idle pose is not an implicit fallback for an unknown action.
        self.sheet
            .clips
            .iter()
            .position(|c| c.name == name && !c.frames.is_empty())
    }
}

impl NpcPack {
    pub fn validate(&self) -> Result<(), String> {
        if self.entries.is_empty() {
            return Err("NPC pack has no entries".into());
        }
        let mut ids = BTreeSet::new();
        for (index, e) in self.entries.iter().enumerate() {
            if e.id.is_empty() || !ids.insert(&e.id) {
                return Err(format!("empty or duplicate NPC identity: {}", e.id));
            }
            if e.stages.is_empty()
                || e.stages
                    .iter()
                    .any(|s| !matches!(s, 0 | 8 | 9 | 10 | 11 | 12))
            {
                return Err(format!(
                    "{}: stages must be Highway, Penguin or Sigma stages (0,8,9,10,11,12)",
                    e.id
                ));
            }
            if e.object_ids.is_empty() {
                return Err(format!("{}: native object_ids required", e.id));
            }
            if e.pool == Pool::PlayerMachine
                && (e.stages.iter().any(|&s| s != 8)
                    || e.object_ids
                        .iter()
                        .any(|&id| !matches!(id, 0x00 | 0x08 | 0x40 | 0x48))
                    || e.graphics_sets != [0x4a])
            {
                return Err(format!("{}: player_machine is restricted to Penguin Ride Armor00/08/40/48/4A; occupied40/48 requires P1 action0x2C",e.id));
            }
            if e.sheet.source_faces_right.is_none() {
                return Err(format!("{}: source_facing required", e.id));
            }
            e.sheet
                .validate()
                .map_err(|err| format!("{}: {err}", e.id))?;
            for m in &e.motions {
                if m.frames.iter().any(|&f| f > 127) {
                    return Err(format!("{}: raw native frame outside 0..127", e.id));
                }
                if m.native_bounds.is_some_and(|[l, t, r, b]| {
                    l >= r || t >= b || [l, t, r, b].iter().any(|&v| v.unsigned_abs() > 512)
                }) {
                    return Err(format!("{}: invalid native_bounds erasure rectangle", e.id));
                }
                if !e
                    .sheet
                    .clips
                    .iter()
                    .any(|c| c.name == m.clip && !c.frames.is_empty())
                {
                    return Err(format!("{}: motion clip {} is missing", e.id, m.clip));
                }
            }
            for earlier in &self.entries[..index] {
                if bindings_overlap(earlier, e) {
                    return Err(format!(
                        "{} and {}: overlapping NPC identity/frame/state selectors",
                        earlier.id, e.id
                    ));
                }
            }
        }
        Ok(())
    }
}

fn byte_domains_overlap(a: &[u8], b: &[u8]) -> bool {
    a.is_empty() || b.is_empty() || a.iter().any(|n| b.contains(n))
}

fn pose_domains(e: &Entry) -> Vec<(Vec<u8>, [Option<u8>; 3])> {
    let mut domains: Vec<_> = e
        .motions
        .iter()
        .map(|m| (m.frames.clone(), m.states))
        .collect();
    for c in &e.sheet.clips {
        if c.frames.is_empty() {
            continue;
        }
        if let Some(frame) = c
            .name
            .strip_prefix("frame_")
            .and_then(|f| u8::from_str_radix(f, 16).ok())
            .filter(|&f| f <= 127)
        {
            domains.push((vec![frame], [None; 3]));
        }
    }
    domains
}

fn bindings_overlap(a: &Entry, b: &Entry) -> bool {
    if a.pool != b.pool
        || !a.stages.iter().any(|s| b.stages.contains(s))
        || !a.object_ids.iter().any(|id| b.object_ids.contains(id))
        || !byte_domains_overlap(&a.graphics_sets, &b.graphics_sets)
        || !byte_domains_overlap(&a.subtypes, &b.subtypes)
    {
        return false;
    }
    let da = pose_domains(a);
    let db = pose_domains(b);
    da.iter().any(|(fa, sa)| {
        db.iter().any(|(fb, sb)| {
            byte_domains_overlap(fa, fb)
                && sa
                    .iter()
                    .zip(sb)
                    .all(|(a, b)| a.is_none() || b.is_none() || a == b)
        })
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub stage: u8,
    pub pool: Pool,
    pub base: u16,
    pub id: u8,
    pub subtype: u8,
    pub state: [u8; 3],
    pub graphics_set: u8,
    pub frame: u8,
    /// Native +$11 bit 6 is the ROM's horizontal mirror flag.
    pub facing_right: bool,
    pub origin: [i16; 2],
    pub slots: u128,
}

#[derive(Debug, Clone)]
pub struct DrawInfo {
    pub id: String,
    pub object: Observation,
    pub clip: String,
    pub frame: usize,
    pub blocked_shared_tiles: bool,
    /// Shared names are kept in the PPU and erased only at this actor's pixels.
    pub shared_tile_restore: bool,
    pub native_bounds: Option<[i16; 4]>,
}

#[derive(Debug, Clone)]
struct Draw {
    entry: usize,
    clip: usize,
    frame: usize,
    object: Observation,
    priority: u8,
    first_slot: u8,
    margins: Vec<usize>,
    panorama: bool,
    origin_offset: [i16; 2],
    restore_slots: u128,
    native_bounds: Option<[i16; 4]>,
}

#[derive(Clone)]
struct Build {
    oam: [u8; 544],
    draws: Vec<Draw>,
    objects: Vec<Observation>,
    margins: Vec<mmx_snes9x::api::MarginSprite>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    pack: Option<Arc<NpcPack>>,
    audit: bool,
    observations: Vec<Observation>,
    seen: BTreeSet<(u8, Pool, u8, u8, u8, [u8; 3], u8)>,
    pending: Option<(Observation, usize)>,
    building: Vec<Observation>,
    margin_building: Vec<(Observation, [usize; 2])>,
    history: VecDeque<Build>,
    active: Vec<Draw>,
    active_objects: Vec<Observation>,
    active_margins: Vec<mmx_snes9x::api::MarginSprite>,
    draw_info: Vec<DrawInfo>,
    animation: HashMap<u16, (usize, usize, u64, u64)>,
    last_line: Option<u16>,
    last_oam: Option<[u8; 544]>,
    original_hide: Option<[u64; 8]>,
    emitter_returns: BTreeSet<u32>,
    pub(crate) drawn_pixels: usize,
    pub(crate) margin_pixels: usize,
    restored_pixels: usize,
}

impl Game {
    pub fn set_npc_pack(&mut self, pack: NpcPack) -> Result<(), String> {
        pack.validate()?;
        crate::coop::register_coop_traps(self)?;
        register_emitter_returns(self);
        self.emu.set_obj_coverage(true);
        self.emu.set_line_record(true);
        if self.npc.pack.is_none() {
            self.npc.original_hide = self.emu.obj_hide_mask();
        }
        self.npc.pack = Some(Arc::new(pack));
        reset(self);
        Ok(())
    }

    /// Disable the optional presentation and immediately restore native drawing.
    pub fn clear_npc_pack(&mut self) {
        self.emu.set_obj_hide_mask(self.npc.original_hide);
        self.npc.pack = None;
        reset(self);
    }

    /// Trace actual ROM emitter selections even without replacement assets.
    pub fn set_npc_audit(&mut self, on: bool) -> Result<(), String> {
        if on {
            crate::coop::register_coop_traps(self)?;
            register_emitter_returns(self);
        }
        self.npc.audit = on;
        Ok(())
    }

    pub fn npc_observations(&self) -> &[Observation] {
        &self.npc.observations
    }
    /// Objects that emitted the OAM the completed PPU frame actually used.
    pub fn npc_live_objects(&self) -> &[Observation] {
        &self.npc.active_objects
    }
    pub fn npc_draw_info(&self) -> &[DrawInfo] {
        &self.npc.draw_info
    }
    pub fn npc_drawn_pixels(&self) -> usize {
        self.npc.drawn_pixels
    }
    pub fn npc_drawn_margin_pixels(&self) -> usize {
        self.npc.margin_pixels
    }
    pub fn npc_restored_native_pixels(&self) -> usize {
        self.npc.restored_pixels
    }
    pub fn npc_art_scale(&self) -> u8 {
        self.npc.pack.as_ref().map_or(1, |p| {
            p.entries
                .iter()
                .map(|e| e.sheet.render_scale)
                .max()
                .unwrap_or(1)
        })
    }
    /// The completed PPU build selected a model for P1's existing mount.
    /// Ordinary player animation resumes as soon as that selection disappears.
    pub fn npc_machinery_replaces_player(&self, player: usize) -> bool {
        player == 0
            && self
                .npc
                .active
                .iter()
                .any(|d| d.object.pool == Pool::PlayerMachine && matches!(d.object.id, 0x40 | 0x48))
    }

    /// Reassemble an observed NPC's native OAM pieces from live VRAM/CGRAM.
    /// The crop pivot is its exact ROM object origin; use only observations
    /// returned by `npc_live_objects` for the same completed frame.
    pub fn npc_native_frame(
        &self,
        object: &Observation,
    ) -> Option<crate::bone_animation::BoneFrame> {
        let oam = self.oam();
        let vram = self.vram();
        let cgram = self.cgram();
        let (base, gap) = self.obsel();
        let mut pieces = Vec::new();
        for slot in 0..128 {
            if object.slots >> slot & 1 == 0 || oam[slot * 4 + 1] == 0xE0 {
                continue;
            }
            let high = oam[512 + slot / 4] >> (2 * (slot % 4)) & 3;
            let x9 = i16::from(oam[slot * 4]) | (i16::from(high & 1) << 8);
            let x = if x9 >= 256 { x9 - 512 } else { x9 };
            let y = if oam[slot * 4 + 1] >= 240 {
                i16::from(oam[slot * 4 + 1]) - 256
            } else {
                i16::from(oam[slot * 4 + 1])
            };
            // X1 uses the 8/16 OBJ size pair throughout these stages.
            let size = if high & 2 != 0 { 16 } else { 8 };
            pieces.push((slot, x, y, size));
        }
        let min_x = pieces.iter().map(|p| p.1).min()?;
        let min_y = pieces.iter().map(|p| p.2).min()?;
        let width = (pieces.iter().map(|p| p.1 + p.3).max()? - min_x) as usize;
        let height = (pieces.iter().map(|p| p.2 + p.3).max()? - min_y) as usize;
        if width == 0 || height == 0 || width > 512 || height > 512 {
            return None;
        }
        let mut rgba = vec![0; width * height * 4];
        for (slot, x, y, size) in pieces.into_iter().rev() {
            let attr = oam[slot * 4 + 3];
            let t = tile(&oam, slot) as u16;
            let palette = 128 + usize::from(attr >> 1 & 7) * 16;
            for dy in 0..size {
                for dx in 0..size {
                    let sx = if attr & 0x40 != 0 { size - 1 - dx } else { dx } as u16;
                    let sy = if attr & 0x80 != 0 { size - 1 - dy } else { dy } as u16;
                    let t = (t & 0x100) | ((t + ((sy / 8) << 4)) & 0xF0) | ((t + sx / 8) & 0xF);
                    let tile_at = base
                        .wrapping_add((t >> 8) * (4096 + gap))
                        .wrapping_add((t & 255) * 16)
                        & 0x7FFF;
                    let lo = vram[usize::from(tile_at + sy % 8)];
                    let hi = vram[usize::from(tile_at + 8 + sy % 8)];
                    let bit = 7 - sx % 8;
                    let c = ((lo >> bit) & 1)
                        | ((lo >> (bit + 8)) & 1) << 1
                        | ((hi >> bit) & 1) << 2
                        | ((hi >> (bit + 8)) & 1) << 3;
                    if c == 0 {
                        continue;
                    }
                    let color = cgram[palette + usize::from(c)];
                    let expand = |n: u16| ((n & 31) * 255 / 31) as u8;
                    let at = (((y - min_y + dy) as usize * width) + (x - min_x + dx) as usize) * 4;
                    rgba[at..at + 4].copy_from_slice(&[
                        expand(color),
                        expand(color >> 5),
                        expand(color >> 10),
                        255,
                    ]);
                }
            }
        }
        let mut bounds = [width, height, 0, 0];
        for (p, pixel) in rgba.chunks_exact(4).enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let (x, y) = (p % width, p / width);
            bounds[0] = bounds[0].min(x);
            bounds[1] = bounds[1].min(y);
            bounds[2] = bounds[2].max(x + 1);
            bounds[3] = bounds[3].max(y + 1);
        }
        if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
            return None;
        }
        let w = bounds[2] - bounds[0];
        let h = bounds[3] - bounds[1];
        let mut crop = Vec::with_capacity(w * h * 4);
        for y in bounds[1]..bounds[3] {
            crop.extend_from_slice(&rgba[(y * width + bounds[0]) * 4..(y * width + bounds[2]) * 4]);
        }
        Some(crate::bone_animation::BoneFrame {
            width: w as u16,
            height: h as u16,
            pivot: [
                object.origin[0] - min_x - bounds[0] as i16,
                object.origin[1] - min_y - bounds[1] as i16,
            ],
            rgba: crop,
        })
    }
}

fn register_emitter_returns(game: &mut Game) {
    let emitter = crate::coop_objects::emitter(game);
    let start = game.hook(crate::hooks::HookId::OamBuild);
    // Calls within the ROM's own OAM build, player wrapper and FX wrapper.
    // Addresses derive from resolved ROM bytes, never a PAL-only return PC.
    for pc in start..emitter + 0x20 {
        if game.rom_read(pc) == 0x20
            && u16::from_le_bytes([game.rom_read(pc + 1), game.rom_read(pc + 2)]) == emitter as u16
        {
            let ret = pc + 3;
            game.npc.emitter_returns.insert(ret);
            if game.traps.get(ret).is_none() {
                game.traps
                    .register(ret, "npc_oam_return", crate::TrapReturn::Observe, |_| {});
            }
        }
    }
}

pub(crate) fn reset(game: &mut Game) {
    game.npc.pending = None;
    game.npc.building.clear();
    game.npc.margin_building.clear();
    game.npc.history.clear();
    game.npc.active.clear();
    game.npc.active_objects.clear();
    game.npc.active_margins.clear();
    game.npc.animation.clear();
    game.npc.draw_info.clear();
    game.npc.last_line = None;
    game.npc.last_oam = None;
    game.emu.set_obj_hide_mask(game.npc.original_hide);
}

pub(crate) fn copy_presentation(from: &Game, to: &mut Game) {
    to.npc.pack = from.npc.pack.clone();
    to.npc.audit = from.npc.audit;
    if to.npc.pack.is_some() {
        to.npc.original_hide = to.emu.obj_hide_mask();
        to.emu.set_obj_coverage(true);
        to.emu.set_line_record(true);
    }
    if to.npc.pack.is_some() || to.npc.audit {
        register_emitter_returns(to);
    }
    reset(to);
}

fn cursor(game: &Game) -> usize {
    if game.wram()[0xE3] == 128 || game.wram()[0xE4] == 128 {
        128
    } else {
        usize::from(game.wram()[0xE4] & 0x7F)
    }
}

fn finish_pending(game: &mut Game) {
    let Some((mut o, first)) = game.npc.pending.take() else {
        return;
    };
    o.slots = crate::display::slots(first, cursor(game));
    if o.slots != 0 {
        game.npc.building.push(o);
    }
}

/// Called once at a real registered routine boundary, before its Rust body.
pub(crate) fn boundary(game: &mut Game, pc: u32) {
    if (game.npc.pack.is_none() && !game.npc.audit) || game.isolated_depth > 0 {
        return;
    }
    if pc == game.hook(crate::hooks::HookId::OamBuild) {
        game.npc.pending = None;
        game.npc.building.clear();
        game.npc.margin_building.clear();
    }
    if game.npc.emitter_returns.contains(&pc) {
        finish_pending(game);
    }
    if pc != crate::coop_objects::emitter(game) {
        return;
    }
    finish_pending(game);
    let base = game.regs().x;
    let Some(pool) = pool(base) else { return };
    let w = game.wram();
    let o = &w[usize::from(base)..];
    if o[0] == 0 || o[0x0E] == 0 || w[ix(ram::MODE_D2)] != ram::D2_IN_STAGE {
        return;
    }
    if pool == Pool::PlayerMachine
        && !machinery_eligible(
            w[ix(ram::LEVEL_ID)],
            o[0x0a],
            o[0x16],
            w[ix(ram::X_BASE) + 2],
        )
    {
        return;
    }
    let word = |at| u16::from_le_bytes([w[at], w[at + 1]]);
    let (x, y) = crate::zero::screen_origin(o, word(ix(ram::CAMERA_X)), word(ix(ram::CAMERA_Y)));
    let obs = Observation {
        stage: w[ix(ram::LEVEL_ID)],
        pool,
        base,
        id: o[0x0A],
        subtype: o[0x0b],
        state: [o[1], o[2], o[3]],
        graphics_set: o[0x16],
        frame: o[0x17] & 0x7F,
        facing_right: o[0x11] & 0x40 != 0,
        origin: [x, y],
        slots: 0,
    };
    game.npc.pending = Some((obs, cursor(game)));
}

/// Exact ownership from the native panorama pass, after its residency check.
pub(crate) fn observe_margin(
    game: &mut Game,
    base: u16,
    o: &[u8],
    origin: [i16; 2],
    range: [usize; 2],
) {
    if game.npc.pack.is_none() && !game.npc.audit {
        return;
    }
    let Some(pool) = pool(base) else { return };
    if pool == Pool::PlayerMachine
        && !machinery_eligible(
            game.wram()[ix(ram::LEVEL_ID)],
            o[0x0a],
            o[0x16],
            game.wram()[ix(ram::X_BASE) + 2],
        )
    {
        return;
    }
    let observation = Observation {
        stage: game.wram()[ix(ram::LEVEL_ID)],
        pool,
        base,
        id: o[0x0a],
        subtype: o[0x0b],
        state: [o[1], o[2], o[3]],
        graphics_set: o[0x16],
        frame: o[0x17] & 0x7f,
        facing_right: o[0x11] & 0x40 != 0,
        origin,
        slots: 0,
    };
    game.npc.margin_building.push((observation, range));
}

/// End of the complete build, after local players have emitted their slots.
pub(crate) fn prepare(game: &mut Game) {
    if (game.npc.pack.is_none() && !game.npc.audit) || game.isolated_depth > 0 {
        return;
    }
    finish_pending(game);
    let mut objects = std::mem::take(&mut game.npc.building);
    let margin_objects = std::mem::take(&mut game.npc.margin_building);
    let margins = if game.wide_margin() > 0 {
        game.margin.last.clone()
    } else {
        Vec::new()
    };
    for (o, _) in &margin_objects {
        if !objects
            .iter()
            .any(|existing| existing.base == o.base && existing.id == o.id)
        {
            objects.push(o.clone());
        }
    }
    if game.npc.audit {
        for o in &objects {
            let key = (
                o.stage,
                o.pool,
                o.id,
                o.subtype,
                o.graphics_set,
                o.state,
                o.frame,
            );
            if game.npc.seen.insert(key) {
                game.npc.observations.push(o.clone());
            }
        }
    }
    let mut draws = Vec::new();
    if let Some(pack) = game.npc.pack.as_ref() {
        for o in &objects {
            let Some((entry, e, clip)) = pack.entries.iter().enumerate().find_map(|(index, e)| {
                e.matches(o)
                    .then(|| e.clip(o).map(|clip| (index, e, clip)))
                    .flatten()
            }) else {
                continue;
            };
            let previous = game.npc.animation.get(&o.base);
            let started = previous
                .filter(|&&(p, c, start, last)| {
                    p == entry
                        && c == clip
                        && start <= game.frame_count
                        && last + 2 >= game.frame_count
                })
                .map_or(game.frame_count, |&(_, _, start, _)| start);
            game.npc
                .animation
                .insert(o.base, (entry, clip, started, game.frame_count));
            let frame = e.sheet.clips[clip].frame_index(
                game.frame_count.saturating_sub(started),
                game.emu.target_fps(),
            );
            let first_slot = o.slots.trailing_zeros() as u8;
            let own_margins: Vec<_> = margin_objects
                .iter()
                .filter(|(m, _)| m.base == o.base && m.id == o.id)
                .flat_map(|(_, range)| range[0]..range[1].min(margins.len()))
                .collect();
            let priority = if o.slots != 0 {
                game.wram()[ix(ram::OAM_BUF) + usize::from(first_slot) * 4 + 3] >> 4 & 3
            } else {
                own_margins.first().map_or(2, |&i| margins[i].attr >> 4 & 3)
            };
            draws.push(Draw {
                entry,
                clip,
                frame,
                object: o.clone(),
                priority,
                first_slot,
                margins: own_margins,
                panorama: false,
                origin_offset: e
                    .motion(o)
                    .and_then(|m| m.origin_offset)
                    .unwrap_or(e.origin_offset),
                restore_slots: 0,
                native_bounds: e.motion(o).and_then(|m| m.native_bounds),
            });
        }
    }
    let oam = game.wram()[ix(ram::OAM_BUF)..][..544].try_into().unwrap();
    for d in &mut draws {
        d.panorama = panorama_supported(game, &oam, &margins, d);
    }
    if game.wide_margin() > 0 && game.npc.pack.is_some() {
        let (accepted, _) = safe_draws(game, &oam, &draws);
        let removed = removed_margins(&accepted, &margins);
        let filtered: Vec<_> = margins
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (!removed.contains(&i)).then_some(*s))
            .collect();
        game.set_margin_sprites(filtered);
    }
    game.npc.history.push_back(Build {
        oam,
        draws,
        objects,
        margins,
    });
    while game.npc.history.len() > 4 {
        game.npc.history.pop_front();
    }
}

fn tile(oam: &[u8; 544], slot: usize) -> usize {
    usize::from(oam[slot * 4 + 2]) | (usize::from(oam[slot * 4 + 3] & 1) << 8)
}

fn shared_slots(oam: &[u8; 544], candidates: &[Draw]) -> u128 {
    let slots = candidates.iter().fold(0, |mask, d| mask | d.object.slots);
    let non_target: BTreeSet<_> = (0..128)
        .filter(|&slot| slots >> slot & 1 == 0 && oam[slot * 4 + 1] != 0xE0)
        .map(|slot| tile(oam, slot))
        .collect();
    (0..128)
        .filter(|&slot| slots >> slot & 1 != 0 && non_target.contains(&tile(oam, slot)))
        .fold(0, |mask, slot| mask | (1u128 << slot))
}

fn native_contains(d: &Draw, gx: i32, gy: i32) -> bool {
    d.native_bounds.is_none_or(|[l, t, r, b]| {
        let x = gx - i32::from(d.object.origin[0]);
        let y = gy - i32::from(d.object.origin[1]);
        (i32::from(l)..i32::from(r)).contains(&x) && (i32::from(t)..i32::from(b)).contains(&y)
    })
}

fn native_piece_contained(d: &Draw, x: i32, y: i32, size: i32) -> bool {
    native_contains(d, x, y) && native_contains(d, x + size - 1, y + size - 1)
}

fn removed_margins(draws: &[Draw], margins: &[mmx_snes9x::api::MarginSprite]) -> BTreeSet<usize> {
    draws
        .iter()
        .filter(|d| d.panorama)
        .flat_map(|d| {
            d.margins.iter().copied().filter(|&i| {
                let s = &margins[i];
                native_piece_contained(
                    d,
                    i32::from(s.x),
                    i32::from(s.y),
                    if s.large { 16 } else { 8 },
                )
            })
        })
        .collect()
}

/// Tile-name suppression remains safe for unique names. Shared names stay in
/// the PPU, with exact OAM ownership used to restore only the actor's pixels.
/// Unsupported background composition retains the affected native actor.
fn safe_draws(game: &Game, oam: &[u8; 544], candidates: &[Draw]) -> (Vec<Draw>, Vec<Draw>) {
    let mut accepted = candidates.to_vec();
    let mut rejected = Vec::new();
    loop {
        let mut shared = shared_slots(oam, &accepted);
        // A retained FX piece can share its tile name with a replaced piece
        // of the same actor. Such names cannot enter the global hide mask.
        let retained_names: BTreeSet<_> = accepted
            .iter()
            .filter(|d| d.native_bounds.is_some())
            .flat_map(|d| {
                (0..128)
                    .filter(|&slot| d.object.slots >> slot & 1 != 0)
                    .filter(|&slot| {
                        let (x, y, size, _, _) = oam_piece(game, oam, slot);
                        !native_piece_contained(d, x, y, size)
                    })
                    .map(|slot| tile(oam, slot))
            })
            .collect();
        let own = accepted.iter().fold(0, |mask, d| mask | d.object.slots);
        for slot in 0..128 {
            if own >> slot & 1 != 0 && retained_names.contains(&tile(oam, slot)) {
                shared |= 1u128 << slot;
            }
        }
        let mut changed = false;
        accepted.retain_mut(|d| {
            d.restore_slots = d.object.slots & shared;
            if d.native_bounds.is_some() {
                for slot in 0..128 {
                    if d.object.slots >> slot & 1 == 0 {
                        continue;
                    }
                    let (x, y, size, _, _) = oam_piece(game, oam, slot);
                    if !native_piece_contained(d, x, y, size) {
                        d.restore_slots |= 1u128 << slot;
                    }
                }
            }
            let safe = main_restore_supported(game, oam, d);
            if !safe {
                rejected.push(d.clone());
                changed = true;
            }
            safe
        });
        if !changed {
            return (accepted, rejected);
        }
    }
}

fn main_restore_supported(game: &Game, oam: &[u8; 544], d: &Draw) -> bool {
    for slot in 0..128 {
        if d.restore_slots >> slot & 1 == 0 {
            continue;
        }
        let (x, y, size, t, attr) = oam_piece(game, oam, slot);
        for gy in y.max(0)..(y + size).min(224) {
            for gx in x.max(0)..(x + size).min(256) {
                if native_contains(d, gx, gy)
                    && sprite_pixel(game, x, y, size, t, attr, gx, gy as usize).is_some()
                    && crate::stage_art::native_background_pixel(game, gx, gy as usize).is_none()
                {
                    return false;
                }
            }
        }
    }
    true
}

fn sprite_wins(coverage: u8, front: u8, priority: u8, first_slot: u8) -> bool {
    coverage & (1 << priority) != 0 && (front == 0xFF || front >= first_slot)
}

fn mirrored(e: &Entry, mirror_flag: bool) -> bool {
    (e.native_faces_right != mirror_flag) != e.sheet.source_faces_right.unwrap()
}

fn native_rgb(color: u16, brightness: u8) -> u32 {
    let c = |shift: u32| {
        (f64::from((color >> shift) & 31u16) * f64::from(brightness) * 255.0 / (31.0 * 15.0))
            .round_ties_even() as u32
    };
    c(0) << 16 | c(5) << 8 | c(10)
}

fn final_head_color(rgb: u32, line: &mmx_snes9x::api::LineRegs, o: &Observation) -> Option<u32> {
    // The verified native final-death script uses main Mode1, no sub-screen,
    // and always-on fixed-color addition without halving/windowing. Restrict
    // this equation to the actual falling head rather than guessing for other
    // actors or unsupported color-math modes.
    if o.stage != 12
        || o.pool != Pool::Enemy
        || o.id != 0x65
        || o.graphics_set != 0x3e
        || o.frame != 5
        || o.state[0] != 18
        || line.mode != 1
        || line.sub != 0
        || line.math & 0x10 == 0
    {
        return None;
    }
    let fixed = native_rgb(line.fixed_color, 15);
    // SNES saturates addition before its INIDISP brightness multiplication.
    Some([16, 8, 0].into_iter().fold(0, |out, s| {
        out | ((((rgb >> s & 255) + (fixed >> s & 255)).min(255) * u32::from(line.brightness) / 15)
            << s)
    }))
}

fn sprite_pixel(
    game: &Game,
    x: i32,
    y: i32,
    size: i32,
    t: u16,
    attr: u8,
    gx: i32,
    gy: usize,
) -> Option<u32> {
    let (dx, dy) = (gx - x, gy as i32 - y);
    if !(0..size).contains(&dx) || !(0..size).contains(&dy) {
        return None;
    }
    let sx = if attr & 0x40 != 0 { size - 1 - dx } else { dx } as u16;
    let sy = if attr & 0x80 != 0 { size - 1 - dy } else { dy } as u16;
    let t = (t & 0x100) | ((t + ((sy / 8) << 4)) & 0xf0) | ((t + sx / 8) & 0xf);
    let (base, gap) = game.obsel();
    let at = base
        .wrapping_add((t >> 8) * (4096 + gap))
        .wrapping_add((t & 255) * 16)
        & 0x7fff;
    let lo = game.vram()[usize::from(at + sy % 8)];
    let hi = game.vram()[usize::from(at + 8 + sy % 8)];
    let bit = 7 - sx % 8;
    let c = ((lo >> bit) & 1)
        | ((lo >> (bit + 8)) & 1) << 1
        | ((hi >> bit) & 1) << 2
        | ((hi >> (bit + 8)) & 1) << 3;
    if c == 0 {
        return None;
    }
    let brightness = game.line_regs().get(gy)?.brightness;
    Some(native_rgb(
        game.cgram()[128 + usize::from(attr >> 1 & 7) * 16 + usize::from(c)],
        brightness,
    ))
}

fn oam_piece(game: &Game, oam: &[u8; 544], slot: usize) -> (i32, i32, i32, u16, u8) {
    let high = oam[512 + slot / 4] >> (2 * (slot % 4)) & 3;
    let x9 = i32::from(oam[slot * 4]) | (i32::from(high & 1) << 8);
    let mut x = if x9 >= 256 { x9 - 512 } else { x9 };
    let y = if oam[slot * 4 + 1] >= 240 {
        i32::from(oam[slot * 4 + 1]) - 256
    } else {
        i32::from(oam[slot * 4 + 1])
    };
    let size = if high & 2 != 0 { 16 } else { 8 };
    let (left, right) = game.emu.hud_shift();
    if left >> slot & 1 != 0 {
        x -= i32::from(game.wide_margin());
    }
    if right >> slot & 1 != 0 {
        x += i32::from(game.wide_margin());
    }
    (x, y, size, tile(oam, slot) as u16, oam[slot * 4 + 3])
}

fn panorama_supported(
    game: &Game,
    oam: &[u8; 544],
    margins: &[mmx_snes9x::api::MarginSprite],
    d: &Draw,
) -> bool {
    if game.wide_margin() == 0 {
        return false;
    }
    let mut pieces = Vec::new();
    for slot in 0..128 {
        if d.object.slots >> slot & 1 != 0 {
            pieces.push(oam_piece(game, oam, slot));
        }
    }
    for &i in &d.margins {
        let s = &margins[i];
        if s.page.is_some() || s.extra_palette {
            return false;
        }
        pieces.push((
            i32::from(s.x),
            i32::from(s.y),
            if s.large { 16 } else { 8 },
            u16::from(s.tile) | (u16::from(s.attr & 1) << 8),
            s.attr,
        ));
    }
    let margin = i32::from(game.wide_margin());
    for (x, y, size, t, attr) in pieces {
        for gy in y.max(0)..(y + size).min(224) {
            for gx in x.max(-margin)..(x + size).min(256 + margin) {
                if (0..256).contains(&gx) {
                    continue;
                }
                if sprite_pixel(game, x, y, size, t, attr, gx, gy as usize).is_some()
                    && crate::stage_art::native_background_pixel(game, gx, gy as usize).is_none()
                {
                    return false;
                }
            }
        }
    }
    true
}

fn native_front(
    game: &Game,
    oam: &[u8; 544],
    gx: i32,
    gy: usize,
    min_priority: u8,
    ignore_oam: u128,
    ignore_margins: &BTreeSet<usize>,
) -> Option<(u32, u16)> {
    for slot in 0..128 {
        if ignore_oam >> slot & 1 != 0 || oam[slot * 4 + 1] == 0xe0 {
            continue;
        }
        let (x, y, size, t, attr) = oam_piece(game, oam, slot);
        if let Some(rgb) = sprite_pixel(game, x, y, size, t, attr, gx, gy) {
            return (attr >> 4 & 3 >= min_priority).then_some((rgb, slot as u16));
        }
    }
    if (0..256).contains(&gx) {
        return None;
    }
    for (i, s) in game.npc.active_margins.iter().enumerate() {
        if ignore_margins.contains(&i) || s.page.is_some() || s.extra_palette {
            continue;
        }
        let t = u16::from(s.tile) | (u16::from(s.attr & 1) << 8);
        if let Some(rgb) = sprite_pixel(
            game,
            i32::from(s.x),
            i32::from(s.y),
            if s.large { 16 } else { 8 },
            t,
            s.attr,
            gx,
            gy,
        ) {
            return (s.attr >> 4 & 3 >= min_priority).then_some((rgb, 128 + i as u16));
        }
    }
    None
}

fn restore_main(game: &mut Game) {
    let shared = game.npc.active.iter().fold(0, |m, d| m | d.restore_slots);
    if shared == 0 {
        return;
    }
    let Some(front) = game.emu.obj_front().map(<[u8]>::to_vec) else {
        return;
    };
    let oam = game.oam();
    let own = game.npc.active.iter().fold(0, |m, d| m | d.object.slots);
    let hidden = game.npc.original_hide.map_or(0, |mask| {
        (0..128)
            .filter(|&slot| mask[tile(&oam, slot) >> 6] >> (tile(&oam, slot) & 63) & 1 != 0)
            .fold(0, |m, slot| m | (1u128 << slot))
    });
    let scale = usize::from(game.video.scale);
    let margin = usize::from(game.wide_margin());
    let no_margins = BTreeSet::new();
    for gy in 0..224usize {
        for gx in 0..256usize {
            let slot = front[gy * 256 + gx];
            if slot >= 128 || shared >> slot & 1 == 0 {
                continue;
            }
            if !game.npc.active.iter().any(|d| {
                d.restore_slots >> slot & 1 != 0 && native_contains(d, gx as i32, gy as i32)
            }) {
                continue;
            }
            let (x, y, size, t, attr) = oam_piece(game, &oam, usize::from(slot));
            let Some(old) = sprite_pixel(game, x, y, size, t, attr, gx as i32, gy) else {
                continue;
            };
            let Some((native_bg, min_priority)) =
                crate::stage_art::native_background_pixel(game, gx as i32, gy)
            else {
                continue;
            };
            let underneath = native_front(
                game,
                &oam,
                gx as i32,
                gy,
                min_priority,
                own | hidden,
                &no_margins,
            )
            .map(|p| p.0);
            for sy in 0..scale {
                for sx in 0..scale {
                    let at = (gy * scale + sy) * game.video.width + (gx + margin) * scale + sx;
                    // Per-line ownership and exact native RGB protect windows,
                    // palette changes, color math and another object's art.
                    if game.video.pixels[at] != old {
                        continue;
                    }
                    game.video.pixels[at] = underneath
                        .or_else(|| {
                            crate::stage_art::hd_background_pixel(game, gx as i32, gy, sx, sy)
                        })
                        .unwrap_or(native_bg);
                    game.npc.restored_pixels += 1;
                }
            }
        }
    }
}

/// The immutable PPU's wide renderer does not apply its OBJ hide mask.
/// Erase only pixels proven to be this actor's original frontmost OAM art,
/// rebuilding the background and any remaining native sprite underneath.
fn restore_panorama(game: &mut Game) {
    if game.wide_margin() == 0 {
        return;
    }
    let scale = usize::from(game.video.scale);
    let margin = i32::from(game.wide_margin());
    let oam = game.oam();
    let own = game
        .npc
        .active
        .iter()
        .filter(|d| d.panorama)
        .fold(0, |m, d| m | d.object.slots);
    let removed = removed_margins(&game.npc.active, &game.npc.active_margins);
    let own_margins: BTreeSet<_> = game
        .npc
        .active
        .iter()
        .filter(|d| d.panorama)
        .flat_map(|d| d.margins.iter().copied())
        .collect();
    let mut pixels = BTreeSet::new();
    for slot in 0..128 {
        if own >> slot & 1 != 0 {
            let (x, y, size, _, _) = oam_piece(game, &oam, slot);
            for gy in y.max(0)..(y + size).min(224) {
                for gx in x.max(-margin)..(x + size).min(256 + margin) {
                    if !(0..256).contains(&gx) {
                        pixels.insert((gx, gy as usize));
                    }
                }
            }
        }
    }
    // A partly retained native FX tile can share a margin entry with core
    // pixels. Its outside pixels stay native; erase only the bounded core.
    for &i in &own_margins {
        if removed.contains(&i) {
            continue;
        }
        let s = &game.npc.active_margins[i];
        let size = if s.large { 16 } else { 8 };
        for gy in i32::from(s.y).max(0)..(i32::from(s.y) + size).min(224) {
            for gx in i32::from(s.x).max(-margin)..(i32::from(s.x) + size).min(256 + margin) {
                if !(0..256).contains(&gx) {
                    pixels.insert((gx, gy as usize));
                }
            }
        }
    }
    for (gx, gy) in pixels {
        let Some((native_bg, min_priority)) =
            crate::stage_art::native_background_pixel(game, gx, gy)
        else {
            continue;
        };
        let Some((old, slot)) = native_front(game, &oam, gx, gy, min_priority, 0, &removed) else {
            continue;
        };
        let target = game.npc.active.iter().any(|d| {
            d.panorama
                && native_contains(d, gx, gy as i32)
                && if slot < 128 {
                    d.object.slots >> slot & 1 != 0
                } else {
                    d.margins.contains(&(usize::from(slot) - 128))
                }
        });
        if !target {
            continue;
        }
        let underneath =
            native_front(game, &oam, gx, gy, min_priority, own, &own_margins).map(|p| p.0);
        for sy in 0..scale {
            for sx in 0..scale {
                let at = (gy * scale + sy) * game.video.width + (gx + margin) as usize * scale + sx;
                if game.video.pixels[at] != old {
                    continue;
                }
                let background = underneath
                    .or_else(|| crate::stage_art::hd_background_pixel(game, gx, gy, sx, sy))
                    .unwrap_or(native_bg);
                game.video.pixels[at] = background;
            }
        }
    }
}

/// Run before emulator ticks. Switch at line zero / an OAM upload, so the
/// compositor uses the same build as the PPU rather than next-frame positions.
pub(crate) fn sync(game: &mut Game) {
    if game.npc.pack.is_none() && !game.npc.audit {
        return;
    }
    let line = game.emu.ppu_position().0;
    if game.npc.last_line == Some(line) {
        return;
    }
    game.npc.last_line = Some(line);
    if line > 239 {
        return;
    }
    let oam = game.emu.oam_bytes();
    if line != 0 && game.npc.last_oam.as_ref() == Some(&oam) {
        return;
    }
    game.npc.last_oam = Some(oam);
    let build = game.npc.history.iter().rev().find(|b| b.oam == oam);
    game.npc.active_objects = build.map_or_else(Vec::new, |b| b.objects.clone());
    game.npc.active_margins = build.map_or_else(Vec::new, |b| b.margins.clone());
    let candidates = build.map_or_else(Vec::new, |b| b.draws.clone());
    if game.npc.pack.is_none() {
        return;
    }
    let (mut accepted, rejected) = safe_draws(game, &oam, &candidates);
    accepted.sort_by_key(|d| std::cmp::Reverse(d.first_slot));
    let mut hide = game.npc.original_hide.unwrap_or([0; 8]);
    for d in &accepted {
        for slot in 0..128 {
            if d.object.slots >> slot & 1 != 0 && d.restore_slots >> slot & 1 == 0 {
                let t = tile(&oam, slot);
                hide[t >> 6] |= 1 << (t & 63);
            }
        }
    }
    game.emu.set_obj_hide_mask(Some(hide));
    let pack = game.npc.pack.as_ref().unwrap();
    game.npc.draw_info = accepted
        .iter()
        .map(|d| (d, false))
        .chain(rejected.iter().map(|d| (d, true)))
        .map(|(d, blocked_shared_tiles)| DrawInfo {
            id: pack.entries[d.entry].id.clone(),
            object: d.object.clone(),
            clip: pack.entries[d.entry].sheet.clips[d.clip].name.clone(),
            frame: d.frame,
            blocked_shared_tiles,
            shared_tile_restore: d.restore_slots != 0 && !blocked_shared_tiles,
            native_bounds: d.native_bounds,
        })
        .collect();
    game.npc.active = accepted;
}

pub(crate) fn draw(game: &mut Game) {
    game.npc.drawn_pixels = 0;
    game.npc.margin_pixels = 0;
    game.npc.restored_pixels = 0;
    let Some(pack) = game.npc.pack.clone() else {
        return;
    };
    let scale = game.video.scale.max(game.npc_art_scale());
    game.video.upscale(scale);
    restore_main(game);
    restore_panorama(game);
    let Some(visible) = game.emu.obj_visible() else {
        return;
    };
    let Some(front) = game.emu.obj_front() else {
        return;
    };
    let (brightness, blank) = game.emu.frame_inidisp();
    if blank || brightness == 0 {
        return;
    }
    let margin = game.wide_margin() as i32;
    let oam = game.oam();
    let own = game
        .npc
        .active
        .iter()
        .filter(|d| d.panorama)
        .fold(0, |m, d| m | d.object.slots);
    let removed = removed_margins(&game.npc.active, &game.npc.active_margins);
    for d in &game.npc.active {
        let e = &pack.entries[d.entry];
        let frame = &e.sheet.clips[d.clip].frames[d.frame];
        let factor = i32::from(scale / e.sheet.render_scale);
        let fw = i32::from(frame.width) * factor;
        let fh = i32::from(frame.height) * factor;
        let ox = (i32::from(d.object.origin[0]) + i32::from(d.origin_offset[0]) + margin)
            * i32::from(scale);
        let oy = (i32::from(d.object.origin[1]) + i32::from(d.origin_offset[1])) * i32::from(scale);
        // +11 bit 6 mirrors the source ROM pose; the canonical sheet facing
        // is explicit because native art directions differ between enemies.
        let mirror = mirrored(e, d.object.facing_right);
        let px = i32::from(frame.pivot[0]) * factor;
        let left = if mirror { ox + px - fw } else { ox - px };
        let top = oy - i32::from(frame.pivot[1]) * factor;
        for dy in top.max(0)..(top + fh).min(game.video.height as i32) {
            for dx in left.max(0)..(left + fw).min(game.video.width as i32) {
                let gx = dx / i32::from(scale) - margin;
                let gy = dy / i32::from(scale);
                if !(0..239).contains(&gy) {
                    continue;
                }
                if (0..256).contains(&gx) {
                    let at = gy as usize * 256 + gx as usize;
                    // The seated pilot is a separate native emitter. New
                    // chassis geometry must not cover its visible pixels,
                    // even though the cartridge emitted the pilot later.
                    if d.object.pool == Pool::PlayerMachine
                        && front[at] != 0xff
                        && d.object.slots >> front[at] & 1 == 0
                    {
                        continue;
                    }
                    if !sprite_wins(visible[at], front[at], d.priority, d.first_slot) {
                        continue;
                    }
                } else {
                    if !d.panorama {
                        continue;
                    }
                    let Some((_, min_priority)) =
                        crate::stage_art::native_background_pixel(game, gx, gy as usize)
                    else {
                        continue;
                    };
                    if d.priority < min_priority {
                        continue;
                    }
                    let order = if d.object.slots != 0 {
                        u16::from(d.first_slot)
                    } else {
                        128 + d.margins.first().copied().unwrap_or(127) as u16
                    };
                    if native_front(game, &oam, gx, gy as usize, min_priority, own, &removed)
                        .is_some_and(|p| p.1 < order)
                    {
                        continue;
                    }
                }
                let sx = (dx - left) / factor;
                let sy = (dy - top) / factor;
                let sx = if mirror {
                    i32::from(frame.width) - 1 - sx
                } else {
                    sx
                };
                let p = ((sy * i32::from(frame.width) + sx) * 4) as usize;
                let alpha = u32::from(frame.rgba[p + 3]);
                if alpha == 0 {
                    continue;
                }
                let color = |v: u8| u32::from(v) * u32::from(brightness) / 15;
                let mut rgb = (color(frame.rgba[p]) << 16)
                    | (color(frame.rgba[p + 1]) << 8)
                    | color(frame.rgba[p + 2]);
                if let Some(line) = game.line_regs().get(gy as usize) {
                    let raw = (u32::from(frame.rgba[p]) << 16)
                        | (u32::from(frame.rgba[p + 1]) << 8)
                        | u32::from(frame.rgba[p + 2]);
                    rgb = final_head_color(raw, line, &d.object).unwrap_or(rgb);
                }
                let dest = &mut game.video.pixels[dy as usize * game.video.width + dx as usize];
                if alpha == 255 {
                    *dest = rgb;
                } else {
                    let blend = |shift| {
                        (((rgb >> shift & 255u32) * alpha
                            + (*dest >> shift & 255u32) * (255u32 - alpha)
                            + 127u32)
                            / 255u32)
                            << shift
                    };
                    *dest = blend(16) | blend(8) | blend(0);
                }
                game.npc.drawn_pixels += 1;
                if !(0..256).contains(&gx) {
                    game.npc.margin_pixels += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bone_animation::{BoneClip, BoneFrame};

    fn entry() -> Entry {
        Entry {
            id: "bee_blader".into(),
            stages: vec![0, 9],
            pool: Pool::Enemy,
            object_ids: vec![0x22],
            graphics_sets: vec![0x2f],
            subtypes: Vec::new(),
            origin_offset: [0, 0],
            motions: vec![],
            native_faces_right: false,
            sheet: BoneSheet {
                render_scale: 4,
                source_faces_right: Some(false),
                clips: ["idle", "frame_02", "fly"]
                    .map(|name| BoneClip {
                        name: name.into(),
                        fps: 60.0,
                        looped: true,
                        frames: vec![BoneFrame {
                            width: 4,
                            height: 4,
                            pivot: [-3, 7],
                            rgba: vec![255; 64],
                        }],
                    })
                    .to_vec(),
            },
        }
    }

    fn observation() -> Observation {
        Observation {
            stage: 0,
            pool: Pool::Enemy,
            base: 0xe68,
            id: 0x22,
            subtype: 0,
            state: [2, 4, 0],
            graphics_set: 0x2f,
            frame: 2,
            facing_right: false,
            origin: [120, 90],
            slots: 3 << 3,
        }
    }

    #[test]
    fn npc_binding_is_entity_and_stage_specific_and_never_selects_a_player_fallback() {
        let mut e = entry();
        let mut o = observation();
        assert!(e.matches(&o));
        assert_eq!(e.clip(&o), Some(1));
        o.id = 0x12;
        assert!(!e.matches(&o));
        o.id = 0x22;
        o.stage = 8;
        assert!(!e.matches(&o));
        o.stage = 0;
        o.pool = Pool::Object;
        assert!(!e.matches(&o));
        o.pool = Pool::Enemy;
        o.graphics_set = 0x50;
        assert!(!e.matches(&o));
        o.graphics_set = 0x2f;
        o.frame = 3;
        assert_eq!(e.clip(&o), None, "unverified native pose must stay native");
        e.motions.push(Motion {
            frames: vec![],
            states: [Some(2), Some(4), None],
            clip: "fly".into(),
            origin_offset: None,
            native_bounds: None,
        });
        assert_eq!(e.clip(&o), Some(2));
        o.state[1] = 6;
        assert_eq!(e.clip(&o), None);
    }

    #[test]
    fn pack_rejects_ambiguous_actor_bindings_and_unverified_motions() {
        let a = entry();
        let mut b = a.clone();
        b.id = "unrelated".into();
        assert!(NpcPack {
            entries: vec![a.clone(), b.clone()]
        }
        .validate()
        .is_err());
        b.graphics_sets = vec![0x50];
        assert!(NpcPack {
            entries: vec![a.clone(), b.clone()]
        }
        .validate()
        .is_ok());
        b.graphics_sets.clear();
        assert!(NpcPack {
            entries: vec![a.clone(), b]
        }
        .validate()
        .is_err());
        let mut a = a;
        a.motions.push(Motion {
            frames: vec![2],
            states: [None; 3],
            clip: "missing".into(),
            origin_offset: None,
            native_bounds: None,
        });
        assert!(NpcPack { entries: vec![a] }.validate().is_err());
    }

    #[test]
    fn final_hands_use_native_subtypes_without_aliasing_each_other() {
        let mut left = entry();
        left.id = "wolf_claw_left".into();
        left.object_ids = vec![0x6b];
        left.graphics_sets = vec![0x3e];
        left.subtypes = vec![128];
        let mut right = left.clone();
        right.id = "wolf_claw_right".into();
        right.subtypes = vec![0];
        let mut o = observation();
        o.id = 0x6b;
        o.graphics_set = 0x3e;
        o.subtype = 0;
        assert!(!left.matches(&o));
        assert!(right.matches(&o));
        o.subtype = 128;
        assert!(left.matches(&o));
        assert!(!right.matches(&o));
        NpcPack {
            entries: vec![left.clone(), right.clone()],
        }
        .validate()
        .unwrap();
        right.subtypes.clear();
        assert!(NpcPack {
            entries: vec![left, right]
        }
        .validate()
        .is_err());
    }

    #[test]
    fn shared_tile_names_are_identified_by_owner_without_hiding_other_objects() {
        let mut oam = [0; 544];
        for slot in 0..128 {
            oam[4 * slot + 1] = 0xe0;
        }
        let a = Draw {
            entry: 0,
            clip: 0,
            frame: 0,
            object: observation(),
            priority: 2,
            first_slot: 3,
            margins: Vec::new(),
            panorama: false,
            origin_offset: [0, 0],
            restore_slots: 0,
            native_bounds: None,
        };
        oam[3 * 4 + 1] = 20;
        oam[3 * 4 + 2] = 40;
        oam[4 * 4 + 1] = 20;
        oam[4 * 4 + 2] = 41;
        assert_eq!(shared_slots(&oam, &[a.clone()]), 0);
        oam[9 * 4 + 1] = 30;
        oam[9 * 4 + 2] = 40;
        assert_eq!(shared_slots(&oam, &[a.clone()]), 1 << 3);
        let mut b = a.clone();
        b.object.slots = 1 << 9;
        assert_eq!(
            shared_slots(&oam, &[a, b]),
            0,
            "two replaced instances may share resident graphics"
        );
    }

    #[test]
    fn bounded_claw_erasure_preserves_energy_above_and_below_its_origin() {
        let d = Draw {
            entry: 0,
            clip: 0,
            frame: 0,
            object: observation(),
            priority: 2,
            first_slot: 3,
            margins: vec![],
            panorama: false,
            origin_offset: [0, 0],
            restore_slots: 0,
            native_bounds: Some([-24, -16, 24, 17]),
        };
        let [x, y] = d.object.origin;
        assert!(native_contains(&d, i32::from(x), i32::from(y)));
        assert!(native_contains(&d, i32::from(x), i32::from(y) + 16));
        assert!(
            !native_contains(&d, i32::from(x), i32::from(y) - 17),
            "upper native charge star stays visible"
        );
        assert!(
            !native_contains(&d, i32::from(x), i32::from(y) + 17),
            "lower native charge star stays visible"
        );
        assert!(native_piece_contained(
            &d,
            i32::from(x) - 16,
            i32::from(y) - 16,
            16
        ));
        assert!(
            !native_piece_contained(&d, i32::from(x) - 8, i32::from(y) + 16, 16),
            "a partially retained FX piece must not be globally hidden"
        );
        let mut e = entry();
        e.motions = vec![Motion {
            frames: vec![12],
            states: [None; 3],
            clip: "fly".into(),
            origin_offset: None,
            native_bounds: Some([0, 0, 0, 16]),
        }];
        assert!(NpcPack { entries: vec![e] }.validate().is_err());
    }

    #[test]
    fn verified_final_head_death_follows_fixed_color_whiteout() {
        let mut o = observation();
        o.stage = 12;
        o.id = 0x65;
        o.graphics_set = 0x3e;
        o.frame = 5;
        o.state[0] = 18;
        let line = mmx_snes9x::api::LineRegs {
            mode: 1,
            brightness: 15,
            math: 0x3f,
            fixed_color: 0x7fff,
            ..Default::default()
        };
        assert_eq!(final_head_color(0x335577, &line, &o), Some(0xffffff));
        let dim = mmx_snes9x::api::LineRegs {
            brightness: 6,
            ..line
        };
        assert_eq!(
            final_head_color(0xffffff, &dim, &o),
            Some(0x666666),
            "fixed addition saturates before brightness"
        );
        o.state[0] = 16;
        assert_eq!(final_head_color(0x335577, &line, &o), None);
        o.state[0] = 18;
        let line = mmx_snes9x::api::LineRegs { sub: 1, ..line };
        assert_eq!(
            final_head_color(0x335577, &line, &o),
            None,
            "unverified subscreen math remains native"
        );
    }

    #[test]
    fn object_pool_ids_never_alias_the_player_or_other_native_tables() {
        assert_eq!(pool(0xba8), None);
        assert_eq!(pool(0xe18), Some(Pool::PlayerMachine));
        assert_eq!(pool(0xe68), Some(Pool::Enemy));
        assert_eq!(pool(0xe69), None);
        assert_eq!(pool(0x1228), Some(Pool::Projectile));
        assert_eq!(pool(0x1428), Some(Pool::Object));
        assert_eq!(pool(0x1928), Some(Pool::Effect));
        assert_eq!(pool(0x1e48), None);
        assert_eq!(pool(0x1658), Some(Pool::Object));
        assert_eq!(pool(0x1668), None);
    }

    #[test]
    fn mounted_machine_binding_cannot_replace_ordinary_player_states() {
        assert!(machinery_eligible(8, 0x48, 0x4a, 0x2c));
        assert!(
            machinery_eligible(8, 0x00, 0x4a, 0x06),
            "initial empty machine is visible before boarding"
        );
        assert!(
            machinery_eligible(8, 0x40, 0x4a, 0x2c),
            "boarding chassis precedes fully mounted48"
        );
        assert!(!machinery_eligible(8, 0x40, 0x4a, 0x06));
        assert!(!machinery_eligible(8, 0x48, 0x4a, 0x06));
        assert!(
            machinery_eligible(8, 0x08, 0x4a, 0x06),
            "empty chassis remains after pilot jumps out"
        );
        assert!(!machinery_eligible(0, 0x08, 0x4a, 0x2c));
        let mut e = entry();
        e.pool = Pool::PlayerMachine;
        e.stages = vec![8];
        e.object_ids = vec![0x48];
        e.graphics_sets = vec![0x4a];
        e.sheet.clips.retain(|c| c.name == "idle");
        e.motions = vec![Motion {
            frames: vec![],
            states: [Some(2), Some(16), None],
            clip: "idle".into(),
            origin_offset: None,
            native_bounds: None,
        }];
        NpcPack {
            entries: vec![e.clone()],
        }
        .validate()
        .unwrap();
        let mut o = observation();
        o.pool = Pool::PlayerMachine;
        o.stage = 8;
        o.id = 0x48;
        o.graphics_set = 0x4a;
        assert_eq!(e.clip(&o), None);
        o.state[1] = 16;
        assert_eq!(e.clip(&o), Some(0));
        e.object_ids = vec![1];
        assert!(NpcPack {
            entries: vec![e.clone()]
        }
        .validate()
        .is_err());
        e.object_ids = vec![0x48];
        e.stages.push(0);
        assert!(NpcPack { entries: vec![e] }.validate().is_err());
    }

    #[test]
    fn native_priority_and_oam_order_control_occlusion() {
        assert!(!sprite_wins(0b1000, 0xff, 2, 6), "foreground BG wins");
        assert!(sprite_wins(0b1100, 0xff, 2, 6), "NPC beats background");
        assert!(
            !sprite_wins(0b1111, 2, 3, 6),
            "earlier OAM remains in front"
        );
        assert!(
            sprite_wins(0b1111, 9, 1, 6),
            "NPC takes original OAM position"
        );
        assert!(
            !sprite_wins(0, 0xff, 3, 6),
            "disabled OBJ/window is respected"
        );
    }

    #[test]
    fn one_rom_actor_selects_distinct_banks_for_disjoint_poses() {
        let mut cape = entry();
        cape.id = "sigma_cape".into();
        cape.sheet
            .clips
            .retain(|c| c.name == "idle" || c.name == "fly");
        cape.motions = vec![Motion {
            frames: vec![0, 1, 2, 3],
            states: [Some(4), None, None],
            clip: "fly".into(),
            origin_offset: None,
            native_bounds: None,
        }];
        let mut human = cape.clone();
        human.id = "sigma_human".into();
        human.motions[0].frames = vec![4, 5];
        human.motions[0].states = [None; 3];
        let pack = NpcPack {
            entries: vec![human.clone(), cape.clone()],
        };
        pack.validate().unwrap();
        let mut o = observation();
        o.state[0] = 4;
        for (f, want) in [
            (0, "sigma_cape"),
            (3, "sigma_cape"),
            (4, "sigma_human"),
            (5, "sigma_human"),
        ] {
            o.frame = f;
            let chosen = pack
                .entries
                .iter()
                .find(|e| e.matches(&o) && e.clip(&o).is_some())
                .unwrap();
            assert_eq!(chosen.id, want);
        }
        human.motions[0].frames.push(3);
        assert!(NpcPack {
            entries: vec![human, cape]
        }
        .validate()
        .is_err());
    }

    #[test]
    fn motion_offsets_preserve_forehead_anchor_across_effect_states() {
        let mut e = entry();
        e.sheet
            .clips
            .retain(|c| c.name == "idle" || c.name == "fly");
        e.motions = vec![Motion {
            frames: vec![8],
            states: [Some(12), None, None],
            clip: "fly".into(),
            origin_offset: Some([0, -23]),
            native_bounds: None,
        }];
        let mut o = observation();
        o.frame = 8;
        o.state[0] = 12;
        assert_eq!(e.motion(&o).unwrap().origin_offset, Some([0, -23]));
        assert_eq!(62 + e.motion(&o).unwrap().origin_offset.unwrap()[1], 39);
    }

    #[test]
    fn facing_uses_each_native_layout_direction_and_each_sheet_direction() {
        let mut e = entry();
        assert!(!mirrored(&e, false));
        assert!(mirrored(&e, true));
        e.native_faces_right = true;
        assert!(mirrored(&e, false));
        assert!(!mirrored(&e, true));
        e.sheet.source_faces_right = Some(true);
        assert!(!mirrored(&e, false));
        assert!(mirrored(&e, true));
    }

    #[test]
    fn real_rom_npc_art_preserves_emulated_memory_and_restores_native_presentation() {
        let Some(rom) = std::env::var_os("MMX_ROM").and_then(|p| std::fs::read(p).ok()) else {
            return eprintln!("MMX_ROM not set; skipping NPC real-ROM test");
        };
        let mut base = Game::from_rom(rom.clone()).unwrap();
        base.set_npc_audit(true).unwrap();
        crate::vs_stages::start_stage(&mut base, &crate::vs_stages::ARENAS[0]).unwrap();
        base.set_widescreen(crate::Widescreen::W16_10);
        base.set_wide_gameplay(true);
        let mut hd = Game::from_rom(rom).unwrap();
        hd.set_widescreen(crate::Widescreen::W16_10);
        hd.set_wide_gameplay(true);
        let mut e = entry();
        e.object_ids = (0..=255).collect();
        e.graphics_sets.clear();
        e.sheet.clips = (0..128)
            .map(|f| BoneClip {
                name: format!("frame_{f:02x}"),
                fps: 60.0,
                looped: true,
                frames: vec![BoneFrame {
                    width: 64,
                    height: 64,
                    pivot: [32, 32],
                    rgba: [253, 1, 249, 255].repeat(64 * 64),
                }],
            })
            .collect();
        e.sheet.clips.push(e.sheet.clips[0].clone());
        e.sheet.clips.last_mut().unwrap().name = "idle".into();
        hd.set_npc_pack(NpcPack { entries: vec![e] }).unwrap();
        hd.load_state(&base.save_state()).unwrap();
        let mut seen = false;
        let mut seen_margin = false;
        for frame in 0..600 {
            let pads = crate::Pads {
                p1: crate::BTN_RIGHT | if frame % 90 < 20 { crate::BTN_B } else { 0 },
                p2: 0,
            };
            base.step(pads);
            hd.step(pads);
            base.take_audio();
            hd.take_audio();
            assert_eq!(
                base.wram(),
                hd.wram(),
                "NPC art wrote WRAM at frame {frame}"
            );
            assert_eq!(base.oam(), hd.oam(), "NPC art wrote OAM at frame {frame}");
            assert_eq!(
                base.vram(),
                hd.vram(),
                "NPC art wrote VRAM at frame {frame}"
            );
            assert_eq!(
                base.cgram(),
                hd.cgram(),
                "NPC art wrote CGRAM at frame {frame}"
            );
            seen |= hd.npc_drawn_pixels() > 0 && hd.frame().0.contains(&0xFD01F9);
            seen_margin |= hd.npc_drawn_margin_pixels() > 0;
        }
        assert!(
            seen,
            "no native enemy emitter selected the installed NPC sheet"
        );
        assert!(
            seen_margin,
            "NPC sheet was never selected in the widescreen margins"
        );
        hd.clear_npc_pack();
        for _ in 0..3 {
            base.step(crate::Pads::default());
            hd.step(crate::Pads::default());
        }
        assert_eq!(
            base.frame(),
            hd.frame(),
            "clearing pack did not restore native art"
        );
    }
}
