//! Mock-Betriebstest M18-2: das `Steuerwerk` gegen einen Mock-Controller,
//! dessen Semantik Zeile für Zeile aus QEMUs `hw/usb/hcd-xhci.c`,
//! `dev-hid.c` und `hid.c` gespiegelt ist (Referenzexemplare in
//! `.tmp/ross/m18/usb-hid/referenzen/`, Stand 31.12.2026).
//!
//! Bewiesene Kette: HCRST → Run → Port-Scan → Port-Reset → ENABLE_SLOT →
//! ADDRESS → Descriptor-Lesen über den Steuerpfad → SET_CONFIGURATION →
//! SET_PROTOCOL(Boot) → CONFIGURE_ENDPOINT → Melde-TD. Jeder Tastendruck
//! läuft über Ring, Doorbell und Ereignis — kein Shortcut ins Treiberinnere.
//! Danach die benannten Fehlerpfade: STALL auf der SETUP-TRB, verkürzter
//! Bericht, Konfigurationskette über der Kappe, fremde Schnittstelle,
//! taube Kommandos, fremder Descriptor-Kopf, Port-Trennung.
//!
//! Muster wie `rossnet/tests/mockbetrieb.rs`: `impl Geraet for Mock` und
//! `Steuerwerk::anschalten(&mut mock)` direkt — kein UEFI, kein QEMU.
//! Der Kern steckt in `Rc<RefCell<Kern>>`, damit das Testgerät Berichte
//! einspeisen kann, während der Treiber es bereits geliehen hat.

use rossusb::{Fehler, Geraet, Steuerwerk, BERICHT_B};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

/* ---------- Register-Raster (gespiegelt aus src/regs.rs; dort pub(crate)) ---------- */

const CAP_CAPLAENGE: u32 = 0x00;
const CAP_HCS1: u32 = 0x04;
const USBCMD: u32 = 0x40;
const USBSTS: u32 = 0x44;
const PAGESIZE: u32 = 0x48;
const CRCR_LO: u32 = 0x58;
const CRCR_HI: u32 = 0x5c;
const DCBAAP_LO: u32 = 0x70;
const DCBAAP_HI: u32 = 0x74;
const CONFIG: u32 = 0x78;

const USBCMD_RUN: u32 = 1 << 0;
const USBCMD_HCRST: u32 = 1 << 1;

const USBSTS_HCH: u32 = 1 << 0;
const USBSTS_EINT: u32 = 1 << 3;
const USBSTS_W1C: u32 = (1 << 2) | (1 << 3) | (1 << 4) | (1 << 10);
const USBSTS_HCE: u32 = 1 << 12;

const PORTSC_BASIS: u32 = 0x440;
const PORTSC_SCHRITT: u32 = 0x10;
const PORTSC_CCS: u32 = 1 << 0;
const PORTSC_PED: u32 = 1 << 1;
const PORTSC_PR: u32 = 1 << 4;
const PORTSC_PLS_SHIFT: u32 = 5;
const PORTSC_PP: u32 = 1 << 9;
const PORTSC_SPEED_SHIFT: u32 = 10;
const PORTSC_CSC: u32 = 1 << 17;
const PORTSC_PRC: u32 = 1 << 21;
const PORTSC_W1C: u32 =
    (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20) | (1 << 21) | (1 << 22) | (1 << 23);
const PLS_POLLING: u32 = 7;

const IMAN: u32 = 0x1020;
const IMAN_IP: u32 = 1 << 0;
const IMAN_IE: u32 = 1 << 1;
const ERSTSZ: u32 = 0x1028;
const ERSTBA_LO: u32 = 0x1030;
const ERSTBA_HI: u32 = 0x1034;
const ERDP_LO: u32 = 0x1038;
const ERDP_HI: u32 = 0x103c;
const ERDP_EHB: u32 = 1 << 3;

const DOORBELL_BASIS: u32 = 0x2000;

const TR_NORMAL: u32 = 1;
const TR_SETUP: u32 = 2;
const TR_DATA: u32 = 3;
const TR_STATUS: u32 = 4;
const TR_LINK: u32 = 6;
const CR_ENABLE_SLOT: u32 = 9;
const CR_DISABLE_SLOT: u32 = 10;
const CR_ADDRESS_DEVICE: u32 = 11;
const CR_CONFIGURE_ENDPOINT: u32 = 12;
const CR_EVALUATE_CONTEXT: u32 = 13;
const CR_RESET_ENDPOINT: u32 = 14;
const CR_STOP_ENDPOINT: u32 = 15;
const CR_SET_TR_DEQUEUE: u32 = 16;
const CR_RESET_DEVICE: u32 = 17;
const CR_GET_PORT_BANDWIDTH: u32 = 21;
const CR_NOOP: u32 = 23;
const ER_TRANSFER: u32 = 32;
const ER_COMMAND_COMPLETE: u32 = 33;
const ER_PORT_STATUS_CHANGE: u32 = 34;
const ER_HOST_CONTROLLER: u32 = 37;

const CC_SUCCESS: u32 = 1;
const CC_TRANSACTION: u32 = 4;
const CC_TRB_ERROR: u32 = 5;
const CC_STALL: u32 = 6;
const CC_NO_SLOTS: u32 = 9;
const CC_SLOT_NOT_ENABLED: u32 = 11;
const CC_EP_NOT_ENABLED: u32 = 12;
const CC_SHORT_PACKET: u32 = 13;
const CC_CONTEXT_STATE: u32 = 19;
const CC_EVENT_RING_FULL: u32 = 21;
const CC_STOPPED: u32 = 26;

const TRB_TYP_SHIFT: u32 = 10;
const TRB_C: u32 = 1 << 0;
const TRB_LK_TC: u32 = 1 << 1;
const TRB_TR_CHAIN: u32 = 1 << 4;
const TRB_TR_IOC: u32 = 1 << 5;
const TRB_TR_ISP: u32 = 1 << 2;
const TRB_LAENGE_MASKE: u32 = 0x0001_ffff;
const TRB_CC_SHIFT: u32 = 24;
const TRB_SLOT_SHIFT: u32 = 24;
const TRB_EPID_SHIFT: u32 = 16;

const EP_ZUSTAND_MASKE: u32 = 0x7;
const EP_LAEUFT: u32 = 1;
const EP_ANGEHALTEN: u32 = 2;
const EP_STOPP: u32 = 3;
const SLOT_SHIFT: u32 = 27;
const SLOT_GRUND: u32 = 1;
const SLOT_ADDRESSE: u32 = 2;
const SLOT_KONFIGURIERT: u32 = 3;

const ANZAHL_PORTS: u32 = 4;
const ANZAHL_SLOTS: u32 = 4;

/* ---------- Grossen und Grenzen aus hcd-xhci.c ---------- */

const TRB_GROESSE: u64 = 16;
/// `TRB_LINK_LIMIT`
const VERKNUEPFUNGS_KAPPE: u32 = 32;
/// `COMMAND_LIMIT`
const BEFEHL_KAPPE: u32 = 256;
/// `TRANSFER_LIMIT`
const UEBERTRAGUNGS_KAPPE: u32 = 256;
/// `TRB_LINK_LIMIT * 65536 / TRB_SIZE`
const KETTEN_KAPPE: i32 = 131072;

const MFINDEX: u32 = 0x1000;

const TRB_TR_IDT: u32 = 1 << 6;
const SLOT_ZUSTAND_MASKE: u32 = 0x1f;
const SCHNELL_FULL: u32 = 1;
/// Die zwei weiteren von Ross' Treiber akzeptierten Werte (QEMU-Konstanten
/// `PORTSC_SPEED_HIGH/SUPER`); Hochtakt ist die QEMU-Vorgabe fuer usb-kbd.
const SCHNELL_HIGH: u32 = 3;
const SCHNELL_SUPER: u32 = 4;

/* ---------- Geräte-Inhalte (usb-kbd aus dev-hid.c) ---------- */

/// QEMU usb-kbd: VID 0x0627, PID 0x0001, bMaxPacketSize0 8, Full-Speed.
const GERATE_DESCRIPTOR: [u8; 18] = [
    18, 0x01, 0x10, 0x01, 0x00, 0x00, 0x00, 0x08, 0x27, 0x06, 0x01, 0x00, 0x00, 0x01, 0x01, 0x03,
    0x05, 0x01,
];

/// Konfigurationskette: Config(9) + Interface(9) + HID(9) + Endpunkt(7) =
/// 34 Byte; Schnittstelle 03/01/01 (Boot-Tastatur), EP 0x81 INT, mps 8,
/// bInterval 0x0a — exakt `desc_iface_kbd`/`desc_iface_kbd2` aus dev-hid.c.
const KONFIG_DESCRIPTOR: [u8; 34] = [
    9, 0x02, 34, 0, 1, 1, 0, 0xa0, 50, // Konfiguration 1
    9, 0x04, 0, 0, 1, 3, 1, 1, 0, // Schnittstelle 0: HID-Boot-Tastatur
    9, 0x21, 0x11, 0x01, 0x00, 1, 0x22, 63, 0, // HID-Deskriptor: Bericht 63 B
    7, 0x05, 0x81, 0x03, 8, 0, 10, // EP 0x81 interrupt-IN, mps 8, Intervall 10
];

/* ---------- Der Mock-Kern ---------- */

/// Ein Endpunkt, wie `xhci_init_epctx` ihn aus dem Kontext aufnimmt.
#[derive(Clone, Copy)]
struct Ep {
    /// Naechste TRB-Stelle als absolute Adresse — QEMU fuehrt Ringe flach,
    /// der Sprung ans Ringende geschieht ausschliesslich ueber TR_LINK,
    /// der die Stelle auf die Link-Zieladresse setzt (`XHCIRing.dequeue`).
    deq: u64,
    /// Cycle-Bit des Lesers (wie `XHCIRing.ccs`).
    ccs: u32,
    /// Zustand DW0[2:0] (1 = laeuft, 2 = angehalten, 3 = gestoppt).
    zustand: u32,
    /// Ausgangskontext dieses Endpunkts (`epctx->pctx`), wohin
    /// `xhci_set_ep_state` Zustand und Lesezeiger zurueckspielt.
    rueckgabe: u64,
}

/// Eine geparkte IN-Übertragung: QEMU legt sie als `running_retry` zurueck
/// und liefert, sobald das Geraet Daten hat oder neu gekickt wird.
#[derive(Clone, Copy)]
struct Geparkt {
    stele: u64,
    puffer: u64,
    menge: usize,
}

/// Der eigentliche Controller-Zustand — vom Treiber durch `Geraet`-Aufrufe
/// erreichbar, vom Test jederzeit per `borrow_mut` sabotierbar.
struct Kern {
    /// Wanduhr: rueckt pro `millis()`-Aufruf um 1 ms — damit enden alle
    /// Budget-Schleifen des Treibers deterministisch.
    uhr: u64,
    naechste_seite: u64,
    /// DMA-RAM, bytegenau; fehlende Bytes lesen als 0.
    ram: BTreeMap<u64, u8>,

    usbcmd: u32,
    usbsts: u32,
    crcr: u64,
    /// Leseiger des Kommando-Rings als absolute TRB-Stelle (flacher Ring,
    /// Umlaufen nur ueber TR_LINK — wie `XHCIRing.dequeue`).
    kom_deq: u64,
    kom_ccs: u32,
    dcbaap: u64,
    config: u32,

    /// Ereignis-Ring (genau ein Segment, wie `xhci_er_reset` es zulaesst).
    erstsz: u32,
    erstba_lo: u32,
    erstba_hi: u32,
    er_start: u64,
    er_sz: u32,
    er_index: u32,
    er_pcs: u32,
    erdp: u64,
    iman: u32,

    portsc: [u32; ANZAHL_PORTS as usize],
    angesteckt: bool,
    /// Takt des angesteckten Geraets im PORTSC-Speed-Feld; QEMU-Realitaet:
    /// `usb-kbd,usb_version=2` (der Vorgabe) haengt als **High-Speed**
    /// (Wert 3, 480 Mbit/s) am Port — erwiesen per `info qtree`.
    schnell: u32,

    slot_belegt: bool,
    slot_adressiert: bool,
    octxe: u64,
    eps: BTreeMap<u32, Ep>,

    /// IN-TD der Melde-Endpunkts, die auf Daten wartet.
    geparkt: Option<Geparkt>,
    berichte: VecDeque<[u8; 8]>,
    protokoll_boot: bool,

    /// Sabotagen für die Fehlerpfade.
    kaputt_raster: bool,
    taube_kommandos: bool,
    stall_set_protokoll: bool,
    defekte_dcbaa: bool,
    /// Die IN-TD antwortet mit nur N von 8 Bytes (QEMU-Kurzpfad ⇒ cc 13).
    kurzer_antwort: u8,
    /// wTotalLength des Konfigurationskopfes überschreiben (0 = aus).
    kappe_gesamt: u16,
    /// Schnittstellenklasse verfälschen (kein Boot-Keyboardsatz).
    fremde_schnittstelle: bool,
}

/// Handle für die `Geraet`-Naht: der Treiber leiht es sich, der Test behaelt
/// eine eigene Kopie und kann Berichte einspeisen, waehrend er laeuft.
#[derive(Clone)]
struct Mock {
    kern: Rc<RefCell<Kern>>,
}

impl Mock {
    /// Controller mit angesteckter usb-kbd an Port 1 (QEMU ruft beim
    /// Einhaengen `xhci_port_update`: CCS + Full-Speed + PLS=Polling + CSC).
    fn neu() -> Self {
        Mock {
            kern: Rc::new(RefCell::new(Kern {
                uhr: 0,
                naechste_seite: 0x0100_0000,
                ram: BTreeMap::new(),
                usbcmd: 0,
                usbsts: USBSTS_HCH,
                crcr: 0,
                kom_deq: 0,
                kom_ccs: 1,
                dcbaap: 0,
                config: 0,
                erstsz: 0,
                erstba_lo: 0,
                erstba_hi: 0,
                er_start: 0,
                er_sz: 0,
                er_index: 0,
                er_pcs: 1,
                erdp: 0,
                iman: 0,
                portsc: [0; ANZAHL_PORTS as usize],
                angesteckt: true,
                schnell: SCHNELL_FULL,
                slot_belegt: false,
                slot_adressiert: false,
                octxe: 0,
                eps: BTreeMap::new(),
                geparkt: None,
                berichte: VecDeque::new(),
                protokoll_boot: false,
                kaputt_raster: false,
                taube_kommandos: false,
                stall_set_protokoll: false,
                defekte_dcbaa: false,
                kurzer_antwort: 0,
                kappe_gesamt: 0,
                fremde_schnittstelle: false,
            })),
        }
    }

    /// Ohne Geraet am Bus — der Port-Scan muss im Budget absagen.
    fn leer() -> Self {
        let m = Mock::neu();
        m.kern.borrow_mut().angesteckt = false;
        m
    }
}

/* ---------- RAM-Hilfen (DMA-Sicht des Geraets) ---------- */

impl Kern {
    fn byte_lesen(&self, addr: u64) -> u8 {
        self.ram.get(&addr).copied().unwrap_or(0)
    }

    fn byte_schreiben(&mut self, addr: u64, wert: u8) {
        self.ram.insert(addr, wert);
    }

    fn qword_lesen(&self, addr: u64) -> u64 {
        let mut b = [0u8; 8];
        for (i, x) in b.iter_mut().enumerate() {
            *x = self.byte_lesen(addr + i as u64);
        }
        u64::from_le_bytes(b)
    }

    fn dw_lesen(&self, addr: u64) -> u32 {
        let mut b = [0u8; 4];
        for (i, x) in b.iter_mut().enumerate() {
            *x = self.byte_lesen(addr + i as u64);
        }
        u32::from_le_bytes(b)
    }

    fn dw_schreiben(&mut self, addr: u64, wert: u32) {
        for (i, x) in wert.to_le_bytes().iter().enumerate() {
            self.byte_schreiben(addr + i as u64, *x);
        }
    }

    fn bytes_schreiben(&mut self, addr: u64, quelle: &[u8]) {
        for (i, x) in quelle.iter().enumerate() {
            self.byte_schreiben(addr + i as u64, *x);
        }
    }

    /// TRB lesen: (parameter, status, steuerwort) — Layout wie `XHCITRB`.
    fn trb_lesen(&self, stele: u64) -> (u64, u32, u32) {
        (
            self.qword_lesen(stele),
            self.dw_lesen(stele + 8),
            self.dw_lesen(stele + 12),
        )
    }

    /// `xhci_running`: der Controller laeuft, solange HCH aus ist. (HCE
    /// stoppt in QEMU nichts — `xhci_die` setzt nur das Statusbit.)
    fn laeuft(&self) -> bool {
        self.usbsts & USBSTS_HCH == 0
    }
}

/* ---------- Die Geraet-Naht ---------- */

impl Geraet for Mock {
    fn reg_lesen(&self, offset: u32) -> u32 {
        let k = self.kern.borrow();
        match offset {
            // `xhci_cap_read`: CapLength 0x40, Revision 1.0 → 0x0100_0040.
            CAP_CAPLAENGE if !k.kaputt_raster => 0x0100_0040,
            CAP_CAPLAENGE => 0x0200_0030,
            // HCSPARAMS1 ohne −1: (ports << 24) | (intrs << 8) | slots.
            CAP_HCS1 => (ANZAHL_PORTS << 24) | (1 << 8) | ANZAHL_SLOTS,
            USBCMD => k.usbcmd,
            // `xhci_oper_read` Fall 0x04: roher Status, CNR setzt qemu-xhci nie.
            USBSTS => k.usbsts,
            PAGESIZE => 1, // 4 KiB
            CRCR_LO => (k.crcr as u32) & !0xe,
            CRCR_HI => (k.crcr >> 32) as u32,
            DCBAAP_LO => k.dcbaap as u32,
            DCBAAP_HI => (k.dcbaap >> 32) as u32,
            CONFIG => k.config,
            // MFINDEX: der Mock zeitert keine Interrupt-IN-Transfers.
            MFINDEX => 0,
            IMAN => k.iman,
            ERSTSZ => k.erstsz,
            ERSTBA_LO => k.erstba_lo,
            ERSTBA_HI => k.erstba_hi,
            ERDP_LO => (k.erdp & 0xffff_ffff) as u32,
            ERDP_HI => (k.erdp >> 32) as u32,
            o if port_index(o).is_some() => k.portsc[port_index(o).unwrap() as usize],
            _ => 0,
        }
    }

    fn reg_schreiben(&mut self, offset: u32, wert: u32) {
        let mut k = self.kern.borrow_mut();
        match offset {
            USBCMD => k.usbcmd_schreiben(wert),
            // `xhci_oper_write` Fall 0x04: HSE|EINT|PCD|SRE sind W1C.
            USBSTS => k.usbsts &= !(wert & USBSTS_W1C),
            // `xhci_oper_write` Fall 0x18: CRR bleibt erhalten.
            CRCR_LO => k.crcr = (k.crcr & 0xffff_ffff_0000_0000) | u64::from(wert & 0xffff_ffcf),
            CRCR_HI => {
                // Fall 0x1c: ohne CA|CS bei gesetztem CRR wird der Ring ueber
                // (lo & ~0x3f | high<<32) neu verankert — `xhci_ring_init`
                // setzt Lesezeiger auf die Basis und CCS zwingend auf 1.
                let alter_lo = k.crcr as u32;
                k.crcr = (u64::from(wert) << 32) | u64::from(alter_lo & !0x3f);
                k.kom_deq = k.crcr;
                k.kom_ccs = 1;
            }
            DCBAAP_LO => k.dcbaap = (k.dcbaap & !0xffff_ffff) | u64::from(wert & 0xffff_ffc0),
            DCBAAP_HI => k.dcbaap = (k.dcbaap & 0xffff_ffff) | (u64::from(wert) << 32),
            CONFIG => k.config = wert & 0xff,
            IMAN => {
                // `xhci_runtime_write` 0x00: IP wischen, IE setzen/loeschen.
                if wert & IMAN_IP != 0 {
                    k.iman &= !IMAN_IP;
                }
                k.iman = (k.iman & !IMAN_IE) | (wert & IMAN_IE);
            }
            ERSTSZ => k.erstsz = wert & 0xffff,
            ERSTBA_LO => k.erstba_lo = wert & !0x3f,
            ERSTBA_HI => {
                k.erstba_hi = wert;
                k.er_reset(wert);
            }
            ERDP_LO => {
                // Fall 0x18: EHB bleibt nur erhalten, wenn nicht gerade
                // damit gewischt wird; mit gesetztem EHB und noch offenen
                // Ereignissen hebt QEMU den Interrupt sofort wieder.
                let vorher_ehb = k.erdp & u64::from(ERDP_EHB);
                let gesetzt = wert & ERDP_EHB != 0;
                let neu = if gesetzt { 0 } else { vorher_ehb };
                k.erdp = (k.erdp & 0xffff_ffff_0000_0000) | u64::from(wert & !ERDP_EHB) | neu;
                if gesetzt {
                    k.ereignis_nach_erdp();
                }
            }
            ERDP_HI => k.erdp = (k.erdp & 0xffff_ffff) | (u64::from(wert) << 32),
            o if port_index(o).is_some() => k.portsc_schreiben(port_index(o).unwrap() + 1, wert),
            o if (DOORBELL_BASIS..DOORBELL_BASIS + 4 * 33).contains(&o) => {
                let dbb = (o - DOORBELL_BASIS) / 4;
                // `xhci_doorbell_write`: im Stillstand und tot ruehrt sich nichts.
                if !k.laeuft() {
                    return;
                }
                if dbb == 0 {
                    if wert == 0 && !k.taube_kommandos {
                        k.kommandos_abarbeiten();
                    }
                } else if dbb <= ANZAHL_SLOTS && wert & 0xff >= 1 && wert & 0xff <= 31 {
                    k.endpunkt_kicken(dbb, wert & 0xff);
                }
            }
            _ => {}
        }
    }

    fn phys_lesen(&self, addr: u64) -> u64 {
        self.kern.borrow().qword_lesen(addr & !7)
    }

    fn phys_schreiben(&mut self, addr: u64, wert: u64) {
        let basis = addr & !7;
        let mut k = self.kern.borrow_mut();
        k.bytes_schreiben(basis, &wert.to_le_bytes());
    }

    fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
        let mut k = self.kern.borrow_mut();
        let seite = k.naechste_seite;
        k.naechste_seite += 4096;
        Ok(seite)
    }

    fn millis(&self) -> u64 {
        let mut k = self.kern.borrow_mut();
        let jetzt = k.uhr;
        k.uhr += 1;
        jetzt
    }
}

/// PORTSC-Offset → Port-Index (0-based); Ports 1..=4 ab 0x440 alle 0x10.
fn port_index(offset: u32) -> Option<u32> {
    if (PORTSC_BASIS..PORTSC_BASIS + PORTSC_SCHRITT * ANZAHL_PORTS).contains(&offset)
        && (offset - PORTSC_BASIS).is_multiple_of(PORTSC_SCHRITT)
    {
        Some((offset - PORTSC_BASIS) / PORTSC_SCHRITT)
    } else {
        None
    }
}

/* ---------- Controller-Maschine (Zeile fuer Zeile aus hcd-xhci.c) ---------- */

impl Kern {
    /// `xhci_oper_write` Fall 0x00: Run-Wechsel schaltet HCH, Maske
    /// 0xc0f, dann HCRST.
    fn usbcmd_schreiben(&mut self, wert: u32) {
        if wert & USBCMD_RUN != 0 && self.usbcmd & USBCMD_RUN == 0 {
            self.usbsts &= !USBSTS_HCH; // `xhci_run`
        } else if wert & USBCMD_RUN == 0 && self.usbcmd & USBCMD_RUN != 0 {
            self.usbsts |= USBSTS_HCH; // `xhci_stop`
        }
        self.usbcmd = wert & 0xc0f;
        if wert & USBCMD_HCRST != 0 {
            self.hart_zuruecksetzen();
        }
    }

    /// `xhci_reset`: usbcmd aus, HCH an, Ringe und Slots fort, danach
    /// `xhci_port_update` je Port (Ereignisse nur, wenn der Controller
    /// laeuft — nach dem Reset ist er es nicht).
    fn hart_zuruecksetzen(&mut self) {
        self.usbcmd = 0;
        self.usbsts = USBSTS_HCH;
        self.crcr = 0;
        self.kom_deq = 0;
        self.kom_ccs = 1;
        self.dcbaap = 0;
        self.erstsz = 0;
        self.erstba_lo = 0;
        self.er_start = 0;
        self.er_sz = 0;
        self.er_index = 0;
        self.er_pcs = 1;
        self.erdp = 0;
        self.iman = 0;
        self.config = 0;
        self.erstba_hi = 0;
        self.slot_belegt = false;
        self.slot_adressiert = false;
        self.octxe = 0;
        self.eps.clear();
        self.geparkt = None;
        self.port_aktualisieren();
    }

    /// `xhci_port_update` je Port: PP, mit Geraet CCS + Speed +
    /// PLS=Polling (Full-Speed), Änderungs-Bit CSC.
    fn port_aktualisieren(&mut self) {
        for i in 0..ANZAHL_PORTS as usize {
            let nr = i as u32 + 1;
            let mut sc = PORTSC_PP;
            if self.angesteckt && nr == 1 {
                sc |= PORTSC_CCS
                    | (self.schnell << PORTSC_SPEED_SHIFT)
                    | (PLS_POLLING << PORTSC_PLS_SHIFT);
            }
            self.portsc[i] = sc;
            self.port_melden(nr, PORTSC_CSC);
        }
    }

    /// `xhci_port_write` (Fall 0x00): PR loest `xhci_port_reset` synchron
    /// aus (Full-Speed: PLS=U0, PED an, PR aus, PRC melden); Aenderungs-
    /// Bits werden per geschriebener 1 geloescht; PP ist les-/schreibbar.
    fn portsc_schreiben(&mut self, nr: u32, wert: u32) {
        let i = (nr - 1) as usize;
        if wert & PORTSC_PR != 0 {
            // `xhci_port_reset` ohne Warm: nur mit Geraet.
            if !(self.angesteckt && nr == 1) {
                return;
            }
            self.usb_device_reset();
            let mut sc = self.portsc[i] & !(PORTSC_PR | (0xf << PORTSC_PLS_SHIFT));
            sc |= PORTSC_PED; // PLS-U0 ist Code 0
            self.portsc[i] = sc;
            self.port_melden(nr, PORTSC_PRC);
            return;
        }
        let mut sc = self.portsc[i];
        sc &= !(wert & PORTSC_W1C);
        sc &= !PORTSC_PP;
        sc |= wert & PORTSC_PP;
        self.portsc[i] = sc;
    }

    /// `xhci_port_notify`: Bit setzen, Ereignis nur wenn es fehlte;
    /// Ereignis-Zeiger = Portnummer << 24.
    fn port_melden(&mut self, nr: u32, bit: u32) {
        let i = (nr - 1) as usize;
        if self.portsc[i] & bit == bit {
            return;
        }
        self.portsc[i] |= bit;
        if !self.laeuft() {
            return;
        }
        let zeiger = u64::from(nr << 24);
        self.ereignis_schreiben(ER_PORT_STATUS_CHANGE, CC_SUCCESS, 0, 0, zeiger, 0);
    }

    /// `xhci_die`: setzt nur HCE. QEMUs Schreiblogik loescht HCE nie per
    /// W1C (nur HSE|EINT|PCD|SRE) — allein der HCRST im Aufbau hilft.
    /// Der Betrieb laeuft derweil weiter (`laeuft` prueft HCH, nicht HCE).
    fn sterben(&mut self) {
        self.usbsts |= USBSTS_HCE;
    }

    /// `xhci_er_reset`: erstsz oder erstba Null heisst „dereignisiert"
    /// (nur Ring weg, kein Tod); sonst ist genau ein Segment erlaubt,
    /// dessen Groesse 16..=4096 sein muss.
    fn er_reset(&mut self, hoch: u32) {
        let erstba = (u64::from(hoch) << 32) | u64::from(self.erstba_lo);
        if self.erstsz == 0 || erstba == 0 {
            self.er_start = 0;
            self.er_sz = 0;
            return;
        }
        if self.erstsz != 1 {
            self.sterben();
            return;
        }
        let basis = self.qword_lesen(erstba) & !0xf;
        let eintrag = self.dw_lesen(erstba + 8) & 0xffff;
        if !(16..=4096).contains(&eintrag) {
            self.sterben();
            return;
        }
        self.er_start = basis;
        self.er_sz = eintrag;
        self.er_index = 0;
        self.er_pcs = 1;
    }

    /// `xhci_write_event` mit den `xhci_event`-Guards: ERDP außerhalb des
    /// Rings toetet den Controller (bei nie gesetztem Ring ist er immer
    /// außerhalb), voller Ring meldet cc 21 bzw. verwirft das Ereignis
    /// still — gehoben wird der Interrupt in jedem der drei Zweige.
    fn ereignis_schreiben(
        &mut self,
        typ: u32,
        cc: u32,
        slotid: u32,
        epid: u32,
        zeiger: u64,
        laenge: u32,
    ) {
        let ende = self.er_start + TRB_GROESSE * u64::from(self.er_sz);
        if self.erdp < self.er_start || self.erdp >= ende {
            self.sterben();
            return;
        }
        let verbraucher = ((self.erdp - self.er_start) / TRB_GROESSE) as u32;
        if (self.er_index + 2) % self.er_sz == verbraucher {
            self.ereignis_roh(ER_HOST_CONTROLLER, CC_EVENT_RING_FULL, 0, 0, 0, 0);
            return;
        }
        if (self.er_index + 1) % self.er_sz == verbraucher {
            return; // Ring voll: Ereignis still verworfen
        }
        self.ereignis_roh(typ, cc, slotid, epid, zeiger, laenge);
    }

    /// Producer-Schritt (`xhci_write_event`) mit dem Heben des Interrupts
    /// danach (`xhci_intr_raise`): EHB in ERDP, IMAN.IP und USBSTS.EINT —
    /// beide unabhaengig davon, ob IE oder INTE gesetzt sind.
    fn ereignis_roh(
        &mut self,
        typ: u32,
        cc: u32,
        slotid: u32,
        epid: u32,
        zeiger: u64,
        laenge: u32,
    ) {
        let stele = self.er_start + TRB_GROESSE * u64::from(self.er_index);
        self.bytes_schreiben(stele, &zeiger.to_le_bytes());
        self.dw_schreiben(stele + 8, laenge | (cc << TRB_CC_SHIFT));
        let mut steuerung =
            (slotid << TRB_SLOT_SHIFT) | (epid << TRB_EPID_SHIFT) | (typ << TRB_TYP_SHIFT);
        if self.er_pcs != 0 {
            steuerung |= TRB_C;
        }
        self.dw_schreiben(stele + 12, steuerung);
        self.er_index += 1;
        if self.er_index >= self.er_sz {
            self.er_index = 0;
            self.er_pcs ^= 1;
        }
        self.interrupt_heben();
    }

    /// `xhci_intr_raise`: EHB merken, IP und EINT setzen — der Geber
    /// (PCI-Interrupt) ist fuer den gepollten Mock nicht erreichbar.
    fn interrupt_heben(&mut self) {
        self.erdp |= u64::from(ERDP_EHB);
        self.iman |= IMAN_IP;
        self.usbsts |= USBSTS_EINT;
    }

    /// ERDP-Schreib mit gesetztem EHB: sitzt noch ein Ereignis vor dem
    /// Verbraucher, hebt QEMU den Interrupt sofort wieder.
    fn ereignis_nach_erdp(&mut self) {
        if self.er_sz == 0 {
            return;
        }
        let ende = self.er_start + TRB_GROESSE * u64::from(self.er_sz);
        let verbraucher = self.erdp;
        if verbraucher < self.er_start || verbraucher >= ende {
            return;
        }
        if ((verbraucher - self.er_start) / TRB_GROESSE) as u32 != self.er_index {
            self.interrupt_heben();
        }
    }
}

/* ---------- TRBs und Ringe ---------- */

/// Eine gelesene TRB — Felder wie `XHCITRB`: `parameter` = DW0/1,
/// `status` = DW2, `steuerung` = DW3, dazu die Stelle, an der sie lag,
/// und der Lesezyklus, unter dem sie verbraucht wurde.
#[derive(Clone, Copy)]
struct Trb {
    stele: u64,
    ccs: u32,
    parameter: u64,
    status: u32,
    steuerung: u32,
}

impl Trb {
    fn typ(&self) -> u32 {
        (self.steuerung >> TRB_TYP_SHIFT) & 0x3f
    }
}

/// Das Ergebnis einer Geräte-Anfrage, wie `usb_handle_packet` es hinterlässt.
enum Antwort {
    /// Antwortdaten für die Datenphase (IN); die Länge bestimmt, ob der
    /// Bericht gekürzt ankommt (`xhci_xfer_report`: `shortpkt`).
    Daten(Vec<u8>),
    /// reine Statusphase
    Erfolg,
    /// `USB_RET_STALL`
    Stall,
}

impl Kern {
    /// `xhci_ring_fetch`: folgt `TR_LINK` (Lesezeiger auf das Ziel, CCS bei
    /// TC kippen) und liefert die nächste TRB, deren C-Wort zum Lesezyklus
    /// passt; sonst `None`. Der Sprung ans Ringende geschieht ausschliesslich
    /// ueber die Link-TRB — der Ring wird flach als absolute Adresse
    /// gefuehrt, genau wie `XHCIRing.dequeue`. Rueckgabe: TRB und der
    /// Lesezeiger, der nach ihrem Verbrauch gilt.
    fn ring_fetch(&mut self, deq: u64, ccs: u32) -> Option<(Trb, u64, u32)> {
        let mut leser = deq;
        let mut zyklus = ccs;
        let mut verknuepfungen = 0;
        loop {
            let (parameter, status, steuerung) = self.trb_lesen(leser);
            if steuerung & TRB_C != zyklus {
                return None;
            }
            let typ = (steuerung >> TRB_TYP_SHIFT) & 0x3f;
            if typ != TR_LINK {
                let trb = Trb {
                    stele: leser,
                    ccs: zyklus,
                    parameter,
                    status,
                    steuerung,
                };
                return Some((trb, leser + TRB_GROESSE, zyklus));
            }
            verknuepfungen += 1;
            if verknuepfungen > VERKNUEPFUNGS_KAPPE {
                return None; // `TRB_LINK_LIMIT`
            }
            leser = parameter & !0xf; // `xhci_mask64`
            if steuerung & TRB_LK_TC != 0 {
                zyklus ^= 1;
            }
        }
    }

    /// `xhci_ring_chain_length` und der Abruf der Kette in einem: die TDs
    /// bis der CH-Bit fällt — ein SETUP hält die Kette bis zur STATUS-TRB
    /// fest (`control_td_set`). `None` wie QEMU bei abweichendem C-Wort
    /// (Kette ungueltig, kein Ereignis); `Some(vec![])` gibt es nicht.
    fn kette_holen(&mut self, deq: u64, ccs: u32) -> Option<(Vec<Trb>, u64, u32)> {
        let mut leser = deq;
        let mut zyklus = ccs;
        let mut menge = 0usize;
        let mut steuerung_kette = false;
        let mut verknuepfungen = 0;
        loop {
            if menge as i32 > KETTEN_KAPPE {
                return None;
            }
            let (parameter, _status, steuerung) = self.trb_lesen(leser);
            if steuerung & TRB_C != zyklus {
                return None; // -length: Kette gueltig zu Ende, nichts zu tun
            }
            let typ = (steuerung >> TRB_TYP_SHIFT) & 0x3f;
            if typ == TR_LINK {
                verknuepfungen += 1;
                if verknuepfungen > VERKNUEPFUNGS_KAPPE {
                    return None;
                }
                leser = parameter & !0xf;
                if steuerung & TRB_LK_TC != 0 {
                    zyklus ^= 1;
                }
                continue;
            }
            menge += 1;
            leser += TRB_GROESSE;
            if typ == TR_SETUP {
                steuerung_kette = true;
            } else if typ == TR_STATUS {
                steuerung_kette = false;
            }
            if !steuerung_kette && steuerung & TRB_TR_CHAIN == 0 {
                break;
            }
        }
        // Die Länge steht fest; der Abruf kann danach nicht mehr scheitern
        // (QEMU würde bei DMA-Fehler sterben — RAM-Lesen kann hier nicht
        // fehlschlagen).
        let mut kette = Vec::with_capacity(menge);
        let (mut zeiger, mut zyklus) = (deq, ccs);
        for _ in 0..menge {
            let (trb, neuer_deq, neuer_ccs) = self.ring_fetch(zeiger, zyklus)?;
            kette.push(trb);
            zeiger = neuer_deq;
            zyklus = neuer_ccs;
        }
        Some((kette, zeiger, zyklus))
    }

    /// `xhci_set_ep_state` (ohne Streams): Zustand in DW0[2:0], Lesezeiger
    /// in DW2/DW3 — in den Ausgangskontext des Endpunkts zurück.
    fn zustand_schreiben(&mut self, ep: Ep) {
        let alt = self.dw_lesen(ep.rueckgabe);
        self.dw_schreiben(
            ep.rueckgabe,
            (alt & !EP_ZUSTAND_MASKE) | (ep.zustand & EP_ZUSTAND_MASKE),
        );
        let zeiger = ep.deq | u64::from(ep.ccs & 1); // `dequeue | ccs`
        self.dw_schreiben(ep.rueckgabe + 8, zeiger as u32);
        self.dw_schreiben(ep.rueckgabe + 12, (zeiger >> 32) as u32);
    }
}

/* ---------- Kommandos — Spiegel von xhci_process_commands ---------- */

impl Kern {
    /// `usb_device_reset` → `hid_reset`: Protokoll zurueck auf Bericht,
    /// Vorrat leer. Der Mock traegt das Geraet im Controller; Bus-Reset
    /// (ADDRESS) und HCRST treffen denselben Zustand.
    fn usb_device_reset(&mut self) {
        self.protokoll_boot = false;
        self.berichte.clear();
    }

    /// `xhci_get_slot`: das Slot-Feld der Kommando-TRB — 0 oder ueber der
    /// Slotzahl ist ein TRB-Fehler, ein nicht aktivierter Slot ein nicht
    /// aktivierter Slot (cc 11). Der Mock fuehrt genau ein Slot (der
    /// Treiber belegt eins); ein zweites ENABLE meldet `CC_NO_SLOTS`.
    fn kommando_slot(&self, slotid: u32) -> Result<(), u32> {
        if !(1..=ANZAHL_SLOTS).contains(&slotid) {
            return Err(CC_TRB_ERROR);
        }
        if !self.slot_belegt {
            return Err(CC_SLOT_NOT_ENABLED);
        }
        Ok(())
    }

    /// `xhci_read_dcbaa`: der Qword des Slots in der Device-Context-Basis
    /// zeigt auf den Ausgangskontext (`xhci_mask64`, Zeiger sind
    /// 64-Byte-ausgerichtet). `defekte_dcbaa` laesst die Tabelle ins Leere
    /// zeigen — DMA-Fehler, cc 5; ein Nullzeiger gilt ebenfalls als
    /// Defekt, damit ein Fehlerpfad nie stumm auf Adresse 0 schreibt.
    fn ausgangskontext(&self, slotid: u32) -> Option<u64> {
        if self.defekte_dcbaa {
            return None;
        }
        let wert = self.qword_lesen(self.dcbaap + 8 * u64::from(slotid)) & !0xf;
        (wert != 0).then_some(wert)
    }

    /// `xhci_process_commands`: laeuft nur bei RUN; holt TRB um TRB aus dem
    /// Kommando-Ring (flacher Lesezeiger, Umlaufen nur ueber `TR_LINK`) und
    /// legt je verbrauchte TRB genau ein `ER_COMMAND_COMPLETE` mit der
    /// TRB-Adresse als Zeiger ab — auch bei Fehler-cc; die Kette laeuft
    /// weiter, bis der Lesezeiger auf eine TRB ohne offenen Zyklus trifft
    /// oder die Kommando-Kappe faellt. CRR fuehrt der Mock nicht: ohne
    /// CA/CS-Zweig ist es wirkungslos, und der Treiber liest es nie. Der
    /// Taubheits-Schalter (Sabotage) ruehrt den Ring nicht an.
    fn kommandos_abarbeiten(&mut self) {
        if !self.laeuft() || self.taube_kommandos {
            return;
        }
        let mut deq = self.kom_deq;
        let mut ccs = self.kom_ccs;
        let mut slotid;
        let mut befehle = 0u32;
        while let Some((trb, neuer_deq, neuer_ccs)) = self.ring_fetch(deq, ccs) {
            deq = neuer_deq;
            ccs = neuer_ccs;
            let typ = trb.typ();
            let gerufenes_slot = (trb.steuerung >> TRB_SLOT_SHIFT) & 0xff;
            // `TRB_CR_EPID_MASK` ist 0x1f, nicht das Byte.
            let epid = (trb.steuerung >> TRB_EPID_SHIFT) & 0x1f;
            // Wie `xhci_get_slot`: auf dem Fehlerpfad bleibt das
            // Slotfeld des Ereignisses 0 — es wird nur im Erfolgspfad
            // gesetzt. QEMUs `slotid` haelt sich ueber die Schleife.
            slotid = 0;
            let ccode = match typ {
                CR_ENABLE_SLOT => {
                    // QEMU ignoriert das Slotfeld der TRB und sucht das
                    // erste freie Slot; keins frei => cc 9, slotid 0.
                    if self.slot_belegt {
                        CC_NO_SLOTS
                    } else {
                        self.slot_belegt = true;
                        slotid = 1;
                        CC_SUCCESS
                    }
                }
                CR_DISABLE_SLOT => match self.kommando_slot(gerufenes_slot) {
                    Ok(()) => {
                        slotid = gerufenes_slot;
                        self.slot_entlassen();
                        CC_SUCCESS
                    }
                    Err(code) => code,
                },
                CR_ADDRESS_DEVICE => {
                    match self.kommando_slot(gerufenes_slot) {
                        Ok(()) => {
                            slotid = gerufenes_slot;
                            // `trb.control & TRB_CR_BSR` — Bit 9, nicht Bit 2.
                            self.adresse_zuweisen(
                                trb.parameter & !0xf,
                                trb.steuerung & (1 << 9) != 0,
                            )
                        }
                        Err(code) => code,
                    }
                }
                CR_CONFIGURE_ENDPOINT => {
                    match self.kommando_slot(gerufenes_slot) {
                        Ok(()) => {
                            slotid = gerufenes_slot;
                            // `TRB_CR_DC` ist Bit 9 (`TRB_CR_BSR = TRB_CR_DC = 1 << 9`).
                            self.konfiguration_setzen(
                                trb.parameter & !0xf,
                                trb.steuerung & (1 << 9) != 0,
                            )
                        }
                        Err(code) => code,
                    }
                }
                CR_EVALUATE_CONTEXT => match self.kommando_slot(gerufenes_slot) {
                    Ok(()) => {
                        slotid = gerufenes_slot;
                        self.bewertungsdurchlauf(trb.parameter & !0xf)
                    }
                    Err(code) => code,
                },
                CR_STOP_ENDPOINT => match self.kommando_slot(gerufenes_slot) {
                    Ok(()) => {
                        slotid = gerufenes_slot;
                        self.ep_anhalten(epid)
                    }
                    Err(code) => code,
                },
                CR_RESET_ENDPOINT => match self.kommando_slot(gerufenes_slot) {
                    Ok(()) => {
                        slotid = gerufenes_slot;
                        self.ep_neustart(epid)
                    }
                    Err(code) => code,
                },
                CR_SET_TR_DEQUEUE => match self.kommando_slot(gerufenes_slot) {
                    Ok(()) => {
                        slotid = gerufenes_slot;
                        self.ep_neue_dequeue(epid, trb.parameter)
                    }
                    Err(code) => code,
                },
                // RESET_DEVICE faehrt der Treiber nie; QEMUs
                // `xhci_reset_slot` (Nuke + Slot zurueck auf DEFAULT)
                // bleibt nachgebildet.
                CR_RESET_DEVICE => match self.kommando_slot(gerufenes_slot) {
                    Ok(()) => {
                        slotid = gerufenes_slot;
                        self.geraet_zuruecksetzen()
                    }
                    Err(code) => code,
                },
                // GET_PORT_BANDWIDTH: QEMU schreibt den Wert 80 ueber die
                // Portzahl ab Kontext+1 und bestaetigt mit cc 1 (TODO-
                // Platzhalter in QEMU); der Treiber faehrt es nie.
                CR_GET_PORT_BANDWIDTH => {
                    let zeiger = trb.parameter & !0xf;
                    for i in 0..ANZAHL_PORTS as u64 {
                        self.byte_schreiben(zeiger + 1 + i, 80);
                    }
                    CC_SUCCESS
                }
                CR_NOOP => CC_SUCCESS,
                // Unbekanntes Kommando: cc 5 wie QEMUs default-Zweig.
                _ => CC_TRB_ERROR,
            };
            self.ereignis_schreiben(ER_COMMAND_COMPLETE, ccode, slotid, 0, trb.stele, 0);
            befehle += 1;
            if befehle > BEFEHL_KAPPE {
                break; // COMMAND_LIMIT: stehen bleiben, keine weiteren Ereignisse
            }
        }
        self.kom_deq = deq;
        self.kom_ccs = ccs;
    }

    /// `xhci_disable_slot`: alle Endpunkte abmelden (der geparkte
    /// Melde-Transfer faellt still — auf seine Aufloesung wartet hier
    /// keiner), Slot freigeben.
    fn slot_entlassen(&mut self) {
        self.eps.clear();
        self.geparkt = None;
        self.slot_adressiert = false;
        self.slot_belegt = false;
        self.octxe = 0;
    }

    /// `xhci_address_slot`: Eingabe-Kopf streng `{0, 3}`, Port und Route
    /// gegen den Root-Hub (Mock: Geraet haengt an Port 1, Route 0),
    /// Bus-Reset vor der Adresssetzung, dann Eingabe-Kontext wortlich in
    /// den Ausgangskontext zurueckspielen (Slot ADRESSED, ep0 laufend).
    /// Der BSR-Zweig (`trb.control & TRB_CR_BSR`) laesst den Slot auf
    /// DEFAULT stehen, ohne Adresse — der Treiber faehrt ihn nie.
    /// Formfehler wie QEMU: cc 5.
    fn adresse_zuweisen(&mut self, ictx: u64, zurueckgestellt: bool) -> u32 {
        if self.dw_lesen(ictx) != 0 || self.dw_lesen(ictx + 4) != 3 {
            return CC_TRB_ERROR;
        }
        let Some(octx) = self.ausgangskontext(1) else {
            return CC_TRB_ERROR;
        };
        // `xhci_lookup_uport`: Portnummer in DW1[23:16]; die Route steht
        // in den Nibblen von DW0 und muss am Root-Hub leer (0) sein.
        let port = (self.dw_lesen(ictx + 36) >> 16) & 0xff;
        if self.dw_lesen(ictx + 32) != 0 || port != 1 {
            return CC_TRB_ERROR;
        }
        // `!dev || !dev->attached` — QEMU meldet hier cc 4, nicht cc 5.
        if !self.angesteckt {
            return CC_TRANSACTION;
        }
        let mut slot_kopf = [0u32; 4];
        for (i, dw) in slot_kopf.iter_mut().enumerate() {
            *dw = self.dw_lesen(ictx + 32 + 4 * i as u64);
        }
        let mut ep0_kopf = [0u32; 5];
        for (i, dw) in ep0_kopf.iter_mut().enumerate() {
            *dw = self.dw_lesen(ictx + 64 + 4 * i as u64);
        }
        // `usb_device_reset(dev)` — hid_reset — vor der Adresssetzung.
        self.usb_device_reset();
        self.slot_adressiert = true;
        self.octxe = octx;
        if zurueckgestellt {
            // BSR: Slot bleibt DEFAULT, ohne Adressvermerk.
            slot_kopf[3] = SLOT_GRUND << SLOT_SHIFT;
        } else {
            slot_kopf[3] = (SLOT_ADDRESSE << SLOT_SHIFT) | 1;
        }
        // `xhci_enable_ep(1, octx+32, ep0_ctx)`: Ring aus DW2/DW3
        // (`init_epctx`), Zustand auf laufend, uebrige DWs unveraendert.
        let deq = u64::from(ep0_kopf[2] & !0xf) | (u64::from(ep0_kopf[3]) << 32);
        let ccs = ep0_kopf[2] & 1;
        ep0_kopf[0] = (ep0_kopf[0] & !EP_ZUSTAND_MASKE) | EP_LAEUFT;
        for (i, dw) in slot_kopf.iter().enumerate() {
            self.dw_schreiben(octx + 4 * i as u64, *dw);
        }
        for (i, dw) in ep0_kopf.iter().enumerate() {
            self.dw_schreiben(octx + 32 + 4 * i as u64, *dw);
        }
        self.eps.insert(
            1,
            Ep {
                deq,
                ccs,
                zustand: EP_LAEUFT,
                rueckgabe: octx + 32,
            },
        );
        CC_SUCCESS
    }

    /// `xhci_configure_slot`: Disable-Kette (cc-Ablauf wie QEMU: erst
    /// dcbaa, dann Kopf), sonst Kopf-Guards `{drop, add}` mit Add-Bit 0,
    /// Slot-Zustand ab ADRESSED (cc 19), Drop-Vektor ab Endpunkt 2,
    /// Add-Vektor mit Endpunkt-Kontext bei `ictx + 32 + 32 * epid` und
    /// Rueckgabe bei `octx + 32 * epid`; zum Schluss Slot KONFIGURIERT und
    /// die Eintragzahl aus dem Eingabe-Slot-Kontext.
    fn konfiguration_setzen(&mut self, ictx: u64, deaktiviere: bool) -> u32 {
        let Some(octx) = self.ausgangskontext(1) else {
            return CC_TRB_ERROR;
        };
        let kopf0 = self.dw_lesen(ictx);
        let kopf1 = self.dw_lesen(ictx + 4);
        if deaktiviere {
            let zu_schliessen: Vec<u32> = self.eps.range(2..).map(|(k, _)| *k).collect();
            for epid in zu_schliessen {
                self.endpunkt_abmelden(epid);
            }
            let zustand = self.dw_lesen(octx + 12);
            self.dw_schreiben(
                octx + 12,
                (zustand & !(SLOT_ZUSTAND_MASKE << SLOT_SHIFT)) | (SLOT_ADDRESSE << SLOT_SHIFT),
            );
            return CC_SUCCESS;
        }
        if kopf0 & 0x3 != 0 || kopf1 & 0x3 != 1 {
            return CC_TRB_ERROR;
        }
        let zustand = self.dw_lesen(octx + 12);
        if (zustand >> SLOT_SHIFT) & SLOT_ZUSTAND_MASKE < SLOT_ADDRESSE {
            return CC_CONTEXT_STATE;
        }
        for epid in 2..=31u32 {
            if kopf0 & (1 << epid) != 0 {
                self.endpunkt_abmelden(epid);
            }
            if kopf1 & (1 << epid) != 0 {
                self.endpunkt_anmelden(
                    ictx + 32 + 32 * u64::from(epid),
                    octx + 32 * u64::from(epid),
                    epid,
                );
            }
        }
        let islot_dw0 = self.dw_lesen(ictx + 32);
        let zustand = self.dw_lesen(octx + 12);
        self.dw_schreiben(
            octx + 12,
            (zustand & !(SLOT_ZUSTAND_MASKE << SLOT_SHIFT)) | (SLOT_KONFIGURIERT << SLOT_SHIFT),
        );
        let slot_dw0 = self.dw_lesen(octx);
        self.dw_schreiben(
            octx,
            (slot_dw0 & !(SLOT_ZUSTAND_MASKE << SLOT_SHIFT))
                | (islot_dw0 & (SLOT_ZUSTAND_MASKE << SLOT_SHIFT)),
        );
        CC_SUCCESS
    }

    /// `xhci_enable_ep`: erst abmelden, dann den Endpunkt-Kontext
    /// uebernehmen — Zustand auf laufend — und den TRB-Ring aus DW2/DW3
    /// (`xhci_init_epctx`: Lesezeiger `addr64(ctx[2] & ~0xf, ctx[3])`,
    /// CCS aus Bit 0 des Nieder-Wortes). QEMU meldet auch einen Endpunkt
    /// mit Typ 0 an; der Mock tut es ihm gleich.
    fn endpunkt_anmelden(&mut self, eingang: u64, rueckgabe: u64, epid: u32) {
        self.endpunkt_abmelden(epid);
        let dw0 = self.dw_lesen(eingang);
        let dw1 = self.dw_lesen(eingang + 4);
        let dw2 = self.dw_lesen(eingang + 8);
        let dw3 = self.dw_lesen(eingang + 12);
        self.dw_schreiben(rueckgabe, (dw0 & !EP_ZUSTAND_MASKE) | EP_LAEUFT);
        self.dw_schreiben(rueckgabe + 4, dw1);
        self.dw_schreiben(rueckgabe + 8, dw2);
        self.dw_schreiben(rueckgabe + 12, dw3);
        self.eps.insert(
            epid,
            Ep {
                deq: u64::from(dw2 & !0xf) | (u64::from(dw3) << 32),
                ccs: dw2 & 1,
                zustand: EP_LAEUFT,
                rueckgabe,
            },
        );
    }

    /// `xhci_disable_ep`: fehlender Endpunkt ist erfolglos-erfolgreich
    /// (cc 1, wie QEMUs "already disabled"); die Aufloesung des Nuke
    /// (report 0) meldet nie — die geparkte Melde-Uebertragung faellt
    /// still weg (benannte Vereinfachung). Ohne dcbaa (Reset-Lage) wird
    /// der Ausgangskontext nicht angefasst, sonst auf DEAKTIVIERT
    /// zurueckgeschrieben.
    fn endpunkt_abmelden(&mut self, epid: u32) -> u32 {
        let Some(ep) = self.eps.remove(&epid) else {
            return CC_SUCCESS;
        };
        if epid == 3 {
            self.geparkt = None;
        }
        if self.dcbaap != 0 {
            let mut ep = ep;
            ep.zustand = 0;
            self.zustand_schreiben(ep);
        }
        CC_SUCCESS
    }

    /// `xhci_stop_ep`: fehlender Endpunkt gilt als nicht angemeldet, eine
    /// geparkte Uebertragung wird mit `CC_STOPPED` auf ihrer TRB gemeldet,
    /// der Endpunkt endet gestoppt.
    fn ep_anhalten(&mut self, epid: u32) -> u32 {
        if !(1..=31).contains(&epid) {
            return CC_TRB_ERROR;
        }
        let Some(ep) = self.eps.get(&epid) else {
            return CC_EP_NOT_ENABLED;
        };
        let mut ep = *ep;
        let park = if epid == 3 { self.geparkt.take() } else { None };
        if let Some(park) = park {
            self.ereignis_schreiben(ER_TRANSFER, CC_STOPPED, 1, epid, park.stele, 0);
        }
        ep.zustand = EP_STOPP;
        self.zustand_schreiben(ep);
        self.eps.insert(epid, ep);
        CC_SUCCESS
    }

    /// `xhci_reset_ep`: nur ein angehaltener Endpunkt ist zurueckzusetzen
    /// (sonst cc 19); die geparkte TD faellt lautlos, ein abgezogenes
    /// Geraet meldet Transaktionsfehler, danach steht der Endpunkt
    /// gestoppt (`EP_STOPPED`, nicht laufend).
    fn ep_neustart(&mut self, epid: u32) -> u32 {
        if !(1..=31).contains(&epid) {
            return CC_TRB_ERROR;
        }
        let Some(ep) = self.eps.get(&epid) else {
            return CC_EP_NOT_ENABLED;
        };
        let mut ep = *ep;
        if ep.zustand != EP_ANGEHALTEN {
            return CC_CONTEXT_STATE;
        }
        if epid == 3 {
            self.geparkt = None;
        }
        if !self.angesteckt {
            return CC_TRANSACTION;
        }
        ep.zustand = EP_STOPP;
        self.zustand_schreiben(ep);
        self.eps.insert(epid, ep);
        CC_SUCCESS
    }

    /// `xhci_set_ep_dequeue`: nur ein gestoppter Endpunkt bekommt einen
    /// neuen Lesezeiger (CCS aus Bit 0) und bleibt gestoppt. QEMU ruehrt
    /// die geparkte TD dabei nicht an; der Treiber faehrt das Kommando
    /// nie — die Nachbildung meldet Formfehler wie QEMU.
    fn ep_neue_dequeue(&mut self, epid: u32, zeiger: u64) -> u32 {
        if !(1..=31).contains(&epid) {
            return CC_TRB_ERROR;
        }
        let Some(ep) = self.eps.get(&epid) else {
            return CC_EP_NOT_ENABLED;
        };
        let mut ep = *ep;
        if ep.zustand != EP_STOPP {
            return CC_CONTEXT_STATE;
        }
        ep.deq = zeiger & !0xf;
        ep.ccs = (zeiger & 1) as u32;
        self.zustand_schreiben(ep);
        self.eps.insert(epid, ep);
        CC_SUCCESS
    }

    /// `xhci_evaluate_slot`: Kopf streng `{0, nur Bits 0/1}`; Bit 0
    /// uebernimmt die Latenz aus dem Eingabe-Slot-Kontext, Bit 1 die
    /// Paketgroesse des ep0 — jeweils in den Ausgangskontext. Der
    /// Treiber faehrt es nie; die Nachbildung bleibt vollstaendig.
    fn bewertungsdurchlauf(&mut self, ictx: u64) -> u32 {
        if self.dw_lesen(ictx) != 0 || self.dw_lesen(ictx + 4) & !0x3 != 0 {
            return CC_TRB_ERROR;
        }
        let Some(octx) = self.ausgangskontext(1) else {
            return CC_TRB_ERROR;
        };
        let kopf = self.dw_lesen(ictx + 4);
        if kopf & 0x1 != 0 {
            let eintrag = self.dw_lesen(ictx + 32 + 4);
            let ausgang = self.dw_lesen(octx + 4);
            self.dw_schreiben(octx + 4, (ausgang & !0xffff) | (eintrag & 0xffff));
        }
        if kopf & 0x2 != 0 {
            let eintrag = self.dw_lesen(ictx + 64 + 4);
            let ausgang = self.dw_lesen(octx + 32 + 4);
            self.dw_schreiben(
                octx + 36,
                (ausgang & !0xffff_0000) | (eintrag & 0xffff_0000),
            );
        }
        CC_SUCCESS
    }

    /// `xhci_reset_slot`: alle Endpunkte ab 2 abmelden, Slot-Zustand auf
    /// DEFAULT zurueck. Das Geraet selbst bleibt unberuehrt — QEMU ruft
    /// hier kein `usb_device_reset`.
    fn geraet_zuruecksetzen(&mut self) -> u32 {
        let Some(octx) = self.ausgangskontext(1) else {
            return CC_TRB_ERROR;
        };
        let zu_schliessen: Vec<u32> = self.eps.range(2..).map(|(k, _)| *k).collect();
        for epid in zu_schliessen {
            self.endpunkt_abmelden(epid);
        }
        let zustand = self.dw_lesen(octx + 12);
        self.dw_schreiben(
            octx + 12,
            (zustand & !(SLOT_ZUSTAND_MASKE << SLOT_SHIFT)) | (SLOT_GRUND << SLOT_SHIFT),
        );
        self.slot_adressiert = false;
        CC_SUCCESS
    }
}

/* ---------- Transfer-Maschine — Spiegel von xhci_kick_epctx ---------- */

/// Das Ende eines gefeuerten Transfers, nach den Schleifen-Variablen von
/// `xhci_kick_epctx`: fertig (Ring fortschreiben), geparkt (NAK, wird wie
/// `epctx->retry` beim naechsten Anstoss bedient) oder angehalten (Fehler,
/// `xhci_stall_ep` hat Ring und Kontext schon zurueckgeschrieben).
enum Abschluss {
    Fertig,
    Geparkt,
    Angehalten,
}

impl Kern {
    /// `xhci_kick_ep` + `xhci_kick_epctx`: inaktives Slot, fehlender oder
    /// angehaltener Endpunkt ruehrt nichts an; die retry-Uebertragung
    /// (geparktes Melde-TD) wird ZUERST von ihrer alten TRB-Stelle bedient,
    /// dann laeuft die Kette der Transfer-Ketten bis Kappe, NAK oder
    /// Fehler. Wie QEMU setzt jeder Kick den Endpunkt auf laufend zurueck
    /// und schreibt Zustand und Ring-Stand in den Ausgangskontext
    /// (`xhci_set_ep_state`). Der `kick_active`-Schutz fehlt: der Mock
    /// arbeitet jeden Anstoss synchron aus, niemand tritt waehrenddessen
    /// wieder ein.
    fn endpunkt_kicken(&mut self, slotid: u32, epid: u32) {
        // `xhci_kick_ep`: ohne aktives Slot oder angemeldeten Endpunkt
        // bewegt sich nichts.
        if !self.slot_belegt || !self.eps.contains_key(&epid) {
            return;
        }
        // `xhci_slot_ok` an der Spitze von `xhci_kick_epctx`: abgeklemmtes
        // Geraet — auch die geparkte Uebertragung bleibt liegen.
        if !self.angesteckt {
            return;
        }
        // Geparkte Uebertragung zuerst (`epctx->retry`): bei leerem Vorrat
        // bleibt sie liegen (NAK), sonst liefert der Mock von der alten
        // TRB-Stelle und faehrt dann in derselben Taktung weiter.
        if epid == 3 {
            if let Some(park) = self.geparkt {
                let Some(bericht) = self.berichte.pop_front() else {
                    return; // NAK: bleibt geparkt
                };
                let liefer = self.liefer_kappe(park.menge);
                for (i, wert) in bericht.iter().take(liefer).enumerate() {
                    self.byte_schreiben(park.puffer + i as u64, *wert);
                }
                self.meldung_event(slotid, epid, park.stele, park.menge, liefer);
                self.geparkt = None;
            }
        }
        let Some(mut ep) = self.eps.get(&epid).copied() else {
            return;
        };
        // Angehaltener Endpunkt laeuft nicht wieder an — nur
        // `RESET_ENDPOINT` oder eine neue Konfiguration loest ihn.
        if ep.zustand == EP_ANGEHALTEN {
            return;
        }
        // Jeder Kick setzt den Endpunkt auf laufend (`xhci_set_ep_state`).
        ep.zustand = EP_LAEUFT;
        self.zustand_schreiben(ep);
        self.eps.insert(epid, ep);
        // QEMUs Zeigerschutz: ein nie gesetzter Ring wird nicht getreten.
        // Im Mock kann der Lesezeiger nie 0 werden — die Pruefung bleibt.
        if ep.deq == 0 {
            return;
        }
        let mut anzahl = 0u32;
        // `xhci_ring_chain_length` samt Abruf: ohne gueltige Kette
        // (kein offener Zyklus) endet der Takt.
        while let Some((kette, neuer_deq, neuer_ccs)) = self.kette_holen(ep.deq, ep.ccs) {
            // QEMUs `ring_fetch` rueckt den Lesezeiger schon beim Abruf
            // weiter — der Mock schreibt ihn sofort fest.
            ep.deq = neuer_deq;
            ep.ccs = neuer_ccs;
            self.eps.insert(epid, ep);
            let abschluss = if epid == 1 {
                self.feuer_steuer(slotid, epid, &ep, &kette)
            } else {
                self.feuer_meldung(slotid, epid, &kette)
            };
            // Ueberraschendes Abklemmen nach dem Feuer: Verarbeitung stoppt.
            if !self.angesteckt {
                break;
            }
            match abschluss {
                Abschluss::Fertig => {
                    // `xhci_set_ep_state(EP_RUNNING)`: Ring-Stand zurueck.
                    self.zustand_schreiben(ep);
                }
                // `epctx->retry = xfer`: der Takt endet; Zustand und Stand
                // sind schon geschrieben, der Ring steht hinter dem TD.
                Abschluss::Geparkt => break,
                // `xhci_stall_ep` hat HALTED und Ring-Anfang
                // zurueckgeschrieben; `epctx->state == EP_HALTED` bricht.
                Abschluss::Angehalten => break,
            }
            let Some(neuer) = self.eps.get(&epid).copied() else {
                break;
            };
            ep = neuer;
            if ep.zustand == EP_ANGEHALTEN {
                break;
            }
            anzahl += 1;
            if anzahl > UEBERTRAGUNGS_KAPPE {
                break; // `TRANSFER_LIMIT`
            }
        }
    }

    /// Geliferte Berichtbytes einer IN-Uebertragung: `hid_keyboard_poll`
    /// fuellt den vollen 8-Byte-Bericht bis zur TD-Laenge; `kurzer_antwort`
    /// kuerzt benannt (QEMU-Kurzpfad ⇒ cc 13 auf der IOC-TD).
    fn liefer_kappe(&self, menge: usize) -> usize {
        let voll = menge.min(8);
        if self.kurzer_antwort != 0 && (self.kurzer_antwort as usize) < voll {
            self.kurzer_antwort as usize
        } else {
            voll
        }
    }

    /// Ein Ereignis auf einer Melde-TD — wortgleich der Ein-TRB-Fall von
    /// `xhci_xfer_report`: `chunk = min(TD-Laenge, geliefert)`, kurze
    /// Lieferung meldet cc 13, das Laengenfeld traegt den Rest.
    fn meldung_event(
        &mut self,
        slotid: u32,
        epid: u32,
        stele: u64,
        menge: usize,
        geliefert: usize,
    ) {
        let kurzer = geliefert < menge;
        let cc = if kurzer { CC_SHORT_PACKET } else { CC_SUCCESS };
        self.ereignis_schreiben(
            ER_TRANSFER,
            cc,
            slotid,
            epid,
            stele,
            (menge - geliefert) as u32,
        );
    }
}

/* ---------- Steuer- und Meldpfad — fire_ctl/xfer_report/stall_ep ---------- */

impl Kern {
    /// `xhci_fire_ctl_transfer` samt `xhci_try_complete_packet` fuer den
    /// Steuerendpunkt: Guards, Anfrage in die Geraeteschicht, Report-Loop
    /// ueber die Kette; STALL ⇒ `xhci_stall_ep` (Ring auf den Kettenkopf,
    /// Endpunkt auf HALTED). QEMU verbraucht Guard-Verstoesse wortlos ohne
    /// Ereignis — der Mock meldet sie benannt als cc 5 auf der Kopf-TRB,
    /// ohne den Endpunkt anzulegen (benannte Abweichung: fail-closed statt
    /// stiller Verlust).
    fn feuer_steuer(&mut self, slotid: u32, epid: u32, ep: &Ep, kette: &[Trb]) -> Abschluss {
        let Some(eins) = kette.first().copied() else {
            return Abschluss::Fertig;
        };
        let letzte = kette[kette.len() - 1];
        let gueltig = eins.typ() == TR_SETUP
            && letzte.typ() == TR_STATUS
            && eins.steuerung & TRB_TR_IDT != 0
            && (eins.status & TRB_LAENGE_MASKE) == 8;
        if !gueltig {
            self.ereignis_schreiben(ER_TRANSFER, CC_TRB_ERROR, slotid, epid, eins.stele, 0);
            return Abschluss::Fertig;
        }
        // `xhci_epid_to_usbep` gibt ohne Adresse keinen Endpunkt — QEMU
        // verbraucht die Kette still; der Mock spiegelt das.
        if !self.slot_adressiert {
            return Abschluss::Fertig;
        }
        // Das SETUP-Paket steht im TRB-Parameterwort (wie QEMUs
        // `packet.parameter`); Bit 7 des Request-Typs ist die Richtung.
        let kopf = eins.parameter;
        let (antwort, tatsaechlich) = self.steuer_antwort(kopf);
        if let Antwort::Daten(b) = &antwort {
            // `usb_desc_handle_control` kopiert den ganzen Descriptor in
            // den Puffer und meldet erst die angeforderte Laenge — der
            // Mock schreibt ebenso die volle Antwort und kuerzt nur die
            // Meldung. Ohne DATA-TRB ist nichts gespiegelt: nichts zu tun.
            if let Some(zwei) = kette.get(1).filter(|t| t.typ() == TR_DATA) {
                for (i, wert) in b.iter().enumerate() {
                    self.byte_schreiben(zwei.parameter + i as u64, *wert);
                }
            }
        }
        match antwort {
            Antwort::Stall => {
                self.xfer_melden(slotid, epid, kette, 0, CC_STALL);
                self.ep_haltsetzen(epid, ep, kette);
                Abschluss::Angehalten
            }
            _ => {
                self.xfer_melden(slotid, epid, kette, tatsaechlich, CC_SUCCESS);
                Abschluss::Fertig
            }
        }
    }

    /// `xhci_xfer_report`: Meldung ueber die Kette anhand der tatsaechlich
    /// uebertragenen Bytes — `links` startet dort, jede TRB verbraucht
    /// `chunk = min(TRB-Laenge, links)` (SETUP kuerzt auf 8 und verbraucht
    /// nichts, STATUS loescht Melde- und Kurzzeichen), gemeldet wird bei
    /// IOC, bei ISP mit Kurzzeichen oder bei Fehler mit leerem `links`;
    /// eine Fehlermeldung beendet den Lauf — je Transfer nie mehr als ein
    /// Ereignis.
    fn xfer_melden(&mut self, slotid: u32, epid: u32, kette: &[Trb], tatsaechlich: usize, cc: u32) {
        let mut links = tatsaechlich;
        let mut gemeldet = false;
        let mut kurzer = false;
        for trb in kette {
            let typ = trb.typ();
            let trb_menge = (trb.status & TRB_LAENGE_MASKE) as usize;
            let hap = match typ {
                TR_SETUP => trb_menge.min(8),
                TR_DATA | TR_NORMAL => {
                    let n = trb_menge.min(links);
                    if n < trb_menge && cc == CC_SUCCESS {
                        kurzer = true;
                    }
                    links -= n;
                    n
                }
                TR_STATUS => {
                    gemeldet = false;
                    kurzer = false;
                    0
                }
                _ => 0,
            };
            if !gemeldet
                && (trb.steuerung & TRB_TR_IOC != 0
                    || (kurzer && trb.steuerung & TRB_TR_ISP != 0)
                    || (cc != CC_SUCCESS && links == 0))
            {
                let melde_cc = if cc != CC_SUCCESS {
                    cc
                } else if kurzer {
                    CC_SHORT_PACKET
                } else {
                    CC_SUCCESS
                };
                self.ereignis_schreiben(
                    ER_TRANSFER,
                    melde_cc,
                    slotid,
                    epid,
                    trb.stele,
                    (trb_menge - hap) as u32,
                );
                gemeldet = true;
                if cc != CC_SUCCESS {
                    return;
                }
            }
            if typ == TR_SETUP {
                gemeldet = false;
                kurzer = false;
            }
        }
    }

    /// `xhci_stall_ep`: der Ring faellt auf den Kopf der fehlgeschlagenen
    /// Kette zurueck ( samt ihrem Zyklus), der Endpunkt steht auf HALTED —
    /// beides schreibt `xhci_set_ep_state` in den Ausgangskontext.
    fn ep_haltsetzen(&mut self, epid: u32, ep: &Ep, kette: &[Trb]) {
        let Some(eins) = kette.first() else {
            return;
        };
        let mut angehalten = *ep;
        angehalten.deq = eins.stele;
        angehalten.ccs = eins.ccs;
        angehalten.zustand = EP_ANGEHALTEN;
        self.zustand_schreiben(angehalten);
        self.eps.insert(epid, angehalten);
    }

    /// `xhci_fire_transfer` ⇒ `usb_hid_handle_data` am Unterbrechungs-IN:
    /// `hid_keyboard_poll` liefert je TD einen Bericht; hat das Geraet
    /// keinen Vorrat, wird geNAKt — das TD bleibt wie QEMUs `epctx->retry`
    /// geparkt. Der Treiber bewaffnet ausschliesslich einzelne NORMAL-TDs;
    /// andere Kettenformen ueberschreiten das Modell und melden cc 5
    /// (benannte Abweichung — QEMU baute daraus ein Paket ueber die ganze
    /// Kette).
    fn feuer_meldung(&mut self, slotid: u32, epid: u32, kette: &[Trb]) -> Abschluss {
        let Some(eins) = kette.first().copied() else {
            return Abschluss::Fertig;
        };
        if kette.len() != 1 || eins.typ() != TR_NORMAL {
            self.ereignis_schreiben(ER_TRANSFER, CC_TRB_ERROR, slotid, epid, eins.stele, 0);
            return Abschluss::Fertig;
        }
        let menge = (eins.status & TRB_LAENGE_MASKE) as usize;
        let Some(bericht) = self.berichte.pop_front() else {
            self.geparkt = Some(Geparkt {
                stele: eins.stele,
                puffer: eins.parameter,
                menge,
            });
            return Abschluss::Geparkt;
        };
        let liefer = self.liefer_kappe(menge);
        for (i, wert) in bericht.iter().take(liefer).enumerate() {
            self.byte_schreiben(eins.parameter + i as u64, *wert);
        }
        self.meldung_event(slotid, epid, eins.stele, menge, liefer);
        Abschluss::Fertig
    }
}

/* ---------- Geraeteschicht — dev-hid.c und hid.c ---------- */

// Request-Kodes aus usb.h und hid.h — die privaten Konstanten des Treibers,
// wortgleich gespiegelt (wie das Register-Raster).
const STD_SETZE_ADRESSE: u8 = 0x05;
const STD_LESE: u8 = 0x06;
const STD_SETZE_KONFIG: u8 = 0x09;
const BESCHAFFE_GERAET: u16 = 0x01;
const BESCHAFFE_KONFIG: u16 = 0x02;
const HID_LESE_BERICHT: u8 = 0x01;
const HID_LESE_MUESSIG: u8 = 0x02;
const HID_LESE_PROTOKOLL: u8 = 0x03;
const HID_SETZE_MUESSIG: u8 = 0x0a;
const HID_SETZE_PROTOKOLL: u8 = 0x0b;

impl Kern {
    /// Die Antwort des Geraets auf ein SETUP-Paket, wie
    /// `usb_hid_handle_control`: erst der Standardpfad
    /// (`usb_desc_handle_control`), dann der HID-Schalter; unverstandenes
    /// STALL — der Mock erfindet nie Inhalt. Nicht nachgebildet (benannt,
    /// der Treiber faehrt sie nicht): String-Descriptor, HID-Report-
    /// Descriptor (0x22), SET_REPORT, SET_INTERFACE, GET/SET_FEATURE und
    /// GET_STATUS — sie antworten mit STALL statt mit QEMUs Antwort.
    fn steuer_antwort(&mut self, kopf: u64) -> (Antwort, usize) {
        let bm = (kopf & 0xff) as u8;
        let anfrage = ((kopf >> 8) & 0xff) as u8;
        let wert = ((kopf >> 16) & 0xffff) as u16;
        let index = ((kopf >> 32) & 0xffff) as u16;
        let laenge = ((kopf >> 48) & 0xffff) as u16;
        match (bm >> 5) & 0x3 {
            0 => self.standard_anfrage(bm, anfrage, wert, index, laenge),
            1 => self.klasse_anfrage(bm, anfrage, wert, laenge),
            _ => (Antwort::Stall, 0), // Vendor-Anfragen: hid loest keine
        }
    }

    /// Standardpfad: Geraete- und Konfigurations-Descriptor lesen, Adresse
    /// und Konfiguration setzen. Der Report wird erst in `feuer_steuer`
    /// in den Puffer geschrieben; die gemeldete Laenge traegt hier schon
    /// die Kuerzung auf die angeforderte Laenge (`usb_desc` meldet
    /// `wLength`, der Kopfhueler passt).
    fn standard_anfrage(
        &self,
        bm: u8,
        anfrage: u8,
        wert: u16,
        index: u16,
        laenge: u16,
    ) -> (Antwort, usize) {
        match (bm, anfrage) {
            (0x80, STD_LESE) => match (wert >> 8, index) {
                (BESCHAFFE_GERAET, _) => {
                    let ende = laenge.min(GERATE_DESCRIPTOR.len() as u16) as usize;
                    let mut d = GERATE_DESCRIPTOR;
                    // QEMU-Realitaet: eine Hochgeschwindigkeits-Tastatur
                    // (`desc_device_keyboard2`, dev-hid.c 350) meldet am
                    // Steuerpunkt 64, nicht 8 Byte.
                    if self.schnell == SCHNELL_HIGH {
                        d[7] = 64;
                    }
                    (Antwort::Daten(d[..ende].to_vec()), ende)
                }
                (BESCHAFFE_KONFIG, 0) => {
                    let kette = self.konfig_kette();
                    let ende = laenge.min(kette.len() as u16) as usize;
                    (Antwort::Daten(kette), ende)
                }
                // andere Descriptor-Arten und Konfigurations-Indizes gibt
                // es am usb-kbd nicht — QEMUs `usb_desc` sagt ebenso ab.
                _ => (Antwort::Stall, 0),
            },
            (0x00, STD_SETZE_ADRESSE) => (Antwort::Erfolg, 0),
            (0x00, STD_SETZE_KONFIG) if wert <= 1 => (Antwort::Erfolg, 0),
            // Konfigurationswert ueber dem einzigen Descriptor: STALL.
            (0x00, STD_SETZE_KONFIG) => (Antwort::Stall, 0),
            _ => (Antwort::Stall, 0),
        }
    }

    /// HID-Schalter aus `usb_hid_handle_control`: Protokoll und Musse sind
    /// echter Zustand (`hid_reset` laesst das Geraet im Bericht-Protokoll —
    /// der Treiber muss erst Boot setzen), GET_REPORT folgt der
    /// `hid_keyboard_poll`-Regel (unter zwei Bytes: nichts, sonst der
    /// Vorratsbericht oder Nullen).
    fn klasse_anfrage(&mut self, bm: u8, anfrage: u8, wert: u16, laenge: u16) -> (Antwort, usize) {
        match (bm, anfrage) {
            (0x81, HID_LESE_BERICHT) => {
                let bericht = self.berichte.pop_front().unwrap_or([0; 8]);
                if laenge < 2 {
                    (Antwort::Erfolg, 0)
                } else {
                    let ende = laenge.min(8) as usize;
                    (Antwort::Daten(bericht[..ende].to_vec()), ende)
                }
            }
            (0x81, HID_LESE_MUESSIG) => (Antwort::Daten(vec![0]), 1),
            (0x81, HID_LESE_PROTOKOLL) => {
                // Nach dem Reset: Bericht-Protokoll (1); das Boot-Protokoll
                // des Treibers ist Wert 0.
                (Antwort::Daten(vec![u8::from(!self.protokoll_boot)]), 1)
            }
            (0x21, HID_SETZE_MUESSIG) => (Antwort::Erfolg, 0),
            (0x21, HID_SETZE_PROTOKOLL) => {
                if self.stall_set_protokoll {
                    return (Antwort::Stall, 0);
                }
                // `hs->protocol = value` — alles ausser 0 gilt als
                // Bericht-Protokoll.
                self.protokoll_boot = wert == 0;
                (Antwort::Erfolg, 0)
            }
            _ => (Antwort::Stall, 0),
        }
    }

    /// Die Konfigurationskette, wie das Geraet sie liefert
    /// (`desc_iface_kbd` aus dev-hid.c): 34 Byte. `kappe_gesamt` verfalscht
    /// `wTotalLength` (treibt die Descriptor-Kappe des Treibers),
    /// `fremde_schnittstelle` ueberschreibt die Klassen-Byte der
    /// Schnittstelle (kein Boot-Tastatur-Satz mehr).
    fn konfig_kette(&self) -> Vec<u8> {
        let mut kette = KONFIG_DESCRIPTOR.to_vec();
        // Hochgeschwindigkeits-Tastatur (`desc_iface_keyboard2`): der
        // Meldepunkt fahert mit bInterval 7 (2^(7-1)*125 us = 8 ms) statt
        // der Volltakt-10. Byte 33 ist das bInterval des Punkt-Descriptors.
        if self.schnell == SCHNELL_HIGH {
            kette[33] = 7;
        }
        if self.kappe_gesamt != 0 {
            kette[2] = self.kappe_gesamt as u8;
            kette[3] = (self.kappe_gesamt >> 8) as u8;
        }
        if self.fremde_schnittstelle {
            kette[9 + 5] = 0x00; // Schnittstellen-Descriptor: Klassen-Byte
        }
        kette
    }

    /// `hid_queue_event` ⇒ `usb_wakeup` ⇒ `xhci_kick_ep`: sitzt ein TD
    /// geparkt, wird der Bericht sogleich ueber denretry-Pfad geliefert;
    /// sonst wartet er im Vorrat auf die naechste Tuerklingel. QEMU
    /// zeitert das Unterbrechungs-IN ueber `mfindex` — der Mock liefert
    /// synchron (benannte Abweichung).
    fn bericht_senden(&mut self, bericht: [u8; 8]) {
        self.berichte.push_back(bericht);
        if self.geparkt.is_some() {
            self.endpunkt_kicken(1, 3);
        }
    }
}

/* ---------- Test-Seit der Geraet-naht ---------- */

impl Mock {
    /// Testseite: ein 8-Byte-Bericht ins Geraet tippen (wie `sendkey` am
    /// QEMU-Monitor).
    fn bericht(&self, bericht: [u8; BERICHT_B]) {
        self.kern.borrow_mut().bericht_senden(bericht);
    }

    /// Testseite: eine Taste mit gegebener Nutzungsnummer druecken — der
    /// Bericht, den QEMU fuer einen einzelnen Tastencode liefert.
    fn taste(&self, nutzung: u8) {
        self.bericht([0, 0, nutzung, 0, 0, 0, 0, 0]);
    }

    /// Testseite: alle Tasten loslassen — der Nullbericht, mit dem QEMU
    /// die Losung meldet.
    fn loslassen(&self) {
        self.bericht([0; BERICHT_B]);
    }

    /// Testseite: Geraet abziehen — Ports neu bewerten (`xhci_port_update`
    /// nach `usb_detach`), was CCS loescht und die Aenderung meldet.
    fn abziehen(&self) {
        let k = &mut *self.kern.borrow_mut();
        k.angesteckt = false;
        k.port_aktualisieren();
    }

    /// Testseite: den Takt des Geraets setzen (`port->uport->dev->speed`
    /// im Geraetemodell) und die Ports neu bewerten lassen.
    fn geschwindigkeit(&self, wert: u32) {
        let k = &mut *self.kern.borrow_mut();
        k.schnell = wert;
        k.port_aktualisieren();
    }
}
/* ---------- Mock-Betrieb — grüne Kette und benannte Absagen ---------- */

/// Der grüne Weg — durch Ross' eigenen xHCI-Treiber: `Steuerwerk::anschalten`
/// laeuft die volle Boot-Protokoll-Kette gegen den Mock (kein i8042, kein
/// Firmware-Pfad), der Tastendruck kommt ueber das geparkte Melde-TD und die
/// eigene Berichtentsluesselung des Treibers zurueck.
#[test]
fn ansprech_kette_und_tastendruck() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten am Mock");
    assert_eq!(werk.kennung().paketgroesse, 8);
    assert_eq!(werk.kennung().schnittstelle, 0);
    assert!(werk.bereit());
    // Ohne Bericht im Geraet bleibt das TD geparkt — Pollen endet leer.
    assert!(werk.abfrage_druck(10).expect("leeres Pollen").is_none());
    wachter.taste(4); // Usage 0x04 — der erste Buchstabe
    let taste = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("Tastendruck");
    assert_eq!(taste.benutzung, 4);
    assert!(taste.drueckt);
    wachter.loslassen();
    let taste = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("Loslassflanke");
    assert_eq!(taste.benutzung, 4);
    assert!(!taste.drueckt);
    assert!(werk.abfrage().expect("leer").is_none());
}

/// QEMU-Befund (M18-2): OVMFs XhciDxe lebt bis ExitBootServices und
/// schreibt sein eigenes ERDP in denselben Controller — genau einmal,
/// zwischen zwei Polls des Treibers. QEMU prueft bei jedem Ereignis die
/// ERDP-Grenzen gegen den Ring (`xhci_event`): ein veralteter Zeiger
/// toetet den Controller still, der naechste Anschlag geht verloren. Der
/// Treiber meldet den Verbraucher bei jedem Durchgang frisch — Vergiften,
/// Pollen (frischt), Tippen muss deshalb durchgehend liefern.
#[test]
fn anschlag_ueberlebt_fremden_erdp_schreib() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten am Mock");
    // Fremdwriter: ein Mitfahrer setzt ERDP just ausserhalb des Rings.
    {
        let k = &mut *wachter.kern.borrow_mut();
        k.erdp = k.er_start + TRB_GROESSE * u64::from(k.er_sz);
    }
    // Ein leerer Poll meldet den Verbraucher frisch — kein Fehler, kein Tod.
    assert!(werk
        .abfrage_druck(10)
        .expect("Pollen nach Fremdwrite")
        .is_none());
    wachter.taste(4);
    let taste = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("Tastendruck nach Fremdwrite");
    assert_eq!(taste.benutzung, 4);
    assert!(taste.drueckt);
    // Und nochmal — der Schutz ist kein Zufallstreffer eines einzelnen Zyklus.
    {
        let k = &mut *wachter.kern.borrow_mut();
        k.erdp = k.er_start + TRB_GROESSE * u64::from(k.er_sz);
    }
    assert!(werk.abfrage_druck(10).expect("zweiter Poll").is_none());
    wachter.taste(5);
    let taste = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("zweiter Tastendruck");
    assert_eq!(taste.benutzung, 5);
}

/// QEMU-Befund (M18-2, zweiter Teil): faellt die Vergiftung genau in das
/// Schreibfenster eines Ereignisses, verwirft `xhci_event` diesen Anschlag
/// und setzt HCE — ein W1C loescht die Anzeige nicht, nur der HCRST. Der
/// Treiber heilt im Poll-Betrieb durch kompletten Wiederaufbau: die
/// getippte Taste ist verloren, der Weg danach lebt.
#[test]
fn angeschlagener_hce_heilt_wieder_auf() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten am Mock");
    // Fremdwriter vergiftet ERDP, dann tippt jemand — der Anschlag stirbt.
    {
        let k = &mut *wachter.kern.borrow_mut();
        k.erdp = k.er_start + TRB_GROESSE * u64::from(k.er_sz);
    }
    wachter.taste(4);
    assert_eq!(
        wachter.kern.borrow().usbsts & (1 << 12),
        1 << 12,
        "vergessenes Ereignis musste HCE setzen"
    );
    // Der Poller heilt — kein Fehler, kein Tastendruck (der Anschlag ist
    // verloren, Vertrag: None).
    assert!(werk.abfrage_druck(10).expect("Heilung im Poll").is_none());
    // Heilung ist ein voller Aufbau: Kontext steht wieder, HCE ist fort.
    assert_eq!(
        wachter.kern.borrow().usbsts & (1 << 12),
        0,
        "HCE musste fort sein"
    );
    assert_eq!(werk.kennung().paketgroesse, 8);
    // Der naechste Anschlag kommt durch.
    wachter.taste(5);
    let taste = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("Tastendruck nach Heilung");
    assert_eq!(taste.benutzung, 5);
    assert!(taste.drueckt);
}

/// Die Heilung ist begrenzt: wer den Controller in jeder Runde vergiftet,
/// bekommt nach der Kappe ein benanntes Ende — kein endloses Neuaufbauen.
#[test]
fn wiederaufbau_kappe_endet_benannt() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten am Mock");
    for runde in 0..6 {
        {
            let k = &mut *wachter.kern.borrow_mut();
            k.erdp = k.er_start + TRB_GROESSE * u64::from(k.er_sz);
        }
        wachter.taste(4);
        let erg = werk.abfrage_druck(10);
        if runde == 5 {
            match erg {
                Err(Fehler::Controllerfehler(ort)) => assert_eq!(ort, "wiederaufbau-kappe"),
                other => panic!("Kappe musste benannten Fehler melden, kam: {other:?}"),
            }
            return;
        }
        assert!(erg.is_ok(), "Runde {runde} musste heilen koennen");
    }
    panic!("Kappe griff nie");
}

/// QEMU-Vorgabe erwiesen: `usb-kbd` haengt als High-Speed-Geraet (480
/// Mbit/s, `usb_version=2`) am Port und meldet am Steuerpunkt 64 Byte
/// (`desc_device_keyboard2`). Ross' Treiber muss diese Paketgroesse
/// akzeptieren (USB 2.0 §9.4.1: 8/16/32/64) und die Kette laeuft wie im
/// Vollschtakt — die HID-Berichte bleiben 8 Byte am Meldepunkt.
#[test]
fn hochgeschwindigkeits_tastatur_faehrt() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    anschaft.geschwindigkeit(SCHNELL_HIGH);
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten im Hochtakt");
    assert_eq!(werk.kennung().paketgroesse, 8);
    wachter.taste(4);
    let taste = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("Druckflanke im Hochtakt");
    assert_eq!(taste.benutzung, 4);
    assert!(taste.drueckt);
}

/// Super-Speed ist kein Boot-Protokoll (Link-Ausbildung noetig): die
/// Kette endet benannt, ohne dass jemand in einer Endlosschleife sitzt.
#[test]
fn supertakt_endet_benannt() {
    let mut anschaft = Mock::neu();
    anschaft.geschwindigkeit(SCHNELL_SUPER);
    match Steuerwerk::anschalten(&mut anschaft) {
        Err(Fehler::KeinGeraet) => {}
        Ok(_) => panic!("Super-Takt haette absagen muessen"),
        Err(f) => panic!("erwartet KeinGeraet, kam {f:?}"),
    }
}

/// Nach jedem Ereignis bewaffnet der Treiber das TD neu — der naechste
/// Bericht kommt ohne Zutun des Tests durch dieselbe Maschine.
#[test]
fn zweiter_bericht_laeuft_erneut_durch() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten");
    wachter.taste(5);
    assert_eq!(
        werk.abfrage_druck(50).expect("erster").map(|t| t.benutzung),
        Some(5)
    );
    wachter.taste(6);
    assert_eq!(
        werk.abfrage_druck(50)
            .expect("zweiter")
            .map(|t| t.benutzung),
        Some(6)
    );
}

/// Zwei Modifikatoren und ein Buchstabe in einem Bericht — die Flanken-
/// reihenfolge (erst Druck, dann Loslassen) traegt der Treiber selbst aus.
#[test]
fn modifikator_und_buchstabe() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten");
    wachter.bericht([0x02, 0, 4, 0, 0, 0, 0, 0]); // Shift + A
    let erster = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("erste Flanke");
    let zweiter = werk
        .abfrage_druck(50)
        .expect("abfrage")
        .expect("zweite Flanke");
    let basis = rossusb::hid::MODIFIER_USAGE_BASIS + 1; // linke Shift-Taste
    assert!(
        erster.benutzung == basis || zweiter.benutzung == basis,
        "Modifier-Flanke fehlt"
    );
    assert!(
        [erster, zweiter]
            .iter()
            .any(|t| t.benutzung == 4 && t.drueckt),
        "Buchstaben-Druckflanke fehlt"
    );
}

/// Mehrere Berichte im Vorrat nacheinander — jedes Melde-TD liefert genau
/// einen Bericht, der Ring laeuft ueber den Link-TRB um. Der Treiber
/// meldet je Bericht die Druck- und die folgende Loslassflanke — der Test
/// sucht je Usage die Druckflanke und verwirft den Rest.
#[test]
fn drei_berichte_hinter_einander() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten");
    wachter.taste(7);
    wachter.taste(8);
    wachter.taste(9);
    for nutzung in [7u8, 8, 9] {
        let mut gefunden = false;
        for _ in 0..8 {
            if let Some(taste) = werk.abfrage_druck(50).expect("abfrage") {
                if taste.benutzung == nutzung && taste.drueckt {
                    gefunden = true;
                    break;
                }
            }
        }
        assert!(gefunden, "Druckflanke {nutzung} fehlt");
    }
}
/* ---------- Benannte Absagen — jeder Fehlerpfad endet im Treiber ---------- */

/// CAP-Raster fremd: Anschalten endet sofort, bevor irgendetwas gerufen wird.
#[test]
fn raster_unbekannt_endet_sofort() {
    let mut anschaft = Mock::neu();
    anschaft.kern.borrow_mut().kaputt_raster = true;
    assert!(matches!(
        Steuerwerk::anschalten(&mut anschaft),
        Err(Fehler::RasterUnbekannt)
    ));
}

/// Kein Geraet am Port: der Scan endet benannt, es wird nichts erfunden.
#[test]
fn ohne_gerat_wird_die_kette_abgesagt() {
    let mut anschaft = Mock::leer();
    assert!(matches!(
        Steuerwerk::anschalten(&mut anschaft),
        Err(Fehler::KeinGeraet)
    ));
}

/// Taube Kommandos: ohne Ereignis faellt der Treiber aufs Wanduhr-Budget
/// zurueck — keine Endlosschleife.
#[test]
fn taube_kommandos_enden_mit_zeitueberschreitung() {
    let mut anschaft = Mock::neu();
    anschaft.kern.borrow_mut().taube_kommandos = true;
    assert!(matches!(
        Steuerwerk::anschalten(&mut anschaft),
        Err(Fehler::Zeitueberschreitung(_))
    ));
}

/// STALL auf SET_PROTOCOL: benannter Steuerpfad-Fehler mit CCODE 6.
#[test]
fn stall_auf_boot_protokoll_ist_benannt() {
    let mut anschaft = Mock::neu();
    anschaft.kern.borrow_mut().stall_set_protokoll = true;
    assert!(matches!(
        Steuerwerk::anschalten(&mut anschaft),
        Err(Fehler::Steueruebertragung("setze-protokoll", 6))
    ));
}

/// Defekte DCBAAP: QEMU meldet cc 5 auf der Adresse — der Treiber haelt
/// es als Kommando-Fehler fest.
#[test]
fn defekte_dcbaa_wird_cc5() {
    let mut anschaft = Mock::neu();
    anschaft.kern.borrow_mut().defekte_dcbaa = true;
    assert!(matches!(
        Steuerwerk::anschalten(&mut anschaft),
        Err(Fehler::Kommando("adresse", 5))
    ));
}

/// wTotalLength ueber der harten Descriptor-Kappe: Absage, bevor die
/// Ubertragung ueberhaupt laeuft (§17 — aus Laenge wird nichts erschlossen).
#[test]
fn kette_ueber_der_kappe_wird_abgesagt() {
    let mut anschaft = Mock::neu();
    anschaft.kern.borrow_mut().kappe_gesamt = 0x0300; // 768 > 512
    assert!(matches!(
        Steuerwerk::anschalten(&mut anschaft),
        Err(Fehler::Deskriptor("konfiguration-ueber-der-kappe"))
    ));
}

/// Wohlgeformter Descriptor ohne Boot-Tastatur-Satz: benannte Absage.
#[test]
fn fremde_schnittstelle_ist_keine_tastatur() {
    let mut anschaft = Mock::neu();
    anschaft.kern.borrow_mut().fremde_schnittstelle = true;
    assert!(matches!(
        Steuerwerk::anschalten(&mut anschaft),
        Err(Fehler::KeinTastaturInterface)
    ));
}

/// Gekuerzter Bericht auf dem Melde-TD (cc 13): ein Teilstueck wird nicht
/// interpretiert — der Treiber sagt benannt ab.
#[test]
fn kurzer_bericht_wird_nicht_interpretiert() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten");
    wachter.kern.borrow_mut().kurzer_antwort = 4;
    wachter.taste(4);
    assert!(matches!(
        werk.abfrage_druck(50),
        Err(Fehler::VerkuerzterBericht)
    ));
}

/// Abziehen: das Port-Ereignis endet in `GeraetWeg` — der USB-Pfad versucht
/// nichts nach, die Konsole faellt auf den i8042-Fallback zurueck.
#[test]
fn abziehen_meldet_geraet_weg() {
    let mut anschaft = Mock::neu();
    let wachter = anschaft.clone();
    let mut werk = Steuerwerk::anschalten(&mut anschaft).expect("Anschalten");
    wachter.abziehen();
    werk.abfrage().expect("Port-Ereignis");
    assert!(matches!(werk.abfrage(), Err(Fehler::GeraetWeg(..))));
    assert!(!werk.bereit());
}
