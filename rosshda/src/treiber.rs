//! Das Steuerwerk: HDA-Controller ansprechen über eine einzige Naht.
//!
//! Reihenfolge des Anschaltens (jede Zahl dreifach verifiziert, siehe
//! Crate-Kopf):
//!
//! 1. GCAP lesen, Version pruefen, CRST-Zyklus (mit ehrlicher
//!    1-ms-Wanduhr-Routine; QEMU meldet keine Codec-Praenz — Ross
//!    protokolliert STATESTS, haengt sich nicht daran auf).
//! 2. Ringseite auslegen (CORB/RIRB/BDL/POS), Zaehltor RINTCNT=1,
//!    RIRB-DMA vor CORB-Run (sonst verwirft der Controller Antworten).
//! 3. Cadenz-Tastung, Funktions- und Widget-Aufzaehlung, DAC + Pin kueren.
//! 4. Wiedergabe: Codec anbinden (D0, Format, Konvektion=Tag, Pin OUT_EN),
//!    Controller-Strom formatieren (Reset, FORMAT, CBL, LVI, BDL),
//!    Positions-Rueckgabe einschalten, RUN hissen.
//! 5. Verbrauch: LPIB und Positions-Puffer lesen, Perioden nachfuellen.

use crate::regs::*;
use crate::verb;

/// Obergrenze fuer Antworten auf lebenden Geraten: QEMU antwortet
/// SYNCHRON zum CORBWP-Schreibgriff; der Budget faengt nur tote Steine.
const POLL_ANTWORT: u32 = 200_000;
/// Tastbudget fuer toete Cadenzen (kurz halten — acht leere Cadenzen
/// sollen den Boot nicht ausbremsen).
const POLL_TASTUNG: u32 = 3_000;
/// Wanduhr-Ticks pro Millisekunde (Registerquelle laeuft mit 24 MHz).
const TICKS_PRO_MS: u32 = 24_000;
/// Hartes Budget der Reset-Warteschleife (ms) — niemals endlos.
const RESET_BUDGET_MS: u32 = 200;

/// Obergrenzen der Aufzaehlung (Deckel gegen kauftraechtige Hardware).
const MAX_CADENZEN: u8 = 8;
const MAX_WIDGETS: usize = 64;
const WIDGET_SUCH_GRENZE: u8 = 96;

/// Niedige Adresse maskieren (Basen muessen 128-B-byte ausgerichtet
/// sein — die Schreibmasken 0xffffff80 der Register erzwingen es ohnehin).
const ADRESSE_KLAR: u64 = !0x7f;

/// Die Naht zum Geraet: Registerzugriffe IN DER SPEZIFIZIERTEN BREITE
/// (HDA-Register sind nicht breit austauschbar!), physischer Speicher
/// fuer die DMA-Ringe und leere, nullgefuellte Seiten.
pub trait Geraet {
    fn reg_lesen8(&mut self, off: u32) -> u8;
    fn reg_lesen16(&mut self, off: u32) -> u16;
    fn reg_lesen(&mut self, off: u32) -> u32;
    fn reg_schreiben8(&mut self, off: u32, wert: u8);
    fn reg_schreiben16(&mut self, off: u32, wert: u16);
    fn reg_schreiben(&mut self, off: u32, wert: u32);
    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]);
    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]);
    /// Eine nullgefuellte, 4-KiB-ausgerichtete Seite; ihr physischer
    /// Grundstein. Identisch zum NVMe-Vertrag (M2-10-Tor).
    fn seite_allozieren(&mut self) -> Result<u64, crate::Fehler>;
}

/// Das, was der Boot-Beweis ueber das Geraet ausgibt.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Befund {
    /// Global Capabilities, roh.
    pub gcap: u16,
    /// Eingangsstroeme (rohe Feldzahl).
    pub einlaeufe: u8,
    /// Ausgangsstroeme (rohe Feldzahl).
    pub auslaeufe: u8,
    /// Spec-Major aus VMAJ.
    pub maj: u8,
    /// Cadenz des angenommenen Codecs.
    pub cad: u8,
    /// Hersteller- und Geraetekennung des Codecs.
    pub hersteller: u16,
    pub geraet: u16,
    /// NID der Audio-Funktion.
    pub funktion: u8,
    /// Zaehlt die Widgets der Funktion.
    pub widget_zahl: u8,
    /// NID des gewaehlten Audio-Output-Widgets (DAC).
    pub dac: u8,
    /// NID der gewaehlten Ausgabe-Nadel (Pin), wenn eine da ist.
    pub pin: Option<u8>,
    /// Geraetetyp der Pin-Grundkonfiguration (Bits 23:20).
    pub pin_typ: u8,
}

/// Augenblicksbild des Verzehrs — der Beweis, dass echter DMA rollt.
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub struct Verbrauch {
    /// Link-Position-in-Buffer (LPIB), zuletzt gelesen.
    pub lpib: u32,
    /// Aus dem Positions-Puffer zurueckgelesener Wert.
    pub position: u32,
    /// Vollzaehlige Ring-Umlaeufe (an LPIB-Rueckgaegen erkannt).
    pub umlaeufe: u32,
    /// Bytes, die Ross insgesamt in den Ring geschrieben hat.
    pub geschrieben: u64,
}

/// Das Steuerwerk: traegt alle Zeiger, Budgets und den Befund.
pub struct Steuerwerk<G: Geraet> {
    geraet: G,
    /// Physische Ringseite (CORB/RIRB/BDL/POS).
    ring: u64,
    /// Physische Audio-Pufferseite.
    puffer: u64,
    /// CORB-Schreibzeiger (letzte gelegte Zahl).
    korz: u8,
    /// RIRB-Leseschatten (letzter vom Geraet gemeldeter Schreibzeiger).
    rirs: u8,
    /// MMIO-Basis des gewaehlten Ausgangsstroms.
    strom_basis: u32,
    /// Index des Stroms in der Positions-Rueckgabe (iss + n).
    strom_ordinal: u32,
    /// Formatwort fuer Register und Widget.
    format: u16,
    /// Stream-Tag (Bits 23:20), fest: 3.
    tag: u8,
    /// Laeuft der Strom gerade?
    laufend: bool,
    /// Schreibkurve in den Ring (Bytes insgesamt).
    schreib_marke: u64,
    /// LPIB des letzten Lesens (Umlauf-Erkennung).
    lpib_letzter: u32,
    /// Vollzaehlige Umlaeufe seit Start.
    umlauf: u32,
    /// Befund des letzten erfolgreichen Anschaltens.
    pub befund: Befund,
}

impl<G: Geraet> Steuerwerk<G> {
    /// Schaltet das Steuerwerk scharf und faehrt bis zum Befund hoch.
    /// Waehlt den ERSTEN Audio-Codec, dessen ERSTE Audio-Funktion, den
    /// ERSTEN DAC und die ERSTE Ausgabe-Nadel. Kein Lautstaerker,
    /// kein EAPD — Ross beweist nur, dass es mechanisch laeuft.
    pub fn anschalten(geraet: G) -> Result<Self, crate::Fehler> {
        use crate::Fehler::*;
        let mut s = Steuerwerk {
            geraet,
            ring: 0,
            puffer: 0,
            korz: 0,
            rirs: 0,
            strom_basis: 0,
            strom_ordinal: 0,
            format: verb::standard_format().wort(),
            tag: 3,
            laufend: false,
            schreib_marke: 0,
            lpib_letzter: 0,
            umlauf: 0,
            befund: Befund {
                gcap: 0,
                einlaeufe: 0,
                auslaeufe: 0,
                maj: 0,
                cad: 0,
                hersteller: 0,
                geraet: 0,
                funktion: 0,
                widget_zahl: 0,
                dac: 0,
                pin: None,
                pin_typ: 0,
            },
        };

        // ——— 1. Kappen lesen ———
        let gcap = s.geraet.reg_lesen16(GCAP);
        let einlaeufe = ((gcap & GCAP_ISS_MASK) >> GCAP_ISS_SHIFT) as u8;
        let auslaeufe = ((gcap & GCAP_OSS_MASK) >> GCAP_OSS_SHIFT) as u8;
        if auslaeufe == 0 {
            return Err(GeraetAntwortetNicht("GCAP meldet null Ausgangsstroeme"));
        }
        let maj = s.geraet.reg_lesen8(VMAJ);
        if maj == 0 {
            return Err(GeraetAntwortetNicht("VMAJ==0: kein HDA-Spec-Stand"));
        }
        s.befund.gcap = gcap;
        s.befund.einlaeufe = einlaeufe;
        s.befund.auslaeufe = auslaeufe;
        s.befund.maj = maj;

        // ——— 2. CRST-Zyklus ———
        s.geraet.reg_schreiben(GCTL, 0);
        // Der Fall auf Null loescht bei QEMU den ganzen Zustand — ein
        // zweites Anschalten im selben Boot bleibt sauber.
        s.geraet.reg_schreiben(GCTL, GCTL_CRST);
        // Auf echt: Codec-Powerup abwarten (>=1 ms). QEMU meldet keine
        // Praenz-Bits in STATESTS — also an der Wanduhr gemessen, nicht
        // an der Praenz. Budget hart gedeckelt.
        let uhr_an = s.geraet.reg_lesen(WALLCLK);
        let mut warteschritte = 0u32;
        loop {
            let jetzt = s.geraet.reg_lesen(WALLCLK);
            if jetzt.wrapping_sub(uhr_an) >= TICKS_PRO_MS {
                break;
            }
            warteschritte += 1;
            if warteschritte > RESET_BUDGET_MS * 1000 {
                return Err(ResetVerpufft);
            }
        }
        // STATESTS nur melden (QEMU: 0; echt: Bit je anwesendem Codec).
        let _praenz = s.geraet.reg_lesen16(STATESTS);

        // ——— 3. Ringe auslegen ———
        s.ring = s.geraet.seite_allozieren()?;
        let rb = s.ring;
        s.geraet
            .reg_schreiben(CORBLBASE, (rb & ADRESSE_KLAR) as u32);
        s.geraet.reg_schreiben(CORBUBASE, (rb >> 32) as u32);
        s.geraet.reg_schreiben16(CORBWP, 0);
        s.geraet.reg_schreiben16(CORBRP, CORBRP_RST);
        let rirb = rb
            .checked_add(RIR_BASIS)
            .ok_or(GeraetAntwortetNicht("RIRB-Basislauf"))?;
        s.geraet
            .reg_schreiben(RIRBLBASE, (rirb & ADRESSE_KLAR) as u32);
        s.geraet.reg_schreiben(RIRBUBASE, (rirb >> 32) as u32);
        s.geraet.reg_schreiben16(RIRBWP, RIRBWP_RST);
        s.geraet
            .reg_schreiben8(RIRBSTS, RIRBSTS_IRQ | RIRBSTS_OVERRUN);
        s.geraet.reg_schreiben16(RINTCNT, 1);
        // RIRB-DMA muss laufen, BEVOR Verbuege fliegen — sonst verwirft
        // der Controller Antworten (QEMU `intel_hda_response`). RINT_EN,
        // damit jede Antwort RIRBSTS.IRQ setzt und den Zaehltor-Zaehler
        // freigibt (Quelle: QEMU `set_rirb_sts`); der IRQ-Halm bleibt
        // ueber INTCTL=0 stumm — Ross pollt.
        s.geraet
            .reg_schreiben8(RIRBCTL, RIRBCTL_RINTEN | RIRBCTL_DMAEN);
        // CORBCTL: Bit 1 Run (QEMU/FreeBSD/Linux einig); Bit 0 schreiben
        // wir mit — auf echt der selbstloeschende CLR-Impuls (haarmlos
        // vor dem ersten Eintrag), bei QEMU CMEIE (Reiz ohne Reizgeber).
        s.geraet
            .reg_schreiben8(CORBCTL, CORBCTL_RUN | CORBCTL_CMEIE);
        s.korz = 0;
        s.rirs = 0;

        // ——— 4. Cadenz-Tastung ———
        let mut fund = None;
        let mut cad = 0u8;
        while cad < MAX_CADENZEN {
            let w = verb::wort(cad, 0, verb::VB_PARAMETER, u16::from(verb::PAR_VENDOR));
            if let Ok(vid) = s.senden(w, POLL_TASTUNG) {
                if vid != 0 && vid != 0xffff_ffff {
                    fund = Some((cad, vid));
                    break;
                }
            }
            cad += 1;
        }
        let (cad, vid) = fund.ok_or(KeinCodec)?;
        s.befund.cad = cad;
        s.befund.hersteller = ((vid >> 16) & 0xffff) as u16;
        s.befund.geraet = (vid & 0xffff) as u16;

        // ——— 5. Funktions- und Widget-Aufzaehlung ———
        let mut funktion = None;
        let mut nid = 1u8;
        while nid < 16 {
            let w = verb::wort(
                cad,
                nid,
                verb::VB_PARAMETER,
                u16::from(verb::PAR_FUNCTION_TYPE),
            );
            if let Ok(ft) = s.senden(w, POLL_TASTUNG) {
                if ft == verb::FUNK_AUDIO_QEMU || (ft & 0xff00_0000) == verb::FUNK_AUDIO_SPEC {
                    funktion = Some(nid);
                    break;
                }
            }
            nid += 1;
        }
        let funktion = funktion.ok_or(KeineAudioFunktion)?;
        s.befund.funktion = funktion;

        let knoten = s.senden(
            verb::wort(
                cad,
                funktion,
                verb::VB_PARAMETER,
                u16::from(verb::PAR_NODE_COUNT),
            ),
            POLL_ANTWORT,
        )?;
        // Feld Bits[4:0] = Widgets minus 1; die Suche bleibt gedeckelt,
        // ein Nichtmitglied (Antwort 0) beendet sie frueher.
        let anzahl = (knoten & 0x1f) as u8 + 1;
        s.befund.widget_zahl = anzahl;

        let mut dac = None;
        let mut pin = None;
        let mut pin_typ = 0u8;
        let mut gesaehlt = 0u8;
        let mut wn = funktion + 1;
        while gesaehlt < anzahl && gesaehlt < MAX_WIDGETS as u8 && wn < WIDGET_SUCH_GRENZE {
            let w = verb::wort(cad, wn, verb::VB_PARAMETER, u16::from(verb::PAR_WIDGET_CAP));
            let kappe = match s.senden(w, POLL_TASTUNG) {
                Ok(k) if k != 0 => k,
                _ => break, // unbeantwortet oder Null: Ende der Liste
            };
            let typ = (kappe >> verb::WID_SHIFT) & 0xf;
            if typ == verb::WID_AUD_OUT && dac.is_none() {
                dac = Some(wn);
            }
            if typ == verb::WID_PIN && pin.is_none() {
                pin = Some(wn);
                if let Ok(konfig) =
                    s.senden(verb::wort(cad, wn, verb::VB_GET_CONFIG, 0), POLL_ANTWORT)
                {
                    pin_typ =
                        ((konfig & verb::KONFIG_GERAET_MASKE) >> verb::KONFIG_GERAET_SHIFT) as u8;
                }
            }
            gesaehlt += 1;
            wn += 1;
        }
        let dac = dac.ok_or(KeinAusgabeWidget)?;
        s.befund.dac = dac;
        s.befund.pin = pin;
        s.befund.pin_typ = pin_typ;

        // ——— 6. Strom-Geometrie ———
        // Ausgangssteome folgen auf samtliche Eingaenge (QEMU regtab +
        // FreeBSD `_HDAC_OSDOFFSET`): Basis 0x80 + (iss + n) * 0x20.
        let ordinal = u32::from(einlaeufe); // n = 0
        let strom_basis = SD_BASIS
            .checked_add(
                ordinal
                    .checked_mul(SD_STRIDE)
                    .ok_or(GeraetAntwortetNicht("Strombasis-Lauf"))?,
            )
            .ok_or(GeraetAntwortetNicht("Strombasis-Lauf"))?;
        if strom_basis
            .checked_add(SD_BDLPU)
            .ok_or(GeraetAntwortetNicht("Stromende-Lauf"))?
            >= MMIO_GRENZE
        {
            return Err(GeraetAntwortetNicht("Stromblock jenseits der 4-KiB-Bar"));
        }
        s.strom_basis = strom_basis;
        s.strom_ordinal = ordinal;
        Ok(s)
    }

    /// Ein Verb ueber CORB schicken und die Antwort aus dem RIRB lesen.
    /// QEMU verarbeitet synchron zum CORBWP-Schreibgriff; echte Hardware
    /// schiebt spaetestens nach wenigen Takten nach — beides innerhalb
    /// des Budgets. Eine verspaetete Antwort nach einem Timeout wuerde
    /// beim naechsten Verb als dessen Antwort gelesen; auf toten Cadenzen
    /// (Tastung) antwortet ueberhaupt niemand, und auf lebenden Wegen ist
    /// die Antwort bei QEMU synchron.
    fn senden(&mut self, w: u32, budget: u32) -> Result<u32, crate::Fehler> {
        use crate::Fehler::*;
        let wp = (u16::from(self.korz) + 1) & ZEIGER_MASKE;
        self.phys_schreiben_u32(self.ring + KOR_BASIS + u64::from(wp) * 4, w);
        self.korz = wp as u8;
        self.geraet.reg_schreiben16(CORBWP, wp);
        let mut wartet = 0u32;
        loop {
            if self.geraet.reg_lesen8(RIRBSTS) & RIRBSTS_OVERRUN != 0 {
                self.geraet.reg_schreiben8(RIRBSTS, RIRBSTS_OVERRUN);
                return Err(Ringueberlauf);
            }
            let rwp = self.geraet.reg_lesen16(RIRBWP) & ZEIGER_MASKE;
            if rwp != u16::from(self.rirs) {
                self.rirs = rwp as u8;
                let stelle = self.ring + RIR_BASIS + u64::from(rwp) * 8;
                let antwort = self.phys_lesen_u32(stelle);
                let zusatz = self.phys_lesen_u32(stelle + 4);
                if zusatz & RIRB_EX_UNSORTE != 0 {
                    return Err(UnerbeteneAntwort {
                        cad: (zusatz & RIRB_EX_CAD) as u8,
                    });
                }
                // Tor wieder auf: IRQ-Bit loeschen — bei QEMU die Kante,
                // die den CORB-Nachschub wieder anlaeuft (rirb_count=0).
                if self.geraet.reg_lesen8(RIRBSTS) & RIRBSTS_IRQ != 0 {
                    self.geraet.reg_schreiben8(RIRBSTS, RIRBSTS_IRQ);
                }
                return Ok(antwort);
            }
            wartet += 1;
            if wartet > budget {
                return Err(AntwortAusbleibt("Verb"));
            }
        }
    }

    /// Die Codec-Seite der Wiedergabe anbinden und den Strom vorbereiten,
    /// aber noch NICHT rollen lassen.
    pub fn wiedergabe_ruesten(&mut self) -> Result<(), crate::Fehler> {
        use crate::Fehler::*;
        let cad = self.befund.cad;
        let dac = self.befund.dac;
        let fmt = self.format;

        self.puffer = self.geraet.seite_allozieren()?;

        // Codec-Seite: D0, Format, Konvektion, Pin.
        self.senden(verb::wort(cad, dac, verb::VB_SET_POWER, 0), POLL_ANTWORT)?;
        self.senden(verb::wort(cad, dac, verb::VB_SET_FORMAT, fmt), POLL_ANTWORT)?;
        let konv = u16::from(self.tag) << 4; // Kanal 0 (Stereo-Paar)
        self.senden(verb::wort(cad, dac, verb::VB_SET_CONV, konv), POLL_ANTWORT)?;
        let gemerkt = self.senden(verb::wort(cad, dac, verb::VB_GET_CONV, 0), POLL_ANTWORT)?;
        if gemerkt != u32::from(konv) {
            return Err(KonvektionFalsch {
                erwartet: u32::from(konv),
                gefunden: gemerkt,
            });
        }
        if let Some(pin) = self.befund.pin {
            self.senden(
                verb::wort(cad, pin, verb::VB_SET_PIN_CTL, verb::PINCTL_OUT_EN),
                POLL_ANTWORT,
            )?;
            let tafel = self.senden(verb::wort(cad, pin, verb::VB_GET_PIN_CTL, 0), POLL_ANTWORT)?;
            if tafel & u32::from(verb::PINCTL_OUT_EN) == 0 {
                return Err(NadelSchaltetNicht {
                    erwartet: u32::from(verb::PINCTL_OUT_EN),
                    gefunden: tafel,
                });
            }
        }

        // Controller-Seite: Strom-Reset — setzen, Duld von 1 ms (echte
        // Hardware braucht sie; QEMU quittiert sofort), dann LOESCHEN.
        // Echte Hardware loescht SRST selbst; QEMU tut es NICHT, also ist
        // der Loeschgriff auf beiden Wegen korrekt und noetig.
        let b = self.strom_basis;
        let alt = self.geraet.reg_lesen(b + SD_CTL);
        self.geraet.reg_schreiben(b + SD_CTL, alt | SD_SRST);
        let uhr = self.geraet.reg_lesen(WALLCLK);
        let mut dulden = 0u32;
        loop {
            if self.geraet.reg_lesen(WALLCLK).wrapping_sub(uhr) >= TICKS_PRO_MS {
                break;
            }
            dulden += 1;
            core::hint::spin_loop();
            if dulden > RESET_BUDGET_MS * 100 {
                break; // taube Wanduhr: nicht draenger werden
            }
        }
        self.geraet.reg_schreiben(b + SD_CTL, alt & !SD_SRST);
        // Format, Laenge, letzter gueltiger BDL-Eintrag, BDL-Zeiger.
        self.geraet.reg_schreiben16(b + SD_FMT, fmt);
        self.geraet.reg_schreiben(b + SD_CBL, PUFFER_B);
        self.geraet.reg_schreiben16(b + SD_LVI, 0);
        let bdl = self.ring + BDL_BASIS;
        self.geraet
            .reg_schreiben(b + SD_BDLPL, (bdl & ADRESSE_KLAR) as u32);
        self.geraet.reg_schreiben(b + SD_BDLPU, (bdl >> 32) as u32);
        // BDL-Eintrag 0: ganze Pufferseite. QEMU liest die Adresse als
        // volles u64 OHNE Bit-0-Maske — dort darf der IOC-Schalter also
        // nicht stehen (sonst beginnt der DMA um ein Byte verschoben);
        // die Flagge gehoert bei QEMU ins Reserverwort bei +12. Auf
        // echter Spec-Hardware gehoert sie in Bit 0 der Adresse — Ross
        // braucht den BCLE-Interrupt nicht (es pollt) und haelt darum
        // beide Lesarten sauber: Adresse rein, Flagge ins Reserverwort.
        self.phys_schreiben_u64(bdl, self.puffer);
        self.phys_schreiben_u32(bdl + 8, PUFFER_B);
        self.phys_schreiben_u32(bdl + 12, BDL_IOC);
        // Positions-Rueckgabe einschuern: der Controller schreibt seinen
        // LPIB in den Positions-Puffer — ein zweiter, unabhaengiger
        // Verzehrsbeweis.
        let pos = self.ring + POS_BASIS;
        self.geraet.reg_schreiben(DPUBASE, (pos >> 32) as u32);
        self.geraet
            .reg_schreiben(DPLBASE, ((pos & ADRESSE_KLAR) as u32) | 1);
        Ok(())
    }

    /// Beide Perioden vorfuellen und RUN hissen. `abfuellen` liefert je
    /// Aufruf genau PERIODE_B Bytes — den Inhalt bestimmt der Kern
    /// (Mischer); das Crate kennt nur die Mechanik.
    pub fn wiedergabe_starten(
        &mut self,
        mut abfuellen: impl FnMut(&mut [u8]),
    ) -> Result<(), crate::Fehler> {
        if self.puffer == 0 {
            self.wiedergabe_ruesten()?;
        }
        let mut periode = [0u8; PERIODE_B as usize];
        for _ in 0..2 {
            abfuellen(&mut periode);
            let stelle = self.puffer + self.schreib_marke % u64::from(PUFFER_B);
            self.phys_schreiben_block(stelle, &periode)?;
            self.schreib_marke += u64::from(PUFFER_B);
        }
        // RUN hissen mit Tag in Bits 23:20 (verifizierte Feldlage).
        let b = self.strom_basis;
        self.geraet
            .reg_schreiben(b + SD_CTL, (u32::from(self.tag) << SD_TAG_SHIFT) | SD_RUN);
        self.laufend = true;
        Ok(())
    }

    /// Ein Pump-Takt: LPIB lesen, Umlaeufe zaehlen, faellige Perioden
    /// nachlegen (Vorsprung des Lesers nie mehr als eine Ringlaenge) und
    /// das Augenblicksbild liefern.
    pub fn pumpe(
        &mut self,
        mut abfuellen: impl FnMut(&mut [u8]),
    ) -> Result<Verbrauch, crate::Fehler> {
        if !self.laufend {
            return Err(crate::Fehler::GeraetAntwortetNicht("kein Strom laeuft"));
        }
        let lpib = self.geraet.reg_lesen(self.strom_basis + SD_LPIB);
        let gesamt = self.gesamt_verzehr(lpib);
        // Zwei Perioden Vorsprung halten — gedeckelt: ein Spaet-Geraet
        // mit unsinnigem LPIB darf den Takt nicht in Millionen Runden
        // ersticken. Wer ueber acht Perioden nachlaeuft, ist kaputt.
        let mut fristen = 0u8;
        while self.schreib_marke < gesamt + u64::from(PERIODE_B) * 2 {
            fristen += 1;
            if fristen > 8 {
                return Err(crate::Fehler::GeraetAntwortetNicht(
                    "Nachlauf ueber acht Perioden",
                ));
            }
            let stelle = self.puffer + self.schreib_marke % u64::from(PUFFER_B);
            let mut periode = [0u8; PERIODE_B as usize];
            abfuellen(&mut periode);
            self.phys_schreiben_block(stelle, &periode)?;
            self.schreib_marke += u64::from(PERIODE_B);
        }
        let position =
            self.phys_lesen_u32(self.ring + POS_BASIS + u64::from(self.strom_ordinal) * 8);
        Ok(Verbrauch {
            lpib,
            position,
            umlaeufe: self.umlauf,
            geschrieben: self.schreib_marke,
        })
    }

    /// Stopp: RUN senken (QEMU verwirft dann den Timer, echt die Fifos).
    pub fn wiedergabe_stoppen(&mut self) {
        if self.laufend {
            let b = self.strom_basis;
            self.geraet
                .reg_schreiben(b + SD_CTL, u32::from(self.tag) << SD_TAG_SHIFT);
            self.laufend = false;
        }
    }

    /// Die 24-MHz-Wanduhr (Beweis-Kontinuierlichkeit).
    #[must_use]
    pub fn wanduhr(&mut self) -> u32 {
        self.geraet.reg_lesen(WALLCLK)
    }

    /// Der rohe Griff auf die Naht — fuer den Kern (Rohregister-Nachschau
    /// im Boot-Protokoll) und fuer die Goldtests am Mock.
    pub fn kuppe(&mut self) -> &mut G {
        &mut self.geraet
    }

    /// Geraet zurueckgeben (Verbrauchte Ringseite bleibt beim Geraet) —
    /// fuer Mehrfach-Anschaltungen im selben Durchlauf.
    pub fn geraet_zurueck(self) -> G {
        self.geraet
    }

    /// Gesammtverbrauch aus LPIB-Kette: ein Rueckgang gilt als Umlauf.
    /// Mehrfaches Lesen desselben Wertes ist folgenlos (idempotent).
    fn gesamt_verzehr(&mut self, lpib: u32) -> u64 {
        if lpib < self.lpib_letzter {
            self.umlauf += 1;
        }
        self.lpib_letzter = lpib;
        u64::from(self.umlauf) * u64::from(PUFFER_B) + u64::from(lpib)
    }
}

// ——— kleine physische Helfer (Little-Endian, ueber die Naht) ———
impl<G: Geraet> Steuerwerk<G> {
    fn phys_lesen_u32(&mut self, adr: u64) -> u32 {
        let mut b = [0u8; 4];
        self.geraet.phys_lesen(adr, &mut b);
        u32::from_le_bytes(b)
    }
    fn phys_schreiben_u32(&mut self, adr: u64, wert: u32) {
        self.geraet.phys_schreiben(adr, &wert.to_le_bytes());
    }
    fn phys_schreiben_u64(&mut self, adr: u64, wert: u64) {
        self.geraet.phys_schreiben(adr, &wert.to_le_bytes());
    }
    fn phys_schreiben_block(&mut self, adr: u64, quelle: &[u8]) -> Result<(), crate::Fehler> {
        if quelle.len() > PUFFER_B as usize {
            return Err(crate::Fehler::GeraetAntwortetNicht("Block zu lang"));
        }
        self.geraet.phys_schreiben(adr, quelle);
        Ok(())
    }
}
