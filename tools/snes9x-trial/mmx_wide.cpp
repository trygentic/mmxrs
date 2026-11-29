// SPDX-License-Identifier: MIT
// MMX display adapter: layout maps, OAM-upload latching and isolated emitters.
// The native renderer remains responsible for SNES pixel and color rules.
#include "snes9x.h"
#include "memmap.h"
#include "cpuexec.h"
#include "gfx.h"
#include "mmx_wide.h"
#include "mmx_host.h"
#include <algorithm>
#include <array>
#include <climits>
#include <cstring>

unsigned MmxWideMargin;
uint32_t MmxWideDisplayPc;
bool MmxWidePanel;
int MmxWidePanelShift;
uint32_t MmxWideMaps[2][128 * 128];
std::vector<MmxMarginSprite> MmxWideSprites;
bool MmxWideHudLeft[128], MmxWideHudRight[128];
std::vector<uint16_t> MmxWidePixels;
static uint32_t emitter_pc;
static std::vector<MmxMarginSprite> pending_sprites;
static bool sprites_pending, hud_pending, next_hud_left[128], next_hud_right[128];
static uint64_t frame_number, display_calls, isolated_calls, isolated_failed, emitted_sprites;
static uint8_t seen[43];
static uint64_t queued_at[43], tile_changed[512];
static std::array<uint8_t, 16384> old_obj_vram;
static bool have_obj_vram;
static bool blank_all = true;
static unsigned blank_left, blank_right;

static uint16_t word(const uint8_t *p) { return p[0] | (p[1] << 8); }
static uint16_t ramword(unsigned at) { return word(Memory.RAM + at); }
static void ramword(unsigned at, uint16_t value) {
    Memory.RAM[at] = uint8_t(value); Memory.RAM[at + 1] = uint8_t(value >> 8);
}
static uint8_t rombyte(uint32_t address) {
    unsigned offset = ((address >> 16) & 0x7f) * 0x8000 + (address & 0x7fff);
    return Memory.ROM[offset % Memory.CalculatedSize];
}
static uint32_t romlong(uint32_t a) {
    return rombyte(a) | (rombyte(a + 1) << 8) | (rombyte(a + 2) << 16);
}
static bool stage() { return Memory.RAM[0xd2] == 4 && Memory.RAM[0xd3] != 0; }
static unsigned map_address(int bg, int x, int y) {
    const auto &b = PPU.BG[bg];
    unsigned size = b.BGSize ? 16 : 8;
    unsigned tx = (unsigned(x) / size) & 63, ty = (unsigned(y) / size) & 63;
    unsigned index = (ty & 31) * 32 + (tx & 31);
    if ((tx & 32) && (b.SCSize & 1)) index += 1024;
    if ((ty & 32) && (b.SCSize & 2)) index += (b.SCSize & 1) ? 2048 : 1024;
    return ((b.SCBase + index) & 0x7fff) * 2;
}
static uint16_t layout(int bg, int x, int y) {
    if (x < 0 || y < 0 || x >= 8192 || y >= 8192) return 0;
    unsigned screen = Memory.RAM[(bg ? 0xec00 : 0xe800) + (y >> 8) * 32 + (x >> 8)];
    unsigned at = ((bg ? 0xa600 : 0x2000) + screen * 512 + ((y >> 4) & 15) * 32 + ((x >> 4) & 15) * 2) & 0x1ffff;
    unsigned tile = word(Memory.RAM + at);
    unsigned pointer = Memory.RAM[0xb95] | (Memory.RAM[0xb96] << 8) | (Memory.RAM[0xb97] << 16);
    unsigned address = pointer + tile * 8 + ((((y >> 3) & 1) * 2 + ((x >> 3) & 1)) * 2);
    auto byte = [](unsigned a) -> uint8_t {
        return (a >> 16 == 0x7e || a >> 16 == 0x7f) ? Memory.RAM[(a - 0x7e0000) & 0x1ffff] : rombyte(a);
    };
    return byte(address) | (byte(address + 1) << 8);
}
static unsigned agreement(int bg) {
    const int cx = ramword(bg ? 0x1e8d : 0x1e4d), cy = ramword(bg ? 0x1e90 : 0x1e50);
    unsigned matches = 0;
    for (int y = 0; y < 224; y += 8)
        for (int x = 0; x < 256; x += 8)
            matches += layout(bg, cx + x, cy + y) == word(Memory.VRAM + map_address(bg, cx + x, cy + y));
    return matches * 100 / (28 * 32);
}

uint16_t MmxWideTile(int bg, const uint16_t *native, int x, int y) {
    if (MmxWidePanel && bg < 2 && !PPU.BG[bg].BGSize) {
        uint32_t entry = MmxWideMaps[bg][((y & 1023) / 8) * 128 + ((x & 1023) / 8)];
        if (entry & 0x10000) return uint16_t(entry);
    }
    return word(reinterpret_cast<const uint8_t *>(native));
}

extern "C" void retro_mmx_wide_configure(unsigned margin, uint32_t display, uint32_t emitter) {
    MmxWideMargin = std::min(margin, 192u);
    MmxWideDisplayPc = display;
    emitter_pc = emitter;
    MmxWidePixels.assign((256 + 2 * MmxWideMargin) * 239, 0);
    frame_number = display_calls = isolated_calls = isolated_failed = emitted_sprites = 0;
    MmxWideSprites.clear(); pending_sprites.clear();
    sprites_pending = hud_pending = have_obj_vram = false;
    std::memset(seen, 0, sizeof(seen));
    std::memset(queued_at, 0, sizeof(queued_at));
    std::memset(tile_changed, 0, sizeof(tile_changed));
    std::memset(MmxWideMaps, 0, sizeof(MmxWideMaps));
    std::memset(MmxWideHudLeft, 0, sizeof(MmxWideHudLeft));
    std::memset(MmxWideHudRight, 0, sizeof(MmxWideHudRight));
    blank_all = true; blank_left = blank_right = 0;
}

void MmxWideOamWrite() {
    if(MmxHostActive){MmxHostOamWrite();return;}
    if (sprites_pending) {
        MmxWideSprites.swap(pending_sprites);
        sprites_pending = false;
    }
    if (hud_pending) {
        std::memcpy(MmxWideHudLeft, next_hud_left, sizeof(next_hud_left));
        std::memcpy(MmxWideHudRight, next_hud_right, sizeof(next_hud_right));
        hud_pending = false;
    }
}

void MmxWideFrameEnd() {
    if(MmxHostActive)return;
    bool in_stage = stage();
    std::memset(next_hud_left, 0, sizeof(next_hud_left));
    std::memset(next_hud_right, 0, sizeof(next_hud_right));
    if (in_stage) {
        std::fill(next_hud_left, next_hud_left + 16, true);
        if (ramword(0x1f0e)) std::fill(next_hud_right + 16, next_hud_right + 24, true);
    } else {
        MmxWideSprites.clear(); pending_sprites.clear(); sprites_pending = false;
    }
    hud_pending = true;
    unsigned valid[2] = {in_stage ? agreement(0) : 0, in_stage ? agreement(1) : 0};
    blank_all = !in_stage || Memory.RAM[0x1f24] != 0 || valid[0] < 90;
    const int cx = ramword(0x1e4d), margin = int(MmxWideMargin);
    blank_left = unsigned(std::max(0, std::min(margin, margin - cx)));
    blank_right = unsigned(std::max(0, std::min(margin, cx + 256 + margin - 8192)));
    for (int bg = 0; bg < 2; ++bg) {
        std::memset(MmxWideMaps[bg], 0, sizeof(MmxWideMaps[bg]));
        if (valid[bg] < 90) continue;
        int bx = ramword(bg ? 0x1e8d : 0x1e4d), by = ramword(bg ? 0x1e90 : 0x1e50);
        for (int y = (by - 32) & ~7; y < by + 256; y += 8)
            for (int x = (bx - margin - 32) & ~7; x < bx + 256 + margin + 32; x += 8)
                MmxWideMaps[bg][((y & 1023) / 8) * 128 + ((x & 1023) / 8)] = 0x10000 | layout(bg, x, y);
    }
    ++frame_number;
}

// Execute the sprite-emitter RTS call without letting CPU cycles reach any
// scheduler event. Only this known WRAM-only routine is admitted here; this
// is deliberately not a general DMA-capable co-op execution API.
static bool emit_isolated(unsigned base) {
    ++isolated_calls;
    const auto saved_cpu = CPU;
    const auto saved_icpu = ICPU;
    const auto saved_regs = Registers;
    const auto saved_timings = Timings;
    const auto saved_open_bus = OpenBus;
    Registers.DB = 0x8d; ICPU.ShiftedDB = 0x8d0000;
    Registers.D.W = 0; Registers.X.W = uint16_t(base);
    S9xPackStatus();
    Registers.PL = (Registers.PL | MemoryFlag) & ~(IndexFlag | Decimal);
    S9xUnpackStatus(); S9xFixCycles();
    Memory.RAM[Registers.S.W--] = 0xff;
    Memory.RAM[Registers.S.W--] = 0xfe;
    S9xSetPCBase(emitter_pc);
    CPU.Cycles = 0; CPU.NextEvent = INT_MAX;
    Timings.NextIRQTimer = INT_MAX;
    bool ok = false;
    for (unsigned i = 0; i < 100000; ++i) {
        if (Registers.PCw == 0xffff && Registers.PB == (emitter_pc >> 16)) { ok = true; break; }
        if (Registers.S.W > saved_regs.S.W || CPU.WaitingForInterrupt) break;
        uint8_t op = S9xGetByte(Registers.PBPC);
        ++Registers.PCw;
        S9xOpcodesSlow[op].S9xOpcode();
    }
    CPU = saved_cpu; ICPU = saved_icpu; Registers = saved_regs;
    Timings = saved_timings; OpenBus = saved_open_bus;
    isolated_failed += !ok;
    return ok;
}

void MmxWideDisplay() {
    if(MmxHostActive)return;
    if (!stage() || Memory.RAM[0x1f24]) return;
    ++display_calls;
    std::array<uint8_t, 8192> saved;
    std::memcpy(saved.data(), Memory.RAM, saved.size());
    for (unsigned tile = 0; tile < 512; ++tile) {
        const auto *now = Memory.VRAM + 0xc000 + tile * 32;
        auto *old = old_obj_vram.data() + tile * 32;
        if (have_obj_vram && std::memcmp(now, old, 32)) tile_changed[tile] = frame_number;
        std::memcpy(old, now, 32);
    }
    have_obj_vram = true;
    pending_sprites.clear();
    const int camera = word(saved.data() + 0x1e4d), margin = int(MmxWideMargin);
    for (unsigned slot = 0; slot < 74; ++slot) {
        unsigned base = slot < 43 ? 0xe68 + slot * 0x40 : 0x1928 + (slot - 43) * 0x20;
        const uint8_t *obj = saved.data() + base;
        const bool queued = (obj[0xe] & 0x80) != 0;
        uint8_t id = uint8_t(obj[0xa] + 1);
        bool draw = obj[0] && (queued || (slot < 43 && seen[slot] == id));
        if (slot < 43) { seen[slot] = draw ? id : 0; if (queued) queued_at[slot] = frame_number; }
        if (!draw) continue;
        const int x = int16_t(word(obj + 5) - camera);
        if ((x >= 64 && x < 192) || x < -margin - 128 || x >= 384 + margin) continue;
        uint32_t frames = romlong(0x8d8000 + obj[0x16] * 3);
        unsigned count = rombyte(romlong(frames + (obj[0x17] & 0x7f) * 3));
        if (!count || count >= 128) continue;
        const int shift = x < 128 ? -256 : 256;
        ramword(0x1e4d, uint16_t(camera + shift));
        Memory.RAM[0xe4] = Memory.RAM[0xe5] = Memory.RAM[0xe6] = 0;
        if (!emit_isolated(base)) continue;
        unsigned n = Memory.RAM[0xe4] & 0x7f;
        const size_t start = pending_sprites.size();
        bool stale = false;
        for (unsigned k = 0; k < n; ++k) {
            const uint8_t *o = Memory.RAM + 0x700 + k * 4;
            unsigned high = k / 4 < n / 4 ? (Memory.RAM[0x900 + k / 4] >> (2 * (k % 4)))
                : (Memory.RAM[0xe6] >> (2 * (4 - n % 4 + k % 4)));
            unsigned x9 = o[0] | ((high & 1) << 8);
            int real_x = (x9 >= 256 ? int(x9) - 512 : int(x9)) + shift;
            const bool large = (high & 2) != 0;
            int size = large ? 16 : 8;
            bool edge = (real_x < 0 && real_x + size > -margin) || (real_x + size > 256 && real_x < 256 + margin);
            if (!edge || (queued && real_x >= -16 && real_x <= 254)) continue;
            unsigned tile = o[2] | ((o[3] & 1) << 8);
            if (!queued && slot < 43) {
                for (unsigned dy = 0; dy < (large ? 2u : 1u); ++dy)
                    for (unsigned dx = 0; dx < (large ? 2u : 1u); ++dx)
                        stale |= tile_changed[(tile & 0x100) | ((tile + dy * 16) & 0xf0) | ((tile + dx) & 0xf)] > queued_at[slot] + 1;
            }
            pending_sprites.push_back({real_x, o[1], o[2], o[3], large});
        }
        if (stale) { pending_sprites.resize(start); seen[slot] = 0; }
    }
    std::memcpy(Memory.RAM, saved.data(), saved.size());
    if (pending_sprites.size() > 128) pending_sprites.resize(128);
    emitted_sprites += pending_sprites.size();
    sprites_pending = true;
}

extern "C" const void *retro_mmx_wide_frame(const void *data, unsigned *width, unsigned height, size_t *pitch) {
    if (!MmxWideMargin || *width != 256 || height > 239 || IPPU.DoubleHeightPixels
        || IPPU.Interlace || IPPU.PseudoHires) return data;
    const unsigned wide = 256 + 2 * MmxWideMargin;
    const ptrdiff_t offset = (static_cast<const uint16_t *>(data) - GFX.Screen) / (GFX.Pitch / 2);
    if (offset < 0 || unsigned(offset) + height > 239) return data;
    auto *result = MmxWidePixels.data() + offset * wide;
    for (unsigned y = 0; y < height; ++y) {
        auto *row = result + y * wide;
        if(MmxHostActive)continue;
        if (blank_all) {
            std::fill(row, row + MmxWideMargin, 0);
            std::fill(row + wide - MmxWideMargin, row + wide, 0);
        } else {
            const uint16_t left = row[0], right = row[wide - 1];
            for (unsigned x = 0; x < blank_left; ++x) if (row[x] == left) row[x] = 0;
            for (unsigned x = wide - blank_right; x < wide; ++x) if (row[x] == right) row[x] = 0;
        }
    }
    *width = wide; *pitch = wide * sizeof(uint16_t);
    return result;
}

extern "C" void retro_mmx_wide_stats(uint64_t *display, uint64_t *isolated, uint64_t *failed, uint64_t *sprites) {
    *display = display_calls; *isolated = isolated_calls; *failed = isolated_failed; *sprites = emitted_sprites;
}
