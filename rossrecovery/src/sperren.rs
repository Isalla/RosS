//! Die Modulsperrliste (§9): welche Module der Rescue-Build deaktiviert hat.
//!
//! Ein einziges LBA auf der State-Partition, eine LBA hinter dem Kontentop
//! (`SPERR_LBA_ABSTAND`). Das Format folgt dem Kontentop-Muster — Magie,
//! Fassung, Reservat, CRC ueber den Datensatz, Null-Reservat dahinter —
//! damit ein halber Schreibvorgang oder Datenmuell als solcher zurueckkommt
//! und nicht als „nichts gesperrt".
//!
//! Ein gesperrtes Modul laedt der Boot nicht mehr, gleich gueltig, wo es
//! herkommt (Systembild oder Depot). Das ist der §9-Schalter „defektes
//! Modul/Treiber deaktivieren" — er wirkt, ohne das Systembild anzufassen.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use rossblk::{BlockDevice, BlockError, LBA_BYTES};

/// Abstand vom State-Anfang: LBA 0 traegt den Boot-Zustand, LBA 1 das
/// Kontentop (`rossinstall`), LBA 2 diese Liste.
pub const SPERR_LBA_ABSTAND: u64 = 2;

/// Hoechstzahl gesperrter Module — durch die eine LBA begrenzt, nicht
/// durch Geschmack.
pub const MAX_SPERREN: usize = 8;

/// Groesste moegliche Modullnge (Manifest-Namen bleiben deutlich darunter).
pub const NAME_B: usize = 40;

const MAGIE: [u8; 4] = *b"SPER";
const FASSUNG: u8 = 1;
const REKORD_B: usize = 1 + NAME_B;
const DATENSATZ_B: usize = 8 + MAX_SPERREN * REKORD_B + 4;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum SperrFehler {
    /// Name leer, zu lang oder Zeichen ausserhalb `a-z 0-9 . _ -`.
    NameUngueltig,
    /// Nach `MAX_SPERREN` Eintraegen ist die Liste voll.
    ListeVoll,
    /// Magie/Fassung/CRC/Reservat passen nicht — Datenmuell oder halber
    /// Schreibvorgang.
    Datensatz,
    /// Das Geraet konnte die LBA nicht lesen oder schreiben.
    Io,
}

impl From<BlockError> for SperrFehler {
    fn from(_: BlockError) -> Self {
        SperrFehler::Io
    }
}

/// Die Liste der gesperrten Modulnamen, sortiert nach Eingabereihefolge.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Sperren {
    namen: Vec<String>,
}

impl Sperren {
    pub fn leer() -> Sperren {
        Sperren::default()
    }

    pub fn anzahl(&self) -> usize {
        self.namen.len()
    }

    pub fn namen(&self) -> &[String] {
        &self.namen
    }

    pub fn ist_gesperrt(&self, name: &str) -> bool {
        self.namen.iter().any(|n| n == name)
    }

    /// Modul sperren — idempotent: wer doppelt sperrt, sperrt nicht zweimal.
    pub fn sperren(&mut self, name: &str) -> Result<(), SperrFehler> {
        zeichen_pruefen(name)?;
        if self.ist_gesperrt(name) {
            return Ok(());
        }
        if self.namen.len() >= MAX_SPERREN {
            return Err(SperrFehler::ListeVoll);
        }
        self.namen.push(name.to_string());
        Ok(())
    }

    /// Entsperrung; `false` heisst: das Modul war gar nicht gesperrt.
    pub fn entsperren(&mut self, name: &str) -> bool {
        let vorher = self.namen.len();
        self.namen.retain(|n| n != name);
        self.namen.len() != vorher
    }

    /// Serialisierung in die volle LBA — damit das Null-Reservat hinter
    /// dem CRC mitgeprueft werden kann.
    pub fn in_bytes(&self) -> [u8; LBA_BYTES] {
        let mut b = [0u8; LBA_BYTES];
        b[..4].copy_from_slice(&MAGIE);
        b[4] = FASSUNG;
        b[5] = self.namen.len() as u8;
        // b[6], b[7]: Reservat, bleibt Null.
        for (i, name) in self.namen.iter().enumerate() {
            let a = 8 + i * REKORD_B;
            b[a] = name.len() as u8;
            b[a + 1..a + 1 + name.len()].copy_from_slice(name.as_bytes());
        }
        let crc = rossblk::crc32(&b[..8 + MAX_SPERREN * REKORD_B]);
        b[8 + MAX_SPERREN * REKORD_B..DATENSATZ_B].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// Streng lesen: Null ist „keine Liste" (`Ok(None)`), alles andere als
    /// Muell wird ein Fehler — niemals stillschweigend „nichts gesperrt".
    pub fn aus_bytes(b: &[u8]) -> Result<Option<Sperren>, SperrFehler> {
        if b.len() != LBA_BYTES {
            return Err(SperrFehler::Datensatz);
        }
        if b.iter().all(|x| *x == 0) {
            return Ok(None);
        }
        if b[..4] != MAGIE || b[4] != FASSUNG {
            return Err(SperrFehler::Datensatz);
        }
        let anzahl = b[5] as usize;
        if anzahl > MAX_SPERREN || b[6] != 0 || b[7] != 0 {
            return Err(SperrFehler::Datensatz);
        }
        let crc_feld = 8 + MAX_SPERREN * REKORD_B;
        let crc = u32::from_le_bytes(
            b[crc_feld..crc_feld + 4]
                .try_into()
                .map_err(|_| SperrFehler::Datensatz)?,
        );
        if rossblk::crc32(&b[..crc_feld]) != crc {
            return Err(SperrFehler::Datensatz);
        }
        if b[DATENSATZ_B..].iter().any(|x| *x != 0) {
            return Err(SperrFehler::Datensatz);
        }
        let mut liste = Sperren::leer();
        for i in 0..anzahl {
            let a = 8 + i * REKORD_B;
            let l = b[a] as usize;
            if l == 0 || l > NAME_B {
                return Err(SperrFehler::Datensatz);
            }
            let name =
                core::str::from_utf8(&b[a + 1..a + 1 + l]).map_err(|_| SperrFehler::Datensatz)?;
            zeichen_pruefen(name)?;
            if b[a + 1 + l..a + REKORD_B].iter().any(|x| *x != 0) {
                return Err(SperrFehler::Datensatz);
            }
            // Doppelte Namen waeren Raterei, welche Zeile meint.
            if liste.ist_gesperrt(name) {
                return Err(SperrFehler::Datensatz);
            }
            liste.namen.push(String::from(name));
        }
        Ok(Some(liste))
    }

    /// Von der State-LBA lesen; Null ist „keine Liste".
    pub fn lies(dev: &dyn BlockDevice, lba: u64) -> Result<Option<Sperren>, SperrFehler> {
        if dev.block_size() != LBA_BYTES {
            return Err(SperrFehler::Datensatz);
        }
        let mut puffer = [0u8; LBA_BYTES];
        dev.read_blocks(lba, &mut puffer)
            .map_err(|_| SperrFehler::Io)?;
        Self::aus_bytes(&puffer)
    }

    /// Schreiben und durch Ruecklesung bestaetigen — wie beim Kontentop
    /// gilt ein Satz erst, wenn die Bytes zurueckkommen.
    pub fn schreibe(&self, dev: &mut dyn BlockDevice, lba: u64) -> Result<(), SperrFehler> {
        let satz = self.in_bytes();
        dev.write_blocks(lba, &satz).map_err(|_| SperrFehler::Io)?;
        let mut zurueck = [0u8; LBA_BYTES];
        dev.read_blocks(lba, &mut zurueck)
            .map_err(|_| SperrFehler::Io)?;
        if zurueck != satz {
            return Err(SperrFehler::Io);
        }
        Ok(())
    }
}

/// Manifest-Namen sind klein; der Rescue-Schalter laesst zusaetzlich Punkt,
/// Unterstrich und Bindestrich zu — mehr nicht, damit ein kaputter Name
/// kaputt bleibt.
fn zeichen_pruefen(name: &str) -> Result<(), SperrFehler> {
    if name.is_empty() || name.len() > NAME_B {
        return Err(SperrFehler::NameUngueltig);
    }
    if !name
        .bytes()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'))
    {
        return Err(SperrFehler::NameUngueltig);
    }
    Ok(())
}
