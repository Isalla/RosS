//! Vollständiger AHCI-Betrieb gegen einen QEMU-getreuen Mock-Controller:
//! Register-Raster, Port-Suche über PxSIG, FIS- und PRDT-Formate,
//! IDENTIFY-Bild, DMA in beide Richtungen, Fehlerpfade. Der Mock ist
//! eine eigenständige Zweit-Implementierung von QEMUs `hw/ide/ahci.c`
//! (10.0.13) — trifft sich der Rust-Treiber mit ihm bis aufs Byte, ist
//! das Protokoll getroffen, nicht selbstbehauptet.
//!
//! Überall dort, wo QEMU Eigenheiten hat, die ein Handbuch verschweigt,
//! folgt der Mock ausdrücklich QEMU (je mit Fundstelle):
//!
//! * PxSIG nach Reset 0xFFFFFFFF; erst das init-D2H (nach FRE-Start)
//!   setzt sie auf die ATA-Signatur — ein leerer Port bekommt 0
//!   (`ahci_init_d2h`: Signatur aus `hcyl/lcyl/sector/nsector`, bei
//!   IDEState-Null nach `idebus_reset` eben Null).
//! * PxSSTS antwortet dynamisch (Gerät: DET|SPD|IPM = 3; leer: 0) —
//!   `ahci_port_read`, Fall `SCR_STAT`; der Treiber darf ihr nicht
//!   trauen, aber der Mock muss sie glaubwürdig liefern.
//! * Abschluss: `ahci_clear_cmd_issue` löscht PxCI nur bei sauberem
//!   Status — bei ERR bleibt PxCI stehen und TFES (fatal) brennt;
//!   der Treiber muss über PxIS aussteigen, nicht nur auf PxCI warten.
//! * PxCMD: Read-only-Felder bleiben beim Schreiben erhalten, ICC wird
//!   erzwungen null; LIST_ON/FIS_ON setzt nur das Engine-Mapping.

use rossahci::{Fehler, Geraet, Steuerwerk};

const RAHMEN: u64 = 0x4000_0000; // Physischer Anfang des Mock-Speichers
const RAHMEN_GROESSE: usize = 8 << 20;
const SEKTOREN: usize = 65_536; // 32 MiB Medium
const SEKTOR: usize = 512;
const SEITE: usize = 4096;
const PORT_ANZAHL: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Variante {
    /// Port 0 leer, Port 1 eine Platte — der Normalfall.
    Gesund,
    /// Port 0 ein CD-Laufwerk (Signatur 0xEB14_0101) vor der Platte auf
    /// Port 1: die Suche bindet die Platte — die CD lenkt nicht ab.
    FremdeScheibe,
    /// Nur ein CD-Laufwerk auf Port 0, sonst leer: ohne Platte meldet
    /// die Suche die fremde Signatur fail-closed.
    NurCd,
    /// Sechs leere Ports.
    Leer,
    /// CAP ohne AHCI-only-Bit — ICH9 im Legacy-IDE-Modus.
    NurIde,
    /// Die Steuerung setzt das Reset-Bit nicht zurück.
    ResetKlemmt,
    /// IDENTIFY liefert das LBA48-Feld (Wort 100..103) null.
    OhneLba48,
    /// Sektor 7 auf der Platte ist defekt: die Steuerung antwortet mit
    /// ERR (PxCI bleibt nach QEMUs Vorbild stehen, TFES brennt).
    Defekt(usize),
    /// Bewaffnete Befehle werden nie abgeholt — reines Budget-Prüfmittel.
    KeinAbschluss,
}

fn platten_byte(adr: usize) -> u8 {
    ((adr as u64 * 7 + 13) % 251) as u8
}

/* ---------- PxCMD-Bits (dieselben Zahlen wie im Crate) ---------- */
const SUPER_ST: u32 = 1 << 0;
const SUPER_FRE: u32 = 1 << 4;
const SUPER_FIS_ON: u32 = 1 << 14;
const SUPER_LIST_ON: u32 = 1 << 15;
const SUPER_RO_MASK: u32 = 0x007d_ffe0;
const SUPER_ICC_MASK: u32 = 0xf << 28;

#[derive(Clone, Copy)]
struct Laufwerk {
    /// ATA-Register wie in QEMUs IDEState (nur die sichtbaren Felder).
    status: u8,
    error: u8,
    hcyl: u8,
    lcyl: u8,
    sector: u8,
    nsector: u8,
}

impl Laufwerk {
    /// Platte: Status READY|SEEK nach Reset; Signaturfelder 0/0/1/1
    /// ergeben beim init-D2H die SATA-Signatur 0x0000_0101.
    fn platte() -> Self {
        Laufwerk {
            status: 0x50,
            error: 0,
            hcyl: 0,
            lcyl: 0,
            sector: 1,
            nsector: 1,
        }
    }
    /// ATAPI/CD: Signatur 0xEB14_0101 (QEMUs `idebus_reset` setzt bei
    /// CD-Geräten hcyl 0xEB, lcyl 0x14, sector/ndrv nach Handbuch).
    fn cd() -> Self {
        Laufwerk {
            status: 0x50,
            error: 0,
            hcyl: 0xeb,
            lcyl: 0x14,
            sector: 1,
            nsector: 1,
        }
    }
    fn signatur(&self) -> u32 {
        ((self.hcyl as u32) << 24)
            | ((self.lcyl as u32) << 16)
            | ((self.sector as u32) << 8)
            | self.nsector as u32
    }
}

struct Port {
    lst_addr: u64,
    fis_addr: u64,
    irq_stat: u32,
    irq_mask: u32,
    cmd: u32,
    tfdata: u32,
    sig: u32,
    scr_ctl: u32,
    cmd_issue: u32,
    /// ATA-Zustand des angeschlossenen Laufwerks (None = leer).
    laufwerk: Option<Laufwerk>,
    /// Nach QEMUs `init_d2h_sent`: das erste D2H ging nur einmal.
    anfangs_d2h_sent: bool,
}

struct Mock {
    variante: Variante,
    ghc: u32,
    is_zusammen: u32,
    ports: Vec<Port>,
    ram: Vec<u8>,
    medium: Vec<u8>,
    /// IDENTIFY-Bild (512 B) nach QEMUs `cmd_identify`.
    erkennen: Vec<u8>,
    seite_naechste: u64,
    uhr: u64,
    tick: u64,
}

impl Mock {
    fn neu(variante: Variante) -> Self {
        // KeinAbschluss braucht eine schnell laufende Uhr, damit das
        // 10-Sekunden-Budget nicht 10 000 Zugriffe verlangt.
        let tick = if matches!(variante, Variante::KeinAbschluss) {
            100
        } else {
            1
        };
        // IDENTIFY-Bild: Modell in Wort 27..46, Seriennummer in Wort
        // 10..19, LBA48-Kapazität in Wort 100..103 — little-endian wie
        // QEMU (`padstr`, `put_le16(p+100..103, nb_sectors >> 0/16/32/48)`).
        let mut erkennen = vec![0u8; 512];
        fuellen(&mut erkennen, 20, b"ROSSMOCKSN", 20); // Wort 10..
        fuellen(&mut erkennen, 54, b"Ross Mock SATA Disk 32MiB", 40); // Wort 27..
                                                                      // Echte Geraete (QEMU `padstr` + `put_le16`) legen die ASCII-Namen
                                                                      // wortweise little-endian ab — der Mock tut dasselbe, damit der
                                                                      // Treiber den Byte-Tausch an der echten Quelle ueben muss.
        for paar in erkennen[54..94].as_chunks_mut::<2>().0 {
            paar.swap(0, 1);
        }
        let kap = SEKTOREN as u64;
        for w in 0..4u32 {
            let wert = (kap >> (16 * w)) as u16;
            erkennen[200 + (w as usize) * 2..202 + (w as usize) * 2]
                .copy_from_slice(&wert.to_le_bytes());
        }
        if matches!(variante, Variante::OhneLba48) {
            erkennen[200..208].fill(0);
        }
        let ports = (0..PORT_ANZAHL)
            .map(|i| Port {
                lst_addr: 0,
                fis_addr: 0,
                irq_stat: 0,
                irq_mask: 0,
                cmd: 0,
                tfdata: 0x7f,
                sig: 0xffff_ffff,
                scr_ctl: 0,
                cmd_issue: 0,
                laufwerk: laufwerk_fuer(variante, i),
                anfangs_d2h_sent: false,
            })
            .collect();
        let mut m = Mock {
            variante,
            ghc: 0x8000_0000, // QEMU-Reset: HOST_CTL_AHCI_EN steht
            is_zusammen: 0,
            ports,
            ram: vec![0u8; RAHMEN_GROESSE],
            medium: (0..SEKTOREN * SEKTOR).map(platten_byte).collect(),
            erkennen,
            seite_naechste: RAHMEN,
            uhr: 0,
            tick,
        };
        m.sysbus_reset();
        m
    }

    /* ---------- Reset (QEMU ahci_sysbus_reset / ahci_reset_port) ---------- */

    fn sysbus_reset(&mut self) {
        for p in 0..PORT_ANZAHL {
            self.port_reset(p);
        }
    }

    fn port_reset(&mut self, p: usize) {
        let port = &mut self.ports[p];
        port.tfdata = 0x7f;
        port.sig = 0xffff_ffff;
        port.cmd_issue = 0;
        port.anfangs_d2h_sent = false;
        if let Some(l) = port.laufwerk.as_mut() {
            // QEMU ide_bus_reset: status 0x50 (leeres if: 0x7F), error 0.
            l.status = 0x50;
            l.error = 0;
        }
    }

    /* ---------- Rahmen-Zugriffe ---------- */

    fn ram_start(&self, adr: u64, laenge: usize, richtung: &str) -> usize {
        let start = adr
            .checked_sub(RAHMEN)
            .and_then(|x| usize::try_from(x).ok())
            .unwrap_or_else(|| panic!("Mock: {richtung} ausserhalb des Rahmens: {adr:#x}"));
        assert!(
            start + laenge <= self.ram.len(),
            "Mock: {richtung} ueber den Rahmenende: {adr:#x} + {laenge}"
        );
        start
    }

    /* ---------- Port-Engines (QEMU ahci_map/ahci_unmap) ---------- */

    fn engine_pruefen(&mut self, p: usize) {
        let port = &self.ports[p];
        let (lst, fis, cmd) = (port.lst_addr, port.fis_addr, port.cmd);
        let rahme_ende = RAHMEN + RAHMEN_GROESSE as u64;
        let port = &mut self.ports[p];
        if cmd & SUPER_ST != 0 {
            if lst >= RAHMEN && lst + 1024 <= rahme_ende {
                port.cmd |= SUPER_LIST_ON;
            } else {
                port.cmd &= !SUPER_ST;
            }
        } else if cmd & SUPER_LIST_ON != 0 {
            port.cmd &= !SUPER_LIST_ON;
        }
        if cmd & SUPER_FRE != 0 {
            if fis >= RAHMEN && fis + 256 <= rahme_ende {
                port.cmd |= SUPER_FIS_ON;
            } else {
                port.cmd &= !SUPER_FRE;
            }
        } else if cmd & SUPER_FIS_ON != 0 {
            port.cmd &= !SUPER_FIS_ON;
        }
    }

    /// QEMU `ahci_write_fis_d2h`: nur bei lauffaehigem FIS-Empfaenger;
    /// schreibt das 20-Byte-FIS nach res_fis+0x40, hebt PxTFD und setzt
    /// TFES (bei ERR) oder DHRS (I-Bit).
    fn d2h_schreiben(&mut self, p: usize, i_bit: bool) -> bool {
        let port = &self.ports[p];
        if port.cmd & SUPER_FIS_ON == 0 || port.fis_addr == 0 {
            return false;
        }
        let (status, error, seite, lcyl, sektor, zahl) = match port.laufwerk {
            Some(l) => (l.status, l.error, l.hcyl, l.lcyl, l.sector, l.nsector),
            None => (0, 0, 0, 0, 0, 0),
        };
        let adr = port.fis_addr + 0x40;
        let start = self.ram_start(adr, 20, "D2H-FIS");
        let mut fis = [0u8; 20];
        fis[0] = 0xa1;
        fis[1] = if i_bit { 1 << 6 } else { 0 };
        fis[2] = status;
        fis[3] = error;
        fis[4] = sektor;
        fis[5] = lcyl;
        fis[6] = seite;
        fis[7] = 0xa0;
        fis[12] = zahl;
        self.ram[start..start + 20].copy_from_slice(&fis);
        self.ports[p].tfdata = ((error as u32) << 8) | status as u32;
        if status & 0x01 != 0 {
            self.stoerung(p, 1 << 30); // TFES
        } else if i_bit {
            self.stoerung(p, 1 << 2); // DHRS
        }
        true
    }

    fn stoerung(&mut self, p: usize, bit: u32) {
        self.ports[p].irq_stat |= bit;
        self.is_zusammen = self.ports.iter().any(|x| x.irq_stat & x.irq_mask != 0) as u32;
    }

    /* ---------- Befehlskern (QEMU handle_cmd / handle_reg_h2d_fis) ---------- */

    fn kopf_felder(&mut self, p: usize, platz: u8) -> (u16, u16, u64) {
        let liste = self.ports[p].lst_addr;
        assert!(
            liste >= RAHMEN && liste + 1024 <= RAHMEN + RAHMEN_GROESSE as u64,
            "Mock: Kommando-Liste {liste:#x} ausserhalb des Rahmens"
        );
        let off = (liste - RAHMEN) as usize + usize::from(platz) * 32;
        let opts = u16::from_le_bytes(self.ram[off..off + 2].try_into().unwrap());
        let prdtl = u16::from_le_bytes(self.ram[off + 2..off + 4].try_into().unwrap());
        let tabelle = u64::from_le_bytes(self.ram[off + 8..off + 16].try_into().unwrap());
        (opts, prdtl, tabelle)
    }

    /// PRDT abarbeiten und gegen die erwartete Bytezahl pruefen; gibt
    /// die (Rahmen-Abschnitt, Groesse)-Paare zurueck. Abweichungen sind
    /// Testfehler — der Mock schweigt nie ueber einem schiefen Format.
    fn prdt_lesen(&mut self, tabelle: u64, prdtl: u16, erwartung: usize) -> Vec<(usize, usize)> {
        let mut brocken = Vec::new();
        let mut summe = 0usize;
        for i in 0..prdtl as usize {
            let off = self.ram_start(tabelle + 128 + (i as u64) * 16, 16, "PRDT");
            let adr = u64::from_le_bytes(self.ram[off..off + 8].try_into().unwrap());
            let merkmal = u32::from_le_bytes(self.ram[off + 12..off + 16].try_into().unwrap());
            let groesse = (merkmal & 0x003f_ffff) as usize + 1; // prdt_tbl_entry_size
            assert_eq!(merkmal >> 31, 1, "Mock: Interrupt-Bit im PRDT fehlt");
            assert_eq!(adr % 2, 0, "Mock: PRDT-Adresse ungerade");
            let start = self.ram_start(adr, groesse, "PRDT-Ziel");
            brocken.push((start, groesse));
            summe += groesse;
        }
        assert_eq!(
            summe, erwartung,
            "Mock: PRDT summiert auf {summe}, erwartet {erwartung}"
        );
        brocken
    }

    fn befehl_ausfuehren(&mut self, p: usize, platz: u8) {
        // QEMU-Portale (`handle_cmd`): Gerat beschaefigt, Liste weg oder
        // kein Block angelegt => Kommando bleibt liegen.
        {
            let port = &self.ports[p];
            match port.laufwerk {
                Some(l) if l.status & (0x80 | 0x08) != 0 => return, // BUSY|DRQ
                Some(_) => {}
                None => return, // badport
            }
            if port.cmd & SUPER_LIST_ON == 0 {
                return;
            }
        }
        if matches!(self.variante, Variante::KeinAbschluss) {
            return; // Befehl bleibt bewaffnet — nur das Budget entscheidet
        }
        let (opts, prdtl, tabelle) = self.kopf_felder(p, platz);
        assert_eq!(opts & 0x1f, 16, "Mock: FIS-Wortzahl (C-Feld) muss 16 sein");
        assert_eq!(opts & (1 << 5), 0, "Mock: ATAPI-Bit ist nicht unterstuetzt");
        assert!(prdtl >= 1, "Mock: PRDT-Liste ist leer");
        let schreibend = opts & (1 << 6) != 0; // AHCI_CMD_WRITE: Speicher->Gerat
        let fis_start = self.ram_start(tabelle, 64, "Kommando-FIS");
        let fis = [
            self.ram[fis_start],
            self.ram[fis_start + 1],
            self.ram[fis_start + 2],
        ];
        let lba = {
            let f = &self.ram[fis_start..fis_start + 64];
            assert_eq!(f[0], 0x27, "Mock: FIS-Typ {:#04x} statt 0x27", f[0]);
            assert_eq!(
                f[1] & 0x7f,
                0,
                "Mock: Flag-Byte {:#04x}: Bits 0..6 müssen null",
                f[1]
            );
            assert_eq!(f[1] & 0x80, 0x80, "Mock: UPDATE_COMMAND fehlt");
            assert_eq!(f[7] & 0xa0, 0xa0, "Mock: Geraetemeister-Bit fehlt");
            // libata-Lesart (`ata_tf_to_fis`): LBA[27:24] wohnen in den
            // niedrigen vier Bits von Byte 7, die oberen 28 Bits stehen
            // ab Byte 8 um 28 verschoben — QEMU (`ahci_write_fis_h2d`)
            // setzt genau dieses Bild zusammen.
            u64::from(f[4])
                | (u64::from(f[5]) << 8)
                | (u64::from(f[6]) << 16)
                | (u64::from(f[7] & 0x0f) << 24)
                | (u64::from(f[8]) << 28)
                | (u64::from(f[9]) << 36)
                | (u64::from(f[10]) << 44)
                | ((u64::from(f[11] & 0x0f)) << 52)
        };
        let opcode = fis[2];
        let roh = u16::from_le_bytes([self.ram[fis_start + 12], self.ram[fis_start + 13]]);
        // QEMU `ide_cmd_lba48_transform`: Zahl 0 bedeutet 65536.
        let sekunden = if roh == 0 { 65536usize } else { roh as usize };

        match opcode {
            0xec => {
                assert!(!schreibend, "Mock: IDENTIFY mit Schreib-Bit");
                let brocken = self.prdt_lesen(tabelle, prdtl, 512);
                for (start, groesse) in brocken {
                    self.ram[start..start + groesse].copy_from_slice(&self.erkennen[..groesse]);
                }
                // QEMU `ide_transfer_stop`: DRQ aus, dann Abschluss.
                self.abschluss(p, platz, 0x50, 0);
            }
            0x25 | 0x35 => {
                // ATA `READ DMA EXT` (0x25) / `WRITE DMA EXT` (0x35),
                // so nennt sie auch QEMU (`ide_exec_cmd`).
                let byte = sekunden * SEKTOR;
                let brocken = self.prdt_lesen(tabelle, prdtl, byte);
                let anfang = lba as usize * SEKTOR;
                if anfang + byte > self.medium.len() || self.treffe_defekt(anfang, byte) {
                    self.abbruch(p);
                    return;
                }
                if opcode == 0x25 {
                    let mut position = 0usize;
                    for (start, groesse) in brocken {
                        self.ram[start..start + groesse].copy_from_slice(
                            &self.medium[anfang + position..anfang + position + groesse],
                        );
                        position += groesse;
                    }
                } else {
                    let mut gesammelt = Vec::new();
                    for (start, groesse) in brocken {
                        gesammelt.extend_from_slice(&self.ram[start..start + groesse]);
                    }
                    self.medium[anfang..anfang + byte].copy_from_slice(&gesammelt);
                }
                self.abschluss(p, platz, 0x50, 0);
            }
            _ => {
                // Unbekannter Opcode: Abbruch nach QEMU-Vorbild.
                self.abbruch(p);
            }
        }
    }

    /// Trifft der Sektorbereich die eingebaute Fehlerstelle?
    fn treffe_defekt(&self, anfang: usize, byte: usize) -> bool {
        if let Variante::Defekt(sektor) = self.variante {
            let erste = anfang / SEKTOR;
            let letzte = (anfang + byte - 1) / SEKTOR;
            return erste <= sektor && sektor <= letzte;
        }
        false
    }

    /// Erfolg: QEMU `ahci_cmd_done` — erst PxCI loeschen (bei sauberem
    /// Status, `ahci_clear_cmd_issue`), dann D2H mit I-Bit.
    fn abschluss(&mut self, p: usize, platz: u8, status: u8, error: u8) {
        if let Some(l) = self.ports[p].laufwerk.as_mut() {
            l.status = status;
            l.error = error;
        }
        self.ports[p].cmd_issue &= !(1u32 << platz);
        self.d2h_schreiben(p, true);
    }

    /// Abbruch: status READY|ERR, error ABRT — QEMU loescht dabei PxCI
    /// NICHT (clear_cmd_issue prueft den Fehlerstatus), stattdessen
    /// brennt TFES. Genau deshalb steigt der Treiber ueber PxIS aus.
    fn abbruch(&mut self, p: usize) {
        if let Some(l) = self.ports[p].laufwerk.as_mut() {
            l.status = 0x51;
            l.error = 4;
        }
        self.d2h_schreiben(p, true);
    }
}

fn fuellen(ziel: &mut [u8], off: usize, quelle: &[u8], breite: usize) {
    let mut stueck = vec![b' '; breite];
    let n = quelle.len().min(breite);
    stueck[..n].copy_from_slice(&quelle[..n]);
    ziel[off..off + breite].copy_from_slice(&stueck);
}

fn laufwerk_fuer(variante: Variante, port: usize) -> Option<Laufwerk> {
    match variante {
        Variante::Gesund | Variante::OhneLba48 | Variante::KeinAbschluss | Variante::Defekt(_) => {
            if port == 1 {
                Some(Laufwerk::platte())
            } else {
                None
            }
        }
        Variante::FremdeScheibe => match port {
            0 => Some(Laufwerk::cd()),
            1 => Some(Laufwerk::platte()),
            _ => None,
        },
        Variante::NurCd => {
            if port == 0 {
                Some(Laufwerk::cd())
            } else {
                None
            }
        }
        Variante::Leer | Variante::NurIde | Variante::ResetKlemmt => None,
    }
}

impl Geraet for Mock {
    fn reg_lesen(&mut self, off: u32) -> u32 {
        self.uhr += self.tick;
        let absolut = off & !3;
        if absolut < 0x100 {
            return match absolut {
                // CAP wie QEMU `ahci_reg_init`: Nummernfelder plus
                // NCQ|AHCI|64, Geschwindigkeit GEN1.
                0x00 => {
                    let cap = (PORT_ANZAHL as u32 - 1)
                        | (31 << 8)
                        | (1 << 20)
                        | (1 << 30)
                        | (1 << 18)
                        | (1u32 << 31);
                    if matches!(self.variante, Variante::NurIde) {
                        cap & !(1 << 18)
                    } else {
                        cap
                    }
                }
                0x04 => self.ghc,
                0x08 => self.is_zusammen,
                0x0c => (1u32 << PORT_ANZAHL) - 1,
                0x10 => 0x0001_0000,
                _ => 0,
            };
        }
        let port = ((absolut - 0x100) / 0x80) as usize;
        if port >= PORT_ANZAHL {
            return 0;
        }
        let p = &self.ports[port];
        match (absolut - 0x100) % 0x80 {
            0x00 => p.lst_addr as u32,
            0x04 => (p.lst_addr >> 32) as u32,
            0x08 => p.fis_addr as u32,
            0x0c => (p.fis_addr >> 32) as u32,
            0x10 => p.irq_stat,
            0x14 => p.irq_mask,
            0x18 => p.cmd,
            0x20 => p.tfdata,
            0x24 => p.sig,
            // QEMU (`ahci_mem_read` SCR_STAT) antwortet dynamisch:
            // Geraet => DET_DEV_PRESENT_PHY_UP|SPD_GEN1|IPM_ACTIVE (0x113),
            // leer => DET_NODEV (0).
            0x28 => u32::from(p.laufwerk.is_some()) * 0x113,
            0x2c => p.scr_ctl,
            0x30 => 0,
            0x34 => p.cmd_issue,
            0x38 => p.cmd_issue,
            _ => 0,
        }
    }

    fn reg_schreiben(&mut self, off: u32, wert: u32) {
        self.uhr += self.tick;
        let absolut = off & !3;
        if absolut < 0x100 {
            if absolut == 0x04 {
                if matches!(self.variante, Variante::ResetKlemmt) {
                    // HRST bleibt gesetzt — der Reset kommt nie zurück.
                    self.ghc = (wert & 3) | 0x8000_0000;
                    return;
                }
                if wert & 1 != 0 {
                    // QEMU: der HRST-Pfad läuft durch ahci_reset und
                    // ahci_init — am Ende steht GHC exakt auf AHCI_EN,
                    // das Reset-Bit wird nie gespeichert.
                    self.sysbus_reset();
                    self.ghc = 0x8000_0000;
                } else {
                    self.ghc = (wert & 3) | 0x8000_0000;
                }
            }
            return;
        }
        let port = ((absolut - 0x100) / 0x80) as usize;
        if port >= PORT_ANZAHL {
            return;
        }
        match (absolut - 0x100) % 0x80 {
            0x00 => {
                let a = &mut self.ports[port].lst_addr;
                *a = (*a & !0xffff_ffff) | u64::from(wert);
            }
            0x04 => {
                let a = &mut self.ports[port].lst_addr;
                *a = (*a & 0xffff_ffff) | (u64::from(wert) << 32);
            }
            0x08 => {
                let a = &mut self.ports[port].fis_addr;
                *a = (*a & !0xffff_ffff) | u64::from(wert);
            }
            0x0c => {
                let a = &mut self.ports[port].fis_addr;
                *a = (*a & 0xffff_ffff) | (u64::from(wert) << 32);
            }
            0x10 => {
                // schreiben 1 = loeschen (w1c)
                self.ports[port].irq_stat &= !wert;
                self.is_zusammen = self.ports.iter().any(|x| x.irq_stat & x.irq_mask != 0) as u32;
            }
            0x14 => {
                self.ports[port].irq_mask = wert & 0xfdc0_00ff;
                self.is_zusammen = self.ports.iter().any(|x| x.irq_stat & x.irq_mask != 0) as u32;
            }
            0x18 => {
                let alt = self.ports[port].cmd;
                if alt & SUPER_ST != 0 && wert & SUPER_ST == 0 {
                    self.ports[port].cmd_issue = 0;
                }
                self.ports[port].cmd =
                    (alt & SUPER_RO_MASK) | (wert & !(SUPER_RO_MASK | SUPER_ICC_MASK));
                self.engine_pruefen(port);
                // QEMU: erstes D2H, sobald FIS_RX laeuft und noch keins
                // ging — hebt PxSIG (Platte 0x101, CD 0xEB14_0101, leer 0).
                if self.ports[port].cmd & SUPER_FIS_ON != 0 && !self.ports[port].anfangs_d2h_sent {
                    let signatur = match self.ports[port].laufwerk {
                        Some(l) => l.signatur(),
                        None => 0,
                    };
                    self.ports[port].sig = signatur;
                    self.ports[port].anfangs_d2h_sent = self.d2h_schreiben(port, true);
                }
                self.befehle_abarbeiten(port);
            }
            0x2c => {
                // QEMU: Uebergang DET 1 -> 0 loest einen Port-Reset aus.
                let alt = self.ports[port].scr_ctl;
                if alt & 1 == 1 && wert & 1 == 0 {
                    self.port_reset(port);
                }
                self.ports[port].scr_ctl = wert;
            }
            0x30 => {} // PxSERR: w1c, der Mock fuehrt kein Fehlerprotokoll
            0x38 => {
                self.ports[port].cmd_issue |= wert;
                self.befehle_abarbeiten(port);
            }
            _ => {} // PxTFD, PxSIG, PxSSTS: unveraenderlich
        }
    }

    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
        let start = self.ram_start(adr, ziel.len(), "Naht-Lesung");
        ziel.copy_from_slice(&self.ram[start..start + ziel.len()]);
    }

    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
        let start = self.ram_start(adr, quelle.len(), "Naht-Schreiben");
        self.ram[start..start + quelle.len()].copy_from_slice(quelle);
    }

    fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
        let a = self.seite_naechste;
        if a + SEITE as u64 > RAHMEN + RAHMEN_GROESSE as u64 {
            return Err(Fehler::KeineSeite);
        }
        self.seite_naechste += SEITE as u64;
        Ok(a)
    }

    fn millis(&mut self) -> u64 {
        self.uhr
    }
}

impl Mock {
    /// QEMU `check_cmd`: je bewaffneter Platz ein Durchlauf.
    fn befehle_abarbeiten(&mut self, port: usize) {
        if self.ports[port].cmd & SUPER_ST == 0 {
            return;
        }
        let issue = self.ports[port].cmd_issue;
        for platz in 0..32u8 {
            if issue & (1 << platz) != 0 {
                self.befehl_ausfuehren(port, platz);
            }
        }
    }

    /// Blick in das eingetragene FIS-Empfangsblatt (Behauptungen).
    fn d2h_feld(&self, p: usize, i: usize) -> u8 {
        let adr = self.ports[p].fis_addr;
        assert_ne!(adr, 0, "Mock: kein FIS-Puffer eingetragen");
        self.ram[(adr - RAHMEN) as usize + 0x40 + i]
    }
}

#[test]
fn besuch_findet_die_platte_auf_port_eins() {
    let t = anschalten(Variante::Gesund).expect("gesunder Start");
    let s = t.scheibe().expect("Scheibe besucht");
    assert_eq!(s.port, 1, "Port-Suche muss den leeren Port 0 ueberspringen");
    assert_eq!(s.kapazitaet, SEKTOREN as u64);
    assert_eq!(s.modell(), "Ross Mock SATA Disk 32MiB");
    assert_eq!(s.fassung, 0x0001_0000);
}

#[test]
fn lesen_liefert_das_medium_treu() {
    let mut t = anschalten(Variante::Gesund).expect("gesunder Start");
    let mut puffer = vec![0u8; SEITE];
    t.lies(0, &mut puffer).expect("Lesen");
    let erwartet: Vec<u8> = (0..SEITE).map(platten_byte).collect();
    assert_eq!(puffer, erwartet);
    // Versatz ueber Sektor- und Seitengrenzen hinweg.
    let mut brocken = vec![0u8; 1536];
    t.lies(100, &mut brocken).expect("Lesen versetzt");
    let erwartet: Vec<u8> = (100 * SEKTOR..100 * SEKTOR + 1536)
        .map(platten_byte)
        .collect();
    assert_eq!(brocken, erwartet);
}

#[test]
fn grosse_lese_splittert_ueber_befehlsgrenzen() {
    let mut t = anschalten(Variante::Gesund).expect("gesunder Start");
    let n = 400 * SEKTOR; // 200 KiB -> zwei Befehle (256 + 144 Sektoren)
    let mut puffer = vec![0u8; n];
    t.lies(64, &mut puffer).expect("Grosse Lesung");
    let erwartet: Vec<u8> = (64 * SEKTOR..64 * SEKTOR + n).map(platten_byte).collect();
    assert_eq!(puffer, erwartet);
}

#[test]
fn schreiben_und_wiederlesen_aufs_medium() {
    let mut t = anschalten(Variante::Gesund).expect("gesunder Start");
    let daten: Vec<u8> = (0..300 * SEKTOR).map(|i| (i % 253) as u8).collect();
    t.schreibe(50, &daten)
        .expect("Schreiben ueber zwei Befehle");
    let mut rueck = vec![0u8; daten.len()];
    t.lies(50, &mut rueck).expect("Ruecklesen");
    assert_eq!(rueck, daten);
    // Nachbarsektoren ruehren sich nicht.
    let mut nachbar = vec![0u8; SEKTOR];
    t.lies(49, &mut nachbar).expect("Nachbar");
    let erwartet: Vec<u8> = (49 * SEKTOR..50 * SEKTOR).map(platten_byte).collect();
    assert_eq!(nachbar, erwartet);
}

#[test]
fn abschluss_hinterlaesst_d2h_fis_im_puffer() {
    let mut t = anschalten(Variante::Gesund).expect("gesunder Start");
    let mut puffer = vec![0u8; SEKTOR];
    t.lies(0, &mut puffer).expect("Lesung");
    // Reg-D2H-FIS bei res_fis+0x40: Typ 0xa1, I-Bit, Status READY|SEEK.
    let mock = t.geraet();
    assert_eq!(mock.d2h_feld(1, 0), 0xa1);
    assert_eq!(mock.d2h_feld(1, 1) & (1 << 6), 1 << 6);
    assert_eq!(mock.d2h_feld(1, 2), 0x50);
    assert_eq!(mock.d2h_feld(1, 3), 0);
}

#[test]
fn grenzen_sind_benannt() {
    let mut t = anschalten(Variante::Gesund).expect("gesunder Start");
    // Leerer Puffer.
    assert_eq!(
        t.lies(0, &mut []).unwrap_err(),
        Fehler::Grenze("leerer Puffer")
    );
    // Nicht seitige Laenge.
    let mut kipp = vec![0u8; 513];
    assert_eq!(
        t.lies(0, &mut kipp).unwrap_err(),
        Fehler::Grenze("Laenge kein Vielfaches von 512")
    );
    // Ueber Plattenende.
    let mut weit = vec![0u8; SEKTOR];
    assert_eq!(
        t.lies(SEKTOREN as u64, &mut weit).unwrap_err(),
        Fehler::Grenze("Sektorbereich ueber Plattenende")
    );
    // Knapp innerhalb: der letzte Sektor geht.
    assert!(t.lies(SEKTOREN as u64 - 1, &mut weit).is_ok());
}

#[test]
fn leerer_port_und_fremde_scheibe_enden_benannt() {
    assert_eq!(fehler(Variante::Leer), Fehler::KeinGeraet);
    // Nur eine CD: fail-closed, die Signatur steht im Fehler.
    assert_eq!(fehler(Variante::NurCd), Fehler::FremdeSignatur(0xeb14_0101));
    // CD auf Port 0, Platte auf Port 1: die Suche bindet die Platte —
    // ein fremdes Nachbargerät darf den SATA-Pfad nicht verbauen.
    let t = anschalten(Variante::FremdeScheibe).expect("Platte trotz CD besuchbar");
    assert_eq!(t.scheibe().expect("Scheibe besucht").port, 1);
}

#[test]
fn nur_ide_klemmender_reset_und_null_kapazitaet_enden_benannt() {
    assert_eq!(fehler(Variante::NurIde), Fehler::RasterUnbekannt);
    assert_eq!(fehler(Variante::ResetKlemmt), Fehler::ResetHaeltNicht);
    assert_eq!(
        fehler(Variante::OhneLba48),
        Fehler::Grenze("IDENTIFY ohne LBA48-Kapazitaet")
    );
}

#[test]
fn defekter_sektor_meldet_die_busstoerung() {
    // QEMU-Vorbild: bei ERR bleibt PxCI stehen, TFES (fatal) brennt —
    // der Treiber muss ueber PxIS aussteigen, das ist Bus("...", ..).
    let mut t = anschalten(Variante::Defekt(7)).expect("Start mit defektem Sektor");
    let mut puffer = vec![0u8; SEKTOR];
    let fehler = t.lies(7, &mut puffer).unwrap_err();
    match fehler {
        Fehler::Bus(ort, stoerung) => {
            assert_eq!(ort, "READ DMA EXT");
            assert_eq!(
                stoerung & (1 << 30),
                1 << 30,
                "TFES muss brennen: {stoerung:#x}"
            );
        }
        other => panic!("erwartet Busstoerung, kam: {other:?}"),
    }
    // Nachbarlese bleibt moeglich (Stoerung ist gereinigt).
    assert!(t.lies(8, &mut puffer).is_ok());
}

#[test]
fn ausbleibender_abschluss_laeuft_ins_budget() {
    // KeinAbschluss wirft schon den IDENTIFY-Befehl zurueck — das
    // Anschalten selbst muss ins Zeitbudget laufen, benannt nach dem Ort.
    assert_eq!(
        fehler(Variante::KeinAbschluss),
        Fehler::Zeitablauf("IDENTIFY")
    );
}

fn anschalten(variante: Variante) -> Result<Steuerwerk<'static, Mock>, Fehler> {
    let geraet: &'static mut Mock = Box::leak(Box::new(Mock::neu(variante)));
    Steuerwerk::anschalten(geraet)
}

/// Der Fehlerfall des Anschaltens als Wert — das Steuerwerk hat kein
/// `Debug`, also kann `unwrap_err` den Erfolgszweig nicht anzeigen.
fn fehler(variante: Variante) -> Fehler {
    match anschalten(variante) {
        Err(f) => f,
        Ok(_) => panic!("Fehler erwartet, aber das Anschalten gelang"),
    }
}
