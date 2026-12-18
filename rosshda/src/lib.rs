//! Ross Audio-Gerät (M2-14): Treiber für den Intel-HDA-Controller
//! (High Definition Audio, auch „Azalia") — reine `no_std`-Logik auf einer
//! einzigen Naht ([`treiber::Geraet`]), damit der ganze Pfad host-getestet
//! ist (gegen einen Mock, der die QEMU-Halbleiter-Emsigkeit Zeile für Zeile
//! nachbaut) BEVOR echtes Silizium angeredet wird.
//!
//! Jede Registerzahl und jedes Bitfeld in diesem Crate ist gegen
//! unabhängige Quellen verifiziert (die Lektion aus docs/07 — eine
//! Spec-Erinnerung gilt nicht als Beweis):
//!
//! 1. QEMU `hw/audio/intel-hda-defs.h`, `intel-hda.c`, `hda-codec.c`,
//!    `hda-codec-common.h` — die Emulation, gegen die Ross boot-beweist.
//! 2. FreeBSD `sys/dev/sound/pci/hda/hdac_reg.h`, `hda_reg.h`, `hdac.c` —
//!    ein echter, auf Hardware bewährter Treiber.
//! 3. Die QEMU-Header tragen den Vermerk „from linux/sound/pci/hda" — sie
//!    stammen wortgleich aus dem Linux-Treiber, der seit 20 Jahren auf
//!    echter Klang-Hardware läuft.
//!
//! Bewusste Grenzen (M2; jede Abweichung wirft einen benannten [`Fehler`],
//! niemals Stillschweigen):
//!
//! - **Ein Weg, synchron, ein Strom.** Genau ein Verb fliegt über CORB/RIRB,
//!   der Treiber schickt und pollt (kein IRQ — der Poll-Pfad ist der
//!   Beweis-Pfad). Genau ein Wiedergabestream, keine Aufnahme.
//! - **Kein Mixer, keine Features.** EAPD, Amp-Gain, jack-sensing und
//!   unsolicited Traffic bleiben später (M3-Audio-Port). Ross schaltet nur
//!   ein: Funktion finden, DAC + Pin anbinden, DMA rolzen lassen.
//! - **Harte Grenzen überall:** Poll-Budgets gegen tote Controller,
//!   Zeiger nur maskiert (`& 0xff`), Adressen und Längen mit
//!   `checked`-Arithmetik, Widget-Zahlen gedeckelt.
//!
//! Verifizierte Fundstücke, die eine „Spec-Erinnerung" widerlegt hatte
//! (deshalb hier festgehalten):
//!
//! - Das **Stream-Tag** sitzt in SD_CTL **Bits 23:20** (QEMU `>> 20`,
//!   FreeBSD `HDAC_SDCTL2_STRM_SHIFT 4`) — nicht in Bits 31:24.
//! - **CORB Run ist Bit 1** des CORBCTL (QEMU, FreeBSD, Linux-Header
//!   einig; Bit 0 ist CMEIE — auf der echten Spec-Welt zusätzlich der
//!   selbstlöschende CLR-Impuls, deshalb schreibt Ross beide Bits).
//! - Die **GCAP-Felder ISS/OSS sind rohe Anzahlen** (QEMU meldet 0x4401 =
//!   4/4 und legt die Ausgaenge bei `0x80 + iss*0x20` ab; FreeBSDs
//!   `_HDAC_OSDOFFSET` rechnet exakt so).
//! - Das **Eingangs-/Ausgangs-Zaehltor** (RIRB-Antworten pro CORB-Schub)
//!   liegt bei QEMU/Linux auf Offset **0x5A** (RINTCNT), nicht 0x5E.
//! - Das **FORMAT-Wort** folgt der QEMU-/Linux-Auslegung (Taeste unten,
//!   [`verb::format_wort`]); fuer echtes Silizium mit Intel-Spec-Layout
//!   ist nur die Konstante anzufassen, nicht die Maschine.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod regs;
pub mod treiber;
pub mod verb;

/// Jede Abweichung vom erwarteten Hergang hat einen Namen. Der Kern
/// meldet sie dem Boot-Protokoll; nichts wird verschluckt.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Fehler {
    /// Eine Register- oder Speicherzone war nicht ansprechbar.
    GeraetAntwortetNicht(&'static str),
    /// Der Poll-Budget lief aus, ohne dass das Gerät tat, was es soll.
    AntwortAusbleibt(&'static str),
    /// Kein einziger Audio-Codec geantwortet (leere Bus-Leitung?).
    KeinCodec,
    /// Kein Audio-Funktionsblock unterhalb der Wurzel gefunden.
    KeineAudioFunktion,
    /// Die Funktion hat kein Audio-Output-Widget (DAC) — nichts abspielbar.
    KeinAusgabeWidget,
    /// Der Codec merkte sich das Stream-Tag nicht (Bits 23:20 verloren).
    KonvektionFalsch { erwartet: u32, gefunden: u32 },
    /// Die Pin-Schalttafel zeigte nach dem Einschalten nicht `OUT_EN`.
    NadelSchaltetNicht { erwartet: u32, gefunden: u32 },
    /// Der Controller lieferte eine unerwartete (unaufgeforderte) Antwort.
    UnerbeteneAntwort { cad: u8 },
    /// RIRB-Überlauf: Antworten landeten schneller als der Leser.
    Ringueberlauf,
    /// Der Reset des Steuerwerks wollte nicht einrasten.
    ResetVerpufft,
}
