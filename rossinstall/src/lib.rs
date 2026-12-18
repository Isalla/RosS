//! Ross Installer (M3-7, §10): das Ross-Layout auf einer leeren Scheibe.
//!
//! Der Ablauf ist absichtlich umgekehrt zum Bauchgefühl: **zuerst liegen
//! die Inhalte** (Systembild auf Root A, Depot auf der Depot-Partition),
//! **zuletzt erst die Partitionstabelle** — eine Scheibe, bei der der
//! Installer mitten abbricht, zeigt dann kein GPT, das nach Dateien
//! aussieht und Müll verspricht. Nach dem GPT-Schreiben folgt die
//! Nachprüfung über denselben Leseweg, den später der Boot nimmt
//! (`gpt::parse` → `plan::resolve` → Geometievergleich), und zum Schluss
//! der Boot-Zustand `aktiv A, gut A` — die bestaetigte Erstinstallation.
//!
//! Alles hier ist reine `no_std`-Logik auf dem `rossblk::BlockDevice`-
//! Trait: auf dem Host gegen eine RAM-Scheibe geprüft (tests/), im
//! Kernel gegen die echte NVMe-Platte (`mod install`, M3-7b).

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use rossblk::gpt::{self, PartSpec};
use rossblk::{plan, zustand::Bootzustand, BlockDevice, Guid, LBA_BYTES};

pub mod anmeldung;
pub mod fluss;
pub mod kdf;
pub mod nutzer;
pub mod scheibe;
pub mod sha256;

pub use scheibe::ScheibenFehler;

// --- Ross-Geometrie (§8/§13, identisch zu rossblk mkgpt und boot-qemu) ---
//
// Wurzeln je 6 MiB, Scratch 8 MiB, State 1 MiB, Depot 4 MiB; dahinter
// bleibt Puffer vor dem Sicherungs-GPT. Groessere Scheiben behalten die
// Tabelle — der Rest bleibt unpartitioniert und wartet.

/// Kleinste Scheibe, die das Standard-Layout fasst (26 MiB, LBA 512).
pub const ROSS_MINDEST_LBAS: u64 = 53_248;
pub const ROOT_A_ANFANG: u64 = 6;
pub const ROOT_A_ENDE: u64 = 12_293;
pub const ROOT_B_ANFANG: u64 = 12_294;
pub const ROOT_B_ENDE: u64 = 24_581;
pub const STATE_ANFANG: u64 = 24_582;
pub const STATE_ENDE: u64 = 26_629;
pub const SCRATCH_ANFANG: u64 = 26_630;
pub const SCRATCH_ENDE: u64 = 43_013;
pub const DEPOT_ANFANG: u64 = 43_014;
pub const DEPOT_ENDE: u64 = 51_205;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Fehler {
    /// Scheibe kleiner als das Standard-Layout.
    ScheibeZuKlein,
    /// Scheibe groesser als das Bild-Budget des GPT-Schreibers (64 MiB).
    ScheibeZuGross,
    /// Die Scheiben-GUID waere Null — GUIDs waehlt der Aufrufer, nie der Zufall.
    KeinGuid,
    /// Systembild passt nicht in die Root-Partition.
    BildZuGross,
    /// Systembildlaenge kein Vielfaches der LBA (oder leer).
    BildLaenge,
    /// Depot-Inhalt passt nicht in die Depot-Partition.
    DepotZuGross,
    /// Geraeteschreibwerk (Io, ReadOnly, Ruecklese …).
    Scheibe(ScheibenFehler),
    /// Nachpruefung: die frische Tabelle zeigt nicht das erwartete Ross-Layout.
    Nachpruefung(&'static str),
    /// Boot-Zustand konnte nicht gesetzt/gesichert werden.
    Zustand,
}

impl core::fmt::Display for Fehler {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Fehler::ScheibeZuKlein => f.write_str("scheibe kleiner als das ross-layout"),
            Fehler::ScheibeZuGross => f.write_str("scheibe ueber dem bild-budget (64 mib)"),
            Fehler::KeinGuid => f.write_str("scheiben-guid ist null"),
            Fehler::BildZuGross => f.write_str("systembild passt nicht in root a"),
            Fehler::BildLaenge => f.write_str("systembildlaenge kein lba-vielfaches"),
            Fehler::DepotZuGross => f.write_str("depot passt nicht in die depot-partition"),
            Fehler::Scheibe(s) => write!(f, "scheibe: {s:?}"),
            Fehler::Nachpruefung(s) => write!(f, "nachpruefung: {s}"),
            Fehler::Zustand => f.write_str("boot-zustand nicht gesetzt"),
        }
    }
}

/// Was eine gelungene Installation meldet — Zahlen, keine Adjektive.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Bericht {
    pub scheiben_lbas: u64,
    pub system_b: usize,
    pub depot_b: usize,
}

/// Die Ross-Partitionsteile in Tabellenreihenfolge — dieselbe Geometrie
/// wie `rossblk examples/mkgpt.rs` und `scripts/boot-qemu.sh`.
pub fn teile() -> Vec<PartSpec<'static>> {
    alloc::vec![
        PartSpec {
            type_guid: plan::T_ROOT_A,
            guid: Guid::ZERO, // wird in `teile_fuer` gesetzt
            first_lba: ROOT_A_ANFANG,
            last_lba: ROOT_A_ENDE,
            attrs: 0,
            name: "ROSS-root-a",
        },
        PartSpec {
            type_guid: plan::T_ROOT_B,
            guid: Guid::ZERO,
            first_lba: ROOT_B_ANFANG,
            last_lba: ROOT_B_ENDE,
            attrs: 0,
            name: "ROSS-root-b",
        },
        PartSpec {
            type_guid: plan::T_SCRATCH,
            guid: Guid::ZERO,
            first_lba: SCRATCH_ANFANG,
            last_lba: SCRATCH_ENDE,
            attrs: 0,
            name: "ROSS-scratch",
        },
        PartSpec {
            type_guid: plan::T_STATE,
            guid: Guid::ZERO,
            first_lba: STATE_ANFANG,
            last_lba: STATE_ENDE,
            attrs: 0,
            name: "ROSS-state",
        },
        PartSpec {
            type_guid: plan::T_DEPOT,
            guid: Guid::ZERO,
            first_lba: DEPOT_ANFANG,
            last_lba: DEPOT_ENDE,
            attrs: 0,
            name: "ROSS-depot",
        },
    ]
}

/// Deterministische Eindeutigkeits-GUID je Rolle: aus der Scheiben-GUID
/// gemischt (Goldener-Schnitt-Multiplikation), ohne Zufallsquelle und
/// trotzdem paarweise verschieden — nachpruefbar, woher eine GUID kam.
pub fn teil_guid(scheibe: &Guid, rolle: usize) -> Guid {
    let mut b = scheibe.0;
    let k = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(rolle as u64 + 1);
    for (i, slot) in b[..8].iter_mut().enumerate() {
        *slot ^= (k >> (8 * i)) as u8;
    }
    Guid(b)
}

fn teile_fuer(scheibe: &Guid) -> Vec<PartSpec<'static>> {
    let mut t = teile();
    for (i, p) in t.iter_mut().enumerate() {
        p.guid = teil_guid(scheibe, i);
    }
    t
}

/// Die Installation: Inhalte, dann Tabelle, dann Nachpruefung, dann
/// Boot-Zustand. Fehler benennen den Schritt; die Scheibe behaelt in
/// jedem Fall nur, was vollstaendig geschrieben und zurueckgelesen ist.
pub fn installiere(
    dev: &mut dyn BlockDevice,
    scheiben_guid: Guid,
    system: &[u8],
    depot: Option<&[u8]>,
) -> Result<Bericht, Fehler> {
    if dev.block_size() != LBA_BYTES {
        return Err(Fehler::Nachpruefung("blockgroesse nicht 512"));
    }
    let lbas = dev.block_count();
    if lbas < ROSS_MINDEST_LBAS {
        return Err(Fehler::ScheibeZuKlein);
    }
    if scheiben_guid.is_zero() {
        return Err(Fehler::KeinGuid);
    }
    let root_kapazitaet = (ROOT_A_ENDE - ROOT_A_ANFANG + 1) as usize * LBA_BYTES;
    if system.is_empty() || !system.len().is_multiple_of(LBA_BYTES) {
        return Err(Fehler::BildLaenge);
    }
    if system.len() > root_kapazitaet {
        return Err(Fehler::BildZuGross);
    }
    let depot_kapazitaet = (DEPOT_ENDE - DEPOT_ANFANG + 1) as usize * LBA_BYTES;
    if let Some(d) = depot {
        if d.len() > depot_kapazitaet {
            return Err(Fehler::DepotZuGross);
        }
    }

    // 1. Inhalte zuerst — ohne gueltige Tabelle ist eine halbe Scheibe
    //    eine leere Scheibe, keine luegende.
    scheibe::kopiere(dev, system, ROOT_A_ANFANG).map_err(Fehler::Scheibe)?;
    if let Some(d) = depot {
        if !d.is_empty() {
            scheibe::kopiere(dev, d, DEPOT_ANFANG).map_err(Fehler::Scheibe)?;
        }
    }

    // 2. Die Partitionstabelle.
    let parts = teile_fuer(&scheiben_guid);
    scheibe::gpt_schreibe(dev, &parts, scheiben_guid).map_err(Fehler::Scheibe)?;

    // 3. Nachpruefung ueber denselben Leseweg wie der Boot spaeter.
    let gept = gpt::parse(dev).map_err(|_| Fehler::Nachpruefung("gpt unlesbar"))?;
    let layout = plan::resolve(&gept).map_err(|_| Fehler::Nachpruefung("plan"))?;
    if (layout.root_a.first_lba, layout.root_a.last_lba) != (ROOT_A_ANFANG, ROOT_A_ENDE)
        || (layout.root_b.first_lba, layout.root_b.last_lba) != (ROOT_B_ANFANG, ROOT_B_ENDE)
        || (layout.scratch.first_lba, layout.scratch.last_lba) != (SCRATCH_ANFANG, SCRATCH_ENDE)
    {
        return Err(Fehler::Nachpruefung("geometrie"));
    }
    if layout.state.is_none() || layout.depot.is_none() {
        return Err(Fehler::Nachpruefung("state/depot fehlen"));
    }

    // 4. Boot-Zustand: Slot A bootet, A ist Rettungsstand, nichts haengt an.
    Bootzustand::anfang()
        .schreibe(dev, STATE_ANFANG)
        .map_err(|_| Fehler::Zustand)?;

    Ok(Bericht {
        scheiben_lbas: lbas,
        system_b: system.len(),
        depot_b: depot.map_or(0, <[u8]>::len),
    })
}
