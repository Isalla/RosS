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
//!   Net-Core-Warteschlange — hier `wartend`).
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

use rossnet::paket::{self, Marke, PaketFehler, FAHNE_ACK, FAHNE_FIN, FAHNE_PSH, FAHNE_SYN};
use rossnet::{Fehler, Geraet, Rahmen, Steuerwerk, UdpFang};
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
const RCTL_BAM: u32 = 0x0000_8000; // QEMU-Sitte: Broadcast-Tuer in Bit 15
const RCTL_MPE: u32 = 0x0000_0010;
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
    /// Wartende Netz-Pakete (Net-Core-Sicht — QEMUs Warteschlange).
    wartend: Vec<Vec<u8>>,
    /// Verkehr, der schon vor dem Anschalten auf dem Draht liegt (M3-4):
    /// trifft ein, sobald RCTL.EN gesetzt wird — wie wartender Traffic.
    vorbote: Vec<Vec<u8>>,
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
            wartend: Vec::new(),
            vorbote: Vec::new(),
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
        self.wartend.push(rahmen);
        self.angel_rueber();
    }

    /// Verkehr vorlegen, bevor das Geraet angeschlossen wird: er steht
    /// bereit, sobald der Treiber RCTL.EN setzt (M3-4 — so kommen
    /// Ballast-Proben in den Ring, ohne `s` und `m` zugleich zu leihen).
    fn vorlegen(&mut self, rahmen: Vec<u8>) {
        self.vorbote.push(rahmen);
    }

    /// Der flush_queue-Ablauf (Uhr) und die Link-Ereignisse: QEMU ruft
    /// dann `qemu_flush_queued_packets` — Wartendes wird abgeholt, einer
    /// nach dem andern, bis die Tuer wieder zu oder der Ring voll ist.
    fn angel_rueber(&mut self) {
        while !self.wartend.is_empty()
            && self.kann_empfangen()
            && self.uhr >= self.flush_bis
            && self.rdh() != self.rdt()
        {
            let p = self.wartend.remove(0);
            self.liefere(&p);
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

    /// e1000_receive_iov, vereinfacht auf einen Deskriptor (Rahmen < 2048 B).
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
        if typ == 0x0800 {
            // SLIRP-Rolle Echo-Dienst (Port 7): Datagramm umdrehen —
            // Kopf- und Pruefsummen rechnet die Rolle neu, wie echt.
            if let Ok(d) = rossnet::paket::udp_lesen(rahmen) {
                if d.marke.ziel_ip == SLIRP_IP && d.marke.ziel_port == 7 {
                    if let Some((feld, la)) = rossnet::paket::udp_bauen(
                        &SLIRP_MAC,
                        &d.quell_mac,
                        &d.marke.umdrehen(),
                        d.daten,
                    ) {
                        self.wartend.push(feld[..la].to_vec());
                    }
                }
            }
            return;
        }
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
        self.wartend.push(antwort);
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
                // e1000x_rxbufsize (QEMU-Spiegel) — Maske BSEX|BSIZE,
                // Nullstellung = 2048, BSEX-Stufen 4096/8192/16384.
                self.rxbuf = match wert & 0x0203_0000 {
                    0x0201_0000 => 16384, // BSEX | 16384-Stufe
                    0x0202_0000 => 8192,  // BSEX | 8192-Stufe
                    0x0203_0000 => 4096,  // BSEX | 4096-Stufe
                    0x0001_0000 => 1024,
                    0x0002_0000 => 512,
                    0x0003_0000 => 256,
                    _ => 2048,
                };
                self.regs.insert(off, wert);
                // QEMU: set_rx_control bewaffnet nur den 1000-ms-Timer —
                // ein RCTL-Griff fischt selbst nichts ab.
                self.flush_bis = self.uhr + 1000;
                // Aufgelegter Verkehr trifft ein, sobald das Tor offen ist.
                if wert & RCTL_EN != 0 {
                    self.wartend.append(&mut self.vorbote);
                }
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

/// Dasselbe fuer den UDP-Leser (M3-4).
fn warte_auf_udp(s: &mut Steuerwerk<Mock>, runden: usize) -> Option<UdpFang> {
    for _ in 0..runden {
        if let Some(f) = s.udp_abholen().unwrap() {
            return Some(f);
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

/// Der zweite Besuch desselben Controllers (M4-8: erst der UDP-Beweis,
/// dann der KI-Dienst) muss beim **ersten** Descriptor anfangen — RDH
/// ueberlebt das Abschalten, und QEMU-nullt es nur, wenn der Treiber
/// es selbst schreibt. Ohne diese Null lieferte das Geraet hinter den
/// alten Cursor, und der neue Leser wartete stumm auf Descriptor 0.
#[test]
fn zweiter_gast_startet_beim_ersten_descriptor() {
    let mut m = Mock::neu();
    m.vorlegen(fremder_broadcast_prober_unicast());
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    warte_auf_rahmen(&mut s, 4000).expect("erster Rahmen");
    s.abschalten();
    s.geraet_zurueck();
    assert_eq!(m.rdh(), 1, "erster Gast hat den Hardware-Cursor bewegt");
    // Zweiter Besuch desselben Geraets: RDH wird beim Anschalten genullt,
    // der neue Rahmen sitzt wieder auf Descriptor 0 — vor der Null ware
    // er auf Descriptor 1 gelandet und der neue Leser waere stumm geblieben.
    m.schleuse(fremder_broadcast_prober_unicast());
    let mut s2 = Steuerwerk::anschalten(&mut m).unwrap();
    warte_auf_rahmen(&mut s2, 4000).expect("zweiter Gast sieht Descriptor 0");
    assert_eq!(s2.befund.empfangen, 1);
}

#[test]
fn fremde_rahmen_gehen_nicht_durch_eigene_doch() {
    let mut m = Mock::neu();
    let s = Steuerwerk::anschalten(&mut m).unwrap();
    s.geraet_zurueck();
    // Timer abgelaufen — ab hier gilt nur noch der Filter.
    m.uhr_weiter(1500);
    // Seit M4-8 hoert Ross Rundfragen: Broadcast geht durch (BAM steht),
    // fremde Einzeladresse nicht, die eigene doch.
    m.schleuse(fremder_broadcast_prober());
    assert_eq!(
        m.rx_dd_zahl(),
        1,
        "Broadcast-Rundfragen sind seit M4-8 Kunde"
    );
    let mut fremd = fremder_broadcast_prober();
    fremd[..6].copy_from_slice(&[0x00, 0x99, 0x22, 0x33, 0x44, 0x55]);
    m.schleuse(fremd.clone());
    assert_eq!(m.rx_dd_zahl(), 1, "fremde Einzeladresse bleibt gefiltert");
    // Unicast auf unsere MAC -> durch (die Quell-MAC ist dem Filter egal).
    let mut eigen = fremd;
    eigen[..6].copy_from_slice(&GERAT_MAC);
    m.schleuse(eigen);
    assert_eq!(m.rx_dd_zahl(), 2);
}

#[test]
fn antwort_wartet_auf_offene_tuer() {
    let mut m = Mock::neu();
    let s = Steuerwerk::anschalten(&mut m).unwrap();
    s.geraet_zurueck();
    m.link = false;
    m.schleuse(fremder_broadcast_prober_unicast());
    assert!(
        !m.wartend.is_empty(),
        "Paket muss vor geschlossener Tuer warten"
    );
    m.link = true;
    m.uhr_weiter(1500);
    assert!(m.wartend.is_empty(), "offene Tuer fischt das Paket ab");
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
    let f = s.rahmen_senden(&[7u8; 3000]).expect_err("Laengengrenze");
    assert_eq!(f, Fehler::RahmenZuLang);
}

// — UDP durch den Ring (M3-4) —

/// Vollstandiger UDP-Weg: abschicken, SLIRP-Echo abwarten, durch den
/// Ring lesen. Beweist Bau + Pfade zusammen: TX-Descriptor, SLIRP-Rolle,
/// RX-Descriptor, Laengen-Deutung, Pruefsumme — eine Kette.
#[test]
fn udp_echo_kommt_durch_den_ring_wieder() {
    let mut m = Mock::neu();
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    let marke = Marke {
        quell_ip: ROSS_IP,
        ziel_ip: SLIRP_IP,
        quell_port: 5555,
        ziel_port: 7,
    };
    s.udp_abschicken(&SLIRP_MAC, &marke, b"ROSS-UDP-1")
        .expect("Schicken");
    // Echo durch den Ring fischen (QEMU-Bremse: der Timer fischt erst).
    let fang = warte_auf_udp(&mut s, 4000).expect("Echo erwartet");
    assert_eq!(&fang.quell_mac, &SLIRP_MAC, "Gateway als Absender zurueck");
    assert_eq!(fang.marke, marke.umdrehen(), "Rueckweg: Marken gedreht");
    assert_eq!(&fang.daten[..fang.laenge], b"ROSS-UDP-1");
    assert!(fang.geprueft, "SLIRP antwortet mit berechneter Pruefsumme");
    let befund = s.befund;
    s.geraet_zurueck();
    assert_eq!(befund.gesendet, 1);
    assert_eq!(befund.empfangen, 1);
}

/// fremder Verkehr ist fuer den UDP-Leser Ballast: ARP- und Nicht-IPv4-
/// Rahmen ueberspringt er still (empfangen zaehlt weiter), echtes
/// UDP-Elend weist er benannt zurueck.
#[test]
fn udp_leser_ueberspringt_fremd_verkehr() {
    let mut m = Mock::neu();
    // Ballast vorlegen — er trifft ein, sobald der Treiber einschaltet.
    // Bewusst an EIGENE MAC adressiert: der Filter lasst ihn durch,
    // erst der UDP-Leser muss damit umgehen.
    let mut arp = fremder_broadcast_prober();
    arp[..6].copy_from_slice(&GERAT_MAC);
    m.vorlegen(arp);
    let mut typfremd = vec![0u8; 60];
    typfremd[..6].copy_from_slice(&GERAT_MAC);
    typfremd[12..14].copy_from_slice(&0x1234u16.to_be_bytes());
    m.vorlegen(typfremd);
    // ICMP (IPv4-Protokoll 1) — die Live-Abnahme lieferte genau das als
    // erste "Antwort" (Port unreachable). Fuer den UDP-Leser Ballast.
    let mut icmp = vec![0u8; 60];
    {
        // Kleiner IPv4-Kopf: Protokoll 1, Kopfpruefsumme nachrechnen.
        icmp[..6].copy_from_slice(&GERAT_MAC);
        icmp[6..12].copy_from_slice(&SLIRP_MAC);
        icmp[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
        icmp[14] = 0x45;
        icmp[16..18].copy_from_slice(&28u16.to_be_bytes()); // 20 Kopf + 8 ICMP
        icmp[14 + 8] = 64; // TTL
        icmp[14 + 9] = 1; // Protokoll ICMP
        icmp[14 + 10] = 0;
        icmp[14 + 11] = 0;
        let klang = paket::pruefsumme(&icmp[14..34]);
        icmp[14 + 10..14 + 12].copy_from_slice(&klang.to_be_bytes());
        icmp[34] = 3; // Type: Destination Unreachable
    }
    m.vorlegen(icmp);
    // TCP-Segment (Protokoll 6) — fuer den UDP-Leser ebenfalls Ballast.
    let tcp = rossnet::paket::tcp_bauen(
        &SLIRP_MAC,
        &GERAT_MAC,
        &Marke {
            quell_ip: SLIRP_IP,
            ziel_ip: ROSS_IP,
            quell_port: 7,
            ziel_port: 5555,
        },
        1,
        0,
        rossnet::paket::FAHNE_SYN | rossnet::paket::FAHNE_ACK,
        1024,
        b"",
    )
    .map(|(f, l)| f[..l].to_vec())
    .expect("Segment");
    m.vorlegen(tcp);
    // Echtes UDP-Elend: ein Pruefsummen-Stuemper vom Gateway.
    let marke = Marke {
        quell_ip: SLIRP_IP,
        ziel_ip: ROSS_IP,
        quell_port: 7,
        ziel_port: 5555,
    };
    let (feld, la) = paket::udp_bauen(&SLIRP_MAC, &GERAT_MAC, &marke, b"x").unwrap();
    let mut boese = feld[..la].to_vec();
    // Datenanfang ist 42 (14+20+8); das eine Nutzdaten-Byte kippen —
    // nicht das Polster dahinter (das deckt die Pruefsumme nicht).
    boese[42] ^= 0x01;
    m.vorlegen(boese);
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    // Die Uhr durchstehen, bis der Stuemper benannt zurueckkommt: die
    // beiden Ballast-Rahmen lauft der Leser still durch (Ok(None)).
    let mut elend = None;
    for _ in 0..4000 {
        s.wanduhr();
        match s.udp_abholen() {
            Ok(None) => {}
            Ok(Some(_)) => panic!("Ballast-test findet ein Datagramm"),
            Err(f) => {
                elend = Some(f);
                break;
            }
        }
    }
    assert_eq!(
        elend,
        Some(PaketFehler::PruefsummeUdp),
        "Stuemper wird benannt, nicht verschluckt"
    );
    let befund = s.befund;
    s.geraet_zurueck();
    assert_eq!(befund.empfangen, 5, "der Ring zahlte alle fuenf");
}

/// Zwei Datagramme hintereinander: der Ring laeuft nach, die Marken
/// bleiben sauber getrennt.
#[test]
fn zwei_udp_echo_hinters_sind_zwei_faelle() {
    let mut m = Mock::neu();
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    let marke = |port| Marke {
        quell_ip: ROSS_IP,
        ziel_ip: SLIRP_IP,
        quell_port: port,
        ziel_port: 7,
    };
    s.udp_abschicken(&SLIRP_MAC, &marke(5001), b"EINS").unwrap();
    s.udp_abschicken(&SLIRP_MAC, &marke(5002), b"ZWEI").unwrap();
    let eins = warte_auf_udp(&mut s, 4000).expect("erster Echo erwartet");
    let zwei = warte_auf_udp(&mut s, 4000).expect("zweiter Echo erwartet");
    assert_eq!(eins.marke.quell_port, 7);
    assert_eq!(eins.marke.ziel_port, 5001);
    assert_eq!(&eins.daten[..eins.laenge], b"EINS");
    assert_eq!(zwei.marke.ziel_port, 5002);
    assert_eq!(&zwei.daten[..zwei.laenge], b"ZWEI");
    let befund = s.befund;
    s.geraet_zurueck();
    assert_eq!(befund.gesendet, 2);
    assert_eq!(befund.empfangen, 2);
}

/// udp_antwort_senden dreht die Marke und trifft zurueck zum Absender.
#[test]
fn antwort_senden_traegt_den_rueckweg() {
    let mut m = Mock::neu();
    // Frame von "fremd" (00:11:22:33:44:55, Port 5555) vorlegen.
    let marke = Marke {
        quell_ip: [192, 168, 1, 5],
        ziel_ip: ROSS_IP,
        quell_port: 5555,
        ziel_port: 7,
    };
    let fremd_mac = [0x00, 0x11, 0x22, 0x33, 0x44, 0x55];
    let (feld, la) = paket::udp_bauen(&fremd_mac, &GERAT_MAC, &marke, b"HALLO").unwrap();
    m.vorlegen(feld[..la].to_vec());
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    let fang = warte_auf_udp(&mut s, 4000).expect("HALLO erwartet");
    assert_eq!(&fang.quell_mac, &fremd_mac);
    assert_eq!(&fang.daten[..fang.laenge], b"HALLO");
    // Ross antwortet — Rahmen goes an fremd_mac mit Rueckweg-Marke.
    s.udp_antwort_senden(&fang, b"TSCHUES").unwrap();
    let rahmen = {
        let m = s.geraet_zurueck();
        m.gesendet.last().expect("ein Rahmen").clone()
    };
    let d = paket::udp_lesen(&rahmen).expect("antwort ist lesbar");
    assert_eq!(&d.marke.quell_ip[..], &ROSS_IP[..]);
    assert_eq!(d.marke.quell_port, 7);
    assert_eq!(&d.marke.ziel_ip[..], &[192, 168, 1, 5][..]);
    assert_eq!(d.marke.ziel_port, 5555);
    assert_eq!(d.daten, b"TSCHUES");
    assert!(d.geprueft, "Ross rechnet die Pruefsumme selbst aus");
}

// — TCP-Lausch durch den Ring (M4-8) —

/// Der Rundlauf-Beweis, der dem Boot-Beweis (M4-Gate) Wirt-getreu
/// entspricht: ein Gast-Drehbuch (SYN, ACK, POST ueber der alten
/// 256er-Ringmauer, FIN) liegt als Vorboten-Verkehr auf dem Draht;
/// Ross' Lauscher liest Segment fuer Segment durch den echten
/// e1000-Ring, der HTTP-Leser setzt die Bitte zusammen, die Antwort
/// laeuft als PSH-Stuecke retour und beide Fahnenpaare schliessen.
#[test]
fn tcp_lausch_rundlauf_durch_den_ring() {
    use rossnet::http::{self, Methode};
    use rossnet::lausch::{Lausch, Zustand};
    use rossnet::paket::Segment;

    let gast = Marke {
        quell_ip: SLIRP_IP,
        ziel_ip: ROSS_IP,
        quell_port: 44_444,
        ziel_port: 8080,
    };
    let inhalt = "w10 w0 w3 w7 w5 w1 ".repeat(8);
    let leib_owned = format!(
        "{{\"model\":\"ross-mini\",\"messages\":[{{\"role\":\"user\",\"content\":\"{inhalt}\"}}]}}"
    );
    let leib = leib_owned.as_bytes();
    let mut bitte = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: 10.0.2.15\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        leib.len()
    )
    .into_bytes();
    bitte.extend_from_slice(leib);
    assert!(
        bitte.len() > 256,
        "die Bitte muss ueber die alte Ringmauer ragen"
    );

    // Das Drehbuch des Gastes — offen vorgeschleift, Ross' ISN ist 7.
    let seq0 = 1000u32;
    let drehbuch: Vec<(u32, u8, &[u8])> = vec![
        (seq0, FAHNE_SYN, b""),
        (seq0 + 1, FAHNE_ACK, b""),
        (seq0 + 1, FAHNE_PSH | FAHNE_ACK, &bitte),
        (seq0 + 1 + bitte.len() as u32, FAHNE_FIN | FAHNE_ACK, b""),
    ];
    let mut m = Mock::neu();
    for (seq, fahnen, daten) in &drehbuch {
        let (feld, laenge) = paket::tcp_bauen(
            &SLIRP_MAC, &GERAT_MAC, &gast, *seq, 8, *fahnen, 65535, daten,
        )
        .expect("Rahmen passt");
        m.vorbote.push(feld[..laenge].to_vec());
    }

    let mut lausch = Lausch::neu(ROSS_IP, 8080, 7);
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    let mut stoff: Vec<u8> = Vec::new();
    let mut antwort_feld: Vec<u8> = Vec::new();
    let mut beantwortet = false;
    for _ in 0..5000 {
        match s.tcp_abholen().expect("Leser spricht nie stumm") {
            Some(fang) => {
                let seg = Segment {
                    quell_mac: fang.quell_mac,
                    marke: fang.marke,
                    sequenz: fang.sequenz,
                    bestaetigung: fang.bestaetigung,
                    fahnen: fang.fahnen,
                    fenster: fang.fenster,
                    daten: &fang.daten[..fang.laenge],
                };
                for r in lausch.verarbeite(&seg) {
                    s.tcp_abschicken(
                        &r.ziel_mac,
                        &r.marke,
                        r.sequenz,
                        r.bestaetigung,
                        r.fahnen,
                        r.fenster,
                        &r.daten,
                    )
                    .expect("Antwortrahmen durch den Ring");
                }
                // Leser pumpen wie spaeter der Kernel — und beim
                // fertigen Request einmalig antworten und schliessen.
                let mut puffer = [0u8; 512];
                loop {
                    let n = lausch.nimm(&mut puffer);
                    if n == 0 {
                        break;
                    }
                    stoff.extend_from_slice(&puffer[..n]);
                }
                if !beantwortet && matches!(http::lese(&stoff), http::Schritt::Fertig(_)) {
                    beantwortet = true;
                    if let http::Schritt::Fertig(a) = http::lese(&stoff) {
                        assert_eq!(a.methode, Methode::Post);
                        assert_eq!(a.pfad, "/v1/chat/completions");
                        assert_eq!(&a.koerper[..], leib);
                    }
                    antwort_feld =
                        http::antwort(200, "OK", "application/json", br#"{"modell":"mini"}"#);
                    for r in lausch.senden(&antwort_feld) {
                        s.tcp_abschicken(
                            &r.ziel_mac,
                            &r.marke,
                            r.sequenz,
                            r.bestaetigung,
                            r.fahnen,
                            r.fenster,
                            &r.daten,
                        )
                        .expect("Antwort durch den Ring");
                    }
                    if let Some(r) = lausch.schliessen() {
                        s.tcp_abschicken(
                            &r.ziel_mac,
                            &r.marke,
                            r.sequenz,
                            r.bestaetigung,
                            r.fahnen,
                            r.fenster,
                            &r.daten,
                        )
                        .expect("Ross' FIN durch den Ring");
                    }
                }
            }
            None => {
                s.wanduhr(); // Uhr weiterticken lassen (Timer fischt ab).
            }
        }
        if lausch.zustand() == Zustand::Lauschend
            && beantwortet
            && s.tcp_abholen().unwrap().is_none()
        {
            break;
        }
    }
    let befund = s.befund;
    s.geraet_zurueck();

    // Der Gast hat alles gesagt und Ross hat gehoert: der Strom ist
    // bytegenau angekommen, die Antwort ist draht, beide Fahnen zu.
    assert!(beantwortet, "die Bitte kam nie vollstaendig durch den Ring");
    assert_eq!(stoff, bitte, "der Strom traf bytegenau auf");
    assert_eq!(
        lausch.zustand(),
        Zustand::Lauschend,
        "nach dem Gast-FIN gelauscht"
    );
    assert_eq!(
        befund.gesendet, 5,
        "SYN/ACK, Daten-ACK, Antwort, Ross-FIN, Gast-FIN-ACK"
    );

    // Und was draht ging, ist echtes TCP: die Antworten-Payload
    // rueckwaerts aus den PSH-Rahmen zusammengesetzt == das Feld.
    let mut stuecke: Vec<u8> = Vec::new();
    let mut sah_synack = false;
    let mut sah_fin = false;
    for rahmen in &m.gesendet {
        let f = paket::tcp_lesen(rahmen).expect("Ross' eigene Rahmen lesen sich");
        if f.fahnen & FAHNE_SYN != 0 {
            assert_eq!(f.sequenz, 7, "Ross' ISN sitzt auf dem draht");
            assert_eq!(f.bestaetigung, seq0 + 1);
            assert_eq!(f.marke.ziel_ip, SLIRP_IP);
            assert_eq!(f.marke.ziel_port, 44_444);
            sah_synack = true;
        }
        if f.fahnen & FAHNE_PSH != 0 {
            stuecke.extend_from_slice(f.daten);
        }
        if f.fahnen & FAHNE_FIN != 0 {
            sah_fin = true;
        }
    }
    assert!(sah_synack, "die Anmeldung ging durch den Ring");
    assert!(sah_fin, "Ross' FIN ging durch den Ring");
    assert_eq!(
        stuecke, antwort_feld,
        "die Antwort traf bytegenau auf dem draht auf"
    );
}

/// ARP-Antwortgeber (M4-8): Ross hoert die Broadcast-Rundfrage an sich
/// selbst (Filterbit BAM/BSE — das kann nur der Boot-Beweis zeigen),
/// beantwortet sie mit Name und Adresse, und das dazwischenliegende
/// TCP-Segment bleibt am gemeinsamen Cursor heil — keiner frisst dem
/// anderen die Rahmen als Ballast.
#[test]
fn arp_rundfrage_wird_beantwortet_tcp_bleibt_heil() {
    use rossnet::{ArpFrage, Eingang};

    // Rundfrage des Gateways: wer hat 10.0.2.15?
    let mut anfrage = vec![0xffu8; 6];
    anfrage.extend_from_slice(&SLIRP_MAC);
    anfrage.extend_from_slice(&0x0806u16.to_be_bytes()); // Ethertyp ARP
    anfrage.extend_from_slice(&1u16.to_be_bytes()); // htype Ethernet
    anfrage.extend_from_slice(&0x0800u16.to_be_bytes()); // ptype IPv4
    anfrage.push(6); // hlen
    anfrage.push(4); // plen
    anfrage.extend_from_slice(&1u16.to_be_bytes()); // op = Anfrage
    anfrage.extend_from_slice(&SLIRP_MAC); // sha
    anfrage.extend_from_slice(&SLIRP_IP); // spa
    anfrage.extend_from_slice(&[0u8; 6]); // tha noch leer
    anfrage.extend_from_slice(&ROSS_IP); // tpa = Ross
                                         // Dazwischen ein echtes TCP-Segment — derselbe Ring, derselbe Cursor.
    let marke = Marke {
        quell_ip: SLIRP_IP,
        ziel_ip: ROSS_IP,
        quell_port: 44_444,
        ziel_port: 8080,
    };
    let (feld, laenge) = paket::tcp_bauen(
        &SLIRP_MAC, &GERAT_MAC, &marke, 1000, 8, FAHNE_SYN, 65_535, b"",
    )
    .expect("Rahmen passt");
    let mut m = Mock::neu();
    m.vorlegen(anfrage);
    m.vorlegen(feld[..laenge].to_vec());
    let mut s = Steuerwerk::anschalten(&mut m).unwrap();
    // 1) Die Rundfrage kommt durch den Cursor an.
    let frage = loop {
        match s.eingang_abholen().expect("Eingang spricht nie stumm") {
            Some(Eingang::Arp(f)) => break f,
            Some(anderer) => panic!("ARP erwartet, kam {anderer:?}"),
            None => {
                s.wanduhr();
            }
        }
    };
    assert_eq!(
        frage,
        ArpFrage {
            quell_mac: SLIRP_MAC,
            quell_ip: SLIRP_IP,
            wer_ip: ROSS_IP,
        }
    );
    s.antworte_arp(&frage, &ROSS_IP)
        .expect("Antwort durch den Ring");
    // 2) Das dazwischenliegende SYN ueberlebt.
    let seg = loop {
        match s.eingang_abholen().expect("Eingang spricht nie stumm") {
            Some(Eingang::Tcp(f)) => break f,
            Some(anderer) => panic!("TCP erwartet, kam {anderer:?}"),
            None => {
                s.wanduhr();
            }
        }
    };
    assert_eq!(seg.sequenz, 1000);
    assert_ne!(seg.fahnen & FAHNE_SYN, 0);
    // 3) Der Antwortrahmen: Einzeladresse an den Fragesteller, op 2,
    //    Ross mit Namen (MAC) und Adresse (IP) in beide Richtungen.
    let rahmen = {
        let g = s.geraet_zurueck();
        g.gesendet.last().cloned()
    }
    .expect("ein Antwortrahmen");
    assert_eq!(&rahmen[..6], &SLIRP_MAC[..], "Einzeladresse");
    assert_eq!(&rahmen[6..12], &GERAT_MAC[..]);
    assert_eq!(&rahmen[12..14], &0x0806u16.to_be_bytes()[..]);
    assert_eq!(&rahmen[20..22], &2u16.to_be_bytes()[..], "op = Antwort");
    assert_eq!(&rahmen[22..28], &GERAT_MAC[..], "sha = Ross");
    assert_eq!(&rahmen[28..32], &ROSS_IP[..], "spa = Ross' IP");
    assert_eq!(&rahmen[32..38], &SLIRP_MAC[..], "tha = Fragesteller");
    assert_eq!(&rahmen[38..42], &SLIRP_IP[..], "tpa = seine IP");
}
