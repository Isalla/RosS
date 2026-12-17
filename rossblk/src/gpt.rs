//! Starker GPT-Leser/Schreiber (§8/§13: A/B-Slots brauchen eine ehrliche
//! Partitionstabelle).
//!
//! Der Parser akzeptiert nur Tabellen, die er Byte fuer Byte nachpruefen
//! kann: schuetzende MBR, Header-CRC, Eintragsbereichs-CRC,
//! Innenkonsistenz (eigene/alternative LBA, nutzbare Grenzen,
//! Sicherungsbereich) und je Eintrag GUID-Regeln, Ueberlappungsfreiheit,
//! sauberer UTF-16-Name. Ross verlangt zusaetzlich die ueblichen Werte
//! (`alternate_lba` = letzte LBA, `last_usable` direkt vor dem
//! Sicherungseintragsbereich) — Abweichung heisst Ablehnung, nie Raten.
//! Der Parser hat keinen variablen Speicher: MAX_PARTITIONS ist der Deckel,
//! alles liegt in festen Feldern.

use crate::{
    crc32, le16, le32, le64, put_le16, put_le32, put_le64, BlockDevice, BlockError, Crc32, Guid,
    LBA_BYTES,
};

/// Obergrenze fuer Eintraege (fester Speicher — kein Raten bei fremden
/// Tabellen). Der Plan braucht drei; 32 ist grosszuegiger Puffer.
pub const MAX_PARTITIONS: usize = 32;

/// Groesse eines Partitionseintrags (UEFI-Vorgabe; Ross laesst nichts anderes zu).
pub const ENTRY_BYTES: usize = 128;

/// Zahl der Sektoren, die `n` Eintraege belegen.
fn eintrags_sektoren(n: usize) -> usize {
    (n * ENTRY_BYTES).div_ceil(LBA_BYTES)
}

/// Name eines Eintrags: bis 36 UTF-16-Einheiten, fertig dekodiert als UTF-8.
/// Längstensfall: 35 BMP-Einheiten à 3 Byte = 105 (astrale Paare brauchen
/// 2 Einheiten fuer 4 Byte — kommen mit weniger Platz aus).
#[derive(Copy, Clone)]
pub struct Name {
    buf: [u8; 105],
    len: usize,
}

impl Name {
    const LEER: Name = Name {
        buf: [0u8; 105],
        len: 0,
    };

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    fn push(&mut self, cp: u32) -> Result<(), GptError> {
        let c = char::from_u32(cp).ok_or(GptError::BadName)?;
        let mut tmp = [0u8; 4];
        let s = c.encode_utf8(&mut tmp);
        let n = s.len();
        if self.len + n > self.buf.len() {
            return Err(GptError::BadName);
        }
        self.buf[self.len..self.len + n].copy_from_slice(&tmp[..n]);
        self.len += n;
        Ok(())
    }
}

impl core::fmt::Debug for Name {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

/// Ein gepruefter Partitionseintrag.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Part {
    pub type_guid: Guid,
    pub guid: Guid,
    pub first_lba: u64,
    pub last_lba: u64,
    pub attrs: u64,
    pub name: Name,
}

const PART_LEER: Part = Part {
    type_guid: Guid::ZERO,
    guid: Guid::ZERO,
    first_lba: 0,
    last_lba: 0,
    attrs: 0,
    name: Name::LEER,
};

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum GptError {
    /// Zu wenige LBAs fuer irgendeine gueltige Tabelle.
    SmallDisk,
    /// Fehlende schuetzende MBR (55AA / 0xEE-Deckel) — Ross bootet nie von
    /// einer Platte ohne sie.
    NoProtectiveMbr,
    /// Signatur, Revision oder header_size passen nicht.
    NotGpt,
    /// Header-CRC stimmt nicht.
    HeaderCrc,
    /// Header-Felder widersprechen sich (eigene/alternative LBA, nutzbare
    /// Grenzen, Sicherungsplatz).
    HeaderFields,
    /// Eintragsbereichs-CRC stimmt nicht.
    EntriesCrc,
    /// Mehr Eintraege als MAX_PARTITIONS.
    TooManyEntries,
    /// entry_size != 128.
    EntrySize,
    /// Eintrag rueckwaerts oder außerhalb des nutzbaren Bereichs.
    OutsideUsable,
    /// Zwei Eintraege beanspruchen dieselbe LBA.
    Overlap,
    /// Typ-GUID null bei gefuelltem Eintrag, fehlende Eindeutigkeits-GUID
    /// oder Doppel-GUID.
    BadGuid,
    /// Name nicht terminiert, Muell hinter der NUL, oder hartes UTF-16
    /// (Einzel-Surrogat).
    BadName,
    /// Geraet meldet Fehler / unerwartete Blockgroesse.
    Io(BlockError),
}

const SIG: &[u8; 8] = b"EFI PART";

/// Die gepruefte Primaertabelle. Rein kopierte Daten — kein Lehen aufs Geraet.
#[derive(Clone, Debug)]
pub struct Gpt {
    pub disk_guid: Guid,
    pub first_usable: u64,
    pub last_usable: u64,
    parts: [Part; MAX_PARTITIONS],
    anzahl: usize,
}

impl Gpt {
    pub fn parts(&self) -> &[Part] {
        &self.parts[..self.anzahl]
    }

    pub fn parts_of(&self, typ: Guid) -> impl Iterator<Item = &Part> {
        self.parts().iter().filter(move |p| p.type_guid == typ)
    }
}

/// Prueft und liest die Primaertabelle von `disk`.
pub fn parse(disk: &dyn BlockDevice) -> Result<Gpt, GptError> {
    if disk.block_size() != LBA_BYTES {
        return Err(GptError::Io(BlockError::BadLength));
    }
    let count = disk.block_count();
    if count < 4 {
        return Err(GptError::SmallDisk);
    }

    // --- schuetzende MBR (LBA 0) ---
    let mut sektor = [0u8; LBA_BYTES];
    disk.read_blocks(0, &mut sektor).map_err(GptError::Io)?;
    if sektor[510] != 0x55 || sektor[511] != 0xAA {
        return Err(GptError::NoProtectiveMbr);
    }
    let mbr_eintrag = &sektor[446..462];
    if mbr_eintrag[4] != 0xEE || le32(mbr_eintrag, 8) != 1 {
        return Err(GptError::NoProtectiveMbr);
    }
    let deckel = (count - 1).min(u32::MAX as u64) as u32;
    if le32(mbr_eintrag, 12) != deckel {
        return Err(GptError::NoProtectiveMbr);
    }

    // --- Header (LBA 1) ---
    disk.read_blocks(1, &mut sektor).map_err(GptError::Io)?;
    if &sektor[0..8] != SIG || le32(&sektor, 8) != 0x0001_0000 {
        return Err(GptError::NotGpt);
    }
    let hdr_groesse = le32(&sektor, 12) as usize;
    if !(92..=LBA_BYTES).contains(&hdr_groesse) {
        return Err(GptError::NotGpt);
    }
    if le32(&sektor, 20) != 0 {
        return Err(GptError::HeaderFields); // reserviertes Feld muss null sein
    }
    let header_crc = le32(&sektor, 16);
    let mut pruef = [0u8; LBA_BYTES];
    pruef[..hdr_groesse].copy_from_slice(&sektor[..hdr_groesse]);
    pruef[16..20].fill(0);
    if crc32(&pruef[..hdr_groesse]) != header_crc {
        return Err(GptError::HeaderCrc);
    }

    let meine_lba = le64(&sektor, 24);
    let alt_lba = le64(&sektor, 32);
    let first_usable = le64(&sektor, 40);
    let last_usable = le64(&sektor, 48);
    let disk_guid = {
        let mut g = [0u8; 16];
        g.copy_from_slice(&sektor[56..72]);
        Guid(g)
    };
    let eintrag_lba = le64(&sektor, 72);
    let n = le32(&sektor, 80) as usize;
    let eintrag_groesse = le32(&sektor, 84) as usize;
    let eintrags_crc = le32(&sektor, 88);

    if n > MAX_PARTITIONS {
        return Err(GptError::TooManyEntries);
    }
    if eintrag_groesse != ENTRY_BYTES {
        return Err(GptError::EntrySize);
    }
    if meine_lba != 1 || alt_lba != count - 1 {
        return Err(GptError::HeaderFields);
    }
    let bereich = eintrags_sektoren(n) as u64;
    // Primaerbereich: nach Header, vor first_usable; Sicherungsbereich:
    // direkt vor alt_lba; last_usable schliesst daran an.
    if eintrag_lba < 2 {
        return Err(GptError::HeaderFields);
    }
    let primaer_ende = eintrag_lba
        .checked_add(bereich)
        .ok_or(GptError::HeaderFields)?;
    if primaer_ende > first_usable || first_usable > last_usable {
        return Err(GptError::HeaderFields);
    }
    let sicherung_start = alt_lba.checked_sub(bereich).ok_or(GptError::HeaderFields)?;
    if sicherung_start < primaer_ende || last_usable.checked_add(1) != Some(sicherung_start) {
        return Err(GptError::HeaderFields);
    }

    // --- Eintragsbereich: erst die CRC, dann die Inhalte ---
    // Reihenfolge mit Absicht: bevor ein einziges Eintragsfeld Vertrauen
    // bekommt, muss der Bereich als Ganzes geprueft sein — dieselbe
    // Signatur-zuerst-Haltung wie bei `rossmod::update::stage`.
    let bereich_bytes = eintrags_sektoren(n) * LBA_BYTES;
    if eintrag_lba + bereich > count {
        return Err(GptError::HeaderFields);
    }
    let mut bereich_puffer = [0u8; MAX_PARTITIONS * ENTRY_BYTES];
    let puffer = &mut bereich_puffer[..bereich_bytes];
    {
        let mut crc = Crc32::new();
        for i in 0..bereich as usize {
            let lba = eintrag_lba + i as u64;
            disk.read_blocks(lba, &mut sektor).map_err(GptError::Io)?;
            puffer[i * LBA_BYTES..(i + 1) * LBA_BYTES].copy_from_slice(&sektor);
            crc.feed(&sektor);
        }
        if crc.sum() != eintrags_crc {
            return Err(GptError::EntriesCrc);
        }
    }

    let mut teile = [PART_LEER; MAX_PARTITIONS];
    let mut anzahl = 0usize;
    for idx in 0..n {
        let e = &puffer[idx * ENTRY_BYTES..(idx + 1) * ENTRY_BYTES];
        if e.iter().all(|&b| b == 0) {
            continue; // ungenutzter Slot
        }
        let mut typ = [0u8; 16];
        typ.copy_from_slice(&e[0..16]);
        let typ = Guid(typ);
        if typ.is_zero() {
            return Err(GptError::BadGuid); // Typ null, aber Rest gefuellt
        }
        let mut uid = [0u8; 16];
        uid.copy_from_slice(&e[16..32]);
        let uid = Guid(uid);
        if uid.is_zero() {
            return Err(GptError::BadGuid);
        }
        for p in teile[..anzahl].iter() {
            if p.guid == uid {
                return Err(GptError::BadGuid); // Doppel-GUID
            }
        }
        let first = le64(e, 32);
        let last = le64(e, 40);
        if first > last || first < first_usable || last > last_usable {
            return Err(GptError::OutsideUsable);
        }
        for p in teile[..anzahl].iter() {
            if first <= p.last_lba && p.first_lba <= last {
                return Err(GptError::Overlap);
            }
        }
        teile[anzahl] = Part {
            type_guid: typ,
            guid: uid,
            first_lba: first,
            last_lba: last,
            attrs: le64(e, 48),
            name: decode_name(&e[56..128])?,
        };
        anzahl += 1;
    }

    Ok(Gpt {
        disk_guid,
        first_usable,
        last_usable,
        parts: teile,
        anzahl,
    })
}

/// Dekodiert das 72-Byte-UTF-16LE-Namensfeld: NUL-Terminator Pflicht, Muell
/// dahinter verboten, Einzel-Surrogate verboten.
fn decode_name(raw: &[u8]) -> Result<Name, GptError> {
    if raw.len() != 72 {
        return Err(GptError::BadName);
    }
    let mut name = Name::LEER;
    let mut beendet = false;
    let mut i = 0usize;
    while i < 36 {
        let einheit = le16(raw, i * 2);
        if beendet {
            if einheit != 0 {
                return Err(GptError::BadName);
            }
        } else {
            match einheit {
                0 => beendet = true,
                0xD800..=0xDBFF => {
                    let low = if i + 1 < 36 {
                        le16(raw, (i + 1) * 2)
                    } else {
                        0
                    };
                    if !(0xDC00..=0xDFFF).contains(&low) {
                        return Err(GptError::BadName);
                    }
                    let cp = 0x1_0000 + ((einheit as u32 - 0xD800) << 10) + (low as u32 - 0xDC00);
                    name.push(cp)?;
                    i += 1; // die Low-Einheit ist verbraucht
                }
                0xDC00..=0xDFFF => return Err(GptError::BadName), // Einzel-Low
                c => name.push(c as u32)?,
            }
        }
        i += 1;
    }
    if !beendet {
        return Err(GptError::BadName); // ohne NUL durchgelaufen
    }
    Ok(name)
}

// --- Schreiben (Installateur, Rescue-Build, Tests) ---

/// Bauplan-Eintrag fuer [`build`].
#[derive(Copy, Clone, Debug)]
pub struct PartSpec<'a> {
    pub type_guid: Guid,
    pub guid: Guid,
    pub first_lba: u64,
    pub last_lba: u64,
    pub attrs: u64,
    pub name: &'a str,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum BuildError {
    /// Bildlaenge nicht Vielfaches von 512 (oder leer).
    BadLength,
    /// Platte zu klein fuer Tabelle + nutzbaren Bereich.
    TooSmall,
    /// Mehr Eintraege als MAX_PARTITIONS.
    TooManyParts,
    /// Name passt nicht in 35 UTF-16-Einheiten.
    NameTooLong,
    /// Typ-GUID null, Eindeutigkeits-GUID null oder doppelt.
    BadGuid,
    /// Eintrag rueckwaerts oder außerhalb des nutzbaren Bereichs.
    OutsideUsable,
    /// Zwei Eintraege ueberlappen.
    Overlap,
}

/// Schreibt eine komplette, selbstringende GPT in ein Abbild
/// (LBAs `0..len/512`): schuetzende MBR, Primaerheader LBA 1, Eintraege ab
/// LBA 2, Sicherungseintraege und Sicherungsheader am Ende. Nutzbare
/// Grenzen: `first_usable = 2 + bereich`, `last_usable = alternate -
/// bereich - 1`. Prueft den Bauplan vollstaendig, bevor ein einziges Byte
/// geschrieben wird — ein halb geschriebenes Bild darf es nie geben.
pub fn build(disk: &mut [u8], parts: &[PartSpec], disk_guid: Guid) -> Result<(), BuildError> {
    if disk.is_empty() || !disk.len().is_multiple_of(LBA_BYTES) {
        return Err(BuildError::BadLength);
    }
    let count = (disk.len() / LBA_BYTES) as u64;
    let n = parts.len();
    if n > MAX_PARTITIONS {
        return Err(BuildError::TooManyParts);
    }
    let bereich = eintrags_sektoren(n) as u64;
    if count < 2 + 2 * bereich + 1 {
        return Err(BuildError::TooSmall);
    }
    let alt = count - 1;
    let eintrag_lba: u64 = 2;
    let first_usable = eintrag_lba + bereich;
    let sicherung_start = alt - bereich;
    let last_usable = sicherung_start - 1;
    if first_usable > last_usable {
        return Err(BuildError::TooSmall);
    }

    for p in parts {
        if p.type_guid.is_zero() || p.guid.is_zero() {
            return Err(BuildError::BadGuid);
        }
        if p.name.encode_utf16().count() > 35 {
            return Err(BuildError::NameTooLong);
        }
        if p.first_lba > p.last_lba || p.first_lba < first_usable || p.last_lba > last_usable {
            return Err(BuildError::OutsideUsable);
        }
    }
    for (i, a) in parts.iter().enumerate() {
        for b in parts[i + 1..].iter() {
            if a.guid == b.guid {
                return Err(BuildError::BadGuid);
            }
            if a.first_lba <= b.last_lba && b.first_lba <= a.last_lba {
                return Err(BuildError::Overlap);
            }
        }
    }

    disk.fill(0);

    // schuetzende MBR
    put_le16(disk, 510, 0xAA55);
    disk[446 + 4] = 0xEE;
    put_le32(disk, 446 + 8, 1);
    put_le32(disk, 446 + 12, (count - 1).min(u32::MAX as u64) as u32);

    // Eintragsbereich (Primaer), darueber die CRC
    schreibe_eintraege(disk, eintrag_lba, n, parts);
    let bereich_bytes = eintrags_sektoren(n) * LBA_BYTES;
    let eintrag_bytes = (eintrag_lba as usize) * LBA_BYTES;
    let eintrags_crc = crc32(&disk[eintrag_bytes..eintrag_bytes + bereich_bytes]);

    // Sicherungseintraege (identischer Inhalt)
    disk.copy_within(
        eintrag_bytes..eintrag_bytes + bereich_bytes,
        (sicherung_start as usize) * LBA_BYTES,
    );

    header(
        disk,
        1,
        alt,
        first_usable,
        last_usable,
        disk_guid,
        eintrag_lba,
        n,
        eintrags_crc,
    );
    header(
        disk,
        alt,
        1,
        first_usable,
        last_usable,
        disk_guid,
        sicherung_start,
        n,
        eintrags_crc,
    );
    Ok(())
}

fn schreibe_eintraege(disk: &mut [u8], start_lba: u64, n: usize, parts: &[PartSpec]) {
    let a = (start_lba as usize) * LBA_BYTES;
    disk[a..a + eintrags_sektoren(n) * LBA_BYTES].fill(0);
    for (i, p) in parts.iter().enumerate().take(n) {
        let e = a + i * ENTRY_BYTES;
        disk[e..e + 16].copy_from_slice(&p.type_guid.0);
        disk[e + 16..e + 32].copy_from_slice(&p.guid.0);
        put_le64(disk, e + 32, p.first_lba);
        put_le64(disk, e + 40, p.last_lba);
        put_le64(disk, e + 48, p.attrs);
        let mut i2 = 0usize;
        for u in p.name.encode_utf16() {
            put_le16(disk, e + 56 + i2, u);
            i2 += 2;
        }
        // Rest bleibt null — der NUL-Terminator ist das erste 0-Paar danach.
    }
}

#[allow(clippy::too_many_arguments)]
fn header(
    disk: &mut [u8],
    lba: u64,
    alternate: u64,
    first_usable: u64,
    last_usable: u64,
    disk_guid: Guid,
    eintrag_lba: u64,
    n: usize,
    eintrags_crc: u32,
) {
    let h = (lba as usize) * LBA_BYTES;
    disk[h..h + 8].copy_from_slice(SIG);
    put_le32(disk, h + 8, 0x0001_0000);
    put_le32(disk, h + 12, 92); // header_size
    disk[h + 20..h + 24].fill(0); // reserved
    put_le64(disk, h + 24, lba);
    put_le64(disk, h + 32, alternate);
    put_le64(disk, h + 40, first_usable);
    put_le64(disk, h + 48, last_usable);
    disk[h + 56..h + 72].copy_from_slice(&disk_guid.0);
    put_le64(disk, h + 72, eintrag_lba);
    put_le32(disk, h + 80, n as u32);
    put_le32(disk, h + 84, ENTRY_BYTES as u32);
    put_le32(disk, h + 88, eintrags_crc);
    let crc = crc32(&disk[h..h + 92]); // CRC-Feld ist beim Rechnen noch null
    put_le32(disk, h + 16, crc);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan;

    const DISK_LBAS: usize = 22; // Eintraege ab LBA 2, nutzbar ab 3, last_usable 19, Sicherung 20, Sicherungsheader 21

    fn assert_len36(s: &str) {
        assert_eq!(
            s.encode_utf16().count(),
            36,
            "Testliteral muss 36 Einheiten haben"
        );
    }

    fn spec(name: &'static str, typ: Guid, uid: [u8; 16], a: u64, b: u64) -> PartSpec<'static> {
        PartSpec {
            type_guid: typ,
            guid: Guid(uid),
            first_lba: a,
            last_lba: b,
            attrs: 0,
            name,
        }
    }

    fn bild() -> [u8; DISK_LBAS * LBA_BYTES] {
        let mut disk = [0u8; DISK_LBAS * LBA_BYTES];
        let teile = [
            spec(
                "ross-root-a",
                plan::T_ROOT_A,
                *b"ROSS-part-A\0\0\0\0\0",
                6,
                9,
            ),
            spec(
                "ross-root-b",
                plan::T_ROOT_B,
                *b"ROSS-part-B\0\0\0\0\0",
                10,
                13,
            ),
            spec(
                "ross-scratch",
                plan::T_SCRATCH,
                *b"ROSS-scr\0\0\0\0\0\0\0\0",
                14,
                19,
            ),
        ];
        build(&mut disk, &teile, Guid(*b"ROSS-test\0\0\0\0\0\0\0")).expect("baut");
        disk
    }

    /// Header-Feld schreiben und Header-CRC neu rechnen — so testet man die
    /// Innenkonsistenz, ohne dass die CRC zuerst bricht.
    fn header_feld_und_crc(disk: &mut [u8], at: usize, wert: u32) {
        put_le32(disk, LBA_BYTES + at, wert);
        disk[LBA_BYTES + 16..LBA_BYTES + 20].fill(0);
        let crc = crc32(&disk[LBA_BYTES..LBA_BYTES + 92]);
        put_le32(disk, LBA_BYTES + 16, crc);
    }

    #[test]
    fn eintrags_sektoren_runden_auf() {
        assert_eq!(eintrags_sektoren(0), 0);
        assert_eq!(eintrags_sektoren(4), 1);
        assert_eq!(eintrags_sektoren(5), 2);
        assert_eq!(eintrags_sektoren(64), 16);
    }

    #[test]
    fn schreibt_und_liest_rund() {
        let disk = bild();
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        let t = parse(&dev).expect("parst");
        assert_eq!(t.parts().len(), 3);
        assert_eq!(t.parts()[0].name.as_str(), "ross-root-a");
        assert_eq!(t.parts()[2].name.as_str(), "ross-scratch");
        assert_eq!(t.parts()[0].first_lba, 6);
        assert_eq!(t.parts()[2].last_lba, 19);
        assert_eq!(t.disk_guid, Guid(*b"ROSS-test\0\0\0\0\0\0\0"));
        assert_eq!(t.first_usable, 3);
        assert_eq!(t.last_usable, 19);
        assert_eq!(t.parts_of(plan::T_ROOT_B).count(), 1);
        assert_eq!(
            t.parts_of(plan::T_ROOT_A).next().unwrap().guid,
            Guid(*b"ROSS-part-A\0\0\0\0\0")
        );
    }

    #[test]
    fn header_crc_korrumpiert_wird_abgelehnt() {
        let mut disk = bild();
        disk[LBA_BYTES + 25] ^= 0xFF; // mein_lba-Byte: zuerst bricht die CRC
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        assert_eq!(parse(&dev).unwrap_err(), GptError::HeaderCrc);
    }

    #[test]
    fn eintrags_crc_korrumpiert_wird_abgelehnt() {
        let mut disk = bild();
        disk[2 * LBA_BYTES + 40] ^= 0xFF; // first_lba-Byte von Eintrag 0
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        assert_eq!(parse(&dev).unwrap_err(), GptError::EntriesCrc);
    }

    #[test]
    fn fehlende_schuetzende_mbr_wird_abgelehnt() {
        let mut disk = bild();
        disk[446 + 4] = 0x00; // 0xEE-Typ entfernt
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        assert_eq!(parse(&dev).unwrap_err(), GptError::NoProtectiveMbr);
    }

    #[test]
    fn feldwiderspruch_wird_abgelehnt() {
        let mut disk = bild();
        header_feld_und_crc(&mut disk, 84, 256); // entry_size != 128
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        assert_eq!(parse(&dev).unwrap_err(), GptError::EntrySize);

        let mut disk = bild();
        put_le64(&mut disk, LBA_BYTES + 32, 999); // alternate_lba != letzte LBA
        disk[LBA_BYTES + 16..LBA_BYTES + 20].fill(0);
        let crc = crc32(&disk[LBA_BYTES..LBA_BYTES + 92]);
        put_le32(&mut disk, LBA_BYTES + 16, crc);
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        assert_eq!(parse(&dev).unwrap_err(), GptError::HeaderFields);
    }

    #[test]
    fn zu_viele_eintraege_werden_abgelehnt() {
        let mut disk = bild();
        header_feld_und_crc(&mut disk, 80, 1000); // Anzahl hochsetzen
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        assert_eq!(parse(&dev).unwrap_err(), GptError::TooManyEntries);
    }

    #[test]
    fn bauverbote_hinterlassen_kein_halbes_bild() {
        let mut disk = [0u8; DISK_LBAS * LBA_BYTES];
        // Ueberlappung:
        let teile = [
            spec("a", plan::T_ROOT_A, *b"ROSS-x1\0\0\0\0\0\0\0\0\0", 6, 10),
            spec("b", plan::T_ROOT_B, *b"ROSS-x2\0\0\0\0\0\0\0\0\0", 9, 12),
        ];
        assert_eq!(
            build(&mut disk, &teile, Guid::ZERO).unwrap_err(),
            BuildError::Overlap
        );
        // Doppel-GUID:
        let teile = [
            spec("a", plan::T_ROOT_A, *b"ROSS-x1\0\0\0\0\0\0\0\0\0", 6, 7),
            spec("b", plan::T_ROOT_B, *b"ROSS-x1\0\0\0\0\0\0\0\0\0", 8, 9),
        ];
        assert_eq!(
            build(&mut disk, &teile, Guid::ZERO).unwrap_err(),
            BuildError::BadGuid
        );
        // Typ-GUID null:
        let teile = [spec("ok", Guid::ZERO, *b"ROSS-x1\0\0\0\0\0\0\0\0\0", 6, 7)];
        assert_eq!(
            build(&mut disk, &teile, Guid::ZERO).unwrap_err(),
            BuildError::BadGuid
        );
        // Name zu lang (36 > 35):
        let langer_name = "yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy";
        assert_len36(langer_name);
        let teile = [PartSpec {
            type_guid: plan::T_ROOT_A,
            guid: Guid(*b"ROSS-x1\0\0\0\0\0\0\0\0\0"),
            first_lba: 6,
            last_lba: 7,
            attrs: 0,
            name: langer_name,
        }];
        assert_eq!(
            build(&mut disk, &teile, Guid::ZERO).unwrap_err(),
            BuildError::NameTooLong
        );
        // Zu kurzes Bild:
        let mut winzig = [0u8; 4 * LBA_BYTES];
        let teile = [spec(
            "a",
            plan::T_ROOT_A,
            *b"ROSS-z1\0\0\0\0\0\0\0\0\0",
            6,
            7,
        )];
        assert_eq!(
            build(&mut winzig, &teile, Guid::ZERO).unwrap_err(),
            BuildError::TooSmall
        );
        assert!(disk.iter().all(|&b| b == 0)); // kein einziger Byte geschrieben
    }

    #[test]
    fn leerer_name_liest_als_leer() {
        let mut disk = [0u8; DISK_LBAS * LBA_BYTES];
        let teile = [spec(
            "",
            plan::T_ROOT_A,
            *b"ROSS-e1\0\0\0\0\0\0\0\0\0",
            6,
            7,
        )];
        build(&mut disk, &teile, Guid::ZERO).expect("baut");
        let dev = crate::ImageDisk::new(&disk).expect("bild");
        let t = parse(&dev).expect("parst");
        assert_eq!(t.parts()[0].name.as_str(), "");
    }
}
