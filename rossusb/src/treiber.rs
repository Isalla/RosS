//! Der xHCI-Host-Treiber (gepollt) und die HID-Boot-Tastatur darüber.
//!
//! Reihenfolge in [`Steuerwerk::anschalten`] — jeder Schritt gegen
//! QEMUs `hw/usb/hcd-xhci.c` verifiziert (Crate-Kopf in `lib.rs`):
//!
//! 1. Capability-Raster prüfen, HCRST, HCH abwarten.
//! 2. PAGESIZE-bit0-Guard, Seiten holen und nullen.
//! 3. Ereignis-Ring zuerst (ERSTSZ=1 → ERSTBA → ERDP), weil jedes
//!    Ereignis vor ERDP den Controller tötet (ERDP-Ausserhalb-Prüfung).
//! 4. DCBAA + Kommando-Ring (CRCR) + CONFIG, dann RUN.
//! 5. Port-Scan (CCS, Geschwindigkeit), Port-Power, PR-Reset, U0-Guard.
//! 6. ENABLE_SLOT → DCBAA[slot]=Ausgangs-Kontext → ADDRESS_DEVICE,
//!    jeweils mit Rücklese-Guard (glauben ist keine Prüfung).
//! 7. GET_DESCRIPTOR device/config über Steuer-Übertragungen mit harter
//!    Längen-Kappe, Parsing auf Boot-Tastatur-Schnittstelle + IN-Meldepunkt.
//! 8. SET_CONFIGURATION, SET_PROTOCOL(boot), CONFIGURE_ENDPOINTS
//!    (add = Slot-Bit | Meldepunkt-Bit), Rücklese-Guards.
//! 9. Ersten Melde-TD bewaffnen; ab da ist [`Steuerwerk::abfrage`] der
//!    einzige Eingang für Tastenberichte.
//!
//! QEMU-Besonderheiten, die dieser Treiber bewusst ausnutzt (alle im Mock
//! nachgebaut): Kommandos laufen synchron auf den Doorbell-Schrieb an
//! Stelle 0; der Kommando-Ring wird vor jedem Kommando über CRCR-High neu
//! verankert (QEMU setzt dort Lesezeiger und CCS zurück, der Ring läuft
//! nie über ein Link-TRB um); der Ereignis-Ring ist flach (kein Link-TRB,
//! Producer-Kipp der PCS). An echter Hardware gelten die Link-TRB-Regeln
//! des xHCI-Protokolls — die Abhängigkeit steht hier, nicht im Code.

use crate::hid::{self, Bericht, Taste, Zustand, BERICHT_B};
use crate::regs::*;
use crate::Fehler;

/// Die Naht zum Wirt: Register (32 Bit), RAM in 8-Byte-Körnern,
/// frische Seiten und eine Millisekunden-Wanduhr.
pub trait Geraet {
    /// 32-Bit-MMIO-Lesezugriff auf den Controller (Offset ab BAR0).
    fn reg_lesen(&self, offset: u32) -> u32;
    /// 32-Bit-MMIO-Schreibzugriff.
    fn reg_schreiben(&mut self, offset: u32, wert: u32);
    /// 8 Byte RAM lesend (Adresse 8-Byte-aligniert, DMA-Sicht des Geräts).
    fn phys_lesen(&self, addr: u64) -> u64;
    /// 8 Byte RAM schreibend.
    fn phys_schreiben(&mut self, addr: u64, wert: u64);
    /// Frische, zusammenhängende 4-KiB-Seite (physikalisch; der Treiber
    /// nullt selbst, was er braucht).
    fn seite_allozieren(&mut self) -> Result<u64, Fehler>;
    /// Wanduhr in Millisekunden seit Systembeginn.
    fn millis(&self) -> u64;
}

/// Was angeschlossen wurde — für Kennzeichnung und Protokollzeilen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geraetekennung {
    pub hersteller: u16,
    pub produkt: u16,
    /// USB-Schnittstellennummer der Boot-Tastatur.
    pub schnittstelle: u8,
    /// Maximale Paketgröße des Meldepunkts (Boot-Berichte sind 8 Byte).
    pub paketgroesse: u8,
}

/// Harte Obergrenze für Descriptor-Längen (§17: was über die Kappe
/// hinausweist, wird Absage, nicht Puffergrenzfall).
const KAPPE_DESCRIPTOR: usize = 512;

/* ---------- Seiten-Layout (Seite C = seite_strukturen) ----------

   Offset  Inhalt
        0   DCBAA (32 × u64)
      256   ERST-Tabelle (1 Segment, 64-Byte-aligniert)
      512   Eingabe-Kontext (Kopf + Slot + EP0..EP3)
     1024   Puffer-Anfang:
   1024..1536   Descriptor-Puffer (Kappe 512 B)
   1536..1544   Bericht-Puffer (8 B)
   2048..2304   Steuer-Ring, 16 TRB (Link an Stelle 15)
   2304..2560   Melde-Ring, 16 TRB (Link an Stelle 15)

   Kommando-Ring (Seite A) und Ereignis-Ring (Seite B) liegen je auf
   einer eigenen Seite; der Ausgangs-Kontext auf Seite D.
*/
const C_DCBAAP: u64 = 0;
const C_ERST: u64 = 256;
const C_EINGABE: u64 = 512;
const C_PUFFER: u64 = 1024;
const C_BERICHT: u64 = 1536;
const C_STEUER_RING: u64 = 2048;
const C_MELDE_RING: u64 = 2304;

const RING_KAP_KOMMANDO: u32 = 256;
const RING_KAP_EREIGNIS: u32 = 256;
const RING_KAP_TD: u32 = 16;

/// Budgets in Millisekunden — überall Timeout statt Endlosschleife.
const BUDGET_HALTEP: u64 = 500;
const BUDGET_LAEUFT: u64 = 500;
const BUDGET_PORT: u64 = 3000;
const BUDGET_KOMMANDO: u64 = 2000;
const BUDGET_UEBERTRAGUNG: u64 = 2000;

/// Obergrenze fuer Anlaeufe im Wiederaufbau nach HCE (Poll-Betrieb). Ein
/// Mitfahrer (OVMFs XhciDxe bis ExitBootServices) vergiftet den Ereignis-
/// ring so lange, wie er existiert — und zwar auch mitten im Wiederaufbau,
/// denn dort warten Kommandoeereignisse im selben Giftfenster. Anlaeufe
/// ueber diese Kappe hinweg sind ein Ausfall, kein Zustand — dann endet
/// der Pfad benannt.
pub const KAPPE_WIEDERAUFBAU: u32 = 5;

/* ---------- TRB-Rohzugriff ---------- */

fn trb_lesen<G: Geraet + ?Sized>(g: &G, addr: u64) -> (u64, u32, u32) {
    let unteres = g.phys_lesen(addr);
    let oberes = g.phys_lesen(addr + 8);
    (
        unteres,
        (oberes & 0xffff_ffff) as u32,
        (oberes >> 32) as u32,
    )
}

fn trb_schreiben<G: Geraet + ?Sized>(
    g: &mut G,
    addr: u64,
    parameter: u64,
    status: u32,
    steuerung: u32,
) {
    g.phys_schreiben(addr, parameter);
    g.phys_schreiben(addr + 8, (status as u64) | ((steuerung as u64) << 32));
}

fn dw_lesen<G: Geraet + ?Sized>(g: &G, addr: u64) -> u32 {
    let wort = g.phys_lesen(addr & !7);
    if addr & 4 == 0 {
        (wort & 0xffff_ffff) as u32
    } else {
        (wort >> 32) as u32
    }
}

/// Einzelnes 32-Bit-Wort schreiben, ohne den 8-Byte-Nachbarn zu
/// verrücken (Read-Modify-Write).
fn dw_schreiben<G: Geraet + ?Sized>(g: &mut G, addr: u64, wert: u32) {
    let basis = addr & !7;
    let vorher = g.phys_lesen(basis);
    let neu = if addr & 4 == 0 {
        (vorher & 0xffff_ffff_0000_0000) | wert as u64
    } else {
        (vorher & 0x0000_0000_ffff_ffff) | ((wert as u64) << 32)
    };
    g.phys_schreiben(basis, neu);
}

fn bytes_lesen<G: Geraet + ?Sized>(g: &G, addr: u64, ziel: &mut [u8]) {
    let versatz = (addr & 7) as usize;
    let mut schreiber = 0usize;
    let mut wort_adresse = addr & !7;
    while schreiber < ziel.len() {
        let wort = g.phys_lesen(wort_adresse).to_le_bytes();
        let anfang = if schreiber == 0 { versatz } else { 0 };
        for b in &wort[anfang..] {
            if schreiber >= ziel.len() {
                break;
            }
            ziel[schreiber] = *b;
            schreiber += 1;
        }
        wort_adresse += 8;
    }
}

fn seite_nullen<G: Geraet + ?Sized>(g: &mut G, basis: u64) {
    for index in 0..512u64 {
        g.phys_schreiben(basis + index * 8, 0);
    }
}

/* ---------- Ring-Verfolgung (Erzeugerseite) ---------- */

/// Ein Host-Ring mit Link-TRB an der letzten Stelle. Regel (QEMU folgt
/// dem Link und kippt CCS bei TC=1): Wird der Link-Slot erreicht, wird
/// die Link-TRB mit dem AKTUELLEN C geschrieben, dann Zeiger auf 0 und
/// C gekippt — damit die nächste Runde den Link wiedererkennt.
#[derive(Debug, Clone, Copy)]
struct Ring {
    basis: u64,
    kapazitaet: u32,
    naechster: u32,
    ccs: u32,
}

/// Ergebnis einer Ring-Belegung: Stele für die neue TRB, gegebenenfalls
/// die Link-TRB (mit ihrem alten C), die vor dem Verbrauch neu
/// geschrieben werden muss, und der C-Wert der neuen Belegung.
#[derive(Debug, Clone, Copy)]
struct Belegter {
    stele: u64,
    link: Option<(u64, u32)>,
    ccs: u32,
}

impl Ring {
    fn neu(basis: u64, kapazitaet: u32) -> Self {
        Ring {
            basis,
            kapazitaet,
            naechster: 0,
            ccs: 1,
        }
    }

    fn link_stele(&self) -> u64 {
        self.basis + 16 * (self.kapazitaet - 1) as u64
    }

    /// Nächste TRB-Stele für einen TD-Schreiber; am Ring-Ende wird die
    /// Link-TRB zur Nachlieferung gemerkt (Schreiber ist der Aufrufer —
    /// so bleibt die Belegung frei von Gerätezugriffen).
    ///
    /// Der Umlauf liefert Index 0 **und** merkt Index 1 als nächste freie
    /// Stelle — sonst schreibt der naechste Aufrufer erneut auf Index 0,
    /// den der Controller schon verbraucht hat, und wartet für immer auf
    /// einen Zyklus-Bit, den nie jemand legt (bewiesen im QEMU-Trace:
    /// letzter Fetch 0x…1900, danach nur noch_consumer-Pings).
    fn belegen(&mut self) -> Belegter {
        if self.naechster + 1 >= self.kapazitaet {
            let link = self.link_stele();
            let alter = self.ccs;
            self.naechster = 1;
            self.ccs ^= 1;
            Belegter {
                stele: self.basis,
                link: Some((link, alter)),
                ccs: self.ccs,
            }
        } else {
            let stele = self.basis + 16 * self.naechster as u64;
            self.naechster += 1;
            Belegter {
                stele,
                link: None,
                ccs: self.ccs,
            }
        }
    }
}

/* ---------- Ereignisse ---------- */

#[derive(Debug, Clone, Copy)]
struct Ereignis {
    typ: u32,
    ccode: u32,
    slotid: u32,
    epid: u32,
    zeiger: u64,
}

/// Zustandsziel für [`warte`] — jede Variante hat ihren benannten Fehler.
enum WarteZiel {
    HCHAn,
    HCHAus,
    /// Port-Nummer; erreicht wenn PR=0, PED=1 und PLS=U0.
    PortBereit(u32),
}

/// Warten bis Zustandsziel, benannter Fehler bei Budget-Überschreitung.
/// Wanduhr muss vorankommen (echte Zeit oder Mock-Uhr); Endlosschleifen
/// gibt es nicht.
fn warte<G: Geraet + ?Sized>(g: &mut G, budget: u64, ziel: WarteZiel) -> Result<(), Fehler> {
    let beginn = g.millis();
    loop {
        match ziel {
            WarteZiel::HCHAn if g.reg_lesen(USBSTS) & USBSTS_HCH != 0 => return Ok(()),
            WarteZiel::HCHAus if g.reg_lesen(USBSTS) & USBSTS_HCH == 0 => return Ok(()),
            WarteZiel::PortBereit(port) => {
                let wert = g.reg_lesen(PORTSC_BASIS + PORTSC_SCHRITT * (port - 1));
                if wert & PORTSC_PR == 0
                    && wert & PORTSC_PED != 0
                    && (wert >> PORTSC_PLS_SHIFT) & 0xf == PLS_U0
                {
                    return Ok(());
                }
            }
            _ => {}
        }
        let jetzt = g.millis();
        if jetzt.saturating_sub(beginn) > budget {
            return Err(match ziel {
                WarteZiel::HCHAn => Fehler::HaltVerweigert("hcrst"),
                WarteZiel::HCHAus => Fehler::HaltVerweigert("anlauf"),
                WarteZiel::PortBereit(_) => Fehler::PortReset,
            });
        }
    }
}

/// Controller lebt noch? HCE ist ein Endzustand — nie erneut versuchen.
fn lebecheck<G: Geraet + ?Sized>(g: &G) -> Result<(), Fehler> {
    if g.reg_lesen(USBSTS) & USBSTS_HCE != 0 {
        return Err(Fehler::Controllerfehler("usbsts-hce"));
    }
    Ok(())
}

/* ---------- Das Steuerwerk ---------- */

/// Der gepollte Host-Controller mit einer gebundenen Boot-Tastatur.
pub struct Steuerwerk<'g, G: Geraet + ?Sized> {
    g: &'g mut G,
    kennung: Geraetekennung,
    port: u32,
    slotid: u32,
    seite_kommando: u64,
    seite_ereignis: u64,
    seite_strukturen: u64,
    seite_kontext: u64,
    steuer_ring: Ring,
    melde_ring: Ring,
    ereignis_index: u32,
    ereignis_pcs: u32,
    zustand: Zustand,
    /// Vorgemerkte Ereignisse aus der letzten `abfrage` (Verbrauch vom
    /// Anfang — die Reihenfolge bleibt, wie `flanke` sie gebaut hat).
    wartend: Bericht,
    getrennt: bool,
    konfigurationswert: u8,
    melde_intervall: u8,
    /// bisherige Wiederaufbauten nach HCE im Poll-Betrieb (Kappe:
    /// `KAPPE_WIEDERAUFBAU`)
    wiederaufbauten: u32,
}

/// Erster Fund einer Boot-Tastatur-Schnittstelle im Konfigurations-
/// descriptor; alles andere wird nicht interpretiert.
struct Meldepunkt {
    schnittstelle: u8,
    paketgroesse: u8,
    intervall: u8,
}

impl<'g, G: Geraet + ?Sized> Steuerwerk<'g, G> {
    /* ---------- Anschalten ---------- */

    pub fn anschalten(g: &'g mut G) -> Result<Self, Fehler> {
        let kap = g.reg_lesen(CAP_CAPLAENGE);
        if (kap & 0xff) != 0x40 || (kap >> 16) != 0x0100 {
            return Err(Fehler::RasterUnbekannt);
        }
        let seite_kommando = g.seite_allozieren()?;
        let seite_ereignis = g.seite_allozieren()?;
        let seite_strukturen = g.seite_allozieren()?;
        let seite_kontext = g.seite_allozieren()?;
        // Das Leerrennen der Seiten und der ganze Aufbau stecken in
        // `aufbau` — dort, wo auch der Wiederaufbau nach HCE andockt.
        let mut selbst = Steuerwerk {
            g,
            kennung: Geraetekennung {
                hersteller: 0,
                produkt: 0,
                schnittstelle: 0,
                paketgroesse: 0,
            },
            port: 0,
            slotid: 0,
            seite_kommando,
            seite_ereignis,
            seite_strukturen,
            seite_kontext,
            steuer_ring: Ring::neu(seite_strukturen + C_STEUER_RING, RING_KAP_TD),
            melde_ring: Ring::neu(seite_strukturen + C_MELDE_RING, RING_KAP_TD),
            ereignis_index: 0,
            ereignis_pcs: 1,
            zustand: Zustand::default(),
            wartend: Bericht::leer(),
            getrennt: false,
            konfigurationswert: 0,
            melde_intervall: 10,
            wiederaufbauten: 0,
        };
        selbst.aufbau()?;
        Ok(selbst)
    }

    /// Aufbau des Steuerwegs — von HCRST bis zum bewaffneten Melde-TD.
    /// Läuft beim ersten Anschalten und nach jedem Wiederaufbau
    /// (`wiederherstellen`); die Seiten bleiben, alles, was der Controller
    /// gesehen hat, wird neu gesetzt. Ein HCE löscht nur der HCRST —
    /// QEMUs USBSTS-Schreiblogik kennt für HCE kein W1C.
    fn aufbau(&mut self) -> Result<(), Fehler> {
        let kap = self.g.reg_lesen(CAP_CAPLAENGE);
        if (kap & 0xff) != 0x40 || (kap >> 16) != 0x0100 {
            return Err(Fehler::RasterUnbekannt);
        }
        let hcs1 = self.g.reg_lesen(CAP_HCS1);
        let mut plaetze = hcs1 & 0xff;
        let ports = (hcs1 >> 24) & 0xff;
        if plaetze == 0 || ports == 0 {
            return Err(Fehler::RasterUnbekannt);
        }
        if plaetze > 32 {
            plaetze = 32;
        }

        // Seiten neu leeren — wie beim ersten Anschalten. Ein Controller,
        // dessen Türchen klingelt, arbeitet jede gültige TD-Kette im RAM
        // ab, nicht nur die eben gelegte (QEMU ebenso wie echter Chip):
        // bliebe vom ersten Aufbau eine alte Kette stehen, verfeuerte der
        // erste Kick sie mit — und schriebe über Puffer hinweg, die Ross
        // gerade liest. Leerer RAM beendet die Kette sauber (TRB-Typ 0).
        {
            let g = &mut *self.g;
            for seite in [
                self.seite_kommando,
                self.seite_ereignis,
                self.seite_strukturen,
                self.seite_kontext,
            ] {
                seite_nullen(g, seite);
            }
        }

        // HCRST: harter Neustart, dann HCH abwarten.
        {
            let g = &mut *self.g;
            let cmd = g.reg_lesen(USBCMD);
            g.reg_schreiben(USBCMD, cmd | USBCMD_HCRST);
            warte(g, BUDGET_HALTEP, WarteZiel::HCHAn)?;
            lebecheck(g)?;
            if g.reg_lesen(PAGESIZE) & 1 == 0 {
                return Err(Fehler::Seitengroesse);
            }

            // Ereignis-Ring zuerst: jedes Ereignis, bevor ERDP steht, würde
            // den Controller töten (ERDP-Ausserhalb-Prüfung in QEMU).
            // Reihenfolge ist Pflicht: der ERSTBA_HI-Schreib loest in QEMU
            // `xhci_er_reset` aus, der das ERST-Segment schon in RAM lesen
            // muss (sonst: Segmentgroesse 0 -> Controller-Tod).
            g.phys_schreiben(self.seite_strukturen + C_ERST, self.seite_ereignis);
            dw_schreiben(g, self.seite_strukturen + C_ERST + 8, RING_KAP_EREIGNIS);
            g.reg_schreiben(ERSTSZ, 1);
            g.reg_schreiben(ERSTBA_LO, (self.seite_strukturen + C_ERST) as u32);
            g.reg_schreiben(ERSTBA_HI, ((self.seite_strukturen + C_ERST) >> 32) as u32);
            g.reg_schreiben(ERDP_LO, self.seite_ereignis as u32);
            g.reg_schreiben(ERDP_HI, (self.seite_ereignis >> 32) as u32);

            // Kommando-Ring (Verankerung ueber CRCR-High), DCBAA, CONFIG.
            g.reg_schreiben(CRCR_LO, self.seite_kommando as u32 | 1);
            g.reg_schreiben(CRCR_HI, (self.seite_kommando >> 32) as u32);
            g.reg_schreiben(DCBAAP_LO, (self.seite_strukturen + C_DCBAAP) as u32);
            g.reg_schreiben(DCBAAP_HI, ((self.seite_strukturen + C_DCBAAP) >> 32) as u32);
            g.reg_schreiben(CONFIG, plaetze);
            // Link-TRB ans Kommando-Ring-Ende: bei diesem Protokoll nie
            // verbraucht, aber Pflicht des Ringformats.
            trb_schreiben(
                g,
                self.seite_kommando + 16 * (RING_KAP_KOMMANDO as u64 - 1),
                self.seite_kommando,
                0,
                (TR_LINK << TRB_TYP_SHIFT) | TRB_LK_TC | 1,
            );

            // Anlaufen — nur RUN, keine Interrupts (gepollt).
            g.reg_schreiben(USBCMD, USBCMD_RUN);
            warte(g, BUDGET_LAEUFT, WarteZiel::HCHAus)?;
            if g.reg_lesen(USBSTS) & USBSTS_CNR != 0 {
                return Err(Fehler::NichtBereit);
            }
            lebecheck(g)?;

            // Port-Scan, Port-Power, Reset (bei qemu-xhci synchron), U0-Guard.
            self.port = Self::port_suchen(g, ports)?;
            let portsc_stele = PORTSC_BASIS + PORTSC_SCHRITT * (self.port - 1);
            let portsc = g.reg_lesen(portsc_stele);
            if portsc & PORTSC_PP == 0 {
                g.reg_schreiben(portsc_stele, portsc | PORTSC_PP);
            }
            // Ping direkt vor PR: der PORT_STATUS-Bericht wird bei
            // qemu-xhci synchron zum Reset geschrieben (Giftfenster:
            // consumer_ping) — er darf nicht ins alte Gift laufen.
            consumer_ping(g, self.seite_ereignis, self.ereignis_index);
            g.reg_schreiben(portsc_stele, PORTSC_PR);
            warte(g, BUDGET_PORT, WarteZiel::PortBereit(self.port))?;
        }

        // Betriebsstand je Aufbau neu: Ringe, Ereigniszeiger, Tastenstaat.
        // Eine waehrend der Vergiftung getippte Taste ist verloren — sie
        // wurde nie gemeldet; der naechste Anschlag kommt ueber den
        // frischen Weg.
        self.steuer_ring = Ring::neu(self.seite_strukturen + C_STEUER_RING, RING_KAP_TD);
        self.melde_ring = Ring::neu(self.seite_strukturen + C_MELDE_RING, RING_KAP_TD);
        self.ereignis_index = 0;
        self.ereignis_pcs = 1;
        self.zustand = Zustand::default();
        self.wartend = Bericht::leer();
        self.slotid = 0;
        self.kennung = Geraetekennung {
            hersteller: 0,
            produkt: 0,
            schnittstelle: 0,
            paketgroesse: 0,
        };

        // Slot erlangen, Ausgangskontext eintragen, adressieren.
        self.slotid = self.kommando("enable-slot", CR_ENABLE_SLOT, 0, 0, 0, 0)?;
        if self.slotid == 0 || self.slotid > plaetze {
            return Err(Fehler::Kommando("enable-slot-bereich", self.slotid));
        }
        let slotid = self.slotid;
        {
            let g = &mut *self.g;
            g.phys_schreiben(
                self.seite_strukturen + C_DCBAAP + 8 * slotid as u64,
                self.seite_kontext,
            );
        }
        self.eingabe_kontext_adresse()?;
        self.kommando(
            "adresse",
            CR_ADDRESS_DEVICE,
            self.seite_strukturen + C_EINGABE,
            self.slotid,
            0,
            0,
        )?;
        self.ruecklese_adresse()?;

        // Deskriptoren mit harter Kappe lesen und auswerten.
        self.geraet_descriptor()?;
        self.konfiguration_descriptor()?;

        // Boot-Protokoll konfigurieren.
        self.set_konfiguration()?;
        self.set_protokoll_boot()?;
        self.eingabe_kontext_meldepunkt()?;
        self.kommando(
            "konfigurieren",
            CR_CONFIGURE_ENDPOINT,
            self.seite_strukturen + C_EINGABE,
            self.slotid,
            0,
            0,
        )?;
        self.ruecklese_konfiguration()?;

        // Ersten Melde-TD bewaffnen — ab jetzt ist der USB-Pfad maßgeblich.
        self.bewaffne_melde_td();
        Ok(())
    }

    /// HCE im Poll-Betrieb: QEMUs `xhci_event` verwirft das Ereignis, das
    /// gerade geschrieben werden sollte, und setzt HCE, wenn der ERDP
    /// außerhalb des Rings stand — ein Mitfahrer (OVMFs XhciDxe, bis
    /// ExitBootServices aktiv) kann das mit einem einzigen Schreib ausloesen.
    /// Nur der HCRST loescht die Anzeige: Aufbau erneut durchlaufen, gegen
    /// die Kappe; darueber hinaus endet der Pfad benannt (Konsole faellt
    /// zurueck).
    fn wiederherstellen(&mut self) -> Result<(), Fehler> {
        // Der Mitfahrer vergiftet auch mitten im Wiederaufbau (Kommando-
        // ereignisse im selben Fenster) — also Anlaeufe innerhalb der
        // Kappe wiederholen. Wer jede Kette trifft, bekommt nach der
        // Kappe das benannte Ende; ein einzelner Stoerer gewinnt nie
        // gegen fuenf Anlaeufe.
        loop {
            if self.wiederaufbauten >= KAPPE_WIEDERAUFBAU {
                return Err(Fehler::Controllerfehler("wiederaufbau-kappe"));
            }
            self.wiederaufbauten += 1;
            match self.aufbau() {
                Err(Fehler::Controllerfehler(_)) if self.wiederaufbauten < KAPPE_WIEDERAUFBAU => {}
                ende => return ende,
            }
        }
    }

    /// Zahl der Anlaeufe im Wiederaufbau (Kappe: `KAPPE_WIEDERAUFBAU`) —
    /// die Konsole nennt sie, damit eine Heilung als Ereignis sichtbar
    /// ist und nicht im stillen `Ok(None)` verschwindet.
    #[must_use]
    pub fn wiederaufbauzaehler(&self) -> u32 {
        self.wiederaufbauten
    }

    pub fn kennung(&self) -> Geraetekennung {
        self.kennung
    }

    /// Die Tastatur ist betriebsbereit und meldet sich (zumindest mit
    /// leeren Berichten), wenn man sie abfragt.
    pub fn bereit(&self) -> bool {
        !self.getrennt
    }

    /// Ein Tasten-Ereignis abholen (nicht-blockierend): `Ok(None)` wenn
    /// nichts ansteht; `Err` wenn die Tastatur endgueltig ausgefallen ist.
    pub fn abfrage(&mut self) -> Result<Option<Taste>, Fehler> {
        if self.getrennt {
            return Err(Fehler::GeraetWeg("port-getrennt", 0));
        }
        if self.wartend.anzahl > 0 {
            let eintrag = self.wartend.eintraege[0];
            for index in 1..self.wartend.anzahl as usize {
                self.wartend.eintraege[index - 1] = self.wartend.eintraege[index];
            }
            self.wartend.anzahl -= 1;
            return Ok(Some(eintrag));
        }
        while let Some(ereignis) = match self.ereignis_holen() {
            Ok(ereignis) => ereignis,
            // HCE im Poll-Betrieb: ein Mitfahrer hat genau das eine
            // Ereignis vergiftet — Wiederaufbau gegen die Kappe, dann
            // weiterpollen; ein verlorener Anschlag ist verziehen, eine
            // taube Kette nicht.
            Err(Fehler::Controllerfehler(_)) => {
                self.wiederherstellen()?;
                return Ok(None);
            }
            Err(fehler) => return Err(fehler),
        } {
            if ereignis.typ == ER_TRANSFER && ereignis.epid == 3 {
                self.melde_ereignis(ereignis)?;
                if self.wartend.anzahl > 0 {
                    let eintrag = self.wartend.eintraege[0];
                    for index in 1..self.wartend.anzahl as usize {
                        self.wartend.eintraege[index - 1] = self.wartend.eintraege[index];
                    }
                    self.wartend.anzahl -= 1;
                    return Ok(Some(eintrag));
                }
            } else {
                self.seiten_ereignis(ereignis)?;
            }
        }
        Ok(None)
    }

    /// Auf die naechste Tastenkante warten (blockierend bis Budget) —
    /// der Eingangspunkt fuer Ross' Login-Loop. Leere Berichte (Tasten
    /// nur losgelassen) ergeben `Ok(None)`; der Aufrufer pollt weiter.
    pub fn abfrage_druck(&mut self, budget: u64) -> Result<Option<Taste>, Fehler> {
        let beginn = self.g().millis();
        loop {
            if let Some(taste) = self.abfrage()? {
                return Ok(Some(taste));
            }
            if self.g().millis().saturating_sub(beginn) > budget {
                return Ok(None);
            }
        }
    }

    /// Test- und Diagnosehilfe: einen Boot-Bericht ins Geraet einspeisen.
    /// Die Konvertierung liegt in `hid` — der Kern kennt keine Usages.
    pub fn taste_druecken(&mut self, report: [u8; BERICHT_B]) -> Result<(), Fehler> {
        let vorher = self.zustand;
        let jetzt = Zustand::aus_bericht(&report);
        self.zustand = jetzt;
        let b = hid::flanke(&vorher, &jetzt);
        let mut index = 0;
        while index < b.anzahl as usize
            && (self.wartend.anzahl as usize) < self.wartend.eintraege.len()
        {
            self.wartend.eintraege[self.wartend.anzahl as usize] = b.eintraege[index];
            self.wartend.anzahl += 1;
            index += 1;
        }
        Ok(())
    }

    fn g(&mut self) -> &mut G {
        self.g
    }

    /* ---------- Ports ---------- */

    fn port_suchen(g: &mut G, anzahl: u32) -> Result<u32, Fehler> {
        let beginn = g.millis();
        loop {
            for port in 1..=anzahl {
                let portsc = g.reg_lesen(PORTSC_BASIS + PORTSC_SCHRITT * (port - 1));
                if portsc & PORTSC_CCS != 0 {
                    let schnell = (portsc >> PORTSC_SCHNELL_SHIFT) & 0xf;
                    if schnell == PORTSC_SCHNELL_FULL
                        || schnell == PORTSC_SCHNELL_LOW
                        || schnell == PORTSC_SCHNELL_HIGH
                    {
                        return Ok(port);
                    }
                    // Verbunden, aber nicht Full/Low/High-Speed: fuer eine
                    // Boot-Tastatur unbrauchbar — benannte Absage.
                    return Err(Fehler::KeinGeraet);
                }
            }
            if g.millis().saturating_sub(beginn) > BUDGET_PORT {
                return Err(Fehler::KeinGeraet);
            }
        }
    }

    /* ---------- Kommandos ---------- */

    /// Kommando in Stele 0 des Kommando-Rings, Ring ueber CRCR-High neu
    /// verankern (QEMU setzt dort Lesezeiger und CCS zurueck), Doorbell 0
    /// schreiben (loest bei qemu-xhci die synchrone Abarbeitung aus),
    /// dann das Kommando-Ereignis mit passender TRB-Adresse abwarten.
    fn kommando(
        &mut self,
        ort: &'static str,
        typ: u32,
        parameter: u64,
        slotid: u32,
        epid: u32,
        zusatz: u32,
    ) -> Result<u32, Fehler> {
        let stele = self.seite_kommando;
        {
            let g = &mut *self.g;
            g.reg_schreiben(CRCR_HI, (stele >> 32) as u32);
            trb_schreiben(
                g,
                stele,
                parameter,
                0,
                (typ << TRB_TYP_SHIFT)
                    | (slotid << TRB_SLOT_SHIFT)
                    | (epid << TRB_EPID_SHIFT)
                    | zusatz
                    | TRB_C,
            );
            // Ping direkt vor der Doorbell: das Kommandoeereignis wird
            // synchron zu ihr geschrieben (Giftfenster siehe consumer_ping).
            consumer_ping(g, self.seite_ereignis, self.ereignis_index);
            g.reg_schreiben(DOORBELL_BASIS, 0);
        }
        let ereignis =
            self.ereignis_warten(ort, BUDGET_KOMMANDO, ER_COMMAND_COMPLETE, stele, None)?;
        if ereignis.ccode != CC_SUCCESS {
            return Err(Fehler::Kommando(ort, ereignis.ccode));
        }
        Ok(ereignis.slotid)
    }

    /* ---------- Steuer-UEbertragungen ---------- */

    /// Eine Kontroll-UEbertragung: SETUP (IDT, 8 Byte) -> optional DATA ->
    /// STATUS (IOC). Abgeschlossen durch das Transfer-Ereignis auf der
    /// STATUS-TRB. Richtung des DATA-TRB: `hin` = Host->Geraet.
    fn uebertragung(
        &mut self,
        ort: &'static str,
        kopf: [u8; 8],
        daten: Option<(u64, usize, bool)>,
    ) -> Result<(), Fehler> {
        let steuerteil = (self.slotid << TRB_SLOT_SHIFT) | (1 << TRB_EPID_SHIFT);
        let eins = self.steuer_ring.belegen();
        let zwei = daten.map(|_| self.steuer_ring.belegen());
        let drei = self.steuer_ring.belegen();
        let status_stele = drei.stele;
        let basis = self.steuer_ring.basis;
        {
            let g = &mut *self.g;
            for beleg in [Some(eins), zwei, Some(drei)].into_iter().flatten() {
                if let Some((link, alter)) = beleg.link {
                    trb_schreiben(
                        g,
                        link,
                        basis,
                        0,
                        (TR_LINK << TRB_TYP_SHIFT) | TRB_LK_TC | alter,
                    );
                }
            }
            let parameter = u64::from_le_bytes(kopf);
            trb_schreiben(
                g,
                eins.stele,
                parameter,
                8,
                (TR_SETUP << TRB_TYP_SHIFT) | TRB_TR_IDT | TRB_TR_CHAIN | steuerteil | eins.ccs,
            );
            if let (Some((puffer, menge, hin)), Some(zwei)) = (daten, zwei) {
                let richtung = if hin { 0 } else { TRB_TR_DIR };
                trb_schreiben(
                    g,
                    zwei.stele,
                    puffer,
                    (menge as u32) & TRB_LAENGE_MASKE,
                    (TR_DATA << TRB_TYP_SHIFT) | TRB_TR_CHAIN | richtung | steuerteil | zwei.ccs,
                );
            }
            trb_schreiben(
                g,
                drei.stele,
                0,
                0,
                (TR_STATUS << TRB_TYP_SHIFT) | TRB_TR_IOC | steuerteil | drei.ccs,
            );
            g.reg_schreiben(DOORBELL_BASIS + 4 * self.slotid, 1);
        }
        let ereignis = self.ereignis_warten(
            ort,
            BUDGET_UEBERTRAGUNG,
            ER_TRANSFER,
            status_stele,
            Some(eins.stele),
        )?;
        match ereignis.ccode {
            CC_SUCCESS => Ok(()),
            ccode => Err(Fehler::Steueruebertragung(ort, ccode)),
        }
    }

    /// Setup-Kopf: bmRequestType, bRequest, wValue, wIndex, wLength —
    /// Wortfelder little-endian, wie das USB-Protokoll sie auf den Draht
    /// legt (verifiziert an QEMUs `le16_to_cpu(setup->wValue)`).
    fn anfrage(bm: u8, request: u8, wert: u16, index: u16, laenge: u16) -> [u8; 8] {
        [
            bm,
            request,
            (wert & 0xff) as u8,
            (wert >> 8) as u8,
            (index & 0xff) as u8,
            (index >> 8) as u8,
            (laenge & 0xff) as u8,
            (laenge >> 8) as u8,
        ]
    }

    fn geraet_descriptor(&mut self) -> Result<(), Fehler> {
        let puffer = self.seite_strukturen + C_PUFFER;
        self.uebertragung(
            "beschaffe-geraet",
            Self::anfrage(0x80, ANFRAGE_LESE, (BESCHAFFE_GERAET as u16) << 8, 0, 18),
            Some((puffer, 18, false)),
        )?;
        let mut kopf = [0u8; 18];
        bytes_lesen(&*self.g, puffer, &mut kopf);
        if kopf[0] != 18 || kopf[1] != 0x01 {
            return Err(Fehler::Deskriptor("geraet-kopf"));
        }
        // bMaxPacketSize0 (Byte 7) — Steuerpunkt-Paketgroesse. USB 2.0
        // §9.4.1: Voll-/Hochgeschwindigkeit erlauben 8, 16, 32, 64; nur
        // Tieftakt ist auf 8 festgelegt. QEMUs Hochgeschwindigkeits-
        // tastatur (`desc_device_keyboard2` in dev-hid.c, Zeile 350) meldet
        // hier 64. Die HID-Berichte selbst laufen ueber den Meldepunkt
        // (Unterbrechungspunkt) mit seiner eigenen, dort gepuefften
        // Paketgroesse — sie bleibt 8 Byte.
        if !matches!(kopf[7], 8 | 16 | 32 | 64) {
            return Err(Fehler::Deskriptor("geraet-paketgroesse"));
        }
        self.kennung.hersteller = u16::from_le_bytes([kopf[8], kopf[9]]);
        self.kennung.produkt = u16::from_le_bytes([kopf[10], kopf[11]]);
        Ok(())
    }

    fn konfiguration_descriptor(&mut self) -> Result<(), Fehler> {
        // Erst der 9-Byte-Kopf, dann die deklarierte Gesammtlaenge — mit
        // harter Kappe: was darueber hinausweist, wird Absage, nicht Rand.
        let puffer = self.seite_strukturen + C_PUFFER;
        self.uebertragung(
            "beschaffe-konfiguration-kopf",
            Self::anfrage(0x80, ANFRAGE_LESE, (BESCHAFFE_KONFIG as u16) << 8, 0, 9),
            Some((puffer, 9, false)),
        )?;
        let mut kopf = [0u8; 9];
        bytes_lesen(&*self.g, puffer, &mut kopf);
        if kopf[0] != 9 || kopf[1] != 0x02 {
            return Err(Fehler::Deskriptor("konfiguration-kopf"));
        }
        let gesamt = usize::from(u16::from_le_bytes([kopf[2], kopf[3]]));
        if gesamt < 9 {
            return Err(Fehler::Deskriptor("konfiguration-zu-kurz"));
        }
        if gesamt > KAPPE_DESCRIPTOR {
            return Err(Fehler::Deskriptor("konfiguration-ueber-der-kappe"));
        }
        self.konfigurationswert = kopf[5];
        self.uebertragung(
            "beschaffe-konfiguration",
            Self::anfrage(
                0x80,
                ANFRAGE_LESE,
                (BESCHAFFE_KONFIG as u16) << 8,
                0,
                gesamt as u16,
            ),
            Some((puffer, gesamt, false)),
        )?;
        let mut ganz = [0u8; KAPPE_DESCRIPTOR];
        bytes_lesen(&*self.g, puffer, &mut ganz[..gesamt]);
        let melde = self.deskriptor_ablaufen(&ganz[..gesamt])?;
        self.kennung.schnittstelle = melde.schnittstelle;
        self.kennung.paketgroesse = melde.paketgroesse;
        self.melde_intervall = melde.intervall;
        Ok(())
    }

    /// Der Descriptor-Zug: Schnitte durch die Deskriptorkette, suche
    /// Schnittstelle 03/01/01 mit interrupt-IN-Endpunkt. Jeder
    /// unvollstaendige Deskriptor ist eine benannte Absage.
    fn deskriptor_ablaufen(&self, kette: &[u8]) -> Result<Meldepunkt, Fehler> {
        let mut boot_schnittstelle: Option<u8> = None;
        let mut am_zug: Option<u8> = None;
        let mut meldepunkt: Option<Meldepunkt> = None;
        let mut ab = 0usize;
        while ab + 2 <= kette.len() {
            let laenge = kette[ab] as usize;
            let art = kette[ab + 1];
            if laenge == 0 || ab + laenge > kette.len() {
                return Err(Fehler::Deskriptor("kette-abgeschnitten"));
            }
            let f = &kette[ab..ab + laenge];
            match art {
                0x04 if laenge >= 9 => {
                    am_zug = if f[5] == 0x03 && f[6] == 0x01 && f[7] == 0x01 {
                        boot_schnittstelle = Some(f[2]);
                        Some(f[2])
                    } else {
                        None
                    };
                }
                0x05 if laenge >= 7 => {
                    if let Some(schnittstelle) = am_zug {
                        if meldepunkt.is_none() && f[2] & 0x80 != 0 && f[3] == 0x03 {
                            let paket = (u16::from_le_bytes([f[4], f[5]]) & 0x7ff) as u8;
                            if paket < 8 {
                                return Err(Fehler::Deskriptor("meldepunkt-paketgroesse"));
                            }
                            if f[6] == 0 {
                                return Err(Fehler::Deskriptor("meldepunkt-intervall-null"));
                            }
                            meldepunkt = Some(Meldepunkt {
                                schnittstelle,
                                paketgroesse: paket,
                                intervall: f[6],
                            });
                        }
                    }
                }
                _ => {}
            }
            ab += laenge;
        }
        match (boot_schnittstelle, meldepunkt) {
            (Some(_), Some(m)) => Ok(m),
            (None, _) => Err(Fehler::KeinTastaturInterface),
            (Some(_), None) => Err(Fehler::KeinMeldepunkt),
        }
    }

    fn set_konfiguration(&mut self) -> Result<(), Fehler> {
        // bmRequestType 0x00: Host->Gerat, Standard, Gerat; Wert =
        // Konfigurationswert aus dem Descriptor.
        let wert = self.konfigurationswert as u16;
        self.uebertragung(
            "setze-konfiguration",
            Self::anfrage(0x00, ANFRAGE_SET_KONFIG, wert, 0, 0),
            None,
        )
    }

    fn set_protokoll_boot(&mut self) -> Result<(), Fehler> {
        // Klassenanfrage an die Schnittstelle: 0x21, SET_PROTOCOL(0x0b),
        // Wert 0 = Boot-Protokoll, Index = Schnittstellennummer.
        let schnittstelle = self.kennung.schnittstelle as u16;
        self.uebertragung(
            "setze-protokoll",
            Self::anfrage(
                0x21,
                HID_SET_PROTOKOLL,
                PROTOKOLL_BOOT as u16,
                schnittstelle,
                0,
            ),
            None,
        )
    }

    /* ---------- Eingabe-Kontexte ---------- */

    /// ADDRESS-Eingabe: Kopf {0, 3}, Slot-Kontext (Wurzel-Port-Routing),
    /// EP0 (Steuer, Paketgroesse 8, Lesezeiger = Steuer-Ring-Anfang, CCS 1).
    fn eingabe_kontext_adresse(&mut self) -> Result<(), Fehler> {
        let e = self.seite_strukturen + C_EINGABE;
        let g = &mut *self.g;
        dw_schreiben(g, e, 0);
        dw_schreiben(g, e + 4, 3);
        dw_schreiben(g, e + 32, 0);
        dw_schreiben(g, e + 36, self.port << 16);
        dw_schreiben(g, e + 40, 0); // Melde-Ziel Interrupter 0
        dw_schreiben(g, e + 44, 0);
        dw_schreiben(g, e + 64, 0); // EP0 DW0: Zustand deaktiviert
        dw_schreiben(g, e + 68, (EP_TYP_STEUER << EP_TYP_SHIFT) | (8u32 << 16));
        dw_schreiben(g, e + 72, self.steuer_ring.basis as u32 | 1);
        dw_schreiben(g, e + 76, (self.steuer_ring.basis >> 32) as u32);
        dw_schreiben(g, e + 80, 0);
        Ok(())
    }

    /// CONFIGURE-Eingabe: Kopf {0, Slot-Bit | Meldepunkt-Bit}, EP3
    /// (Meldepunkt IN) mit Intervall-Exponent aus der Descriptor-BInterval.
    fn eingabe_kontext_meldepunkt(&mut self) -> Result<(), Fehler> {
        let e = self.seite_strukturen + C_EINGABE;
        let epid = 3u32;
        let paket = self.kennung.paketgroesse as u32;
        let exponent = intervall_exponent(self.melde_intervall);
        let basis = self.melde_ring.basis;
        let g = &mut *self.g;
        dw_schreiben(g, e, 0);
        dw_schreiben(g, e + 4, 0x1 | (1 << epid));
        dw_schreiben(g, e + 32, 0);
        dw_schreiben(g, e + 36, self.port << 16);
        dw_schreiben(g, e + 40, 0);
        dw_schreiben(g, e + 44, 0);
        dw_schreiben(g, e + 32 + 32 * epid as u64, (exponent as u32) << 16);
        dw_schreiben(
            g,
            e + 36 + 32 * epid as u64,
            (EP_TYP_INTR_IN << EP_TYP_SHIFT) | (paket << 16),
        );
        dw_schreiben(g, e + 40 + 32 * epid as u64, basis as u32 | 1);
        dw_schreiben(g, e + 44 + 32 * epid as u64, (basis >> 32) as u32);
        dw_schreiben(g, e + 48 + 32 * epid as u64, 0);
        Ok(())
    }

    /* ---------- Ruecklese-Guards ---------- */

    /// Nach ADDRESS: Ausgangskontext muss Slot-Zustand ADRESSED und EP0
    /// mit Steuer-Typ und Paketgroesse 8 zeigen (QEMU schreibt den
    /// Eingabe-Kontext dorthin zurueck).
    fn ruecklese_adresse(&mut self) -> Result<(), Fehler> {
        let o = self.seite_kontext;
        let g = &*self.g;
        let status = dw_lesen(g, o + 12) >> SLOT_SHIFT;
        if status != SLOT_ADDRESSE {
            return Err(Fehler::Kommando("adresse-ruecklese", status));
        }
        let dw0 = dw_lesen(g, o + 32);
        if dw0 & EP_ZUSTAND_MASKE != EP_LAEUFT {
            return Err(Fehler::RingAusDerFassung);
        }
        let dw1 = dw_lesen(g, o + 32 + 4);
        if (dw1 >> EP_TYP_SHIFT) & 0xf != EP_TYP_STEUER || dw1 >> 16 != 8 {
            return Err(Fehler::RingAusDerFassung);
        }
        Ok(())
    }

    /// Nach CONFIGURE: Slot-Zustand KONFIGURIERT, EP3 mit
    /// Meldepunkt-Typ und gemerkter Paketgroesse.
    fn ruecklese_konfiguration(&mut self) -> Result<(), Fehler> {
        let o = self.seite_kontext;
        let paket = self.kennung.paketgroesse as u32;
        let g = &*self.g;
        let status = dw_lesen(g, o + 12) >> SLOT_SHIFT;
        if status != SLOT_KONFIGURIERT {
            return Err(Fehler::Kommando("konfigurieren-ruecklese", status));
        }
        let block = o + 32 * 3;
        if dw_lesen(g, block) & EP_ZUSTAND_MASKE != EP_LAEUFT {
            return Err(Fehler::RingAusDerFassung);
        }
        let dw1 = dw_lesen(g, block + 4);
        if (dw1 >> EP_TYP_SHIFT) & 0xf != EP_TYP_INTR_IN || dw1 >> 16 != paket {
            return Err(Fehler::RingAusDerFassung);
        }
        Ok(())
    }

    /* ---------- Meldepunkt ---------- */

    /// Einen leeren IN-TD auf den Melde-Ring legen und den Endpunkt
    /// wecken (Doorbell-Wert = Endpoint-Nummer).
    fn bewaffne_melde_td(&mut self) {
        let beleg = self.melde_ring.belegen();
        let stele = self.seite_strukturen + C_BERICHT;
        let seite = self.seite_strukturen;
        let slotid = self.slotid;
        let g = &mut *self.g;
        if let Some((link, alter)) = beleg.link {
            trb_schreiben(
                g,
                link,
                seite + C_MELDE_RING,
                0,
                (TR_LINK << TRB_TYP_SHIFT) | TRB_LK_TC | alter,
            );
        }
        trb_schreiben(
            g,
            beleg.stele,
            stele,
            self.kennung.paketgroesse as u32,
            (TR_NORMAL << TRB_TYP_SHIFT)
                | TRB_TR_IOC
                | TRB_TR_DIR
                | (slotid << TRB_SLOT_SHIFT)
                | (3 << TRB_EPID_SHIFT)
                | beleg.ccs,
        );
        // Ping direkt vor der Klingel: der Bericht des naechsten
        // Anschlags wird synchron zu ihr faellig (Giftfenster: consumer_ping).
        consumer_ping(g, self.seite_ereignis, self.ereignis_index);
        g.reg_schreiben(DOORBELL_BASIS + 4 * slotid, 3);
    }

    /// Ein Melde-Ereignis: Bericht aus dem Puffer lesen, Flanken
    /// vormerken, TD neu bewaffnen. Gekuetzte Berichte sind ein
    /// benannter Fehler — ein Teilstueck wird nicht interpretiert.
    fn melde_ereignis(&mut self, ereignis: Ereignis) -> Result<(), Fehler> {
        match ereignis.ccode {
            CC_SUCCESS => {}
            CC_SHORT_PACKET => return Err(Fehler::VerkuerzterBericht),
            ccode => return Err(Fehler::Kommando("meldetran", ccode)),
        }
        let vorher = self.zustand;
        let stele = self.seite_strukturen + C_BERICHT;
        let mut puffer = [0u8; BERICHT_B];
        bytes_lesen(&*self.g, stele, &mut puffer);
        let jetzt = Zustand::aus_bericht(&puffer);
        self.zustand = jetzt;
        let b = hid::flanke(&vorher, &jetzt);
        let mut index = 0;
        while index < b.anzahl as usize
            && (self.wartend.anzahl as usize) < self.wartend.eintraege.len()
        {
            self.wartend.eintraege[self.wartend.anzahl as usize] = b.eintraege[index];
            self.wartend.anzahl += 1;
            index += 1;
        }
        self.bewaffne_melde_td();
        Ok(())
    }

    /* ---------- Ereignis-Grundlage ---------- */

    /// Consumer-Zeiger mit EHB-Quittung ("Event Handler Busy") nachmelden.
    /// QEMU prueft bei jedem Ereignis die ERDP-Grenzen gegen den Ring und
    /// verwirft es still, wenn der Zeiger fehlt oder hinausfaellt. Ein
    /// Mitfahrer auf demselben Controller (OVMFs XhciDxe schreibt bis
    /// ExitBootServices sein eigenes ERDP hinein) macht den Zeiger mit
    /// einem einzigen Schreib ungueltig — der naechste Anschlag kaeme nie
    /// an. Darum bei jedem Durchgang frisch gemeldet, nicht nur nach
    /// Aufnahme.
    fn verbraucher_melden(&mut self) {
        consumer_ping(&mut *self.g, self.seite_ereignis, self.ereignis_index);
    }

    /// Naechste Ereignis-TRB, wenn die Producer-PCS sie freigibt;
    /// konsumentseitiges Umlaufen (flacher Ring, PCS-Kipp) und
    /// ERDP/W1C nach jeder Aufnahme.
    fn ereignis_holen(&mut self) -> Result<Option<Ereignis>, Fehler> {
        // Lebenszeichen zuerst: Ein Mitfahrer, der ERDP aus dem Ring schreibt,
        // kostet genau das eine Ereignis, das gerade geschrieben wird, und
        // hinterlaesst HCE (gegen W1C gefeit — nur HCRST loescht). Der
        // Aufrufer entscheidet: Poll-Betrieb Heilt (wiederherstellen),
        // Aufbaupfad endet benannt.
        lebecheck(&*self.g)?;
        self.verbraucher_melden();
        let stele = self.seite_ereignis + 16 * self.ereignis_index as u64;
        let (parameter, status, steuerung) = {
            let g = &*self.g;
            trb_lesen(g, stele)
        };
        if steuerung & TRB_C != self.ereignis_pcs {
            return Ok(None);
        }
        self.ereignis_index += 1;
        if self.ereignis_index >= RING_KAP_EREIGNIS {
            self.ereignis_index = 0;
            self.ereignis_pcs ^= 1;
        }
        // Consumer-Zeiger nach der Aufnahme nachmelden und quittieren.
        self.verbraucher_melden();
        {
            let g = &mut *self.g;
            g.reg_schreiben(IMAN, IMAN_IP);
            g.reg_schreiben(USBSTS, USBSTS_W1C);
        }
        Ok(Some(Ereignis {
            typ: (steuerung >> TRB_TYP_SHIFT) & 0x3f,
            ccode: status >> TRB_CC_SHIFT,
            slotid: (steuerung >> TRB_SLOT_SHIFT) & 0xff,
            epid: (steuerung >> TRB_EPID_SHIFT) & 0x1f,
            zeiger: parameter,
        }))
    }

    /// Ereignisse abarbeiten, bis eines zum Sucher passt (Typ und
    /// TRB-Adresse — Ereignis-TRBs tragen keinen Kommandotyp).
    /// `kettenanfang` ist bei Steuer-Übertragungen die SETUP-TRB: QEMU
    /// meldet einen STALL auf der TRE, an der er hochläuft — also dort.
    fn ereignis_warten(
        &mut self,
        ort: &'static str,
        budget: u64,
        typ: u32,
        zeiger: u64,
        kettenanfang: Option<u64>,
    ) -> Result<Ereignis, Fehler> {
        let beginn = self.g().millis();
        loop {
            match self.ereignis_holen()? {
                Some(ereignis) if ereignis.typ == typ && ereignis.zeiger == zeiger => {
                    return Ok(ereignis)
                }
                Some(ereignis)
                    if Some(ereignis.zeiger) == kettenanfang && ereignis.ccode != CC_SUCCESS =>
                {
                    return Err(Fehler::Steueruebertragung(ort, ereignis.ccode))
                }
                Some(ereignis) => self.seiten_ereignis(ereignis)?,
                None => {
                    if self.g().millis().saturating_sub(beginn) > budget {
                        return Err(Fehler::Zeitueberschreitung(ort));
                    }
                    lebecheck(&*self.g)?;
                }
            }
        }
    }

    /// Ereignisse, die nichts mit dem Wartenden zu tun haben:
    /// Port-Aenderungen verfolgen, Controller-Tod melden.
    fn seiten_ereignis(&mut self, ereignis: Ereignis) -> Result<(), Fehler> {
        match ereignis.typ {
            ER_HOST_CONTROLLER => Err(Fehler::Controllerfehler("host-ereignis")),
            ER_PORT_STATUS_CHANGE => {
                let port = (ereignis.zeiger >> 24) as u32;
                if port >= 1 {
                    let stele = PORTSC_BASIS + PORTSC_SCHRITT * (port - 1);
                    let portsc = {
                        let g = &*self.g;
                        g.reg_lesen(stele)
                    };
                    {
                        let g = &mut *self.g;
                        g.reg_schreiben(stele, portsc & PORTSC_W1C);
                    }
                    if port == self.port && portsc & PORTSC_CCS == 0 {
                        self.getrennt = true;
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/* ---------- Hilfen ohne Selbstbezug ---------- */

/// Den Verbraucherceiger des Ereignisrings melden (mit EHB). QEMU prueft
/// beim Schreiben JEDES Ereignisses, ob dieser Zeiger innerhalb des Rings
/// liegt — ein Mitfahrer, der ihn hinaus schreibt, laesst das gerade
/// geschriebene Ereignis sterben (HCE plus Drop). Kommando- und
/// Uebertragungs-Ereignisse schreibt der Controller synchron zur
/// Doorbell, Port-Aenderungen synchron zum PR-Schreib: deshalb steht vor
/// genau diesen Schreiboperationen noch ein Ping — das Giftfenster
/// schrumpft damit auf die paar Instruktionen zwischen Ping und Doorbell.
fn consumer_ping<G: Geraet + ?Sized>(g: &mut G, seite_ereignis: u64, index: u32) {
    g.reg_schreiben(ERDP_LO, seite_ereignis as u32 + 16 * index + ERDP_EHB);
    g.reg_schreiben(ERDP_HI, (seite_ereignis >> 32) as u32);
}

/// xHCI-Intervall-Feld ist ein 2er-Exponent in Mikro-Frames; ein
/// Full-Speed-Descriptor zaehlt Millisekunden. Gesucht: kleinster
/// Exponent mit 2^e uf >= 8·ms (nie schneller als der Descriptor).
fn intervall_exponent(milliseconds: u8) -> u8 {
    let ziel = (milliseconds as u32).saturating_mul(8).max(1);
    let mut exponent = 0u8;
    while (1u32 << exponent) < ziel && exponent < 18 {
        exponent += 1;
    }
    exponent
}

#[cfg(test)]
mod ring_umlauf {
    use super::{Ring, RING_KAP_TD};

    /// Consumer-Seite nach dem QEMU-Spiegel (`xhci_ring_fetch`): ein
    /// TRB gilt nur, wenn sein C-Bit dem Host-Zyklus entspricht; die
    /// Link-TRB am Ring-Ende springt zurück und kippt den Zyklus bei
    /// gesetztem TC. Der Producer (Ross) schreibt jede TD auf den von
    /// `belegen` gelieferten Stein und liefert die Link-TRB mit ihrem
    /// rundenalten C nach. Der frühere Fehler — der Umlauf gab Stein 0
    /// ein zweites Mal zurück, während der Consumer schon Stein 1 mit
    /// neuem Zyklus erwartete — lässt den Controller nach genau einer
    /// Runde auf einen leeren Ring blicken: still, für immer. Genau
    /// das sah der QEMU-Trace (Fetch brach nach dem Umlauf ab, nur
    /// noch Consumer-Pings). Der Mock sah es nie, weil er die
    /// Consumer-Seite nicht prüft — dieses Modell prüft sie.
    #[test]
    fn dreht_endlos_ueber_drei_runden() {
        let kap = RING_KAP_TD as usize;
        let basis = 0x2000u64;
        let mut ring = Ring::neu(basis, RING_KAP_TD);
        // C-Bit jedes Steins, wie der Consumer ihn vorfindet. Die
        // Link-TRB liegt von Anfang an mit C=1 (erste Runde) im Feld.
        let mut feld = [0u32; RING_KAP_TD as usize];
        feld[kap - 1] = 1;
        let mut seite = 0usize; // Consumer-Dequeue (Stein-Index)
        let mut zyklus = 1u32; // Host-Zyklus (ccs)
        let mut letzter: Option<usize> = None;
        for nummer in 0..3 * kap {
            let beleg = ring.belegen();
            let idx = ((beleg.stele - basis) / 16) as usize;
            if let Some((link, alter)) = beleg.link {
                feld[((link - basis) / 16) as usize] = alter;
            }
            feld[idx] = beleg.ccs;
            assert!(
                letzter != Some(idx),
                "Stein {idx} zweimal hintereinander belegt (Schritt {nummer})"
            );
            letzter = Some(idx);
            // Der Consumer holt genau einen TRB ab — einer, den er
            // nicht abholt, bedeutet: der Ring war für ihn leer.
            if seite == kap - 1 {
                assert_eq!(
                    feld[seite], zyklus,
                    "Link-TRB Stein {seite} gilt nicht — Consumer sieht leer (Schritt {nummer})"
                );
                seite = 0;
                zyklus ^= 1;
            } else {
                assert_eq!(
                    feld[seite], zyklus,
                    "TD Stein {seite} gilt nicht — Consumer sieht leer (Schritt {nummer})"
                );
                seite += 1;
            }
        }
    }

    /// Ohne Umlauf (Kappe minus ein TD-Steine je Runde) muss die
    /// Link-Nachlieferung genau einmal je Runde erfolgen — sonst
    /// schriebe der Producer über eine TD, die der Controller noch
    /// nicht verbraucht hat.
    #[test]
    fn link_kommt_genau_pro_runde() {
        let kap = RING_KAP_TD;
        let mut ring = Ring::neu(0x1000, kap);
        let mut umlaeufe = 0;
        for _ in 0..kap * 2 {
            if ring.belegen().link.is_some() {
                umlaeufe += 1;
            }
        }
        assert_eq!(
            umlaeufe, 2,
            "zwei Runden brauchen zwei Link-Nachlieferungen"
        );
    }
}
