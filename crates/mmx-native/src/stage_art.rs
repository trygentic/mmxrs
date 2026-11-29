//! Decode private HD terrain pages, validate provenance and install atomically.

use mmx_core::stage_art::{
    pattern_hash, BackgroundBoss, BackgroundProp, StagePack, StageSet, StageTile,
};
use mmx_core::Game;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

fn field<'a>(v: &'a Value, name: &str) -> Result<&'a Value, String> {
    v.get(name)
        .ok_or_else(|| format!("stage pack: missing {name}"))
}
fn number(v: &Value, name: &str) -> Result<usize, String> {
    v.as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| format!("stage pack: invalid {name}"))
}
fn text<'a>(v: &'a Value, name: &str) -> Result<&'a str, String> {
    v.as_str()
        .ok_or_else(|| format!("stage pack: invalid {name}"))
}
fn array<'a>(v: &'a Value, name: &str) -> Result<&'a Vec<Value>, String> {
    v.as_array()
        .ok_or_else(|| format!("stage pack: invalid {name}"))
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn hex_bytes(v: &str) -> Result<Vec<u8>, String> {
    if !v.len().is_multiple_of(2) || !v.is_ascii() {
        return Err("stage source hex malformed".into());
    }
    (0..v.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&v[i..i + 2], 16).map_err(|_| "stage source hex malformed".into())
        })
        .collect()
}

struct Page {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}
fn png(root: &Path, v: &Value) -> Result<Page, String> {
    let name = text(field(v, "file")?, "page.file")?;
    let relative = Path::new(name);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "stage page must be a relative file inside the pack: {name}"
        ));
    }
    let path = root.join(relative);
    let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !canonical.starts_with(canonical_root) {
        return Err(format!("stage page escapes pack folder: {name}"));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if sha(&bytes) != text(field(v, "sha256")?, "page.sha256")? {
        return Err(format!("stage page checksum mismatch: {name}"));
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| format!("{name}: {e}"))?;
    let mut data = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or("stage PNG size overflow")?
    ];
    let info = reader
        .next_frame(&mut data)
        .map_err(|e| format!("{name}: {e}"))?;
    let (width, height) = (info.width as usize, info.height as usize);
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err("stage page size outside 1..4096".into());
    }
    let size = array(field(v, "size")?, "page.size")?;
    if size.len() != 2
        || number(&size[0], "page.width")? != width
        || number(&size[1], "page.height")? != height
    {
        return Err(format!("stage page dimension mismatch: {name}"));
    }
    let source = &data[..info.buffer_size()];
    let mut rgba = Vec::with_capacity(width * height * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(source),
        png::ColorType::Rgb => {
            for p in source.chunks_exact(3) {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for p in source.chunks_exact(2) {
                rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &p in source {
                rgba.extend_from_slice(&[p, p, p, 255]);
            }
        }
        png::ColorType::Indexed => return Err("stage indexed PNG was not expanded".into()),
    }
    Ok(Page {
        width,
        height,
        rgba,
    })
}

fn verify_mask(tile: &StageTile, raw: &[u8], scale: usize) -> Result<(), String> {
    if raw.len() != 32 {
        return Err("stage source character must be 32 4bpp bytes".into());
    }
    let side = 8 * scale;
    for y in 0..8 {
        for x in 0..8 {
            let bit = 7 - x;
            let index = ((raw[y * 2] >> bit) & 1)
                | (((raw[y * 2 + 1] >> bit) & 1) << 1)
                | (((raw[16 + y * 2] >> bit) & 1) << 2)
                | (((raw[17 + y * 2] >> bit) & 1) << 3);
            let alpha = if index == 0 { 0 } else { 255 };
            for oy in 0..scale {
                for ox in 0..scale {
                    if tile.rgba[((y * scale + oy) * side + x * scale + ox) * 4 + 3] != alpha {
                        return Err(
                            "stage replacement changed the native transparency/geometry mask"
                                .into(),
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn load_pack(path: &Path) -> Result<StagePack, String> {
    let json: Value = serde_json::from_slice(
        &std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
    )
    .map_err(|e| e.to_string())?;
    // "mmxrs-stage-pack-v1" is the distributed name; older private packs used the legacy tag.
    if !matches!(field(&json, "format")?.as_str(), Some("mmxrs-stage-pack-v1" | "mhx-stage-pack-v1"))
        || field(&json, "complete")?.as_bool() != Some(true)
    {
        return Err("stage pack format unsupported or incomplete".into());
    }
    let scale = number(field(&json, "render_scale")?, "render_scale")?;
    if !matches!(scale, 1 | 2 | 4 | 8) {
        return Err("stage render scale invalid".into());
    }
    let side = 8 * scale;
    let root = path.parent().ok_or("stage pack has no parent")?;
    let mut stages = HashMap::new();
    for stage in array(field(&json, "stages")?, "stages")? {
        if field(stage, "complete")?.as_bool() != Some(true) {
            return Err("stage tile set is incomplete".into());
        }
        let id = u8::try_from(number(field(stage, "id")?, "stage.id")?)
            .map_err(|_| "stage id out of range")?;
        let base = array(field(stage, "chr_base")?, "stage.chr_base")?;
        if base.len() != 2 {
            return Err("stage chr_base requires two entries".into());
        }
        let chr_base = [
            u16::try_from(number(&base[0], "chr_base")?).map_err(|_| "bad chr_base")?,
            u16::try_from(number(&base[1], "chr_base")?).map_err(|_| "bad chr_base")?,
        ];
        let pages = array(field(stage, "pages")?, "stage.pages")?
            .iter()
            .map(|v| png(root, v))
            .collect::<Result<Vec<_>, _>>()?;
        let mut tiles = HashMap::new();
        for tile in array(field(stage, "tiles")?, "stage.tiles")? {
            let tile_number = u16::try_from(number(field(tile, "tile")?, "tile.number")?)
                .map_err(|_| "bad tile number")?;
            let palette = u8::try_from(number(field(tile, "palette")?, "tile.palette")?)
                .map_err(|_| "bad palette")?;
            let hash = u64::from_str_radix(text(field(tile, "pattern")?, "tile.pattern")?, 16)
                .map_err(|_| "invalid stage pattern hash")?;
            let source = hex_bytes(text(field(tile, "source_4bpp")?, "source_4bpp")?)?;
            if pattern_hash(&source) != hash {
                return Err("stage source pattern checksum mismatch".into());
            }
            let page = pages
                .get(number(field(tile, "page")?, "tile.page")?)
                .ok_or("stage tile page out of range")?;
            let rect = array(field(tile, "rect")?, "tile.rect")?;
            if rect.len() != 4 {
                return Err("stage tile rect needs four values".into());
            }
            let values = rect
                .iter()
                .map(|v| number(v, "tile.rect"))
                .collect::<Result<Vec<_>, _>>()?;
            let (x, y, w, h) = (values[0], values[1], values[2], values[3]);
            if w != side
                || h != side
                || x.checked_add(w).is_none_or(|n| n > page.width)
                || y.checked_add(h).is_none_or(|n| n > page.height)
            {
                return Err("stage tile rectangle invalid".into());
            }
            let mut rgba = Vec::with_capacity(w * h * 4);
            for y in y..y + h {
                let start = (y * page.width + x) * 4;
                rgba.extend_from_slice(&page.rgba[start..start + w * 4]);
            }
            if sha(&rgba) != text(field(tile, "rgba_sha256")?, "tile.rgba_sha256")? {
                return Err("stage tile RGBA checksum mismatch".into());
            }
            let palette_values = array(field(tile, "source_palette")?, "tile.source_palette")?;
            if palette_values.len() != 16 {
                return Err("stage source palette needs sixteen native colours".into());
            }
            let mut source_palette = [0u16; 16];
            for (dest, value) in source_palette.iter_mut().zip(palette_values) {
                *dest = u16::try_from(number(value, "source_palette")?)
                    .map_err(|_| "source palette value out of range")?
                    & 0x7fff;
            }
            let decoded = StageTile {
                rgba,
                source_palette,
            };
            verify_mask(&decoded, &source, scale)?;
            if tiles
                .insert((tile_number, palette, hash), decoded)
                .is_some()
            {
                return Err("duplicate stage pattern key".into());
            }
        }
        if stages.insert(id, StageSet { chr_base, tiles }).is_some() {
            return Err("duplicate stage id".into());
        }
    }
    let mut background_bosses = Vec::new();
    if let Some(values) = json.get("background_bosses") {
        for value in array(values, "background_bosses")? {
            background_bosses.push(background_boss(root, value)?);
        }
    }
    let mut background_props = Vec::new();
    if let Some(values) = json.get("background_props") {
        for value in array(values, "background_props")? {
            background_props.push(background_prop(root, value)?);
        }
    }
    let pack = StagePack {
        render_scale: scale as u8,
        stages,
        background_bosses,
        background_props,
    };
    pack.validate()?;
    Ok(pack)
}

fn background_prop(root: &Path, value: &Value) -> Result<BackgroundProp, String> {
    if field(value, "complete")?.as_bool() != Some(true)
        || field(value, "presentation")?.as_str() != Some("native_stage_stamp_final_pose")
    {
        return Err("background prop must be a complete native stage stamp".into());
    }
    let signed = |v: &Value| -> Result<i16, String> {
        v.as_i64()
            .and_then(|n| i16::try_from(n).ok())
            .ok_or("background prop coordinate invalid".into())
    };
    let pair = |v: &Value| -> Result<[i16; 2], String> {
        let p = array(v, "prop coordinate")?;
        if p.len() != 2 {
            return Err("prop coordinate needs two values".into());
        }
        Ok([signed(&p[0])?, signed(&p[1])?])
    };
    let provenance = field(value, "source_manifest")?;
    let relative = Path::new(text(field(provenance, "file")?, "prop source manifest")?);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("background prop source manifest must remain inside pack".into());
    }
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !path.starts_with(root.canonicalize().map_err(|e| e.to_string())?) {
        return Err("background prop source manifest escapes pack".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if sha(&bytes) != text(field(provenance, "sha256")?, "prop source hash")? {
        return Err("background prop source manifest checksum mismatch".into());
    }
    let source: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if field(&source, "complete")?.as_bool() != Some(true)
        || source.get("probe").and_then(Value::as_bool) == Some(true)
    {
        return Err("background prop requires a complete genuine Blender render".into());
    }
    let render_scale = u8::try_from(number(field(value, "render_scale")?, "prop scale")?)
        .map_err(|_| "bad prop scale")?;
    if field(&source, "render_scale")?.as_u64() != Some(u64::from(render_scale)) {
        return Err("background prop source render scale mismatch".into());
    }
    let clip_name = text(field(value, "source_clip")?, "prop source clip")?;
    let clip = array(field(&source, "clips")?, "source clips")?
        .iter()
        .find(|c| c.get("name").and_then(Value::as_str) == Some(clip_name))
        .ok_or("prop source clip missing")?;
    let source_frames = array(field(clip, "frames")?, "source frames")?;
    let count = number(field(clip, "planned_frame_count")?, "source planned frames")?;
    let fps = field(clip, "fps")?
        .as_f64()
        .ok_or("prop source FPS missing")?;
    if source_frames.len() != count || count == 0 || !fps.is_finite() || fps <= 0.0 || fps > 60.0 {
        return Err("background prop source native clip is incomplete".into());
    }
    for (i, f) in source_frames.iter().enumerate() {
        if f.get("index").and_then(Value::as_u64) != Some(i as u64)
            || f.get("time")
                .and_then(Value::as_f64)
                .is_none_or(|t| (t - i as f64 / fps).abs() > 0.000001)
        {
            return Err("background prop source native clip is sparse".into());
        }
    }
    let f = field(value, "frame")?;
    let native = &source_frames[count - 1];
    for (a, b) in [
        ("sha256", "sha256"),
        ("pivot", "pivot"),
        ("source_index", "index"),
        ("source_time", "time"),
    ] {
        if field(f, a)? != field(native, b)? {
            return Err("background prop differs from genuine final source pose".into());
        }
    }
    let page = png(root, f)?;
    if page.width != number(field(native, "width")?, "source width")?
        || page.height != number(field(native, "height")?, "source height")?
    {
        return Err("background prop frame was resized".into());
    }
    let mut source_tiles = HashSet::new();
    for s in array(field(value, "source_tiles")?, "prop source tiles")? {
        let tile =
            u16::try_from(number(field(s, "tile")?, "prop tile")?).map_err(|_| "bad prop tile")?;
        let palette = u8::try_from(number(field(s, "palette")?, "prop palette")?)
            .map_err(|_| "bad prop palette")?;
        let hash = u64::from_str_radix(text(field(s, "pattern")?, "prop pattern")?, 16)
            .map_err(|_| "bad prop pattern")?;
        source_tiles.insert((tile, palette, hash));
    }
    let cells = array(field(value, "cells")?, "prop stamp cells")?
        .iter()
        .map(|c| {
            Ok((
                pair(field(c, "offset")?)?,
                u16::try_from(number(field(c, "metatile")?, "prop metatile")?)
                    .map_err(|_| "bad prop metatile")?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let math = text(field(value, "fixed_color_math")?, "prop fixed color math")?;
    if !matches!(math, "subtract" | "add") {
        return Err("unsupported prop color math".into());
    }
    Ok(BackgroundProp {
        id: text(field(value, "id")?, "prop id")?.to_owned(),
        stage: u8::try_from(number(field(value, "stage")?, "prop stage")?)
            .map_err(|_| "bad prop stage")?,
        bg: number(field(value, "bg")?, "prop bg")?,
        cells,
        source_tiles,
        origin_offset: pair(field(value, "origin_offset")?)?,
        render_scale,
        frame: mmx_core::bone_animation::BoneFrame {
            width: page.width as u16,
            height: page.height as u16,
            pivot: pair(field(f, "pivot")?)?,
            rgba: page.rgba,
        },
        fixed_subtract: math == "subtract",
    })
}

fn background_boss(root: &Path, value: &Value) -> Result<BackgroundBoss, String> {
    if field(value, "complete")?.as_bool() != Some(true) {
        return Err("background boss is incomplete".into());
    }
    let provenance = field(value, "source_manifest")?;
    let manifest_name = text(
        field(provenance, "file")?,
        "background.source_manifest.file",
    )?;
    let relative = Path::new(manifest_name);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("background source manifest must remain inside pack".into());
    }
    let manifest_path = root
        .join(relative)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !manifest_path.starts_with(root.canonicalize().map_err(|e| e.to_string())?) {
        return Err("background source manifest escapes pack".into());
    }
    let manifest_bytes = std::fs::read(&manifest_path).map_err(|e| e.to_string())?;
    if sha(&manifest_bytes)
        != text(
            field(provenance, "sha256")?,
            "background.source_manifest.sha256",
        )?
    {
        return Err("background render manifest checksum mismatch".into());
    }
    let source: Value = serde_json::from_slice(&manifest_bytes).map_err(|e| e.to_string())?;
    if field(&source, "complete")?.as_bool() != Some(true)
        || source.get("probe").and_then(Value::as_bool) == Some(true)
    {
        return Err(
            "background boss requires a complete render; probe renders cannot be installed".into(),
        );
    }
    let id = text(field(value, "id")?, "background.id")?.to_owned();
    let stage = u8::try_from(number(field(value, "stage")?, "background.stage")?)
        .map_err(|_| "bad background stage")?;
    let object_id = u8::try_from(number(field(value, "object_id")?, "background.object_id")?)
        .map_err(|_| "bad background object")?;
    let layout_set = u8::try_from(number(
        field(value, "layout_set")?,
        "background.layout_set",
    )?)
    .map_err(|_| "bad background layout")?;
    let main_states = array(field(value, "main_states")?, "background.main_states")?
        .iter()
        .map(|v| u8::try_from(number(v, "main_state")?).map_err(|_| "bad background state".into()))
        .collect::<Result<Vec<_>, String>>()?;
    let bg = number(field(value, "bg")?, "background.bg")?;
    let render_scale = u8::try_from(number(
        field(value, "render_scale")?,
        "background.render_scale",
    )?)
    .map_err(|_| "bad background scale")?;
    let fps = field(value, "fps")?.as_f64().ok_or("bad background fps")? as f32;
    if field(&source, "render_scale")?.as_u64() != Some(u64::from(render_scale))
        || field(&source, "fps")?.as_f64() != Some(f64::from(fps))
    {
        return Err("background render scale/FPS provenance mismatch".into());
    }
    let source_clip = text(field(value, "source_clip")?, "background.source_clip")?;
    let source_clip = array(field(&source, "clips")?, "source.clips")?
        .iter()
        .find(|v| v.get("name").and_then(Value::as_str) == Some(source_clip))
        .ok_or("background source clip absent from render manifest")?;
    let offset = array(field(value, "origin_offset")?, "background.origin_offset")?;
    if offset.len() != 2 {
        return Err("background origin_offset must have two values".into());
    }
    let parse_signed = |v: &Value| {
        v.as_i64()
            .and_then(|n| i16::try_from(n).ok())
            .ok_or_else(|| "background signed coordinate invalid".to_owned())
    };
    let origin_offset = [parse_signed(&offset[0])?, parse_signed(&offset[1])?];
    let world_origin = value
        .get("world_origin")
        .map(|v| -> Result<[i16; 2], String> {
            let point = array(v, "background.world_origin")?;
            if point.len() != 2 {
                return Err("background world_origin must have two values".into());
            }
            Ok([parse_signed(&point[0])?, parse_signed(&point[1])?])
        })
        .transpose()?;
    let source_palette = value
        .get("source_palette")
        .map(|v| -> Result<[u16; 128], String> {
            let values = array(v, "background.source_palette")?;
            let words = values
                .iter()
                .map(|c| {
                    let n = number(c, "background.source_palette color")?;
                    if n > 32767 {
                        return Err("background source palette color exceeds15bits".into());
                    }
                    Ok(n as u16)
                })
                .collect::<Result<Vec<_>, String>>()?;
            words
                .try_into()
                .map_err(|_| "background source_palette requires128colors".into())
        })
        .transpose()?;
    let mut source_tiles = HashSet::new();
    for source in array(field(value, "source_tiles")?, "background.source_tiles")? {
        let tile = u16::try_from(number(field(source, "tile")?, "source.tile")?)
            .map_err(|_| "bad source tile")?;
        let palette = u8::try_from(number(field(source, "palette")?, "source.palette")?)
            .map_err(|_| "bad source palette")?;
        let hash = u64::from_str_radix(text(field(source, "pattern")?, "source.pattern")?, 16)
            .map_err(|_| "bad background source hash")?;
        source_tiles.insert((tile, palette, hash));
    }
    let mut frames = Vec::new();
    let rendered_frames = array(field(source_clip, "frames")?, "source.frames")?;
    for (index, value) in array(field(value, "frames")?, "background.frames")?
        .iter()
        .enumerate()
    {
        let source = rendered_frames
            .get(index)
            .ok_or("background source frame absent")?;
        if field(value, "sha256")? != field(source, "sha256")?
            || field(value, "pivot")? != field(source, "pivot")?
            || field(value, "source_index")? != field(source, "index")?
            || field(value, "source_time")? != field(source, "time")?
        {
            return Err(
                "background frame differs from its complete Blender render provenance".into(),
            );
        }
        let page = png(root, value)?;
        if page.width != number(field(source, "width")?, "source.width")?
            || page.height != number(field(source, "height")?, "source.height")?
        {
            return Err("background frame dimensions differ from source render".into());
        }
        let pivot = array(field(value, "pivot")?, "background.frame.pivot")?;
        if pivot.len() != 2 {
            return Err("background frame pivot needs two values".into());
        }
        frames.push(mmx_core::bone_animation::BoneFrame {
            width: page.width as u16,
            height: page.height as u16,
            pivot: [parse_signed(&pivot[0])?, parse_signed(&pivot[1])?],
            rgba: page.rgba,
        });
    }
    if frames.len()
        != number(
            field(source_clip, "planned_frame_count")?,
            "source.planned_frame_count",
        )?
        || array(field(source_clip, "frames")?, "source.frames")?.len() != frames.len()
    {
        return Err("background boss render does not contain its complete native clip".into());
    }
    Ok(BackgroundBoss {
        id,
        stage,
        object_id,
        layout_set,
        main_states,
        bg,
        source_tiles,
        origin_offset,
        world_origin,
        source_palette,
        render_scale,
        fps,
        frames,
    })
}

/// The frontend passes the selected art root; no data is compiled into binaries.
pub fn install(game: &mut Game, root: &Path) -> Result<usize, String> {
    let path = if root.is_file() {
        root.to_path_buf()
    } else {
        root.join("stage_pack.json")
    };
    let pack = load_pack(&path)?;
    let count = pack.stages.values().map(|s| s.tiles.len()).sum();
    game.set_stage_pack(pack)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmx_core::{Pads, BTN_B, BTN_RIGHT, BTN_Y};

    /// A decoded art pack must change pixels while leaving the complete guest
    /// memory and object stream identical during ordinary stage gameplay.
    #[test]
    fn private_stage_pack_preserves_rom_simulation() {
        let (Some(rom), Some(pack_path)) = (
            std::env::var_os("MMX_ROM"),
            std::env::var_os("MMX_STAGE_PACK"),
        ) else {
            eprintln!("MMX_ROM/MMX_STAGE_PACK absent; skipping private stage integration test");
            return;
        };
        let rom = std::fs::read(rom).unwrap();
        let pack = load_pack(Path::new(&pack_path)).unwrap();
        for &stage in pack.stages.keys() {
            let mut original = Game::from_rom(rom.clone()).unwrap();
            let mut replaced = Game::from_rom(rom.clone()).unwrap();
            replaced.set_stage_pack(pack.clone()).unwrap();
            let arena = mmx_core::vs_stages::Arena {
                id: "private-stage-test",
                name: "private-stage-test",
                stage,
                spawn_offsets: [0; 4],
            };
            mmx_core::vs_stages::start_stage(&mut original, &arena).unwrap();
            mmx_core::vs_stages::start_stage(&mut replaced, &arena).unwrap();
            let mut replaced_pixels = 0;
            for frame in 0..360 {
                let pads = Pads {
                    p1: BTN_RIGHT
                        | if frame % 90 < 20 { BTN_B } else { 0 }
                        | if frame % 40 < 3 { BTN_Y } else { 0 },
                    p2: 0,
                };
                original.step(pads);
                replaced.step(pads);
                let _ = original.take_audio();
                let _ = replaced.take_audio();
                assert_eq!(
                    original.wram(),
                    replaced.wram(),
                    "stage {stage:02x} frame {frame}: WRAM changed"
                );
                assert_eq!(
                    original.vram(),
                    replaced.vram(),
                    "stage {stage:02x} frame {frame}: VRAM changed"
                );
                assert_eq!(
                    original.oam(),
                    replaced.oam(),
                    "stage {stage:02x} frame {frame}: OAM changed"
                );
                replaced_pixels += replaced.stage_art_report().replaced_background_pixels;
            }
            assert!(
                replaced_pixels > 0,
                "stage {stage:02x}: compositor selected no HD tiles"
            );
            eprintln!("stage {stage:02x}: {replaced_pixels} native background pixels selected, simulation unchanged");
        }
    }
}
