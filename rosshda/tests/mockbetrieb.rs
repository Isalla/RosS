//! Kompletter HDA-Betrieb gegen einen Zweit-Controller: der Mock baut
//! QEMUs `hw/audio/intel-hda.c` + `hda-codec.c` (Duplex-Codec, Variante
//! ohne Mixer) in Breite, Maske, Handler und Codec-Tabelle Zeile fuer
//! Zeile nach — trifft sich der Rust-Treiber mit ihm, sitzt das
//! Protokoll, nicht die Selbstbehauptung (docs/07: der Mock teilt JEDE
//! Treiberannahme, auch die unbequemen).
//!
//! Einzige dokumentierte Abweichungen — beide der Zeit geschuldet, die
//! es im Unit-Test nicht in echt gibt:
//!
//! 1. Jede 32-Bit-LESUNG der Wanduhr (0x30) rueckt sie um 24 000 Ticks
//!    fort (= ein Millisekunde-Takt).
//! 2. Jede 32-Bit-LESUNG eines LPIB-Registers ist ein Verzehrstakt und
//!    verbraucht 192 Byte (48 kHz * 16 Bit * 2 Kanaele), wie QEMU es in
//!    `intel_hda_xfer` tut, wenn der Null-Backend im Realtime-Takt zieht.
//!
//! Alle uebrigen Semantiken sind 1:1 uebernommen, auch die ueberraschen-
//! den: CORBRP.RST klebt, RIRBWP ist nur per RST-Bit zuruecksetzbar,
//! SRST loescht NICHT selbst (Handler schreibt 0x20000001), das
//! Verben-Zaehltor (RINTCNT@0x5A) blockiert die CORB-Abarbeitung bei 0,
//! TOR-Freigabe ist die LOESCH-Kante von RIRBSTS.IRQ, und
//! SET_PIN_WIDGET_CONTROL speichert NICHTS (GET liefert stets den
//! Tabellenwert der Emaigkeit).

use rosshda::treiber::{Geraet, Steuerwerk};
use rosshda::verb;
use rosshda::Fehler;
use std::alloc::{alloc_zeroed, Layout};

// ——— QEMU-Zahlen, dreifach verifiziert (Crate-Kopf) ———
const GCAP_WERT: u16 = 0x4401; // 64-Bit-faehig, 4 Eingaenge, 4 Ausgaenge
const DUPLEX_VID: u32 = 0x1af4_0021; // hda-duplex ohne Mixer (nomix)
const PCM_FORMATE: u32 = 0x0002_01fc; // 16 Bit, 16..96 kHz
const KORBB_RENK: u64 = 4;
const RIRB_RENK: u64 = 8;
const VERZEHR_B_MS: u32 = 192;

// ——— Handgreiflicher Verb-Weg am Mock (ohne Steuerwerk) ———

fn u16les(m: &mut MockGeraet, off: u32) -> u16 {
    m.reg_lesen16(off)
}
fn u8les(m: &mut MockGeraet, off: u32) -> u8 {
    m.reg_lesen8(off)
}

/// Ein Verb direkt in den CORB legen und den Griff auf CORBWP ausloesen —
/// genau das, was der Treiber tut; der Mock verarbeitet synchron.
fn korb_legen(m: &mut MockGeraet, wp: u16, verb_wort: u32) {
    let basis = m.korb_basis();
    let adr = basis + u64::from(wp & 0xff) * KORBB_RENK;
    m.phys_schreiben(adr, &verb_wort.to_le_bytes());
    m.reg_schreiben16(0x48, wp & 0xff);
}

#[test]
fn verb_kodierung_gold() {
    // GET_PARAMETER (12/8): cad 2, nid 5, Verb 0xF00, Payload 0x09.
    let w = verb::wort(2, 5, verb::VB_PARAMETER, u16::from(verb::PAR_WIDGET_CAP));
    assert_eq!(w, 0x205f_0009);
    assert_eq!(verb::zerlege(w), (2, 5, 0xf00, 0x0009));

    // SET_STREAM_FORMAT (4/16): das ganze Formatwort ist Payload.
    let f = verb::wort(0, 2, verb::VB_SET_FORMAT, 0x4011);
    assert_eq!(f, 0x0022_4011);
    assert_eq!(verb::zerlege(f), (0, 2, 0x200, 0x4011));

    // SET_CHANNEL_STREAMID (12/8): Tag 3, Kanal 0 -> Payload 0x30.
    let k = verb::wort(0, 2, verb::VB_SET_CONV, 3 << 4);
    assert_eq!(k, 0x0027_0630);
    assert_eq!(verb::zerlege(k), (0, 2, 0x706, 0x0030));
}

#[test]
fn formatwort_gold() {
    // Ross-Standard 48 kHz/16 Bit/Stereo == 0x0011; 44.1-kHz-Familie
    // setzt Bit 14 (QEMU-Layout, dreifach verifiziert).
    assert_eq!(verb::standard_format().wort(), 0x0011);
    let f44 = verb::Format {
        grund_44k: true,
        breite_code: 1,
        kanale: 2,
    };
    assert_eq!(f44.wort(), 0x4011);
}

#[test]
fn korring_tor_und_dma_pforte() {
    let mut m = MockGeraet::neu();
    m.gctl_crst_an();
    let ring = m.seite_allozieren().unwrap();
    m.reg_schreiben(0x40, ring as u32 & 0xffff_ff80);
    m.reg_schreiben(0x44, (ring >> 32) as u32);
    m.reg_schreiben(0x50, (ring + 0x400) as u32 & 0xffff_ff80);
    m.reg_schreiben(0x54, (ring >> 32) as u32);
    m.reg_schreiben8(0x5c, 0x03); // RINT_EN + DMA_EN
    m.reg_schreiben8(0x4c, 0x02); // CORB RUN

    // Tor zu (RINTCNT=0): QEMU bearbeitet KEIN Verb, RP bleibt stehen.
    let vid_verb = verb::wort(0, 0, verb::VB_PARAMETER, u16::from(verb::PAR_VENDOR));
    korb_legen(&mut m, 1, vid_verb);
    assert_eq!(u16les(&mut m, 0x4a) & 0xff, 0, "RP muss bei Tor 0 stehen");
    assert_eq!(u16les(&mut m, 0x58) & 0xff, 0, "keine Antwort bei Tor 0");

    // Tor auf 1 — ohne Handler triggert der Schreib NIEHTS (QEMU hat fuer
    // 0x5A keinen Handler); erst der naechste CORBWP-Griff aearbeitet.
    m.reg_schreiben16(0x5a, 1);
    assert_eq!(u16les(&mut m, 0x4a) & 0xff, 0);
    korb_legen(&mut m, 1, vid_verb); // gleicher Wert, gleiche Kante
    assert_eq!(u16les(&mut m, 0x4a) & 0xff, 1, "RP ist nachgezogen");
    assert_eq!(u16les(&mut m, 0x58) & 0xff, 1, "RIRB-WP hochgezaehlt");
    assert_eq!(u8les(&mut m, 0x5d) & 1, 1, "IRQ-Bit bei vollem Tor");

    // Antwort abholen und Tor per LOESCH-Kante freigeben (QEMU-Handler).
    let mut b = [0u8; 4];
    m.phys_lesen(ring + 0x400 + 8, &mut b);
    assert_eq!(u32::from_le_bytes(b), DUPLEX_VID);
    m.reg_schreiben8(0x5d, 0x01);
    assert_eq!(u8les(&mut m, 0x5d) & 1, 0);

    // DMA aus: Antwort wird verworfen (QEMU `intel_hda_response`).
    m.reg_schreiben8(0x5c, 0x01); // RINT_EN an, DMA_EN aus
    korb_legen(&mut m, 2, vid_verb);
    assert_eq!(u16les(&mut m, 0x4a) & 0xff, 2, "Verb abgearbeitet");
    assert_eq!(u16les(&mut m, 0x58) & 0xff, 1, "Antwort verworfen");
}

#[test]
fn anschalten_auf_duplex() {
    let m = MockGeraet::neu();
    let mut s = Steuerwerk::anschalten(m).expect("HDA-Steuerwerk faehrt hoch");
    let b = &s.befund;
    assert_eq!(b.gcap, GCAP_WERT);
    assert_eq!((b.einlaeufe, b.auslaeufe), (4, 4));
    assert_eq!(b.maj, 1);
    assert_eq!(b.cad, 0);
    assert_eq!((b.hersteller, b.geraet), (0x1af4, 0x0021));
    assert_eq!(b.funktion, 1);
    assert_eq!(b.widget_zahl, 5);
    assert_eq!(b.dac, 2);
    assert_eq!(b.pin, Some(3));
    assert_eq!(b.pin_typ, 0); // AC_JACK_LINE_OUT
                              // Der gewaehlte Strom sitzt hinter allen Eingaengen.
    assert_eq!(s.kuppe().stroeme[4].ctl & 0x2000_0000, 0); // noch kein FIFO-Ready
}

#[test]
fn wiedergabe_rollt_und_umlaeuft() {
    let m = MockGeraet::neu();
    let mut s = Steuerwerk::anschalten(m).expect("hochgefahren");
    s.wiedergabe_starten(|_p| {})
        .expect("Wiedergabe ruestet und startet");
    // Nach dem Ruesten: Strom-Reset war da, FIFO-Ready klebt als Bit 29
    // (QEMU-Handler 0x20000001, Bit ausserhalb der Schreibmaske).
    assert_ne!(s.kuppe().stroeme[4].ctl & 0x2000_0000, 0);
    assert_eq!(s.kuppe().stroeme[4].fmt, 0x0011);
    assert_eq!(s.kuppe().stroeme[4].bdl_len, 4096);
    assert_eq!(s.kuppe().stroeme[4].bdl_flaggen, 1);
    assert!(s.kuppe().dac_laeuft, "DAC ist an Tag 3 gebunden");

    // Pumpen, bis der RING umlaeuft: 4096 B / 192 B je Takt ~ 22 Akte.
    let mut maxi = 0u32;
    let mut umlauf = 0u32;
    for _ in 0..40 {
        let stand = s.pumpe(|_p| {}).expect("pumpt");
        maxi = u32::max(maxi, stand.lpib);
        umlauf = stand.umlaeufe;
        if umlauf >= 1 {
            break;
        }
    }
    assert!(maxi > 0, "LPIB muss vorruecken");
    assert!(umlauf >= 1, "Umlauf nach >= 4096 B Verbrauch");
    let stand = s.pumpe(|_p| {}).expect("pumpt weiter");
    assert!(stand.position > 0 || stand.lpib > 0, "Positionsspur laeuft");
    // Umlauf mit IOC-Flagge im Reserverwort -> QEMU zendet BCLE (Bit 26).
    assert_ne!(s.kuppe().stroeme[4].ctl & (1 << 26), 0, "BCLE nach Umlauf");
    assert!(s.kuppe().pos_geschrieben, "Positions-Puffer beschrieben");

    // Stopp: RUN sinkt, der DAC wird abgekoppelt, der Verbrauch friert.
    s.wiedergabe_stoppen();
    assert!(!s.kuppe().dac_laeuft, "Strom-Aus loest die Codec-Bindung");
    let a = s.kuppe().stroeme[4].lpib;
    let _ = s.kuppe().reg_lesen(0x100 + 0x04);
    assert_eq!(s.kuppe().stroeme[4].lpib, a, "nach Stopp kein Verzehr");
}

#[test]
fn toter_codec_meldet_kein_codec() {
    let mut m = MockGeraet::neu();
    m.antwort_klemmt = true;
    let e = match Steuerwerk::anschalten(m) {
        Ok(_) => panic!("toter Bus darf nicht durchkommen"),
        Err(e) => e,
    };
    assert!(matches!(e, Fehler::KeinCodec), "{e:?}");
}

#[test]
fn vergessenes_tag_bricht_benannt() {
    let mut m = MockGeraet::neu();
    m.vergisst_stream_tags = true;
    let mut s = Steuerwerk::anschalten(m).expect("hochgefahren");
    let e = match s.wiedergabe_starten(|_p| {}) {
        Ok(_) => panic!("vergessenes Tag darf nicht durchgehen"),
        Err(e) => e,
    };
    assert!(
        matches!(e, Fehler::KonvektionFalsch { erwartet, gefunden } if erwartet == 0x30 && gefunden == 0),
        "{e:?}"
    );
}

#[test]
fn nadel_praetzt_wie_bei_qemu() {
    // QEMU speichert SET_PIN_WIDGET_CONTROL nicht; GET liefert den
    // Tabellenwert (OUT-Pin: 0x40 ab Werk). Ross' Ruecklese-Check ist
    // damit auf QEMU wahr, aber NICHT bewiesen — die Lektion in docs/07.
    let mut m = MockGeraet::neu();
    m.gctl_crst_an();
    let ring = m.seite_allozieren().unwrap();
    m.reg_schreiben(0x40, ring as u32 & 0xffff_ff80);
    m.reg_schreiben(0x44, (ring >> 32) as u32);
    m.reg_schreiben(0x50, (ring + 0x400) as u32 & 0xffff_ff80);
    m.reg_schreiben(0x54, (ring >> 32) as u32);
    m.reg_schreiben8(0x5c, 0x03);
    m.reg_schreiben8(0x4c, 0x02);
    m.reg_schreiben16(0x5a, 1);
    // SET_PIN_CTL mit einem value, der NICHT dem presetzwert entspricht.
    korb_legen(&mut m, 1, verb::wort(0, 3, verb::VB_SET_PIN_CTL, 0x00));
    // Tor per IRQ-Loeschung freigeben, sonst wartet Verb 2 hinter RINTCNT=1.
    m.reg_schreiben8(0x5d, 0x01);
    korb_legen(&mut m, 2, verb::wort(0, 3, verb::VB_GET_PIN_CTL, 0));
    let mut b = [0u8; 4];
    m.phys_lesen(ring + 0x400 + 16, &mut b);
    assert_eq!(u32::from_le_bytes(b), 0x40, "GET bleibt beim Tabellenwert");
}

#[test]
fn crst_kaelte_setzt_alles() {
    let m = MockGeraet::neu();
    let mut s = Steuerwerk::anschalten(m).expect("hochgefahren");
    {
        let m = s.kuppe();
        m.reg_schreiben(0x08, 0); // CRST-Fall: QEMU-Kaelteresamtheit
        assert_eq!(m.corb_wp, 0);
        assert_eq!(m.corb_rp, 0);
        assert_eq!(m.rirb_wp, 0);
        assert_eq!(u16les(m, 0x00), GCAP_WERT, "GCAP ist read-only");
        assert!(!m.dac_laeuft);
        assert_eq!(m.stroeme[4].ctl, 0);
    }
    // Zweites Anschalten im selben Boot: der Treiber muss erneut
    // durchkommen (der Fall auf Null war vollstaendig).
    let s2 = Steuerwerk::anschalten(s.geraet_zurueck()).expect("zweiter Anlauf");
    assert_eq!(s2.befund.dac, 2);
}

// =========================================================================
// Der Mock: QEMUs intel-hda.c als Zweitimplementierung
// =========================================================================

/// Ein Strom (Registerblock bei 0x80 + idx*0x20), wie QEMUs IntelHDAStream.
#[derive(Clone, Copy, Default)]
struct Strom {
    ctl: u32,
    lpib: u32,
    cbl: u32,
    lvi: u16,
    fmt: u16,
    bdlp: u64,
    laeuft: bool,
    /// Aufgeloester BDL-Eintrag 0 (LVI=0): `parse_bdl` liest 16 Byte —
    /// adr u64 bei +0 (OHNE Bit-0-Maske!), len u32 bei +8, flaggen u32
    /// bei +12.
    bdl_adr: u64,
    bdl_len: u32,
    bdl_flaggen: u32,
}

/// QEMU-treuer Zweit-Controller. Felder sind testzugreiflich (crate-intern).
pub struct MockGeraet {
    // ——— globale Register (Resetwerte: null) ———
    gctl: u32,
    corb_lbase: u32,
    corb_ubase: u32,
    corb_wp: u16,
    corb_rp: u16, // Bit 15 klebt — kein Handler (QEMU regtab)
    corb_ctl: u8,
    rirb_lbase: u32,
    rirb_ubase: u32,
    rirb_wp: u16,
    rirb_ctl: u8,
    rirb_sts: u8,
    rirb_cnt: u16, // RINTCNT @ 0x5A, Maske 0xff
    rirb_count: u16,
    dp_lbase: u32,
    dp_ubase: u32,
    wallclk: u32,

    // ——— Stroeme: 0..3 Eingang, 4..7 Ausgang (QEMU regtab) ———
    stroeme: [Strom; 8],
    /// QEMU `running_real[output][tag]` — laufende Controller-Stroeme.
    real: [[bool; 16]; 2],

    // ——— Duplex-Codec ohne Mixer (NIDs 0..5) ———
    dac_tag: u8,
    dac_kanal: u8,
    dac_fmt: u16,
    dac_laeuft: bool,
    adc_tag: u8,
    adc_kanal: u8,

    // ——— Fehlerlagen-Schalter ———
    /// Kein Codec antwortet (toter Bus).
    pub antwort_klemmt: bool,
    /// GET_CONV antwortet 0, obwohl SET_CONV ankam (Caprice-Hardware).
    pub vergisst_stream_tags: bool,

    // ——— Beweis-Spur ———
    pub pos_geschrieben: bool,
    seiten: Vec<u64>,
}

impl MockGeraet {
    pub fn neu() -> Self {
        MockGeraet {
            gctl: 0,
            corb_lbase: 0,
            corb_ubase: 0,
            corb_wp: 0,
            corb_rp: 0,
            corb_ctl: 0,
            rirb_lbase: 0,
            rirb_ubase: 0,
            rirb_wp: 0,
            rirb_ctl: 0,
            rirb_sts: 0,
            rirb_cnt: 0,
            rirb_count: 0,
            dp_lbase: 0,
            dp_ubase: 0,
            wallclk: 0,
            stroeme: [Strom::default(); 8],
            real: [[false; 16]; 2],
            dac_tag: 0,
            dac_kanal: 0,
            dac_fmt: 0,
            dac_laeuft: false,
            adc_tag: 0,
            adc_kanal: 0,
            antwort_klemmt: false,
            vergisst_stream_tags: false,
            pos_geschrieben: false,
            seiten: Vec::new(),
        }
    }

    /// CRST hissen (der Treiber macht das mit Null-dann-Eins-Zyklus).
    pub fn gctl_crst_an(&mut self) {
        self.reg_schreiben(0x08, 1);
    }

    pub fn korb_basis(&self) -> u64 {
        u64::from(self.corb_ubase) << 32 | u64::from(self.corb_lbase & 0xffff_ff80)
    }

    fn rirb_basis(&self) -> u64 {
        u64::from(self.rirb_ubase) << 32 | u64::from(self.rirb_lbase & 0xffff_ff80)
    }

    fn les_u32(&self, adr: u64) -> u32 {
        let mut b = [0u8; 4];
        unsafe {
            b.copy_from_slice(core::slice::from_raw_parts(adr as *const u8, 4));
        }
        u32::from_le_bytes(b)
    }

    fn schl_u32(&mut self, adr: u64, wert: u32) {
        unsafe {
            core::slice::from_raw_parts_mut(adr as *mut u8, 4).copy_from_slice(&wert.to_le_bytes());
        }
    }

    // ——— CORB-Abarbeitung (QEMU `intel_hda_corb_run`) ———
    fn corb_schub(&mut self) {
        loop {
            if self.corb_ctl & 0x02 == 0 {
                return; // RUN aus
            }
            if (self.corb_rp & 0xff) == self.corb_wp & 0xff {
                return; // Ring leer
            }
            if self.rirb_count == self.rirb_cnt & 0xff {
                return; // Zaehltor voll — QEMU pausiert still
            }
            let rp = (self.corb_rp + 1) & 0xff;
            let w = self.les_u32(self.korb_basis() + u64::from(rp) * KORBB_RENK);
            self.corb_rp = (self.corb_rp & 0x8000) | rp;
            self.sende(w);
        }
    }

    /// QEMU `intel_hda_send_command` + Codec + `intel_hda_response`.
    fn sende(&mut self, w: u32) {
        if w & (1 << 27) != 0 {
            return; // indirekte Adresse — QEMU verwirft still
        }
        let cad = ((w >> 28) & 0xf) as u8;
        let nid = ((w >> 20) & 0x7f) as u8;
        if cad != 0 || self.antwort_klemmt {
            return; // nur ein Codec an Cadenz 0; sonst: keine Antwort
        }
        let antwort = self.codec(nid, w & 0xfffff);
        if self.rirb_ctl & 0x02 == 0 {
            return; // RIRB-DMA aus: Antwort verworfen
        }
        let wp = (self.rirb_wp + 1) & 0xff;
        let stelle = self.rirb_basis() + u64::from(wp) * RIRB_RENK;
        self.schl_u32(stelle, antwort);
        self.schl_u32(stelle + 4, u32::from(cad)); // ex: solicited, cad
        self.rirb_wp = wp;
        self.rirb_count += 1;
        let voll = self.rirb_count == self.rirb_cnt & 0xff;
        let leer = (self.corb_rp & 0xff) == self.corb_wp & 0xff;
        if (voll || leer) && self.rirb_ctl & 0x01 != 0 {
            self.rirb_sts |= 0x01;
        }
    }

    /// Der Duplex-Codec (nomix): QEMUs `hda_audio_command` mit der
    /// 12/8-gegen-4/16-Weiche; alles Unbekannte antwortet 0 (`fail:`).
    fn codec(&mut self, nid: u8, unter: u32) -> u32 {
        let (v, payload) = if unter & 0x70000 == 0x70000 {
            ((unter >> 8) & 0xfff, (unter & 0xff) as u16)
        } else {
            ((unter >> 8) & 0xf00, unter as u16)
        };
        if v == 0xf00 {
            return self.parameter(nid, payload as u8);
        }
        match (nid, v) {
            (1..=5, 0x705) => 0, // SET_POWER_STATE: Antwort 0
            (2, 0x200) => {
                // SET_STREAM_FORMAT
                self.dac_fmt = payload;
                0
            }
            (4, 0x200) => 0, // ADC-Format — hier ungespeichert (nutzt keiner)
            (2, 0x706) => {
                // SET_CHANNEL_STREAMID: merkt Tag/Kanal, bindet neu.
                self.dac_tag = ((payload >> 4) & 0xf) as u8;
                self.dac_kanal = (payload & 0xf) as u8;
                self.dac_laeuft = self.real[1][usize::from(self.dac_tag)];
                0
            }
            (4, 0x706) => {
                self.adc_tag = ((payload >> 4) & 0xf) as u8;
                self.adc_kanal = (payload & 0xf) as u8;
                0
            }
            (2, 0xf06) => {
                if self.vergisst_stream_tags {
                    0
                } else {
                    u32::from(self.dac_tag) << 4 | u32::from(self.dac_kanal)
                }
            }
            (4, 0xf06) => u32::from(self.adc_tag) << 4 | u32::from(self.adc_kanal),
            // QEMU speichert PIN_CTL nicht — GET liefert den Tabellenwert.
            (3, 0x707) | (5, 0x707) => 0,
            (3, 0xf07) => 0x40,           // AC_PINCTL_OUT_EN ab Werk
            (5, 0xf07) => 0x20,           // AC_PINCTL_IN_EN ab Werk
            (3, 0xf1c) => 0x0000_4010,    // Line-Out, gruen, Complex-Port
            (5, 0xf1c) => 0x0080_5020,    // Line-In, rot
            (1..=5, 0xf01) => DUPLEX_VID, // GET_SUBSYSTEM_ID (iid)
            _ => 0,
        }
    }

    /// Parametertabelle aus `hda-codec-common.h` (common_params_*_ +
    /// duplex_params_*), nomix-Variante: AMP-Caps sind 0.
    fn parameter(&self, nid: u8, par: u8) -> u32 {
        match (nid, par) {
            (0, 0x00) | (0, 0x01) => DUPLEX_VID,
            (0, 0x02) => 0x0010_0101,
            (0, 0x04) => 0x0001_0001,
            (1, 0x05) => 0x01, // AC_GRP_AUDIO_FUNCTION
            (1, 0x01) => DUPLEX_VID,
            (1, 0x04) => 0x0002_0004,
            (1, 0x0a) => PCM_FORMATE,
            (1, 0x0b) => 0x01,
            (1, 0x08) => 0x0000_0808, // AC_PAR_AUDIO_FG_CAP
            (2, 0x09) => 0x0000_001d, // Audio-Out, Stereo, Amp/Fmt-OvrD
            (2, 0x0a) => PCM_FORMATE,
            (2, 0x0b) => 0x01,
            (2, 0x11) | (2, 0x12) => 0, // AMP-Caps: nomix == 0
            (3, 0x09) => 0x0040_0101,   // Pin + Conn-List + Stereo
            (3, 0x0c) => 0x0000_0010,   // PIN_CAP: OUT
            (3, 0x0e) => 0x0000_0001,   // CONNLIST_LEN
            (4, 0x09) => 0x0010_011b,   // Audio-In
            (4, 0x0a) => PCM_FORMATE,
            (4, 0x0b) => 0x01,
            (4, 0x0e) => 0x0000_0001,
            (5, 0x09) => 0x0040_0001, // Pin, Stereo
            (5, 0x0c) => 0x0000_0020, // PIN_CAP: IN
            _ => 0,
        }
    }

    // ——— Stream-Handler (QEMU `set_st_ctl` + `parse_bdl`) ———
    fn schreibe_strom_ctl(&mut self, idx: usize, wert: u32) {
        let alt = self.stroeme[idx].ctl;
        let mut ctl = (alt & !0x1cff_001f) | (wert & 0x1cff_001f);
        if ctl & 0x01 != 0 {
            // SRST: QEMU schreibt FIFO-Ready (Bit 29) + SRST, sonst nichts.
            ctl = 0x20 << 24 | 0x01;
        }
        self.stroeme[idx].ctl = ctl;
        if (ctl & 0x02) != (alt & 0x02) {
            let tag = usize::try_from((ctl >> 20) & 0xf).unwrap_or(0);
            let ausgang = idx >= 4;
            self.real[usize::from(ausgang)][tag] = ctl & 0x02 != 0;
            if ctl & 0x02 != 0 {
                self.parse_bdl(idx);
            }
            self.stroeme[idx].laeuft = ctl & 0x02 != 0;
            self.teile_strom_mit(ausgang);
        }
    }

    fn parse_bdl(&mut self, idx: usize) {
        let st = &mut self.stroeme[idx];
        let e = st.bdlp;
        let niedere = u64::from(les_u32_fremd(e));
        let hoehere = u64::from(les_u32_fremd(e + 4)) << 32;
        st.bdl_adr = niedere | hoehere; // QEMU maskiert Bit 0 NICHT
        st.bdl_len = les_u32_fremd(e + 8);
        st.bdl_flaggen = les_u32_fremd(e + 12);
        st.lpib = 0;
    }

    /// QEMU `intel_hda_notify_codecs`: Codec-Stroeme folgen der
    /// Controller-Realitaet ueber das Stream-Tag.
    fn teile_strom_mit(&mut self, ausgang: bool) {
        if ausgang {
            self.dac_laeuft = self.real[1][usize::from(self.dac_tag)];
        } else {
            // Eingangsstroeme bewegen hier nichts (M2: nur Wiedergabe).
        }
    }

    /// Ein LPIB-LESUNG ist im Mock ein Verzehrstakt (QEMU: Null-Backend
    /// zieht in Echtzeit). Wandert ueber den BDL-Eintrag, umlaufend.
    fn takt_verzehr(&mut self, idx: usize) {
        let (laufte, gebunden) = (
            self.stroeme[idx].laeuft && self.stroeme[idx].bdl_len > 0,
            idx < 4 || self.dac_laeuft,
        );
        if !(laufte && gebunden) {
            return;
        }
        let st = &mut self.stroeme[idx];
        st.lpib = st.lpib.saturating_add(VERZEHR_B_MS);
        if st.lpib >= st.bdl_len {
            // QEMU: Eintrag voll, IOC-Flagge (Reserve wort bei +12) setzt
            // BCLE, Ring von vorn, lpib auf Null.
            if st.bdl_flaggen & 1 != 0 {
                st.ctl |= 1 << 26;
            }
            st.lpib = 0;
        }
        let lpib = st.lpib;
        if self.dp_lbase & 1 != 0 {
            let pos = u64::from(self.dp_ubase) << 32 | u64::from(self.dp_lbase & 0xffff_ff80);
            self.schl_u32(pos + u64::try_from(idx).unwrap() * 8, lpib);
            self.pos_geschrieben = true;
        }
    }

    /// Kaelteresamtheit beim CRST-Fall (QEMU-Geraet-Reset).
    fn kaelte_reset(&mut self) {
        self.corb_lbase = 0;
        self.corb_ubase = 0;
        self.corb_wp = 0;
        self.corb_rp = 0;
        self.corb_ctl = 0;
        self.rirb_lbase = 0;
        self.rirb_ubase = 0;
        self.rirb_wp = 0;
        self.rirb_ctl = 0;
        self.rirb_sts = 0;
        self.rirb_cnt = 0;
        self.rirb_count = 0;
        self.dp_lbase = 0;
        self.dp_ubase = 0;
        self.stroeme = [Strom::default(); 8];
        self.real = [[false; 16]; 2];
        self.dac_tag = 0;
        self.dac_kanal = 0;
        self.dac_fmt = 0;
        self.dac_laeuft = false;
        self.adc_tag = 0;
        self.adc_kanal = 0;
    }
}

fn les_u32_fremd(adr: u64) -> u32 {
    let mut b = [0u8; 4];
    unsafe {
        b.copy_from_slice(core::slice::from_raw_parts(adr as *const u8, 4));
    }
    u32::from_le_bytes(b)
}

impl Drop for MockGeraet {
    fn drop(&mut self) {
        let layout = Layout::from_size_align(4096, 4096).expect("Layout");
        for &p in &self.seiten {
            unsafe { std::alloc::dealloc(p as *mut u8, layout) };
        }
    }
}

// ——— Die Treiber-Naht: Breite fuer Breite, Maske fuer Maske ———

impl Geraet for MockGeraet {
    fn reg_lesen8(&mut self, off: u32) -> u8 {
        match off {
            0x03 => 1,           // VMAJ
            0x0e => 0,           // STATESTS: QEMU meldet keine Praenz
            0x4d => 0,           // CORBSTS
            0x4e | 0x5e => 0x42, // CORB/RIRB-SIZE (nur lesbar)
            0x5d => self.rirb_sts,
            o if (0x80..0x180).contains(&o) && (o & 0x1c) == 0x00 && (o & 3) == 3 => {
                let idx = ((o - 0x80) / 0x20) as usize;
                (self.stroeme[idx].ctl >> 24) as u8 // SD_STS
            }
            _ => 0,
        }
    }

    fn reg_lesen16(&mut self, off: u32) -> u16 {
        match off {
            0x00 => GCAP_WERT,
            0x0c => 0, // WAKEEN
            0x0e => 0, // STATESTS
            0x10 => 0, // GSTS
            0x48 => self.corb_wp,
            0x4a => self.corb_rp,
            0x58 => self.rirb_wp,
            0x5a => self.rirb_cnt,
            o if (0x80..0x180).contains(&o) => {
                let idx = ((o - 0x80) / 0x20) as usize;
                match o & 0x1e {
                    0x0c => self.stroeme[idx].lvi,
                    0x10 => 256, // FIFOSIZE
                    0x12 => self.stroeme[idx].fmt,
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    fn reg_lesen(&mut self, off: u32) -> u32 {
        match off {
            0x08 => self.gctl,
            0x20 | 0x24 => 0, // INTCTL / INTSTS
            0x30 => {
                // Wanduhr: jede Lesung rueckt eine ms vor (Mock-Zeit).
                self.wallclk = self.wallclk.wrapping_add(24_000);
                self.wallclk
            }
            0x34 => 0, // SYNC
            0x40 => self.corb_lbase,
            0x44 => self.corb_ubase,
            0x50 => self.rirb_lbase,
            0x54 => self.rirb_ubase,
            0x70 => self.dp_lbase,
            0x74 => self.dp_ubase,
            o if (0x80..0x180).contains(&o) => {
                let idx = ((o - 0x80) / 0x20) as usize;
                match o & 0x1c {
                    0x00 => self.stroeme[idx].ctl,
                    0x04 => {
                        self.takt_verzehr(idx);
                        self.stroeme[idx].lpib
                    }
                    0x08 => self.stroeme[idx].cbl,
                    0x18 => (self.stroeme[idx].bdlp & 0xffff_ffff) as u32 & 0xffff_ff80,
                    0x1c => (self.stroeme[idx].bdlp >> 32) as u32,
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    fn reg_schreiben8(&mut self, off: u32, wert: u8) {
        match off {
            0x4c => {
                self.corb_ctl = wert & 0x03;
                self.corb_schub(); // Handler: set_corb_ctl
            }
            0x5c => self.rirb_ctl = wert & 0x07,
            0x5d => {
                // wclear 0x05; Handler: LOESCH-Kante des IRQ-Bits öffnet
                // das Tor und stoßt CORB erneut an (set_rirb_sts).
                let alt = self.rirb_sts;
                self.rirb_sts &= !(wert & 0x05);
                if alt & 1 != 0 && self.rirb_sts & 1 == 0 {
                    self.rirb_count = 0;
                    self.corb_schub();
                }
            }
            _ => {}
        }
    }

    fn reg_schreiben16(&mut self, off: u32, wert: u16) {
        match off {
            0x48 => {
                self.corb_wp = wert & 0xff;
                self.corb_schub(); // Handler: set_corb_wp
            }
            0x4a => {
                // Maske 0x80ff, KEIN Handler — RST-Bit klebt (QEMU).
                self.corb_rp = (self.corb_rp & !0x80ff) | (wert & 0x80ff);
            }
            0x58 => {
                // Maske 0x8000: nur die RST-Kante kommt durch und setzt 0.
                self.rirb_wp = (self.rirb_wp & !0x8000) | (wert & 0x8000);
                if self.rirb_wp & 0x8000 != 0 {
                    self.rirb_wp = 0; // set_rirb_wp
                }
            }
            0x5a => self.rirb_cnt = wert & 0xff, // KEIN Handler
            o if (0x80..0x180).contains(&o) => {
                let idx = ((o - 0x80) / 0x20) as usize;
                match o & 0x1e {
                    0x0c => self.stroeme[idx].lvi = wert & 0xff,
                    0x12 => self.stroeme[idx].fmt = wert & 0x7f7f,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn reg_schreiben(&mut self, off: u32, wert: u32) {
        match off {
            0x08 => {
                let alt = self.gctl;
                self.gctl = wert & 0x0103;
                if alt & 1 != 0 && self.gctl & 1 == 0 {
                    self.kaelte_reset(); // CRST-Fall: Reset all
                }
            }
            0x20 | 0x24 | 0x34 => {} // INTCTL loeschbar, SYNC, INTSTS
            0x40 => self.corb_lbase = wert & 0xffff_ff80,
            0x44 => self.corb_ubase = wert,
            0x50 => self.rirb_lbase = wert & 0xffff_ff80,
            0x54 => self.rirb_ubase = wert,
            0x70 => self.dp_lbase = wert & 0xffff_ff81,
            0x74 => self.dp_ubase = wert,
            o if (0x80..0x180).contains(&o) => {
                let idx = ((o - 0x80) / 0x20) as usize;
                match o & 0x1c {
                    0x00 => self.schreibe_strom_ctl(idx, wert),
                    0x04 => {} // LPIB: nur lesbar
                    0x08 => self.stroeme[idx].cbl = wert,
                    0x18 => {
                        let hoch = self.stroeme[idx].bdlp & !0xffff_ffff;
                        self.stroeme[idx].bdlp = hoch | u64::from(wert & 0xffff_ff80);
                    }
                    0x1c => {
                        let tief = self.stroeme[idx].bdlp & 0xffff_ffff;
                        self.stroeme[idx].bdlp = tief | u64::from(wert) << 32;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
        unsafe {
            ziel.copy_from_slice(core::slice::from_raw_parts(adr as *const u8, ziel.len()));
        }
    }

    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
        unsafe {
            core::slice::from_raw_parts_mut(adr as *mut u8, quelle.len()).copy_from_slice(quelle);
        }
    }

    fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
        let layout = Layout::from_size_align(4096, 4096)
            .map_err(|_| Fehler::GeraetAntwortetNicht("Layout"))?;
        let p = unsafe { alloc_zeroed(layout) };
        if p.is_null() {
            return Err(Fehler::GeraetAntwortetNicht("kein Speicher"));
        }
        let adr = p as u64;
        self.seiten.push(adr);
        Ok(adr)
    }
}
