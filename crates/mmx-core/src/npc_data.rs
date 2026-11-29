//! Generic, uncapped native NPC references extracted from the user's X1 ROM.
//! No copyrighted art is compiled into the program.

use crate::bone_animation::BoneFrame;
use crate::hooks::{HookId, HookMap};

#[derive(Debug, Clone, Copy)]
pub struct ObjectSource {
    pub object_id: u8,
    pub layout_set: u8,
    pub graphics_set: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct SpawnRecord {
    /// Native allocator kind:3 is the enemy pool. Other kinds include
    /// pickups, environment helpers and stage triggers.
    pub kind: u8,
    pub id: u8,
    pub subtype: u8,
    pub section: u8,
    pub position: [u16; 2],
    pub source: u32,
}

/// The column spawner's complete native stage event table. The game loads
/// 257 column pointers at$7E:F800 and5-byte {flag,y,ROMrecord} entries;
/// each ROM record is in bank$85. Spawn flags do not remove inventory entries.
pub fn stage_spawns(rom: &[u8], wram: &[u8]) -> Result<Vec<SpawnRecord>, String> {
    if wram.len() < 0x10000 {
        return Err("WRAM capture must include nativeF800column directory".into());
    }
    let rd = |at: usize| u16::from_le_bytes([wram[at], wram[at + 1]]) as usize;
    let mut records = Vec::new();
    for column in 0..256 {
        let (lo, hi) = (rd(0xf800 + column * 2), rd(0xf800 + (column + 1) * 2));
        if lo < 0xfa02 || hi < lo || hi > 0xffff || (hi - lo) % 5 != 0 {
            return Err(format!(
                "invalid native spawn column{column}:{lo:04x}..{hi:04x}"
            ));
        }
        for at in (lo..hi).step_by(5) {
            if at + 5 > wram.len() {
                return Err("spawn record exceedsWRAM".into());
            }
            let source = 0x850000 | rd(at + 3) as u32;
            let tag = byte(rom, source)?;
            records.push(SpawnRecord {
                kind: tag & 15,
                id: byte(rom, source + 3)?,
                subtype: byte(rom, source + 4)?,
                section: tag & 0xf8,
                position: [
                    u16::from(byte(rom, source + 5)?)
                        | (u16::from(byte(rom, source + 6)? & 31) << 8),
                    word(rom, source + 1)?,
                ],
                source,
            });
        }
    }
    Ok(records)
}

fn off(a: u32) -> usize {
    (((a >> 16) & 127) * 32768 + (a & 32767)) as usize
}
fn byte(rom: &[u8], a: u32) -> Result<u8, String> {
    rom.get(off(a))
        .copied()
        .ok_or_else(|| format!("missing ROM address {a:06x}"))
}
fn word(rom: &[u8], a: u32) -> Result<u16, String> {
    Ok(u16::from_le_bytes([byte(rom, a)?, byte(rom, a + 1)?]))
}
fn long(rom: &[u8], a: u32) -> Result<u32, String> {
    Ok(u32::from(word(rom, a)?) | u32::from(byte(rom, a + 2)?) << 16)
}

/// Normal enemy graphics initialization, read from the resolved instruction
/// operands. Scripted boss/helper objects can override these sets; use a live
/// emitter observation to verify their identity before binding a pack.
pub fn object_catalog(rom: &[u8]) -> Result<Vec<ObjectSource>, String> {
    let hooks = HookMap::resolve(rom);
    let init = hooks
        .get(HookId::ObjGfxInit)
        .ok_or("object graphics initializer missing")?;
    let table = word(rom, init + 14)?;
    (1..=0x69)
        .map(|object_id| {
            let at = 0x860000 | u32::from(table + 2 * (u16::from(object_id) - 1));
            Ok(ObjectSource {
                object_id,
                layout_set: byte(rom, at)?,
                graphics_set: byte(rom, at + 1)?,
            })
        })
        .collect()
}

/// Full native layout count, independent of the player's48-tile repack.
pub fn frame_count(rom: &[u8], layout_set: u8) -> Result<usize, String> {
    let a = long(rom, 0x8d8000 + 3 * u32::from(layout_set))?;
    let b = long(rom, 0x8d8000 + 3 * (u32::from(layout_set) + 1))?;
    let len = b
        .checked_sub(a)
        .filter(|n| n % 3 == 0)
        .ok_or("nonmonotonic layout directory; use explicitly observed frame indices")?
        / 3;
    if len == 0 || len > 128 {
        return Err("layout count outside1..128; use explicitly observed frame indices".into());
    }
    Ok(len as usize)
}

fn color(tile: &[u8], x: usize, y: usize) -> usize {
    let bit = 7 - x;
    usize::from(tile[2 * y] >> bit & 1)
        | usize::from(tile[2 * y + 1] >> bit & 1) << 1
        | usize::from(tile[16 + 2 * y] >> bit & 1) << 2
        | usize::from(tile[17 + 2 * y] >> bit & 1) << 3
}

/// Assemble every native OAM piece using original geometry and tile indices.
/// Transparent padding is cropped and the pivot remains the object origin.
/// `palette` may be an actual resident CGRAM ramp or a known native ROM ramp.
pub fn extract_pose(
    rom: &[u8],
    layout_set: u8,
    graphics_set: u8,
    frame: u8,
    palette: [u16; 16],
) -> Result<BoneFrame, String> {
    let table = crate::boss_data::graphics_table(rom)?;
    let tiles = crate::boss_data::decompress(rom, table, graphics_set)?;
    let list = long(rom, 0x8d8000 + 3 * u32::from(layout_set))?;
    let layout = long(rom, list + 3 * u32::from(frame))?;
    let n = usize::from(byte(rom, layout)?);
    if n == 0 || n > 128 {
        return Err(format!("invalid native layout piece count:{n}"));
    }
    let mut pieces = Vec::new();
    for i in 0..n {
        let a = layout + 1 + 4 * i as u32;
        let attr = byte(rom, a + 3)?;
        pieces.push((
            i32::from(byte(rom, a)? as i8),
            i32::from(byte(rom, a + 1)? as i8),
            if attr & 0x20 != 0 { 16 } else { 8 },
            usize::from(byte(rom, a + 2)?),
            attr,
        ));
    }
    let left = pieces.iter().map(|p| p.0).min().unwrap();
    let top = pieces.iter().map(|p| p.1).min().unwrap();
    let width = (pieces.iter().map(|p| p.0 + p.2).max().unwrap() - left) as usize;
    let height = (pieces.iter().map(|p| p.1 + p.2).max().unwrap() - top) as usize;
    if width > 512 || height > 512 {
        return Err("native NPC bounds exceed512pixels".into());
    }
    let mut rgba = vec![0; width * height * 4];
    for (x, y, size, t, attr) in pieces.into_iter().rev() {
        for dy in 0..size {
            for dx in 0..size {
                let sx = if attr & 0x40 != 0 { size - 1 - dx } else { dx } as usize;
                let sy = if attr & 0x80 != 0 { size - 1 - dy } else { dy } as usize;
                let t = (t & 0x100) | ((t + 16 * (sy / 8)) & 0xf0) | ((t + sx / 8) & 0xf);
                let source = tiles
                    .get(t * 32..t * 32 + 32)
                    .ok_or_else(|| format!("native layout uses missing tile{t:03x}"))?;
                let c = color(source, sx % 8, sy % 8);
                if c == 0 {
                    continue;
                }
                let word = palette[c];
                let expand = |shift: u32| (((word >> shift) & 31u16) * 255u16 / 31u16) as u8;
                let at = ((y - top + dy) as usize * width + (x - left + dx) as usize) * 4;
                rgba[at..at + 4].copy_from_slice(&[expand(0), expand(5), expand(10), 255]);
            }
        }
    }
    let mut bounds = [width, height, 0, 0];
    for (p, px) in rgba.chunks_exact(4).enumerate() {
        if px[3] != 0 {
            let (x, y) = (p % width, p / width);
            bounds[0] = bounds[0].min(x);
            bounds[1] = bounds[1].min(y);
            bounds[2] = bounds[2].max(x + 1);
            bounds[3] = bounds[3].max(y + 1);
        }
    }
    if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
        return Err("native pose is empty".into());
    }
    let w = bounds[2] - bounds[0];
    let h = bounds[3] - bounds[1];
    let mut crop = Vec::new();
    for y in bounds[1]..bounds[3] {
        crop.extend_from_slice(&rgba[(y * width + bounds[0]) * 4..(y * width + bounds[2]) * 4]);
    }
    Ok(BoneFrame {
        width: w as u16,
        height: h as u16,
        pivot: [
            -left as i16 - bounds[0] as i16,
            -top as i16 - bounds[1] as i16,
        ],
        rgba: crop,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_spawn_inventory_preserves_spawned_entries_and_script_parameters() {
        let mut rom = vec![0; 0x30000];
        let at = off(0x85e000);
        rom[at..at + 7].copy_from_slice(&[0x13, 0x2c, 1, 0x0b, 0x80, 0xde, 5]);
        let mut wram = vec![0; 0x20000];
        for c in 0..=256 {
            wram[0xf800 + c * 2..0xf802 + c * 2]
                .copy_from_slice(&(if c == 0 { 0xfa02u16 } else { 0xfa07u16 }).to_le_bytes());
        }
        wram[0xfa02..0xfa07].copy_from_slice(&[1, 0x2c, 1, 0, 0xe0]);
        let record = stage_spawns(&rom, &wram).unwrap();
        assert_eq!(record.len(), 1);
        assert_eq!(
            (
                record[0].kind,
                record[0].id,
                record[0].subtype,
                record[0].section
            ),
            (3, 0x0b, 0x80, 0x10)
        );
        assert_eq!(record[0].position, [1502, 300]);
    }
    #[test]
    fn actual_rom_catalog_and_full_boss_geometry_are_independent_of_playable_aliases() {
        let Some(rom) = std::env::var_os("MMX_ROM").and_then(|p| std::fs::read(p).ok()) else {
            return eprintln!("MMX_ROM not set; skipping NPC native extraction");
        };
        let rom = if rom.len() % 32768 == 512 {
            &rom[512..]
        } else {
            &rom[..]
        };
        let catalog = object_catalog(rom).unwrap();
        for (id, layout, graphics) in [
            (0x02, 0x67, 0x61),
            (0x22, 0x2f, 0x2d),
            (0x30, 0x50, 0x4e),
            (0x26, 0x99, 0x8e),
            (0x65, 0xa1, 0x99),
        ] {
            let source = catalog.iter().find(|s| s.object_id == id).unwrap();
            assert_eq!((source.layout_set, source.graphics_set), (layout, graphics));
            let pose = extract_pose(rom, layout, graphics, 0, [0x7fff; 16]).unwrap();
            assert!(
                pose.width > 8 && pose.height > 8 && pose.rgba.chunks_exact(4).any(|p| p[3] == 255)
            );
            assert!((1..=128).contains(&frame_count(rom, layout).unwrap()));
            if id == 0x22 {
                assert!(
                    pose.width > 100 && pose.height > 70,
                    "Bee Blader was truncated to a playable shadow page"
                );
            }
        }
    }
}
