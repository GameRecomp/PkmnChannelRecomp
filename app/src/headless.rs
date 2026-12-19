// SPDX-License-Identifier: MIT
//! A run without a window, for trials: so many seconds of the console's time, as fast as it goes.

use rc_hw::Console;
use rc_runtime::{Machine, CLOCK};
use std::time::Instant;

pub fn run(machine: &mut Machine<Console>, seconds: f64) -> Result<(), String> {
    let began = Instant::now();
    let mut left = (seconds * CLOCK as f64) as u64;
    while left > 0 {
        let part = left.min(CLOCK / 10);
        if let Err(fault) = machine.run(part) {
            report(machine, began);
            return Err(format!("{fault}{}", registers(machine)));
        }
        left -= part;
    }
    report(machine, began);
    Ok(())
}

fn report(machine: &mut Machine<Console>, began: Instant) {
    let guest = machine.now() as f64 / CLOCK as f64;
    let host = began.elapsed().as_secs_f64();
    let pc = machine.cpu().pc;
    let console = machine.devices();
    let c = console.gx.counts;
    eprintln!("{guest:.2} s of the console in {host:.2} s, now at {pc:#010x}");
    eprintln!(
        "{} fields, {} pictures shown, {} copied, {} draws with {} vertices",
        console.fields(),
        c.shown,
        c.copied,
        c.draws,
        c.vertices
    );
    eprintln!("graphics commands: {}", console.gx.state());
    eprintln!("on the screen: {:?}", console.picture());
}

/// The state, and who called whom, as far as the stack says.
fn registers(machine: &mut Machine<Console>) -> String {
    use std::fmt::Write;
    let cpu = machine.cpu();
    let mut out = format!(
        "\npc {:08x} lr {:08x} ctr {:08x} msr {:08x}",
        cpu.pc, cpu.lr, cpu.ctr, cpu.msr
    );
    for (i, r) in cpu.gpr.iter().enumerate() {
        let gap = if i % 8 == 0 { '\n' } else { ' ' };
        let _ = write!(out, "{gap}{r:08x}");
    }
    let mut frame = cpu.gpr[1];
    out.push_str("\ncalled from");
    for _ in 0..12 {
        frame = machine.ram().word(rc_runtime::physical(frame));
        if frame < 0x8000_0000 {
            break;
        }
        let _ = write!(
            out,
            " {:08x}",
            machine.ram().word(rc_runtime::physical(frame + 4))
        );
    }
    out
}
