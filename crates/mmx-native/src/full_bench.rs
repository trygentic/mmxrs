//! Full native CPU presentation + actual GPU scaler, without display/audio waits.
//! MMX_FULL_BENCH=DIR enables timing; MMX_CAPTURE=DIR records a separate run.
use crate::{
    cli::Args,
    video::{fit_rect, FitRenderer},
};
use mmx_core::Game;
use pixels::wgpu;
use serde_json::json;
use std::{
    fs,
    io::{BufWriter, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    time::Instant,
};

fn number(key: &str, default: u64) -> Result<u64, String> {
    std::env::var(key).map_or(Ok(default), |v| {
        v.parse().map_err(|_| format!("invalid {key}"))
    })
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    source: Option<wgpu::Texture>,
    target: wgpu::Texture,
    fit: FitRenderer,
    name: String,
    output: (u32, u32),
}
impl Gpu {
    fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or("no GPU adapter")?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("mmx full benchmark"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
            },
            None,
        ))
        .map_err(err)?;
        let output = (
            u32::try_from(number("MMX_BENCH_WIDTH", 1920)?).map_err(err)?,
            u32::try_from(number("MMX_BENCH_HEIGHT", 1080)?).map_err(err)?,
        );
        if output.0 == 0 || output.1 == 0 {
            return Err("empty benchmark output".into());
        }
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mmx full benchmark output"),
            size: wgpu::Extent3d {
                width: output.0,
                height: output.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let fit = FitRenderer::new_for_device(&device, format);
        Ok(Self {
            device,
            queue,
            source: None,
            target,
            fit,
            name: format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type),
            output,
        })
    }
    fn render(&mut self, rgba: &[u8], w: usize, h: usize) {
        let size = wgpu::Extent3d {
            width: w as u32,
            height: h as u32,
            depth_or_array_layers: 1,
        };
        if self.source.as_ref().is_none_or(|s| s.size() != size) {
            self.source = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("mmx frame"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        let source = self.source.as_ref().unwrap();
        self.queue.write_texture(
            source.as_image_copy(),
            rgba,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(w as u32 * 4),
                rows_per_image: Some(h as u32),
            },
            size,
        );
        let target = self.target.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let dest = fit_rect(self.output, (w as u32, h as u32), 0.0);
        self.fit.render_texture(
            &mut encoder,
            &target,
            &self.device,
            &self.queue,
            source,
            dest,
        );
        let index = self.queue.submit([encoder.finish()]);
        // A CPU submit time alone would miss asynchronous GPU work. Wait for
        // this frame's upload/scaler to finish, without vsync or a compositor.
        self.device
            .poll(wgpu::Maintain::WaitForSubmissionIndex(index));
    }
}

struct Capture {
    dir: PathBuf,
    child: Option<Child>,
    pipe: Option<BufWriter<ChildStdin>>,
    audio: BufWriter<fs::File>,
    from: u64,
    through: u64,
    frames: u64,
}
impl Capture {
    fn new(dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&dir).map_err(err)?;
        let audio = BufWriter::new(fs::File::create(dir.join("audio.f32le")).map_err(err)?);
        Ok(Self {
            dir,
            child: None,
            pipe: None,
            audio,
            from: number("MMX_CAPTURE_FROM", 1201)?,
            through: number("MMX_CAPTURE_THROUGH", u64::MAX)?,
            frames: 0,
        })
    }
    fn frame(
        &mut self,
        f: u64,
        rgba: &[u8],
        w: usize,
        h: usize,
        fps: f64,
        audio: &[(f32, f32)],
    ) -> Result<(), String> {
        if f < self.from || f > self.through {
            return Ok(());
        }
        if self.child.is_none() {
            let log = fs::File::create(self.dir.join("encode.log")).map_err(err)?;
            let mut child = Command::new("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "warning",
                    "-f",
                    "rawvideo",
                    "-pixel_format",
                    "rgba",
                    "-video_size",
                    &format!("{w}x{h}"),
                    "-framerate",
                    &format!("{fps:.9}"),
                    "-i",
                    "pipe:0",
                    "-an",
                    "-vf",
                    "scale=iw*3:ih*3:flags=neighbor",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "fast",
                    "-crf",
                    "18",
                    "-pix_fmt",
                    "yuv420p",
                    "-movflags",
                    "+faststart",
                ])
                .arg(self.dir.join("video-only.mp4"))
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(log)
                .spawn()
                .map_err(err)?;
            self.pipe = Some(BufWriter::new(child.stdin.take().unwrap()));
            self.child = Some(child);
        }
        self.pipe.as_mut().unwrap().write_all(rgba).map_err(err)?;
        for &(l, r) in audio {
            self.audio.write_all(&l.to_le_bytes()).map_err(err)?;
            self.audio.write_all(&r.to_le_bytes()).map_err(err)?;
        }
        self.frames += 1;
        Ok(())
    }
    fn finish(mut self) -> Result<(), String> {
        if let Some(mut p) = self.pipe.take() {
            p.flush().map_err(err)?;
            drop(p);
        }
        self.audio.flush().map_err(err)?;
        let Some(mut child) = self.child.take() else {
            return Err("no frames captured".into());
        };
        if !child.wait().map_err(err)?.success() {
            return Err("video encoding failed".into());
        }
        let log = fs::File::options()
            .append(true)
            .open(self.dir.join("encode.log"))
            .map_err(err)?;
        let status = Command::new("ffmpeg")
            .args(["-y", "-v", "warning", "-i"])
            .arg(self.dir.join("video-only.mp4"))
            .args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"])
            .arg(self.dir.join("audio.f32le"))
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-shortest",
                "-movflags",
                "+faststart",
            ])
            .arg(self.dir.join("highway-four-player.mp4"))
            .stdout(Stdio::null())
            .stderr(log)
            .status()
            .map_err(err)?;
        if !status.success() {
            return Err("audio mux failed".into());
        }
        eprintln!(
            "captured {} gameplay frames: {}",
            self.frames,
            self.dir.join("highway-four-player.mp4").display()
        );
        Ok(())
    }
}

pub struct FullBench {
    dir: Option<PathBuf>,
    gpu: Option<Gpu>,
    capture: Option<Capture>,
    rgba: Vec<u8>,
    warmup: u64,
    rows: Vec<(u64, [u64; 7], [Option<[u16; 5]>; 4])>,
    config: serde_json::Value,
    charging_frames: [u64; 4],
}
impl FullBench {
    pub fn from_env(args: &Args, game: &mut Game) -> Result<Option<Self>, String> {
        let dir = std::env::var_os("MMX_FULL_BENCH").map(PathBuf::from);
        let capture = std::env::var_os("MMX_CAPTURE")
            .map(|d| Capture::new(d.into()))
            .transpose()?;
        if dir.is_none() && capture.is_none() {
            return Ok(None);
        }
        if dir.is_some() && capture.is_some() {
            return Err(
                "benchmark and capture must run separately to avoid encoder contention".into(),
            );
        }
        if let Some(d) = &dir {
            fs::create_dir_all(d).map_err(err)?;
        }
        game.set_audio_rate(48_000);
        let gpu = if dir.is_some() {
            Some(Gpu::new()?)
        } else {
            None
        };
        let config = json!({"backend":game.backend_identity(),"players":args.players,"characters":args.characters.map(|c|c.label()),"widescreen":format!("{:?}",args.widescreen),"lighting":args.dynamic_lighting,"charge_effects":args.charge_effects,"wide_gameplay":args.wide_gameplay,"overclock":format!("{:?}",args.overclock()),"movie":args.movie,"route_followers":args.movie_route,"demo_bots":args.demo_bots,"live_unrest":std::env::var("MMX_LIVE_UNREST").ok(),"demo_survival":args.demo_survival,"audio_hz":48000,"gpu":gpu.as_ref().map(|g|&g.name),"gpu_output":gpu.as_ref().map(|g|g.output),"excluded":["OS compositor/vsync waits","audio-device playback waits","video encoding","bot route precomputation"]});
        Ok(Some(Self {
            dir,
            gpu,
            capture,
            rgba: Vec::new(),
            warmup: number("MMX_BENCH_WARMUP", 1200)?,
            rows: Vec::new(),
            config,
            charging_frames: [0; 4],
        }))
    }
    pub fn frame(
        &mut self,
        f: u64,
        game: &Game,
        args: &Args,
        start: Instant,
        bot_ns: u64,
        core_ns: u64,
        audio: &[(f32, f32)],
    ) -> Result<(), String> {
        let (px, w, h) = game.frame();
        self.rgba.resize(w * h * 4, 0);
        let [copy, effects, ui] = crate::presentation::prepare(
            &mut self.rgba,
            px,
            w,
            h,
            game,
            args.dynamic_lighting,
            args.charge_effects,
        );
        let t = Instant::now();
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.render(&self.rgba, w, h);
        }
        let gpu = t.elapsed().as_nanos() as u64;
        let total = start.elapsed().as_nanos() as u64;
        if self.dir.is_some() && f > self.warmup {
            let at = mmx_core::ram::wram_index(mmx_core::ram::X_BASE);
            let p1: &[u8; mmx_core::ram::X_BLOCK_LEN] = game.wram()
                [at..at + mmx_core::ram::X_BLOCK_LEN]
                .try_into()
                .unwrap();
            for (slot, actor) in [
                Some(p1),
                game.visible_p2_object(),
                game.visible_extra_player_object(0),
                game.visible_extra_player_object(1),
            ]
            .into_iter()
            .enumerate()
            {
                if matches!(
                    game.player_character(slot),
                    Some(mmx_core::Character::X | mmx_core::Character::Zero)
                ) && actor.is_some_and(|a| a[0x58] == 4)
                {
                    self.charging_frames[slot] += 1;
                }
            }
            self.rows.push((
                f,
                [bot_ns, core_ns, copy, effects, ui, gpu, total],
                std::array::from_fn(|p| {
                    let visible = match p {
                        0 => true,
                        1 => !game.coop.p2_hidden,
                        _ => game.visible_extra_player_object(p - 2).is_some(),
                    };
                    visible.then(|| game.player_physics_state(p)).flatten()
                }),
            ));
        }
        if let Some(c) = self.capture.as_mut() {
            c.frame(f, &self.rgba, w, h, game.fps(), audio)?;
        }
        Ok(())
    }
    pub fn finish(self, game: &Game) -> Result<(), String> {
        if let Some(c) = self.capture {
            c.finish()?;
        }
        let Some(dir) = self.dir else { return Ok(()) };
        if self.rows.is_empty() {
            return Err("benchmark contains no measured frames".into());
        }
        let mut stats = serde_json::Map::new();
        for (i, key) in [
            "bots",
            "game_and_audio",
            "copy_rgba",
            "lighting_and_charge",
            "ui",
            "gpu_upload_scale_wait",
            "total",
            "game_and_render",
        ]
        .into_iter()
        .enumerate()
        {
            let mut v: Vec<u64> = self
                .rows
                .iter()
                .map(|r| {
                    if i == 7 {
                        r.1[6].saturating_sub(r.1[0])
                    } else {
                        r.1[i]
                    }
                })
                .collect();
            v.sort_unstable();
            let n = v.len();
            let mean = v.iter().sum::<u64>() as f64 / n as f64 / 1e6;
            stats.insert(key.into(),json!({"mean_ms":mean,"p50_ms":v[n/2] as f64/1e6,"p95_ms":v[n*95/100] as f64/1e6,"p99_ms":v[n*99/100] as f64/1e6,"max_ms":v[n-1] as f64/1e6,"capacity_fps":1000.0/mean}));
        }
        let report = json!({"config":self.config,"warmup_frames":self.warmup,"measured_frames":self.rows.len(),"game_fps":game.fps(),"frames_over_budget":self.rows.iter().filter(|r|r.1[6] as f64/1e6>1000.0/game.fps()).count(),"four_visible_frames":self.rows.iter().filter(|r|r.2.iter().all(Option::is_some)).count(),"four_alive_frames":self.rows.iter().filter(|r|r.2.iter().all(|p|p.is_some_and(|p|p[2]>0))).count(),"charge_effect_active_frames":self.charging_frames,"phases":stats});
        fs::write(
            dir.join("report.json"),
            serde_json::to_vec_pretty(&report).map_err(err)?,
        )
        .map_err(err)?;
        let mut csv = BufWriter::new(fs::File::create(dir.join("frames.csv")).map_err(err)?);
        writeln!(
            csv,
            "frame,bot_ns,game_audio_ns,copy_ns,effects_ns,ui_ns,gpu_ns,total_ns,players"
        )
        .map_err(err)?;
        for (f, t, p) in self.rows {
            writeln!(
                csv,
                "{f},{},{},{},{},{},{},{},{}",
                t[0],
                t[1],
                t[2],
                t[3],
                t[4],
                t[5],
                t[6],
                serde_json::to_string(&p).map_err(err)?.replace(',', ";")
            )
            .map_err(err)?;
        }
        eprintln!("full-render benchmark: {}", report["phases"]["total"]);
        Ok(())
    }
}
