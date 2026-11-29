//! Load a private enemy/boss pack independently from the playable roster.

use mmx_core::{
    npc_art::{Entry, Motion, NpcPack, Pool},
    Game,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a Value, String> {
    v.get(key).ok_or_else(|| format!("missing {key}"))
}

fn bytes(v: &Value, key: &str, optional: bool) -> Result<Vec<u8>, String> {
    let Some(value) = v.get(key) else {
        return if optional {
            Ok(vec![])
        } else {
            Err(format!("missing {key}"))
        };
    };
    value
        .as_array()
        .ok_or_else(|| format!("{key} must be an array"))?
        .iter()
        .map(|n| {
            n.as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(|| format!("{key} requires byte values"))
        })
        .collect()
}

fn local_path(root: &Path, value: &str) -> Result<PathBuf, String> {
    let p = Path::new(value);
    if p.is_absolute()
        || p.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(format!("NPC sheet must stay inside pack folder: {value}"));
    }
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let path = root
        .join(p)
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.join(p).display()))?;
    if !path.starts_with(&root) {
        return Err(format!("NPC sheet symlink leaves pack folder: {value}"));
    }
    Ok(path)
}

pub fn load(path: &Path) -> Result<NpcPack, String> {
    let json: Value = serde_json::from_slice(
        &std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    if json.get("format").and_then(Value::as_str) != Some("mmx-npc-pack")
        || json.get("version").and_then(Value::as_u64) != Some(1)
    {
        return Err("enemy_pack.json must declare format mmx-npc-pack version 1".into());
    }
    if json.get("complete").and_then(Value::as_bool) != Some(true) {
        return Err("NPC pack is incomplete; review probes cannot replace gameplay art".into());
    }
    let root = path.parent().ok_or("NPC pack has no parent")?;
    let mut entries = Vec::new();
    for value in field(&json, "entries")?
        .as_array()
        .ok_or("entries must be an array")?
    {
        let id = field(value, "id")?
            .as_str()
            .ok_or("id must be text")?
            .to_string();
        let pool = Pool::from_id(field(value, "pool")?.as_str().ok_or("pool must be text")?)
            .ok_or("unknown NPC pool")?;
        let sheet = field(value, "sheet")?
            .as_str()
            .ok_or("sheet must be a path")?;
        let sheet = crate::bone_sheets::load_sheet(&local_path(root, sheet)?)?;
        let native_faces_right = match value.get("native_facing").and_then(Value::as_str) {
            None | Some("left") => false,
            Some("right") => true,
            _ => return Err(format!("{id}: native_facing must be left or right")),
        };
        let mut origin_offset = [0; 2];
        if let Some(offset) = value.get("origin_offset") {
            let arr = offset
                .as_array()
                .filter(|arr| arr.len() == 2)
                .ok_or("origin_offset must be [x,y]")?;
            for (dest, source) in origin_offset.iter_mut().zip(arr) {
                *dest = source
                    .as_i64()
                    .and_then(|n| i16::try_from(n).ok())
                    .ok_or("origin_offset must contain i16 integers")?;
            }
        }
        let mut motions = Vec::new();
        if let Some(mappings) = value.get("motions") {
            for m in mappings.as_array().ok_or("motions must be an array")? {
                let mut states = [None; 3];
                if let Some(arr) = m.get("states") {
                    let arr = arr
                        .as_array()
                        .filter(|a| a.len() == 3)
                        .ok_or("states must be [state1,state2,state3]")?;
                    for (dest, v) in states.iter_mut().zip(arr) {
                        *dest = if v.is_null() {
                            None
                        } else {
                            Some(
                                v.as_u64()
                                    .and_then(|n| u8::try_from(n).ok())
                                    .ok_or("states must contain bytes or null")?,
                            )
                        };
                    }
                }
                motions.push(Motion {
                    frames: bytes(m, "frames", true)?,
                    states,
                    clip: field(m, "clip")?
                        .as_str()
                        .ok_or("motion.clip must be text")?
                        .to_string(),
                    origin_offset: match m.get("origin_offset") {
                        None => None,
                        Some(value) => {
                            let arr = value
                                .as_array()
                                .filter(|a| a.len() == 2)
                                .ok_or("motion.origin_offset must be [x,y]")?;
                            let convert = |v: &Value| {
                                v.as_i64()
                                    .and_then(|n| i16::try_from(n).ok())
                                    .ok_or("motion.origin_offset requires i16 integers")
                            };
                            Some([convert(&arr[0])?, convert(&arr[1])?])
                        }
                    },
                    native_bounds: match m.get("native_bounds") {
                        None => None,
                        Some(value) => {
                            let arr = value
                                .as_array()
                                .filter(|a| a.len() == 4)
                                .ok_or("motion.native_bounds must be [left,top,right,bottom]")?;
                            let convert = |v: &Value| {
                                v.as_i64()
                                    .and_then(|n| i16::try_from(n).ok())
                                    .ok_or("motion.native_bounds requires i16 integers")
                            };
                            Some([
                                convert(&arr[0])?,
                                convert(&arr[1])?,
                                convert(&arr[2])?,
                                convert(&arr[3])?,
                            ])
                        }
                    },
                });
            }
        }
        entries.push(Entry {
            id,
            pool,
            stages: bytes(value, "stages", false)?,
            object_ids: bytes(value, "object_ids", false)?,
            graphics_sets: bytes(value, "graphics_sets", true)?,
            subtypes: bytes(value, "subtypes", true)?,
            native_faces_right,
            origin_offset,
            motions,
            sheet,
        });
    }
    let pack = NpcPack { entries };
    pack.validate()?;
    Ok(pack)
}

/// Decode every entry first, then install once. An invalid entry leaves the
/// previous pack intact and native OAM unmasked.
pub fn install(game: &mut Game, root: &Path) -> Result<usize, String> {
    let pack = load(&root.join("enemy_pack.json"))?;
    let count = pack.entries.len();
    game.set_npc_pack(pack)?;
    Ok(count)
}

pub fn audit_json(game: &Game) -> Value {
    let observations: Vec<_> = game
        .npc_observations()
        .iter()
        .map(|o| {
            serde_json::json!({
                "stage":o.stage,"pool":o.pool.id(),"base":o.base,"object_id":o.id,"subtype":o.subtype,
                "state":o.state,"graphics_set":o.graphics_set,"frame":o.frame,
                "mirror_flag":o.facing_right,"origin":o.origin,"slots":format!("{:032x}",o.slots),
            })
        })
        .collect();
    let draws: Vec<_> = game.npc_draw_info().iter().map(|d| serde_json::json!({
        "id":d.id,"stage":d.object.stage,"pool":d.object.pool.id(),"base":d.object.base,
        "object_id":d.object.id,"subtype":d.object.subtype,"graphics_set":d.object.graphics_set,"native_frame":d.object.frame,
        "native_state":d.object.state,"clip":d.clip,"frame":d.frame,
        "blocked_shared_tiles":d.blocked_shared_tiles,
        "shared_tile_restore":d.shared_tile_restore,
        "native_bounds":d.native_bounds,
    })).collect();
    serde_json::json!({"frame":game.frame_count(),"observations":observations,"draws":draws,
        "drawn_pixels":game.npc_drawn_pixels(),"drawn_margin_pixels":game.npc_drawn_margin_pixels(),
        "restored_native_pixels":game.npc_restored_native_pixels(),"render_scale":game.frame_scale()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_incomplete_packs_before_loading_art() {
        let p =
            std::env::temp_dir().join(format!("mmx-npc-incomplete-{}.json", std::process::id()));
        std::fs::write(
            &p,
            r#"{"format":"mmx-npc-pack","version":1,"complete":false,"entries":[]}"#,
        )
        .unwrap();
        assert!(load(&p).unwrap_err().contains("incomplete"));
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn rejects_external_and_parent_relative_sheet_paths() {
        assert!(local_path(Path::new("."), "../../outside.sheet.json").is_err());
        assert!(local_path(Path::new("."), "/absolute.sheet.json").is_err());
    }
}
