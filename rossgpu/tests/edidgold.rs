//! Goldproben der EDID-Lesung: ein von Hand gesetzter Grundblock nach
//! VESA-Art (Kopf, Hersteller, Detailed Timing 1920x1080, 0xFC-Name),
//! dazu die vier Fehlerpfade.

use rossgpu::edid::{self, Fehler, BLOCK_LEN};

/// Bauplan eines Grundblocks; die Quersumme setzt `edid::pruefsumme_setzen`.
fn block_bauen(takt: u16, breite: u16, hoehe: u16, name: Option<&str>) -> Vec<u8> {
    let mut b = vec![0u8; BLOCK_LEN];
    b[..8].copy_from_slice(&edid::KOPF);
    // Hersteller "ROS": (R+1)<<10 | (O+1)<<5 | (S+1) — EDID-Sitte:
    // Feldwert = Buchstabe minus 'A' plus 1.
    let k: u16 = (18 << 10) | (15 << 5) | 19;
    b[8..10].copy_from_slice(&k.to_be_bytes());
    b[10] = 1; // Version 1
    b[11] = 4; // Revision 4
    if let Some(t) = name {
        // Descriptor-Schlitz 1: 00 00 00 FC 00 + 13 Byte Name.
        let an = 54 + 18;
        b[an] = 0;
        b[an + 1] = 0;
        b[an + 2] = 0;
        b[an + 3] = 0xFC;
        b[an + 4] = 0;
        for (i, c) in t.as_bytes().iter().take(13).enumerate() {
            b[an + 5 + i] = *c;
        }
    }
    if takt != 0 {
        // Detailed Timing im ersten Schlitz.
        b[54] = takt as u8;
        b[55] = (takt >> 8) as u8;
        b[56] = breite as u8;
        b[58] = (((breite >> 8) << 4) & 0xF0) as u8;
        b[59] = hoehe as u8;
        b[61] = (((hoehe >> 8) << 4) & 0xF0) as u8;
    }
    edid::pruefsumme_setzen(&mut b);
    b
}

#[test]
fn vorzugsmass_und_name_werden_gelesen() {
    let b = block_bauen(14850, 1920, 1080, Some("ROSS SCHIRM"));
    let e = edid::lesen(&b).expect("lesbar");
    assert_eq!(&e.hersteller, b"ROS");
    assert_eq!((e.breite, e.hoehe, e.takt_10khz), (1920, 1080, 14850));
    assert_eq!(e.name.as_ref().map(|n| n.texte()), Some("ROSS SCHIRM"));
}

#[test]
fn fehlerpfade_sind_benannt() {
    // Zu kurz.
    assert_eq!(edid::lesen(&[0u8; 40]), Err(Fehler::Abgeschnitten));
    // Fremder Kopf.
    let mut b = block_bauen(14850, 1920, 1080, None);
    b[1] = 0xFE;
    edid::pruefsumme_setzen(&mut b);
    assert_eq!(edid::lesen(&b), Err(Fehler::FremderKopf));
    // Gebrochene Quersumme.
    let mut b = block_bauen(14850, 1920, 1080, None);
    b[127] ^= 0xFF;
    assert_eq!(edid::lesen(&b), Err(Fehler::Pruefsumme));
    // Kein Takt im Block.
    let b = block_bauen(0, 0, 0, None);
    assert_eq!(edid::lesen(&b), Err(Fehler::KeinMass));
}

#[test]
fn erster_echter_takt_gewinnt_und_name_nebenbei() {
    // Schlitz 0 Descriptor (Takt 0) mit Name, Schlitz 2 echter Takt.
    let mut b = vec![0u8; BLOCK_LEN];
    b[..8].copy_from_slice(&edid::KOPF);
    let k: u16 = (18 << 10) | (15 << 5) | 19;
    b[8..10].copy_from_slice(&k.to_be_bytes());
    b[54 + 3] = 0xFC;
    b[54 + 5] = b'X';
    b[54 + 6] = b'Y';
    let an = 54 + 2 * 18;
    b[an] = 0x02; // Takt little-endian 0x3A02 = 14850 * 10 kHz
    b[an + 1] = 0x3A;
    b[an + 2] = 0x80; // Breite low 128
    b[an + 4] = 0x70; // Breite high 7 -> 1920
    b[an + 5] = 0x38; // Hoehe low 56
    b[an + 7] = 0x40; // Hoehe high 4 -> 1080
    edid::pruefsumme_setzen(&mut b);
    let e = edid::lesen(&b).expect("lesbar");
    assert_eq!((e.breite, e.hoehe, e.takt_10khz), (1920, 1080, 14850));
    assert_eq!(e.name.as_ref().map(|n| n.texte()), Some("XY"));
}

/// Bit-Fehlwurf: rohe Blöcke treffen den Leser, nie eine Panic — jede
/// Antwort ist ein Wert oder eine benannte Absage.
#[test]
fn bitfehlwurf_erzeugt_keine_panic() {
    let mut zustand = 0xDEAD_BEEF_CAFE_1234u64;
    let mut wuerfeln = || {
        zustand ^= zustand << 13;
        zustand ^= zustand >> 7;
        zustand ^= zustand << 17;
        zustand
    };
    for _ in 0..20_000 {
        let mut b = vec![0u8; BLOCK_LEN];
        b[..8].copy_from_slice(&edid::KOPF);
        for byte in b[8..].iter_mut() {
            *byte = (wuerfeln() >> 32) as u8;
        }
        let _ = edid::lesen(&b);
    }
}
