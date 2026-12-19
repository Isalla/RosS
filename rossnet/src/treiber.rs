//! Das Steuerwerk: e1000 ansprechen über eine einzige Naht.
//!
//! Reihenfolge des Anschaltens (jede Zahl gegen den QEMU-Spiegel
//! verifiziert, siehe Crate-Kopf):
//!
//! 1. TCTL/RCTL auf null (Werke stehen), CTRL.SLU setzen, Link abwarten.
//! 2. MAC aus EEPROM-Woertern 0..2 ueber EERD.
//! 3. RAL0/RAH0 beschreiben (der echte-Hardware-Weg; QEMU filtert
//!    zusaetzlich gegen seine werkseitige RA-Kopie).
//! 4. RX-Ring: 8 Legacy-Descriptor (128 B — Raster!), je ein
//!    Seitenpuffer, RCTL = EN|SECRC|SZ_2048, RDT = 7.
//! 5. TX-Ring: 8 Descriptor, TCTL = EN|PSP|CT|COLD.
//! 6. Ruecklese-Guards: RDLEN/TDLEN-Raster und RCTL.EN/TCTL.EN muessen
//!    so dastehen, wie hingeschrieben wurde (M2-14-Lektion: glauben ist
//!    keine Pruefung).

use crate::paket::{self, Marke, PaketFehler};
use crate::regs::*;
use crate::{Adresse, Befund, Fehler, Rahmen};

/// Die einzige Naht zwischen Treiber und Welt.
pub trait Geraet {
    /// 32-Bit-Register im MMIO-Fenster.
    fn reg_lesen(&mut self, off: u32) -> u32;
    fn reg_schreiben(&mut self, off: u32, wert: u32);
    /// Bytes aus Geraetsicht (RAM-Identitaet unter UEFI — keine IOMMU).
    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]);
    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]);
    /// Frischer, seiten-ausgerichteter Rahmen (4 KiB).
    fn seite_allozieren(&mut self) -> Result<u64, Fehler>;
    /// Wanduhr in Millisekunden (nur fuer Budgets).
    fn millis(&mut self) -> u64;
}

/// 8 Descriptor a 16 B = 128 B — kleinste rasterfeste Ringlaenge.
const RING: usize = 8;
/// RX-Puffergroesse: RCTL_SZ_2048 (M4-8). Der 256er-Puffer (M3) liess
/// keine ganzen HTTP-Rahmen — 1514 Byte passen jetzt durch den Ring.
const PUFFER_B: usize = 2048;
/// Nutzdaten durch den Ring: 2048 − 14 Eth − 20 IPv4 − 8 UDP.
pub const UDP_DATEN_MAX: usize = PUFFER_B - 42;
/// TCP-Nutzdaten durch den Ring: 2048 − 14 Eth − 20 IPv4 − 20 TCP.
/// (Der Draht selbst bleibt bei 1460 MSS — `tcp_bauen` kappt harter.)
pub const TCP_DATEN_MAX: usize = PUFFER_B - 54;
const RX_BASIS_IN_SEITE: u64 = (BESCH_LENGTH * RING) as u64; // 128
const LINK_BUDGET_MS: u64 = 2000;
const DD_BUDGET_MS: u64 = 100;
const EEPROM_BUDGET_MS: u64 = 100;

/// Ein durch den Ring geholtes UDP-Datagramm (M3-4): Marken, Prueflage
/// und die Nutzdaten **als eigenes Feld** — keine Leihgabe an den Ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UdpFang {
    /// MAC des Absenders.
    pub quell_mac: [u8; 6],
    /// Die vier Marken des Datagramms.
    pub marke: Marke,
    /// Nutzdaten (nur die ersten `laenge` Byte bedeuten etwas).
    pub daten: [u8; UDP_DATEN_MAX],
    /// Nutzdatenlaenge.
    pub laenge: usize,
    /// UDP-Pruefsumme war berechnet und wurde bestaetigt.
    pub geprueft: bool,
}

/// Ein durch den Ring geholtes TCP-Segment (M4-8): wie der [`UdpFang`]
/// mit **eigenem Feld** — keine Leihgabe an den Ring, der Lauscher darf
/// in Ruhe lesen, nachdem der Descriptor schon re-armed ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpFang {
    /// MAC des Absenders.
    pub quell_mac: [u8; 6],
    /// Die vier Marken des Segments.
    pub marke: Marke,
    /// Sequenznummer dieses Segments.
    pub sequenz: u32,
    /// Bestaetigung (nur mit ACK-Fahne bedeutsam).
    pub bestaetigung: u32,
    /// Fahnen-Bundel aus `paket::FAHNE_*`.
    pub fahnen: u8,
    /// Fenstergroesse des Senders.
    pub fenster: u16,
    /// Nutzdaten (nur die ersten `laenge` Byte bedeuten etwas).
    pub daten: [u8; TCP_DATEN_MAX],
    /// Nutzdatenlaenge.
    pub laenge: usize,
}

/// Eine ARP-Rundfrage durch den Ring (M4-8): der Fragesteller mit MAC
/// und IP und die erfragte IP. Ross beantwortet sie — ein Wirt, der
/// eine Bitte schicken will, muss Ross' MAC kennen, und erfragt ihn
/// sonst per Broadcast, den der Filter ohne BAM/BSE verwirft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArpFrage {
    /// MAC des Fragestellers.
    pub quell_mac: [u8; 6],
    /// IP des Fragestellers.
    pub quell_ip: [u8; 4],
    /// Erfragte IP (das `tpa`-Feld der Anfrage).
    pub wer_ip: [u8; 4],
}

/// Ein Eingang durch den Ring: TCP-Segment oder ARP-Anfrage. Beide
/// wohnen im selben Ring — eine Pumpe, die beide Arten bedient, muss
/// sie an einem Cursor lesen, damit keiner dem anderen die Rahmen als
/// Ballast frisst.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // TcpFang bleibt gestapelt — der Treiberweg kennt keinen Haufen.
pub enum Eingang {
    /// IPv4/TCP-Segment.
    Tcp(TcpFang),
    /// ARP-Rundfrage an irgendeine Adresse.
    Arp(ArpFrage),
}

/// Getriebener e1000: ein Geraet, zwei Ringe, Wanduhr-Budgets.
pub struct Steuerwerk<'g, G: Geraet> {
    geraet: &'g mut G,
    /// Descriptor-Seite: TX-Ring @0, RX-Ring @128.
    ring_seit: u64,
    /// Seite mit dem Sendefeld.
    send_seit: u64,
    /// Acht Empfangspuffer (je eine Seite, 256 B genutzt).
    puffer_seiten: [u64; RING],
    mac: [u8; 6],
    tx_marke: usize,
    lese_marke: usize,
    /// Der gelesene Befund (MAC, Link, Zaehlungen).
    pub befund: Befund,
}

impl<'g, G: Geraet> Steuerwerk<'g, G> {
    /// Geraet hochfahren: Link, MAC, Ringe. Fehler werden benannt.
    pub fn anschalten(geraet: &'g mut G) -> Result<Self, Fehler> {
        let mut s = Self {
            geraet,
            ring_seit: 0,
            send_seit: 0,
            puffer_seiten: [0; RING],
            mac: [0; 6],
            tx_marke: 0,
            lese_marke: 0,
            befund: Befund::default(),
        };
        // 1. Werke aus, Link erzwingen (SLU).
        s.geraet.reg_schreiben(TCTL, 0);
        s.geraet.reg_schreiben(RCTL, 0);
        let alt = s.geraet.reg_lesen(CTRL);
        s.geraet.reg_schreiben(
            CTRL,
            alt | CTRL_SLU | CTRL_SPD_1000 | CTRL_SWDPIN0 | CTRL_SWDPIN2,
        );
        let uhr = s.geraet.millis();
        loop {
            let status = s.geraet.reg_lesen(STATUS);
            s.befund.link_oben = status & STATUS_LU != 0;
            if s.befund.link_oben {
                break;
            }
            if s.geraet.millis().wrapping_sub(uhr) > LINK_BUDGET_MS {
                return Err(Fehler::KeinLink);
            }
            core::hint::spin_loop();
        }
        // 2. MAC aus dem EEPROM (Wort i = mac[2i] | mac[2i+1]<<8).
        for i in 0..3u32 {
            let wort = s.eeprom_wort(i)?;
            s.mac[(i as usize) * 2] = (wort & 0xff) as u8;
            s.mac[(i as usize) * 2 + 1] = (wort >> 8) as u8;
        }
        s.befund.mac = s.mac;
        // 3. eigene Adresse eintragen (Hardware-Pfad; QEMU haelt parallel
        //    seine werkseitige Kopie im RA-Feld und filtert gegen die).
        let ral = u32::from(s.mac[0])
            | (u32::from(s.mac[1]) << 8)
            | (u32::from(s.mac[2]) << 16)
            | (u32::from(s.mac[3]) << 24);
        let rah = u32::from(s.mac[4]) | (u32::from(s.mac[5]) << 8) | 0x8000_0000 | RAH_BSE;
        s.geraet.reg_schreiben(RAL0, ral);
        s.geraet.reg_schreiben(RAH0, rah);
        // 4. Seiten und RX-Ring.
        s.ring_seit = s.geraet.seite_allozieren()?;
        s.send_seit = s.geraet.seite_allozieren()?;
        for i in 0..RING {
            s.puffer_seiten[i] = s.geraet.seite_allozieren()?;
            s.ruende_rx_beschreiber(i);
        }
        s.setze_ring_basis(RDBAL, RDBAH, s.ring_seit + RX_BASIS_IN_SEITE);
        s.geraet.reg_schreiben(RDLEN, (RING * BESCH_LENGTH) as u32);
        if s.geraet.reg_lesen(RDLEN) != (RING * BESCH_LENGTH) as u32 {
            return Err(Fehler::RingAusDerFassung);
        }
        s.geraet
            .reg_schreiben(RCTL, RCTL_EN | RCTL_SECRC | RCTL_SZ_2048 | RCTL_BAM);
        if s.geraet.reg_lesen(RCTL) & RCTL_EN == 0 {
            return Err(Fehler::RingAusDerFassung);
        }
        // Kopf des Rings auf Null: RDH ueberlebt Abschalten und QEMUs
        // RST-Schreibung tut nichts — ohne diese Null wuerde ein zweiter
        // Besuch desselben Controllers die neuen Rahmen hinter dem alten
        // Cursor suchen, wo nie ein Descriptor mit DD liegt.
        s.geraet.reg_schreiben(RDH, 0);
        s.geraet.reg_schreiben(RDT, (RING - 1) as u32);
        // 5. TX-Ring.
        s.setze_ring_basis(TDBAL, TDBAH, s.ring_seit);
        s.geraet.reg_schreiben(TDLEN, (RING * BESCH_LENGTH) as u32);
        if s.geraet.reg_lesen(TDLEN) != (RING * BESCH_LENGTH) as u32 {
            return Err(Fehler::RingAusDerFassung);
        }
        s.geraet
            .reg_schreiben(TCTL, TCTL_EN | TCTL_PSP | TCTL_CT | TCTL_COLD);
        if s.geraet.reg_lesen(TCTL) & TCTL_EN == 0 {
            return Err(Fehler::RingAusDerFassung);
        }
        Ok(s)
    }

    /// Regeltor zu — Werke frei fuer spaettere Besitzer.
    pub fn abschalten(&mut self) {
        self.geraet.reg_schreiben(TCTL, 0);
        self.geraet.reg_schreiben(RCTL, 0);
    }

    /// Das Geraet zurueckgeben (mustertreu zu rosshda).
    pub fn geraet_zurueck(self) -> &'g mut G {
        self.geraet
    }

    /// Die Wanduhr des Geraets (fuer Pump-Schritte draussen).
    pub fn wanduhr(&mut self) -> u64 {
        self.geraet.millis()
    }

    /// Die eigene MAC aus dem EEPROM.
    pub fn mac(&self) -> [u8; 6] {
        self.mac
    }

    /// Einen Ethernet-Rahmen senden und die Descriptor-Quittung (DD)
    /// abwarten. Im Beweisbetrieb gilt: ein Rahmen auf einmal — der
    /// naechste erst nach Quittung (die Ring-Marke haelt den Tail frei).
    pub fn rahmen_senden(&mut self, rahmen: &[u8]) -> Result<(), Fehler> {
        if rahmen.len() > PUFFER_B {
            return Err(Fehler::RahmenZuLang);
        }
        let mut feld = [0u8; PUFFER_B];
        feld[..rahmen.len()].copy_from_slice(rahmen);
        // QEMU und echte Hardware polstern via TCTL.PSP; Ross polstert
        // selbst bis Ethernet-Mindestlaenge — dann ist das Feld identisch.
        let laenge = rahmen.len().clamp(RAHMEN_MIN_B, PUFFER_B);
        let slot = self.tx_marke % RING;
        self.geraet.phys_schreiben(self.send_seit, &feld[..laenge]);
        self.schreibe_tx_beschreiber(slot, self.send_seit, laenge as u16);
        self.geraet.reg_schreiben(TDT, ((slot + 1) % RING) as u32);
        // Quittung: QEMU schreibt DD synchron zum TDT-Griff zurueck;
        // das Budget faengt nur taube Steine (TCTL.EN fehlt, Ring aus).
        let uhr = self.geraet.millis();
        loop {
            if self.tx_beschreiber_quittiert(slot) {
                break;
            }
            if self.geraet.millis().wrapping_sub(uhr) > DD_BUDGET_MS {
                return Err(Fehler::SendenOhneQuittung);
            }
            core::hint::spin_loop();
        }
        self.tx_marke = (slot + 1) % RING;
        self.befund.gesendet += 1;
        Ok(())
    }

    /// UDP-Datagramm abschicken (M3-4): Kopf und Pruefsummen rechnet
    /// [`paket`](crate::paket), der Rahmen laeuft durch denselben
    /// Treibenpfad wie ARP (inklusive-DD-Quittung). `ziel_mac` bringt
    /// der Aufrufer mit — den Wegweiser erfragt er vorher (`wer_frage`,
    /// Antwort per `rahmen_abholen`).
    pub fn udp_abschicken(
        &mut self,
        ziel_mac: &[u8; 6],
        marke: &Marke,
        daten: &[u8],
    ) -> Result<(), Fehler> {
        let Some((feld, laenge)) = paket::udp_bauen(&self.mac, ziel_mac, marke, daten) else {
            return Err(Fehler::RahmenZuLang);
        };
        self.rahmen_senden(&feld[..laenge])
    }

    /// Antwort auf einen [`UdpFang`]: derselbe Weg, Marke umgedreht.
    pub fn udp_antwort_senden(&mut self, fang: &UdpFang, daten: &[u8]) -> Result<(), Fehler> {
        self.udp_abschicken(&fang.quell_mac, &fang.marke.umdrehen(), daten)
    }

    /// TCP-Segment abschicken (M4-8): Kopf und Pruefsummen rechnet
    /// [`paket`](crate::paket), der Rahmen laeuft durch denselben
    /// Treibenpfad wie ARP und UDP (inklusive-DD-Quittung). Die Zahlen
    /// bringt der [`Lausch`](crate::lausch::Lausch) als [`Rauschung`].
    #[allow(clippy::too_many_arguments)]
    pub fn tcp_abschicken(
        &mut self,
        ziel_mac: &[u8; 6],
        marke: &Marke,
        sequenz: u32,
        bestaetigung: u32,
        fahnen: u8,
        fenster: u16,
        daten: &[u8],
    ) -> Result<(), Fehler> {
        let Some((feld, laenge)) = paket::tcp_bauen(
            &self.mac,
            ziel_mac,
            marke,
            sequenz,
            bestaetigung,
            fahnen,
            fenster,
            daten,
        ) else {
            return Err(Fehler::RahmenZuLang);
        };
        self.rahmen_senden(&feld[..laenge])
    }

    /// Antwort auf einen [`TcpFang`]: derselbe Weg, Marke umgedreht —
    /// der Lauscher reicht Gegen-Marke und Gegen-MAC weiter.
    pub fn tcp_antwort_senden(
        &mut self,
        fang: &TcpFang,
        sequenz: u32,
        bestaetigung: u32,
        fahnen: u8,
        fenster: u16,
        daten: &[u8],
    ) -> Result<(), Fehler> {
        self.tcp_abschicken(
            &fang.quell_mac,
            &fang.marke.umdrehen(),
            sequenz,
            bestaetigung,
            fahnen,
            fenster,
            daten,
        )
    }

    /// ARP-Anfrage "wer hat ziel_ip?" senden; von_ip legt Ross fest
    /// (QEMU-SLIRP beantwortet jede Anfrage an sein Gateway-Netz).
    pub fn wer_frage(&mut self, von_ip: [u8; 4], ziel_ip: [u8; 4]) -> Result<(), Fehler> {
        let mut feld = [0u8; RAHMEN_KOPF_B + ARP_LAENGE_B];
        feld[..6].copy_from_slice(&[0xff; 6]);
        feld[6..12].copy_from_slice(&self.mac);
        feld[12..14].copy_from_slice(&ETHERTYP_ARP.to_be_bytes());
        let a = RAHMEN_KOPF_B;
        feld[a..a + 2].copy_from_slice(&1u16.to_be_bytes()); // htype Ethernet
        feld[a + 2..a + 4].copy_from_slice(&0x0800u16.to_be_bytes()); // ptype IPv4
        feld[a + 4] = 6;
        feld[a + 5] = 4;
        feld[a + 6..a + 8].copy_from_slice(&ARP_OP_ANFRAGE.to_be_bytes());
        feld[a + 8..a + 14].copy_from_slice(&self.mac); // sha
        feld[a + 14..a + 18].copy_from_slice(&von_ip); // spa
                                                       // tha bleibt null (unbekannt), tpa = Gefragter.
        feld[a + 24..a + 28].copy_from_slice(&ziel_ip);
        self.rahmen_senden(&feld)
    }

    /// Eine ARP-Anfrage an die eigene IP beantworten: Fragesteller wird
    /// Ziel, Ross nennt MAC und IP. Seit M4-8 die Pflichtübung jedes
    /// Dienstes — die `wer_frage`-Anfrage lernt nur dem Gateway Ross
    /// kennen, nicht jedem Wirt, der zuerst klopft.
    pub fn antworte_arp(&mut self, frage: &ArpFrage, eigene_ip: &[u8; 4]) -> Result<(), Fehler> {
        let mut feld = [0u8; RAHMEN_KOPF_B + ARP_LAENGE_B];
        feld[..6].copy_from_slice(&frage.quell_mac);
        feld[6..12].copy_from_slice(&self.mac);
        feld[12..14].copy_from_slice(&ETHERTYP_ARP.to_be_bytes());
        let a = RAHMEN_KOPF_B;
        feld[a..a + 2].copy_from_slice(&1u16.to_be_bytes()); // htype Ethernet
        feld[a + 2..a + 4].copy_from_slice(&0x0800u16.to_be_bytes()); // ptype IPv4
        feld[a + 4] = 6;
        feld[a + 5] = 4;
        feld[a + 6..a + 8].copy_from_slice(&ARP_OP_ANTWORT.to_be_bytes());
        feld[a + 8..a + 14].copy_from_slice(&self.mac); // sha
        feld[a + 14..a + 18].copy_from_slice(eigene_ip); // spa
        feld[a + 18..a + 24].copy_from_slice(&frage.quell_mac); // tha
        feld[a + 24..a + 28].copy_from_slice(&frage.quell_ip); // tpa
        self.rahmen_senden(&feld)
    }

    /// Naechsten gelieferten Rahmen abholen, deuten und den Descriptor
    /// re-armed zurueckgeben. None heisst: noch nichts da.
    pub fn rahmen_abholen(&mut self) -> Result<Option<Rahmen>, Fehler> {
        let mut feld = [0u8; PUFFER_B];
        match self.rahmen_kopieren(&mut feld)? {
            Some(gerahmt) => Ok(Some(deute_rahmen(&feld[..gerahmt])?)),
            None => Ok(None),
        }
    }

    /// Datagramme durch den Ring (M3-4): holt den naechsten gelieferten
    /// Rahmen und gibt nur IPv4/UDP-Datagramme her. Fremdverkehr
    /// (ARP, andere Ether-Typen, andere IPv4-Protokolle wie ICMP,
    /// Stuemper unter Kopflaenge) ist diesem Leser Ballast — er
    /// ueberspringt ihn still (der Treiber-Zaehler `empfangen` zaehlt
    /// weiter); echtes UDP-Elend (Pruefsumme, Laengen-Widerspruch)
    /// kommt als benannter [`PaketFehler`] heraus.
    pub fn udp_abholen(&mut self) -> Result<Option<UdpFang>, PaketFehler> {
        let mut feld = [0u8; PUFFER_B];
        let gerahmt = match self.rahmen_kopieren(&mut feld) {
            Ok(Some(g)) => g,
            // Noch nichts da — oder ein Schad-Rahmen, den der Ring
            // schon verworfen und re-armed hat: hier Ballast.
            Ok(None) | Err(_) => return Ok(None),
        };
        match paket::udp_lesen(&feld[..gerahmt]) {
            Ok(d) => {
                if d.daten.len() > UDP_DATEN_MAX {
                    return Err(PaketFehler::DatenZuLang);
                }
                let mut daten = [0u8; UDP_DATEN_MAX];
                daten[..d.daten.len()].copy_from_slice(d.daten);
                Ok(Some(UdpFang {
                    quell_mac: d.quell_mac,
                    marke: d.marke,
                    daten,
                    laenge: d.daten.len(),
                    geprueft: d.geprueft,
                }))
            }
            // Fremdverkehr ist Ballast, keinUDP-Elend: andere Ether-Typen,
            // zu kurze Stuemper und **andere IPv4-Protokolle** (die Live-
            // Abnahme brachte ICMP port-unreachable zurueck — Protocol 1).
            Err(PaketFehler::KeinIpv4(_) | PaketFehler::KeinUdp(_) | PaketFehler::KopfZuKurz) => {
                Ok(None)
            }
            Err(f) => Err(f),
        }
    }

    /// TCP-Segmente durch den Ring (M4-8): dasselbe Muster wie der
    /// UDP-Leser — Fremdverkehr (ARP, andere Ether-Typen, andere
    /// IPv4-Protokolle, zu kurze Stuemper) ist Ballast und wird
    /// still uebersprungen; echtes TCP-Elend (Pruefsumme, Laengen-
    /// Widerspruch) kommt als benannter [`PaketFehler`].
    pub fn tcp_abholen(&mut self) -> Result<Option<TcpFang>, PaketFehler> {
        let mut feld = [0u8; PUFFER_B];
        let gerahmt = match self.rahmen_kopieren(&mut feld) {
            Ok(Some(g)) => g,
            Ok(None) | Err(_) => return Ok(None),
        };
        self.tcp_fangen(&feld[..gerahmt])
    }

    /// Ein Eingang durch den Ring: ARP-Anfrage oder TCP-Segment, am
    /// selben Cursor gelesen. Für Pumpen, die beide Arten bedienen —
    /// die getrennten `tcp_abholen`/`udp_abholen` würden dem anderen
    /// die Rahmen als Ballast fressen.
    pub fn eingang_abholen(&mut self) -> Result<Option<Eingang>, PaketFehler> {
        let mut feld = [0u8; PUFFER_B];
        let gerahmt = match self.rahmen_kopieren(&mut feld) {
            Ok(Some(g)) => g,
            Ok(None) | Err(_) => return Ok(None),
        };
        let a = RAHMEN_KOPF_B;
        let typ = u16::from_be_bytes([feld[12], feld[13]]);
        if typ == ETHERTYP_ARP && gerahmt >= RAHMEN_KOPF_B + ARP_LAENGE_B {
            if u16::from_be_bytes([feld[a + 6], feld[a + 7]]) == ARP_OP_ANFRAGE {
                let mut quell_mac = [0u8; 6];
                quell_mac.copy_from_slice(&feld[a + 8..a + 14]);
                let mut quell_ip = [0u8; 4];
                quell_ip.copy_from_slice(&feld[a + 14..a + 18]);
                let mut wer_ip = [0u8; 4];
                wer_ip.copy_from_slice(&feld[a + 24..a + 28]);
                return Ok(Some(Eingang::Arp(ArpFrage {
                    quell_mac,
                    quell_ip,
                    wer_ip,
                })));
            }
            return Ok(None);
        }
        self.tcp_fangen(&feld[..gerahmt])
            .map(|opt| opt.map(Eingang::Tcp))
    }

    /// Segmentdeutung eines geholten Rahmens: TCP mit eigenem Feld oder
    /// stilles `None` fuer jeden anderen Ethertyp.
    fn tcp_fangen(&mut self, feld: &[u8]) -> Result<Option<TcpFang>, PaketFehler> {
        match paket::tcp_lesen(feld) {
            Ok(s) => {
                if s.daten.len() > TCP_DATEN_MAX {
                    return Err(PaketFehler::DatenZuLang);
                }
                let mut daten = [0u8; TCP_DATEN_MAX];
                daten[..s.daten.len()].copy_from_slice(s.daten);
                Ok(Some(TcpFang {
                    quell_mac: s.quell_mac,
                    marke: s.marke,
                    sequenz: s.sequenz,
                    bestaetigung: s.bestaetigung,
                    fahnen: s.fahnen,
                    fenster: s.fenster,
                    daten,
                    laenge: s.daten.len(),
                }))
            }
            Err(PaketFehler::KeinIpv4(_) | PaketFehler::KeinTcp(_) | PaketFehler::KopfZuKurz) => {
                Ok(None)
            }
            Err(f) => Err(f),
        }
    }

    /// Ring-Lesestrecke: Descriptor pruefen, Feld kopieren, re-armen.
    /// `Ok(None)` = noch nichts geliefert; Laengen-/EOP-Verstoesse sind
    /// benannte [`Fehler`], der Descriptor bleibt re-armed zurueck.
    fn rahmen_kopieren(&mut self, feld: &mut [u8; PUFFER_B]) -> Result<Option<usize>, Fehler> {
        let basis = self.ring_seit + RX_BASIS_IN_SEITE;
        let idx = self.lese_marke % RING;
        let mut d = [0u8; BESCH_LENGTH];
        self.geraet
            .phys_lesen(basis + (idx * BESCH_LENGTH) as u64, &mut d);
        if d[RXD_STATUS] & RXD_DD == 0 {
            return Ok(None);
        }
        let laenge = u16::from_le_bytes([d[RXD_LAENGE], d[RXD_LAENGE + 1]]);
        if d[RXD_STATUS] & RXD_EOP == 0 || laenge == 0 || usize::from(laenge) > PUFFER_B {
            // Kein Paketende oder unsinnige Laenge — Descriptor
            // verwerfen, re-armen, Fehler melden (QEMUs Zustand bleibt
            // konsistent, der Ring laeuft weiter).
            self.ruende_rx_beschreiber(idx);
            self.geraet.reg_schreiben(RDT, idx as u32);
            self.lese_marke = (idx + 1) % RING;
            if laenge == 0 || usize::from(laenge) > PUFFER_B {
                return Err(Fehler::RahmenZuLang);
            }
            return Err(Fehler::FehlerhafterRahmen);
        }
        let gerahmt = usize::from(laenge);
        self.geraet
            .phys_lesen(self.puffer_seiten[idx], &mut feld[..gerahmt]);
        // Re-arm: Puffer wieder freigeben, Status null, Tail nachziehen.
        self.ruende_rx_beschreiber(idx);
        self.geraet.reg_schreiben(RDT, idx as u32);
        self.lese_marke = (idx + 1) % RING;
        self.befund.empfangen += 1;
        Ok(Some(gerahmt))
    }

    // — intern —

    fn eeprom_wort(&mut self, index: u32) -> Result<u16, Fehler> {
        if index > EEPROM_MAX_INDEX {
            return Err(Fehler::GeraetAntwortetNicht("EEPROM-Index"));
        }
        self.geraet
            .reg_schreiben(EERD, EERD_START | (index << EERD_ADRESSE_SHIFT));
        let uhr = self.geraet.millis();
        loop {
            let v = self.geraet.reg_lesen(EERD);
            if v & EERD_DONE != 0 {
                return Ok(((v >> EERD_DATEN_SHIFT) & 0xffff) as u16);
            }
            if self.geraet.millis().wrapping_sub(uhr) > EEPROM_BUDGET_MS {
                return Err(Fehler::GeraetAntwortetNicht("EEPROM"));
            }
            core::hint::spin_loop();
        }
    }

    fn setze_ring_basis(&mut self, bal: u32, bah: u32, basis: u64) {
        self.geraet.reg_schreiben(bal, basis as u32);
        self.geraet.reg_schreiben(bah, (basis >> 32) as u32);
    }

    fn schreibe_tx_beschreiber(&mut self, idx: usize, adr: u64, laenge: u16) {
        let mut d = [0u8; BESCH_LENGTH];
        d[TXD_ADR..8].copy_from_slice(&adr.to_le_bytes());
        // lower.data = laenge | cso<<16 | cmd<<24; cmd: EOP|IFCS|RS.
        let cmd = TXD_CMD_EOP | TXD_CMD_IFCS | TXD_CMD_RS;
        let lower = u32::from(laenge) | (cmd << 24);
        d[TXD_LOWER..12].copy_from_slice(&lower.to_le_bytes());
        // upper (status) bewusst null — QEMU OR-t DD hinein.
        let ziel = self.ring_seit + (idx * BESCH_LENGTH) as u64;
        self.geraet.phys_schreiben(ziel, &d);
    }

    fn tx_beschreiber_quittiert(&mut self, idx: usize) -> bool {
        let mut d = [0u8; BESCH_LENGTH];
        let quell = self.ring_seit + (idx * BESCH_LENGTH) as u64;
        self.geraet.phys_lesen(quell, &mut d);
        d[TXD_UPPER] & TXD_DD != 0
    }

    /// RX-Descriptor frisch: Pufferadresse setzen, Rest null.
    fn ruende_rx_beschreiber(&mut self, idx: usize) {
        let mut d = [0u8; BESCH_LENGTH];
        d[..8].copy_from_slice(&self.puffer_seiten[idx].to_le_bytes());
        let ziel = self.ring_seit + RX_BASIS_IN_SEITE + (idx * BESCH_LENGTH) as u64;
        self.geraet.phys_schreiben(ziel, &d);
    }
}

/// Rahmen deuten (Laenge ist schon geprueft).
fn deute_rahmen(feld: &[u8]) -> Result<Rahmen, Fehler> {
    if feld.len() < RAHMEN_KOPF_B {
        return Err(Fehler::FehlerhafterRahmen);
    }
    let typ = u16::from_be_bytes([feld[12], feld[13]]);
    if typ != ETHERTYP_ARP {
        return Ok(Rahmen::SonstigerEthertyp(typ));
    }
    if feld.len() < RAHMEN_KOPF_B + ARP_LAENGE_B {
        return Err(Fehler::FehlerhafterRahmen);
    }
    let a = RAHMEN_KOPF_B;
    let op = u16::from_be_bytes([feld[a + 6], feld[a + 7]]);
    let mut senden = Adresse {
        mac: [0; 6],
        ip: [0; 4],
    };
    senden.mac.copy_from_slice(&feld[a + 8..a + 14]);
    senden.ip.copy_from_slice(&feld[a + 14..a + 18]);
    match op {
        ARP_OP_ANFRAGE => {
            let mut wer = [0; 4];
            wer.copy_from_slice(&feld[a + 24..a + 28]);
            Ok(Rahmen::ArpAnfrage { senden, wer })
        }
        ARP_OP_ANTWORT => Ok(Rahmen::ArpAntwort { senden }),
        anderes => Ok(Rahmen::ArpUnbekannt(anderes)),
    }
}
