//! Safe, instance-owned interface to the Snes9x image. Separate library images
//! isolate upstream's globals, including when two rollback peers share a process.
pub mod api;
#[cfg(any(target_arch = "wasm32", test))]
mod wasm_libc;
pub const BUILD_ID: &str = env!("MMX_SNES9X_BUILD_ID");
use api::*;
use std::sync::atomic::AtomicU8;
static VOICE_MUTE: AtomicU8 = AtomicU8::new(0);
pub fn set_voice_mute(mask: u8) {
    VOICE_MUTE.store(mask, Ordering::Relaxed);
}

use std::{
    path::PathBuf,
    sync::atomic::Ordering,
};

type Call = unsafe extern "C" fn(u32, u64, u64, *mut std::ffi::c_void, usize) -> u64;
#[repr(C)]
#[derive(Default)]
struct Regs {
    a: u16,
    x: u16,
    y: u16,
    s: u16,
    d: u16,
    pc: u16,
    dbr: u8,
    pbr: u8,
    p: u8,
    emulation: u8,
}
#[repr(C)]
struct Shadow {
    live: *const u16,
    next: *const u16,
    masks: [u64; 14],
    palettes: [u16; 48],
    pending: u32,
    restore: u32,
}
#[repr(C)]
struct Sprite {
    x: i32,
    y: u8,
    tile: u8,
    attr: u8,
    large: u8,
    page: i32,
    extra: i32,
}

/// One loaded copy of the core. On desktop every instance loads its own copy
/// of the embedded library from a temp file, so upstream's globals stay
/// separate. On wasm the core is linked statically, so only one can exist.
#[cfg(not(target_arch = "wasm32"))]
struct Image {
    library: Option<libloading::Library>,
    path: PathBuf,
}
#[cfg(not(target_arch = "wasm32"))]
static NEXT_IMAGE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(not(target_arch = "wasm32"))]
impl Image {
    fn open() -> Result<(Self, Call), String> {
        let ext = if cfg!(target_os = "macos") {
            "dylib"
        } else if cfg!(windows) {
            "dll"
        } else {
            "so"
        };
        let path = std::env::temp_dir().join(format!(
            "mmx-snes9x-{}-{}.{}",
            std::process::id(),
            NEXT_IMAGE.fetch_add(1, Ordering::Relaxed),
            ext
        ));
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|e| e.to_string())?;
        file.write_all(include_bytes!(env!("MMX_SNES9X_LIBRARY")))
            .map_err(|e| e.to_string())?;
        drop(file);
        // From here on, dropping `image` removes the file.
        let mut image = Self {
            library: None,
            path,
        };
        let library = unsafe { libloading::Library::new(&image.path) }.map_err(|e| e.to_string())?;
        let api: Call = unsafe { *library.get(b"retro_mmx_host\0").map_err(|e| e.to_string())? };
        image.library = Some(library);
        Ok((image, api))
    }
    fn id(&self) -> PathBuf {
        self.path.clone()
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Image {
    fn drop(&mut self) {
        drop(self.library.take());
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(target_arch = "wasm32")]
struct Image;
#[cfg(target_arch = "wasm32")]
static IMAGE_IN_USE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(target_arch = "wasm32")]
unsafe extern "C" {
    fn retro_mmx_host(op: u32, a: u64, b: u64, p: *mut std::ffi::c_void, len: usize) -> u64;
    fn __wasm_call_ctors();
}
#[cfg(target_arch = "wasm32")]
impl Image {
    fn open() -> Result<(Self, Call), String> {
        // ponytail: one static core per module; the browser runs one Game.
        if IMAGE_IN_USE.swap(true, Ordering::Acquire) {
            return Err("the browser build runs one Snes9x instance at a time".into());
        }
        static CTORS: std::sync::Once = std::sync::Once::new();
        // C++ static constructors (libc++ streams, Snes9x globals).
        CTORS.call_once(|| unsafe { __wasm_call_ctors() });
        Ok((Image, retro_mmx_host))
    }
    fn id(&self) -> PathBuf {
        PathBuf::from("snes9x-static")
    }
}
#[cfg(target_arch = "wasm32")]
impl Drop for Image {
    fn drop(&mut self) {
        IMAGE_IN_USE.store(false, Ordering::Release);
    }
}

pub struct CpuSnapshot {
    owner: PathBuf,
    bytes: Vec<u8>,
}
#[repr(C)]
struct HostLine {
    mode: u8,
    main: u8,
    sub: u8,
    blank: u8,
    brightness: u8,
    math: u8,
    h: [u16; 4],
    v: [u16; 4],
    fixed: u16,
    backdrop: u16,
}
pub struct Native {
    _image: Image,
    _not_sync: std::marker::PhantomData<std::cell::Cell<()>>,
    path: PathBuf,
    api: Call,
    pub p2: P2Tiles,
    dirty: bool,
    restore: bool,
    wide: u16,
    clock: CpuOverclock,
    fps: f64,
    single_step: bool,
    trap_revision: Option<u64>,
    lines: Vec<LineRegs>,
    mute: u8,
    record_lines: bool,
    coverage: bool,
}
// Each image owns its globals; exclusive Rust access protects execution.

impl Drop for Native {
    fn drop(&mut self) {
        // Fields drop after this, so the image outlives the shutdown call.
        self.call(1, 0, 0, std::ptr::null_mut(), 0);
    }
}
impl Native {
    pub fn new(rom: &[u8], config: &SnesEmulatorConfig) -> Result<Self, String> {
        let (image, api) = Image::open()?;
        let path = image.id();
        let mut this = Self {
            _image: image,
            _not_sync: std::marker::PhantomData,
            path,
            api,
            p2: P2Tiles::default(),
            dirty: true,
            restore: true,
            wide: 0,
            clock: CpuOverclock::Off,
            fps: 60.0988,
            single_step: false,
            trap_revision: None,
            lines: Vec::new(),
            mute: 0,
            record_lines: false,
            coverage: false,
        };
        let region = match config.forced_timing_mode {
            None => 0,
            Some(TimingMode::Ntsc) => 1,
            Some(TimingMode::Pal) => 2,
        };
        if this.call(0, region, 0, rom.as_ptr().cast_mut().cast(), rom.len()) == 0 {
            return Err("Snes9x rejected ROM".into());
        }
        this.fps = f64::from_bits(this.call(35, 0, 0, std::ptr::null_mut(), 0));
        this.reload_config(config);
        Ok(this)
    }
    // SAFETY: only this module calls the private command interface. Its fixed
    // layouts/counts match mmx_host.h/.cpp; each borrowed buffer stays live for
    // the synchronous call. The owned Library outlives api and all returned
    // memory, and !Sync excludes concurrent access to the image's globals.
    fn call(&self, op: u32, a: u64, b: u64, p: *mut std::ffi::c_void, len: usize) -> u64 {
        unsafe { (self.api)(op, a, b, p, len) }
    }
    fn value(&self, op: u32, a: u64, b: u64) -> u64 {
        self.call(op, a, b, std::ptr::null_mut(), 0)
    }
    fn bytes(&self, op: u32) -> Vec<u8> {
        let n = self.value(op, 0, 0) as usize;
        let mut v = vec![0; n];
        self.call(op, 0, 0, v.as_mut_ptr().cast(), n);
        v
    }
    pub fn sync_traps(&mut self, revision: u64, addresses: impl Iterator<Item = u32>) {
        if self.trap_revision == Some(revision) {
            return;
        }
        let addresses: Vec<u32> = addresses.collect();
        self.call(
            6,
            0,
            0,
            addresses.as_ptr().cast_mut().cast(),
            addresses.len(),
        );
        self.trap_revision = Some(revision);
    }
    fn shadow(&self, live: bool) -> Shadow {
        let t = &self.p2;
        let words = if live {
            [t.slots, t.page1, t.page2, t.page4, t.pal, t.pal3, t.pal4]
        } else {
            [
                t.next_slots,
                t.next_page1,
                t.next_page2,
                t.next_page4,
                t.next_pal,
                t.next_pal3,
                t.next_pal4,
            ]
        };
        let mut masks = [0; 14];
        for (i, m) in words.into_iter().enumerate() {
            masks[2 * i] = m as u64;
            masks[2 * i + 1] = (m >> 64) as u64;
        }
        let mut palettes = [0; 48];
        if live {
            palettes[..16].copy_from_slice(&t.palette);
            palettes[16..32].copy_from_slice(&t.palette3);
            palettes[32..].copy_from_slice(&t.palette4)
        } else {
            palettes[..16].copy_from_slice(&t.next_palette);
            palettes[16..32].copy_from_slice(&t.next_palette3);
            palettes[32..].copy_from_slice(&t.next_palette4)
        }
        Shadow {
            live: t.page.as_ptr(),
            next: t.next_page.as_ptr(),
            masks,
            palettes,
            pending: u32::from(t.pending),
            restore: u32::from(live),
        }
    }
    fn prepare(&mut self) {
        if self.dirty {
            if self.restore {
                let mut data = self.shadow(true);
                self.call(25, 0, 0, (&mut data as *mut Shadow).cast(), 1);
            }
            let mut data = self.shadow(false);
            self.call(25, 0, 0, (&mut data as *mut Shadow).cast(), 1);
            self.dirty = false;
            self.restore = false;
        }
        let mute = VOICE_MUTE.load(Ordering::Relaxed);
        if mute != self.mute {
            self.value(10, 3, u64::from(mute));
            self.mute = mute;
        }
    }
    fn latch(&mut self) {
        if self.value(26, 0, 0) == 0 {
            return;
        }
        let t = &mut self.p2;
        t.page.copy_from_slice(t.next_page.as_ref());
        t.slots = t.next_slots;
        t.page1 = t.next_page1;
        t.page2 = t.next_page2;
        t.page4 = t.next_page4;
        t.pal = t.next_pal;
        t.pal3 = t.next_pal3;
        t.pal4 = t.next_pal4;
        t.palette = t.next_palette;
        t.palette3 = t.next_palette3;
        t.palette4 = t.next_palette4;
        t.pending = false;
    }
    pub fn tick<R: Renderer, A: AudioOutput>(
        &mut self,
        r: &mut R,
        a: &mut A,
        input: &SnesInputs,
    ) -> Result<TickEffect, String> {
        self.prepare();
        let bits = u64::from(input.p1) | (u64::from(input.p2) << 16);
        let frame = self.value(2, bits, u64::from(self.single_step)) != 0;
        self.latch();
        let n = self.value(11, 0, 0) as usize;
        if n > 0 {
            let samples =
                unsafe { std::slice::from_raw_parts(self.value(12, 0, 0) as *const f32, n * 2) };
            for pair in samples.as_chunks::<2>().0 {
                a.push_sample(pair[0].into(), pair[1].into());
            }
            self.value(13, 0, 0);
        }
        if !frame {
            return Ok(TickEffect::None);
        }
        let mut size = [0u32; 2];
        let pixels = self.call(14, 0, 0, size.as_mut_ptr().cast(), 2) as *const Color;
        let count = size[0] as usize * size[1] as usize;
        if count == 0 || count > 640 * 512 || pixels.is_null() {
            return Err("invalid Snes9x video frame".into());
        }
        let colors = unsafe { std::slice::from_raw_parts(pixels, count) };
        r.render_frame(
            colors,
            FrameSize {
                width: size[0],
                height: size[1],
            },
            self.fps,
        );
        if self.record_lines {
            let records =
                unsafe { std::slice::from_raw_parts(self.value(36, 0, 0) as *const HostLine, 239) };
            self.lines = records
                .iter()
                .map(|r| LineRegs {
                    mode: r.mode,
                    main: r.main,
                    sub: r.sub,
                    h_scroll: r.h,
                    v_scroll: r.v,
                    forced_blank: r.blank != 0,
                    brightness: r.brightness,
                    math: r.math,
                    fixed_color: r.fixed,
                    backdrop: r.backdrop,
                })
                .collect();
        }
        Ok(TickEffect::FrameRendered)
    }
    pub fn cpu_registers(&self) -> Registers {
        let mut r = Regs::default();
        self.call(4, 0, 0, (&mut r as *mut Regs).cast(), 1);
        Registers {
            a: r.a,
            x: r.x,
            y: r.y,
            s: r.s,
            d: r.d,
            pc: r.pc,
            dbr: r.dbr,
            pbr: r.pbr,
            p: r.p,
            emulation_mode: r.emulation != 0,
        }
    }
    pub fn set_cpu_registers(&mut self, r: Registers) {
        let mut v = Regs {
            a: r.a,
            x: r.x,
            y: r.y,
            s: r.s,
            d: r.d,
            pc: r.pc,
            dbr: r.dbr,
            pbr: r.pbr,
            p: r.p,
            emulation: u8::from(r.emulation_mode),
        };
        self.call(5, 0, 0, (&mut v as *mut Regs).cast(), 1);
    }
    pub fn at_instruction_boundary(&self) -> bool {
        true
    }
    pub fn next_tick_fetches_opcode(&mut self) -> bool {
        self.value(28, 0, 0) != 0
    }
    pub fn run_cpu_isolated(&mut self, sentinel: u32, _cycles: u32) -> bool {
        self.prepare();
        let done = self.value(3, sentinel.into(), 0) != 0;
        self.latch();
        done
    }
    pub fn cpu_snapshot(&self) -> CpuSnapshot {
        CpuSnapshot {
            owner: self.path.clone(),
            bytes: self.bytes(18),
        }
    }
    pub fn restore_cpu_snapshot(&mut self, mut s: CpuSnapshot) {
        assert_eq!(
            s.owner, self.path,
            "CPU snapshot belongs to another emulator instance"
        );
        assert_ne!(
            self.call(19, 0, 0, s.bytes.as_mut_ptr().cast(), s.bytes.len()),
            0
        );
    }
    pub fn master_cycles(&self) -> u64 {
        self.value(8, 0, 0)
    }
    pub fn ppu_position(&self) -> (u16, u64) {
        let v = self.value(9, 0, 0);
        ((v >> 32) as u16, v as u32 as u64)
    }
    pub fn wram(&self) -> &[u8; 0x20000] {
        unsafe { &*(self.value(7, 0, 0) as *const [u8; 0x20000]) }
    }
    pub fn wram_mut(&mut self) -> &mut [u8; 0x20000] {
        unsafe { &mut *(self.value(7, 0, 0) as *mut [u8; 0x20000]) }
    }
    pub fn vram(&self) -> &[u16; 0x8000] {
        unsafe { &*(self.value(7, 1, 0) as *const [u16; 0x8000]) }
    }
    pub fn oam_bytes(&self) -> [u8; 544] {
        unsafe { *(self.value(7, 3, 0) as *const [u8; 544]) }
    }
    pub fn cgram(&self) -> [u16; 256] {
        unsafe { *(self.value(7, 2, 0) as *const [u16; 256]) }
    }
    pub fn spc_ram(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.value(7, 4, 0) as *const u8, 65536) }
    }
    pub fn dsp_register(&self, a: u8) -> u8 {
        self.value(30, a.into(), 0) as u8
    }
    pub fn obsel(&self) -> (u16, u16) {
        let v = self.value(29, 0, 0);
        (v as u16, (v >> 32) as u16)
    }
    pub fn target_fps(&self) -> f64 {
        self.fps
    }
    pub fn update_audio_output_frequency(&mut self, hz: f64) {
        self.value(10, 0, hz as u64);
    }
    pub fn reload_config(&mut self, c: &SnesEmulatorConfig) {
        self.value(10, 1, u64::from(c.allow_opposing_joypad_directions));
    }
    pub fn set_cpu_overclock(&mut self, c: CpuOverclock) {
        self.clock = c;
        self.value(10, 2, c as u64);
    }
    pub fn cpu_overclock(&self) -> CpuOverclock {
        self.clock
    }
    pub fn p2_tiles(&self) -> &P2Tiles {
        &self.p2
    }
    pub fn set_p2_tiles(&mut self, t: P2Tiles) {
        self.p2 = t;
        self.dirty = true;
        self.restore = true;
        self.prepare();
    }
    pub fn p2_tile_page_mut(&mut self) -> &mut [u16; P2_PAGE_WORDS * P2_PAGES] {
        self.dirty = true;
        self.p2.pending = true;
        &mut self.p2.next_page
    }
    pub fn set_p2_tile_slots(&mut self, m: u128, p1: u128, p2: u128) {
        self.set_p2_tile_slots_4p(m, p1, p2, 0);
    }
    pub fn set_p2_tile_slots_4p(&mut self, m: u128, p1: u128, p2: u128, p4: u128) {
        let t = &mut self.p2;
        t.next_slots = m;
        t.next_page1 = p1;
        t.next_page2 = p2;
        t.next_page4 = p4;
        t.pending = true;
        self.dirty = true;
    }
    pub fn set_p2_palette(&mut self, m: u128, p: [u16; 16]) {
        self.p2.next_pal = m;
        self.p2.next_palette = p;
        self.p2.pending = true;
        self.dirty = true;
    }
    pub fn set_p3_palette(&mut self, m: u128, p: [u16; 16]) {
        self.p2.next_pal3 = m;
        self.p2.next_palette3 = p;
        self.p2.pending = true;
        self.dirty = true;
    }
    pub fn set_p4_palette(&mut self, m: u128, p: [u16; 16]) {
        self.p2.next_pal4 = m;
        self.p2.next_palette4 = p;
        self.p2.pending = true;
        self.dirty = true;
    }
    pub fn set_wide_margin(&mut self, m: u16) {
        self.wide = m.min(192);
        self.value(20, self.wide.into(), 0);
    }
    pub fn wide_margin(&self) -> u16 {
        self.wide
    }
    pub fn set_margin_tiles(&mut self, bg: usize, c: Option<&[u32]>) {
        self.call(
            21,
            bg as u64,
            0,
            c.map_or(std::ptr::null_mut(), |v| v.as_ptr().cast_mut().cast()),
            c.map_or(0, |v| v.len()),
        );
    }
    pub fn set_margin_sprites(&mut self, s: Vec<MarginSprite>) {
        let v: Vec<_> = s
            .into_iter()
            .map(|s| Sprite {
                x: s.x.into(),
                y: s.y,
                tile: s.tile,
                attr: s.attr,
                large: u8::from(s.large),
                page: s.page.map_or(-1, i32::from),
                extra: i32::from(s.extra_palette),
            })
            .collect();
        self.call(22, 0, 0, v.as_ptr().cast_mut().cast(), v.len());
    }
    pub fn set_hud_shift(&mut self, l: u128, r: u128) {
        let mut m = [l as u64, (l >> 64) as u64, r as u64, (r >> 64) as u64];
        self.call(23, 0, 0, m.as_mut_ptr().cast(), 4);
    }
    pub fn hud_shift(&self) -> (u128, u128) {
        let mut m = [0u64; 4];
        self.call(27, 0, 0, m.as_mut_ptr().cast(), 4);
        (
            u128::from(m[0]) | (u128::from(m[1]) << 64),
            u128::from(m[2]) | (u128::from(m[3]) << 64),
        )
    }
    pub fn set_sprite_offset(&mut self, m: u128, dx: i16, dy: i16) {
        let mut m = [m as u64, (m >> 64) as u64];
        self.call(
            24,
            u64::from(dx as u16) | (u64::from(dy as u16) << 16),
            0,
            m.as_mut_ptr().cast(),
            2,
        );
    }
    pub fn set_obj_coverage(&mut self, on: bool) {
        self.coverage = on;
        self.value(10, 4, u64::from(on));
    }
    pub fn obj_visible(&self) -> Option<&[u8]> {
        if !self.coverage {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(self.value(7, 5, 0) as *const u8, 256 * 239) })
    }
    pub fn obj_front(&self) -> Option<&[u8]> {
        if !self.coverage {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(self.value(7, 6, 0) as *const u8, 256 * 239) })
    }
    pub fn frame_inidisp(&self) -> (u8, bool) {
        let v = self.value(31, 0, 0);
        ((v & 255) as u8, v & 256 != 0)
    }
    pub fn bg_map_entry(&self, bg: usize, x: u16, y: u16) -> u16 {
        self.value(32, bg as u64, u64::from(x) | (u64::from(y) << 16)) as u16
    }
    pub fn ppu_registers_debug(&self) -> String {
        format!(
            "Snes9x PPU at {:?}, OBSEL {:?}, INIDISP {:?}",
            self.ppu_position(),
            self.obsel(),
            self.frame_inidisp()
        )
    }
    pub fn set_line_record(&mut self, on: bool) {
        self.record_lines = on;
        self.value(36, 1, u64::from(on));
    }
    pub fn line_regs(&self) -> &[LineRegs] {
        &self.lines
    }
    pub fn set_single_step(&mut self, on: bool) {
        self.single_step = on;
    }
    pub fn save(&self) -> Vec<u8> {
        let n = self.value(15, 0, 0) as usize;
        let mut v = vec![0; n];
        assert_ne!(self.call(16, 0, 0, v.as_mut_ptr().cast(), n), 0);
        v
    }
    pub fn load(&mut self, s: &[u8]) -> Result<(), String> {
        if self.call(17, 0, 0, s.as_ptr().cast_mut().cast(), s.len()) == 0 {
            return Err("Snes9x state rejected".into());
        }
        self.restore = true;
        self.dirty = true;
        Ok(())
    }
}
