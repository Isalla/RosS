//! Helfer (HOST, Beispiel-Build): schreibt eine Ross-Testplatte — GPT mit
//! Root A/B + Scratch (§8/§13) — als Rohbild. Nutzen:
//! `cargo run -p rossblk --example mkgpt -- <bild-datei>`; boot-qemu.sh
//! haengt das Bild als zweite Platte an, damit der Kernel sein Ross-Layout
//! auf echtem BlockIO findet.

use rossblk::gpt::{self, PartSpec};
use rossblk::{plan, Guid};

const LBAS: usize = 32768; // 16 MiB

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("nutzung: mkgpt <bild-datei>");
        std::process::exit(2);
    }
    let mut bild = vec![0u8; LBAS * rossblk::LBA_BYTES];
    let teile = [
        PartSpec {
            type_guid: plan::T_ROOT_A,
            guid: Guid(*b"ROSS-part-A\0\0\0\0\0"),
            first_lba: 6,
            last_lba: 12293, // 6 MiB
            attrs: 0,
            name: "ross-root-a",
        },
        PartSpec {
            type_guid: plan::T_ROOT_B,
            guid: Guid(*b"ROSS-part-B\0\0\0\0\0"),
            first_lba: 12294,
            last_lba: 24581, // 6 MiB
            attrs: 0,
            name: "ross-root-b",
        },
        PartSpec {
            type_guid: plan::T_SCRATCH,
            guid: Guid(*b"ROSS-scr\0\0\0\0\0\0\0\0"),
            first_lba: 24582,
            last_lba: LBAS as u64 - 3, // bis last_usable
            attrs: 0,
            name: "ross-scratch",
        },
    ];
    gpt::build(&mut bild, &teile, Guid(*b"ROSS-test\0\0\0\0\0\0\0")).expect("baut");
    std::fs::write(&args[1], &bild).expect("schreibt");
    println!(
        "Ross-Testdisk: {} LBAs ({} MiB), Root A/B je 6 MiB, Scratch bis LBA {}",
        LBAS,
        LBAS * rossblk::LBA_BYTES / 1_048_576,
        LBAS as u64 - 3
    );
}
