//! Goldprobe (M6-3): das Gast-Tongerät gegen einen **simulierten Gast-Treiber**.
//!
//! Der Test legt ein `Vec` als Gastspeicher aus (`Speicher`-Merkmal), fährt den
//! vollen Treiber-Handschlag (Geräte-Status, Merkmale, beide Queues), liest die
//! Cap-Kette aus dem Konfigurationsbild (der Gast rät keine Lage), sendet
//! `SET_PARAMS`, einen fremden Steuer-Code und **einen** `txq`-Brief mit einer
//! kompletten 9600-Proben-Sinus-Tabelle — und prüft benutzte Liste, Antworten
//! und den im Gerät gesammelten Ton.

use rosshyp::ton::{
    Speicher, VirtioTon, DEVICE, IO_BASIS, NOTIFY_BASIS, PCM_SET_PARAMS, PORT_CF8, PORT_CFC, SLOT,
    S_NOT_SUPP, S_OK, VENDOR,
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
