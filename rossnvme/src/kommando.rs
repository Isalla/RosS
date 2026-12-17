//! Befehls- und Antwort-Zeilen (Submission-Queue-Eintrag 64 B,
//! Completion-Queue-Eintrag 16 B) — reines Paketieren: Feld fuer Feld in
//! Little-Endian-Bytes, damit nirgends ein Struktur-Layout geraten wird.

/// Admin-Opcodes.
pub mod admin {
    pub const LOESCHE_IO_SQ: u8 = 0x00;
    pub const ERZEGNE_IO_SQ: u8 = 0x01;
    pub const ERZEGNE_IO_CQ: u8 = 0x05;
    pub const IDENTIFIZIERE: u8 = 0x06;
    pub const SETZE_MERKMALE: u8 = 0x09;
    /// Feature „Anzahl Queues“.
    pub const FID_ANZAHL_QUEUES: u32 = 0x07;
}

/// NVM-Opcodes.
pub mod nvm {
    pub const SPUELE: u8 = 0x00;
    pub const SCHREIBE: u8 = 0x01;
    pub const LESE: u8 = 0x02;
    pub const DATENSETZ_PFLEGE: u8 = 0x09;
    /// Attribut-Bit „Bereiche verwerfen“ (TRIM, §7).
    pub const DSM_AD: u32 = 1 << 2;
}

/// Ein 64-Byte-SQE, Wertvorrat ohne Zeiger: der Treiber fuellt die Felder,
/// `bauen()` packt sie in Bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sqe {
    pub opc: u8,
    pub cid: u16,
    pub nsid: u32,
    pub prp1: u64,
    pub prp2: u64,
    pub cdw10: u32,
    pub cdw11: u32,
    pub cdw12: u32,
    pub cdw13: u32,
    pub cdw14: u32,
    pub cdw15: u32,
}

impl Sqe {
    /// Little-Endian-Paket nach NVMe-Basen-Spec (Feldbreiter quer ueberprueft:
    /// CDW0 = OPC | FUSE(0) | PSDT(0, PRP) | CID<<16).
    pub fn bauen(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0] = self.opc;
        b[2..4].copy_from_slice(&self.cid.to_le_bytes());
        b[4..8].copy_from_slice(&self.nsid.to_le_bytes());
        b[16..24].copy_from_slice(&self.prp1.to_le_bytes());
        b[24..32].copy_from_slice(&self.prp2.to_le_bytes());
        for (i, w) in [
            self.cdw10, self.cdw11, self.cdw12, self.cdw13, self.cdw14, self.cdw15,
        ]
        .into_iter()
        .enumerate()
        {
            b[40 + i * 4..44 + i * 4].copy_from_slice(&w.to_le_bytes());
        }
        b
    }
}

/// Ein 16-Byte-CQE, aus Bytes gelesen — niemals aus Vertrauen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cqe {
    /// DW0: kommandobezogenes Ergebnis (z. B. zugeteilte Queue-Zahlen).
    pub dw0: u32,
    /// SQ Head, den der Controller beim Abschluss sah.
    pub sq_head: u16,
    pub sq_id: u16,
    pub cid: u16,
    /// 16-Bit-Statusfeld inkl. Phasenbit (Bit 15).
    pub status: u16,
}

/// Phasen-Bit im Statusfeld.
pub const PHASE_BIT: u16 = 0x8000;

impl Cqe {
    pub fn lesen(b: &[u8; 16]) -> Cqe {
        Cqe {
            dw0: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            sq_head: u16::from_le_bytes([b[8], b[9]]),
            sq_id: u16::from_le_bytes([b[10], b[11]]),
            cid: u16::from_le_bytes([b[12], b[13]]),
            status: u16::from_le_bytes([b[14], b[15]]),
        }
    }

    pub fn phase(&self) -> bool {
        self.status & PHASE_BIT != 0
    }

    /// Status-Code (Bits 7:0 des Statusfeldes).
    pub fn sc(&self) -> u8 {
        (self.status & 0x00FF) as u8
    }

    /// Status-Code-Typ (Bits 10:8).
    pub fn sct(&self) -> u8 {
        ((self.status >> 8) & 0x07) as u8
    }

    /// Do Not Retry (Bit 14).
    pub fn dnr(&self) -> bool {
        self.status & (1 << 14) != 0
    }

    /// Erfolg: Statusfeld ohne Phasenbit ist null.
    pub fn erfolg(&self) -> bool {
        self.status & !PHASE_BIT == 0
    }

    /// Paketform (fuer den Mock und Gegenproben).
    pub fn bauen(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&self.dw0.to_le_bytes());
        b[8..10].copy_from_slice(&self.sq_head.to_le_bytes());
        b[10..12].copy_from_slice(&self.sq_id.to_le_bytes());
        b[12..14].copy_from_slice(&self.cid.to_le_bytes());
        b[14..16].copy_from_slice(&self.status.to_le_bytes());
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqe_felder_sitzen_auf_ihren_bytes() {
        let s = Sqe {
            opc: nvm::LESE,
            cid: 0xBEEF,
            nsid: 1,
            prp1: 0x1000,
            prp2: 0x2000,
            cdw10: 0x11,
            cdw12: 0x22,
            ..Sqe::default()
        };
        let b = s.bauen();
        assert_eq!(b[0], 0x02);
        assert_eq!(&b[2..4], &0xBEEFu16.to_le_bytes());
        assert_eq!(&b[4..8], &1u32.to_le_bytes());
        assert_eq!(&b[16..24], &0x1000u64.to_le_bytes());
        assert_eq!(&b[24..32], &0x2000u64.to_le_bytes());
        assert_eq!(&b[40..44], &0x11u32.to_le_bytes());
        assert_eq!(&b[48..52], &0x22u32.to_le_bytes());
        // Reserves bleiben null.
        assert_eq!(&b[8..16], &[0u8; 8]);
        assert_eq!(&b[32..40], &[0u8; 8]);
        assert_eq!(&b[52..64], &[0u8; 12]);
    }

    #[test]
    fn cqe_roundtrip_und_statusfelder() {
        let c = Cqe {
            dw0: 7,
            sq_head: 3,
            sq_id: 1,
            cid: 0x42,
            status: PHASE_BIT | (0x02u16 << 8) | 0x06 | (1 << 14),
        };
        let roh = c.bauen();
        let r = Cqe::lesen(&roh);
        assert_eq!(r, c);
        assert!(r.phase());
        assert_eq!(r.sct(), 0x02);
        assert_eq!(r.sc(), 0x06);
        assert!(r.dnr());
        assert!(!r.erfolg());
        // Reine Phase ist Erfolg.
        let gut = Cqe {
            status: PHASE_BIT,
            ..c
        };
        assert!(gut.erfolg());
    }
}
