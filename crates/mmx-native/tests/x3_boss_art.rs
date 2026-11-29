//! Real-ROM frontend selection: X3 art when supplied, X1 otherwise.
use std::process::Command;

#[test]
fn optional_x3_rom_selects_both_boss_sets_in_four_player_gameplay() {
    let (Some(rom), Some(x3)) = (std::env::var_os("MMX_ROM"), std::env::var_os("MMX_TEST_X3_ROM")) else {
        return eprintln!("set MMX_ROM and MMX_TEST_X3_ROM for the four-player X3 test");
    };
    for alternate in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mmxrs"));
        command.arg("--rom").arg(&rom).args([
            "--headless", "--frames", "1800", "--demo-bots", "--players", "4",
            "--p3-character", "sigma", "--p4-character", "vile", "--widescreen", "21:9",
            "--wide-gameplay", "--dynamic-lighting", "--charge-effects",
        ]);
        if alternate { command.arg("--x3-rom").arg(&x3); }
        let out = command.output().unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{log}");
        let source = if alternate { "X3" } else { "X1" };
        assert!(log.contains(&format!("Vile sprites: {source} ROM")), "{log}");
        assert!(log.contains(&format!("Sigma sprites: {source} ROM")), "{log}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("frames 1800 wram_sha256"), "{log}");
    }
}
