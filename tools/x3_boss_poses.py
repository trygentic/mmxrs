#!/usr/bin/env python3
"""Inspect native X3 boss poses from a user-supplied ROM; never fetch art.

Requires Pillow. Outputs are private ROM-derived diagnostics, not release assets.
Table locations were checked against MegaED X and the original ROM routines.
"""
import argparse
import hashlib
import json
import zlib
from pathlib import Path

from PIL import Image, ImageDraw

import bone_sheets


class X3:
    def __init__(self, path):
        self.data = Path(path).read_bytes()
        if len(self.data) % 0x8000 == 512:
            self.data = self.data[512:]
        if zlib.crc32(self.data) != 0xFA0FE671:
            raise ValueError('requires the original Mega Man X3 (USA) ROM (CRC32 FA0FE671)')

    def read(self, address, size):
        offset = ((address >> 16 & 127) * 0x8000) + (address & 0x7fff)
        result = self.data[offset:offset + size]
        if len(result) != size:
            raise ValueError(f'truncated ROM read at ${address:06X}')
        return result

    def number(self, address, size=1):
        return int.from_bytes(self.read(address, size), 'little')

    def graphics(self, graphic):
        entry = 0x86F730 + 5 * graphic
        size = self.number(entry + 5, 2)
        address = self.number(entry + 2, 3)
        # Compressed streams are contiguous in LoROM file order.
        offset = ((address >> 16 & 127) * 0x8000) + (address & 0x7fff)
        data = bytearray()
        while len(data) < size:
            control = self.data[offset]
            offset += 1
            for bit in range(7, -1, -1):
                if len(data) >= size:
                    break
                value = self.data[offset]
                offset += 1
                if control >> bit & 1:
                    distance = ((value & 3) << 8) | self.data[offset]
                    offset += 1
                    if not 0 < distance <= len(data):
                        raise ValueError('invalid compressed graphics back-reference')
                    for _ in range(value >> 2):
                        data.append(data[-distance])
                else:
                    data.append(value)
        if len(data) != size or size % 32:
            raise ValueError('invalid decompressed graphics size')
        return data

    def palette(self, index):
        group = 0x860000 | self.number(0x868180 + index, 2)
        address = 0x8C0000 | self.number(group + 1, 2)
        colors = []
        for i in range(16):
            value = self.number(address + i * 2, 2)
            colors.append(tuple((value >> shift & 31) * 255 // 31 for shift in (0, 5, 10)) + (255 if i else 0,))
        return colors

    def layouts(self, sprite_set):
        table = self.number(0x8D8000 + 3 * sprite_set, 3)
        end = self.number(0x8D8000 + 3 * (sprite_set + 1), 3)
        result = []
        for frame in range((end - table) // 3):
            address = self.number(table + frame * 3, 3)
            entries = []
            for i in range(self.number(address)):
                attr, x, y, tile = self.read(address + 1 + i * 4, 4)
                entries.append((x, y, tile, attr))
            result.append(entries)
        return result

    def animations(self, sprite_set):
        # $84:B967 selects this directory. Commands are duration/flags/pose;
        # flag $80 follows the relative link after the command on expiration.
        base = self.number(0x3F8000 + 3 * sprite_set, 3)
        result = []
        for index in range(self.number(base, 2) // 2):
            address = (base & 0xFF0000) | ((base + self.number(base + index * 2, 2)) & 0xFFFF)
            visited, commands, elapsed = {}, [], 0
            while address not in visited:
                if len(commands) >= 1024:
                    raise ValueError('animation did not reach a repeat')
                visited[address] = len(commands)
                duration, flags, pose = self.read(address, 3)
                commands.append(dict(pose=pose, frames=duration or 256, flags=flags, at_frame=elapsed))
                elapsed += duration or 256
                address = (address & 0xFF0000) | ((address + 3) & 0xFFFF)
                if flags & 0x80:
                    address = (address & 0xFF0000) | ((address + self.number(address, 2)) & 0xFFFF)
            result.append(dict(index=index, commands=commands, loop_start=visited[address]))
        return result

    def vile_stream(self, frame, page):
        table = 0x85F1D7  # Assigned by native on-foot Vile at $85:A4C2.
        address = 0x850000 | ((table + self.number(table + frame * 2, 2)) & 0xFFFF)
        writes = []
        while self.number(address):
            size = self.number(address) * 16
            source = self.number(address + 1, 3)
            destination = self.number(address + 4, 2)
            # Normalize the streamed $7000 bank to page tile zero. Static
            # Vile pieces use $80+; layout attribute bit 0 selects the bank
            # in-game, not an additional offset in this normalized preview.
            offset = ((destination & 0x7FFF) - 0x7000) * 2
            if offset < 0 or offset + size > 0x800:
                raise ValueError('Vile stream escaped its 64-tile bank')
            page[offset:offset + size] = self.read(source, size)
            writes.append(dict(source=f'{source:06X}', destination=f'{destination:04X}', size=size))
            if destination & 0x8000:
                break
            address += 6
        return writes


def render(layout, page, palette):
    for _, _, tile, attr in layout:
        needed = tile + (17 if attr & 0x20 else 0)
        if needed * 32 + 32 > len(page):
            raise ValueError('layout references an unavailable graphics tile')
    return bone_sheets.draw(layout, page, palette).crop((bone_sheets.ORIGIN[0] - 40, bone_sheets.ORIGIN[1] - 48,
                                                        bone_sheets.ORIGIN[0] + 40, bone_sheets.ORIGIN[1] + 32))


def contact(poses, entries, path):
    sheet = Image.new('RGBA', (8 * 160, ((len(entries) + 7) // 8) * 180), (25, 28, 38, 255))
    draw = ImageDraw.Draw(sheet)
    for i, (pose, label) in enumerate(entries):
        x, y = i % 8 * 160, i // 8 * 180
        sheet.alpha_composite(poses[pose].resize((160, 160), Image.Resampling.NEAREST), (x, y + 20))
        draw.text((x + 4, y + 4), label, fill='white')
    sheet.save(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--rom', required=True)
    parser.add_argument('--output', type=Path, default=Path('target/x3-boss-poses'))
    args = parser.parse_args()
    rom = X3(args.rom)
    args.output.mkdir(parents=True, exist_ok=True)
    report = dict(rom_sha256=hashlib.sha256(rom.data).hexdigest(), runtime_changed=False,
                  note='Local ROM-derived review only; no images are bundled.', characters={})
    for name, sprite_set, graphic, palette, static_base, expected in [
        ('vile', 0x77, 0x74, 0x120, 64, 16), ('sigma', 0xB1, 0xCE, 0x1DC, 0, 45)
    ]:
        folder = args.output / name
        folder.mkdir(exist_ok=True)
        layouts = rom.layouts(sprite_set)
        assert len(layouts) == expected
        static = rom.graphics(graphic)
        base = bytearray(256 * 32)
        base[static_base * 32:static_base * 32 + len(static)] = static
        poses, streams = [], []
        for frame, layout in enumerate(layouts):
            page = bytearray(base)
            streams.append(rom.vile_stream(frame, page) if name == 'vile' else [])
            pose = render(layout, page, rom.palette(palette))
            pose.save(folder / f'pose-{frame:02}.png')
            poses.append(pose)
        animations = rom.animations(sprite_set)
        for animation in animations:
            assert all(command['pose'] < len(poses) for command in animation['commands'])
        contact(poses, [(i, f'pose {i}') for i in range(len(poses))], folder / 'all-poses.png')
        if name == 'sigma':
            contact(poses, [(i, f'pose {i}') for i in range(20)], folder / 'body-poses.png')
        chosen = 3 if name == 'vile' else 6
        commands = animations[chosen]['commands']
        contact(poses, [(c['pose'], f"{c['at_frame'] / 60:.3f}s pose {c['pose']} ({c['frames']}f)") for c in commands], folder / 'native-sequence.png')
        playback = []
        for command in commands:
            image = Image.new('RGBA', (240, 260), (25, 28, 38, 255))
            image.alpha_composite(poses[command['pose']].resize((240, 240), Image.Resampling.NEAREST), (0, 20))
            ImageDraw.Draw(image).text((8, 4), f"native animation {chosen}, pose {command['pose']}", fill='white')
            playback.append(image.convert('RGB'))
        # One native pass only. Do not turn terminal hold poses into a new cycle.
        playback[0].save(folder / 'native-sequence.gif', save_all=True, append_images=playback[1:],
                         duration=[round(c['frames'] * 1000 / 60) for c in commands])
        report['characters'][name] = dict(sprite_set=f'{sprite_set:02X}', graphic=f'{graphic:02X}',
            palette_offset=f'{palette:03X}', poses=len(poses), native_animations=animations,
            streamed_graphics=streams, preview_animation=chosen)
    (args.output / 'manifest.json').write_text(json.dumps(report, indent=2) + '\n')
    print(f'Extracted 16 Vile and 45 Sigma layouts to {args.output}; runtime unchanged.')


if __name__ == '__main__':
    main()
