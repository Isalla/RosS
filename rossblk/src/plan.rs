//! Ross-Partitionierungsplan (§8/§13): welche Typ-GUID welche Rolle ist.
//!
//! Das Systembild sitzt auf zwei Root-Partitionen (Slot A und Slot B) —
//! Voraussetzung der signierten A/B-Updates mit Rettungsstand (§8) — und
//! jede Ross-Platte traegt genau eine Scratch-Partition (§13:
//! verschluesselter, fluechtiger Speicherplatz unterhalb von zRAM). Der
//! Parser (`crate::gpt`) prueft die Tabelle; dieses Modul prueft die
//! *Bedeutung*: exakt eine Root A, exakt eine Root B, genau ein Scratch.
//! Fehlend oder doppelt ist ein Fehler, keine Variante — ein System, das
//! "vielleicht zwei aktive Wurzeln" zulaesst, hat keinen Rettungsstand.

use crate::gpt::{Gpt, Part};
use rosslib::{Bootset, Slot};

/// Typ-GUID der Root-Partition Slot A (Ross-Ansicht, §8).
pub const T_ROOT_A: crate::Guid = crate::Guid(*b"ROSS-root-A\0\0\0\0\0");

/// Typ-GUID der Root-Partition Slot B.
pub const T_ROOT_B: crate::Guid = crate::Guid(*b"ROSS-root-B\0\0\0\0\0");

/// Typ-GUID der Scratch-Partition (§13 Speicherschonung).
pub const T_SCRATCH: crate::Guid = crate::Guid(*b"ROSS-scratch\0\0\0\0");

/// Auf einer Ross-Platte existiert genau dieses Trio — hier in seiner
/// einzigen erlaubten Zahl.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Layout {
    pub root_a: Part,
    pub root_b: Part,
    pub scratch: Part,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum PlanError {
    MissingRootA,
    MissingRootB,
    MissingScratch,
    /// Eine Rollen-GUID kam mehrfach vor — zwei aktive Wurzeln sind kein
    /// Update-Ziel, sondern eine kaputte Platte.
    Duplicate(&'static str),
}

/// Name der Ross-Rolle einer Typ-GUID — fuer Berichte (Boot-Protokoll,
/// Explorer). Fremdtypen kennen hier `None`; dafuer existiert
/// `crate::probe::beschreibung`.
pub fn rollen_name(typ: crate::Guid) -> Option<&'static str> {
    if typ == T_ROOT_A {
        Some("Ross Root A")
    } else if typ == T_ROOT_B {
        Some("Ross Root B")
    } else if typ == T_SCRATCH {
        Some("Ross Scratch")
    } else {
        None
    }
}

/// Liest der geprueften Tabelle die Ross-Rollen ab.
pub fn resolve(gpt: &Gpt) -> Result<Layout, PlanError> {
    Ok(Layout {
        root_a: genau_eine(
            gpt,
            T_ROOT_A,
            "root-a",
            PlanError::MissingRootA,
            PlanError::Duplicate("root-a"),
        )?,
        root_b: genau_eine(
            gpt,
            T_ROOT_B,
            "root-b",
            PlanError::MissingRootB,
            PlanError::Duplicate("root-b"),
        )?,
        scratch: genau_eine(
            gpt,
            T_SCRATCH,
            "scratch",
            PlanError::MissingScratch,
            PlanError::Duplicate("scratch"),
        )?,
    })
}

fn genau_eine(
    gpt: &Gpt,
    typ: crate::Guid,
    _was: &str,
    fehlt: PlanError,
    doppelt: PlanError,
) -> Result<Part, PlanError> {
    let mut treffer = gpt.parts_of(typ);
    let erste = treffer.next().ok_or(fehlt)?;
    if treffer.next().is_some() {
        return Err(doppelt);
    }
    Ok(*erste)
}

impl Layout {
    /// Root-Partition eines Slots.
    pub fn root_fuer(&self, slot: Slot) -> &Part {
        match slot {
            Slot::A => &self.root_a,
            Slot::B => &self.root_b,
        }
    }

    /// Die Partition, von der dieses Geraet bootet (aktiver Slot, §8).
    pub fn system_fuer(&self, bootset: &Bootset) -> &Part {
        self.root_fuer(bootset.active)
    }

    /// Das Ziel des naechsten Hintergrund-Updates: der inaktive Slot (§8).
    pub fn update_ziel(&self, bootset: &Bootset) -> &Part {
        self.root_fuer(bootset.inactive())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpt::{self, PartSpec};
    use crate::{Guid, ImageDisk};

    fn scheibe() -> [u8; 22 * crate::LBA_BYTES] {
        let mut disk = [0u8; 22 * crate::LBA_BYTES];
        let teile = [
            PartSpec {
                type_guid: T_ROOT_A,
                guid: Guid(*b"ROSS-part-A\0\0\0\0\0"),
                first_lba: 6,
                last_lba: 9,
                attrs: 0,
                name: "ross-root-a",
            },
            PartSpec {
                type_guid: T_ROOT_B,
                guid: Guid(*b"ROSS-part-B\0\0\0\0\0"),
                first_lba: 10,
                last_lba: 13,
                attrs: 0,
                name: "ross-root-b",
            },
            PartSpec {
                type_guid: T_SCRATCH,
                guid: Guid(*b"ROSS-scr\0\0\0\0\0\0\0\0"),
                first_lba: 14,
                last_lba: 19,
                attrs: 0,
                name: "ross-scratch",
            },
        ];
        gpt::build(&mut disk, &teile, Guid(*b"ROSS-test\0\0\0\0\0\0\0")).expect("baut");
        disk
    }

    fn layout_von(disk: &[u8]) -> Layout {
        let dev = ImageDisk::new(disk).expect("bild");
        let t = gpt::parse(&dev).expect("parst");
        resolve(&t).expect("plan")
    }

    #[test]
    fn trio_wird_erkannt() {
        let l = layout_von(&scheibe());
        assert_eq!(
            (l.root_a.first_lba, l.root_b.first_lba, l.scratch.first_lba),
            (6, 10, 14)
        );
        assert_eq!(l.root_a.name.as_str(), "ross-root-a");
    }

    #[test]
    fn slot_zuordnung_folgt_dem_bootset() {
        let l = layout_von(&scheibe());
        let aktiv_a = Bootset {
            active: Slot::A,
            good: Slot::A,
        };
        assert_eq!(l.system_fuer(&aktiv_a).first_lba, 6);
        assert_eq!(l.update_ziel(&aktiv_a).first_lba, 10);
        let aktiv_b = Bootset {
            active: Slot::B,
            good: Slot::A,
        };
        assert_eq!(l.system_fuer(&aktiv_b).first_lba, 10);
        assert_eq!(l.update_ziel(&aktiv_b).first_lba, 6);
    }

    #[test]
    fn fehlendes_stueck_ist_fehler_nicht_variante() {
        let mut disk = [0u8; 22 * crate::LBA_BYTES];
        // Nur ein Root, kein Scratch:
        let teile = [PartSpec {
            type_guid: T_ROOT_A,
            guid: Guid(*b"ROSS-part-A\0\0\0\0\0"),
            first_lba: 6,
            last_lba: 9,
            attrs: 0,
            name: "a",
        }];
        gpt::build(&mut disk, &teile, Guid::ZERO).expect("baut");
        assert_eq!(
            resolve(&gpt::parse(&ImageDisk::new(&disk).expect("b")).expect("parst")).unwrap_err(),
            PlanError::MissingRootB
        );
        // Beide Roots, kein Scratch:
        let teile = [
            PartSpec {
                type_guid: T_ROOT_A,
                guid: Guid(*b"ROSS-part-A\0\0\0\0\0"),
                first_lba: 6,
                last_lba: 9,
                attrs: 0,
                name: "a",
            },
            PartSpec {
                type_guid: T_ROOT_B,
                guid: Guid(*b"ROSS-part-B\0\0\0\0\0"),
                first_lba: 10,
                last_lba: 13,
                attrs: 0,
                name: "b",
            },
        ];
        gpt::build(&mut disk, &teile, Guid::ZERO).expect("baut");
        assert_eq!(
            resolve(&gpt::parse(&ImageDisk::new(&disk).expect("b")).expect("parst")).unwrap_err(),
            PlanError::MissingScratch
        );
    }

    #[test]
    fn doppelte_root_wird_abgelehnt() {
        let mut disk = [0u8; 22 * crate::LBA_BYTES];
        let teile = [
            PartSpec {
                type_guid: T_ROOT_A,
                guid: Guid(*b"ROSS-part-A\0\0\0\0\0"),
                first_lba: 6,
                last_lba: 9,
                attrs: 0,
                name: "a1",
            },
            PartSpec {
                type_guid: T_ROOT_A,
                guid: Guid(*b"ROSS-part-A2\0\0\0\0"),
                first_lba: 10,
                last_lba: 12,
                attrs: 0,
                name: "a2",
            },
            PartSpec {
                type_guid: T_ROOT_B,
                guid: Guid(*b"ROSS-part-B\0\0\0\0\0"),
                first_lba: 13,
                last_lba: 14,
                attrs: 0,
                name: "b",
            },
            PartSpec {
                type_guid: T_SCRATCH,
                guid: Guid(*b"ROSS-scr\0\0\0\0\0\0\0\0"),
                first_lba: 15,
                last_lba: 19,
                attrs: 0,
                name: "s",
            },
        ];
        gpt::build(&mut disk, &teile, Guid::ZERO).expect("baut");
        assert_eq!(
            resolve(&gpt::parse(&ImageDisk::new(&disk).expect("b")).expect("parst")).unwrap_err(),
            PlanError::Duplicate("root-a")
        );
    }
}
