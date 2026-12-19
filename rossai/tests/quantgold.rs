//! Goldproben der Quant-Blockformate (M4-2): jeder Block wird von Hand
//! gesetzt, jeder Erwartungswert von Hand gerechnet — die Maschine darf
//! nichts nachrechnen, was hier nicht langweilig bewiesen waere.

use rossai::gguf::Typ;
use rossai::quanten::{
    block_byte, elemente_pro_block, half_zu_f32, punktprodukt, reihe_entpacken, reihen_byte,
    QuantenFehler,
};

const EINS: u16 = 0x3C00; //  1.0
const HALB: u16 = 0x3800; //  0.5
const VIERTEL: u16 = 0x3400; // 0.25
const MINUS_EINS: u16 = 0xBC00; // -1.0 (0xC000 waere -2.0)

fn halb_rein(d: &mut Vec<u8>, h: u16) {
    d.extend_from_slice(&h.to_le_bytes());
}

// ------------------------------------------------------------------ F16

#[test]
fn halbe_zahlen_der_hand_und_ihre_extreme() {
    assert_eq!(half_zu_f32(0x0000), 0.0);
    assert_eq!(half_zu_f32(EINS), 1.0);
    assert_eq!(half_zu_f32(HALB), 0.5);
    assert_eq!(half_zu_f32(VIERTEL), 0.25);
    assert_eq!(half_zu_f32(MINUS_EINS), -1.0);
    assert_eq!(half_zu_f32(0xC000), -2.0); // die Verwechslungs-Falle
                                           // 1/3 auf halber Stufe: 2^-2 * (1 + 341/1024), exakt in F32.
    assert_eq!(half_zu_f32(0x3555), 0.25 * (1.0 + 341.0 / 1024.0));
    // Groesste normale Halbe: (2 - 2^-10) * 2^15 = 65504.
    assert_eq!(half_zu_f32(0x7BFF), 65504.0);
    // Vorzeichenbehaftete Null bleibt Null mit Vorzeichen (Bitmuster).
    assert_eq!(half_zu_f32(0x8000).to_bits(), (-0.0f32).to_bits());
    // Inf und NaN bleiben, was sie sind.
    assert!(half_zu_f32(0x7C00).is_infinite());
    assert!(half_zu_f32(0x7E00).is_nan());
    // Subnormalen: 0x0001 ist 2^-24, 0x0200 (hoechste subnormale Stufe)
    // ist 2^-15; die kleinste normale Halfen-Zahl 2^-14 sitzt bei 0x0400.
    assert_eq!(half_zu_f32(0x0001), 5.960_464_5e-8);
    assert_eq!(half_zu_f32(0x0002), 1.192_092_9e-7);
    assert_eq!(half_zu_f32(0x0200), 3.051_757_8e-5);
    assert_eq!(half_zu_f32(0x0400), 6.103_515_6e-5);
}

#[test]
fn reihe_f16_liest_zwoelf_elemente() {
    let mut bytes = Vec::new();
    for h in [EINS, HALB, VIERTEL, MINUS_EINS, 0x0000, 0x3555] {
        halb_rein(&mut bytes, h);
    }
    let werte = reihe_entpacken(&bytes, Typ::F16, 6).erwartet("F16-Reihe");
    assert_eq!(
        werte,
        vec![1.0, 0.5, 0.25, -1.0, 0.0, 0.25 * (1.0 + 341.0 / 1024.0)]
    );
}

// ----------------------------------------------------------------- Q4_0

fn q4_0(d: u16, nibble: &[u8; 16]) -> Vec<u8> {
    let mut b = Vec::new();
    halb_rein(&mut b, d);
    b.extend_from_slice(nibble);
    b
}

#[test]
fn q4_0_von_hand_entschluesselt() {
    // d = 0.5, alle Nibbles 1111: jeder Wert 0.5 * (15 - 8) = 3.5.
    let block = q4_0(HALB, &[0xFF; 16]);
    let werte = reihe_entpacken(&block, Typ::Q4_0, 32).erwartet("Q4_0 volles Feld");
    assert_eq!(werte, vec![3.5; 32]);

    // Nibble 0000: 0.5 * (0 - 8) = -4.0.
    let block = q4_0(HALB, &[0x00; 16]);
    assert_eq!(
        reihe_entpacken(&block, Typ::Q4_0, 32).erwartet("Q4_0 leeres Feld"),
        vec![-4.0; 32]
    );

    // Das erste Byte 0x10: niedriges Nibble 0 -> -4.0, hohes 1 -> -3.5.
    let mut nibble = [0u8; 16];
    nibble[0] = 0x10;
    let werte = reihe_entpacken(&q4_0(HALB, &nibble), Typ::Q4_0, 32).erwartet("Q4_0 Muster");
    assert_eq!(&werte[0..2], &[-4.0, -3.5]);
    assert_eq!(&werte[2..], &[-4.0; 30][..]);
}

#[test]
fn q4_0_ueber_bloecke_hinweg() {
    // Zwei Bloecke mit verschiedenen Skalen: der zweite muss die seine
    // kennen, nicht die des Nachbarn.
    let mut bytes = q4_0(HALB, &[0xFF; 16]);
    bytes.extend_from_slice(&q4_0(EINS, &[0x88; 16]));
    let werte = reihe_entpacken(&bytes, Typ::Q4_0, 64).erwartet("Q4_0 zwei Bloecke");
    assert_eq!(&werte[0..32], &[3.5; 32][..]);
    assert_eq!(&werte[32..], &[0.0; 32][..]); // d=1, (8-8)*1 = 0
}

// ----------------------------------------------------------------- Q4_1

#[test]
fn q4_1_sitzt_zwischen_min_und_stufe() {
    // d = 0.5, min = 1.0: q=0 -> 1.0, q=15 -> 0.5*15+1 = 8.5.
    let mut b = Vec::new();
    halb_rein(&mut b, HALB);
    halb_rein(&mut b, EINS);
    b.extend_from_slice(&[0x00; 16]);
    assert_eq!(
        reihe_entpacken(&b, Typ::Q4_1, 32).erwartet("Q4_1 tief"),
        vec![1.0; 32]
    );
    let mut b = Vec::new();
    halb_rein(&mut b, HALB);
    halb_rein(&mut b, EINS);
    b.extend_from_slice(&[0xFF; 16]);
    assert_eq!(
        reihe_entpacken(&b, Typ::Q4_1, 32).erwartet("Q4_1 hoch"),
        vec![8.5; 32]
    );
}

// ----------------------------------------------------------------- Q5_0

fn q5_0(d: u16, nibble: &[u8; 16], hoch: &[u8; 4]) -> Vec<u8> {
    let mut b = Vec::new();
    halb_rein(&mut b, d);
    b.extend_from_slice(nibble);
    b.extend_from_slice(hoch);
    b
}

#[test]
fn q5_0_holt_die_hochbits_ihrer_stelle() {
    // d = 1: ohne Hochbits q=0..15 -> Wert q-16; bit 4 hebt um 16.
    let b = q5_0(EINS, &[0x00; 16], &[0x00; 4]);
    assert_eq!(
        reihe_entpacken(&b, Typ::Q5_0, 32).erwartet("Q5_0 Grund"),
        vec![-16.0; 32]
    );

    let b = q5_0(EINS, &[0xFF; 16], &[0xFF; 4]);
    assert_eq!(
        reihe_entpacken(&b, Typ::Q5_0, 32).erwartet("Q5_0 volles Feld"),
        vec![15.0; 32]
    );

    // Nur dem ersten Quant (niedriges Nibble 0101, hohes 1010, Hochbit 1)
    // gehoert die 16: q = 5 | 16 = 21 -> 5.0; das zweite traegt als
    // hohes Nibble die 10 ohne Hochbit -> 10 - 16 = -6.0.
    let b = q5_0(EINS, &[0xA5; 16], &[0b0000_0001; 4]);
    let werte = reihe_entpacken(&b, Typ::Q5_0, 32).erwartet("Q5_0 Muster");
    assert_eq!(&werte[0..2], &[5.0, -6.0]);

    // Hochbit-Byte 1 (Bits 8..15) trifft das neunte Quant, nicht das achte.
    let b = q5_0(EINS, &[0x00; 16], &[0x00, 0x01, 0x00, 0x00]);
    let werte = reihe_entpacken(&b, Typ::Q5_0, 32).erwartet("Q5_0 Neuntes");
    assert_eq!(werte[8], 0.0); // q = 16 -> 16 - 16
    assert_eq!(werte[7], -16.0);
}

#[test]
fn q5_1_wie_q4_1_mit_breiterer_stufe() {
    // d = 0.5, min = -1.0: q=0 -> -1.0; q=31 -> 0.5*31 - 1 = 14.5.
    let mut b = Vec::new();
    halb_rein(&mut b, HALB);
    halb_rein(&mut b, MINUS_EINS);
    b.extend_from_slice(&[0x00; 16]);
    b.extend_from_slice(&[0x00; 4]);
    assert_eq!(
        reihe_entpacken(&b, Typ::Q5_1, 32).erwartet("Q5_1 tief"),
        vec![-1.0; 32]
    );
    let mut b = Vec::new();
    halb_rein(&mut b, HALB);
    halb_rein(&mut b, MINUS_EINS);
    b.extend_from_slice(&[0xFF; 16]);
    b.extend_from_slice(&[0xFF; 4]);
    assert_eq!(
        reihe_entpacken(&b, Typ::Q5_1, 32).erwartet("Q5_1 hoch"),
        vec![14.5; 32]
    );
}

// ----------------------------------------------------------------- Q8_0

#[test]
fn q8_0_trifft_vorzeichen_und_spitze() {
    let mut b = Vec::new();
    halb_rein(&mut b, VIERTEL);
    let mut qs = [0i8; 32];
    qs[0] = -128;
    qs[1] = 127;
    qs[2] = 1;
    qs[3] = -1;
    for q in qs {
        b.push(q as u8);
    }
    let werte = reihe_entpacken(&b, Typ::Q8_0, 32).erwartet("Q8_0");
    assert_eq!(&werte[0..4], &[-32.0, 31.75, 0.25, -0.25]);
    assert_eq!(&werte[4..], &[0.0; 28][..]);
}

// ------------------------------------------------------------------ F32

#[test]
fn reihe_f32_ist_ein_fuenfter_seiner_selbst() {
    let mut bytes = Vec::new();
    for x in [1.5f32, -2.25, 0.0, 1e-10] {
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    assert_eq!(
        reihe_entpacken(&bytes, Typ::F32, 4).erwartet("F32-Reihe"),
        vec![1.5, -2.25, 0.0, 1e-10]
    );
}

// -------------------------------------------------------------- Grenzen

#[test]
fn gesperrte_formate_bleiben_benannt_zu() {
    // Die K-Quanten und IQ-Typen: bekannt, aber nicht freigegeben —
    // ein Gerat des Blockabstands waere schlimmer als eine Absage.
    for typ in [
        Typ::Q2K,
        Typ::Q3K,
        Typ::Q4K,
        Typ::Q5K,
        Typ::Q6K,
        Typ::Iq4Nl,
        Typ::Iq1S,
    ] {
        assert_eq!(elemente_pro_block(typ), None);
        assert_eq!(block_byte(typ), None);
        assert_eq!(reihen_byte(typ, 32), None);
        assert_eq!(
            reihe_entpacken(&[0u8; 64], typ, 32),
            Err(QuantenFehler::BlockformatGesperrt(typ))
        );
    }
}

#[test]
fn breite_ohne_polsterung_ist_ein_widerspruch() {
    assert_eq!(
        reihe_entpacken(&[0u8; 40], Typ::Q4_0, 33),
        Err(QuantenFehler::BreiteUngerade)
    );
    assert_eq!(reihen_byte(Typ::Q4_0, 33), None);
    // F32/F16 haben Breite 1 — jede Zahl ist gerade genug.
    assert_eq!(reihen_byte(Typ::F32, 3), Some(12));
}

#[test]
fn abgeschnittene_reihen_werden_abgewiesen() {
    // Ein Q4_0-Block braucht 18 Byte: von 0 bis 17 muss jede Stufe
    // fehlschlagen, ab 18 gelingt sie — ohne Panic auf jeder Stufe.
    let voll = q4_0(HALB, &[0x77; 16]);
    for k in 0..voll.len() {
        let ergebnis = reihe_entpacken(&voll[..k], Typ::Q4_0, 32);
        if k < 18 {
            assert_eq!(ergebnis, Err(QuantenFehler::Abgeschnitten), "bei {k}");
        } else {
            assert!(ergebnis.is_ok(), "bei {k}");
        }
    }
    // Zwei Bloecke versprochen, einer geliefert: Abgeschnitten.
    let einer = q4_0(HALB, &[0x00; 16]);
    assert_eq!(
        reihe_entpacken(&einer, Typ::Q4_0, 64),
        Err(QuantenFehler::Abgeschnitten)
    );
}

#[test]
fn rechengroessen_der_reihen() {
    assert_eq!(reihen_byte(Typ::Q4_0, 1024), Some(576)); // 32 * 18
    assert_eq!(reihen_byte(Typ::Q8_0, 2048), Some(2176)); // 64 * 34
                                                          // Umlaufschutz: wo Bytes je Element > 1 sind, darf die Multiplikation
                                                          // nie umlaufen — F32 bei u64::MAX ist der scharfste Fall.
    assert_eq!(reihen_byte(Typ::F16, u64::MAX), None, "kein Umlauf");
    assert_eq!(reihen_byte(Typ::F32, u64::MAX), None, "kein Umlauf");
    // Q4_0 braucht weniger Bytes als Elemente — Umlauf ist dort
    // rechnerisch ausgeschlossen; die Kappe bleibt trotzdem ehrlich.
    assert_eq!(
        reihen_byte(Typ::Q4_0, u64::MAX - 31),
        Some(18 * (2u64.pow(59) - 1))
    );
}

#[test]
fn punktprodukt_kennt_seine_laengen() {
    assert_eq!(punktprodukt(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]), Some(32.0));
    assert_eq!(punktprodukt(&[1.0], &[1.0, 2.0]), None);
    assert_eq!(punktprodukt(&[], &[]), Some(0.0));
}

// --------------------------------------------------------------- Helfer

trait Erwartet<T> {
    fn erwartet(self, grund: &str) -> T;
}

impl<T> Erwartet<T> for Result<T, QuantenFehler> {
    fn erwartet(self, grund: &str) -> T {
        match self {
            Ok(w) => w,
            Err(f) => panic!("{grund}: unerwarteter Fehler {f:?}"),
        }
    }
}
