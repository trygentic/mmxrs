#!/usr/bin/env python3
"""Synthetic boundary and transaction checks; no private art is read or changed."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import sys

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mhx_pack_runtime_sprites as packer


class RuntimeSpritePackingTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="mmxrs-synthetic-packer-")
        self.root = Path(self.temporary.name)
        self.render = self.root / "render"
        self.output = self.root / "staged_pack"
        self.scene = self.root / "synthetic.blend"
        self.scene.write_bytes(b"synthetic provenance fixture; not a Blender scene")
        self.states = sorted(packer.BASE_STATES) + ["death", "spawn", "beam_out"]
        for character_index, character in enumerate(packer.TARGETS):
            folder = self.render / character
            folder.mkdir(parents=True)
            clips = []
            for state_index, name in enumerate(self.states):
                frames = []
                for index in range(2):
                    width, height = 9 + state_index % 3, 7 + index
                    image = Image.new("RGBA", (width, height), (33, 51, 77, 0))
                    empty = name in packer.TRANSPARENT_STATES and index == 1
                    if not empty:
                        image.putpixel((2, 2), (character_index * 55, state_index * 17 % 256, index * 100, 255))
                        image.putpixel((3, 2), (255, 239, 101, 255))
                    filename = f"{name}_{index:03d}.png"
                    image.save(folder / filename)
                    frame = {"index": index, "time": index / 60, "file": filename,
                             "pivot": [-3.5, height + 12.5] if name == "jump" else [4, height - 1],
                             "width": width, "height": height}
                    if empty:
                        frame["allow_empty"] = True
                    frames.append(frame)
                clips.append({"name": name, "fps": 60, "looped": name not in {"death", "spawn", "beam_out", "hurt", "attack"},
                              "duration": 2 / 60, "planned_frame_count": 2, "source_motion": {"fixture": name}, "frames": frames})
            packer.write_json(folder / "render_manifest.json", {
                "format": packer.RENDER_FORMAT, "complete": True, "character": character, "fps": 60, "render_scale": 4,
                "source_facing": "right", "source_scene": str(self.scene),
                "source_scene_sha256": packer.file_hash(self.scene), "required_states": self.states, "clips": clips})

    def tearDown(self):
        self.temporary.cleanup()

    def stage(self):
        return packer.stage_pack(self.render, self.output, page_limit=32)

    def original_runtime(self):
        runtime = self.root / "runtime"
        runtime.mkdir()
        characters = {}
        for character in [*packer.TARGETS, *[f"other{i:02d}" for i in range(15)]]:
            folder = runtime / character
            folder.mkdir()
            (folder / "old.txt").write_bytes(f"old-art:{character}\n".encode())
            (folder / f"{character}.sheet.json").write_bytes(b'{"old":true}\n')
            characters[character] = {"sheet": str(folder / f"{character}.sheet.json"),
                                     "nested": {"preserve": [1, None, "é"]}, "frames": 1}
        (runtime / "work/source").mkdir(parents=True)
        (runtime / "work/source/sentinel.png").write_bytes(b"unrelated source data")
        shared = self.root / "shared-editor-assets"
        shared.mkdir()
        (runtime / "editor-assets").symlink_to(shared, target_is_directory=True)
        manifest = {"format": "mmxrs-private-bone-sheets", "version": 1, "fps": 60.0988,
                    "generator": "preserve this metadata", "characters": characters}
        packer.write_json(runtime / "manifest.json", manifest)
        backup = self.root / "backup"
        records = []
        for character in packer.TARGETS:
            for source in (runtime / character).iterdir():
                relative = source.relative_to(runtime)
                copied = backup / relative
                copied.parent.mkdir(parents=True, exist_ok=True)
                copied.write_bytes(source.read_bytes())
                records.append({"source_path": str(source), "source_sha256_before": packer.file_hash(source),
                                "backup_relative_path": relative.as_posix()})
        manifest_path = backup / "backup_manifest.json"
        packer.write_json(manifest_path, {"all_copies_hash_verified": True,
                                         "all_sources_hash_and_stat_stable": True, "files": records})
        signal = self.root / "ready.json"
        packer.write_json(signal, {"ready_for_install": True, "render_gate_passed": True, "rust_gate_passed": True,
                                   "backup_manifest": str(manifest_path), "backup_manifest_sha256": packer.file_hash(manifest_path)})
        return runtime, signal

    def test_lossless_multi_page_and_airborne_pivots(self):
        result = self.stage()
        self.assertEqual(result["frames_verified"], len(self.states) * 2 * len(packer.TARGETS))
        package = json.loads((self.output / "pack_manifest.json").read_text())
        for character in packer.TARGETS:
            self.assertGreater(len(package["characters"][character]["pages"]), 1)
            sheet = json.loads((self.output / character / f"{character}.sheet.json").read_text())
            jump = next(clip for clip in sheet["animations"] if clip["name"] == "jump")
            self.assertEqual(jump["frames"][0]["pivot"], [-3.5, 19.5])
            self.assertFalse(next(clip for clip in sheet["animations"] if clip["name"] == "death")["looped"])
            frame = sheet["animations"][0]["frames"][0]
            with Image.open(self.output / character / sheet["pages"][frame["page"]]["file"]) as atlas:
                x, y, _, _ = frame["rect"]
                self.assertEqual(atlas.getpixel((x, y)), (33, 51, 77, 0))

    def test_unmarked_transparent_frame_is_rejected(self):
        path = self.render / "x/render_manifest.json"
        manifest = json.loads(path.read_text())
        next(clip for clip in manifest["clips"] if clip["name"] == "spawn")["frames"][1].pop("allow_empty")
        packer.write_json(path, manifest)
        with self.assertRaisesRegex(ValueError, "unexpected transparent frame"):
            self.stage()
        self.assertFalse(self.output.exists())

    def test_incomplete_probe_export_is_rejected(self):
        path = self.render / "x/render_manifest.json"
        manifest = json.loads(path.read_text())
        manifest["complete"] = False
        packer.write_json(path, manifest)
        with self.assertRaisesRegex(ValueError, "render export is incomplete"):
            self.stage()
        self.assertFalse(self.output.exists())

    def test_mutated_atlas_is_rejected(self):
        self.stage()
        path = self.output / "x/x.png"
        with Image.open(path) as source:
            image = source.copy()
        image.putpixel((2, 2), (1, 2, 3, 255))
        image.save(path)
        with self.assertRaisesRegex(ValueError, "page hash mismatch"):
            packer.validate_pack(self.render, self.output)

    def test_readiness_rejection_leaves_runtime_untouched(self):
        self.stage()
        runtime, signal = self.original_runtime()
        before = packer.tree_hashes(runtime)
        ready = json.loads(signal.read_text())
        ready["rust_gate_passed"] = False
        packer.write_json(signal, ready)
        with self.assertRaisesRegex(ValueError, "rust_gate_passed"):
            packer.install_pack(self.render, self.output, runtime, signal)
        self.assertEqual(packer.tree_hashes(runtime), before)

    def test_install_preserves_all_non_target_bytes_and_metadata(self):
        self.stage()
        runtime, signal = self.original_runtime()
        before = packer.tree_hashes(runtime, omit_targets=True)
        raw_before = (runtime / "manifest.json").read_text()
        receipt = packer.install_pack(self.render, self.output, runtime, signal)
        self.assertTrue(receipt["passed"])
        self.assertEqual(receipt["non_target_character_count"], 15)
        self.assertEqual(before, packer.tree_hashes(runtime, omit_targets=True))
        raw_after = (runtime / "manifest.json").read_text()
        spans_before = packer.object_spans(raw_before, packer.object_spans(raw_before)["characters"][0])
        spans_after = packer.object_spans(raw_after, packer.object_spans(raw_after)["characters"][0])
        for name in spans_before.keys() - set(packer.TARGETS):
            a, b = spans_before[name]; c, d = spans_after[name]
            self.assertEqual(raw_before[a:b].encode(), raw_after[c:d].encode())
        self.assertEqual(json.loads(raw_after)["fps"], 60.0988)
        for character in packer.TARGETS:
            self.assertEqual(packer.tree_hashes(runtime / character), packer.tree_hashes(self.output / character))
            self.assertTrue((Path(receipt["old_target_restore_directories"][character]) / "old.txt").exists())

    def test_interrupted_directory_swap_rolls_back_exactly(self):
        self.stage()
        runtime, signal = self.original_runtime()
        before = packer.tree_hashes(runtime)
        real_replace = packer.os.replace
        failed = False
        def injected_failure(source, destination):
            nonlocal failed
            path = Path(source)
            if not failed and path.name == "zero" and path.parent.name == "incoming":
                failed = True
                raise OSError("synthetic directory-swap failure")
            return real_replace(source, destination)
        with patch.object(packer.os, "replace", side_effect=injected_failure):
            with self.assertRaisesRegex(OSError, "synthetic directory-swap failure"):
                packer.install_pack(self.render, self.output, runtime, signal)
        self.assertEqual(packer.tree_hashes(runtime), before)
        receipt = json.loads((self.output / "install_receipt.json").read_text())
        self.assertFalse(receipt["passed"])
        self.assertTrue(receipt["rollback_complete"])
        self.assertTrue(receipt["non_target_tree_unchanged"])


if __name__ == "__main__":
    unittest.main()
