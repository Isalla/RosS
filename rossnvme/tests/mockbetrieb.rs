//! Kompletter NVMe-Betrieb gegen einen Skript-Controller: Register, Ringe,
//! Phasen-Bits, PRP-Listen, Medium, Fehlerpfade. Der Mock ist eine
//! eigenstaendige Zweit-Implementierung des Protokolls — trifft sich der
//! Rust-Treiber mit ihm bis aufs Byte, ist das Format getroffen, nicht
//! selbstbehauptet.

use rossnvme::{Fehler, Geraet, Konfig, Treiber};

const RAHMEN: u64 = 0x0100_0000; // Physischer Anfang des Mock-Speichers
const RAHMEN_GROESSE: usize = 16 << 20;
const MITTEL_GROESSE: usize = 32 << 20; // 65536 Bausteine zu 512 B
const SEITE: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Variante {
    Gesund,
    /// CSTS.RDY geht nie an.
    KeinRdy,
    /// CFS brennt sofort nach dem Einschalten.
    Cfs,
    /// CAP.CSS ohne NVM-Bit.
    KeinNvmCss,
    /// DSTRD = 3 (Tuerschritt 32).
    Schritt3,
    /// Namespace im 16-KiB-Format (LBADS 14).
    Grosse16k,
    /// Namespace mit Metadaten (MS = 8).
    Metadaten,
    /// Namespace mit Schutzmodus (DPS = 1).
    Schutz,
    /// NSZE = 0.
    KapNull,
    /// SQES verlangt 32-Byte-Eintraege (IdentSchema schon beim Start).
    FalscheSqe,
    /// Set Features bewilligt nur 4 Eintraege (erzwingt Ringumlauf).
    KnappeQueues,
    /// Der Controller legt vor jeder IO-Antwort eine ueberzaehlige Antwort
    /// mit fremder CID ab (Duplikat-/ Spaetling-Muster, NVMe erlaubt
    /// Out-of-Order-Antworten).
    FremdeAntwort,
}

fn mittel_byte(i: usize) -> u8 {
    ((i as u64 * 7 + 13) % 251) as u8
}

/// Ein ausgepackter SQE — Felder, wie der Mock sie braucht.
struct Befehl {
    opc: u8,
    nsid: u32,
    prp1: u64,
    prp2: u64,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
}

struct Mock {
    variante: Variante,
    csts: u32,
    aqa: u32,
    asq: u64,
    acq: u64,
    /// Controller-adressierbarer Speicher (Seiten des Treibers wohnen hier).
    speicher: Vec<u8>,
    /// Das Fake-Medium.
    mittel: Vec<u8>,
    /// Seitenvergabe (Treiber) und Puffervergabe (Test) — zwei Bump-Zeiger.
    seite_naechste: u64,
    puffer_naechste: u64,
    /// Verbrauchte Schwaenze je Queue: (qid, verbraucht).
    sq_verbrauch: Vec<(u16, usize)>,
    /// CQ-Produzent je Queue: (qid, Zeiger, Phase).
    cq_pro: Vec<(u16, usize, bool)>,
    /// Angelegte IO-Queues: (qid, sq_adr, cq_adr, groesse).
    queues: Vec<(u16, u64, u64, usize)>,
}

impl Mock {
    fn neu(variante: Variante) -> Mock {
        Mock {
            variante,
            csts: 0,
            aqa: 0,
            asq: 0,
            acq: 0,
            speicher: vec![0u8; RAHMEN_GROESSE],
            mittel: (0..MITTEL_GROESSE).map(mittel_byte).collect(),
            seite_naechste: RAHMEN + 1024 * 1024,
            puffer_naechste: RAHMEN + 12 * 1024 * 1024,
            sq_verbrauch: Vec::new(),
            cq_pro: Vec::new(),
            queues: Vec::new(),
        }
    }

    fn dstrd(&self) -> u32 {
        if self.variante == Variante::Schritt3 {
            3
        } else {
            0
        }
    }

    fn cap_lo(&self) -> u32 {
        // MQES = 63, TO = 2 (1000 ms).
        63 | (2 << 24)
    }

    fn cap_hi(&self) -> u32 {
        // MPSMIN = 0, MPSMAX = 7 (Bits 23:20); CSS-Feld Bits 12:5, NVM = Bit 5.
        let mut hi = (1u32 << 5) | (7u32 << 20) | self.dstrd();
        if self.variante == Variante::KeinNvmCss {
            hi &= !(1 << 5);
        }
        hi
    }

    /// Testseite im Rahmen — fuer Lese-/Schreibziele.
    fn puffer(&mut self) -> u64 {
        let a = self.puffer_naechste;
        self.puffer_naechste += SEITE as u64;
        assert!(self.puffer_naechste < RAHMEN + RAHMEN_GROESSE as u64);
        a
    }

    fn mittel_lese(&self, ab: usize, lenge: usize) -> Vec<u8> {
        self.mittel[ab..ab + lenge].to_vec()
    }

    // ---- Fenster-Zugriff --------------------------------------------------

    fn fenster_off(&self, adr: u64) -> Option<usize> {
        let off = adr.checked_sub(RAHMEN)? as usize;
        (off < RAHMEN_GROESSE).then_some(off)
    }

    fn schreibe_fenster(&mut self, adr: u64, daten: &[u8]) -> bool {
        let Some(off) = self.fenster_off(adr) else {
            return false;
        };
        let Some(ziel) = self.speicher.get_mut(off..off + daten.len()) else {
            return false;
        };
        ziel.copy_from_slice(daten);
        true
    }

    fn lese_fenster(&self, adr: u64, lenge: usize) -> Option<Vec<u8>> {
        let off = self.fenster_off(adr)?;
        self.speicher.get(off..off + lenge).map(|s| s.to_vec())
    }

    // ---- Ringe -------------------------------------------------------------

    fn queue(&self, qid: u16) -> Option<(u64, u64, usize)> {
        if qid == 0 {
            let tiefe = usize::min(
                (self.aqa & 0xFFF) as usize,
                ((self.aqa >> 16) & 0xFFF) as usize,
            ) + 1;
            return Some((self.asq, self.acq, tiefe));
        }
        self.queues
            .iter()
            .find(|(q, ..)| *q == qid)
            .map(|(_, sq, cq, g)| (*sq, *cq, *g))
    }

    fn verbrauch(&self, qid: u16) -> usize {
        self.sq_verbrauch
            .iter()
            .find(|(q, _)| *q == qid)
            .map(|(_, v)| *v)
            .unwrap_or(0)
    }

    fn setz_verbrauch(&mut self, qid: u16, v: usize) {
        match self.sq_verbrauch.iter_mut().find(|(q, _)| *q == qid) {
            Some(e) => e.1 = v,
            None => self.sq_verbrauch.push((qid, v)),
        }
    }

    fn cq_zustand(&self, qid: u16) -> (usize, bool) {
        self.cq_pro
            .iter()
            .find(|(q, ..)| *q == qid)
            .map(|(_, p, ph)| (*p, *ph))
            .unwrap_or((0, true))
    }

    fn setz_cq(&mut self, qid: u16, p: usize, ph: bool) {
        match self.cq_pro.iter_mut().find(|(q, ..)| *q == qid) {
            Some(e) => {
                e.1 = p;
                e.2 = ph;
            }
            None => self.cq_pro.push((qid, p, ph)),
        }
    }

    fn behandle(&mut self, qid: u16, schwanz: u32) {
        let Some((sq_adr, _, groesse)) = self.queue(qid) else {
            return;
        };
        let schwanz = (schwanz as usize) % groesse;
        while self.verbrauch(qid) != schwanz {
            let idx = self.verbrauch(qid);
            let Some(roh) = self.lese_fenster(sq_adr + (idx as u64) * 64, 64) else {
                break;
            };
            let b = Befehl {
                opc: roh[0],
                nsid: u32::from_le_bytes([roh[4], roh[5], roh[6], roh[7]]),
                // DW6/7 = PRP1, DW8/9 = PRP2 (NVMe 1.4 Fig. 105; Bytes 16..24
                // sind der Metadata-Zeiger — vom Treiber immer null).
                prp1: u64::from_le_bytes(acht(&roh, 24)),
                prp2: u64::from_le_bytes(acht(&roh, 32)),
                cdw10: u32::from_le_bytes(vier(&roh, 40)),
                cdw11: u32::from_le_bytes(vier(&roh, 44)),
                cdw12: u32::from_le_bytes(vier(&roh, 48)),
            };
            let cid = u16::from_le_bytes([roh[2], roh[3]]);
            let (dw0, status) = if qid == 0 {
                self.veraltung(&b)
            } else {
                self.arbeitsqueue(&b)
            };
            self.setz_verbrauch(qid, (idx + 1) % groesse);
            let kopf = self.verbrauch(qid) as u16;
            // Fremde-Antwort-Variante: ueberzaehlige Antwort mit fremder CID
            // VOR der echten ablegen — ein Spaetling/Duplikat, das den Ring
            // nicht verstopfen darf (NVMe: Antworten duerfen out-of-order kommen).
            if self.variante == Variante::FremdeAntwort && qid != 0 {
                self.pflanze_cqe(qid, cid ^ 0x5555, kopf, 0, 0);
            }
            self.pflanze_cqe(qid, cid, kopf, dw0, status);
        }
    }

    fn pflanze_cqe(&mut self, qid: u16, cid: u16, sq_head: u16, dw0: u32, status: u16) {
        let Some((_, cq_adr, groesse)) = self.queue(qid) else {
            return;
        };
        let (p, ph) = self.cq_zustand(qid);
        let mut cqe = [0u8; 16];
        cqe[0..4].copy_from_slice(&dw0.to_le_bytes());
        cqe[8..10].copy_from_slice(&sq_head.to_le_bytes());
        cqe[10..12].copy_from_slice(&qid.to_le_bytes());
        cqe[12..14].copy_from_slice(&cid.to_le_bytes());
        // Status ohne Phase liegt eine Stufe ueber dem Phasen-Anhaenger
        // (DW3 Bit 16/31:17, wie echte Controller es schreiben).
        let st = (status << 1) | if ph { 1 } else { 0 };
        cqe[14..16].copy_from_slice(&st.to_le_bytes());
        self.schreibe_fenster(cq_adr + (p as u64) * 16, &cqe);
        let p_weiter = (p + 1) % groesse;
        self.setz_cq(qid, p_weiter, if p + 1 == groesse { !ph } else { ph });
    }

    // ---- Befehlsausfuehrung -------------------------------------------------

    /// Admin-Kommandos (Queue 0). Antwort: (DW0, Status ohne Phase).
    fn veraltung(&mut self, b: &Befehl) -> (u32, u16) {
        match b.opc {
            0x06 => {
                let daten = match b.cdw10 {
                    1 => self.controller_daten(),
                    0 => self.namespace_daten(b.nsid),
                    2 => {
                        let mut v = vec![0u8; 4096];
                        v[0..4].copy_from_slice(&1u32.to_le_bytes());
                        v
                    }
                    _ => return (0, dnr(0x02)),
                };
                if self.schreibe_fenster(b.prp1, &daten) {
                    (0, 0)
                } else {
                    (0, dnr(0x14))
                }
            }
            0x09 => {
                // Anzahl Queues.
                if b.cdw10 & 0xFF == 7 {
                    let bewilligt = if self.variante == Variante::KnappeQueues {
                        3u32
                    } else {
                        63
                    };
                    (bewilligt | (bewilligt << 16), 0)
                } else {
                    (0, dnr(0x02))
                }
            }
            0x05 => {
                // Create IO CQ — Spec: QID = CDW10 Bits 15:0, QSIZE Bits
                // 27:16 (0-basiert).
                let qid = (b.cdw10 & 0xFFFF) as u16;
                let groesse = ((b.cdw10 >> 16) as usize) + 1;
                if self.fenster_off(b.prp1).is_none() {
                    return (0, dnr(0x14));
                }
                self.setz_cq(qid, 0, true);
                match self.queues.iter_mut().find(|(q, ..)| *q == qid) {
                    Some(e) => {
                        e.2 = b.prp1;
                        e.3 = groesse;
                    }
                    None => self.queues.push((qid, 0, b.prp1, groesse)),
                }
                (0, 0)
            }
            0x01 => {
                // Create IO SQ — CQ muss schon stehen (CQID in CDW11 31:16;
                // QID/QSIZE in CDW10 wie beim CQ).
                let qid = (b.cdw10 & 0xFFFF) as u16;
                let groesse = ((b.cdw10 >> 16) as usize) + 1;
                let cqid = (b.cdw11 >> 16) as u16;
                let cq_da = self.queues.iter().any(|(q, ..)| *q == cqid && *q != 0);
                if !cq_da || self.fenster_off(b.prp1).is_none() {
                    return (0, dnr(0x02));
                }
                match self.queues.iter_mut().find(|(q, ..)| *q == qid) {
                    Some(e) => {
                        e.1 = b.prp1;
                        e.3 = groesse;
                    }
                    None => self.queues.push((qid, b.prp1, 0, groesse)),
                }
                self.setz_verbrauch(qid, 0);
                (0, 0)
            }
            0x00 | 0x04 => (0, 0), // Loeschen: gnuedig ignorieren
            _ => (0, dnr(0x01)),
        }
    }

    /// NVM-Kommandos (IO-Queue).
    fn arbeitsqueue(&mut self, b: &Befehl) -> (u32, u16) {
        match b.opc {
            0x00 => (0, 0), // Spuelen
            0x02 | 0x01 => {
                let (block, nsze) = self.format();
                let anzahl = u64::from((b.cdw12 & 0xFFF) + 1);
                let lba = u64::from(b.cdw10) | (u64::from(b.cdw11) << 32);
                let Some(ende) = lba.checked_add(anzahl) else {
                    return (0, dnr(0x02));
                };
                if ende > nsze {
                    // Media / LBA Out of Range (SCT 2, SC 0x80).
                    return (0, (1 << 14) | (2 << 8) | 0x80);
                }
                let laenge = anzahl as usize * block;
                let Some(seiten) = self.sammle_seiten(b.prp1, b.prp2, laenge) else {
                    return (0, dnr(0x14));
                };
                if b.opc == 0x02 {
                    // Lesend: Medium-Stueck in die Pufferseiten.
                    let quelle = self.mittel_lese(lba as usize * block, laenge);
                    self.verteilte(&seiten, &quelle, laenge)
                } else {
                    // Schreibend: Pufferseiten einsammeln, ins Medium.
                    let Some(stoff) = self.einsammeln(&seiten, laenge) else {
                        return (0, dnr(0x14));
                    };
                    let ab = lba as usize * block;
                    if ab + laenge <= MITTEL_GROESSE {
                        self.mittel[ab..ab + laenge].copy_from_slice(&stoff);
                    }
                    (0, 0)
                }
            }
            0x09 => {
                // Dataset Management: nur AD-Attribut (TRIM, §7).
                if b.cdw11 & (1 << 2) == 0 {
                    return (0, dnr(0x02));
                }
                let anzahl_ranges = usize::try_from(b.cdw10).unwrap() + 1;
                let Some(r) = self.lese_fenster(b.prp1, anzahl_ranges * 16) else {
                    return (0, dnr(0x14));
                };
                let (block, _) = self.format();
                for i in 0..anzahl_ranges {
                    let nlb = u32::from_le_bytes(vier(&r, i * 16 + 4)) as usize;
                    let lba = u64::from_le_bytes(acht(&r, i * 16 + 8));
                    let ab = lba as usize * block;
                    let bi = nlb * block;
                    if ab + bi <= MITTEL_GROESSE {
                        for z in self.mittel[ab..ab + bi].iter_mut() {
                            *z = 0;
                        }
                    }
                }
                (0, 0)
            }
            _ => (0, dnr(0x01)),
        }
    }

    /// Seitenanfangs-Adressen, die der Puffer ab prp1 ueber `laenge`
    /// beruehrt — PRP-Regel unabhaengig nachgebaut (Versatz erlaubt).
    fn sammle_seiten(&self, prp1: u64, prp2: u64, laenge: usize) -> Option<Vec<u64>> {
        let off = (prp1 % SEITE as u64) as usize;
        let n = (laenge + off).div_ceil(SEITE);
        let mut seiten = vec![prp1];
        if n >= 2 {
            if n == 2 {
                seiten.push(prp2);
            } else {
                let liste = self.lese_fenster(prp2, (n - 1) * 8)?;
                for i in 1..n {
                    seiten.push(u64::from_le_bytes(acht(&liste, (i - 1) * 8)));
                }
            }
        }
        Some(seiten)
    }

    /// Laenge Bytes aus dem Fenster lesen (Versatz der ersten Seite beachtet).
    fn einsammeln(&self, seiten: &[u64], laenge: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; laenge];
        let mut ges = 0usize;
        for s in seiten {
            let frei = SEITE - (*s % SEITE as u64) as usize;
            let n = (laenge - ges).min(frei);
            let st = self.lese_fenster(*s, n)?;
            out[ges..ges + n].copy_from_slice(&st);
            ges += n;
            if ges == laenge {
                break;
            }
        }
        (ges == laenge).then_some(out)
    }

    /// Laenge Bytes ins Fenster schreiben; Antwort (0,0) oder PRP-Fehler.
    fn verteilte(&mut self, seiten: &[u64], stoff: &[u8], laenge: usize) -> (u32, u16) {
        let mut ges = 0usize;
        for s in seiten {
            let frei = SEITE - (*s % SEITE as u64) as usize;
            let n = (laenge - ges).min(frei);
            if !self.schreibe_fenster(*s, &stoff[ges..ges + n]) {
                return (0, dnr(0x14));
            }
            ges += n;
            if ges == laenge {
                return (0, 0);
            }
        }
        (0, dnr(0x14))
    }

    fn format(&self) -> (usize, u64) {
        match self.variante {
            Variante::Grosse16k => (16384, 2048),
            _ => (512, 65536),
        }
    }

    fn controller_daten(&self) -> Vec<u8> {
        let mut d = vec![0u8; 4096];
        d[0..2].copy_from_slice(&0x1B36u16.to_le_bytes());
        // id-ctrl Fig. 251: SN Bytes 4..23, MN Bytes 24..63 — blankogefuetllt.
        fuelle(&mut d[4..24], b"ROSSMOCK");
        fuelle(&mut d[24..64], b"Ross Mock NVMe");
        d[77] = 5; // MDTS: 128 KiB
        d[512] = if self.variante == Variante::FalscheSqe {
            0x55 // verlangt 32-B-SQEs
        } else {
            0x66
        };
        d[513] = 0x44;
        d[516..520].copy_from_slice(&1u32.to_le_bytes());
        d
    }

    fn namespace_daten(&self, nsid: u32) -> Vec<u8> {
        let mut d = vec![0u8; 4096];
        if nsid != 1 {
            return d;
        }
        let (_, nsze) = self.format();
        let (nsze, ncap) = if self.variante == Variante::KapNull {
            (0, 0)
        } else {
            (nsze, nsze)
        };
        d[0..8].copy_from_slice(&nsze.to_le_bytes());
        d[8..16].copy_from_slice(&ncap.to_le_bytes());
        // id-ns NVMe Base 2.x: NLBAF 25, FLBAS 26, DPS 29; LBAF ab Byte 128
        // (Metadats 128/129, LBADS 130) — wie der Treiber es liest.
        d[25] = 0; // NLBAF: ein Format (0-basiert)
        d[26] = 0; // FLBAS: Format 0 gewaehlt
        d[29] = if self.variante == Variante::Schutz {
            1
        } else {
            0
        };
        d[128..130].copy_from_slice(
            &if self.variante == Variante::Metadaten {
                8u16
            } else {
                0u16
            }
            .to_le_bytes(),
        );
        d[130] = match self.variante {
            Variante::Grosse16k => 14,
            _ => 9,
        };
        d
    }
}

/// Text blankogefuetllt in ein Fenster schreiben (Mock-Datenfelder).
fn fuelle(fenster: &mut [u8], text: &[u8]) {
    let n = usize::min(text.len(), fenster.len());
    fenster[..n].copy_from_slice(&text[..n]);
    for b in &mut fenster[n..] {
        *b = b' ';
    }
}

fn acht(b: &[u8], off: usize) -> [u8; 8] {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[off..off + 8]);
    a
}

fn vier(b: &[u8], off: usize) -> [u8; 4] {
    let mut a = [0u8; 4];
    a.copy_from_slice(&b[off..off + 4]);
    a
}

/// DNR + generic status code.
fn dnr(sc: u16) -> u16 {
    (1 << 14) | sc
}

impl Geraet for Mock {
    fn reg_lesen(&mut self, off: u32) -> u32 {
        match off {
            0x00 => self.cap_lo(),
            0x04 => self.cap_hi(),
            0x08 => 0x0001_0400,
            0x1C => self.csts,
            _ => 0,
        }
    }

    fn reg_schreiben(&mut self, off: u32, wert: u32) {
        match off {
            0x14 => {
                if wert & 1 == 0 {
                    self.csts &= !1;
                } else {
                    match self.variante {
                        Variante::KeinRdy => {}
                        Variante::Cfs => self.csts |= 1 | 2,
                        _ => self.csts |= 1,
                    }
                }
            }
            0x24 => self.aqa = wert,
            0x28 => self.asq = (self.asq & !0xFFFF_FFFF) | u64::from(wert),
            0x2C => self.asq = (self.asq & 0xFFFF_FFFF) | u64::from(wert) << 32,
            0x30 => self.acq = (self.acq & !0xFFFF_FFFF) | u64::from(wert),
            0x34 => self.acq = (self.acq & 0xFFFF_FFFF) | u64::from(wert) << 32,
            o if o >= 0x1000 => {
                let stufe = (o - 0x1000) >> (2 + self.dstrd());
                let qid = (stufe >> 1) as u16;
                if stufe & 1 == 0 {
                    self.behandle(qid, wert);
                }
                // CQ-Kopf-Tuer braucht der Mock nicht — er ist immer fertig.
            }
            _ => {}
        }
    }

    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
        let Some(d) = self.lese_fenster(adr, ziel.len()) else {
            panic!("Treiber zeigt aus dem Rahmen: {adr:#x}");
        };
        ziel.copy_from_slice(&d);
    }

    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
        assert!(
            self.schreibe_fenster(adr, quelle),
            "Treiber schreibt aus dem Rahmen: {adr:#x}"
        );
    }

    fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
        let a = self.seite_naechste;
        if a + SEITE as u64 > RAHMEN + 10 * 1024 * 1024 {
            return Err(Fehler::SeiteVoll);
        }
        self.seite_naechste += SEITE as u64;
        Ok(a)
    }
}

type T = Treiber<Mock>;

fn treiber(variante: Variante) -> Result<T, Fehler> {
    Treiber::initialisieren(Mock::neu(variante), Konfig::default())
}

fn gesund() -> T {
    treiber(Variante::Gesund).expect("gesunder Start")
}

/// Betriebsbereit: Namespace geprueft — der Treiber laesst IO nur nach dem
/// Format-Tueroeffner zu.
fn bereit() -> T {
    let mut t = gesund();
    t.namespace_pruefen(1).expect("Namespace 1 steht");
    t
}

#[test]
fn besuch_bei_gesunder_scheibe() {
    let t = gesund();
    let i = t.identifikation();
    assert_eq!(i.vid, 0x1B36);
    assert_eq!(i.sn, "ROSSMOCK");
    assert_eq!(i.mn, "Ross Mock NVMe");
    assert_eq!(i.nn, 1);
    assert_eq!(i.max_transfer_bytes, Some(1 << 17)); // MDTS 5 -> 128 KiB
    let mut t = t;
    assert_eq!(t.namespaces().unwrap(), vec![1]);
    let ns = t.namespace_pruefen(1).unwrap();
    assert_eq!((ns.nsze, ns.block_groesse), (65536, 512));
}

#[test]
fn lesen_groesst_treu() {
    let mut t = bereit();
    t.io_erzeugen(16).unwrap();
    let ziel = t.geraet().puffer();
    t.leseblocke(0, 8, ziel).unwrap();
    let echt: Vec<u8> = (0..4096).map(mittel_byte).collect();
    assert_eq!(t.geraet().lese_fenster(ziel, 4096).unwrap(), echt);
}

#[test]
fn lesen_ueber_seitengrenze_mit_prp2_direkt() {
    let mut t = bereit();
    t.io_erzeugen(16).unwrap();
    // Ziel mit Versatz 3000: 10 Bausteine = 5120 B beruehren zwei Seiten —
    // PRP2 traegt die zweite Adresse direkt.
    let basis = t.geraet().puffer();
    let ziel = basis + 3000;
    t.leseblocke(7, 10, ziel).unwrap();
    let echt: Vec<u8> = (3584..3584 + 5120).map(mittel_byte).collect();
    assert_eq!(t.geraet().lese_fenster(ziel, 5120).unwrap(), echt);
}

#[test]
fn grosse_fahndung_ueber_prp_liste() {
    let mut t = bereit();
    t.io_erzeugen(16).unwrap();
    // 64 KiB bei Seitenversatz 1024 = 17 Seiten: die PRP-Liste muss her.
    let basis = t.geraet().puffer();
    t.leseblocke(64, 128, basis + 1024).unwrap();
    let echt: Vec<u8> = (32768..32768 + 65536).map(mittel_byte).collect();
    assert_eq!(t.geraet().lese_fenster(basis + 1024, 65536).unwrap(), echt);
}

#[test]
fn schreiben_und_wiederlesen() {
    let mut t = bereit();
    t.io_erzeugen(8).unwrap();
    let quelle = t.geraet().puffer();
    let muster: Vec<u8> = (0..2048).map(|i| (i % 233) as u8).collect();
    t.geraet().phys_schreiben(quelle, &muster);
    t.schreibeblocke(100, 4, quelle).unwrap();
    t.spuele().unwrap();
    let ziel = t.geraet().puffer();
    t.leseblocke(100, 4, ziel).unwrap();
    assert_eq!(t.geraet().lese_fenster(ziel, 2048).unwrap(), muster);
}

#[test]
fn fremde_spaetlingsantwort_verstopft_den_ring_nicht() {
    // Der Controller legt vor jeder echten IO-Antwort eine ueberzaehlige
    // Antwort mit fremder CID ab (Duplikat / Spaetling — NVMe darf Antworten
    // out-of-order legen). Der Treiber muss die fremde verbrauchen, seinen
    // eigenen Kopf finden und Erfolg melden — ein einzelner Spaetling darf
    // nicht alle spaeteren Kommandos blockieren.
    let mut t = treiber(Variante::FremdeAntwort).expect("baut");
    t.namespace_pruefen(1).expect("Namespace 1 steht");
    t.io_erzeugen(8).unwrap();
    let quelle = t.geraet().puffer();
    let muster: Vec<u8> = (0..2048).map(|i| (i * 3 % 251) as u8).collect();
    t.geraet().phys_schreiben(quelle, &muster);
    t.schreibeblocke(50, 4, quelle)
        .expect("Schreiben trotzt Spaetlingen");
    let ziel = t.geraet().puffer();
    t.leseblocke(50, 4, ziel).expect("Lesen trotzt Spaetlingen");
    assert_eq!(t.geraet().lese_fenster(ziel, 2048).unwrap(), muster);
    // Nach dem Spaetling-Raumen laeuft die Bahn weiter (kein verstopfter Ring).
    let ziel2 = t.geraet().puffer();
    t.leseblocke(0, 4, ziel2)
        .expect("zweiter Lesekommand laeuft");
    let echt: Vec<u8> = (0..2048).map(mittel_byte).collect();
    assert_eq!(t.geraet().lese_fenster(ziel2, 2048).unwrap(), echt);
}

#[test]
fn trim_legirt_null() {
    let mut t = bereit();
    t.io_erzeugen(8).unwrap();
    t.bereiche_verwerfen(&[(100, 8)]).unwrap();
    let ziel = t.geraet().puffer();
    t.leseblocke(100, 8, ziel).unwrap();
    assert_eq!(
        t.geraet().lese_fenster(ziel, 4096).unwrap(),
        vec![0u8; 4096]
    );
}

#[test]
fn grenzen_sind_benannt() {
    let mut t = gesund();
    t.namespace_pruefen(1).unwrap();
    t.io_erzeugen(8).unwrap();
    let ziel = t.geraet().puffer();
    // LBA ueber NSZE.
    assert_eq!(t.leseblocke(65535, 4, ziel), Err(Fehler::LbaGrenze));
    // MDTS: 128 KiB = 256 Bausteine; einer drueber ist zu viel.
    assert_eq!(
        t.leseblocke(0, 257, ziel),
        Err(Fehler::TransferZuGross {
            blocks: 257,
            max: 256
        })
    );
    // Null Bausteine.
    assert!(matches!(
        t.leseblocke(0, 0, ziel),
        Err(Fehler::TransferZuGross { .. })
    ));
    // Krumm ausgerichtetes Ziel: der PRP-Bau lehnt vor dem Kommando ab.
    assert!(matches!(t.leseblocke(0, 1, ziel + 2), Err(Fehler::Prp(_))));
    // TRIM ueber die Kapazitaet.
    assert_eq!(t.bereiche_verwerfen(&[(65535, 2)]), Err(Fehler::LbaGrenze));
}

#[test]
fn formate_werden_abgewiesen() {
    for (variante, erwartet) in [
        (
            Variante::Grosse16k,
            Fehler::FormatAbgewiesen {
                lbads: 14,
                ms: 0,
                dps: 0,
            },
        ),
        (
            Variante::Metadaten,
            Fehler::FormatAbgewiesen {
                lbads: 9,
                ms: 8,
                dps: 0,
            },
        ),
        (
            Variante::Schutz,
            Fehler::FormatAbgewiesen {
                lbads: 9,
                ms: 0,
                dps: 1,
            },
        ),
        (Variante::KapNull, Fehler::KapazitaetNull),
    ] {
        let mut t = treiber(variante).expect("Start gelingt noch");
        assert_eq!(t.namespace_pruefen(1), Err(erwartet), "{variante:?}");
    }
}

#[test]
fn muellige_und_tote_controller_enden_benannt() {
    assert_eq!(
        treiber(Variante::KeinRdy).err(),
        Some(Fehler::Zeitueberschreitung("Einschalten"))
    );
    assert_eq!(
        treiber(Variante::Cfs).err(),
        Some(Fehler::ControllerVersagt)
    );
    assert_eq!(
        treiber(Variante::KeinNvmCss).err(),
        Some(Fehler::KeinNvmCss)
    );
    // SQES verlangt 32-B-Eintraege: schon die Visitenkarte ist muellig.
    assert_eq!(
        treiber(Variante::FalscheSqe).err(),
        Some(Fehler::IdentSchema)
    );
}

#[test]
fn tuerschritt_3_aendert_nichts_am_erfolg() {
    let mut t = treiber(Variante::Schritt3).expect("Schritt 3 bootet");
    t.namespace_pruefen(1).unwrap();
    t.io_erzeugen(16).unwrap();
    let ziel = t.geraet().puffer();
    t.leseblocke(2048, 8, ziel).unwrap();
    let echt: Vec<u8> = (2048 * 512..2048 * 512 + 4096).map(mittel_byte).collect();
    assert_eq!(t.geraet().lese_fenster(ziel, 4096).unwrap(), echt);
}

#[test]
fn knappe_queues_drehen_die_ringe() {
    // Der Controller bewilligt nur 4 Eintraege — sechs Reads erzwingen
    // mehrere Umlaeufe von SQ- und CQ-Ring (Phasenwechsel inklusive).
    let mut t = treiber(Variante::KnappeQueues).unwrap();
    t.namespace_pruefen(1).unwrap();
    t.io_erzeugen(32).unwrap();
    for lba in 0..6u64 {
        let ziel = t.geraet().puffer();
        t.leseblocke(lba * 8, 8, ziel).unwrap();
        let echt: Vec<u8> = ((lba as usize * 4096)..(lba as usize * 4096 + 4096))
            .map(mittel_byte)
            .collect();
        assert_eq!(
            t.geraet().lese_fenster(ziel, 4096).unwrap(),
            echt,
            "lba {lba}"
        );
    }
}

#[test]
fn ohne_io_queue_geht_nichts() {
    let mut t = gesund();
    t.namespace_pruefen(1).unwrap(); // Namespace geht auch vor IO
    let ziel = t.geraet().puffer();
    assert_eq!(t.leseblocke(0, 1, ziel), Err(Fehler::IoNichtInitialisiert));
    assert_eq!(t.spuele(), Err(Fehler::IoNichtInitialisiert));
    assert_eq!(
        t.bereiche_verwerfen(&[(0, 1)]),
        Err(Fehler::IoNichtInitialisiert)
    );
}
