//! Registerlandschaft und Masswort-Vorrang (Grundregel: erst pruefen, dann
//! glauben): CAP/CC/CSTS als Feldworte, alle Grenzen aus dem Controller
//! selbst — aber keine Zahl wird benutzt, bevor sie einen Bereich hat.

/// Basis-Offset der Controller-Register (BAR0).
pub const CAP_LO: u32 = 0x00;
pub const CAP_HI: u32 = 0x04;
pub const VS: u32 = 0x08;
pub const CC: u32 = 0x14;
/// CSTS sitzt bei 0x1C, nicht 0x18 — dazwischen liegt reserviertes Gebiet
/// (NVMe 1.4, Fig. 84), das 0 liefert. Der Mock spiegelt diese Konstante,
/// darum fiel das Spiegeln erst auf echtem Controller auf.
pub const CSTS: u32 = 0x1C;
pub const AQA: u32 = 0x24;
pub const ASQ_LO: u32 = 0x28;
pub const ASQ_HI: u32 = 0x2C;
pub const ACQ_LO: u32 = 0x30;
pub const ACQ_HI: u32 = 0x34;
/// Fusspunkt der Queue-Türen: SQy = Basis + 2y·Schritt, CQy = Basis + (2y+1)·Schritt.
pub const TUER_BASIS: u32 = 0x1000;

/// CC-Feldbits.
pub mod cc {
    pub const EIN: u32 = 1 << 0;
    /// Command Set Selected: 0 = NVM (Ross kennt nur diesen).
    pub const CSS_NVM: u32 = 0;
    /// Memory Page Size: 2^(12+Wert), Wert in Bits 11:7.
    pub const MPS_SHIFT: u32 = 7;
    /// geforderte Eintragsgroessen: SQE = 6 (64 B), CQE = 4 (16 B).
    pub const IOSQES_SHIFT: u32 = 16;
    pub const IOCQES_SHIFT: u32 = 20;
}

/// CSTS-Feldbits.
pub mod csts {
    pub const RDY: u32 = 1 << 0;
    pub const CFS: u32 = 1 << 1;
    pub const SHST_SHIFT: u32 = 2;
}

/// Die gehaelteten CAP-Felder. Bitlayout (NVMe 1.4, Fig. 85) ueber beide
/// Worthaelfen: [15:0] MQES, [31:24] TO, [35:32] DSTRD, [44:37] CSS
/// (Bit 0 davon = Cap-Bit 37 = NVM-Befehlssatz), [55:52] MPSMIN,
/// [59:56] MPSMAX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cap {
    /// Max Queue Entry Size (0-basiert): eine Queue darf hoechstens
    /// `mqes + 1` Eintraege haben.
    pub mqes: u32,
    /// Timeout fuer Ready-Wechsel in Millisekunden (Feld · 500 ms).
    pub timeout_ms: u64,
    /// Tuerschritt als Schiebewert: Schritt = 4 << dstrd Bytes je
    /// Queue-Index-Stufe.
    pub dstrd: u32,
    /// CAP.CSS Bit 0 (Cap-Bit 37): NVM-Befehlssatz vorhanden?
    pub nvm_befehlssatz: bool,
    /// Kleinste/groesste erlaubte Seite als MPS-Index (Seite = 2^(12+Index)).
    pub mps_min: u8,
    pub mps_max: u8,
}

impl Cap {
    /// Zerlegt die beiden CAP-Worthaelfen. Unmoegliche Werte bleiben erhalten
    /// — `plausibel()` entscheidet, nicht das Zerlegen.
    pub fn zerlegen(lo: u32, hi: u32) -> Cap {
        Cap {
            mqes: lo & 0xFFFF,
            timeout_ms: u64::from(lo >> 24) * 500,
            dstrd: hi & 0x0F,
            nvm_befehlssatz: hi & (1 << 5) != 0,
            mps_min: ((hi >> 16) & 0x0F) as u8,
            mps_max: ((hi >> 20) & 0x0F) as u8,
        }
    }

    /// Ross-Profil: NVM-Befehlssatz ja, MQES mindestens 1, Tuerschritt im
    /// Rahmen (DSTRD > 4 = 64-KiB-Spruenge, nie gebaut), 4-KiB-Seite erlaubt
    /// (MPSMIN = 0).
    pub fn plausibel(&self) -> bool {
        self.nvm_befehlssatz && self.mqes >= 1 && self.dstrd <= 4 && self.mps_min == 0
    }

    /// Byte-Abstand zweier Tueren benachbarter Queues (4 << dstrd).
    pub fn tuerschritt(&self) -> u32 {
        4 << self.dstrd
    }

    /// Register-Offset der Tuere; `sq` = true fuers Submission-Queue-Feld.
    pub fn tueren_offset(&self, queue_id: u16, sq: bool) -> u32 {
        let stufe = u32::from(queue_id) * 2 + u32::from(!sq);
        TUER_BASIS + stufe * self.tuerschritt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_zerlegt_nach_fig_85() {
        // MQES=63, TO=1 (500 ms), DSTRD=0, CSS-NVM=1 (Hi-Bit 5), MPSMIN=0, MPSMAX=7 (Hi 23:20).
        let lo = 0x0100_003F;
        let hi = 0x0070_0020;
        let cap = Cap::zerlegen(lo, hi);
        assert_eq!(
            cap,
            Cap {
                mqes: 63,
                timeout_ms: 500,
                dstrd: 0,
                nvm_befehlssatz: true,
                mps_min: 0,
                mps_max: 7
            }
        );
        assert!(cap.plausibel());
        // Kein NVM-CSS -> unplausibel.
        assert!(!Cap::zerlegen(lo, 0x0070_0000).plausibel());
        // MPSMIN=1 (nur 8-KiB-Seiten, Hi-Bits 19:16) -> unplausibel.
        assert!(!Cap::zerlegen(lo, 0x0071_0020).plausibel());
        // DSTRD=15 -> unplausibel.
        assert!(!Cap::zerlegen(lo, 0x0070_002F).plausibel());
        // MQES=0 -> unplausibel.
        assert!(!Cap::zerlegen(0x0100_0000, hi).plausibel());
    }

    #[test]
    fn tueren_offsets() {
        let cap = Cap {
            mqes: 63,
            timeout_ms: 1000,
            dstrd: 0,
            nvm_befehlssatz: true,
            mps_min: 0,
            mps_max: 0,
        };
        assert_eq!(cap.tueren_offset(0, true), 0x1000);
        assert_eq!(cap.tueren_offset(0, false), 0x1004);
        assert_eq!(cap.tueren_offset(1, true), 0x1008);
        // DSTRD=3 -> Schritt 32: SQ1 Stufe 2, CQ1 Stufe 3.
        let cap3 = Cap { dstrd: 3, ..cap };
        assert_eq!(cap3.tueren_offset(1, true), 0x1040);
        assert_eq!(cap3.tueren_offset(1, false), 0x1060);
    }
}
