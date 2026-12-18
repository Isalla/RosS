//! Goldproben des WAV-Decoders und des Spielers (M3-5).

use rossmedia::{dekodieren, Spieler, WavFehler};

/// WAV (16-Bit-PCM) aus Rate, Kanaelen und Samples bauen.
fn wav_bauen(rate: u32, kanale: u16, samples: &[i16]) -> Vec<u8> {
    let byte_pro_sekunde = rate * 2 * u32::from(kanale);
    let daten_len = samples.len() * 2;
    let riff_len = 4 + (8 + 16) + (8 + daten_len);
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(riff_len as u32).to_le_bytes());
    b.extend_from_slice(b"WAVE");
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&kanale.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&byte_pro_sekunde.to_le_bytes());
    b.extend_from_slice(&(2 * kanale).to_le_bytes()); // Block align
    b.extend_from_slice(&16u16.to_le_bytes()); // Bits
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(daten_len as u32).to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

const STEREO: &[i16] = &[10, -20, 3000, -4000, 5, 0];

#[test]
fn stereo_roundtrip_rahmen_und_spitze() {
    let b = wav_bauen(48000, 2, STEREO);
    let w = dekodieren(&b).expect("gueltiges WAV");
    assert_eq!(w.rate, 48000);
    assert_eq!(w.kanale, 2);
    assert_eq!(w.samples.len(), 6);
    assert_eq!(w.rahmen_zahl(), 3);
    assert_eq!(w.rahmen(0), Some([10, -20]));
    assert_eq!(w.rahmen(1), Some([3000, -4000]));
    assert_eq!(w.rahmen(2), Some([5, 0]));
    assert_eq!(w.rahmen(3), None, "ueber das Ende hinaus");
    assert_eq!(w.spitze(), 4000);
}

#[test]
fn mono_dupliziert_den_kanal() {
    let b = wav_bauen(8000, 1, &[7, -9, 32000]);
    let w = dekodieren(&b).expect("mono");
    assert_eq!(w.kanale, 1);
    assert_eq!(w.rahmen_zahl(), 3);
    assert_eq!(w.rahmen(0), Some([7, 7]));
    assert_eq!(w.rahmen(1), Some([-9, -9]));
    assert_eq!(w.rahmen(2), Some([32000, 32000]));
}

#[test]
fn kopffehler_werden_schicht_um_schicht_benannt() {
    // 1. Zu kurz.
    assert_eq!(dekodieren(b"RI"), Err(WavFehler::ZuKurz));
    // 2. Kein RIFF.
    assert_eq!(dekodieren(b"OCHS............"), Err(WavFehler::KeinRiff));
    // 3. Kein WAVE.
    let mut kein_wave = wav_bauen(48000, 2, STEREO);
    kein_wave[8..12].copy_from_slice(b"AVI ");
    assert_eq!(dekodieren(&kein_wave), Err(WavFehler::KeinWave));
    // 4. RIFF-Laenge uebers Pufferende.
    let mut riff_falsch = wav_bauen(48000, 2, STEREO);
    riff_falsch[4..8].copy_from_slice(&99999u32.to_le_bytes());
    assert_eq!(dekodieren(&riff_falsch), Err(WavFehler::RiffZuLang));
    // 5. Kein PCM (IEEE-Float = 3).
    let mut float = wav_bauen(48000, 2, STEREO);
    float[20..22].copy_from_slice(&3u16.to_le_bytes());
    assert_eq!(dekodieren(&float), Err(WavFehler::KeinPcm(3)));
    // 6. Breite 8.
    let mut breit = wav_bauen(48000, 2, STEREO);
    breit[34..36].copy_from_slice(&8u16.to_le_bytes());
    assert_eq!(dekodieren(&breit), Err(WavFehler::BreiteNicht16(8)));
    // 7. Kanal 0.
    let mut kan0 = wav_bauen(48000, 2, STEREO);
    // fmt-Block: 12..36, Kanal bei Offset 22 (body 20 + 2).
    kan0[22..24].copy_from_slice(&0u16.to_le_bytes());
    assert_eq!(dekodieren(&kan0), Err(WavFehler::Kanaele(0)));
    // 8. Kanal 5.
    let mut kan5 = wav_bauen(48000, 2, STEREO);
    kan5[22..24].copy_from_slice(&5u16.to_le_bytes());
    assert_eq!(dekodieren(&kan5), Err(WavFehler::Kanaele(5)));
    // 9. Rate null.
    let mut rate0 = wav_bauen(48000, 2, STEREO);
    rate0[24..28].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(dekodieren(&rate0), Err(WavFehler::RateNull));
    // 10. Kein fmt.
    let mut ohne_fmt = wav_bauen(48000, 2, STEREO);
    ohne_fmt[12..16].copy_from_slice(b"junk");
    assert_eq!(dekodieren(&ohne_fmt), Err(WavFehler::FormatFehlt));
}

#[test]
fn fehlender_oder_rissiger_datenchunk() {
    // data-Chunk ganz entfernt (nur fmt): 12 Kopf + 8 Chunk-Kopf + 16 fmt
    // = 36 Byte, RIFF-Feld = 36 - 8 = 28.
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&28u32.to_le_bytes());
    b.extend_from_slice(b"WAVE");
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&[1, 0, 2, 0]);
    b.extend_from_slice(&48000u32.to_le_bytes());
    b.extend_from_slice(&192000u32.to_le_bytes());
    b.extend_from_slice(&[4, 0]);
    b.extend_from_slice(&[16, 0]);
    assert_eq!(dekodieren(&b), Err(WavFehler::DatenFehlt));

    // Daten-Laenge kein Vielfaches von 4 (Stereo) -> SampleRiss.
    let mut riss = wav_bauen(48000, 2, &[1, 2, 3]);
    // data-Groesse (Offset 40) auf 6 Byte: 1,5 Rahmen Stereo.
    riss[40..44].copy_from_slice(&6u32.to_le_bytes());
    assert_eq!(dekodieren(&riss), Err(WavFehler::SampleRiss));
}

#[test]
fn spieler_zahlt_rahmen_und_meldet_fertig() {
    let b = wav_bauen(11025, 2, &[100, 200, 300, 400]);
    let w = dekodieren(&b).unwrap();
    let mut sp = Spieler::neu(&w);
    assert_eq!(sp.laenge(), 2);
    assert_eq!(sp.verbleibend(), 2);
    assert_eq!(sp.promille(), 0);
    assert_eq!(sp.naechster(), Some([100, 200]));
    assert_eq!(sp.promille(), 500);
    assert_eq!(sp.naechster(), Some([300, 400]));
    assert_eq!(sp.promille(), 1000);
    assert_eq!(sp.naechster(), None, "nach dem Ende nichts mehr");
    assert!(sp.ist_fertig(), "Fertig ist gemeldet");
    assert!(sp.naechster().is_none(), "bleibt fertig");
}

#[test]
fn spieler_sprung_zurueck_und_leeres_stueck() {
    let b = wav_bauen(48000, 1, &[7, 8, 9]);
    let w = dekodieren(&b).unwrap();
    let mut sp = Spieler::neu(&w);
    assert_eq!(sp.naechster(), Some([7, 7]));
    sp.sprung_an_den_anfang();
    assert_eq!(sp.promille(), 0);
    assert!(!sp.ist_fertig());
    assert_eq!(sp.naechster(), Some([7, 7]));

    // Leeres Stueck: sofort fertig, Promille 1000.
    let leer = wav_bauen(48000, 2, &[]);
    let wl = dekodieren(&leer).expect("leere Last ist gueltig");
    assert_eq!(wl.rahmen_zahl(), 0);
    let mut spl = Spieler::neu(&wl);
    assert_eq!(spl.promille(), 1000);
    assert!(spl.naechster().is_none());
    assert!(spl.ist_fertig());
}

#[test]
fn list_chunk_dazwischen_wird_uebersprungen() {
    let mut b = wav_bauen(48000, 2, STEREO);
    // LIST-Chunk (12 Byte) hinter fmt einfuegen, RIFF und data-Laengen anpassen.
    let mut listen = Vec::new();
    listen.extend_from_slice(b"LIST");
    listen.extend_from_slice(&4u32.to_le_bytes());
    listen.extend_from_slice(b"INFO");
    // Alles nach fmt (Offset 36) um listen verschieben.
    b.splice(36..36, listen.iter().copied());
    let new_riff = (b.len() - 8) as u32;
    b[4..8].copy_from_slice(&new_riff.to_le_bytes());
    let w = dekodieren(&b).expect("LIST stoert nicht");
    assert_eq!(w.samples.len(), 6);
    assert_eq!(w.rahmen(1), Some([3000, -4000]));
}

#[test]
fn spitze_bei_alle_still() {
    let b = wav_bauen(48000, 2, &[0, 0, 0, 0]);
    let w = dekodieren(&b).unwrap();
    assert_eq!(w.spitze(), 0);
}

/// Die echte Vorlage: `login.wav` (PCM16, Stereo, 48 kHz) — der Ton, der
/// nach dem Desktop-Login spielen soll (M3-7). Der Decoder muss eine
/// echte Aufnahme rahmenlos lesen: Kopf, Raster, Rahmenzahl, Spitze.
#[test]
fn echte_vorlage_login_wav() {
    let b = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/testfixtures/login.wav"
    ))
    .expect("login.wav im Repository (Vorlage aus .share/ross/export)");
    let w = dekodieren(&b).expect("Ross-dekodiert die Login-Vorlage");
    assert_eq!((w.rate, w.kanale), (48000, 2));
    assert_eq!(w.samples.len(), 921_600, "1.843.200 Daten-Byte / 2");
    assert_eq!(w.rahmen_zahl(), 460_800, "9,6 s bei 48 kHz");
    assert!(w.spitze() > 0, "die Aufnahme ist nicht still");
    // Der Spieler zählt Durchlauf und Ende — an einem echten Stueck.
    let mut sp = Spieler::neu(&w);
    assert_eq!(sp.laenge(), 460_800);
    let first = sp.naechster().expect("erster Rahmen");
    let _ = sp.naechster();
    assert_eq!(sp.promille(), 0);
    let _ = first;
}
