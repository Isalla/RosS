//! Ross NVMe-Hostkern (§7): Admin- und IO-Pfad zu einem NVMe-Controller —
//! reine `no_std`-Logik auf einer einzigen Naht ([`Geraet`]), damit der ganze
//! Pfad host-getestet ist (gegen einen Mock-Controller) BEVOR echtes Silizium
//! angeredet wird.
//!
//! Bewusste Grenzen (Kern-M2, später erweiterbar — jede Abweichung wirft
//! einen benannten [`Fehler`], niemals Stillschweigen):
//!
//! - **Synchroner Verkehr.** Genau ein Kommando fliegt je Queue; der Treiber
//!   schickt und wartet. Breitere Queues sind M3-Sache, die Ringe tragen den
//!   Wechsel schon jetzt mit (Phasen-Bits, Kopf-/Fusszeiger).
//! - **Nur der NVM-Befehlssatz** (CAP.CSS Bit 0), nur PRP (kein SGL), nur
//!   physische Seiten ueber die Naht, nur 4-KiB-Seiten (CAP.MPSMIN muss 0 sein).
//! - **Nur Datenformate ohne Metadaten und ohne Schutzmodus** (MS = 0,
//!   DPS = 0) mit LBADS 9 oder 12 (512 B / 4 KiB). Alles andere heisst
//!   `FormatAbgewiesen` — Ross benutzt keine Platte, deren Format es nicht
//!   sicher versteht.
//! - **Harte Grenzen ueberall:** Queue-Tiefen gegen CAP.MQES, Transfergroessen
//!   gegen MDTS und PRP-Vermoegen, LBA-Bereiche gegen NSZE, Poll-Schleifen
//!   gegen ein Schritt-Budget (niemals Endlosschleife an einer toten
//!   Scheibe), Adressen und Laengen nur mit `checked`-Arithmetik.
//!
//! Die Naht [`Geraet`] ist absichtlich klein (Register 32 Bit,
//! Pufferversand, Seitenanforderung): im Kernel legt sie PCI/MMIO und der
//! Identitaetsspeicher aus; im Test antwortet ein Skript-Controller.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod kommando;
pub mod prp;
pub mod regs;
pub mod treiber;

pub use treiber::{Geraet, Konfig, Treiber};

/// Warum etwas abgewiesen wurde — benannt, damit der Kernel ansagen statt
/// raten kann.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fehler {
    /// Eine Poll-Schleife lief aus ihrem Schritt-Budget (Controller reagiert
    /// nicht / RDY bleibt aus). Feld: wo gewartet wurde.
    Zeitueberschreitung(&'static str),
    /// CSTS.CFS: der Controller erklaert sich selbst fuer zerstoert.
    ControllerVersagt,
    /// Eine Completed-Statusmeldung meldet Fehler (SCT/SC aus dem
    /// Statusfeld uebernommen).
    Status { sct: u8, sc: u8, dnr: bool },
    /// Eine Completed meldet eine CID, die nie gesendet wurde.
    CidFremd(u16),
    /// CAP.CSS Bit 0 (NVM-Befehlssatz) fehlt.
    KeinNvmCss,
    /// CAP.MQES erlaubt keine brauchbare Queue.
    QueueZuGross,
    /// CAP.MPSMIN > 0: keine 4-KiB-Seiten moeglich.
    SeiteNichtVierKiB,
    /// Die Naht hat keine Seite mehr herausgegeben.
    SeiteVoll,
    /// PRP-Aufbau gescheitert (Ausrichtung, Leere, Listenueberlauf).
    Prp(prp::PrpFehler),
    /// Identify-Daten widersprechen dem erlaubten Profil.
    FormatAbgewiesen { lbads: u8, ms: u16, dps: u8 },
    /// Identify-Daten sind muellig (Groessen, geforderte SQES/CQES …).
    IdentSchema,
    /// NSZE oder NCAP null — eine leere Scheibe ist kein Ziel.
    KapazitaetNull,
    /// `checked`-Arithmetik lief ueber.
    Ueberlauf,
    /// Der Transfer ueberschreitet MDTS oder PRP-Vermoegen.
    TransferZuGross { blocks: u64, max: u64 },
    /// LBA-Bereich laeuft ueber NSZE hinaus.
    LbaGrenze,
    /// Die IO-Queues sind noch nicht erzeugt.
    IoNichtInitialisiert,
    /// Die Identify-Namensliste ist leer.
    KeinNamespace,
    /// Queue-ID/Adresse beim Anlegen abgelehnt (auch vom Mock getestet).
    QueueAdresse,
}

impl core::fmt::Display for Fehler {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Fehler::Zeitueberschreitung(wo) => write!(f, "Zeit ueberschritten: {wo}"),
            Fehler::ControllerVersagt => f.write_str("CFS: Controller zerstoert"),
            Fehler::Status { sct, sc, dnr } => {
                write!(
                    f,
                    "Status SCT={sct} SC={sc}{}",
                    if *dnr { " DNR" } else { "" }
                )
            }
            Fehler::CidFremd(cid) => write!(f, "fremde CID {cid}"),
            Fehler::KeinNvmCss => f.write_str("kein NVM-Befehlssatz"),
            Fehler::QueueZuGross => f.write_str("MQES zu klein"),
            Fehler::SeiteNichtVierKiB => f.write_str("MPSMIN != 0"),
            Fehler::SeiteVoll => f.write_str("kein Seitenvorrat"),
            Fehler::Prp(p) => write!(f, "PRP: {p:?}"),
            Fehler::FormatAbgewiesen { lbads, ms, dps } => {
                write!(f, "Format abgewiesen (LBADS={lbads} MS={ms} DPS={dps})")
            }
            Fehler::IdentSchema => f.write_str("Identify-Widerspruch"),
            Fehler::KapazitaetNull => f.write_str("NSZE/NCAP null"),
            Fehler::Ueberlauf => f.write_str("Arithmetik-ueberlauf"),
            Fehler::TransferZuGross { blocks, max } => {
                write!(f, "Transfer {blocks} > Maximum {max}")
            }
            Fehler::LbaGrenze => f.write_str("LBA ueber NSZE"),
            Fehler::IoNichtInitialisiert => f.write_str("IO-Queues fehlen"),
            Fehler::KeinNamespace => f.write_str("keine Namespaces"),
            Fehler::QueueAdresse => f.write_str("Queue-Adresse abgelehnt"),
        }
    }
}

/// Maximale Poll-Schritte pro warten (tote Scheibe darf keinen Haengesystem-
/// Lauf erzeugen; im Mock schliesst jede Anfrage synchron ab).
pub(crate) const MAX_POLL_SCHRITTE: u32 = 1_000_000;
