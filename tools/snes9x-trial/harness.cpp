// SPDX-License-Identifier: MIT
// Independent libretro benchmark host. Does not link mmx-core.
#include "libretro.h"
#include "mmx_wide.h"
#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <iterator>
#include <stdexcept>
#include <string>
#include <vector>

static uint16_t pads[2];
static std::vector<uint32_t> pixels;
static std::vector<float> audio;
static unsigned width, height;
static size_t video_frames, audio_frames;
static const char *region = "auto";

static bool environment(unsigned command, void *data) {
    switch (command) {
    case RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:
        return *static_cast<retro_pixel_format *>(data) == RETRO_PIXEL_FORMAT_RGB565;
    case RETRO_ENVIRONMENT_GET_VARIABLE: {
        auto *v = static_cast<retro_variable *>(data);
        if (!std::strcmp(v->key, "snes9x_region")) v->value = region;
        else if (!std::strcmp(v->key, "snes9x_overclock_cycles")) v->value = "disabled";
        else if (!std::strcmp(v->key, "snes9x_randomize_memory")) v->value = "disabled";
        else if (!std::strcmp(v->key, "snes9x_overscan")) v->value = "enabled";
        else { v->value = nullptr; return false; }
        return true;
    }
    case RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE:
        *static_cast<bool *>(data) = false;
        return true;
    case RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE:
        *static_cast<int *>(data) = 3; // Always generate both; no frameskip.
        return true;
    case RETRO_ENVIRONMENT_GET_CAN_DUPE:
        *static_cast<bool *>(data) = true;
        return true;
    default:
        return false;
    }
}

static void video(const void *data, unsigned w, unsigned h, size_t pitch) {
    if (!data) return;
    data = retro_mmx_wide_frame(data, &w, h, &pitch);
    width = w; height = h;
    ++video_frames;
    pixels.resize(size_t(w) * h);
    for (unsigned y = 0; y < h; ++y) {
        auto *row = reinterpret_cast<const uint16_t *>(static_cast<const uint8_t *>(data) + y * pitch);
        for (unsigned x = 0; x < w; ++x) {
            uint32_t p = row[x];
            uint32_t r = (p >> 11) & 31, g = (p >> 5) & 63, b = p & 31;
            pixels[size_t(y) * w + x] = (((r << 3) | (r >> 2)) << 16)
                | (((g << 2) | (g >> 4)) << 8) | (b << 3) | (b >> 2);
        }
    }
}

static size_t sound(const int16_t *data, size_t frames) {
    audio_frames += frames;
    audio.resize(frames * 2);
    std::transform(data, data + frames * 2, audio.begin(), [](int16_t s) { return s / 32768.0f; });
    return frames;
}
static void sound_single(int16_t l, int16_t r) { const int16_t s[] = {l, r}; sound(s, 1); }
static void poll() {}
static int16_t input(unsigned port, unsigned device, unsigned, unsigned id) {
    // Libretro B,Y,Select,Start,Up,Down,Left,Right,A,X,L,R = IDs 0..11.
    return port < 2 && device == RETRO_DEVICE_JOYPAD && id < 12
        ? (pads[port] >> (15 - id)) & 1 : 0;
}
static std::vector<uint8_t> read(const char *path) {
    std::ifstream f(path, std::ios::binary);
    if (!f) throw std::runtime_error(std::string("cannot read ") + path);
    return {std::istreambuf_iterator<char>(f), {}};
}
static size_t number(const char *s) {
    std::string text(s);
    if (text.empty() || text.find_first_not_of("0123456789") != std::string::npos)
        throw std::runtime_error("invalid frame count");
    return std::stoull(text);
}

int main(int argc, char **argv) try {
    if (argc != 8 && argc != 11 && argc != 12) throw std::runtime_error("usage: snes9x-trial ROM inputs.bin frames warmup out-dir auto|ntsc|pal sample-rate [margin display-pc emitter-pc [capture-frames]]");
    const size_t frames = number(argv[3]), warmup = number(argv[4]);
    if (!frames || warmup > SIZE_MAX - frames) throw std::runtime_error("invalid frame counts");
    auto rom = read(argv[1]), inputs = read(argv[2]);
    if (frames + warmup > SIZE_MAX / 4 || inputs.size() != (frames + warmup) * 4)
        throw std::runtime_error("inputs must contain one pair of little-endian u16 pads per frame");
    region = argv[6];
    if (std::strcmp(region, "auto") && std::strcmp(region, "ntsc") && std::strcmp(region, "pal"))
        throw std::runtime_error("invalid region");
    retro_set_environment(environment);
    retro_set_video_refresh(video);
    retro_set_audio_sample(sound_single);
    retro_set_audio_sample_batch(sound);
    retro_set_input_poll(poll);
    retro_set_input_state(input);
    retro_init();
    retro_game_info game = {argv[1], rom.data(), rom.size(), nullptr};
    if (!retro_load_game(&game)) throw std::runtime_error("Snes9x rejected ROM");
    const unsigned margin = argc >= 11 ? number(argv[8]) : 0;
    retro_mmx_wide_configure(margin, argc >= 11 ? number(argv[9]) : 0, argc >= 11 ? number(argv[10]) : 0);
    retro_system_av_info av{};
    retro_get_system_av_info(&av);
    if (av.timing.sample_rate != number(argv[7])) throw std::runtime_error("sample rate mismatch");
    auto *wram = static_cast<uint8_t *>(retro_get_memory_data(RETRO_MEMORY_SYSTEM_RAM));
    if (!wram || retro_get_memory_size(RETRO_MEMORY_SYSTEM_RAM) != 0x20000)
        throw std::runtime_error("Snes9x did not expose 128 KiB WRAM");
    const std::string out = argv[5];
    auto write_ppm = [&](const std::string &path) {
        std::ofstream image(path, std::ios::binary);
        image << "P6\n" << width << ' ' << height << "\n255\n";
        for (auto p : pixels) { const char rgb[] = {char(p >> 16), char(p >> 8), char(p)}; image.write(rgb, 3); }
        image.flush();
        if (!image) throw std::runtime_error("cannot write " + path);
    };
    std::vector<size_t> captures;
    if (argc == 12 && std::strcmp(argv[11], "-")) {
        std::string list = argv[11];
        size_t at = 0;
        do {
            auto end = list.find(',', at);
            captures.push_back(number(list.substr(at, end - at).c_str()));
            if (end == std::string::npos) break;
            at = end + 1;
        } while (at < list.size());
    }
    std::ofstream csv(out + "/snes9x.csv");
    if (!csv) throw std::runtime_error("cannot open output CSV");
    csv << "frame,ns,enemies,lag,mode,x,y\n";
    for (size_t f = 0; f < frames + warmup; ++f) {
        for (unsigned p = 0; p < 2; ++p)
            pads[p] = inputs[f * 4 + p * 2] | (inputs[f * 4 + p * 2 + 1] << 8);
        auto before = wram[0xb9b];
        const auto start = std::chrono::steady_clock::now();
        retro_run();
        const auto ns = std::chrono::duration_cast<std::chrono::nanoseconds>(std::chrono::steady_clock::now() - start).count();
        if (std::find(captures.begin(), captures.end(), f + 1) != captures.end())
            write_ppm(out + "/snes9x-" + std::to_string(f + 1) + ".ppm");
        if (f >= warmup) {
            unsigned enemies = 0;
            for (unsigned k = 0; k < 15; ++k) enemies += wram[0xe68 + k * 0x40] != 0;
            csv << f + 1 << ',' << ns << ',' << enemies << ',' << (before == wram[0xb9b])
                << ',' << (unsigned(wram[0xd1]) | (unsigned(wram[0xd2]) << 8) | (unsigned(wram[0xd3]) << 16))
                << ',' << (wram[0xbad] | (wram[0xbae] << 8))
                << ',' << (wram[0xbb0] | (wram[0xbb1] << 8)) << '\n';
        }
    }
    if (video_frames != frames + warmup || !audio_frames)
        throw std::runtime_error("missing video frames or audio output");
    std::ofstream ppm(out + "/snes9x.ppm", std::ios::binary);
    ppm << "P6\n" << width << ' ' << height << "\n255\n";
    for (auto p : pixels) { const char rgb[] = {char(p >> 16), char(p >> 8), char(p)}; ppm.write(rgb, 3); }
    std::ofstream ram(out + "/snes9x.wram", std::ios::binary);
    ram.write(reinterpret_cast<char *>(wram), 0x20000);
    csv.flush(); ppm.flush(); ram.flush();
    if (!csv || !ppm || !ram) throw std::runtime_error("could not write benchmark outputs");
    std::vector<uint8_t> state(retro_serialize_size());
    if (!retro_serialize(state.data(), state.size())) throw std::runtime_error("Snes9x serialization failed");
    std::ofstream snapshot(out + "/snes9x.state", std::ios::binary);
    snapshot.write(reinterpret_cast<const char *>(state.data()), state.size());
    snapshot.flush();
    if (!snapshot) throw std::runtime_error("could not write final Snes9x state");
    retro_system_info info{};
    retro_get_system_info(&info);
    std::printf("Snes9x %s: %.6f fps, %.0f Hz, %zu video frames, %zu stereo samples\n",
        info.library_version, av.timing.fps, av.timing.sample_rate, video_frames, audio_frames);
    if (margin) {
        uint64_t display, isolated, failed, sprites;
        retro_mmx_wide_stats(&display, &isolated, &failed, &sprites);
        std::printf("Snes9x wide: %ux%u, %llu display hooks, %llu isolated calls, %llu failed, %llu extra sprites\n",
            width, height, (unsigned long long)display, (unsigned long long)isolated,
            (unsigned long long)failed, (unsigned long long)sprites);
        std::ofstream stats(out + "/snes9x-wide.json");
        stats << "{\"margin\":" << margin << ",\"display_hooks\":" << display << ",\"isolated_calls\":" << isolated
            << ",\"isolated_failed\":" << failed << ",\"extra_sprites\":" << sprites << "}\n";
        if (failed) throw std::runtime_error("isolated sprite emitter failed; widescreen result requires investigation");
    }
    retro_unload_game();
    retro_deinit();
    return 0;
} catch (const std::exception &e) {
    std::fprintf(stderr, "snes9x-trial: %s\n", e.what());
    return 2;
}
