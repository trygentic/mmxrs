//! Per-player read-only views using the mmx-bridge observation schema.
use mmx_core::{ram, Game};
use serde::Serialize;
#[derive(Serialize)]
struct Enemy {
    slot: usize,
    id: u8,
    x: u16,
    y: u16,
    hp: u8,
    contact: u8,
    /// mmx-obs/6: the slot's state byte (+0x03), its animation id (+0x14) and the frames left in that animation frame (+0x13).
    /// Measured 20 Oct 2026 on Chill Penguin: his standing slide shows as anim 0x3f/0x42/0x45/0x48 for 40 frames before he moves
    /// (state 2 -> 4 on the move); after a landing 0x60/0x63/0x66/0x69. The text can say the slide is coming instead of "still".
    state: u8,
    anim: u8,
    anim_left: u8,
}

#[derive(Serialize)]
struct Obj {
    slot: usize,
    id: u8,
    state: u8,
    x: u16,
    y: u16,
    contact: u8,
    hp: u8,
}

#[derive(Serialize)]
struct Pickup {
    slot: usize,
    kind: u8,
    sub: u8,
    x: u16,
    y: u16,
    timer: u8,
}

/// Typed observation, schema `mmx-obs/0`. Raw units: pixels (u16 positions),
/// signed 1/256-px-per-frame velocities as the game stores them, HP points.
#[derive(Serialize)]
struct Obs {
    schema: &'static str,
    generation: u32,
    frame: u64,
    mode: [u8; 4],
    pause: u8,
    level: u8,
    lives: u8,
    rng: u8,
    camera: [u16; 2],
    x: Player,
    enemies: Vec<Enemy>,
    /// Pickups (`$1428`, 8 slots): dropped energy, 1-ups; `kind` is the slot's id byte, `sub` the byte after it (observed: distinguishes small/large).
    pickups: Vec<Pickup>,
    /// Every live slot of the item/object table (`$1428`, 16 slots of `$40`): boss projectiles and sculptures live here too
    /// (Chill Penguin's ice breath is id 26 state 2 moving 2 px/frame along the floor; the sculptures id 26 state 4+, 8 HP, 4 contact; the ceiling lever id 18).
    objects: Vec<Obj>,
    /// Effects-table objects (`$1928`, 31 slots) with id <= 8: dropped energy (id 2 = small life, observed consumed on contact at ground level) and the like; debris (0x09) and sparks (0x0f) are left out.
    effects: Vec<Pickup>,
    /// Active shots: X's and enemies' in `ITEMS_BASE` (X's buster caps at 3) plus X's charged shot in `SHOTS_BASE`. Measured: a Y press at any cadence spawns one; a release at charge 4 spawns the charged one.
    shots: u8,
    terrain: Terrain,
    /// The same scan toward -x (X's leading edge on the left), for walking left; `pit_behind_px` is then toward +x.
    terrain_back: Terrain,
    pad1_held: u16,
    checksum: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    wram_sha256: Option<String>,
}

/// Terrain around X, decoded from the live screen map (`$7E:2000`), the
/// screen table (`$7E:E800`) and the stage's per-block collision bytes in ROM
/// (long pointer at `$0B92`), the same lookup the ROM's terrain phase uses
/// (`$84:90B3`/`$84:916A`; see docs/coop.md "Walls"). Objects (cars, moving
/// platforms, collapsing chunks already fallen) are not map cells; `on_ground`
/// includes them via the game's own flags. Distances are from X's leading edge
/// (anchor + 8 px) in the facing direction; `null` means none within `scan`.
#[derive(Serialize)]
struct Terrain {
    on_ground: bool,
    wall_left: bool,
    wall_right: bool,
    /// Floor-top y under X's feet (first floor cell at or below anchor y + 17), or null.
    floor_top: Option<i32>,
    /// Pixels ahead to the first column with no floor down to the death line.
    pit_ahead_px: Option<i32>,
    /// Width of that pit in px (columns until floor returns), when one is ahead.
    pit_width_px: Option<i32>,
    /// Topmost floor y in the far-side column (landing height; may be above X's feet), when a pit is ahead.
    pit_far_floor_top: Option<i32>,
    /// Pixels ahead to the first solid cell at body height.
    wall_ahead_px: Option<i32>,
    /// Height of that wall above X's feet, in px, scanned up its column (capped at 192), when a wall is ahead.
    wall_top_px: Option<i32>,
    /// A ledge (platform face above X's body): pixels ahead to the first column within 64 px that is solid somewhere
    /// between 24 and 96 px above the feet while open at body height; and that column's lowest solid cell's height above the feet.
    ledge_ahead_px: Option<i32>,
    ledge_bottom_px: Option<i32>,
    /// Thickness of that ledge: solid cells above its bottom cell, in px (capped at 128; a platform is thin, a wall under a ceiling is not).
    ledge_thick_px: Option<i32>,
    /// Pixels behind (toward -x, from the trailing edge) to the first column with no floor down to the death line, within 64 px.
    pit_behind_px: Option<i32>,
    scan_px: i32,
    /// mmx-obs/7: the nearest ladder (collision classes 0x12 body, 0x13 top) within 64 px either side: its column's x offset from X
    /// (signed, px), its lowest body cell's bottom edge above X's feet (px; negative when the ladder reaches below the feet) and its
    /// top cell's top above the feet. Spark Mandrill's first ladder hangs 65 px above the floor: a jump with Up held grabs it.
    ladder_dx: Option<i32>,
    ladder_bottom_px: Option<i32>,
    ladder_top_px: Option<i32>,
}

fn coll_class(game: &Game, x: i32, y: i32) -> Option<u8> {
    if !(0..8192).contains(&x) || !(0..8192).contains(&y) {
        return None;
    }
    let (x, y) = (x as usize, y as usize);
    let w = game.wram();
    let screen = w[0xE800 + (y >> 8) * 32 + (x >> 8)] as usize;
    let o = 0x2000 + screen * 0x200 + ((y >> 4) & 15) * 32 + ((x >> 4) & 15) * 2;
    let map = u16::from_le_bytes([w[o], w[o + 1]]) as u32;
    let p = u32::from_le_bytes([w[0x0B92], w[0x0B93], w[0x0B94], 0]);
    Some(game.rom_read(p + map) & 0x3F)
}
fn is_solid(c: u8) -> bool {
    c >= 0x33
}
/// Classes 0x0D/0x0E are water (Launch Octopus: the sea over 0x3B floors), not slopes; 0x3F is spikes (instant death), never a floor.
const SPIKE: u8 = 0x3F;
fn is_floor(c: u8) -> bool {
    c != SPIKE && (is_solid(c) || (0x01..=0x0C).contains(&c) || c == 0x11 || c == 0x13)
}

/// First floor-top y at column `x` from `y0` down to `y_max` (16-px rows), or None.
fn floor_top_at(game: &Game, x: i32, y0: i32, y_max: i32) -> Option<i32> {
    let mut y = y0;
    while y <= y_max {
        let cls = coll_class(game, x, y);
        if cls == Some(SPIKE) {
            return None; // a fall onto spikes is a pit
        }
        if cls.is_some_and(is_floor) {
            return Some(y & !15);
        }
        y += 16;
    }
    None
}

/// `ahead` is toward the stage goal (+x on the Highway), not X's facing: after a
/// hit X faces the attacker, and a predicate that followed the facing reported a
/// pit behind him as "ahead".
fn terrain(game: &Game, px: i32, py: i32, dir: i32, cam_y: i32, flags: u8) -> Terrain {
    let feet = py + 17;
    // The ROM kills X once Y >= camY + 256; floor below that line cannot save it.
    let death = cam_y + 256 + 16;
    let scan = 128;
    let edge = px + dir * 8;
    let mut pit_ahead = None;
    let mut pit_width = None;
    let mut far_top = None;
    let mut wall_ahead = None;
    let mut d = 0;
    while d <= scan {
        let x = edge + dir * d;
        if wall_ahead.is_none()
            && d > 0
            && [-8, 0, 8]
                .iter()
                .any(|dy| coll_class(game, x, py + dy).is_some_and(is_solid))
        {
            wall_ahead = Some(d);
        }
        let top = floor_top_at(game, x, feet, death);
        if pit_ahead.is_none() && top.is_none() {
            pit_ahead = Some(d);
        } else if pit_ahead.is_some() && pit_width.is_none() && top.is_some() {
            pit_width = Some(d - pit_ahead.unwrap());
            // The far side may be HIGHER than X's feet (a ledge): report the topmost
            // floor in that column from well above the head down, not the first below the feet.
            far_top = floor_top_at(game, x, feet - 96, death).or(top);
        }
        d += 4;
    }
    // Wall height: walk up the wall's column (one cell past its face) from the feet until a non-solid cell; 192 means at least that.
    let wall_top = wall_ahead.map(|d| {
        let x = edge + dir * (d + 8);
        let mut h = 0;
        while h < 192 && coll_class(game, x, feet - 1 - h).is_some_and(is_solid) {
            h += 8;
        }
        h
    });
    let mut ledge = None;
    let mut d2 = 8;
    while d2 <= 64 && ledge.is_none() {
        let x = edge + dir * d2;
        let body_open = ![-8, 0, 8]
            .iter()
            .any(|dy| coll_class(game, x, py + dy).is_some_and(is_solid));
        if body_open {
            let mut h = 24;
            while h <= 96 {
                if coll_class(game, x, feet - h).is_some_and(is_solid) {
                    let mut th = 8;
                    while th < 128 && coll_class(game, x, feet - h - th).is_some_and(is_solid) {
                        th += 8;
                    }
                    ledge = Some((d2, h, th));
                    break;
                }
                h += 8;
            }
        }
        d2 += 4;
    }
    let mut pit_behind = None;
    let mut b = 0;
    while b <= 64 {
        if floor_top_at(game, px - dir * (8 + b), feet, death).is_none() {
            pit_behind = Some(b);
            break;
        }
        b += 4;
    }
    // the nearest ladder column: scan 64 px either side at 8 px steps, each column from 160 px above the feet to 32 px below
    let mut ladder: Option<(i32, i32, i32)> = None;
    let mut d = 0;
    while d <= 64 && ladder.is_none() {
        for sx in if d == 0 {
            vec![px]
        } else {
            vec![px - d, px + d]
        } {
            let (mut lo, mut hi) = (None, None);
            let mut y = feet - 160;
            while y <= feet + 32 {
                if let Some(c) = coll_class(game, sx, y) {
                    if c == 0x12 || c == 0x13 {
                        hi = hi.or(Some(y));
                        lo = Some(y);
                    }
                }
                y += 16;
            }
            if let (Some(lo), Some(hi)) = (lo, hi) {
                ladder = Some((sx - px, feet - (lo + 16), feet - hi));
                break;
            }
        }
        d += 8;
    }
    Terrain {
        on_ground: flags & 4 != 0,
        wall_left: flags & 2 != 0,
        wall_right: flags & 1 != 0,
        floor_top: floor_top_at(game, px, feet, death),
        pit_ahead_px: pit_ahead,
        pit_width_px: pit_width,
        pit_far_floor_top: far_top,
        wall_ahead_px: wall_ahead,
        wall_top_px: wall_top,
        ledge_ahead_px: ledge.map(|l| l.0),
        ledge_bottom_px: ledge.map(|l| l.1),
        ledge_thick_px: ledge.map(|l| l.2),
        pit_behind_px: pit_behind,
        scan_px: scan,
        ladder_dx: ladder.map(|l| l.0),
        ladder_bottom_px: ladder.map(|l| l.1),
        ladder_top_px: ladder.map(|l| l.2),
    }
}

#[derive(Serialize)]
struct Player {
    x: u16,
    y: u16,
    vx: i16,
    vy: i16,
    hp: u8,
    max_hp: u8,
    action: u8,
    facing_right: bool,
    iframes: u8,
    weapon: u8,
    charge: u8,
    /// Armor parts bitfield (`$1F99`): 8 = leg parts (dash), measured after Chill Penguin's capsule.
    upgrades: u8,
}

fn u8_at(w: &[u8], a: u32) -> u8 {
    w[ram::wram_index(a)]
}
fn u16_at(w: &[u8], a: u32) -> u16 {
    u16::from_le_bytes([w[ram::wram_index(a)], w[ram::wram_index(a) + 1]])
}

pub fn observe_player(game: &Game, actor: &[u8; ram::X_BLOCK_LEN], held: u16) -> serde_json::Value {
    // Reuse the established bridge schema with a read-only player view. The
    // emulator itself is never modified to collect a follower's observation.
    let mut snapshot = Box::new(*game.wram());
    let at = ram::wram_index(ram::X_BASE);
    snapshot[at..at + ram::X_BLOCK_LEN].copy_from_slice(actor);
    let w = &*snapshot;
    let generation = 0;
    let mut enemies = Vec::new();
    for slot in 0..ram::ENEMY_COUNT {
        let base = ram::wram_index(ram::ENEMIES_BASE) + slot * ram::ENEMY_STRIDE;
        if w[base + ram::ENEMY_ACTIVE] == 0 {
            continue;
        }
        enemies.push(Enemy {
            slot,
            id: w[base + ram::ENEMY_ID],
            x: u16::from_le_bytes([w[base + ram::ENEMY_POS_X], w[base + ram::ENEMY_POS_X + 1]]),
            y: u16::from_le_bytes([w[base + ram::ENEMY_POS_Y], w[base + ram::ENEMY_POS_Y + 1]]),
            hp: w[base + ram::ENEMY_HP],
            contact: w[base + ram::ENEMY_CONTACT_DAMAGE],
            state: w[base + ram::ENEMY_STATE],
            anim: w[base + ram::ENEMY_ANIM],
            anim_left: w[base + ram::ENEMY_ANIM_LEFT],
        });
    }
    let mut effects = Vec::new();
    for slot in 0..ram::EFFECT_COUNT {
        let base = ram::wram_index(ram::EFFECTS_BASE) + slot * ram::EFFECT_STRIDE;
        if w[base] == 0 || w[base + ram::ENEMY_ID] > 8 {
            continue;
        }
        effects.push(Pickup {
            slot,
            kind: w[base + ram::ENEMY_ID],
            sub: w[base + ram::ENEMY_ID + 1],
            x: u16::from_le_bytes([w[base + ram::ENEMY_POS_X], w[base + ram::ENEMY_POS_X + 1]]),
            y: u16::from_le_bytes([w[base + ram::ENEMY_POS_Y], w[base + ram::ENEMY_POS_Y + 1]]),
            timer: w[base + 0x0C],
        });
    }
    let mut pickups = Vec::new();
    for slot in 0..ram::ITEM_COUNT {
        let base = ram::wram_index(ram::PICKUPS_BASE) + slot * ram::ITEM_STRIDE;
        if w[base] == 0 {
            continue;
        }
        pickups.push(Pickup {
            slot,
            kind: w[base + ram::ENEMY_ID],
            sub: w[base + ram::ENEMY_ID + 1],
            x: u16::from_le_bytes([w[base + ram::ENEMY_POS_X], w[base + ram::ENEMY_POS_X + 1]]),
            y: u16::from_le_bytes([w[base + ram::ENEMY_POS_Y], w[base + ram::ENEMY_POS_Y + 1]]),
            timer: w[base + 0x0C],
        });
    }
    let mut objects = Vec::new();
    for slot in 0..ram::ITEM_COUNT + ram::OBJECT_COUNT {
        // slots 0..7: the `$1428` items table (Chill Penguin's breath stream is there); 8..23: the `$1628` stage objects, 16 x `$30` (read as `$1428` x `$40` it showed every third platform of Storm Eagle's bobbing chain and garbage between)
        let base = if slot < ram::ITEM_COUNT {
            ram::wram_index(ram::PICKUPS_BASE) + slot * ram::ITEM_STRIDE
        } else {
            ram::wram_index(ram::OBJECTS_BASE) + (slot - ram::ITEM_COUNT) * ram::OBJECT_STRIDE
        };
        if w[base] == 0 {
            continue;
        }
        objects.push(Obj {
            slot,
            id: w[base + ram::ENEMY_ID],
            state: w[base + 1],
            x: u16::from_le_bytes([w[base + ram::ENEMY_POS_X], w[base + ram::ENEMY_POS_X + 1]]),
            y: u16::from_le_bytes([w[base + ram::ENEMY_POS_Y], w[base + ram::ENEMY_POS_Y + 1]]),
            contact: w[base + ram::ENEMY_CONTACT_DAMAGE],
            hp: w[base + ram::ENEMY_HP],
        });
    }
    serde_json::to_value(Obs {
        schema: "mmx-obs/7",
        generation,
        frame: game.frame_count(),
        mode: [
            u8_at(w, ram::MODE_D1),
            u8_at(w, ram::MODE_D2),
            u8_at(w, ram::STAGE_PHASE),
            u8_at(w, ram::MODE_D4),
        ],
        pause: u8_at(w, ram::PAUSE),
        level: u8_at(w, ram::LEVEL_ID),
        lives: u8_at(w, ram::LIVES),
        rng: u8_at(w, ram::RNG),
        camera: [u16_at(w, ram::CAMERA_X), u16_at(w, ram::CAMERA_Y)],
        x: Player {
            x: u16_at(w, ram::X_POS_X),
            y: u16_at(w, ram::X_POS_Y),
            vx: u16_at(w, ram::X_VEL_X) as i16,
            vy: u16_at(w, ram::X_VEL_Y) as i16,
            hp: u8_at(w, ram::X_HP) & 0x7F,
            max_hp: u8_at(w, ram::MAX_HP),
            action: u8_at(w, ram::X_ACTION),
            facing_right: u8_at(w, ram::X_FACING) & 0x40 != 0,
            iframes: u8_at(w, ram::X_IFRAMES),
            weapon: u8_at(w, ram::X_WEAPON),
            // Charge level lives at X block +$58 (4 = full); see coop.rs.
            charge: w[ram::wram_index(ram::X_BASE) + 0x58],
            upgrades: u8_at(w, 0x7E1F99),
        },
        enemies,
        pickups,
        objects,
        effects,
        shots: ((0..ram::ITEM_COUNT)
            .filter(|i| w[ram::wram_index(ram::ITEMS_BASE) + i * ram::ITEM_STRIDE] != 0)
            .count()
            + (0..ram::SHOT_COUNT)
                .filter(|i| w[ram::wram_index(ram::SHOTS_BASE) + i * ram::SHOT_STRIDE] != 0)
                .count()) as u8,
        terrain: terrain(
            game,
            u16_at(w, ram::X_POS_X) as i32,
            u16_at(w, ram::X_POS_Y) as i32,
            1,
            u16_at(w, ram::CAMERA_Y) as i32,
            actor[0x2b] | actor[0x2c],
        ),
        terrain_back: terrain(
            game,
            u16_at(w, ram::X_POS_X) as i32,
            u16_at(w, ram::X_POS_Y) as i32,
            -1,
            u16_at(w, ram::CAMERA_Y) as i32,
            actor[0x2b] | actor[0x2c],
        ),
        pad1_held: held,
        checksum: format!("live-{}", game.frame_count()),
        wram_sha256: None,
    })
    .expect("live observation serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn player_sensor_view_is_read_only_and_uses_follower_flags() {
        let Some(path) = std::env::var_os("MMX_ROM") else {
            return;
        };
        let game = Game::from_rom(std::fs::read(path).unwrap()).unwrap();
        let before = Box::new(*game.wram());
        let mut actor = [0u8; ram::X_BLOCK_LEN];
        actor[5..7].copy_from_slice(&1234u16.to_le_bytes());
        actor[8..10].copy_from_slice(&367u16.to_le_bytes());
        actor[0x27] = 13;
        actor[0x2b] = 4;
        let obs = observe_player(&game, &actor, 0x4100);
        assert_eq!(obs["x"]["x"], 1234);
        assert_eq!(obs["x"]["hp"], 13);
        assert_eq!(obs["terrain"]["on_ground"], true);
        assert_eq!(obs["pad1_held"], 0x4100);
        assert_eq!(game.wram(), before.as_ref());
    }
}
