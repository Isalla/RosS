//! Prüfsummengeprüfte ACPI-Tafelschau (§13-Tor 1, docs/35).
//!
//! Ross liest ACPI-Tabellen **als Daten** und vertraut keiner Zahl, bevor sie
//! nicht durch Länge und Quersumme gedeckt ist. Die Reihenfolge ist Gesetz:
//! erst Grenze, dann Kennung, dann Länge, dann Prüfsumme — **danach** darf
//! gedeutet werden. Jede Verletzung ergibt einen benannten [`Grund`] und ein
//! leeres Teil-Ergebnis (fail-closed, kein Panic, kein halbes Inventar).
//!
//! Die physikalischen Adressen in RSDP/XSDT sind Sache der Kernel-Naht (M17-1);
//! dieses Modul prüft Tafel-Bytes, die die Naht ihm in die Hand legt.

use alloc::vec::Vec;

/// Jede ACPI-Tafel beginnt mit einem 36-Byte-Kopf (ACPI-Spec kap. 5.2.5.3):
/// Kennung (4) · Länge (4) · Fassung (1) · Prüfsumme (1) · Hersteller (6) ·
/// Hersteller-ID (8) · Hersteller-Fassung (4) · Erzeuger (4) · Erzeuger-Fassung (4).
/// Länge der RSDP-Aufnahme in Fassung 2 (und ACPI-Tafelkopf) in Byte.
pub const KOPF_LEN: usize = 36;
/// RSDP: feste Länge der Fassung-1-Aufnahme; ab Fassung 2 sagt das Längenfeld 36.
const RSDP_V1_LEN: usize = 20;
/// Signatur des RSDP: die ersten acht Bytes („RSD PTR “ mit Leerzeichen).
const RSDP_KENNUNG: &[u8] = b"RSD PTR ";
/// Äußerste Eintragskappe einer XSDT (QEMU/OVMF liegt weit darunter).
const EINTRAGS_KAPPE: usize = 128;

/// Warum eine Tafel verworfen wurde — jeder Weg hat einen Namen (S-3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grund {
    /// Scheibe kürzer als der feste Kopf (bzw. die RSDP-Mindestlänge).
    ScheibeZuKurz,
    /// Die 4-Byte-Kennung passt nicht zur erwarteten Tafelart.
    KennungFremd,
    /// Das Längenfeld der Tafel streitet mit der übergebenen Scheibe
    /// (abgeschnitten, aufgebläht oder kürzer als der eigene Kopf).
    LaengeUnstimmig,
    /// Die 8-Bit-Quersumme über die Tafel ist nicht Null.
    PruefsummeFehlt,
    /// Die Einträge einer XSDT passen nicht in die Tafel (Rest ohne vollen Satz).
    EintragsRiss,
    /// Ein Tafelzeiger-Eintrag ist Null (reserviert laut Spec — nicht benutzbar).
    EintragNull,
    /// Mehr Einträge als die äußere Kappe zulässt (angriffshalber).
    EintragSuechtig,
}

/// Der geprüfte 36-Byte-Kopf einer ACPI-Tafel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tafelkopf {
    pub kennung: [u8; 4],
    pub laenge: u32,
    pub fassung: u8,
    pub pruefsumme: u8,
}

impl Tafelkopf {
    /// Kennung als ASCII-Text (verlustfrei, weil 4 Byte).
    #[must_use]
    pub fn kennung_text(&self) -> [char; 4] {
        [
            self.kennung[0] as char,
            self.kennung[1] as char,
            self.kennung[2] as char,
            self.kennung[3] as char,
        ]
    }
}

/// 8-Bit-Quersumme: die ACPI-Spec verlangt, dass die Summe **über alle**
/// Bytes der Tafel (inklusive des Prüfsummenfelds) modulo 256 Null ergibt.
#[must_use]
pub fn pruefsumme(tafel: &[u8]) -> u8 {
    let mut summe = 0u8;
    for &byte in tafel {
        summe = summe.wrapping_add(byte);
    }
    summe
}

/// Prüft Kopf, Länge und Prüfsumme einer ACPI-Tafel.
///
/// `erwartet` ist die Kennung der Tafelart (z. B. `b"XSDT"`); `None` prüft
/// nur die Struktur. Die Scheibe muss **genau** die Tafel sein — ein
/// Längenfeld, das mit der Scheibenlänge streitet, ist `LaengeUnstimmig`
/// (fail-closed gegen abgeschnittene und angehängte Tafeln).
pub fn tafelkopf(scheibe: &[u8], erwartet: Option<&[u8; 4]>) -> Result<Tafelkopf, Grund> {
    if scheibe.len() < KOPF_LEN {
        return Err(Grund::ScheibeZuKurz);
    }
    let laenge = u32::from_le_bytes([scheibe[4], scheibe[5], scheibe[6], scheibe[7]]);
    if usize::try_from(laenge) != Ok(scheibe.len()) {
        return Err(Grund::LaengeUnstimmig);
    }
    if let Some(kennung) = erwartet {
        if &scheibe[0..4] != kennung {
            return Err(Grund::KennungFremd);
        }
    }
    if pruefsumme(scheibe) != 0 {
        return Err(Grund::PruefsummeFehlt);
    }
    Ok(Tafelkopf {
        kennung: [scheibe[0], scheibe[1], scheibe[2], scheibe[3]],
        laenge,
        fassung: scheibe[8],
        pruefsumme: scheibe[9],
    })
}

/// Die geprüfte RSDP-Aufnahme: Fassung und die Tafelzeiger, wie sie dasteht.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rsdp {
    pub fassung: u8,
    /// Zeiger auf die RSDT (32 Bit) — immer vorhanden, Fassung egal.
    pub rsdt: u32,
    /// Zeiger auf die XSDT (64 Bit) — erst ab Fassung ≥ 2 zulässig.
    pub xsdt: Option<u64>,
}

impl Rsdp {
    /// Die Wurzel, die diese Aufnahme wirklich nennt: ab Fassung 2 und mit
    /// gesetztem XSDT-Zeiger die XSDT (64-Bit-Saetze), sonst die RSDT
    /// (32-Bit-Saetze, Fassung 1). Name und Zeiger gehören zusammen — der
    /// Aufrufer prüft die Tafel selbst gegen die Kopf-Kennung.
    #[must_use]
    pub fn wurzel(&self) -> Option<(&'static str, u64)> {
        match (self.fassung, self.xsdt, u64::from(self.rsdt)) {
            (2.., Some(z), _) if z != 0 => Some(("XSDT", z)),
            (_, _, z) if z != 0 => Some(("RSDT", z)),
            _ => None,
        }
    }
}

/// Prüft die RSDP-Scheibe: Signatur, Fassung-1-Prüfsumme (20 Byte) und —
/// ab Fassung 2 — Länge ≥ 36 samt zweiter Prüfsumme über das Längenfeld.
pub fn rsdp(scheibe: &[u8]) -> Result<Rsdp, Grund> {
    if scheibe.len() < RSDP_V1_LEN || &scheibe[0..RSDP_KENNUNG.len()] != RSDP_KENNUNG {
        return Err(if scheibe.len() < RSDP_V1_LEN {
            Grund::ScheibeZuKurz
        } else {
            Grund::KennungFremd
        });
    }
    let fassung = scheibe[15];
    if pruefsumme(&scheibe[0..RSDP_V1_LEN]) != 0 {
        return Err(Grund::PruefsummeFehlt);
    }
    let rsdt = u32::from_le_bytes([scheibe[16], scheibe[17], scheibe[18], scheibe[19]]);
    let mut xsdt = None;
    if fassung >= 2 {
        // Ab Fassung 2 gilt das Längenfeld bei 20; die zweite Quersumme
        // laeuft darueber — wieder fail-closed, wenn die Scheibe kuemer ist.
        if scheibe.len() < KOPF_LEN {
            return Err(Grund::ScheibeZuKurz);
        }
        let laenge = u32::from_le_bytes([scheibe[20], scheibe[21], scheibe[22], scheibe[23]]);
        if usize::try_from(laenge) != Ok(scheibe.len()) || laenge < RSDP_V1_LEN as u32 {
            return Err(Grund::LaengeUnstimmig);
        }
        if pruefsumme(scheibe) != 0 {
            return Err(Grund::PruefsummeFehlt);
        }
        xsdt = Some(u64::from_le_bytes([
            scheibe[24],
            scheibe[25],
            scheibe[26],
            scheibe[27],
            scheibe[28],
            scheibe[29],
            scheibe[30],
            scheibe[31],
        ]));
    }
    Ok(Rsdp {
        fassung,
        rsdt,
        xsdt,
    })
}

/// Liest die 64-Bit-Tafelzeiger aus einer **bereits als XSDT geprüften**
/// Scheibe. Die Kopf-Prüfung (Länge + Prüfsumme) muss der Aufrufer vorher
/// durch [`tafelkopf`] mit `Some(b"XSDT")` bestanden haben — sonst ist jeder
/// Eintrag ungedeckt und wird hier gar nicht erst versucht.
pub fn xsdt_eintraege(scheibe: &[u8]) -> Result<Vec<u64>, Grund> {
    if scheibe.len() < KOPF_LEN {
        return Err(Grund::ScheibeZuKurz);
    }
    let laenge = usize::try_from(u32::from_le_bytes([
        scheibe[4], scheibe[5], scheibe[6], scheibe[7],
    ]))
    .map_err(|_| Grund::LaengeUnstimmig)?;
    if laenge != scheibe.len() {
        return Err(Grund::LaengeUnstimmig);
    }
    let rest = laenge - KOPF_LEN;
    if !rest.is_multiple_of(8) {
        return Err(Grund::EintragsRiss);
    }
    let anzahl = rest / 8;
    if anzahl > EINTRAGS_KAPPE {
        return Err(Grund::EintragSuechtig);
    }
    let mut liste = Vec::with_capacity(anzahl);
    for i in 0..anzahl {
        let ort = KOPF_LEN + i * 8;
        let ortsende = ort.checked_add(8).ok_or(Grund::EintragsRiss)?;
        let felder = scheibe.get(ort..ortsende).ok_or(Grund::EintragsRiss)?;
        let wert = u64::from_le_bytes([
            felder[0], felder[1], felder[2], felder[3], felder[4], felder[5], felder[6], felder[7],
        ]);
        if wert == 0 {
            return Err(Grund::EintragNull);
        }
        liste.push(wert);
    }
    Ok(liste)
}

/// Liest die 32-Bit-Tafelzeiger aus einer **bereits als RSDT geprüften**
/// Scheibe (Aufnahmen in Fassung 1). Die Kopf-Prüfung durch [`tafelkopf`]
/// mit `Some(b"RSDT")` muss der Aufrufer vorher bestanden haben.
pub fn rsdt_eintraege(scheibe: &[u8]) -> Result<Vec<u64>, Grund> {
    if scheibe.len() < KOPF_LEN {
        return Err(Grund::ScheibeZuKurz);
    }
    let laenge = usize::try_from(u32::from_le_bytes([
        scheibe[4], scheibe[5], scheibe[6], scheibe[7],
    ]))
    .map_err(|_| Grund::LaengeUnstimmig)?;
    if laenge != scheibe.len() {
        return Err(Grund::LaengeUnstimmig);
    }
    let rest = laenge - KOPF_LEN;
    if !rest.is_multiple_of(4) {
        return Err(Grund::EintragsRiss);
    }
    let anzahl = rest / 4;
    if anzahl > EINTRAGS_KAPPE {
        return Err(Grund::EintragSuechtig);
    }
    let mut liste = Vec::with_capacity(anzahl);
    for i in 0..anzahl {
        let ort = KOPF_LEN + i * 4;
        let ortsende = ort.checked_add(4).ok_or(Grund::EintragsRiss)?;
        let felder = scheibe.get(ort..ortsende).ok_or(Grund::EintragsRiss)?;
        let wert = u32::from_le_bytes([felder[0], felder[1], felder[2], felder[3]]);
        if wert == 0 {
            return Err(Grund::EintragNull);
        }
        liste.push(u64::from(wert));
    }
    Ok(liste)
}

/// Benannter Grund für Report und Seriellog — immer ASCII, nie ein Panic.
impl core::fmt::Display for Grund {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let wort = match self {
            Grund::ScheibeZuKurz => "Scheibe zu kurz",
            Grund::KennungFremd => "Kennung fremd",
            Grund::LaengeUnstimmig => "Laenge unstimmig",
            Grund::PruefsummeFehlt => "Pruefsumme fehlt",
            Grund::EintragsRiss => "Eintragssatz rissig",
            Grund::EintragNull => "Eintrag Null",
            Grund::EintragSuechtig => "Eintraege ueber Kappe",
        };
        f.write_str(wort)
    }
}

#[cfg(test)]
mod prüfe {
    use super::*;
    use alloc::vec;

    /// Legt eine ACPI-Tafel: Kopf mit Kennung, Länge, Fassung — und setzt das
    /// Prüfsummenfeld, damit die Quersumme aufgeht.
    fn tafel(kennung: &[u8; 4], koerper: &[u8], fassung: u8) -> Vec<u8> {
        let laenge = u32::try_from(KOPF_LEN + koerper.len()).expect("Testlaenge");
        let mut ka = Vec::with_capacity(usize::try_from(laenge).unwrap());
        ka.extend_from_slice(kennung);
        ka.extend_from_slice(&laenge.to_le_bytes());
        ka.push(fassung);
        ka.push(0); // Pruefsummenfeld — gleich nachgezogen
        ka.resize(KOPF_LEN, 0);
        ka.extend_from_slice(koerper);
        let summe = pruefsumme(&ka);
        ka[9] = 0u8.wrapping_sub(summe);
        ka
    }

    /// RSDP-Bastelpfad wie OVMF sie legt: Signatur, Fassung, Zeiger, und die
    /// zwei Pruefsummenfelder (bei 8 fuer die ersten 20 Byte, bei 32 fuer die
    /// ganze Fassung-2-Aufnahme). `caputt` wuerfelt ein Reserve-Byte, damit
    /// die Pruefsumme nicht mehr aufgeht.
    fn rsdp_scheibe(fassung: u8, rsdt: u32, xsdt: Option<u64>, caputt: bool) -> Vec<u8> {
        let laenge = if fassung >= 2 { KOPF_LEN } else { RSDP_V1_LEN };
        let mut ka = vec![0u8; laenge];
        ka[0..8].copy_from_slice(b"RSD PTR ");
        ka[9..15].copy_from_slice(b"BOCHS ");
        ka[15] = fassung;
        ka[16..20].copy_from_slice(&rsdt.to_le_bytes());
        if fassung >= 2 {
            ka[20..24].copy_from_slice(&(laenge as u32).to_le_bytes());
            if let Some(zeiger) = xsdt {
                ka[24..32].copy_from_slice(&zeiger.to_le_bytes());
            }
        }
        ka[8] = 0u8.wrapping_sub(pruefsumme(&ka[0..RSDP_V1_LEN]));
        if fassung >= 2 {
            ka[32] = 0u8.wrapping_sub(pruefsumme(&ka));
        }
        if caputt {
            ka[14] ^= 0x5A; // Reserve-Byte nach der Pruefsumme: sie kann nicht mehr aufgehen
        }
        ka
    }

    #[test]
    fn gute_tafel_wird_kopf() {
        let koerper = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let ka = tafel(b"XSDT", &koerper, 2);
        let kopf = tafelkopf(&ka, Some(b"XSDT")).expect("gedeckte Tafel");
        assert_eq!(&kopf.kennung, b"XSDT");
        assert_eq!(kopf.laenge, 44);
        assert_eq!(kopf.fassung, 2);
        assert_eq!(kopf.kennung_text(), ['X', 'S', 'D', 'T']);
    }

    #[test]
    fn fehlende_pruefsumme_ist_absage() {
        let mut ka = tafel(b"APIC", &[], 1);
        ka[9] ^= 0x01; // Quersumme kaputt
        assert_eq!(tafelkopf(&ka, Some(b"APIC")), Err(Grund::PruefsummeFehlt));
    }

    #[test]
    fn fremde_kennung_ist_absage() {
        let ka = tafel(b"FACP", &[], 3);
        assert_eq!(tafelkopf(&ka, Some(b"APIC")), Err(Grund::KennungFremd));
        assert_eq!(tafelkopf(&ka, None).unwrap().kennung, *b"FACP");
    }

    #[test]
    fn abgeschnittene_tafel_faellt_durch() {
        let ka = tafel(b"XSDT", &[0u8; 16], 2);
        let stummel = &ka[..ka.len() - 4];
        assert_eq!(
            tafelkopf(stummel, Some(b"XSDT")),
            Err(Grund::LaengeUnstimmig)
        );
    }

    #[test]
    fn aufgeblahte_laenge_und_knapper_kopf_absage() {
        let mut ka = tafel(b"DSDT", &[7u8; 8], 2);
        ka[4] = 99; // Laengenfeld luegt nach oben
        assert_eq!(tafelkopf(&ka, Some(b"DSDT")), Err(Grund::LaengeUnstimmig));
        let kurz = vec![0u8; 20];
        assert_eq!(tafelkopf(&kurz, None), Err(Grund::ScheibeZuKurz));
    }

    #[test]
    fn rsdp_fassung_1_liest_rsdt_ohne_xsdt() {
        let ka = rsdp_scheibe(1, 0x000E_0000, None, false);
        let fund = rsdp(&ka).expect("echte Aufnahme");
        assert_eq!(fund.fassung, 1);
        assert_eq!(fund.rsdt, 0x000E_0000);
        assert_eq!(fund.xsdt, None);
    }

    #[test]
    fn rsdp_fassung_2_zeigt_xsdt() {
        let ka = rsdp_scheibe(2, 0x000E_0000, Some(0x0000_0001_2345_0000), false);
        let fund = rsdp(&ka).expect("Fassung 2");
        assert_eq!(fund.fassung, 2);
        assert_eq!(fund.xsdt, Some(0x0000_0001_2345_0000));
    }

    #[test]
    fn rsdp_fremd_kurz_oder_prueflos_absage() {
        let ka = rsdp_scheibe(1, 1, None, false);
        assert_eq!(rsdp(b"XXXXXXXXXXXXXXXXXXXX"), Err(Grund::KennungFremd));
        assert_eq!(rsdp(&ka[..16]), Err(Grund::ScheibeZuKurz));
        let caputt = rsdp_scheibe(1, 1, None, true);
        assert_eq!(rsdp(&caputt), Err(Grund::PruefsummeFehlt));
    }

    #[test]
    fn xsdt_v2_laesst_sich_pruefen_aber_nicht_fassung_1_deuten() {
        // Fassung 2 mit kaputter zweiter Quersumme: die 20-Byte-Summe traegt
        // zwar, doch die erweiterte Aufnahme bleibt ungedeckt -> Absage.
        let mut ka = rsdp_scheibe(2, 9, Some(0x1000), false);
        ka[30] ^= 0xFF; // nur hinter Byte 20 — zweite Summe reisst
        assert_eq!(rsdp(&ka), Err(Grund::PruefsummeFehlt));
    }

    #[test]
    fn xsdt_eintraege_zaehlt_und_prueft() {
        let koerper: Vec<u8> = [0x1000u64, 0x2000, 0x3000]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let ka = tafel(b"XSDT", &koerper, 2);
        tafelkopf(&ka, Some(b"XSDT")).expect("gepruefter Kopf");
        assert_eq!(xsdt_eintraege(&ka).unwrap(), vec![0x1000, 0x2000, 0x3000]);
    }

    #[test]
    fn eintragsriss_und_nulleintrag_und_kappe() {
        // Rest von 3 Byte: kein voller Satz.
        let ka = tafel(b"XSDT", &[0u8; 11], 2);
        assert_eq!(xsdt_eintraege(&ka), Err(Grund::EintragsRiss));
        // Ein Eintrag ist Null (reserviert).
        let mut koerper = 0x9000u64.to_le_bytes().to_vec();
        koerper.extend_from_slice(&0u64.to_le_bytes());
        let ka = tafel(b"XSDT", &koerper, 2);
        assert_eq!(xsdt_eintraege(&ka), Err(Grund::EintragNull));
        // 129 Eintraege: ueber der aeussersten Kappe.
        let koerper = vec![1u8; 129 * 8];
        let ka = tafel(b"XSDT", &koerper, 2);
        assert_eq!(xsdt_eintraege(&ka), Err(Grund::EintragSuechtig));
    }

    #[test]
    fn rsdt_eintraege_zaehlt_und_prueft() {
        let koerper: Vec<u8> = [0x1000u32, 0x2000, 0x3000]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let ka = tafel(b"RSDT", &koerper, 1);
        tafelkopf(&ka, Some(b"RSDT")).expect("gepruefter Kopf");
        assert_eq!(rsdt_eintraege(&ka).unwrap(), vec![0x1000, 0x2000, 0x3000]);
    }

    #[test]
    fn rsdt_satz_riss_und_nulleintrag() {
        // Rest von 3 Byte: kein voller 32-Bit-Satz.
        let ka = tafel(b"RSDT", &[0u8; 3], 1);
        assert_eq!(rsdt_eintraege(&ka), Err(Grund::EintragsRiss));
        let mut koerper = 0x9000u32.to_le_bytes().to_vec();
        koerper.extend_from_slice(&0u32.to_le_bytes());
        let ka = tafel(b"RSDT", &koerper, 1);
        assert_eq!(rsdt_eintraege(&ka), Err(Grund::EintragNull));
    }

    #[test]
    fn wurzel_waehlt_die_echte_tafel() {
        // Fassung 2 mit XSDT -> XSDT; Fassung 0/1 oder XSDT Null -> RSDT.
        let r = |f: u8, x: Option<u64>, z: u32| crate::akpi::Rsdp {
            fassung: f,
            rsdt: z,
            xsdt: x,
        };
        assert_eq!(r(2, Some(0xaaaa), 0x9000).wurzel(), Some(("XSDT", 0xaaaa)));
        assert_eq!(r(2, Some(0), 0x9000).wurzel(), Some(("RSDT", 0x9000)));
        assert_eq!(r(0, None, 0x9000).wurzel(), Some(("RSDT", 0x9000)));
        assert_eq!(r(2, Some(0), 0).wurzel(), None);
    }

    #[test]
    fn pruefsumme_ist_modulo_256() {
        assert_eq!(pruefsumme(&[]), 0);
        assert_eq!(pruefsumme(&[0xFF, 0x01]), 0);
        assert_eq!(pruefsumme(&[1, 2, 3]), 6);
    }
}
