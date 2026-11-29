//! Per-phase wall time of [`crate::Game::step`] (docs/widescreen.md
//! "Performance"). Off until the host installs a clock ([`set_clock`]; the
//! core has none, wasm): then every trap body is timed under its trap name,
//! exclusive of nested traps, plus a few named passes. `xtask bench` with
//! `MMX_PROFILE=1` prints the table.

use std::cell::RefCell;

static CLOCK: std::sync::OnceLock<fn() -> u64> = std::sync::OnceLock::new();

/// Installs the host's nanosecond clock; profiling stays off without one.
pub fn set_clock(f: fn() -> u64) {
    let _ = CLOCK.set(f);
}

fn now() -> Option<u64> {
    CLOCK.get().map(|f| f())
}

#[derive(Default)]
struct Prof {
    /// Open scopes: (name, start, time spent in nested scopes).
    stack: Vec<(&'static str, u64, u64)>,
    /// Exclusive nanoseconds per name since the last [`take`].
    totals: Vec<(&'static str, u64)>,
}

thread_local! {
    static P: RefCell<Prof> = RefCell::default();
}

/// Times its lifetime under `name` (no-op without a clock).
pub(crate) struct Scope(bool);

pub(crate) fn scope(name: &'static str) -> Scope {
    let Some(t) = now() else { return Scope(false) };
    P.with_borrow_mut(|p| p.stack.push((name, t, 0)));
    Scope(true)
}

impl Drop for Scope {
    fn drop(&mut self) {
        if !self.0 {
            return;
        }
        let t = now().unwrap_or(0);
        P.with_borrow_mut(|p| {
            let Some((name, start, child)) = p.stack.pop() else { return };
            let all = t.saturating_sub(start);
            if let Some(parent) = p.stack.last_mut() {
                parent.2 += all;
            }
            add(&mut p.totals, name, all.saturating_sub(child));
        });
    }
}

fn add(totals: &mut Vec<(&'static str, u64)>, name: &'static str, ns: u64) {
    match totals.iter_mut().find(|(n, _)| *n == name) {
        Some(e) => e.1 += ns,
        None => totals.push((name, ns)),
    }
}

/// Exclusive ns per phase since the last call. [`EMULATOR`] is the step's
/// own time (emulation and trap dispatch).
pub fn take() -> Vec<(&'static str, u64)> {
    P.with_borrow_mut(|p| std::mem::take(&mut p.totals))
}

pub const EMULATOR: &str = "emulator";
