//! X3 boss art decoded at load time from the user's ROM. No image assets.
use super::*;
use std::collections::HashMap;

const SIDE: usize = 128;
type Canvas = [u8; SIDE * SIDE];

fn graphics(rom: &[u8], id: u8) -> Result<Vec<u8>, String> {
    let entry = 0x86F730 + 5 * u32::from(id);
    let size = usize::from(word(rom, entry + 5)?);
    let mut input = off(long(rom, entry + 2)?);
    let mut out = Vec::with_capacity(size);
    let next = |input: &mut usize| -> Result<u8, String> {
        let b = *rom.get(*input).ok_or("truncated X3 graphics")?;
        *input += 1;
        Ok(b)
    };
    while out.len() < size {
        let control = next(&mut input)?;
        for bit in (0..8).rev() {
            if out.len() >= size { break; }
            let value = next(&mut input)?;
            if control & (1 << bit) != 0 {
                let distance = (usize::from(value & 3) << 8) | usize::from(next(&mut input)?);
                if distance == 0 || distance > out.len() { return Err("invalid X3 graphics back-reference".into()); }
                for _ in 0..value >> 2 { out.push(out[out.len() - distance]); }
            } else { out.push(value); }
        }
    }
    if out.len() != size || size % 32 != 0 { return Err("invalid X3 graphics length".into()); }
    Ok(out)
}

fn canvas(rom: &[u8], layout: u32, page: &[u8]) -> Result<Canvas, String> {
    let mut out = [0; SIDE * SIDE];
    let n = byte(rom, layout)?;
    for i in (0..u32::from(n)).rev() {
        let e = layout + 1 + i * 4;
        let a = byte(rom, e)?;
        let (x, y, tile) = (byte(rom, e + 1)? as i8, byte(rom, e + 2)? as i8, byte(rom, e + 3)?);
        let size = if a & 0x20 != 0 { 16 } else { 8 };
        for py in 0..size { for px in 0..size {
            let sx = if a & 0x40 != 0 { size - 1 - px } else { px };
            let sy = if a & 0x80 != 0 { size - 1 - py } else { py };
            // Streamed Vile bank $7000 is normalized to tile zero below;
            // attribute bit 0 therefore does not add another 256 tiles.
            let t = (usize::from(tile) + sx / 8 + 16 * (sy / 8)) * 32;
            let data = page.get(t..t + 32).ok_or("X3 layout exceeds graphics page")?;
            let c = pixel(data, sx % 8, sy % 8);
            if c == 0 { continue; }
            let (dx, dy) = (64 + i16::from(x) + px as i16, 64 + i16::from(y) + py as i16);
            if !(0..128).contains(&dx) || !(0..128).contains(&dy) { return Err("X3 boss pose exceeds canvas".into()); }
            out[dy as usize * SIDE + dx as usize] = c;
        }}
    }
    Ok(out)
}

fn visible_bottom(image: &Canvas) -> i16 {
    image.iter().rposition(|&c| c != 0).map_or(16, |i| (i / SIDE) as i16 - 64 + 1)
}

fn stream_vile(rom: &[u8], frame: usize, page: &mut [u8]) -> Result<(), String> {
    let table = 0x85F1D7;
    let mut p = 0x850000 | ((table + u32::from(word(rom, table + frame as u32 * 2)?)) & 0xFFFF);
    for _ in 0..16 {
        let size = usize::from(byte(rom, p)?) * 16;
        if size == 0 { return Ok(()); }
        let src = long(rom, p + 1)?;
        let dest = word(rom, p + 4)?;
        let offset = usize::from((dest & 0x7FFF).checked_sub(0x7000).ok_or("X3 Vile DMA below bank")?) * 2;
        if offset + size > 0x800 { return Err("X3 Vile DMA exceeds bank".into()); }
        for k in 0..size { page[offset + k] = byte(rom, src + k as u32)?; }
        if dest & 0x8000 != 0 { return Ok(()); }
        p += 6;
    }
    Err("unterminated X3 Vile DMA".into())
}

#[derive(Clone)]
struct Block { x: i16, y: i16, quarters: [[u8; 64]; 4], live: Vec<usize> }

fn blocks(image: &Canvas, ox: i16, oy: i16) -> Vec<Block> {
    let mut out = Vec::new();
    for by in -1..8 { for bx in -1..8 {
        let (x, y) = (-64 + ox + bx * 16, -64 + oy + by * 16);
        let mut quarters = [[0; 64]; 4];
        for (q, tile) in quarters.iter_mut().enumerate() {
            for py in 0..8 { for px in 0..8 {
                let (sx, sy) = (64 + x + (q % 2 * 8 + px) as i16, 64 + y + (q / 2 * 8 + py) as i16);
                if (0..128).contains(&sx) && (0..128).contains(&sy) { tile[py * 8 + px] = image[sy as usize * SIDE + sx as usize]; }
            }}
        }
        let live: Vec<_> = (0..4).filter(|&q| quarters[q].iter().any(|&c| c != 0)).collect();
        if !live.is_empty() { out.push(Block { x, y, quarters, live }); }
    }}
    out.sort_by_key(|b| std::cmp::Reverse(b.live.len()));
    out
}

fn tile_bytes(pixels: &[u8; 64]) -> [u8; 32] {
    let mut out = [0; 32];
    for y in 0..8 { for x in 0..8 {
        let c = pixels[y * 8 + x];
        for plane in 0..4 { out[(plane / 2) * 16 + y * 2 + plane % 2] |= (c >> plane & 1) << (7 - x); }
    }}
    out
}

/// Re-tile the composited native pixels without changing them. Native X3
/// layouts can use ten big sprites, but a shadow page has only three tile
/// rows. Eight big blocks plus sparse 8px pieces fit the complete body.
fn pack(image: &Canvas, tiles: &mut Vec<u8>, index: &mut HashMap<[u8; 32], u16>) -> Result<Frame, String> {
    let mut best = None;
    for ox in [0, 8] { for oy in [0, 8] {
        let blocks = blocks(image, ox, oy);
        let big = blocks.iter().take(8).take_while(|b| b.live.len() > 1).count();
        let small = blocks[big..].iter().map(|b| b.live.len()).sum::<usize>();
        if big * 4 + small <= PAGE_TILES && best.as_ref().is_none_or(|(score, _)| (big + small, big * 4 + small) < *score) {
            best = Some(((big + small, big * 4 + small), (blocks, big)));
        }
    }}
    let (_, (blocks, big)) = best.ok_or("X3 pose exceeds shadow tile page")?;
    let free: Vec<_> = (32..48).chain(big * 2..16).chain(16 + big * 2..32).collect();
    let mut small = 0;
    let mut sprites = Vec::new();
    let mut used = vec![NO_TILE; PAGE_TILES];
    for (i, b) in blocks.iter().enumerate() {
        let large = i < big;
        for q in if large { vec![0,1,2,3] } else { b.live.clone() } {
            let slot = if large { 2 * i + [0,1,16,17][q] } else { let slot = free[small]; small += 1; slot };
            let bytes = tile_bytes(&b.quarters[q]);
            let tile = *index.entry(bytes).or_insert_with(|| { let tile = (tiles.len() / 32) as u16; tiles.extend_from_slice(&bytes); tile });
            used[slot] = tile;
            if !large { sprites.push(Sprite { x: (b.x + (q % 2 * 8) as i16) as i8,
                y: (b.y + (q / 2 * 8) as i16) as i8, big: false, tile: slot as u8, hflip: false, vflip: false }); }
        }
        if large { sprites.push(Sprite { x: b.x as i8, y: b.y as i8, big: true, tile: (2 * i) as u8, hflip: false, vflip: false }); }
    }
    Ok(Frame { name: "x3 boss", sprites, tiles_used: used })
}

/// Extract on-foot Vile MK-II or humanoid Sigma from headerless X3 USA.
/// Pose pixels are native; movement uses held native stances where the ROM
/// has no walking cycle. No external art or generated animation is used.
pub fn extract_x3(rom: &[u8], character: Character) -> Result<BossSet, String> {
    if rom.get(0x7FC0..0x7FCA) != Some(crate::zero_data::X3_TITLE)
        || crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC).checksum(rom) != crate::zero_data::X3_CRC32 {
        return Err("requires original Mega Man X3 (USA) ROM".into());
    }
    let (set, gfx, pal, base, expected) = match character {
        Character::Vile => (0x77u32, 0x74, 0x120, 64, 16),
        Character::Sigma => (0xB1, 0xCE, 0x1DC, 0, 45),
        _ => return Err("X3 boss extraction supports Vile and Sigma".into()),
    };
    let source = graphics(rom, gfx)?;
    let mut page = vec![0; 256 * 32];
    page[base * 32..base * 32 + source.len()].copy_from_slice(&source);
    let group = 0x860000 | u32::from(word(rom, 0x868180 + pal)?);
    let colors = 0x8C0000 | u32::from(word(rom, group + 1)?);
    let mut palette = [0; 16];
    for (i, c) in palette.iter_mut().enumerate() { *c = word(rom, colors + i as u32 * 2)?; }
    let table = long(rom, SET_TABLE + set * 3)?;
    if (long(rom, SET_TABLE + (set + 1) * 3)? - table) / 3 != expected { return Err("unexpected X3 boss layouts".into()); }
    let mut frames = Vec::new();
    let mut tiles = Vec::new();
    let mut index = HashMap::new();
    let mut bottom = 16;
    for f in 0..expected as usize {
        let mut page = page.clone();
        if character == Character::Vile { stream_vile(rom, f, &mut page)?; }
        let image = canvas(rom, long(rom, table + f as u32 * 3)?, &page)?;
        if f == 0 { bottom = visible_bottom(&image); }
        let mut frame = pack(&image, &mut tiles, &mut index)?;
        // Align grounded movement/dash stances to the standing soles. Air
        // states use separate native poses and retain their relative offsets.
        if (character == Character::Sigma && f == 1) || (character == Character::Vile && f == 8) {
            let dy = bottom - visible_bottom(&image);
            for sprite in &mut frame.sprites { sprite.y = (i16::from(sprite.y) + dy) as i8; }
        }
        frames.push(frame);
    }
    let (run_frames, jump_frame, fall_frame) = if character == Character::Vile {
        (vec![0], Some(4), Some(7))
    } else { (vec![1], Some(2), Some(6)) };
    Ok(BossSet { source: BossSource::X3, tiles, palette, frames, idle_frame: 0,
        run_frames, jump_frame, fall_frame, y_offset: 16 - bottom, coverage: Vec::new() }.ranked())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x3_bosses_preserve_all_rom_pixels_in_four_player_pages() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../roms/Mega Man X3 (USA).sfc");
        let Ok(rom) = std::fs::read(path) else { return };
        for (character, set_id, gfx, base, count) in [
            (Character::Vile, 0x77, 0x74, 64, 16), (Character::Sigma, 0xB1, 0xCE, 0, 45),
        ] {
            let set = extract_x3(&rom, character).unwrap();
            assert_eq!(set.source, BossSource::X3);
            assert_eq!(set.frames.len(), count);
            let static_data = graphics(&rom, gfx).unwrap();
            let mut static_page = vec![0; 8192];
            static_page[base * 32..base * 32 + static_data.len()].copy_from_slice(&static_data);
            let table = long(&rom, SET_TABLE + set_id * 3).unwrap();
            let mut floor = 16;
            for f in 0..count {
                let mut source_page = static_page.clone();
                if character == Character::Vile { stream_vile(&rom, f, &mut source_page).unwrap(); }
                let mut expected = canvas(&rom, long(&rom, table + f as u32 * 3).unwrap(), &source_page).unwrap();
                if f == 0 { floor = visible_bottom(&expected); }
                if (character == Character::Sigma && f == 1) || (character == Character::Vile && f == 8) {
                    let dy = floor - visible_bottom(&expected);
                    let original = expected;
                    expected = [0; SIDE * SIDE];
                    for y in 0..SIDE { for x in 0..SIDE {
                        let yy = y as i16 + dy;
                        if (0..128).contains(&yy) { expected[yy as usize * SIDE + x] = original[y * SIDE + x]; }
                    }}
                }
                let frame = &set.frames[f];
                let allowance = crate::zero::player_art_slots(character);
                assert!(frame.sprites.len() <= allowance, "{character:?} pose {f} loses pieces");
                let page = set.page(f);
                let mut actual = [0; SIDE * SIDE];
                for s in frame.sprites.iter().rev() {
                    let n = if s.big { 16 } else { 8 };
                    for y in 0..n { for x in 0..n {
                        let slot = usize::from(s.tile) + x / 8 + 16 * (y / 8);
                        let c = pixel(&page[slot * 32..slot * 32 + 32], x % 8, y % 8);
                        if c != 0 { actual[(64 + s.y as i16 + y as i16) as usize * SIDE + (64 + s.x as i16 + x as i16) as usize] = c; }
                    }}
                }
                assert_eq!(actual.as_slice(), expected.as_slice(), "{character:?} pose {f} pixels changed");
                if f == 0 { assert_eq!(visible_bottom(&actual) + set.y_offset, 16); }
            }
            assert!(set.run_frames.iter().all(|&f|f < 20));
        }
        assert!(extract_x3(&rom, Character::X).is_err());
        let mut corrupt = rom;
        corrupt[0x10000] ^= 1;
        assert!(extract_x3(&corrupt, Character::Vile).is_err());
    }
}
