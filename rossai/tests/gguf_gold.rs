//! Goldproben des GGUF-Lesers (M4-1): ein selbstgebautes Mini-Bild mit
//! allen Wertarten, verschachtelten Listen und zwei Tensorzeilen — und
//! die Zusage des Lesers: **fremde Bytes erzeugen benannte Fehler, nie
//! ein Panic.** Dafuer werden Stutzen auf jeder Bytegrenze und ein
//! Bit-Fehlwurf ueber das ganze Bild gefahren.

use rossai::gguf::{lesen, GGUFehler, TensorInfo, Typ, Wert, MAGIE};

// ------------------------------------------------------------- Mini-Bau

fn u32_rein(d: &mut Vec<u8>, w: u32) {
    d.extend_from_slice(&w.to_le_bytes());
}

fn u64_rein(d: &mut Vec<u8>, w: u64) {
    d.extend_from_slice(&w.to_le_bytes());
}

fn str_rein(d: &mut Vec<u8>, t: &str) {
    u64_rein(d, t.len() as u64);
    d.extend_from_slice(t.as_bytes());
}

/// KV-Paar der Fassung 3 (Kennung 64 Bit breit).
fn paare3(d: &mut Vec<u8>, schluessel: &str, kennung: u64, wert: &[u8]) {
    str_rein(d, schluessel);
    u64_rein(d, kennung);
    d.extend_from_slice(wert);
}

/// KV-Paar der Fassung 2 (Kennung 32 Bit breit).
fn paare2(d: &mut Vec<u8>, schluessel: &str, kennung: u32, wert: &[u8]) {
    str_rein(d, schluessel);
    u32_rein(d, kennung);
    d.extend_from_slice(wert);
}

fn text_bytes(t: &str) -> Vec<u8> {
    let mut v = Vec::new();
    str_rein(&mut v, t);
    v
}

fn tensor_rein(d: &mut Vec<u8>, name: &str, form: &[u64], typ: u32, abweichung: u64) {
    str_rein(d, name);
    u32_rein(d, form.len() as u32);
    for achse in form {
        u64_rein(d, *achse);
    }
    u32_rein(d, typ);
    u64_rein(d, abweichung);
}

/// Das Standardbild: 19 Zahlenpaare (jede Wertart, Listen, verschachtelt)
/// und zwei Tensoren; der Datenblock traegt 64 Byte.
fn mini_bild() -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 2); // anzahl_tensor
    u64_rein(&mut d, 19); // anzahl_paare
    paare3(&mut d, "general.architecture", 8, &text_bytes("llama"));
    paare3(&mut d, "general.name", 8, &text_bytes("Ross-Mini"));
    paare3(&mut d, "llama.block_count", 4, &2u32.to_le_bytes());
    paare3(&mut d, "llama.embedding_length", 4, &4u32.to_le_bytes());
    paare3(&mut d, "general.alignment", 4, &32u32.to_le_bytes());
    paare3(&mut d, "probe.u8", 0, &[255]);
    paare3(&mut d, "probe.i8", 1, &[253]); // -3
    paare3(&mut d, "probe.u16", 2, &65535u16.to_le_bytes());
    paare3(&mut d, "probe.i16", 3, &(-2i16).to_le_bytes());
    paare3(&mut d, "probe.u32", 4, &40u32.to_le_bytes());
    paare3(&mut d, "probe.i32", 5, &(-4i32).to_le_bytes());
    paare3(&mut d, "probe.u64", 10, &41u64.to_le_bytes());
    paare3(&mut d, "probe.i64", 11, &(-5i64).to_le_bytes());
    paare3(&mut d, "probe.f32", 6, &1.5f32.to_le_bytes());
    paare3(&mut d, "probe.f64", 12, &(-2.25f64).to_le_bytes());
    paare3(&mut d, "probe.wahr", 7, &[1]);
    // tokens = Liste[String] mit drei Stuecken
    let mut tokens = Vec::new();
    u64_rein(&mut tokens, 8);
    u64_rein(&mut tokens, 3);
    tokens.extend_from_slice(&text_bytes("hallo"));
    tokens.extend_from_slice(&text_bytes("welt"));
    tokens.extend_from_slice(&text_bytes("<unbekannt>"));
    paare3(&mut d, "tokenizer.ggml.tokens", 9, &tokens);
    // scores = Liste[F32] mit zwei Stuecken
    let mut scores = Vec::new();
    u64_rein(&mut scores, 6);
    u64_rein(&mut scores, 2);
    scores.extend_from_slice(&1.0f32.to_le_bytes());
    scores.extend_from_slice(&(-2.5f32).to_le_bytes());
    paare3(&mut d, "tokenizer.ggml.scores", 9, &scores);
    // verschachtelt: Liste[Liste[U8]] mit [[1,2],[3]]
    let innen1 = {
        let mut v = Vec::new();
        u64_rein(&mut v, 0);
        u64_rein(&mut v, 2);
        v.extend_from_slice(&[1, 2]);
        v
    };
    let innen2 = {
        let mut v = Vec::new();
        u64_rein(&mut v, 0);
        u64_rein(&mut v, 1);
        v.extend_from_slice(&[3]);
        v
    };
    let mut genestet = Vec::new();
    u64_rein(&mut genestet, 9);
    u64_rein(&mut genestet, 2);
    genestet.extend_from_slice(&innen1);
    genestet.extend_from_slice(&innen2);
    paare3(&mut d, "probe.genestet", 9, &genestet);
    tensor_rein(&mut d, "token_embd.weight", &[4, 2], 2, 0); // Q4_0
    tensor_rein(&mut d, "output.weight", &[4, 2], 0, 32); // F32
                                                          // Kopfende auf 32 aufrunden, dann 64 Byte Datenblock.
    while d.len() % 32 != 0 {
        d.push(0);
    }
    d.extend_from_slice(&[7u8; 64]);
    d
}

// ---------------------------------------------------------------- Roundtrip

#[test]
fn roundtrip_liest_jede_wertart() {
    let bild = mini_bild();
    let kopf = lesen(&bild).expect("Mini-Bild muss lesbar sein");
    assert_eq!(kopf.fassung, 3);
    assert_eq!(kopf.text("general.architecture"), Some("llama"));
    assert_eq!(kopf.text("general.name"), Some("Ross-Mini"));
    assert_eq!(kopf.zahl("llama.block_count"), Some(2));
    assert_eq!(kopf.zahl("probe.u8"), Some(255));
    assert_eq!(kopf.zahl("probe.i8"), Some(-3));
    assert_eq!(kopf.zahl("probe.u16"), Some(65535));
    assert_eq!(kopf.zahl("probe.i16"), Some(-2));
    assert_eq!(kopf.zahl("probe.u32"), Some(40));
    assert_eq!(kopf.zahl("probe.i32"), Some(-4));
    assert_eq!(kopf.zahl("probe.u64"), Some(41));
    assert_eq!(kopf.zahl("probe.i64"), Some(-5));
    assert_eq!(kopf.finden("probe.f32"), Some(&Wert::F32(1.5)));
    assert_eq!(kopf.finden("probe.f64"), Some(&Wert::F64(-2.25)));
    assert_eq!(kopf.finden("probe.wahr"), Some(&Wert::Wahr(true)));
    // Die Fließkomma-Probe darf NaN-Nachbarschaft erfinden — Bits vergleichen.
    assert_eq!(Wert::F32(f32::NAN), Wert::F32(f32::NAN));

    let tokens = kopf.liste("tokenizer.ggml.tokens").expect("tokens");
    assert_eq!(
        tokens,
        &[
            Wert::Text("hallo".into()),
            Wert::Text("welt".into()),
            Wert::Text("<unbekannt>".into()),
        ]
    );
    let scores = kopf.liste("tokenizer.ggml.scores").expect("scores");
    assert_eq!(scores, &[Wert::F32(1.0), Wert::F32(-2.5)]);
    assert_eq!(
        kopf.finden("probe.genestet"),
        Some(&Wert::Liste(vec![
            Wert::Liste(vec![Wert::U8(1), Wert::U8(2)]),
            Wert::Liste(vec![Wert::U8(3)]),
        ]))
    );

    assert_eq!(
        kopf.tensoren,
        vec![
            TensorInfo {
                name: "token_embd.weight".into(),
                form: vec![4, 2],
                typ: Typ::Q4_0,
                abweichung: 0,
            },
            TensorInfo {
                name: "output.weight".into(),
                form: vec![4, 2],
                typ: Typ::F32,
                abweichung: 32,
            },
        ]
    );
    assert_eq!(kopf.ausrichtung, 32);
    assert_eq!(kopf.daten_anfang % 32, 0);
    assert_eq!(
        kopf.daten_anfang + 64,
        bild.len(),
        "Datenblock liegt voellig da"
    );
    assert_eq!(kopf.text("gibt.es.nicht"), None);
}

#[test]
fn unbekannte_schluessel_und_falsche_stelle_sind_lesbar() {
    // Die Helfer verwechseln nie Typ und Abwesenheit.
    let kopf = lesen(&mini_bild()).expect("Mini-Bild");
    assert_eq!(kopf.zahl("general.name"), None, "Text ist keine Zahl");
    assert_eq!(kopf.liste("general.name"), None, "Text ist keine Liste");
    assert_eq!(kopf.finden(""), None);
}

// ------------------------------------------------------- Unverwundbarkeit

#[test]
fn stutzen_erzeugt_nie_ein_panic() {
    let bild = mini_bild();
    let ganzer = lesen(&bild).expect("ganzes Bild");
    for ende in 0..bild.len() {
        let teilstueck = &bild[..ende];
        let ergebnis = lesen(teilstueck);
        if ende < ganzer.kopf_ende {
            // Innerhalb des Kopfes fehlt immer etwas — jeder Stutzen
            // muss einen benannten Fehler liefern.
            assert!(ergebnis.is_err(), "Stutzen bei {ende} musste fehlschlagen");
        }
    }
}

#[test]
fn bitfehlwurf_erzeugt_nie_ein_panic() {
    let bild = mini_bild();
    for stelle in 0..bild.len() {
        for maske in [0xFFu8, 0x80, 0x01] {
            let mut geaendert = bild.clone();
            geaendert[stelle] ^= maske;
            // Gleichgueltig ob Erfolg oder Fehler — nur ein Panic waere
            // ein Vertragsbruch.
            let _ = lesen(&geaendert);
        }
    }
}

// ----------------------------------------------------------- Strenge

#[test]
fn fremde_magie_und_fremde_fassung_sind_genannt() {
    assert_eq!(lesen(b""), Err(GGUFehler::Abgeschnitten));
    assert_eq!(lesen(b"GG"), Err(GGUFehler::Abgeschnitten));
    assert_eq!(
        lesen(b"XXXX\0\0\0\0\0\0\0\0\0\0\0\0"),
        Err(GGUFehler::FremdeMagie)
    );
    for fassung in [1u32, 4, u32::MAX] {
        let mut bild = mini_bild();
        u32_teil(&mut bild, 4, fassung);
        assert_eq!(lesen(&bild), Err(GGUFehler::FassungUnbekannt(fassung)));
    }
}

#[test]
fn uebertriebene_zahlen_schneiden_kurz_ab() {
    // n_kv und n_tensor auf u64::MAX: ohne Restrechnung waere das ein
    // Speicher- oder Endlosschleifen-Wagnis — hier ist es Abschneiden.
    for stelle in [8usize, 16] {
        let mut bild = mini_bild();
        u64_teil(&mut bild, stelle, u64::MAX);
        assert_eq!(lesen(&bild), Err(GGUFehler::Abgeschnitten), "bei {stelle}");
    }
}

#[test]
fn widersprueche_sind_benannt() {
    // Kopf mit einem Paar / einem Tensor zimmern und gezielt brechen.
    fn kopf_mit_tensor(tensor: &[u8], paare: u64) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(MAGIE);
        u32_rein(&mut d, 3);
        u64_rein(&mut d, 1);
        u64_rein(&mut d, paare);
        d.extend_from_slice(tensor);
        d
    }
    // Bool jenseits von 0/1.
    let mut paar = Vec::new();
    paare3(&mut paar, "x", 7, &[2]);
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0);
    u64_rein(&mut d, 1);
    d.extend_from_slice(&paar);
    assert_eq!(
        lesen(&d),
        Err(GGUFehler::Ungueltig("Wahrheitswert ist nicht 0 oder 1"))
    );

    // Kein UTF-8 in einer Zeichenkette.
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0);
    u64_rein(&mut d, 1);
    str_rein(&mut d, "\u{1}");
    d.truncate(d.len() - 1);
    d.push(0xFF); // Laenge 1, Byte 0xFF — kein UTF-8
    assert_eq!(
        lesen(&d),
        Err(GGUFehler::Ungueltig("Zeichenkette ist kein UTF-8"))
    );

    // Form ohne Achse / mit leerer Achse / unbekannter Typ.
    let mut t = Vec::new();
    t.extend_from_slice(&{
        let mut v = Vec::new();
        str_rein(&mut v, "x");
        u32_rein(&mut v, 0);
        v
    });
    assert_eq!(
        lesen(&kopf_mit_tensor(&t, 0)),
        Err(GGUFehler::Ungueltig(
            "Tensorform hat keine tragfahige Achsenzahl"
        ))
    );
    let mut t = Vec::new();
    str_rein(&mut t, "x");
    u32_rein(&mut t, 1);
    u64_rein(&mut t, 0);
    u32_rein(&mut t, 0);
    u64_rein(&mut t, 0);
    assert_eq!(
        lesen(&kopf_mit_tensor(&t, 0)),
        Err(GGUFehler::Ungueltig("Tensorform hat eine leere Achse"))
    );
    let mut t = Vec::new();
    str_rein(&mut t, "x");
    u32_rein(&mut t, 1);
    u64_rein(&mut t, 2);
    u32_rein(&mut t, 99);
    u64_rein(&mut t, 0);
    assert_eq!(
        lesen(&kopf_mit_tensor(&t, 0)),
        Err(GGUFehler::Ungueltig("Tensor-Typ ist unbekannt"))
    );
}

#[test]
fn verschachtelungs_tiefe_hat_eine_kappe() {
    // 20 Listen ineinander: bei Tiefe 16 ist Schluss — benannt, nicht
    // als Stapelumlauf.
    let mut wertteil = Vec::new();
    u64_rein(&mut wertteil, 0);
    u64_rein(&mut wertteil, 1);
    wertteil.push(7);
    for _ in 0..20 {
        let mut a = Vec::new();
        u64_rein(&mut a, 9);
        u64_rein(&mut a, 1);
        a.extend_from_slice(&wertteil);
        wertteil = a;
    }
    let mut paar = Vec::new();
    paare3(&mut paar, "tief", 9, &wertteil);
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0);
    u64_rein(&mut d, 1);
    d.extend_from_slice(&paar);
    assert_eq!(
        lesen(&d),
        Err(GGUFehler::Ungueltig("Liste ist zu tief verschachtelt"))
    );
}

#[test]
fn ausrichtung_streng_und_gerundet() {
    // general.alignment muss eine Zweierpotenz sein.
    let mut paar = Vec::new();
    paare3(&mut paar, "general.alignment", 4, &48u32.to_le_bytes());
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0);
    u64_rein(&mut d, 1);
    d.extend_from_slice(&paar);
    assert_eq!(
        lesen(&d),
        Err(GGUFehler::Ungueltig("Ausrichtung ist keine Zweierpotenz"))
    );
}

// -------------------------------------------------------------- Fassung 2

#[test]
fn fassung_2_liest_u32_kennungen() {
    // Fassung 2 fuehrt Kennungen 32 Bit breit — auch Listen-Elemente.
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 2);
    u64_rein(&mut d, 0);
    u64_rein(&mut d, 3);
    paare2(&mut d, "general.architecture", 8, &text_bytes("qwen2"));
    paare2(&mut d, "zahl", 4, &7u32.to_le_bytes());
    let mut liste = Vec::new();
    u32_rein(&mut liste, 5); // Elemente: I32
    u64_rein(&mut liste, 2);
    liste.extend_from_slice(&(-1i32).to_le_bytes());
    liste.extend_from_slice(&(-2i32).to_le_bytes());
    paare2(&mut d, "liste", 9, &liste);
    let kopf = lesen(&d).expect("Fassung-2-Bild");
    assert_eq!(kopf.fassung, 2);
    assert_eq!(kopf.text("general.architecture"), Some("qwen2"));
    assert_eq!(kopf.zahl("zahl"), Some(7));
    assert_eq!(
        kopf.liste("liste"),
        Some(&[Wert::I32(-1), Wert::I32(-2)][..])
    );
    assert_eq!(kopf.ausrichtung, 32, "ohne general.alignment: Sitte: 32");
}

// ------------------------------------------------------------ Bausteine

fn u32_teil(d: &mut [u8], stelle: usize, wert: u32) {
    d[stelle..stelle + 4].copy_from_slice(&wert.to_le_bytes());
}

fn u64_teil(d: &mut [u8], stelle: usize, wert: u64) {
    d[stelle..stelle + 8].copy_from_slice(&wert.to_le_bytes());
}

/// Gate-Fund F3: Die Byte-Deckung allein genuegt nicht — eine Liste
/// verwandelt ein Eingabebyte in einen 32-Byte-Wert. Ein Bild, das mehr
/// erklaert als der Wertetat traegt, wird benannt abgelehnt, ehe der
/// erste Wert allokiert ist.
#[test]
fn paare_ueber_dem_wertetat_werden_benannt_abgelehnt() {
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0); // keine Tensoren
    u64_rein(&mut d, 2_000_000); // ueber dem Etat (1 << 20)
    d.extend(std::iter::repeat_n(0u8, 2 << 20)); // ruhe deckt die Zahl
    assert_eq!(
        lesen(&d),
        Err(GGUFehler::Ungueltig(
            "Bild verspricht mehr Werte, als der Etat traegt"
        ))
    );
}

/// Dasselbe im Kleingedruckten: eine Liste, deren Elementzahl den
/// restlichen Etat sprengt, endet benannt — nicht alsAllocator-Tod.
#[test]
fn listen_ueber_dem_wertetat_enden_benannt() {
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0);
    u64_rein(&mut d, 1);
    let mut wert = Vec::new();
    u64_rein(&mut wert, 0); // Elementkennung u8
    u64_rein(&mut wert, 1_048_575); // so gross wie der ganze Etat
    wert.extend(std::iter::repeat_n(0u8, 1_048_575));
    paare3(&mut d, "probe.liste", 9, &wert);
    assert_eq!(
        lesen(&d),
        Err(GGUFehler::Ungueltig("Wertvorrat des Bildes ist erschopft"))
    );
}
