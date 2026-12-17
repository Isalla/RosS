//! Helfer (HOST, Beispiel-Build): schreibt Testplatten im Rohbild.
//!
//! ```text
//! mkgpt <datei>            Ross-Platte: GPT + Root A/B + Scratch (§8/§13)
//!                          + State + Depot (M2-13, §8-Update-Bahn)
//! mkgpt <datei> --fremd    Fremd-Platte: ESP + MS basic data (NTFS-Magic)
//!                          + Recovery + Linux-Daten (ext-Magic)
//! mkgpt <datei> --btrfs B  Ross-Platte, deren Root-A-Partition das
//!                          Btrfs-Bild B traegt (M2-11: scripts/mkbtrfs.py)
//! mkgpt <datei> --depot D  Depot-Partition mit Inhalt D (M2-13:
//!                          scripts/mkupdate.py — Kopf + signiertes Paket)
//! ```
//!
//! boot-qemu.sh haengt beide als virtio-Platten an: der Kernel muss sein
//! Ross-Layout finden UND die fremde Platte korrekt benennen — ohne ihre
//! Dateisysteme zu interpretieren (nur Superblock-Magics, §22-Haltung).

use rossblk::gpt::{self, PartSpec};
use rossblk::{plan, probe, Guid, LBA_BYTES};

const ROSS_LBAS: usize = 53248; // 26 MiB
const FREMD_LBAS: usize = 16384; // 8 MiB

// Ross-Geometrie (LBAs, M2-13): Wurzeln je 6 MiB, Scratch 8 MiB, State
// 1 MiB, Depot 4 MiB — dahinter bleibt Puffer vor dem Backup-GPT.
const ROOT_A_ANFANG: usize = 6;
const ROOT_A_ENDE: usize = 12293;
const STATE_ANFANG: u64 = 24582;
const STATE_ENDE: u64 = 26629;
const SCRATCH_ANFANG: u64 = 26630;
const SCRATCH_ENDE: u64 = 43013;
const DEPOT_ANFANG: usize = 43014;
const DEPOT_ENDE: usize = 51205;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut fremd = false;
    let mut btrfs: Option<String> = None;
    let mut depot: Option<String> = None;
    let mut ziel: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--fremd" => fremd = true,
            "--btrfs" | "--depot" => {
                let schalter = args[i].clone();
                i += 1;
                let Some(weg) = args.get(i) else {
                    eprintln!("nutzung: {schalter} braucht eine Bild-Datei");
                    std::process::exit(2);
                };
                if schalter == "--btrfs" {
                    btrfs = Some(weg.clone());
                } else {
                    depot = Some(weg.clone());
                }
            }
            other if ziel.is_none() && !other.starts_with("--") => ziel = Some(other.to_string()),
            other => {
                eprintln!(
                    "nutzung: mkgpt <bild-datei> [--fremd] [--btrfs <bild>] [--depot <paket>] (fand {other})"
                );
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let Some(pfad) = ziel else {
        eprintln!("nutzung: mkgpt <bild-datei> [--fremd] [--btrfs <bild>] [--depot <paket>]");
        std::process::exit(2);
    };
    let (bild, hinweis) = if fremd {
        baue_fremd()
    } else {
        baue_ross(btrfs.as_deref(), depot.as_deref())
    };
    std::fs::write(&pfad, &bild).expect("schreibt");
    println!(
        "{}: {} LBAs ({} MiB) — {hinweis}",
        if fremd {
            "Fremd-Testplatte"
        } else {
            "Ross-Testdisk"
        },
        bild.len() / LBA_BYTES,
        bild.len() / 1_048_576,
    );
}

fn baue_ross(btrfs: Option<&str>, depot: Option<&str>) -> (Vec<u8>, String) {
    let mut bild = vec![0u8; ROSS_LBAS * LBA_BYTES];
    let teile = [
        PartSpec {
            type_guid: plan::T_ROOT_A,
            guid: Guid(*b"ROSS-part-A\0\0\0\0\0"),
            first_lba: ROOT_A_ANFANG as u64,
            last_lba: ROOT_A_ENDE as u64, // 6 MiB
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
            first_lba: SCRATCH_ANFANG,
            last_lba: SCRATCH_ENDE, // 8 MiB
            attrs: 0,
            name: "ross-scratch",
        },
        PartSpec {
            type_guid: plan::T_STATE,
            guid: Guid(*b"ROSS-state\0\0\0\0\0\0"),
            first_lba: STATE_ANFANG,
            last_lba: STATE_ENDE, // 1 MiB
            attrs: 0,
            name: "ross-state",
        },
        PartSpec {
            type_guid: plan::T_DEPOT,
            guid: Guid(*b"ROSS-depot\0\0\0\0\0\0"),
            first_lba: DEPOT_ANFANG as u64,
            last_lba: DEPOT_ENDE as u64, // 4 MiB
            attrs: 0,
            name: "ross-depot",
        },
    ];
    gpt::build(&mut bild, &teile, Guid(*b"ROSS-test\0\0\0\0\0\0\0")).expect("baut");
    let mut hinweis = String::from("Root A/B je 6 MiB, Scratch 8 MiB, State 1 MiB, Depot 4 MiB");
    if let Some(weg) = btrfs {
        // Bild in Root A einbetten — die Partition ist sein Volumen-Anfang
        // (M2-11: der Kernel mountet Slot-Partitionen direkt als Btrfs).
        let ein = std::fs::read(weg).expect("btrfs-bild lesbar");
        let kapazitaet = (ROOT_A_ENDE - ROOT_A_ANFANG + 1) * LBA_BYTES;
        assert!(
            ein.len() <= kapazitaet,
            "Btrfs-Bild {} B passt nicht in Root A ({kapazitaet} B)",
            ein.len()
        );
        let anfang = ROOT_A_ANFANG * LBA_BYTES;
        bild[anfang..anfang + ein.len()].copy_from_slice(&ein);
        hinweis.push_str(&format!(" — Root A traegt Btrfs ({} B)", ein.len()));
    }
    if let Some(weg) = depot {
        // Depot-Inhalt (M2-13): Kopf + signiertes Paket ab Partitionsanfang.
        let ein = std::fs::read(weg).expect("depot-bild lesbar");
        let kapazitaet = (DEPOT_ENDE - DEPOT_ANFANG + 1) * LBA_BYTES;
        assert!(
            ein.len() <= kapazitaet,
            "Depot {} B passt nicht in die Depot-Partition ({kapazitaet} B)",
            ein.len()
        );
        let anfang = DEPOT_ANFANG * LBA_BYTES;
        bild[anfang..anfang + ein.len()].copy_from_slice(&ein);
        hinweis.push_str(&format!(" — Depot gefuellt ({} B)", ein.len()));
    }
    (bild, hinweis)
}

fn baue_fremd() -> (Vec<u8>, String) {
    let mut bild = vec![0u8; FREMD_LBAS * LBA_BYTES];
    let teile = [
        PartSpec {
            type_guid: probe::T_ESP,
            guid: Guid(*b"ROSS-fremd-1\0\0\0\0"),
            first_lba: 6,
            last_lba: 1029,
            attrs: 0,
            name: "EFI System",
        },
        PartSpec {
            type_guid: probe::T_MS_BASIC,
            guid: Guid(*b"ROSS-fremd-2\0\0\0\0"),
            first_lba: 1030,
            last_lba: 6187,
            attrs: 0,
            name: "Windows",
        },
        PartSpec {
            type_guid: probe::T_MS_RECOVERY,
            guid: Guid(*b"ROSS-fremd-3\0\0\0\0"),
            first_lba: 6188,
            last_lba: 7211,
            attrs: 0,
            name: "WinRE",
        },
        PartSpec {
            type_guid: probe::T_LINFS,
            guid: Guid(*b"ROSS-fremd-4\0\0\0\0"),
            first_lba: 7212,
            last_lba: FREMD_LBAS as u64 - 3,
            attrs: 0,
            name: "penguin",
        },
    ];
    gpt::build(&mut bild, &teile, Guid(*b"ROSS-fremd\0\0\0\0\0\0")).expect("baut");

    // Nur Magics legen — keine einzige fremde Struktur wird je interpretiert.
    let esp = sektor(&mut bild, 6);
    esp[510] = 0x55;
    esp[511] = 0xAA;
    esp[82..90].copy_from_slice(b"FAT32   "); // FAT32-System-ID gehprt bei 82
    let win = sektor(&mut bild, 1030);
    win[3..11].copy_from_slice(b"NTFS    ");
    win[510] = 0x55;
    win[511] = 0xAA;
    let linux_sb = sektor(&mut bild, 7212 + 2);
    linux_sb[0..4].copy_from_slice(&4096u32.to_le_bytes()); // Inodes
    linux_sb[24..28].copy_from_slice(&0u32.to_le_bytes()); // Blockgroesse 1024
    linux_sb[56..58].copy_from_slice(&0xEF53u16.to_le_bytes()); // Pruefwort
    (
        bild,
        "ESP(FAT) + Windows(NTFS) + WinRE + Linux(ext) — nur Magics".to_string(),
    )
}

fn sektor(bild: &mut [u8], lba: usize) -> &mut [u8] {
    &mut bild[lba * LBA_BYTES..(lba + 1) * LBA_BYTES]
}
