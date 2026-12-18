//! Beweisbetrieb: der e1000-Mock, der QEMU-Verhalten spiegelt.
//!
//! Jede Semantik hier ist dem QEMU-Sourcespiegel entnommen (Zweig
//! master, Stand 18.12.2026): `hw/net/e1000.c` (start_xmit,
//! e1000_receive_iov, flash_eerd_read, mac_reg_init, has_rxbufs,
//! macreg_writeops), `hw/net/e1000x_common.c` (rx_ready,
//! group_filter, prepare_eeprom) und die Register-Header.
//! Kurzfassung der gespiegelten Regeln:
//!
//! * RX liefert nur bei: Link oben (STATUS.LU) && RCTL.EN && Bus-Master;
//!   und nur, solange RDH != RDT (sonst bleibt das Paket in der
//!   Net-Core-Warteschlange — hier `haengt`).
//! * Filter: Broadcast nur mit RCTL.BAM, Multicast nur mit MPE,
//!   Unicast gegen die werkseitige MAC (RA-Feld); Fremdes faellt durch.
//! * Descriptor mit Pufferadresse 0 wird uebersprungen (Intel-Doc),
//!   RDH laeuft trotzdem weiter — der Rahmen gilt als verbraucht.
//! * TX: start_xmit laeuft TDH bis TDT; DD kommt nur bei gesetztem
//!   RS-Bit zurueck (in das Status-Byte 12); TDT-/TCTL-Schreiben starten.
//! * Jede RCTL-Schreibung bewaffnet QEMUs `flush_queue_timer` auf
//!   1000 ms — bis dahin ist `can_receive` false; das Wartende fischt
//!   der Timer (hier: die Uhr) erst spaeter ab.
//! * EERD: START gesetzt -> DONE und Daten sofort (QEMU ist synchron).
//! * TDLEN/RDLEN maskiert QEMU mit 0xfff80; TDT/RDT/RDH/TDH auf 16 Bit.
//! * SLIRP-Rolle: ein ARP-Request an 10.0.2.2 erzeugt einen Unicast-
//!   Reply von 52:55:0a:00:02:02 (Gateway-MAC) — genau wie QEMUs
//!   User-Mode-Netz dem echten e1000 einen Rahmen zurueckspielt.

use rossnet::{Fehler, Geraet, Rahmen, Steuerwerk};
use std::collections::HashMap;

const GERAT_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const SLIRP_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
const SLIRP_IP: [u8; 4] = [10, 0, 2, 2];
const ROSS_IP: [u8; 4] = [10, 0, 2, 15];

// Register-Offsets (Identisch zu rossnet::regs — hier nicht privat).
const CTRL: u32 = 0x0000;
const STATUS: u32 = 0x0008;
const EERD: u32 = 0x0014;
const RCTL: u32 = 0x0100;
const TCTL: u32 = 0x0400;
const RDBAL: u32 = 0x2800;
const RDBAH: u32 = 0x2804;
const RDLEN: u32 = 0x2808;
const RDH: u32 = 0x2810;
const RDT: u32 = 0x2818;
const TDBAL: u32 = 0x3800;
const TDBAH: u32 = 0x3804;
const TDLEN: u32 = 0x3808;
const TDH: u32 = 0x3810;
const TDT: u32 = 0x3818;

const STATUS_LU: u32 = 0x0000_0002;
const RCTL_EN: u32 = 0x0000_0002;
const RCTL_BAM: u32 = 0x0000_8000;
const RCTL_MPE: u32 = 0x0000_0010;
const RCTL_SZ_256: u32 = 0x0003_0000;
const TCTL_EN: u32 = 0x0000_0002;
const TXD_RS: u32 = 0x0800_0000; // Bit 27 im lower-Wort
const TXD_DEXT: u32 = 0x2000_0000;
const DD: u8 = 0x01;
const EOP: u8 = 0x02;
const IXSM: u8 = 0x04;

/// Geraetetest-Bank: RAM (Identitaet), Register, EEPROM, SLIRP-Rolle.
struct Mock {
    regs: HashMap<u32, u32>,
    eeprom: [u16; 64],
    ram: Vec<u8>,
    link: bool,
    master: bool,
    rxbuf: usize,
    /// Wartendes Netz-Paket (Net-Core-Sicht).
    haengt: Option<Vec<u8>>,
    /// Vom Geraet veraenderte/abgelehnte Rahmen (SLIRP-Sicht).
    gesendet: Vec<Vec<u8>>,
    uhr: u64,
    nachste_seite: u64,
    /// totstellbare Teile — fuer Fehlerpfad-Tests.
    sperre_tx: bool,
    sperre_raster: bool,
    /// Bis zu dieser Uhr haelt QEMMs flush_queue_timer die RX-Tuer zu.
    flush_bis: u64,
}

impl Mock {
    fn neu() -> Self {
        // EEPROM wie e1000x_core_prepare_eeprom: Woerter 0..2 = MAC,
        // Pruefsumme auf 0x3f.
        let mut eeprom = [0x1000u16; 64];
        for i in 0..3 {
            eeprom[i] = ((GERAT_MAC[2 * i + 1] as u16) << 8) | GERAT_MAC[2 * i] as u16;
        }
        eeprom[11] = 0x100e;
        eeprom[13] = 0x100e;
        let mut summe = 0u16;
        for w in &eeprom[..0x3f] {
            summe = summe.wrapping_add(*w);
        }
        eeprom[0x3f] = 0xdeadu16.wrapping_sub(summe); // QEMU: EEPROM_SUM — summe
        let regs = HashMap::new();
        let mut m = Self {
            regs,
            eeprom,
            ram: vec![0u8; 2 << 20],
            link: true,
            master: true,
            rxbuf: 2048,
            haengt: None,
            gesendet: Vec::new(),
            uhr: 0,
            nachste_seite: 1 << 20,
            sperre_tx: false,
            sperre_raster: false,
            flush_bis: 0,
        };
        // Reset-Default wie mac_reg_init: LU steht ab Reset (Netdev haengt).
        m.regs.insert(CTRL, 0x0014_0240);
        m.regs.insert(STATUS, 0x8009_0682);
        m
    }

    fn reg(&self, off: u32) -> u32 {
        self.regs.get(&off).copied().unwrap_or(0)
    }

    /// Rahemen ans Geraet werfen (Net-Core-Seite): liefert, wenn die
    /// Tuer offen ist — sonst bleibt er haengen wie bei QEMU.
    fn schleuse(&mut self, rahmen: Vec<u8>) {
        self.haengt = Some(rahmen);
        self.angel_rueber();
    }

    /// Der flush_queue-Ablauf (Uhr) und die Link-Ereignisse: QEMU ruft
    /// dann `qemu_flush_queued_packets` — Wartendes wird abgeholt.
    fn angel_rueber(&mut self) {
        if self.haengt.is_some()
            && self.kann_empfangen()
            && self.uhr >= self.flush_bis
            && self.rdh() != self.rdt()
        {
            if let Some(p) = self.haengt.take() {
                self.liefere(&p);
            }
        }
    }

    /// Die virtuelle Uhr vorstelLEN (QEMU-Uhr laeuft von allein) und
    /// wie beim Timer-Ablauf abangeln.
    fn uhr_weiter(&mut self, ms: u64) {
        self.uhr += ms;
        self.angel_rueber();
    }

    fn kann_empfangen(&self) -> bool {
        self.link && self.reg(RCTL) & RCTL_EN != 0 && self.master
    }

    fn rdh(&self) -> usize {
        self.reg(RDH) as usize
    }
    fn rdt(&self) -> usize {
        (self.reg(RDT) & 0xffff) as usize
    }
    fn ringlaenge(&self, dlen: u32) -> usize {
        (self.reg(dlen) as usize / 16).max(1)
    }

    /// e1000_receive_iov, vereinfacht auf einen Deskriptor (Rahmen < 256 B).
    fn liefere(&mut self, rahmen: &[u8]) {
        if !self.filtert_durch(rahmen) {
            return; // QEMU: Rahmen still verworfen, Net-Core nicht belastet
        }
        if rahmen.len() > self.rxbuf {
            return; // Ueber mehrere Descriptor — ueber den M2-Bedarf hinaus
        }
        let basis = ((self.reg(RDBAH) as u64) << 32) | (self.reg(RDBAL) as u64 & !0xf);
        let i = self.rdh() % self.ringlaenge(RDLEN);
        let ort = (basis + (i * 16) as u64) as usize;
        let mut d = [0u8; 16];
        d.copy_from_slice(&self.ram[ort..ort + 16]);
        let puffer = u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]);
        self.rdh_vorruecken();
        if puffer == 0 {
            return; // Intel-Doc: Null-Puffer ueberspringen
        }
        let start = puffer as usize;
        self.ram[start..start + rahmen.len()].copy_from_slice(rahmen);
        d[8..10].copy_from_slice(&(rahmen.len() as u16).to_le_bytes());
        d[12] &= !DD;
        d[12] |= EOP | IXSM | DD; // RCTL.SECRC: Laenge ohne FCS
        self.ram[ort..ort + 16].copy_from_slice(&d);
    }

    /// e1000x_rx_group_filter (ohne MTA-Tabellenfeinschliff).
    fn filtert_durch(&self, rahmen: &[u8]) -> bool {
        if rahmen.len() < 14 {
            return false;
        }
        if rahmen[..6] == [0xff; 6] {
            return self.reg(RCTL) & RCTL_BAM != 0;
        }
        if rahmen[0] & 0x01 != 0 {
            return self.reg(RCTL) & RCTL_MPE != 0;
        }
        rahmen[..6] == GERAT_MAC
    }

    fn rdh_vorruecken(&mut self) {
        let naechster = self.reg(RDH) + 1;
        let wert = if (naechster * 16) >= self.reg(RDLEN) {
            0
        } else {
            naechster
        };
        self.regs.insert(RDH, wert);
    }

    /// Zahl der Descriptor im RX-Ring mit gesetztem DD.
    fn rx_dd_zahl(&self) -> usize {
        let basis = ((self.reg(RDBAH) as u64) << 32) | (self.reg(RDBAL) as u64 & !0xf);
        let n = self.ringlaenge(RDLEN);
        (0..n)
            .filter(|&i| {
                let ort = (basis + (i * 16) as u64) as usize;
                self.ram[ort + 12] & DD != 0
            })
            .count()
    }

    /// start_xmit: TDH bis TDT, DD-Rueckmeldung bei RS, SLIRP-Antwort.
    fn versende(&mut self) {
        if self.sperre_tx || self.reg(TCTL) & TCTL_EN == 0 {
            return;
        }
        let basis = ((self.reg(TDBAH) as u64) << 32) | (self.reg(TDBAL) as u64 & !0xf);
        let n = self.ringlaenge(TDLEN);
        for _ in 0..64 {
            let tdh = (self.reg(TDH) as usize) % n;
            let tdt = (self.reg(TDT) & 0xffff) as usize;
            if tdh == tdt {
                break;
            }
            let ort = (basis + (tdh * 16) as u64) as usize;
            let mut d = [0u8; 16];
            d.copy_from_slice(&self.ram[ort..ort + 16]);
            let lower = u32::from_le_bytes([d[8], d[9], d[10], d[11]]);
            if lower & TXD_DEXT != 0 {
                break; // Context-Deskriptor — ueber den M2-Bedarf hinaus
            }
            let laenge = (lower & 0xffff) as usize;
            let adr = u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]) as usize;
            let rahmen: Vec<u8> = self.ram[adr..adr + laenge.min(self.ram.len() - adr)].to_vec();
            if lower & TXD_RS != 0 {
                d[12] |= DD;
                self.ram[ort..ort + 16].copy_from_slice(&d);
            }
            let naechster = (self.reg(TDH) + 1) * 16;
            self.regs.insert(
                TDH,
                if naechster >= self.reg(TDLEN) {
                    0
                } else {
                    naechster / 16
                },
            );
            self.slirp_reaktion(&rahmen);
            self.angel_rueber();
            self.gesendet.push(rahmen);
        }
    }

    /// SLIRP: ARP who-has 10.0.2.2 -> Unicast-Antwort vom Gateway.
    fn slirp_reaktion(&mut self, rahmen: &[u8]) {
        if rahmen.len() < 42 {
            return;
        }
        let typ = u16::from_be_bytes([rahmen[12], rahmen[13]]);
        let op = u16::from_be_bytes([rahmen[20], rahmen[21]]);
        if typ != 0x0806 || op != 1 || rahmen[38..42] != SLIRP_IP {
            return;
        }
        let mut antwort = vec![0u8; 42];
        antwort[..6].copy_from_slice(&rahmen[6..12]); // Unicast an den Frager
        antwort[6..12].copy_from_slice(&SLIRP_MAC);
        antwort[12..14].copy_from_slice(&0x0806u16.to_be_bytes());
        antwort[14..16].copy_from_slice(&1u16.to_be_bytes());
        antwort[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
        antwort[18] = 6;
        antwort[19] = 4;
        antwort[20..22].copy_from_slice(&2u16.to_be_bytes()); // op = Antwort
        antwort[22..28].copy_from_slice(&SLIRP_MAC);
        antwort[28..32].copy_from_slice(&SLIRP_IP);
        antwort[32..38].copy_from_slice(&rahmen[22..28]);
        antwort[38..42].copy_from_slice(&rahmen[28..32]);
        self.haengt = Some(antwort);
    }

    /// Schreibgriff von aussen — nur Tests, die Register prepoken.
    #[allow(dead_code)]
    fn schreibe_reg(&mut self, off: u32, wert: u32) {
        self.regs.insert(off, wert);
    }
}

impl Geraet for Mock {
    fn reg_lesen(&mut self, off: u32) -> u32 {
        match off {
            EERD => {
                let wert = self.reg(EERD);
                if wert & 1 == 0 {
                    return wert;
                }
                let index = (wert & !1) >> 8;
                if index > 0x3f {
                    return 0x10 | wert & !1; // DONE ohne Daten
                }
                ((self.eeprom[index as usize] as u32) << 16) | 0x10 | (wert & !1)
            }
            STATUS => {
                let basis = self.reg(STATUS) & !STATUS_LU;
                if self.link {
                    basis | STATUS_LU
                } else {
                    basis
                }
            }
            _ => self.reg(off),
        }
    }

    fn reg_schreiben(&mut self, off: u32, wert: u32) {
        match off {
            RDLEN | TDLEN => {
                let maske = if self.sperre_raster { 0 } else { 0x000f_ff80 };
                self.regs.insert(off, wert & maske);
            }
            TDT => {
                self.regs.insert(off, wert & 0xffff);
                self.versende();
            }
            TCTL => {
                self.regs.insert(off, wert);
                let t = self.regs.get(&TDT).copied().unwrap_or(0) & 0xffff;
                self.regs.insert(TDT, t);
                self.versende();
            }
            RDT => {
                // QEMU: RDT-Schreibung loest keinen Flush aus.
                self.regs.insert(off, wert & 0xffff);
            }
            RCTL => {
                self.rxbuf = if wert & 0x0007_0000 == RCTL_SZ_256 {
                    256
                } else {
                    2048
                };
                self.regs.insert(off, wert);
                // QEMU: set_rx_control bewaffnet nur den 1000-ms-Timer —
                // ein RCTL-Griff fischt selbst nichts ab.
                self.flush_bis = self.uhr + 1000;
            }
            CTRL => {
                self.regs.insert(off, wert);
            }
            _ => {
                self.regs.insert(off, wert);
            }
        }
    }

    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
        let start = adr as usize;
        if start + ziel.len() <= self.ram.len() {
            ziel.copy_from_slice(&self.ram[start..start + ziel.len()]);
        }
    }

    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
        let start = adr as usize;
        if start + quelle.len() <= self.ram.len() {
            self.ram[start..start + quelle.len()].copy_from_slice(quelle);
        }
    }

    fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
        let adr = self.nachste_seite;
        self.nachste_seite += 4096;
        if self.nachste_seite > self.ram.len() as u64 {
            return Err(Fehler::GeraetAntwortetNicht("kein Seitenrahmen"));
        }
        Ok(adr)
    }

    fn millis(&mut self) -> u64 {
        self.uhr += 1;
        // Wie QEMU: die virtuelle Uhr laeuft, der flush_queue_timer
        // ficht beim Ablauf das Wartende ab.
        self.angel_rueber();
        self.uhr
    }
}

/// Kernelgetreu pumpen: rahmen_abholen plus Wanduhr — bis QEMUs
/// flush_queue_timer (1000 ms) das Wartende abholt.
fn warte_auf_rahmen(s: &mut Steuerwerk<Mock>, runden: usize) -> Option<Rahmen> {
    for _ in 0..runden {
        if let Some(r) = s.rahmen_abholen().unwrap() {
            return Some(r);
        }
        s.wanduhr();
    }
    None
}

/// Unbestellter Broadcast-ARP-Prober (wer hat 10.0.2.99, von 00:11:22..).
fn fremder_broadcast_prober() -> Vec<u8> {
    let mut f = vec![0u8; 42];
    f[..6].copy_from_slice(&[0xff; 6]);
    f[6..12].copy_from_slice(&[0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
    f[12..14].copy_from_slice(&0x0806u16.to_be_bytes());
    f[14..16].copy_from_slice(&1u16.to_be_bytes());
    f[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
    f[18] = 6;
    f[19] = 4;
    f[20..22].copy_from_slice(&1u16.to_be_bytes());
    f[22..28].copy_from_slice(&[0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
    f[28..32].copy_from_slice(&[10, 0, 2, 99]);
    f[38..42].copy_from_slice(&[10, 0, 2, 99]);
    f
}

#[test]
fn mac_aus_eeprom_und_link_da() {
    let mut m = Mock::neu();
    let s = Steuerwerk::anschalten(&mut m).expect("Anschalten");
    assert_eq!(s.mac(), GERAT_MAC);
    assert!(s.befund.link_oben);
}

#[test]
fn ohne_link_kein_anschalten() {
    let mut m = Mock::neu();
    m.link = false;
    let f = Steuerwerk::anschalten(&mut m)
        .err()
        .expect("KeinLink erwartet");
    assert_eq!(f, Fehler::KeinLink);
}

#[test]
fn wer_frage_geht_broadcast_raus_und_kommt_quittiert() {
    let mut m = Mock::neu();
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    s.wer_frage(ROSS_IP, SLIRP_IP).expect("Senden");
    let befund = s.befund;
    s.geraet_zurueck();
    assert_eq!(befund.gesendet, 1);
    assert_eq!(m.gesendet.len(), 1);
    let rahmen = &m.gesendet[0];
    assert!(rahmen.len() >= 60, "Ethernet-Mindestlaenge");
    assert_eq!(&rahmen[..6], &[0xff; 6]);
    assert_eq!(&rahmen[6..12], &GERAT_MAC);
    assert_eq!(u16::from_be_bytes([rahmen[20], rahmen[21]]), 1);
    assert_eq!(&rahmen[38..42], &SLIRP_IP);
}

#[test]
fn arp_antwort_wird_gelesen_und_rearmed() {
    let mut m = Mock::neu();
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    s.wer_frage(ROSS_IP, SLIRP_IP).unwrap();
    // QEMU-Bremse: direkt nach dem Senden haelt der flush_queue_timer
    // die RX-Tuer noch zu — die Antwort kann noch nicht im Ring liegen.
    assert!(
        s.rahmen_abholen().unwrap().is_none(),
        "Zustellung muss dem Timer hinterherlaufen"
    );
    let r = warte_auf_rahmen(&mut s, 4000).expect("Antwort erwartet");
    match r {
        Rahmen::ArpAntwort { senden } => {
            assert_eq!(senden.mac, SLIRP_MAC);
            assert_eq!(senden.ip, SLIRP_IP);
        }
        anderes => panic!("falscher Rahmen: {anderes:?}"),
    }
    let befund = s.befund;
    s.geraet_zurueck();
    assert_eq!(befund.empfangen, 1);
    // Descriptor ist re-armed (Status null) — Tail wurde nachgezogen.
    assert_eq!(m.rx_dd_zahl(), 0);
    assert_eq!(m.rdt(), 0);
}

#[test]
fn zweiter_austausch_zeigt_nachlauf_des_rings() {
    let mut m = Mock::neu();
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    for _ in 0..2 {
        s.wer_frage(ROSS_IP, SLIRP_IP).unwrap();
        let r = warte_auf_rahmen(&mut s, 4000).expect("Antwort");
        assert!(matches!(r, Rahmen::ArpAntwort { .. }));
    }
    let befund = s.befund;
    assert_eq!(befund.gesendet, 2);
    assert_eq!(befund.empfangen, 2);
}

#[test]
fn fremde_rahmen_gehen_nicht_durch_eigene_doch() {
    let mut m = Mock::neu();
    let s = Steuerwerk::anschalten(&mut m).unwrap();
    s.geraet_zurueck();
    // Timer abgelaufen — ab hier gilt nur noch der Filter.
    m.uhr_weiter(1500);
    // Broadcast ohne BAM -> gefiltert; Unicast an fremde MAC -> gefiltert.
    m.schleuse(fremder_broadcast_prober());
    assert_eq!(m.rx_dd_zahl(), 0);
    let mut fremd = fremder_broadcast_prober();
    fremd[..6].copy_from_slice(&[0x00, 0x99, 0x22, 0x33, 0x44, 0x55]);
    m.schleuse(fremd.clone());
    assert_eq!(m.rx_dd_zahl(), 0);
    // Unicast auf unsere MAC -> durch (die Quell-MAC ist dem Filter egal).
    let mut eigen = fremd;
    eigen[..6].copy_from_slice(&GERAT_MAC);
    m.schleuse(eigen);
    assert_eq!(m.rx_dd_zahl(), 1);
}

#[test]
fn antwort_wartet_auf_offene_tuer() {
    let mut m = Mock::neu();
    let s = Steuerwerk::anschalten(&mut m).unwrap();
    s.geraet_zurueck();
    m.link = false;
    m.schleuse(fremder_broadcast_prober_unicast());
    assert!(
        m.haengt.is_some(),
        "Paket muss vor geschlossener Tuer warten"
    );
    m.link = true;
    m.uhr_weiter(1500);
    assert!(m.haengt.is_none(), "offene Tuer fischt das Paket ab");
    assert_eq!(m.rx_dd_zahl(), 1);
}

fn fremder_broadcast_prober_unicast() -> Vec<u8> {
    let mut f = fremder_broadcast_prober();
    f[..6].copy_from_slice(&GERAT_MAC);
    f
}

#[test]
fn tote_tx_engine_quittiert_nicht() {
    let mut m = Mock::neu();
    m.sperre_tx = true;
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    let f = s.wer_frage(ROSS_IP, SLIRP_IP).expect_err("Budget-Fehler");
    assert_eq!(f, Fehler::SendenOhneQuittung);
    assert_eq!(s.befund.gesendet, 0);
}

#[test]
fn raster_schutz_bei_gefaelschter_ringlaenge() {
    let mut m = Mock::neu();
    m.sperre_raster = true;
    let f = match Steuerwerk::anschalten(&mut m) {
        Err(f) => f,
        Ok(_) => panic!("Raster-Guard erwartet"),
    };
    assert_eq!(f, Fehler::RingAusDerFassung);
}

#[test]
fn rahmen_senden_lennt_den_puffer() {
    let mut m = Mock::neu();
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    let f = s.rahmen_senden(&[7u8; 300]).expect_err("Laengengrenze");
    assert_eq!(f, Fehler::RahmenZuLang);
}
