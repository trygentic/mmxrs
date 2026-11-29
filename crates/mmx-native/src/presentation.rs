//! CPU presentation shared by the window and the full-render benchmark.
use mmx_core::Game;
use std::time::Instant;

pub fn prepare(
    rgba: &mut [u8],
    px: &[u32],
    w: usize,
    h: usize,
    game: &Game,
    lighting: bool,
    charge: bool,
) -> [u64; 3] {
    let start = Instant::now();
    for (dst, &c) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&px[..w * h]) {
        *dst = [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255];
    }
    let copy = start.elapsed().as_nanos() as u64;
    let start = Instant::now();
    crate::effects::apply(rgba, w, h, game, lighting, charge);
    let effects = start.elapsed().as_nanos() as u64;
    let start = Instant::now();
    game.draw_ui_rgba(rgba, w, h);
    [copy, effects, start.elapsed().as_nanos() as u64]
}
