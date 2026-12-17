//! Das Slot-Feld auf der Scratch-Partition (§7/§8).
//!
//! vollem zRAM-Budget ( [`crate::pool`] ) wandern Seiten hierher. Die
//! Regeln folgen dem Spec-Wortlaut: „bei jedem Boot geleert" — [`Scratch::
//! mount`] formatiert deshalb bedingungslos neu und übernimmt vom alten
//! Kopf nur die Generation (Zähler, was war, nicht was drin stand).
//!
//! layout ab `base_lba`:
//! ```text
//! 8 LBAs     Kopf:   "ROSSZS01" | version u32 | slots u32 | generation u64 | crc32
//! n*16 Byte  Tabelle: je Slot crc32 | used_len u32 | flags u32 | reserviert u32
//! n*8 LBAs   Daten:  je Slot eine Seite (4 KiB), Kompression null-aufgefüllt
//! ```
//!
//! Commit-Punkt eines Slots ist sein Tabellen-Eintrag: erst die Daten,
//! dann der Eintrag mit CRC. Ein Abbruch dazwischen hinterlässt einen
//! freien Slot — nie eine halbe Seite. Gelesene Frames werden IMMER gegen
//! ihre CRC geprüft, ehe auch nur ein Byte davon vertraut wird
//! (Signature-zuerst wie überall bei Ross).

use crate::lz77;
use alloc::vec;
use alloc::vec::Vec;
use rossblk::{crc32, BlockDevice, BlockError, LBA_BYTES};

/// Seitengröße des Auslagerungspfad — 4 KiB wie die Seiten des Pools.
pub const PAGE_BYTES: usize = 4096;
const PAGE_LBAS: u64 = (PAGE_BYTES / LBA_BYTES) as u64;
const HEADER_LBAS: u64 = 8;
const ENTRY_BYTES: usize = 16;
const MAGIC: &[u8; 8] = b"ROSSZS01";
const VERSION: u32 = 1;
const FLAG_EMPTY: u32 = 0;
const FLAG_RAW: u32 = 1;
const FLAG_COMP: u32 = 2;

/// Obergrenze — hält die Tabellen-Puffer klein (64 KiB Slots ≈ 256 MiB
/// Datenraum). Die Scratch-Partition (§8) ist für mehr da.
pub const MAX_SLOTS: u32 = 65_536;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ScratchError {
    /// Feld (Kopf + Tabelle + Daten) passt nicht auf das Gerät.
    TooBig,
    /// Parameter unbrauchbar (0 Slots, über `MAX_SLOTS`, Basis überm Ende).
    OutOfRange,
    /// Slot-Nummer außerhalb des Feldes.
    BadSlot,
    /// Gerät nimmt Schreibzugriff nicht ab — Scratch braucht ein
    /// beschreibbares Gerät (die Read-only-Root §8 kann nie Scratch sein).
    ReadOnly,
    /// Gerät meldet Hardware-/Medienfehler.
    Io,
    /// CRC stimmt nicht — Frame ist fremd, veraltet oder beschädigt.
    Corrupt,
}

/// Was in einem Slot liegt.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum SlotState {
    /// Frei.
    Free,
    /// Ganze Seite, unkomprimiert.
    Raw,
    /// Komprimierter Frame (`used_len < PAGE_BYTES`).
    Compressed,
}

#[derive(Copy, Clone, Debug)]
struct Entry {
    crc: u32,
    used_len: u32,
    flags: u32,
}

/// Zahlen fuer Berichte.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct ScratchStats {
    pub generation: u64,
    pub slots: u32,
    pub used: u32,
    pub raw: u32,
    pub compressed: u32,
    pub stored_bytes: usize,
}

fn io(e: BlockError) -> ScratchError {
    match e {
        BlockError::ReadOnly => ScratchError::ReadOnly,
        BlockError::OutOfRange => ScratchError::OutOfRange,
        _ => ScratchError::Io,
    }
}

/// Beschreibbares Slot-Feld auf einem Blockgéraet.
pub struct Scratch<D: BlockDevice> {
    dev: D,
    base_lba: u64,
    table_lba: u64,
    data_lba: u64,
    entries: Vec<Entry>,
    generation: u64,
}

impl<D: BlockDevice> Scratch<D> {
    /// Groesse des Feldes in LBAs.
    pub fn area_lbas(num_slots: u32) -> u64 {
        HEADER_LBAS
            + (num_slots as u64 * ENTRY_BYTES as u64).div_ceil(LBA_BYTES as u64)
            + num_slots as u64 * PAGE_LBAS
    }

    /// Oeffnet das Feld — und leert es. §7 will keinen Wiederfund, sondern
    /// einen frischen Anfang: alter Kopf wird nur nach strenger Pruefung
    /// gelesen (CRC!), sein Zaehler erbt sich um +1, alles andere wird
    /// neu geschrieben.
    pub fn mount(dev: D, base_lba: u64, num_slots: u32) -> Result<Self, ScratchError> {
        if num_slots == 0 || num_slots > MAX_SLOTS {
            return Err(ScratchError::OutOfRange);
        }
        let ende = base_lba
            .checked_add(Self::area_lbas(num_slots))
            .ok_or(ScratchError::TooBig)?;
        if ende > dev.block_count() {
            return Err(ScratchError::TooBig);
        }
        let generation = match Self::read_header(&dev, base_lba) {
            Some(alt) => alt.wrapping_add(1),
            None => 1,
        };
        let table_lba = base_lba + HEADER_LBAS;
        let data_lba =
            table_lba + (num_slots as u64 * ENTRY_BYTES as u64).div_ceil(LBA_BYTES as u64);
        let mut s = Scratch {
            dev,
            base_lba,
            table_lba,
            data_lba,
            entries: vec![
                Entry {
                    crc: 0,
                    used_len: 0,
                    flags: FLAG_EMPTY
                };
                num_slots as usize
            ],
            generation,
        };
        s.write_header()?;
        s.zero_table()?;
        Ok(s)
    }

    /// Generation dieses Boot-Vorgangs (1 = erstes Mounten).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn stats(&self) -> ScratchStats {
        let mut st = ScratchStats {
            generation: self.generation,
            slots: self.entries.len() as u32,
            used: 0,
            raw: 0,
            compressed: 0,
            stored_bytes: 0,
        };
        for e in &self.entries {
            match e.flags {
                FLAG_EMPTY => {}
                FLAG_RAW => {
                    st.used += 1;
                    st.raw += 1;
                    st.stored_bytes += e.used_len as usize;
                }
                _ => {
                    st.used += 1;
                    st.compressed += 1;
                    st.stored_bytes += e.used_len as usize;
                }
            }
        }
        st
    }

    /// Zustand eines Slots aus der Tabelle (traegt die Wahrheit seit diesem
    /// Mount — der Datentraeger bleibt Mitgift des Vorgaengers bis zum
    /// Ueberschreiben).
    pub fn state(&self, slot: usize) -> Result<SlotState, ScratchError> {
        let e = self.entries.get(slot).ok_or(ScratchError::BadSlot)?;
        Ok(match e.flags {
            FLAG_EMPTY => SlotState::Free,
            FLAG_RAW => SlotState::Raw,
            _ => SlotState::Compressed,
        })
    }

    /// Seite in einen Slot schreiben (überschreibt freien wie belegten).
    /// Reihenfolge: Daten, dann Eintrag — der Eintrag ist der Commit.
    pub fn write_page(
        &mut self,
        slot: usize,
        page: &[u8; PAGE_BYTES],
    ) -> Result<SlotState, ScratchError> {
        if slot >= self.entries.len() {
            return Err(ScratchError::BadSlot);
        }
        let first = self.data_lba + slot as u64 * PAGE_LBAS;
        let mut comp = vec![0u8; PAGE_BYTES];
        let (used_len, flags) = match lz77::encode(page, &mut comp) {
            Some(n) if n < PAGE_BYTES => (n, FLAG_COMP),
            _ => (PAGE_BYTES, FLAG_RAW),
        };
        if flags == FLAG_RAW {
            self.dev.write_blocks(first, page).map_err(io)?;
        } else {
            comp[used_len..].fill(0); // null-aufgefuelleter Rahmen
            self.dev.write_blocks(first, &comp).map_err(io)?;
        }
        let pruef = if flags == FLAG_RAW {
            crc32(page)
        } else {
            crc32(&comp[..used_len])
        };
        self.entries[slot] = Entry {
            crc: pruef,
            used_len: used_len as u32,
            flags,
        };
        self.write_entry(slot)?; // Commit-Punkt zuletzt
        Ok(if flags == FLAG_RAW {
            SlotState::Raw
        } else {
            SlotState::Compressed
        })
    }

    /// Slot lesen; `None` = frei. Prueft die CRC, ehe ein Byte vertraut
    /// wird, und beim Entpacken zusaetzlich die exakte Seitengroesse.
    pub fn read_page(
        &self,
        slot: usize,
        out: &mut [u8; PAGE_BYTES],
    ) -> Result<Option<SlotState>, ScratchError> {
        let e = *self.entries.get(slot).ok_or(ScratchError::BadSlot)?;
        if e.flags == FLAG_EMPTY {
            return Ok(None);
        }
        if e.used_len == 0 || e.used_len > PAGE_BYTES as u32 {
            return Err(ScratchError::Corrupt);
        }
        if e.flags == FLAG_RAW && e.used_len != PAGE_BYTES as u32 {
            return Err(ScratchError::Corrupt);
        }
        let first = self.data_lba + slot as u64 * PAGE_LBAS;
        if e.flags == FLAG_RAW {
            self.dev.read_blocks(first, out).map_err(io)?;
            if crc32(out) != e.crc {
                return Err(ScratchError::Corrupt);
            }
            return Ok(Some(SlotState::Raw));
        }
        // Komprimiert: nur die gebrauchten LBAs lesen, Grenze aus der
        // Tabelle — nie aus dem Frame selbst.
        let lbas = (e.used_len as usize).div_ceil(LBA_BYTES);
        let mut rahmen = vec![0u8; lbas * LBA_BYTES];
        self.dev.read_blocks(first, &mut rahmen).map_err(io)?;
        let payload = &rahmen[..e.used_len as usize];
        if crc32(payload) != e.crc {
            return Err(ScratchError::Corrupt);
        }
        let mut entpackt = [0u8; PAGE_BYTES];
        if lz77::decode(payload, &mut entpackt).map_err(|_| ScratchError::Corrupt)? != PAGE_BYTES {
            return Err(ScratchError::Corrupt);
        }
        *out = entpackt;
        Ok(Some(SlotState::Compressed))
    }

    /// Slot freigeben (Eintrag nullen — Daten bleiben bis zur Wiedergeburt).
    pub fn free(&mut self, slot: usize) -> Result<bool, ScratchError> {
        if slot >= self.entries.len() {
            return Err(ScratchError::BadSlot);
        }
        let belegt = self.entries[slot].flags != FLAG_EMPTY;
        self.entries[slot] = Entry {
            crc: 0,
            used_len: 0,
            flags: FLAG_EMPTY,
        };
        self.write_entry(slot)?;
        Ok(belegt)
    }

    /// Datenraum wirklich loeschen (Rescue/Fahrt durchs shutdown — §7
    /// „geleert" heist hier auch physisch; das Regel-Mount loescht nur die
    /// Tabelle, weil kein Leser mehr auf alte Frames zeigt).
    pub fn secure_wipe(&mut self) -> Result<(), ScratchError> {
        let null = vec![0u8; PAGE_BYTES];
        for s in 0..self.entries.len() as u64 {
            self.dev
                .write_blocks(self.data_lba + s * PAGE_LBAS, &null)
                .map_err(io)?;
        }
        Ok(())
    }

    /// Das Geraet zurueckgeben (Rescue, Umbau, Tests).
    pub fn into_device(self) -> D {
        self.dev
    }

    /// Blick aufs Geraet — reine Lesehilfe fuer Diagnose und Tests.
    pub fn device(&self) -> &D {
        &self.dev
    }

    /// Geraet direkt — umgeht jede Regel dieses Moduls; nur fuer Tests
    /// und Rescue-Werkzeuge.
    pub fn device_mut(&mut self) -> &mut D {
        &mut self.dev
    }

    fn write_header(&mut self) -> Result<(), ScratchError> {
        let mut kopf = vec![0u8; (HEADER_LBAS * LBA_BYTES as u64) as usize];
        kopf[0..8].copy_from_slice(MAGIC);
        kopf[8..12].copy_from_slice(&VERSION.to_le_bytes());
        kopf[12..16].copy_from_slice(&(self.entries.len() as u32).to_le_bytes());
        kopf[16..24].copy_from_slice(&self.generation.to_le_bytes());
        let crc = crc32(&kopf[0..24]);
        kopf[24..28].copy_from_slice(&crc.to_le_bytes());
        self.dev.write_blocks(self.base_lba, &kopf).map_err(io)
    }

    fn read_header(dev: &D, base_lba: u64) -> Option<u64> {
        let mut h = [0u8; LBA_BYTES];
        dev.read_blocks(base_lba, &mut h).ok()?;
        if &h[0..8] != MAGIC {
            return None;
        }
        if u32::from_le_bytes(h[8..12].try_into().ok()?) != VERSION {
            return None;
        }
        let crc = u32::from_le_bytes(h[24..28].try_into().ok()?);
        if crc32(&h[0..24]) != crc {
            return None;
        }
        Some(u64::from_le_bytes(h[16..24].try_into().ok()?))
    }

    fn zero_table(&mut self) -> Result<(), ScratchError> {
        let null = vec![0u8; LBA_BYTES];
        let lbas = (self.entries.len() as u64 * ENTRY_BYTES as u64).div_ceil(LBA_BYTES as u64);
        for k in 0..lbas {
            self.dev
                .write_blocks(self.table_lba + k, &null)
                .map_err(io)?;
        }
        Ok(())
    }

    fn write_entry(&mut self, slot: usize) -> Result<(), ScratchError> {
        let e = self.entries[slot];
        let sektor = (slot * ENTRY_BYTES) / LBA_BYTES;
        let off = (slot * ENTRY_BYTES) % LBA_BYTES;
        let mut sec = [0u8; LBA_BYTES];
        self.dev
            .read_blocks(self.table_lba + sektor as u64, &mut sec)
            .map_err(io)?;
        sec[off..off + 4].copy_from_slice(&e.crc.to_le_bytes());
        sec[off + 4..off + 8].copy_from_slice(&e.used_len.to_le_bytes());
        sec[off + 8..off + 12].copy_from_slice(&e.flags.to_le_bytes());
        self.dev
            .write_blocks(self.table_lba + sektor as u64, &sec)
            .map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beschreibbares RAM-Geraet — der Gegenentwurf zum ImageDisk:
    /// hier darf geschrieben werden, weil Scratch kein Read-only-Ziel ist.
    struct RamDisk {
        daten: Vec<u8>,
    }

    impl RamDisk {
        fn neu(mb: usize) -> Self {
            RamDisk {
                daten: vec![0u8; mb * 1024 * 1024],
            }
        }
    }

    impl BlockDevice for RamDisk {
        fn block_size(&self) -> usize {
            LBA_BYTES
        }
        fn block_count(&self) -> u64 {
            (self.daten.len() / LBA_BYTES) as u64
        }
        fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
            if out.is_empty() || !out.len().is_multiple_of(LBA_BYTES) {
                return Err(BlockError::BadLength);
            }
            let n = out.len() / LBA_BYTES;
            let a = first_lba as usize * LBA_BYTES;
            let ende = a.checked_add(out.len()).ok_or(BlockError::OutOfRange)?;
            if first_lba + n as u64 > self.block_count() || ende > self.daten.len() {
                return Err(BlockError::OutOfRange);
            }
            out.copy_from_slice(&self.daten[a..ende]);
            Ok(())
        }
        fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
            let n = data.len() / LBA_BYTES;
            let a = first_lba as usize * LBA_BYTES;
            let ende = a.checked_add(data.len()).ok_or(BlockError::OutOfRange)?;
            if data.is_empty()
                || !data.len().is_multiple_of(LBA_BYTES)
                || first_lba + n as u64 > self.block_count()
                || ende > self.daten.len()
            {
                return Err(BlockError::OutOfRange);
            }
            self.daten[a..ende].copy_from_slice(data);
            Ok(())
        }
    }

    const SLOTS: u32 = 64;

    fn text_seite(muster: &[u8]) -> [u8; PAGE_BYTES] {
        let mut seite = [0u8; PAGE_BYTES];
        for (i, b) in seite.iter_mut().enumerate() {
            *b = muster[i % muster.len()];
        }
        seite
    }

    fn zufalls_seite(saat: u64) -> [u8; PAGE_BYTES] {
        let mut seite = [0u8; PAGE_BYTES];
        let mut x = saat;
        for b in seite.iter_mut() {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (x >> 33) as u8;
        }
        seite
    }

    #[test]
    fn mount_und_ablegen_und_wiederkommen() {
        let feld = Scratch::mount(RamDisk::neu(2), 0, SLOTS).expect("mount");
        assert_eq!(feld.generation(), 1);
        let mut feld = feld;
        let seite = text_seite(b"ROSS");
        assert_eq!(
            feld.write_page(3, &seite).expect("schreibt"),
            SlotState::Compressed
        );
        assert_eq!(feld.state(3), Ok(SlotState::Compressed));
        let mut raus = [0u8; PAGE_BYTES];
        assert_eq!(
            feld.read_page(3, &mut raus).expect("liest"),
            Some(SlotState::Compressed)
        );
        assert_eq!(raus, seite);
        assert_eq!(feld.read_page(4, &mut raus).expect("frei"), None);
        let st = feld.stats();
        assert_eq!((st.used, st.compressed, st.raw), (1, 1, 0));
        assert!(st.stored_bytes < PAGE_BYTES, "Rahmen muss kleiner bleiben");
        assert!(feld.free(3).expect("gibt frei"));
        assert_eq!(feld.state(3), Ok(SlotState::Free));
    }

    #[test]
    fn unverstaerkliche_seite_bleibt_roh() {
        let mut feld = Scratch::mount(RamDisk::neu(2), 0, SLOTS).expect("mount");
        let seite = zufalls_seite(31337);
        assert_eq!(
            feld.write_page(9, &seite).expect("schreibt"),
            SlotState::Raw
        );
        assert_eq!(feld.stats().raw, 1);
        let mut raus = [0u8; PAGE_BYTES];
        assert_eq!(
            feld.read_page(9, &mut raus).expect("liest"),
            Some(SlotState::Raw)
        );
        assert_eq!(raus, seite);
    }

    #[test]
    fn boot_lease_leert() {
        let mut feld = Scratch::mount(RamDisk::neu(2), 0, SLOTS).expect("mount");
        feld.write_page(5, &text_seite(b"ROSS")).expect("schreibt");
        assert_eq!(feld.generation(), 1);
        let geraet = feld.into_device();
        let feld2 = Scratch::mount(geraet, 0, SLOTS).expect("remount");
        assert_eq!(feld2.generation(), 2, "Zaehler erbt sich");
        let mut raus = [0u8; PAGE_BYTES];
        assert_eq!(
            feld2.read_page(5, &mut raus).expect("liest"),
            None,
            "§7: bei jedem Boot geleert"
        );
        assert_eq!(feld2.stats().used, 0);
    }

    #[test]
    fn geaenderte_daten_scheitern_an_der_crc() {
        let mut feld = Scratch::mount(RamDisk::neu(2), 0, SLOTS).expect("mount");
        let seite = text_seite(b"ROSS");
        feld.write_page(2, &seite).expect("schreibt");
        // Payload byte auf dem Geraet drehen — die Tabelle weiss nichts davon.
        feld.write_page(3, &text_seite(b"XX"))
            .expect("zweite Seite");
        let daten_zwei = feld.data_lba + 2 * PAGE_LBAS;
        let mut sec = [0u8; LBA_BYTES];
        feld.device()
            .read_blocks(daten_zwei, &mut sec)
            .expect("sektor");
        sec[7] ^= 0xFF;
        feld.device_mut()
            .write_blocks(daten_zwei, &sec)
            .expect("zurueckgeschrieben");
        let mut raus = [0u8; PAGE_BYTES];
        assert_eq!(feld.read_page(2, &mut raus), Err(ScratchError::Corrupt));
        // Der Nachbar-Slot bleibt unberuehrt — CRC prueft je Slot.
        assert!(feld.read_page(3, &mut raus).expect("nachbar ok").is_some());
    }

    #[test]
    fn commit_punkt_sitzt_hinter_den_daten() {
        let feld = Scratch::mount(RamDisk::neu(2), 0, SLOTS).expect("mount");
        // Nach successfullem Write muss der Eintrag AUF DEM GERAET stehen —
        // sonst waere der Commit nur ein RAM-Zustand.
        let mut mit = feld;
        mit.write_page(1, &text_seite(b"ROSS")).expect("schreibt");
        let eintrag_lba = mit.table_lba;
        let mut sec = [0u8; LBA_BYTES];
        mit.device()
            .read_blocks(eintrag_lba, &mut sec)
            .expect("tabellen-sektor");
        let off = ENTRY_BYTES; // slot 1
        assert_eq!(
            u32::from_le_bytes(sec[off + 8..off + 12].try_into().unwrap()),
            FLAG_COMP
        );
        assert!(
            u32::from_le_bytes(sec[off..off + 4].try_into().unwrap()) != 0,
            "crc gesetzt"
        );
    }

    #[test]
    fn grenzen_und_muellkopf() {
        // Unbrauchbare Parameter.
        assert_eq!(
            Scratch::mount(RamDisk::neu(2), 0, 0).err(),
            Some(ScratchError::OutOfRange)
        );
        assert_eq!(
            Scratch::mount(RamDisk::neu(2), 0, MAX_SLOTS + 1).err(),
            Some(ScratchError::OutOfRange)
        );
        // Feld paet nicht aufs Geraet.
        assert_eq!(
            Scratch::mount(RamDisk::neu(1), 2048, SLOTS).err(),
            Some(ScratchError::TooBig)
        );
        // Muell an der Kopfposition: mount laesst sich nicht irritieren,
        // Generation beginnt bei 1.
        let mut ger = RamDisk::neu(2);
        ger.daten[0..8].copy_from_slice(b"ROSSZS01"); // Magic ohne CRC — wertlos
        let feld = Scratch::mount(ger, 0, SLOTS).expect("mount trotz muell");
        assert_eq!(feld.generation(), 1);
        // Slot-Grenzen.
        let mut feld = Scratch::mount(RamDisk::neu(2), 0, 4).expect("kleines feld");
        assert_eq!(
            feld.write_page(4, &[0u8; PAGE_BYTES]).err(),
            Some(ScratchError::BadSlot)
        );
        assert_eq!(feld.free(4).err(), Some(ScratchError::BadSlot));
        let mut raus = [0u8; PAGE_BYTES];
        assert_eq!(
            feld.read_page(4, &mut raus).err(),
            Some(ScratchError::BadSlot)
        );
    }

    #[test]
    fn read_only_geraet_ist_kein_scratch() {
        use rossblk::ImageDisk;
        let bild = vec![0u8; 2 * 1024 * 1024];
        let dev = ImageDisk::new(&bild).expect("bild");
        assert_eq!(
            Scratch::mount(dev, 0, SLOTS).err(),
            Some(ScratchError::ReadOnly)
        );
    }

    #[test]
    fn sicherer_wisch_erreicht_jedes_byte() {
        let mut feld = Scratch::mount(RamDisk::neu(2), 0, SLOTS).expect("mount");
        feld.write_page(0, &zufalls_seite(9))
            .expect("roh gespeichert");
        feld.secure_wipe().expect("wisch");
        let mut probe = [0u8; PAGE_BYTES];
        feld.device()
            .read_blocks(feld.data_lba, &mut probe)
            .expect("lese");
        assert!(probe.iter().all(|&b| b == 0), "Slot 0 muss nullen sein");
    }
}
