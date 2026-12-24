//! Goldprobe (M6-3): das Gast-Tongerät gegen einen **simulierten Gast-Treiber**.
//!
//! Der Test legt ein `Vec` als Gastspeicher aus (`Speicher`-Merkmal), fährt den
//! vollen Treiber-Handschlag (Geräte-Status, Merkmale, beide Queues), liest die
//! Cap-Kette aus dem Konfigurationsbild (der Gast rät keine Lage), sendet
//! `SET_PARAMS`, einen fremden Steuer-Code und **einen** `txq`-Brief mit einer
//! kompletten 9600-Proben-Sinus-Tabelle — und prüft benutzte Liste, Antworten
//! und den im Gerät gesammelten Ton.

use rosshyp::ton::{
    Speicher, VirtioTon, DEVICE, GERAET_BASIS, GERAET_LEN, IO_BASIS, NOTIFY_BASIS, PCM_SET_PARAMS,
    PORT_CF8, PORT_CFC, SLOT, S_NOT_SUPP, S_OK, VENDOR,
};

const RAM: usize = 0x1_0000;

/// Gastspeicher: Gast-Physik = Index ins `Vec` (wie die 1:1-Abbildung des Wirts).
struct Ram {
    feld: Vec<u8>,
}

impl Ram {
    fn neu() -> Self {
        Ram { feld: vec![0; RAM] }
    }
    fn set32(&mut self, a: usize, w: u32) {
        self.feld[a..a + 4].copy_from_slice(&w.to_le_bytes());
    }
    fn set16(&mut self, a: usize, w: u16) {
        self.feld[a..a + 2].copy_from_slice(&w.to_le_bytes());
    }
    fn set64(&mut self, a: usize, w: u64) {
        self.feld[a..a + 8].copy_from_slice(&w.to_le_bytes());
    }
    fn g32(&self, a: usize) -> u32 {
        u32::from_le_bytes(self.feld[a..a + 4].try_into().unwrap())
    }
    fn g16(&self, a: usize) -> u16 {
        u16::from_le_bytes(self.feld[a..a + 2].try_into().unwrap())
    }
}

impl Speicher for Ram {
    fn lese(&self, gpa: u64, ziel: &mut [u8]) -> bool {
        let a = gpa as usize;
        if a + ziel.len() > self.feld.len() {
            return false;
        }
        ziel.copy_from_slice(&self.feld[a..a + ziel.len()]);
        true
    }
    fn schreibe(&mut self, gpa: u64, quelle: &[u8]) -> bool {
        let a = gpa as usize;
        if a + quelle.len() > self.feld.len() {
            return false;
        }
        self.feld[a..a + quelle.len()].copy_from_slice(quelle);
        true
    }
}

/// Ein Descriptor (16 B) in die Tabelle legen.
fn desc(r: &mut Ram, tabelle: usize, nr: u16, adr: u32, len: u32, flags: u16, next: u16) {
    let d = tabelle + nr as usize * 16;
    r.set64(d, adr as u64);
    r.set32(d + 8, len);
    r.set16(d + 12, flags);
    r.set16(d + 14, next);
}

const NEXT: u16 = 1;
const SCHREIBBAR: u16 = 2;

/// Ein Gast-Treiber-Aufruf: `in` (lies) bzw. `out` (schreibe) über das Gerät.
fn ein(ger: &mut VirtioTon, r: &mut Ram, port: u16, len: u8) -> u64 {
    ger.pio(r, port, len, true, 0)
}
fn aus(ger: &mut VirtioTon, r: &mut Ram, port: u16, len: u8, wert: u64) {
    ger.pio(r, port, len, false, wert);
}

/// Konfigurations-Lesung über CF8/CFC: Register `reg`, `len` Byte.
fn cfg_liest(ger: &mut VirtioTon, r: &mut Ram, dev: u32, reg: u32, len: u8) -> u64 {
    let index = (1u32 << 31) | (dev << 11) | (reg & 0xFC);
    aus(ger, r, PORT_CF8, 4, index as u64);
    ein(ger, r, PORT_CFC + ((reg & 3) as u16), len)
}

/// einen Queue-Typ anlegen (Split-Ring, Größe 8).
fn queue_eintragen(
    ger: &mut VirtioTon,
    r: &mut Ram,
    nr: u16,
    desc: u32,
    treiber: u32,
    geraet: u32,
) {
    aus(ger, r, IO_BASIS + 0x16, 2, nr as u64); // queue_select
    aus(ger, r, IO_BASIS + 0x18, 2, 8); // queue_size
    aus(ger, r, IO_BASIS + 0x20, 8, desc as u64); // queue_desc
    aus(ger, r, IO_BASIS + 0x28, 8, treiber as u64); // queue_driver (avail)
    aus(ger, r, IO_BASIS + 0x30, 8, geraet as u64); // queue_device (used)
    aus(ger, r, IO_BASIS + 0x1C, 2, 1); // queue_enable
}

// Speicherorte des simulierten Gastes.
const C_DESC: usize = 0x1000;
const C_AVAIL: usize = 0x1100;
const C_USED: usize = 0x1200;
const C_REQ: usize = 0x3000;
const C_RSP: usize = 0x3100;
const T_DESC: usize = 0x2000;
const T_AVAIL: usize = 0x2100;
const T_USED: usize = 0x2200;
const T_HDR: usize = 0x4000;
const T_PCM: usize = 0x4100;
const T_STATUS: usize = 0x9000;

#[test]
fn konfigur_und_cap_kette_sind_auffindbar() {
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    // Vendor/Device.
    let vd = cfg_liest(&mut ger, &mut r, SLOT, 0x00, 4);
    assert_eq!(vd as u16, VENDOR, "Vendor");
    assert_eq!((vd >> 16) as u16, DEVICE, "Device");
    // Cap-Zeiger bei 0x34 = 0x40.
    assert_eq!(cfg_liest(&mut ger, &mut r, SLOT, 0x34, 1), 0x40);
    // Common-Cap: cfg_type 1, bar 4, Versatz 0, Länge 0x100.
    let k0 = cfg_liest(&mut ger, &mut r, SLOT, 0x40, 4);
    assert_eq!(k0 & 0xFF, 0x09, "PCI_CAP_ID_VNDR");
    assert_eq!((k0 >> 8) & 0xFF, 0x50, "weiter -> Notify");
    assert_eq!((k0 >> 24) & 0xFF, 1, "cfg_type Common");
    assert_eq!(
        cfg_liest(&mut ger, &mut r, SLOT, 0x48, 4),
        0,
        "Common-Versatz"
    );
    assert_eq!(
        cfg_liest(&mut ger, &mut r, SLOT, 0x4C, 4),
        0x100,
        "Common-Länge"
    );
    // Notify-Cap: cfg_type 2, Versatz 0x100, Multiplikator 4.
    let k1 = cfg_liest(&mut ger, &mut r, SLOT, 0x50, 4);
    assert_eq!((k1 >> 24) & 0xFF, 2, "cfg_type Notify");
    assert_eq!(
        cfg_liest(&mut ger, &mut r, SLOT, 0x58, 4),
        0x100,
        "Notify-Versatz"
    );
    assert_eq!(
        cfg_liest(&mut ger, &mut r, SLOT, 0x60, 4),
        4,
        "Multiplikator"
    );
    // Geräte-Cap: cfg_type 4, Kette endet.
    let k2 = cfg_liest(&mut ger, &mut r, SLOT, 0x70, 4);
    assert_eq!((k2 >> 24) & 0xFF, 4, "cfg_type Gerät");
    assert_eq!((k2 >> 8) & 0xFF, 0, "Kettenende");
    // num_queues = 2.
    aus(&mut ger, &mut r, IO_BASIS + 0x16, 2, 0);
    assert_eq!(ein(&mut ger, &mut r, IO_BASIS + 0x12, 2), 2);
}

#[test]
fn fremdes_pci_ziel_liest_ff() {
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    // Slot 5 (nicht 11): alles 0xFF.
    assert_eq!(cfg_liest(&mut ger, &mut r, 5, 0x00, 4), 0xFFFF_FFFF);
}

#[test]
fn steuerantwort_ok_und_nicht_unterstuetzt() {
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    // Handshake minimal.
    aus(&mut ger, &mut r, IO_BASIS + 0x14, 1, 0);
    aus(&mut ger, &mut r, IO_BASIS + 0x14, 1, 1 | 2 | 8);
    queue_eintragen(
        &mut ger,
        &mut r,
        0,
        C_DESC as u32,
        C_AVAIL as u32,
        C_USED as u32,
    );

    // SET_PARAMS: Anfrage (lesbar) + Antwort (schreibbar).
    r.set32(C_REQ, PCM_SET_PARAMS);
    desc(&mut r, C_DESC, 0, C_REQ as u32, 36, NEXT, 1);
    desc(&mut r, C_DESC, 1, C_RSP as u32, 16, SCHREIBBAR, 0);
    r.set16(C_AVAIL + 4, 0); // ring[0] = Kopf 0
    r.set16(C_AVAIL + 2, 1); // avail.idx = 1
    aus(&mut ger, &mut r, NOTIFY_BASIS, 2, 0); // Notify Queue 0

    assert_eq!(ger.ctrl_anzahl, 1);
    assert_eq!(r.g16(C_USED + 2), 1, "used.idx hochgeschoben");
    assert_eq!(r.g32(C_USED + 4), 0, "used.id = Kopf");
    assert_eq!(r.g32(C_USED + 8), 12, "used.len = 12");
    assert_eq!(r.g32(C_RSP), PCM_SET_PARAMS, "Code-Echo");
    assert_eq!(r.g32(C_RSP + 4), S_OK, "status OK");
    assert_eq!(ger.letzter_status, S_OK);

    // Fremder Code -> NOT_SUPP.
    r.set32(C_REQ, 0x0200);
    r.set16(C_AVAIL + 4 + 2, 0); // ring[1] = Kopf 0
    r.set16(C_AVAIL + 2, 2); // avail.idx = 2
    aus(&mut ger, &mut r, NOTIFY_BASIS, 2, 0);
    assert_eq!(ger.ctrl_anzahl, 2);
    assert_eq!(r.g32(C_RSP), 0x0200);
    assert_eq!(r.g32(C_RSP + 4), S_NOT_SUPP, "fremder Code abgewiesen");
    assert_eq!(r.g16(C_USED + 2), 2);
}

#[test]
fn tx_brief_sammelt_den_gast_ton() {
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    aus(&mut ger, &mut r, IO_BASIS + 0x14, 1, 1 | 2 | 8 | 4);
    queue_eintragen(
        &mut ger,
        &mut r,
        0,
        C_DESC as u32,
        C_AVAIL as u32,
        C_USED as u32,
    );
    queue_eintragen(
        &mut ger,
        &mut r,
        1,
        T_DESC as u32,
        T_AVAIL as u32,
        T_USED as u32,
    );
    assert_eq!(ger.groesste_schlange, 8);

    // 9600 Proben: 440-Hz-Sinus, 48 kHz, i16 mono, little endian.
    let n = 9600usize;
    for i in 0..n {
        let s = ((i as f64 / 48000.0) * 440.0 * std::f64::consts::TAU).sin();
        let wert = (s * 12000.0) as i16;
        r.set16(T_PCM + i * 2, wert as u16);
    }
    let byte_len = (n * 2) as u32;

    // tx-Brief: Kopf 12 B (lesbar) + PCM (lesbar) + Status 4 B (schreibbar).
    r.set64(T_HDR, 0); // stream/period/buffer
    desc(&mut r, T_DESC, 0, T_HDR as u32, 12, NEXT, 1);
    desc(&mut r, T_DESC, 1, T_PCM as u32, byte_len, NEXT, 2);
    desc(&mut r, T_DESC, 2, T_STATUS as u32, 16, SCHREIBBAR, 0);
    r.set16(T_AVAIL + 4, 0); // ring[0] = Kopf 0
    r.set16(T_AVAIL + 2, 1); // avail.idx = 1
                             // Status vorher auf Unsinn setzen, damit die Null-Schreibung bewiesen ist.
    r.set32(T_STATUS, 0xDEAD_BEEF);
    aus(&mut ger, &mut r, NOTIFY_BASIS + NOTIFY_MULT_PORT, 2, 1); // Notify Queue 1

    assert_eq!(ger.tx_anzahl, 1);
    assert_eq!(r.g16(T_USED + 2), 1, "used.idx");
    assert_eq!(r.g32(T_USED + 4), 0, "used.id");
    assert_eq!(r.g32(T_USED + 8), 4, "used.len = Status 4 B");
    assert_eq!(r.g32(T_STATUS), 0, "latency_bytes = 0");
    assert_eq!(ger.gast_ton().len(), n * 2, "alle Proben gesammelt");
    assert_eq!(
        &ger.gast_ton()[..4],
        &r.feld[T_PCM..T_PCM + 4],
        "Ton byte-genau"
    );
    // Das letzte Sample stimmt ebenfalls (kein Versatz/Fehler im Kopf-Übersprung).
    assert_eq!(
        &ger.gast_ton()[byte_len as usize - 2..],
        &r.feld[T_PCM + byte_len as usize - 2..T_PCM + byte_len as usize]
    );
}

const NOTIFY_MULT_PORT: u16 = 4; // Queue 1 -> notify_off 1 -> +1*4

#[test]
fn ungueltiger_kopf_bricht_ohne_panik() {
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    queue_eintragen(
        &mut ger,
        &mut r,
        0,
        C_DESC as u32,
        C_AVAIL as u32,
        C_USED as u32,
    );
    // Avail.idx = 1, aber der Kopf zeigt über die Schlangengröße hinaus (9 >= 8):
    // die Kettenprüfung bricht sofort ab — nichts wird gelesen, kein Absturz.
    r.set16(C_AVAIL + 2, 1);
    r.set16(C_AVAIL + 4, 9);
    aus(&mut ger, &mut r, NOTIFY_BASIS, 2, 0);
    // Die Abarbeitung endet kontrolliert und meldet einen Eintrag mit Länge 0.
    assert_eq!(r.g16(C_USED + 2), 1, "Eintrag gemeldet");
    assert_eq!(r.g32(C_USED + 8), 0, "nichts geschrieben");
}

// ——— MMIO-Pfad (M6-3b, docs/22 §M6-3) —————————————————————————————
// Der Blob erreicht dieselbe Maschine in 32-Bit-Woertern ueber das
// Geraetefenster; die 8-Byte-Zeiger zerlegen sich in zwei Haelften. Ein
// Wort, das nicht ganz im Fenster liegt oder nicht auf einer Wortgrenze
// steht, antwortet nicht — Ross erraet keinen Zugriff.

/// Lies ein Wort aus dem Geraetefenster bei `versatz`.
fn mmio_liest(ger: &mut VirtioTon, r: &mut Ram, versatz: u64) -> u64 {
    ger.mmio(r, GERAET_BASIS + versatz, true, 0)
        .expect("ganz im Fenster")
}

/// Schreibt ein Wort ins Geraetefenster bei `versatz`.
fn mmio_schreibt(ger: &mut VirtioTon, r: &mut Ram, versatz: u64, wert: u32) {
    ger.mmio(r, GERAET_BASIS + versatz, false, wert);
}

/// Einen Queue anlegen — nur ueber das MMIO-Fenster, Zeiger in zwei
/// Haelften, Wahl vor den Ringen (wie der Blob).
fn queue_eintragen_mmio(
    ger: &mut VirtioTon,
    r: &mut Ram,
    nr: u32,
    desc: u32,
    treiber: u32,
    geraet: u32,
) {
    mmio_schreibt(ger, r, 0x16, nr | (8 << 16)); // select + size
    mmio_schreibt(ger, r, 0x20, desc); // queue_desc untere Haelfte
    mmio_schreibt(ger, r, 0x24, 0); //   obere Haelfte
    mmio_schreibt(ger, r, 0x28, treiber); // queue_driver
    mmio_schreibt(ger, r, 0x2C, 0);
    mmio_schreibt(ger, r, 0x30, geraet); // queue_device
    mmio_schreibt(ger, r, 0x34, 0);
    mmio_schreibt(ger, r, 0x1C, 1 | (nr << 16)); // enable + notify_off
}

#[test]
fn mmio_fenster_traegt_dem_port_pfad_nichts_nach() {
    // Der volle Gastpfad (beide Queues, eine tx-Kette) ueber das Fenster
    // sammelt denselben Ton wie ueber die E/A-Tore.
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    mmio_schreibt(&mut ger, &mut r, 0x14, 1 | 2 | 8 | 4); // status
    queue_eintragen_mmio(
        &mut ger,
        &mut r,
        0,
        C_DESC as u32,
        C_AVAIL as u32,
        C_USED as u32,
    );
    queue_eintragen_mmio(
        &mut ger,
        &mut r,
        1,
        T_DESC as u32,
        T_AVAIL as u32,
        T_USED as u32,
    );
    assert_eq!(ger.groesste_schlange, 8, "Kappe uebermmio gelesen");

    let n = 256usize;
    for i in 0..n {
        let s = ((i as f64 / 48000.0) * 440.0 * std::f64::consts::TAU).sin();
        r.set16(T_PCM + i * 2, (s * 12000.0) as i16 as u16);
    }
    r.set64(T_HDR, 0);
    desc(&mut r, T_DESC, 0, T_HDR as u32, 12, NEXT, 1);
    desc(&mut r, T_DESC, 1, T_PCM as u32, (n * 2) as u32, NEXT, 2);
    desc(&mut r, T_DESC, 2, T_STATUS as u32, 16, SCHREIBBAR, 0);
    r.set16(T_AVAIL + 4, 0);
    r.set16(T_AVAIL + 2, 1);
    r.set32(T_STATUS, 0xDEAD_BEEF);
    // Notify Queue 1 ueber das Fenster: Notify-Basis liegt auf Port 0x6100,
    // also Fenster-Versatz 0x100 + 1*4.
    mmio_schreibt(&mut ger, &mut r, 0x100 + 4, 1);

    assert_eq!(ger.tx_anzahl, 1, "tx ueber MMIO verarbeitet");
    assert_eq!(r.g16(T_USED + 2), 1, "used.idx");
    assert_eq!(r.g32(T_STATUS), 0, "latency = 0 geschrieben");
    assert_eq!(ger.gast_ton().len(), n * 2, "alle Proben ueber MMIO");
    assert_eq!(&ger.gast_ton()[..4], &r.feld[T_PCM..T_PCM + 4]);
    // num_queues (0x12..0x13) und Geraete-Cfg (0x200) antworten auch im Fenster.
    assert_eq!(mmio_liest(&mut ger, &mut r, 0x12) & 0xFFFF, 2, "num_queues");
    assert_eq!(
        mmio_liest(&mut ger, &mut r, 0x200) & 0xFFFF_FFFF,
        1,
        "jacks=1"
    );
}

#[test]
fn mmio_grenzen_antworten_nicht() {
    // Ein Wort, das ueber das Fenster hinausragt, auf einer Nicht-Wortgrenze
    // steht oder ganz ausserhalb liegt: kein Zugriff, Rueckgabe None.
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    // Vor dem Fenster (eine Wortbreite darunter).
    assert!(ger.mmio(&mut r, GERAET_BASIS - 4, false, 0).is_none());
    // Ein Wort, das ueber das Ende (GERAET_LEN) hinausragt.
    assert!(ger
        .mmio(&mut r, GERAET_BASIS + GERAET_LEN - 2, false, 0)
        .is_none());
    // Der letzte gueltige Wortanfang (GERAET_LEN - 4) antwortet noch.
    assert!(ger
        .mmio(&mut r, GERAET_BASIS + GERAET_LEN - 4, true, 0)
        .is_some());
}

// ——— M6-5-Audit: der Gast als Angreifer (Funde F1/F2/F4/F5, docs/23) ———

/// Geraet hochfahren und beide Queues scharf machen (Handschlag wie oben).
fn gast_an_gang(r: &mut Ram, ger: &mut VirtioTon) {
    aus(ger, r, IO_BASIS + 0x14, 1, 1 | 2 | 8 | 4);
    queue_eintragen(ger, r, 0, C_DESC as u32, C_AVAIL as u32, C_USED as u32);
    queue_eintragen(ger, r, 1, T_DESC as u32, T_AVAIL as u32, T_USED as u32);
}

#[test]
fn avail_zaehler_auf_max_laeuft_an_der_ringkappe() {
    // Fund F1 (behooben): ein Gast, der `avail.idx` auf 0xFFFF setzt, darf
    // die Abarbeitung nicht 65535 Runden treiben — sie endet nach
    // `groesse` Eintraegen (der Ring hat nicht mehr Plaetze).
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    gast_an_gang(&mut r, &mut ger);
    // Ein gueltiger Kopf (Descriptor 0, unlesbare Kette bricht schnell ab).
    desc(&mut r, C_DESC, 0, 0xFFFF_FFFF, 0, 0, 0);
    r.set16(C_AVAIL + 2, 0xFFFF); // avail.idx = 65535 — der Freilauf-Wunsch
    aus(&mut ger, &mut r, NOTIFY_BASIS, 2, 0); // Notify auf controlq
                                               // Hoechstens `groesse` (8) Runden — die Anzahl bleibt im Rahmen.
    assert!(
        ger.ctrl_anzahl <= 8,
        " Avail-Kappe greift nicht: {}",
        ger.ctrl_anzahl
    );
}

#[test]
fn riesige_descriptorlaenge_brennt_nicht() {
    // Fund F2 (behooben): ein Descriptor mit Laenge u32::MAX — der Scan
    // endet am Pufferbudget, nicht an der angesagten Laenge; der gesammelte
    // Strom bleibt unter der Kappe.
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    gast_an_gang(&mut r, &mut ger);
    // txq-Kopf: ein Descriptor, lesbar, Laenge u32::MAX, Adresse im Feld.
    desc(&mut r, T_DESC, 0, T_HDR as u32, u32::MAX, NEXT, 1);
    desc(&mut r, T_DESC, 1, T_STATUS as u32, 4, SCHREIBBAR, 0);
    for i in 0..0x9000 - T_HDR {
        r.feld[T_HDR + i] = 0x41;
    }
    r.set16(T_AVAIL + 2, 1);
    aus(&mut ger, &mut r, NOTIFY_BASIS + NOTIFY_MULT_PORT, 2, 1); // Notify auf txq (Queue 1)
    assert!(
        ger.gast_ton().len() <= 0x8000,
        "Ton ueber der Kappe: {}",
        ger.gast_ton().len()
    );
    assert_eq!(ger.tx_anzahl, 1);
}

#[test]
fn riesige_schlangengroesse_wird_abgewiesen() {
    // Fund F4 (behooben): die Zusage „Groesse ≤ 8" ist jetzt Pflicht —
    // wer 9 oder 60000 anschreibt, bekommt die alte Groesse zurueck und
    // die Kappe der Kettenpruefung bleibt Zahn, nicht Schmuck.
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    aus(&mut ger, &mut r, IO_BASIS + 0x14, 1, 1 | 2 | 8 | 4);
    // Queue 0: erst die erlaubte 8, dann der Versuch mit 9 — bleibt bei 8.
    queue_eintragen(
        &mut ger,
        &mut r,
        0,
        C_DESC as u32,
        C_AVAIL as u32,
        C_USED as u32,
    );
    aus(&mut ger, &mut r, IO_BASIS + 0x18, 2, 9);
    assert_eq!(
        ein(&mut ger, &mut r, IO_BASIS + 0x18, 2),
        8,
        "Kappe 8 haelt"
    );
    // Und 0x10000 als u16-angeschnittene 0: 0 ist erlaubt (Queue zu).
    aus(&mut ger, &mut r, IO_BASIS + 0x16, 2, 1); // Queue 1 waehlen
    aus(&mut ger, &mut r, IO_BASIS + 0x18, 2, 60_000);
    assert_eq!(
        ein(&mut ger, &mut r, IO_BASIS + 0x18, 2),
        0,
        "unbeschrieben bleibt 0"
    );
    assert!(ger.groesste_schlange <= 8);
}

#[test]
fn zeiger_am_u64_rahmen_ohne_uberlauf() {
    // Fund F5 (behooben): Queue-Zeiger nahe u64::MAX — die Additionen an
    // gastgesetzten Basen stoessen nicht um (Debug-Profil: kein Panic),
    // sie schlagen als Lesefehl fehl und die Abarbeitung endet ruhig.
    let mut r = Ram::neu();
    let mut ger = VirtioTon::neu();
    aus(&mut ger, &mut r, IO_BASIS + 0x14, 1, 1 | 2 | 8 | 4);
    // controlq an den Rahmen gestellt: treiber = MAX-1, damit +2 ueberlaeuft.
    aus(&mut ger, &mut r, IO_BASIS + 0x16, 2, 0);
    aus(&mut ger, &mut r, IO_BASIS + 0x18, 2, 8);
    aus(&mut ger, &mut r, IO_BASIS + 0x20, 8, u64::MAX); // desc
    aus(&mut ger, &mut r, IO_BASIS + 0x28, 8, u64::MAX - 1); // treiber
    aus(&mut ger, &mut r, IO_BASIS + 0x30, 8, u64::MAX - 3); // geraet
    aus(&mut ger, &mut r, IO_BASIS + 0x1C, 2, 1);
    // Kein Panic, keine Antwort — der Zugriff liegt jenseits des Rahmens.
    aus(&mut ger, &mut r, NOTIFY_BASIS, 2, 0);
    assert_eq!(ger.ctrl_anzahl, 0);
}
