#!/usr/bin/env python3
"""Export a JSON scene plan as native 1080p60 gameplay with stereo game audio.

Usage: python3 tools/mmx_record_scenes.py PRIVATE_PLAN.json
Plans contain rom, pack, movie, out, and scenes. Each scene specifies id,
frames, and either a native state path or stage number. Optional movie_start
continues a power-on TAS from the state's matching frame; walk uses ordinary
right/jump controller inputs. Native fixtures and media remain in ignored mhx/.
"""
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]

def main():
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    plan = Path(sys.argv[1]).resolve(strict=True)
    work = ROOT / "mhx/scene_recorder"
    work.mkdir(parents=True, exist_ok=True)
    manifest = f'''[package]
name="mmxrs-scene-recorder"
version="0.1.0"
edition="2021"
[workspace]
[[bin]]
name="mmxrs-scene-recorder"
path="{ROOT / 'tools/mmx_record_scenes.rs'}"
[dependencies]
mmx-core={{path="{ROOT / 'crates/mmx-core'}"}}
mmx-verify={{path="{ROOT / 'crates/mmx-verify'}"}}
png="0.18"
serde_json="1"
sha2="0.10"
'''
    (work / "Cargo.toml").write_text(manifest)
    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target/scene-recorder"))
    return subprocess.call(["cargo", "run", "--release", "--manifest-path",
        str(work / "Cargo.toml"), "--", str(plan)], cwd=ROOT, env=env)

if __name__ == "__main__":
    raise SystemExit(main())
