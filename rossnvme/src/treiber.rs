//! Der Treiberkern: Initialisierung, Ringe, synchroner Verkehr.
//!
//! Grundriss: der Treiber besitzt die Ringe (Schwanz-/Kopfzeiger und
//! Phasen-Erwartung) und redet mit der Aussenwelt ausschliesslich durch die
//! [`Geraet`]-Naht. Jedes Pollen ist schritt-begrenzt, jede Zahl aus dem
//! Controller wird vor Benutzung in einen Bereich gezwungen. Verkehr ist
//! strikt synchron (genau ein Kommando je Queue), damit die Zustandsmasche
//! klein und im Test erschopfbar bleibt.

use crate::kommando::{admin, nvm, Cqe, Sqe};
use crate::prp::{self, Plan};
use crate::regs::{self, cc, csts, Cap};
use crate::{Fehler, MAX_POLL_SCHRITTE};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Die Naht zur Aussenwelt. Im Kernel fuellen PCI/MMIO plus
/// Identitaetsspeicher sie; im Test antwortet ein Skript-Controller.
/// Alle Adressen sind physisch; die Naht darf Ubergriffe nur mit Panik
/// melden, der Treiber sendet ausschliesslich adressierte Seiten, die er
/// selbst geliehen hat.
pub trait Geraet {
    /// 32-Bit-Register lesen (Offset aus `regs`).
    fn reg_lesen(&mut self, off: u32) -> u32;
    /// 32-Bit-Register schreiben.
    fn reg_schreiben(&mut self, off: u32, wert: u32);
    /// Bytes aus dem Adressraum des Controllers lesen.
    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]);
    /// Bytes in den Adressraum des Controllers schreiben.
    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]);
    /// Gibt eine nullgefuellte, seitengross ausgerichtete physische Seite
    /// her. Ross gibt Seiten nicht zurueck — sie leben bis zum Treiberende.
    fn seite_allozieren(&mut self) -> Result<u64, Fehler>;
}

/// Groessenwuensche; der Wert wird gegen CAP.MQES und eine Seite gedeckelt.
#[derive(Debug, Clone, Copy)]
pub struct Konfig {
    pub verwaltungstiefe: usize,
}

impl Default for Konfig {
    fn default() -> Konfig {
        Konfig {
            verwaltungstiefe: 32,
        }
    }
}

/// Ergebnis der Controller-Visitenkarte (Identify CNS 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identifikation {
    pub vid: u16,
    pub sn: String,
    pub mn: String,
    pub nn: u32,
    /// MDTS als Maximalllaenge in Bytes; None = Controller nennt keine Grenze
    /// (dann gilt nur das PRP-Vermoegen).
    pub max_transfer_bytes: Option<u64>,
}

/// Ein verstandener Namespace (Identify CNS 0, Format geprueft).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Namespace {
    pub nsid: u32,
    pub nsze: u64,
    pub ncap: u64,
    /// Blockgroesse = 2^lbads, zulaessig nur 512 oder 4096.
    pub block_groesse: usize,
}

/// Ein Queue-Ring (SQ und CQ gleicher Tiefe — Ross waehlt das so).
#[derive(Debug, Clone, Copy)]
struct Ring {
    qid: u16,
    sq_adr: u64,
    cq_adr: u64,
    groesse: usize,
    tail: usize,
    head: usize,
    /// Phasen-Erwartung des CQ-Kopfes; beginnt true und kippt je Umlauf.
    phase: bool,
}

impl Ring {
    fn neu(qid: u16, sq_adr: u64, cq_adr: u64, groesse: usize) -> Ring {
        Ring {
            qid,
            sq_adr,
            cq_adr,
            groesse,
            tail: 0,
            head: 0,
            phase: true,
        }
    }
}

/// Sichtet Bytes: nur druckbares ASCII, rechtssuender Leerlauf ab.
fn ascii(quelle: &[u8]) -> String {
    let mut s = String::new();
    for &b in quelle {
        if (0x20..=0x7E).contains(&b) {
            s.push(b as char);
        }
    }
    while s.ends_with(' ') {
        s.pop();
    }
    s
}

/// Der Treiber. Ein Controller, ein Exemplar; kein geteilter Zustand.
pub struct Treiber<G: Geraet> {
    geraet: G,
    cap: Cap,
    /// Datenseitengroesse (2^(12+MPS)); Ross haelt MPS = MPSMIN = 0.
    seite: usize,
    ident: Identifikation,
    ns: Option<Namespace>,
    verwaltung: Ring,
    io: Option<Ring>,
    /// Geliehene Seiten: PRP-Liste und Identify-Puffer.
    prp_seite: u64,
    ident_seite: u64,
    /// Kreisender Kommando-Zaehler.
    cid: u16,
}

impl<G: Geraet> Treiber<G> {
    /// Bringt den Controller zum Reden: CAP lesen, Ruecksetzen, Veraltungs-
    /// queue anlegen, Start, Visitenkarte. Danach ist `identify` gesichert,
    /// IO-Queues und Namespaces sind weitere Schritte.
    pub fn initialisieren(geraet: G, konfig: Konfig) -> Result<Treiber<G>, Fehler> {
        let mut g = geraet;
        let cap = Cap::zerlegen(g.reg_lesen(regs::CAP_LO), g.reg_lesen(regs::CAP_HI));
        // Ursachen benennen, nicht pauschal ablehnen.
        if !cap.nvm_befehlssatz {
            return Err(Fehler::KeinNvmCss);
        }
        if cap.mps_min != 0 {
            return Err(Fehler::SeiteNichtVierKiB);
        }
        if !cap.plausibel() {
            return Err(Fehler::QueueZuGross);
        }
        let seite = 4096usize; // MPS = 0

        // Ruecksetzen: EN aus, RDY aus abwarten.
        g.reg_schreiben(regs::CC, 0);
        warte_csts(&mut g, |c| c & csts::RDY == 0, "Ruecksetzen")?;

        // Veraltungsqueue: Tiefe = Wunsch, gedeckelt durch MQES und eine Seite.
        let tiefe = queue_tiefe(konfig.verwaltungstiefe, cap.mqes)?;
        let sq_adr = g.seite_allozieren()?;
        let cq_adr = g.seite_allozieren()?;
        let verwaltung = Ring::neu(0, sq_adr, cq_adr, tiefe);
        g.reg_schreiben(regs::AQA, ((tiefe - 1) as u32) | ((tiefe - 1) as u32) << 16);
        schreibe64(&mut g, regs::ASQ_LO, sq_adr);
        schreibe64(&mut g, regs::ACQ_LO, cq_adr);

        // Start.
        g.reg_schreiben(
            regs::CC,
            cc::EIN
                | cc::CSS_NVM
                | (0u32 << cc::MPS_SHIFT)
                | (6u32 << cc::IOSQES_SHIFT)
                | (4u32 << cc::IOCQES_SHIFT),
        );
        warte_csts(&mut g, |c| c & csts::RDY != 0, "Einschalten")?;

        let prp_seite = g.seite_allozieren()?;
        let ident_seite = g.seite_allozieren()?;
        let mut treiber = Treiber {
            geraet: g,
            cap,
            seite,
            ident: Identifikation {
                vid: 0,
                sn: String::new(),
                mn: String::new(),
                nn: 0,
                max_transfer_bytes: None,
            },
            ns: None,
            verwaltung,
            io: None,
            prp_seite,
            ident_seite,
            cid: 0,
        };
        treiber.ident = treiber.visitenkarte()?;
        Ok(treiber)
    }

    pub fn identifikation(&self) -> &Identifikation {
        &self.ident
    }

    pub fn namespace(&self) -> Option<Namespace> {
        self.ns
    }

    pub fn seite(&self) -> usize {
        self.seite
    }

    /// Die Naht zurueckreichen (Tests lesen das Mock-Medium; Kernel dockt
    /// spaeter darueber an).
    pub fn geraet(&mut self) -> &mut G {
        &mut self.geraet
    }

    /// Identify CNS 2: aktive Namespace-IDs (Null markiert das Ende der Liste).
    pub fn namespaces(&mut self) -> Result<Vec<u32>, Fehler> {
        self.admin(Sqe {
            opc: admin::IDENTIFIZIERE,
            prp1: self.ident_seite,
            cdw10: 2,
            ..Sqe::default()
        })?;
        let daten = self.phys_lese(self.ident_seite, 4096);
        let mut out = Vec::new();
        for i in 0..1024 {
            let nsid = u32::from_le_bytes([
                daten[i * 4],
                daten[i * 4 + 1],
                daten[i * 4 + 2],
                daten[i * 4 + 3],
            ]);
            if nsid == 0 {
                break;
            }
            out.push(nsid);
        }
        if out.is_empty() {
            return Err(Fehler::KeinNamespace);
        }
        Ok(out)
    }

    /// Identify CNS 0 mit Format-Torwachen (kein Metadatsatz, kein
    /// Schutzmodus, 512/4096-B-Block). Das Ergebnis wird gecacht.
    pub fn namespace_pruefen(&mut self, nsid: u32) -> Result<Namespace, Fehler> {
        self.admin(Sqe {
            opc: admin::IDENTIFIZIERE,
            nsid,
            prp1: self.ident_seite,
            cdw10: 0,
            ..Sqe::default()
        })?;
        let d = self.phys_lese(self.ident_seite, 4096);
        // id-ns nach NVMe Base 2.x (Fig. in QEMU/Linux/EDK2 einig): NSZE 0:7,
        // NCAP 8:15, NLBAF 25, FLBAS 26, DPS 29; LBAF-Tabelle ab Byte 128
        // (4 B je Eintrag: Metadats 128/129, LBADS 130) — NICHT 176 (das war
        // die alte 1.0er Lage) und nicht 124 (dort sass zuerst ein Tipp).
        let nsze = u64::from_le_bytes(aus(&d, 0));
        let ncap = u64::from_le_bytes(aus(&d, 8));
        let nlbaf = d[25];
        let flbas = d[26] & 0x0F;
        let dps = d[29];
        if flbas > nlbaf || flbas > 15 {
            return Err(Fehler::IdentSchema);
        }
        let sockel = 128 + flbas as usize * 4;
        let (ms, lbads) = (
            u16::from_le_bytes([d[sockel], d[sockel + 1]]),
            d[sockel + 2],
        );
        if dps != 0 || ms != 0 || !matches!(lbads, 9 | 12) {
            return Err(Fehler::FormatAbgewiesen { lbads, ms, dps });
        }
        if nsze == 0 || ncap == 0 {
            return Err(Fehler::KapazitaetNull);
        }
        let block_groesse = 1usize.checked_shl(lbads as u32).ok_or(Fehler::Ueberlauf)?;
        let ns = Namespace {
            nsid,
            nsze,
            ncap,
            block_groesse,
        };
        self.ns = Some(ns);
        Ok(ns)
    }

    /// Erzeugt die IO-Queue-Paar 1 (Set Features + Create CQ + Create SQ).
    /// Ross faehrt mit genau einem Paar — Synchronverkehr braucht nicht mehr.
    pub fn io_erzeugen(&mut self, tiefe: usize) -> Result<(), Fehler> {
        self.io_erzeugen_auf(1, tiefe)
    }

    /// Wie `io_erzeugen`, aber auf einer frei waehlbaren Queue-ID. Noetig,
    /// wenn der UEFI-eigene NVMe-Treiber das Paar 1 bereits belegt und mit
    /// unvollendeten Kommandos hinterlassen hat: deren Spaetlings-Antworten
    /// wuerden in einem darueber wiedererzeugten Ring landen und die Bahn
    /// verstopfen. Ein Paar auf frischer ID hat keinen Altballast.
    pub fn io_erzeugen_auf(&mut self, qid: u16, tiefe: usize) -> Result<(), Fehler> {
        if qid == 0 {
            return Err(Fehler::QueueZuGross); // 0 ist die Veraltungsqueue.
        }
        let tiefe = queue_tiefe(tiefe, self.cap.mqes)?;
        // Angebotsrunde (NVMe 1.4 §5.21.1.7): FID in DW10 Bits 7:0, die
        // gewuenschten Zahlen stehen in DW11 (NCQR Bits 15:0, NSQR Bits
        // 31:16, 0-basiert). Antwort DW0: zugeteilt genauso verpackt.
        let antwort = self.admin(Sqe {
            opc: admin::SETZE_MERKMALE,
            cdw10: admin::FID_ANZAHL_QUEUES,
            cdw11: ((tiefe - 1) as u32) | (((tiefe - 1) as u32) << 16),
            ..Sqe::default()
        })?;
        // Zugeteilte CQ-Tiefe (DW0 Bits 15:0, 0-basiert) — mindestens eine
        // muss Ross behalten, sonst ist das Angebot wertlos.
        if antwort.dw0 & 0xFFFF == 0 {
            return Err(Fehler::QueueZuGross);
        }
        let tatsaechlich = usize::min(tiefe, usize::from(antwort.dw0 as u16) + 1);
        let sq_adr = self.geraet.seite_allozieren()?;
        let cq_adr = self.geraet.seite_allozieren()?;
        // Create CQ (NVMe 1.4 Fig. 130): DW10 = QID Bits 15:0 | QSIZE Bits
        // 27:16; DW11 = PC Bit 0 | IEN Bit 1 | IV Bits 31:16. Die Entry-
        // Groessen (CQES/SQES) stehen ausschliesslich in CC, nie in DW11.
        self.admin(Sqe {
            opc: admin::ERZEGNE_IO_CQ,
            prp1: cq_adr,
            cdw10: qid as u32 | (((tatsaechlich - 1) as u32) << 16),
            cdw11: 1, // PC gesetzt, Polled Mode (IEN=0, IV=0)
            ..Sqe::default()
        })?;
        // Create SQ (Fig. 135): DW10 wie beim CQ; DW11 = PC Bit 0 | QPRIO
        // Bits 2:1 | CQID Bits 31:16.
        self.admin(Sqe {
            opc: admin::ERZEGNE_IO_SQ,
            prp1: sq_adr,
            cdw10: qid as u32 | (((tatsaechlich - 1) as u32) << 16),
            cdw11: 1 | ((qid as u32) << 16), // PC, CQID = qid
            ..Sqe::default()
        })?;
        self.io = Some(Ring::neu(qid, sq_adr, cq_adr, tatsaechlich));
        Ok(())
    }

    /// Blocks lesen: laesst den Controller in `dst_phys` (physisch) schreiben.
    pub fn leseblocke(&mut self, lba: u64, anzahl: u64, dst_phys: u64) -> Result<(), Fehler> {
        self.datenbahn(nvm::LESE, lba, anzahl, dst_phys)
    }

    /// Blocks schreiben (Gegenstueck; die Read-only-Root benutzt ihn nicht,
    /// Update-Pfade spaeter).
    pub fn schreibeblocke(
        &mut self,
        lba: u64,
        anzahl: u64,
        quelle_phys: u64,
    ) -> Result<(), Fehler> {
        self.datenbahn(nvm::SCHREIBE, lba, anzahl, quelle_phys)
    }

    /// Spuelen: Controller-sichtbare Daten fester Boden (NVM-Opcodes laufen
    /// ueber die IO-Queue, nicht die Veraltungsqueue).
    pub fn spuele(&mut self) -> Result<(), Fehler> {
        let ns = self.ns.ok_or(Fehler::KeinNamespace)?;
        let io = self.io.as_mut().ok_or(Fehler::IoNichtInitialisiert)?;
        let mut sqe = Sqe {
            opc: nvm::SPUELE,
            nsid: ns.nsid,
            ..Sqe::default()
        };
        self.cid = self.cid.wrapping_add(1);
        sqe.cid = self.cid;
        abschicken(&mut self.geraet, &self.cap, io, &sqe, sqe.cid)?;
        Ok(())
    }

    /// TRIM (§7): Bereiche verwerfen. Maximal 256 Range-Eintraege pro Ruf
    /// (passen in eine Seite); jede Range gegen NSZE geprueft.
    pub fn bereiche_verwerfen(&mut self, ber: &[(u64, u32)]) -> Result<(), Fehler> {
        if ber.is_empty() || ber.len() > 256 {
            return Err(Fehler::TransferZuGross {
                blocks: ber.len() as u64,
                max: 256,
            });
        }
        let ns = self.ns.ok_or(Fehler::KeinNamespace)?;
        let io = self.io.as_mut().ok_or(Fehler::IoNichtInitialisiert)?;
        // Range-Deskriptor nach Spec/Linux nvme.h: 16 Bytes —
        // cattr (4) | nlb (4) | slba (8). CDW10: Anzahl-1.
        let mut packen = Vec::with_capacity(ber.len() * 16);
        for &(lba, anzahl) in ber {
            if anzahl == 0
                || lba
                    .checked_add(u64::from(anzahl))
                    .ok_or(Fehler::Ueberlauf)?
                    > ns.nsze
            {
                return Err(Fehler::LbaGrenze);
            }
            packen.extend_from_slice(&0u32.to_le_bytes()); // Context Attributes
            packen.extend_from_slice(&anzahl.to_le_bytes());
            packen.extend_from_slice(&lba.to_le_bytes());
        }
        self.geraet.phys_schreiben(self.ident_seite, &packen);
        let mut sqe = Sqe {
            opc: nvm::DATENSETZ_PFLEGE,
            nsid: ns.nsid,
            prp1: self.ident_seite,
            cdw10: (ber.len() - 1) as u32,
            cdw11: nvm::DSM_AD,
            ..Sqe::default()
        };
        self.cid = self.cid.wrapping_add(1);
        sqe.cid = self.cid;
        abschicken(&mut self.geraet, &self.cap, io, &sqe, sqe.cid)?;
        Ok(())
    }

    // ---- interne Bahn ----------------------------------------------------

    fn phys_lese(&mut self, adr: u64, lenge: usize) -> Vec<u8> {
        let mut v = vec![0u8; lenge];
        self.geraet.phys_lesen(adr, &mut v);
        v
    }

    fn admin(&mut self, mut sqe: Sqe) -> Result<Cqe, Fehler> {
        self.cid = self.cid.wrapping_add(1);
        sqe.cid = self.cid;
        abschicken(
            &mut self.geraet,
            &self.cap,
            &mut self.verwaltung,
            &sqe,
            sqe.cid,
        )
    }

    fn visitenkarte(&mut self) -> Result<Identifikation, Fehler> {
        self.admin(Sqe {
            opc: admin::IDENTIFIZIERE,
            prp1: self.ident_seite,
            cdw10: 1, // CNS 1: Controller
            ..Sqe::default()
        })?;
        let d = self.phys_lese(self.ident_seite, 4096);
        // Geforderte Eintragsgroessen: SQE muess 64 B, CQE 16 B sein — die
        // unteren Halbbytes der Felder.
        if d[512] & 0x0F != 6 || d[513] & 0x0F != 4 {
            return Err(Fehler::IdentSchema);
        }
        let mdts = d[77];
        let max_transfer_bytes = if mdts == 0 {
            None
        } else {
            // MDTS: (1 << (12 + MPSMIN + MDTS)) Bytes; MPSMIN = 0 (Ross).
            let s = 12u32 + u32::from(mdts);
            if s < 64 {
                Some(1u64 << s)
            } else {
                None
            }
        };
        Ok(Identifikation {
            vid: u16::from_le_bytes([d[0], d[1]]),
            // id-ctrl Fig. 251: SN Bytes 4..23, MN Bytes 24..63 (je 20/40 B).
            sn: ascii(&d[4..24]),
            mn: ascii(&d[24..64]),
            nn: u32::from_le_bytes([d[516], d[517], d[518], d[519]]),
            max_transfer_bytes,
        })
    }

    fn datenbahn(&mut self, opc: u8, lba: u64, anzahl: u64, ziel: u64) -> Result<(), Fehler> {
        let ns = self.ns.ok_or(Fehler::KeinNamespace)?;
        if anzahl == 0 {
            return Err(Fehler::TransferZuGross { blocks: 0, max: 0 });
        }
        let ende = lba.checked_add(anzahl).ok_or(Fehler::Ueberlauf)?;
        if ende > ns.nsze {
            return Err(Fehler::LbaGrenze);
        }
        let bytes = anzahl
            .checked_mul(ns.block_groesse as u64)
            .ok_or(Fehler::Ueberlauf)?;
        // Drei Deckel: MDTS, PRP-Vermoegen (Liste in einer Seite) und das
        // 12-Bit-NLB-Feld. Der kleinste gewinnt.
        let prp_max = prp::max_seiten(self.seite) as u64 * self.seite as u64;
        let mut max_bytes = prp_max.min(4096 * ns.block_groesse as u64);
        if let Some(m) = self.ident.max_transfer_bytes {
            max_bytes = max_bytes.min(m);
        }
        if bytes > max_bytes {
            return Err(Fehler::TransferZuGross {
                blocks: anzahl,
                max: max_bytes / ns.block_groesse as u64,
            });
        }
        let plan = prp::bauen(ziel, bytes as usize, self.seite).map_err(Fehler::Prp)?;
        let prp2 = self.einsetzen(&plan);
        let io = self.io.as_mut().ok_or(Fehler::IoNichtInitialisiert)?;
        let mut sqe = Sqe {
            opc,
            nsid: ns.nsid,
            prp1: plan.prp1,
            prp2,
            cdw10: lba as u32,
            cdw11: (lba >> 32) as u32,
            cdw12: (anzahl - 1) as u32, // NLB 0-basiert, 12 Bit (gedeckelt)
            ..Sqe::default()
        };
        self.cid = self.cid.wrapping_add(1);
        sqe.cid = self.cid;
        abschicken(&mut self.geraet, &self.cap, io, &sqe, sqe.cid)?;
        Ok(())
    }

    /// PRP2-Wert: Direktadresse, oder die PRP-Liste wird in die geliehene
    /// Liste-Seite geschrieben und PRP2 zeigt darauf.
    fn einsetzen(&mut self, plan: &Plan) -> u64 {
        if !plan.liste.is_empty() {
            let mut brocken = Vec::with_capacity(plan.liste.len() * 8);
            for a in &plan.liste {
                brocken.extend_from_slice(&a.to_le_bytes());
            }
            self.geraet.phys_schreiben(self.prp_seite, &brocken);
            self.prp_seite
        } else {
            plan.prp2.unwrap_or(0)
        }
    }
}

/// Schritt-begrenztes Warten auf ein CSTS-Bild.
fn warte_csts<G: Geraet>(
    g: &mut G,
    bedingung: impl Fn(u32) -> bool,
    wo: &'static str,
) -> Result<u32, Fehler> {
    let mut schritte = 0;
    loop {
        let c = g.reg_lesen(regs::CSTS);
        if c & csts::CFS != 0 {
            return Err(Fehler::ControllerVersagt);
        }
        if bedingung(c) {
            return Ok(c);
        }
        schritte += 1;
        if schritte > MAX_POLL_SCHRITTE {
            return Err(Fehler::Zeitueberschreitung(wo));
        }
    }
}

/// Tiefe: mindestens 2, hoechstens Wunsch, MQES+1 und 64 (eine Seite:
/// 64 · 64 B = 4 KiB).
fn queue_tiefe(wunsch: usize, mqes: u32) -> Result<usize, Fehler> {
    let ober = usize::min(mqes as usize + 1, 64);
    let t = usize::min(wunsch, ober);
    if t < 2 {
        return Err(Fehler::QueueZuGross);
    }
    Ok(t)
}

fn schreibe64<G: Geraet>(g: &mut G, off: u32, wert: u64) {
    g.reg_schreiben(off, wert as u32);
    g.reg_schreiben(off + 4, (wert >> 32) as u32);
}

fn aus(d: &[u8], off: usize) -> [u8; 8] {
    let mut a = [0u8; 8];
    a.copy_from_slice(&d[off..off + 8]);
    a
}

/// Ein Kommando durch die Bahn schicken und auf seine Antwort warten.
/// Synchron: vor dem Rueckkehr ist genau diese Antwort verbraucht.
fn abschicken<G: Geraet>(
    g: &mut G,
    cap: &Cap,
    r: &mut Ring,
    sqe: &Sqe,
    erwartete_cid: u16,
) -> Result<Cqe, Fehler> {
    let brocken = sqe.bauen();
    g.phys_schreiben(r.sq_adr + (r.tail as u64) * 64, &brocken);
    r.tail = (r.tail + 1) % r.groesse;
    g.reg_schreiben(cap.tueren_offset(r.qid, true), r.tail as u32);

    let mut schritte = 0;
    let mut fremde = 0usize;
    let antwort = loop {
        let c = g.reg_lesen(regs::CSTS);
        if c & csts::CFS != 0 {
            return Err(Fehler::ControllerVersagt);
        }
        let mut roh = [0u8; 16];
        g.phys_lesen(r.cq_adr + (r.head as u64) * 16, &mut roh);
        let e = Cqe::lesen(&roh);
        if e.phase() != r.phase {
            schritte += 1;
            if schritte > MAX_POLL_SCHRITTE {
                return Err(Fehler::Zeitueberschreitung("Antwort"));
            }
            continue;
        }
        if e.cid == erwartete_cid {
            break e;
        }
        // Bereiter Eintrag, aber nicht unserer: NVMe darf Antworten in
        // beliebiger Folge ablegen (Out-of-Order, Mehrfachantwort nach
        // Urlauber-Kommando). Wir verbrauchen die fremde Antwort — der Kopf
        // muss weiter, sonst verstopft eine einzige Antwort den ganzen Ring.
        // Kappende: hoechstens ein voller Umlauf fremder Antworten.
        fremde += 1;
        if fremde > r.groesse {
            return Err(Fehler::CidFremd(e.cid));
        }
        schritte = 0;
        r.head += 1;
        if r.head == r.groesse {
            r.head = 0;
            r.phase = !r.phase;
        }
        g.reg_schreiben(cap.tueren_offset(r.qid, false), r.head as u32);
    };
    // Kopf eine Stufe weiter, Phase am Umlauf-Ende kippen.
    r.head += 1;
    if r.head == r.groesse {
        r.head = 0;
        r.phase = !r.phase;
    }
    g.reg_schreiben(cap.tueren_offset(r.qid, false), r.head as u32);
    if !antwort.erfolg() {
        return Err(Fehler::Status {
            sct: antwort.sct(),
            sc: antwort.sc(),
            dnr: antwort.dnr(),
        });
    }
    Ok(antwort)
}
