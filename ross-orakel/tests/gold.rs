//! Die Goldenen Tests des Ross-Orakels: jeder Fall ist eine Regel, die
//! ein echter Boot früher teuer beigebracht hat — jetzt als Vorhersage.

use ross_orakel::decoder::{self, Semantik};
use ross_orakel::einlass::{self, GastZustand, Regel};
use ross_orakel::gast::{self, Gebiet, Gebiete};

/// Der echte Demo-Gast (scripts/mkguest.py), als Zweitausdruck festgehalten.
const BLOB: &[u8] = include_bytes!("gast_blob.bin");

/// Das Fenster, wie der Kernel es legt: UC-Fenster, Bild dahinter.
fn gebiete() -> Gebiete {
    const BILD_ABSTAND: u64 = 2 * 0x20_0000;
    const BILD_GROESSE: u64 = 640 * 512 * 4;
    Gebiete {
        fenster: Gebiet {
            anfang: 0x1000_0000,
            groesse: 0x1000,
        },
        bild: Gebiet {
            anfang: 0x1000_0000 + BILD_ABSTAND,
            groesse: BILD_GROESSE,
        },
        // Ross legt die Bild-GPA in Schacht 5 (Offset 40) ab.
        vorbelegt: &[(40, 0x1000_0000 + BILD_ABSTAND)],
        // M6-3: die eigenen Seiten des Gasts — Ringe und Briefpuffer.
        daten: Some(Gebiet {
            anfang: 0x5C00,
            groesse: 0x1400,
        }),
        // M6-3b: das Geraetefenster (MMIO statt E/A) bei GERAET_BASIS.
        geraet: Some(Gebiet {
            anfang: 0xE000_0000,
            groesse: 0x240,
        }),
    }
}

// —————————————————————————— Decoder ——————————————————————————

#[test]
fn bewegung_und_felder() {
    // mov rsi, rdi — ModRM mit mod=3: RDI steht im reg-Feld (Quelle),
    // RSI im rm-Feld (Ziel).
    let b = decoder::dekode(&[0x48, 0x89, 0xFE]).unwrap();
    assert_eq!(b.laenge, 3);
    assert_eq!(b.reg, 7);
    assert_eq!(b.rm, 6);
    assert!(!b.ist_speicherzugriff());
    // mov r10, [rsi+40] — REX.R trägt R10 im reg-Feld, disp8.
    let b = decoder::dekode(&[0x4C, 0x8B, 0x56, 40]).unwrap();
    assert_eq!(b.laenge, 4);
    assert_eq!(b.reg, 10);
    assert_eq!(b.rm, 6);
    assert_eq!(b.disp, Some(40));
    assert!(b.ist_lesezugriff());
    // mov [r10], edx — rm=010 mit REX.B ist echtes [r10].
    let b = decoder::dekode(&[0x41, 0x89, 0x12]).unwrap();
    assert_eq!(b.rm, 10);
    assert!(b.schreibt_speicher());
    // mov [rdi], eax — mod=00 rm=111 ist RDI ohne Verdrängung, KEIN
    // disp32. Das ist die Lehre aus M6-2: die Falle ist rm=101.
    let b = decoder::dekode(&[0x89, 0x07]).unwrap();
    assert_eq!(b.laenge, 2);
    assert_eq!(b.disp, None);
    assert!(b.schreibt_speicher());
    // mov qword [rdi+8], imm32 — disp8 mit REX.W (Brotkrumen-Form).
    let b = decoder::dekode(&[0x48, 0xC7, 0x47, 0x08, 0x01, 0x00, 0x00, 0x00]).unwrap();
    assert_eq!(b.laenge, 8);
    assert_eq!(b.sofort, Some(1));
    // mov qword [rsi+0x60], 2 — dieselbe Lehre: disp8 ungleich Null ist
    // bei rip-Formen kein Anzeichen für einen Fehler.
    let b = decoder::dekode(&[0x48, 0xC7, 0x46, 0x60, 0x02, 0x00, 0x00, 0x00]).unwrap();
    assert_eq!(b.disp, Some(0x60));
    assert_eq!(b.laenge, 8);
    // lea rbx, [rip+disp32] — die disp32-Falle (rm=101, rip-relativ).
    let b = decoder::dekode(&[0x48, 0x8D, 0x1D, 0x0E, 0x01, 0x00, 0x00]).unwrap();
    assert_eq!(b.disp, Some(0x10E));
    // sub ecx, 1 — Gruppenform 83 /5 mit disploser Immediate.
    let b = decoder::dekode(&[0x83, 0xE9, 0x01]).unwrap();
    assert_eq!(b.gruppe, 5);
    assert_eq!(b.sofort, Some(1));
    // add r10, 4 — REX.W + 83 /0 auf R10.
    let b = decoder::dekode(&[0x49, 0x83, 0xC2, 0x04]).unwrap();
    assert_eq!(b.rm, 10);
    // jnz -12 — Vorzeichenbehaftete Kurzverschiebung.
    let b = decoder::dekode(&[0x75, 0xF4]).unwrap();
    assert_eq!(b.sofort, Some(-12));
    assert_eq!(b.semantik, Semantik::SprungBedingt("jcc"));
    // mov edx, 0xFF0000FF — Farb-Immediate.
    let b = decoder::dekode(&[0xBA, 0xFF, 0x00, 0x00, 0xFF]).unwrap();
    assert_eq!(b.sofort, Some(0xFF00_00FF));
    // hlt.
    let b = decoder::dekode(&[0xF4]).unwrap();
    assert_eq!(b.semantik, Semantik::Halt);
}

#[test]
fn ungueltiges_wird_erkannt() {
    // 0F 3E/3F: reserviert, nie gültig — die REX-Falle der Assembler.
    let b = decoder::dekode(&[0x0F, 0x3E]).unwrap();
    assert!(matches!(b.semantik, Semantik::Ungueltig(_)));
    // REX allein ist kein Befehl.
    assert!(decoder::dekode(&[0x4C]).is_none());
    assert!(decoder::dekode(&[0x48]).is_none());
    // FF /7 trägt keinen Befehl.
    let b = decoder::dekode(&[0xFF, 0xFF]).unwrap();
    assert!(matches!(b.semantik, Semantik::Ungueltig(_)));
    // C7 /2 (mov, aber falsche Gruppe).
    let b = decoder::dekode(&[0xC7, 0xD0, 0x01, 0x00, 0x00, 0x00]).unwrap();
    assert!(matches!(b.semantik, Semantik::Ungueltig(_)));
    // Segment-PUSH im Long Mode: #UD.
    let b = decoder::dekode(&[0x0E]).unwrap();
    assert!(matches!(b.semantik, Semantik::Ungueltig(_)));
    // Kontrollregister-Zugriff: im Gast #GP(0), kein Speicherzugriff.
    let b = decoder::dekode(&[0x0F, 0x23, 0xC0]).unwrap();
    assert!(matches!(b.semantik, Semantik::Ungueltig(_)));
    // Vektorbefehle gehören nicht zum Ross-Untersatz.
    let b = decoder::dekode(&[0x0F, 0x10, 0xC0]).unwrap();
    assert!(matches!(b.semantik, Semantik::Ungueltig(_)));
}

#[test]
fn ein_und_aus_kennen_ihre_formen() {
    // `out dx, eax` (EF) und `in eax, dx` (ED): ein Byte, kein ModRM,
    // kein Speicherzugriff (M6-3 — der Ton-Abschnitt lebt davon).
    let b = decoder::dekode(&[0xEF]).unwrap();
    assert_eq!(b.laenge, 1);
    assert!(matches!(b.semantik, Semantik::EinAus(false)));
    assert!(!b.ist_speicherzugriff());
    let b = decoder::dekode(&[0xED]).unwrap();
    assert_eq!(b.laenge, 1);
    assert!(matches!(b.semantik, Semantik::EinAus(true)));
    // Immediate-Port-Formen: 0xE4/0xE5 lesen, 0xE6/0xE7 schreiben, je
    // mit einem Byte Ports — die Länge muss stimmen, sonst entgleist die Folge.
    let b = decoder::dekode(&[0xE6, 0x61]).unwrap();
    assert_eq!(b.laenge, 2);
    assert_eq!(b.sofort, Some(0x61));
    assert!(matches!(b.semantik, Semantik::EinAus(false)));
    let b = decoder::dekode(&[0xE4, 0x99]).unwrap();
    assert_eq!(b.laenge, 2);
    assert!(matches!(b.semantik, Semantik::EinAus(true)));
    // String-Formen 0x6C–0x6F bleiben verboten — Ross hält REP nicht.
    for op in [0x6Cu8, 0x6D, 0x6E, 0x6F] {
        let b = decoder::dekode(&[op]).unwrap();
        assert!(
            matches!(b.semantik, Semantik::Ungueltig(_)),
            "{op:02X} erlaubt?"
        );
    }
}

#[test]
fn moffs_traegt_die_mmio_adresse() {
    // Die einzige erlaubte Form (M6-3b): `67 A1 <adr32>` — mov eax,[adr].
    let b = decoder::dekode(&[0x67, 0xA1, 0x00, 0x00, 0x00, 0xE0]).unwrap();
    assert_eq!(b.laenge, 6);
    assert_eq!(b.moffs, Some(0xE000_0000));
    assert!(b.ist_speicherzugriff());
    assert!(b.ist_lesezugriff());
    // `67 A3 <adr32>` — mov [adr],eax: dasselbe Feld, aber schreibend.
    let b = decoder::dekode(&[0x67, 0xA3, 0x04, 0x00, 0x00, 0xE0]).unwrap();
    assert_eq!(b.moffs, Some(0xE000_0004));
    assert!(b.schreibt_speicher());
    // Ohne 0x67 waere es movabs mit 8-Bit-Adresse — kein Gegenstueck im
    // Kernel (er beantwortet nur 4-Byte-Woerter): der Untersatz verwirft's.
    let b = decoder::dekode(&[0x48, 0xA1, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]).unwrap();
    assert!(
        matches!(b.semantik, Semantik::Ungueltig(_)),
        "movabs erlaubt?"
    );
    // Die Byteform (A0/A2) kennt Ross nicht.
    let b = decoder::dekode(&[0x67, 0xA2, 0x00, 0x00, 0x00, 0xE0]).unwrap();
    assert!(
        matches!(b.semantik, Semantik::Ungueltig(_)),
        "Byte-moffs erlaubt?"
    );
    // Und 0x67 vor einem ModRM-Befehl verschwaigt der Decoder nicht:
    // seine Adresse rechnet 64-Bit, die Form haette 32-Bit-Sinn.
    let b = decoder::dekode(&[0x67, 0x8B, 0x07]).unwrap();
    assert!(
        matches!(b.semantik, Semantik::Ungueltig(_)),
        "67 vor 8B erlaubt?"
    );
}

#[test]
fn kanonische_adressen() {
    assert!(decoder::kanonisch(0));
    assert!(decoder::kanonisch(0x0000_7FFF_FFFF_FFFF));
    assert!(decoder::kanonisch(0xFFFF_8000_0000_0000));
    assert!(decoder::kanonisch(0xFFFF_FFFF_FFFF_FFFF));
    assert!(!decoder::kanonisch(0x0000_8000_0000_0000));
    assert!(!decoder::kanonisch(0x0001_0000_0000_0000));
}

// ———————————————————————— Gast-Analyse ————————————————————————

#[test]
fn kleiner_blob_malt_und_haelt() {
    // mov r10, bild_anfang; mov edx, farbe; mov ecx, 4;
    // schleife: mov [r10], edx; add r10, 4; sub ecx, 1; jnz schleife; hlt
    let code = [
        0x49, 0xC7, 0xC2, 0x00, 0x40, 0x40, 0x10, // mov r10, 0x10404000 (REX.W+B!)
        0xBA, 0xFF, 0x00, 0x00, 0xFF, // mov edx, 0xFF0000FF
        0xB9, 0x04, 0x00, 0x00, 0x00, // mov ecx, 4
        0x41, 0x89, 0x12, // mov [r10], edx
        0x49, 0x83, 0xC2, 0x04, // add r10, 4
        0x83, 0xE9, 0x01, // sub ecx, 1
        0x75, 0xF4, // jnz -12
        0xF4, // hlt
    ];
    let geb = Gebiete {
        fenster: Gebiet {
            anfang: 0x1000_0000,
            groesse: 0x1000,
        },
        bild: Gebiet {
            anfang: 0x1040_4000,
            groesse: 0x1000,
        },
        vorbelegt: &[],
        daten: None,
        geraet: None,
    };
    let bericht = gast::analysiere(&code, geb);
    assert_eq!(bericht.gemalte_woerter, 4, "vier Wörter gemalt");
    assert!(bericht.lueckenlos);
    assert!(bericht.endet_mit_halt);
    assert!(
        bericht.sauber(),
        "keine Ereignisse: {:?}",
        bericht.ereignisse
    );
    assert_eq!(bericht.urteil(), "Gast malt und haelt");
}

#[test]
fn gestorbener_blob_wird_vorhergesagt() {
    // Der klassische M6-2-Fehler: ein voller 64-Bit-Zeiger auf eine
    // nicht-kanonische Adresse, dann der Schreibzug — der Tod durch
    // #GP(0), den wochenlang nur ein echter Boot zeigte.
    let code = [
        0x48, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00,
        0x00, // mov rax, 0x0000_8000_0000_0000
        0x49, 0x89, 0xFC, // mov r12, rdi (Registerkopie — erlaubt)
        0x89, 0x38, // mov [rax], edi — nicht kanonisch!
        0xF4,
    ];
    // Die Form selbst muss der Decoder kennen: zehn Byte, volles Immediate.
    let b = decoder::dekode(&code).unwrap();
    assert_eq!(b.laenge, 10);
    assert_eq!(b.sofort, Some(0x0000_8000_0000_0000_i64));
    let geb = Gebiete {
        fenster: Gebiet {
            anfang: 0x1000_0000,
            groesse: 0x1000,
        },
        bild: Gebiet {
            anfang: 0x1040_4000,
            groesse: 0x1000,
        },
        vorbelegt: &[],
        daten: None,
        geraet: None,
    };
    let bericht = gast::analysiere(&code, geb);
    let erster = bericht.ereignisse.als_slice().next().unwrap();
    assert!(
        matches!(
            erster,
            gast::Ereignis::NichtKanonisch {
                adresse: 0x8000_0000_0000,
                ..
            }
        ),
        "erwartet NichtKanonisch, fand {erster:?}"
    );
    assert_eq!(bericht.urteil(), "Gast stirbt: nicht-kanonische Adresse");
}

#[test]
fn echter_blob_malt_das_ganze_bild() {
    let bericht = gast::analysiere(BLOB, gebiete());
    // Der saubere Produkt-Blob liest nichts mehr außer dem Fenster:
    // keine Palette, kein Eigenes — die Farben stehen als Immediate drin.
    assert!(!bericht.palette_gelesen, "Blob liest noch die Palette");
    // Das ganze Bild wurde lückenlos gemalt: 640×512 Wörter.
    assert_eq!(
        bericht.gemalte_woerter,
        640 * 512,
        "Bild nicht ganz ausgemalt: {:?}",
        bericht.ereignisse.als_slice().next()
    );
    assert!(bericht.lueckenlos);
    // Der Gast bleibt im Herzschlag stehen — kein Tod, kein Absturz.
    let erster = bericht.ereignisse.als_slice().next().unwrap();
    assert!(
        matches!(erster, gast::Ereignis::Herzschleife { .. }),
        "erster Fund sollte Herzschleife sein, war {erster:?}"
    );
    assert_eq!(
        bericht.ereignisse.insgesamt, 1,
        "mehr als der Herzschlag: {:?}",
        bericht.ereignisse
    );
    assert_eq!(
        bericht.urteil(),
        "Gast malt, spricht zum Geraet und heartbeatet"
    );
    // Der Postkasten wurde bedient (Zauber und Takt, mehr als M6-2).
    assert!(bericht.fenster_woerter >= 14);
    // M6-3b: der Ton-Abschnitt haengt auf MMIO — 8 Lesezuege (1 Gerate-
    // merkmal, 6 used-Herolen, 1 Status-Ruecklesung), 26 Schreibzuege
    // (Handschlag, Ringe, Steuer, Tuer), 24 Woerter in die eigenen Seiten
    // (Ringe und Briefe) und 6 Lesezuege durch unbekannte used-Zeiger.
    // E/A tut der Blob keine mehr: die Ports sind leer.
    assert_eq!(bericht.io_ein, 0, "Blob tut noch E/A-Eingaben");
    assert_eq!(bericht.io_aus, 0, "Blob tut noch E/A-Ausgaben");
    assert_eq!(bericht.geraet_ein, 8, "falsche Zahl der Geraete-Lesungen");
    assert_eq!(
        bericht.geraet_aus, 26,
        "falsche Zahl der Geraete-Schreibungen"
    );
    assert_eq!(bericht.daten_woerter, 24, "Ringe/Briefe falsch geschrieben");
    assert_eq!(bericht.unbekannte_lese, 6, "used-Ablesungen fehlen");
}

// ———————————————————————— Einlass-Regeln ————————————————————————

/// Der Gast-Zustand, den Ross' eigener Füllplan schreibt (M6-1-Gold).
fn gold_zustand() -> GastZustand {
    GastZustand {
        cr0: 0x8001_0031,
        cr3: 0x1000,
        cr4: 0x2220,
        efer: 0xD01,
        rip: 0x2000,
        rsp: 0x9000,
        rflags: 2,
        idt_base: 0,
        gdt_base: 0x3000,
        ldtr_base: 0,
        tr_base: 0,
        cs: 0x8,
        cs_ar: 0xA09B,
        ss: 0x10,
        ss_ar: 0xC093,
        ds: 0,
        ds_ar: 0xC093,
        es: 0,
        es_ar: 0xC093,
        fs: 0,
        fs_ar: 0xC093,
        gs: 0,
        gs_ar: 0xC093,
        ldtr: 0,
        ldtr_ar: 0x10000,
        tr: 0x28,
        tr_ar: 0x8B,
        aktivitaet: 0,
        unterbrechbarkeit: 0,
        pin: 2,
        ..Default::default()
    }
}

#[test]
fn gold_zustand_laesst_sich_einlassen() {
    let funde = einlass::pruefe(&gold_zustand());
    let liste: Vec<_> = funde.als_slice().collect();
    assert!(liste.is_empty(), "unsauberer Gold-Zustand: {liste:?}");
}

#[test]
fn einlassregeln_fangen_jeden_fehler() {
    let mut z = gold_zustand();
    z.cr0 &= !1; // PE aus
    assert!(findet(&z, Regel::Cr0PeFehlt));
    let mut z = gold_zustand();
    z.cr4 &= !(1 << 5); // PAE aus, Paging an
    assert!(findet(&z, Regel::Cr4PaeFehlt));
    let mut z = gold_zustand();
    z.rip = 0x0000_8000_0000_0000;
    assert!(findet(&z, Regel::RipNichtKanonisch));
    let mut z = gold_zustand();
    z.efer = 0x1 << 10; // LMA ohne LME und PG
    assert!(findet(&z, Regel::EferLmaFalsch));
    let mut z = gold_zustand();
    z.cs_ar &= !(1 << 13); // CS.L fehlt im Long Mode
    assert!(findet(&z, Regel::CsLfehlt));
    let mut z = gold_zustand();
    z.cs_ar |= 1 << 14; // CS.D darf im Long Mode nicht stehen
    assert!(findet(&z, Regel::CsDfalsch));
    let mut z = gold_zustand();
    z.ss_ar |= 1 << 16; // SS unbenutzbar
    z.ss = 0;
    assert!(findet(&z, Regel::SsUnbenutzbar));
    let mut z = gold_zustand();
    z.ds = 0x10; // unbenutzbar mit Selektor
    z.ds_ar |= 1 << 16;
    assert!(findet(&z, Regel::SelektorBeiUnbenutzbar { register: 3 }));
    let mut z = gold_zustand();
    z.tr_ar = 0x10000; // TR unbenutzbar
    z.tr = 0;
    assert!(findet(&z, Regel::TrFehlt));
    let mut z = gold_zustand();
    z.rflags = 0;
    assert!(findet(&z, Regel::RflagsBit1));
    let mut z = gold_zustand();
    z.pin = 0;
    assert!(findet(&z, Regel::PinBit1));
    let mut z = gold_zustand();
    z.unterbrechbarkeit = (1 << 2) | (1 << 4);
    assert!(findet(&z, Regel::DoppelBlockierung));
    let mut z = gold_zustand();
    z.aktivitaet = 9;
    assert!(findet(&z, Regel::AktivitaetUngueltig));
}

fn findet(z: &GastZustand, regel: Regel) -> bool {
    einlass::pruefe(z)
        .als_slice()
        .any(|r| r.kennung() == regel.kennung())
}
