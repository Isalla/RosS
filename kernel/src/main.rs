//! Ross-Kernel M0 — UEFI-Einstieg im 64-Bit-Long-Mode (docs/00-zielbild-de.md §1/§2).
//!
//! M0-Ziel erreicht: Der Kernel wird als `ross-kernel.efi` vom UEFI-Firmware-
//! Loader gestartet (Long Mode, 64-Bit-only wie in §14 festgelegt — kein
//! Trampolin), meldet sich auf der Konsole und setzt seinen Banner-Bildschirm
//! auf den GOP-Framebuffer. Interrupts und erster Task folgen als Nächstes.
//!
//! Bauen (isolierte .tools-Toolchain):
//! ```sh
//! cargo build --release --target x86_64-unknown-uefi -p ross-kernel --features efi
//! ```

#![cfg_attr(not(test), no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

#[cfg(target_os = "uefi")]
extern crate alloc;

#[cfg(target_os = "uefi")]
mod efi {
    use alloc::vec;
    use uefi::entry;
    use uefi::prelude::*;
    use uefi::proto::console::gop::{BltOp, BltPixel, BltRegion, GraphicsOutput};

    /// M14-2: das Ereignisjournal des Kernels — eine einzige, im RAM lebende
    /// [`Journal`]-Instanz. Die Fundstellen speisen sie (V1 abgewiesene
    /// Paket-Signatur, V7 Gast-Ausstieg/EPT), die NVMe-State-Partition
    /// persistiert sie über den Neustart, und am Boot-Ende berichtet sie auf
    /// der Konsole mit Verkettungsstatus.
    ///
    /// Der Zugriff folgt dem Muster von `ROSS_TON`: ein geleakter Zeiger auf
    /// einen geleakten Kasten. Die Boot-Services-Phase ist eindrahtig; die
    /// Einspeiser rufen sich nicht gegenseitig rekursiv auf, darum entsteht
    /// kein zweiter gleichzeitiger Zugriff. Fail-closed: ohne initiiertes
    /// Journal tun die Meldefunktionen nichts — kein Panic, und der Aufrufer
    /// meldet den Fund ohnehin schon auf der Konsole.
    mod journal {
        use alloc::boxed::Box;
        use alloc::string::String;
        use core::ptr;
        use rossblk::BlockDevice;
        use rossjournal::ablage;
        use rossjournal::akte;
        use rossjournal::{Art, Bruch, Bruchgrund, Journal, Pruefung, Quelle};
        use uefi::proto::console::text::Key;
        use uefi::table::{Boot, SystemTable};

        /// Abstand des Journal- Headers vom Anfang der State-Partition: die
        /// LBAs 0 (Bootzustand), 1 (Kontentop) und 2 (Sperren) sind vergeben —
        /// das Journal beginnt bei 3 und darf nie unter diese Grundzahl oder
        /// über das Partitionsende hinaus schreiben (fail-closed im Überzug).
        pub const JOURNAL_ABSTAND: u64 = 3;

        /// Ring-Kapazität in Sätzen (à 256 Byte ⇒ 16 KiB). Die tatsächliche
        /// Schreibmenge hängt nur von der Zahl echter Funde ab, nie von der
        /// Kappe; die Scheiben-Naht begrenzt zudem an der Partitionsobergrenze.
        pub const KAP: usize = 64;

        static mut JOURNAL: *mut Journal = ptr::null_mut();

        /// Legt das Journal an — einmalig, vor jeder Einspeisung.
        pub fn einrichten() {
            unsafe {
                if JOURNAL.is_null() {
                    JOURNAL = Box::leak(Box::new(Journal::neu(KAP)));
                }
            }
        }

        /// Übergibt ein beim Boot von der Scheibe geladenes Journal an die
        /// globale Instanz (ersetzt das frische, leere).
        pub fn uebernehme(neu: Journal) {
            unsafe {
                JOURNAL = Box::leak(Box::new(neu));
            }
        }

        /// Schreibender Zugriff auf das globale Journal — `None` ohne Anlage.
        fn zugriff() -> Option<&'static mut Journal> {
            unsafe {
                if JOURNAL.is_null() {
                    None
                } else {
                    Some(&mut *JOURNAL)
                }
            }
        }

        /// Lesen der globalen Instanz (Persistenz, Bericht).
        pub fn anblick() -> Option<&'static Journal> {
            unsafe {
                if JOURNAL.is_null() {
                    None
                } else {
                    Some(&*JOURNAL)
                }
            }
        }

        /// **V1:** meldet eine abgewiesene Paket-Signatur (Quelle `RossPaket`).
        pub fn melde_signatur(grund: &str) {
            if let Some(j) = zugriff() {
                j.melde_signatur_abgewiesen(Quelle::RossPaket, grund.as_bytes(), None);
            }
        }

        /// **M16-1:** meldet einen Sturm des Änderungswächters oder eine
        /// benannte Wächter-Absage (Quelle `RossBlk`, Art `LoeschMuster`).
        /// S-3: jeder Fehlweg bleibt im Journal spürbar (docs/34 §13-Tor 4).
        pub fn melde_sturm(grund: &str) {
            if let Some(j) = zugriff() {
                j.melde_loeschmuster(Quelle::RossBlk, grund.as_bytes(), None);
            }
        }

        /// **M16-2:** meldet ein Wort des Köderfelds — Legen, Antreffen,
        /// Hemmung (Quelle `RossBlk`, Art `KoederTreffer`). §13-Tor 5: jede
        /// Köder-Aktion steht im Journal, Meldung ist Beweismittel; der
        /// Rückgabewert ist die Folge des Satzes (`None` = nicht geschrieben).
        pub fn melde_koederfeld(meldung: &str) -> Option<u64> {
            let j = zugriff()?;
            j.melde_koederfeld(Quelle::RossBlk, meldung.as_bytes(), None)
        }

        /// **M16-3/V8:** die Muster-Zusammenschau des aktuellen Fensters —
        /// trägt das Fenster mindestens [`GRUPPEN_MIN`](rossjournal::muster::GRUPPEN_MIN)
        /// verschiedene Fund-Gruppen, kommt genau ein Muster zurück. Der
        /// Report selbst zählt nie mit (kein Eigenfeuer); Arten außerhalb der
        /// drei Gruppen werden nicht gedeutet (§17).
        pub fn muster_erfassen() -> Option<rossjournal::muster::Muster> {
            anblick().and_then(|j| rossjournal::muster::betrachte(j.fenster()))
        }

        /// **M16-3/V8:** schreibt den Muster-Report als genau einen Satz in
        /// das globale Journal — Quelle ist Mappe/Wächter wie bei Sturm und
        /// Köderfeld. `None` = kein Schreibpfad; dann bleibt die Zusammenfassung
        /// unausgesprochen und wird benannt (S-3).
        pub fn muster_melden(muster: &rossjournal::muster::Muster) -> Option<u64> {
            let j = zugriff()?;
            j.muster_satz(Quelle::RossBlk, muster, None)
        }

        /// **M21-2:** meldet ein Tafel-Ereignis — vollzogener Wechsel oder
        /// benannte Absage (S-3: jede Vertrauensänderung bleibt spürbar).
        pub fn melde_tafel(grund: &str) {
            if let Some(j) = zugriff() {
                j.melde_tafel_wechsel(Quelle::RossAnker, grund.as_bytes(), None);
            }
        }

        /// **M21-2-C:** meldet die Entscheidung der Gegenprüfung — Zählung wie
        /// Absage (S-3: auch dieser Fehlweg bleibt spürbar). Sie nutzt den
        /// Beglaubigungs-Kanal: eine Urkunden-Zählung ist eine Entscheidung
        /// über die Glaubwürdigkeit eines Pakets, wie die Signatur selbst.
        pub fn melde_gegenpruefung(grund: &str) {
            if let Some(j) = zugriff() {
                j.melde_signatur_abgewiesen(Quelle::RossPaket, grund.as_bytes(), None);
            }
        }

        /// **V3 (M15-2):** meldet die Absage der Ausführungspforte — ein Start,
        /// dem die Beglaubigung fehlte (`Art::FremdeQuelle`). Nur
        /// Vertrauenssachen laufen hierhin (docs/33): Struktur- und
        /// Zweckmangel sind kein fremde-Quelle-Fund und bleiben im
        /// Absagen-Kanal von [`Self::melde_signatur`]. Der Vollzug (eine
        /// Freigabe) ist kein Fehlweg und wird nicht gemeldet.
        pub fn melde_start(grund: &str) {
            if let Some(j) = zugriff() {
                j.melde_fremde_quelle(Quelle::RossPaket, grund.as_bytes(), None);
            }
        }

        /// **M21-2-D:** meldet die verweigerte Akten-Ausfertigung (S-3: jeder
        /// Fehlweg benannt). Quelle ist das Journal selbst: die Akte
        /// beglaubigt die Kette, nicht ein Paket; der Vollzug ist kein Fehlweg
        /// und wird nicht gemeldet.
        pub fn melde_akte(grund: &str) {
            if let Some(j) = zugriff() {
                j.melde_signatur_abgewiesen(Quelle::RossJournal, grund.as_bytes(), None);
            }
        }

        /// **V7:** meldet einen Gast-Ausstieg, falls sein Grund ein Fund ist
        /// (EPT-Verletzung); jeder andere Grund schreibt nichts (§17).
        pub fn melde_gast(grund: u32, gast_gpe: u64) {
            if let Some(j) = zugriff() {
                j.melde_gastausstieg(grund, gast_gpe, None);
            }
        }

        // ——— Persistenz auf der NVMe-State-Partition ———

        /// Das gemerkte Schreibgerät (Boot-Services-Zeiger, gültig bis
        /// ExitBootServices) samt Journal-Grund-LBA und harter Obergrenze.
        static mut SCHEIBE: Option<*mut dyn BlockDevice> = None;
        static mut BASIS_LBA: u64 = 0;
        static mut OBER_LBA: u64 = 0;

        /// Der schmale [`ablage::Scheibe`]-Überzug über Ross' [`BlockDevice`].
        /// Er erzwingt fail-closed die Grenzen des Journalgebiets: kein Zugriff
        /// unter `basis` und keiner über `letzte` (exklusiv) — so fasst das
        /// Journal nie die vergebenen Grund-LBAs (Bootzustand/Konto/Sperren)
        /// noch eine Nachbar-Partition an (§17).
        struct Ueberzug<'a> {
            gerat: &'a mut dyn BlockDevice,
            basis: u64,
            letzte: u64,
        }

        impl ablage::Scheibe for Ueberzug<'_> {
            fn lies(&self, anfang: u64, out: &mut [u8]) -> bool {
                self.enthaelt(anfang, out.len()) && self.gerat.read_blocks(anfang, out).is_ok()
            }
            fn schreibe(&mut self, anfang: u64, daten: &[u8]) -> bool {
                self.enthaelt(anfang, daten.len()) && self.gerat.write_blocks(anfang, daten).is_ok()
            }
        }

        impl Ueberzug<'_> {
            /// Blockgröße und Bereichshalt — jede Abweichung `false` (fail-closed).
            fn enthaelt(&self, anfang: u64, byte_len: usize) -> bool {
                if self.gerat.block_size() != ablage::LBA_BYTES
                    || byte_len == 0
                    || !byte_len.is_multiple_of(ablage::LBA_BYTES)
                    || anfang < self.basis
                {
                    return false;
                }
                let lbas = (byte_len / ablage::LBA_BYTES) as u64;
                match anfang.checked_add(lbas) {
                    Some(hier) => hier <= self.letzte,
                    None => false,
                }
            }
        }

        /// Nimmt eine NVMe-Scheibe mit Ross-Layout und State-Rolle als
        /// Journal-Speicher in Dienst: liest den Vorläufer vom letzten Boot und
        /// merkt sich das Gerät samt Journal-Fenster zum Sichern am Boot-Ende.
        /// Ohne Ross-Layout oder ohne State-Rolle bleibt alles beim RAM-Journal.
        ///
        /// Die Kappe `'static` am Zeiger ist dieselbe bewusste Annahme wie bei
        /// `ROSS_TON`: Die Boot-Services-Tabelle und das PciIo-Protokoll gelten
        /// bis `ExitBootServices`; das Sichern geschieht zuvor.
        pub fn biete_scheibe_an(platte: &'static mut dyn BlockDevice, vid: &str) {
            let Some(karte) = super::disks::rollenkarte(platte) else {
                return;
            };
            let (Some(basis), Some(letzte)) = (karte.state, karte.state_letzte) else {
                return;
            };
            let basis_lba = basis.saturating_add(JOURNAL_ABSTAND);
            let ober_lba = letzte.saturating_add(1); // letzte inklusiv → exklusiv
            if ober_lba <= basis_lba {
                return; // kein Platz hinter Bootzustand/Konto/Sperren
            }
            unsafe {
                // Vorläufer lesen und übernehmen (nur wenn die Scheibe einen meldet).
                {
                    let ue = Ueberzug {
                        gerat: &mut *platte,
                        basis: basis_lba,
                        letzte: ober_lba,
                    };
                    let (vorlaufer, kopf) = ablage::laden(&ue, basis_lba, KAP);
                    if let Some(k) = kopf {
                        // Cross-Boot-Integrität: der wiedererlangte Ring muss
                        // genau dem Kopf entsprechen, den die Scheibe meldet —
                        // sonst ist er abgeschnitten oder zurückgedreht.
                        let ganz = matches!(vorlaufer.pruefen_gegen(k), Pruefung::Ok { .. });
                        uebernehme(vorlaufer);
                        uefi::println!(
                            "Journal ({vid}): Vorläufer von der Scheibe — {} Satz/Sätze, seq {} ({}).",
                            anblick().map_or(0, |j| j.len()),
                            k.seq,
                            if ganz { "Kopf bestätigt" } else { "Kopf abweichend" }
                        );
                    }
                }
                // Gerät zum Sichern am Boot-Ende merken.
                SCHEIBE = Some(platte as *mut dyn BlockDevice);
                BASIS_LBA = basis_lba;
                OBER_LBA = ober_lba;
            }
        }

        /// Sichert das Journal auf die gemerkte Scheibe und bestätigt durch
        /// Rücklesung. Ohne gemerkte Scheibe (kein NVMe) bleibt es im RAM — das
        /// ist kein Fehler, nur keine Persistenz über den Neustart.
        pub fn sichere_auf_scheibe() {
            unsafe {
                let Some(gerat_raw) = SCHEIBE else {
                    uefi::println!("Journal: keine Scheibe gemerkt — persistiert nur im RAM.");
                    return;
                };
                let Some(j) = anblick() else {
                    return;
                };
                let anzahl = j.len();
                let seq = j.kopf().map_or(0, |k| k.seq);
                let mut ue = Ueberzug {
                    gerat: &mut *gerat_raw,
                    basis: BASIS_LBA,
                    letzte: OBER_LBA,
                };
                match ablage::sichere(&mut ue, BASIS_LBA, j) {
                    Ok(()) => match ablage::laden(&ue, BASIS_LBA, KAP) {
                        (zurueck, _)
                            if zurueck.len() == anzahl
                                && zurueck.kopf().map_or(0, |k| k.seq) == seq =>
                        {
                            uefi::println!(
                                "Journal: auf Scheibe gesichert — {} Satz/Sätze, seq {} (Rücklesung ok).",
                                anzahl, seq
                            );
                        }
                        (zurueck, _) => uefi::println!(
                            "Journal: geschrieben, Rücklesung weicht ab ({} statt {} Sätze).",
                            zurueck.len(),
                            anzahl
                        ),
                    },
                    Err(f) => uefi::println!(
                        "Journal: Scheiben-Sicherung fehlgeschlagen — {f:?} (RAM bleibt)."
                    ),
                }
            }
        }

        /// Das Journal-Gerät und den **Anfang** seiner State-Partition — für
        /// das Tafel-Gebiet „direkt neben dem Journal“ (docs/39, M21-2-B).
        /// Ohne Gerät in Dienst (kein NVMe, keine State-Rolle) ⇒ `None`.
        pub fn tafel_scheibe() -> Option<(&'static mut dyn BlockDevice, u64)> {
            unsafe {
                let gerat = SCHEIBE?;
                if BASIS_LBA <= JOURNAL_ABSTAND {
                    return None; // kein Fenster geoeffnet — keine Basis zu haben
                }
                Some((&mut *gerat, BASIS_LBA - JOURNAL_ABSTAND))
            }
        }

        /// Kurzname einerfund-Art für den Serien-Report (reines ASCII).
        fn art_kurz(art: Art) -> &'static str {
            match art {
                Art::EptVerletzung => "EPT",
                Art::SignaturAbgewiesen => "Signatur",
                Art::FremdeQuelle => "fremde Quelle",
                Art::LoeschMuster => "Loeschmuster",
                Art::KoederTreffer => "Koederfeld",
                Art::Musterbericht => "Muster",
                Art::JournalNot => "JournalNot",
                Art::Systemstart => "Systemstart",
                Art::TafelWechsel => "Tafel",
                _ => "Sonstiges",
            }
        }

        /// Die im Fenster vertretenen Fund-Arten, je einmal, in Reihenfolge.
        fn arten_wort(j: &Journal) -> String {
            let mut out = String::new();
            for s in j.fenster() {
                let k = art_kurz(s.art);
                if !out.contains(k) {
                    if !out.is_empty() {
                        out.push_str(", ");
                    }
                    out.push_str(k);
                }
            }
            out
        }

        /// Der Serien-Report (M14-2): Zahl der Sätze und Status der INNEREN
        /// Kette über die ganze Folge (geladener Vorläufer + neue Sätze). Immer
        /// eine Zeile, auch bei null Einträgen.
        pub fn bericht() {
            let Some(j) = anblick() else {
                uefi::println!("Journal: nicht eingerichtet — kein Bericht.");
                return;
            };
            let n = j.len();
            // Der End-Report prüft die INNERE Kette der ganzen Folge (geladener
            // Vorläufer + neu gespeiste Sätze). Der Abgleich mit dem persistierten
            // Kopf geschieht am Ladezeitpunkt (`biete_scheibe_an`), bevor neue
            // Sätze den Kopf weiterdrehen — hier wäre er ein Fehlvergleich.
            let pruefung = j.pruefen();
            let (status, gebrochen) = match pruefung {
                Pruefung::Ok { .. } => ("ok", false),
                Pruefung::Bruch(b) => (wort_bruch(b), true),
            };
            let arten = arten_wort(j);
            uefi::println!(
                "Journal: {} Eintrag(e) — Verkettung {} ({}).",
                n,
                status,
                if arten.is_empty() {
                    "keine Funde"
                } else {
                    &arten
                }
            );
            if gebrochen {
                uefi::println!("Journal: FEHLWEG — die Kette ist gebrochen, nie stillschweigend.");
            }
        }

        fn wort_bruch(b: Bruch) -> &'static str {
            match b.grund {
                Bruchgrund::FortGefaelscht => "Fort gefaelscht",
                Bruchgrund::Verkettung => "Verkettung riss",
                Bruchgrund::Luecke => "Luecke",
                Bruchgrund::GenesisFalsch => "Genesis falsch",
                Bruchgrund::KeinSatz => "kein gueltiger Satz",
                Bruchgrund::KopfVerloren => "Kopf verloren",
            }
        }

        // ——— M14-3: signierter Akten-Export — nur auf ausdrücklichen Befehl ———

        /// Zeitspanne (ms), die am Boot-Ende auf eine Export-Taste gewartet
        /// wird. Niemand antwortet ⇒ nichts geschieht (S-5: Befehl ist keine
        /// Vermutung, und Schweigen ist keiner).
        const AKTE_WARTEZEIT_MS: u64 = 8_000;

        /// **M14-3 (S-5/V5):** Die signierte Akte auf Verlangen — niemals als
        /// Dienst. Gibt es ein erklärtes Akte-Medium (Seriennummer ohne Ross-
        /// Layout, siehe [`super::nvme`]), fragt dieser Schritt am Boot-Ende
        /// an der Konsole; **nur der Tastendruck `E`** legt die aktuelle Akte
        /// (Kette + bescheinigter Kopf + Ed25519 über dieselbe M13-Wurzel) auf
        /// das Medium. Ohne Medium, ohne Taste und bei jeder anderen Taste
        /// bleibt jedes Byte liegen, wo es ist — die Wehr ist der Punkt.
        pub fn akte_auf_befehl(st: &mut SystemTable<Boot>) {
            if !super::nvme::wechsel_vorhanden() {
                return; // kein Akte-Medium: nichts zu fragen, nichts zu schreiben.
            }
            uefi::println!("Akte: Medium bereit — Taste E fuer signierten Export der Beweiskette.");
            match taste_warten(st, AKTE_WARTEZEIT_MS) {
                None => uefi::println!("Akte: keine Taste — Export unterbleibt (nur auf Befehl)."),
                Some('e') | Some('E') => exportieren(),
                Some(c) => {
                    uefi::println!(
                        "Akte: Taste '{c}' ist nicht der Exportbefehl — Export unterbleibt."
                    )
                }
            }
        }

        /// Pollt die Konsole bis `budget_ms` auf eine druckbare Taste (10-ms-
        /// Schritt wie an der Anschlagtafel). Keine Taste ⇒ `None` nach Frist.
        pub fn taste_warten(st: &mut SystemTable<Boot>, budget_ms: u64) -> Option<char> {
            let mut verstrichen: u64 = 0;
            while verstrichen < budget_ms {
                // Ross' eigene USB-Tastatur (M18-2): gebunden ist sie
                // maßgeblich — dann wird ConIn nicht gelesen, keine
                // Vermischung. Endet ihr Pfad, meldet `usbhid` das benannt
                // und die nächsten Runden fragen den ConIn-Fallback.
                if super::usbhid::bereit() {
                    if let Some(c) = super::usbhid::taste(false) {
                        return Some(c);
                    }
                    st.boot_services().stall(10_000);
                    verstrichen += 10;
                    continue;
                }
                // Die Taste zuerst als Wert (Key ist Copy) — danach ist `st`
                // wieder frei für den Stall.
                let taste = match st.stdin().read_key() {
                    Ok(Some(Key::Printable(c))) => Some(c),
                    _ => None,
                };
                if let Some(c) = taste {
                    return char::from_u32(u16::from(c) as u32);
                }
                st.boot_services().stall(10_000);
                verstrichen += 10;
            }
            None
        }

        /// Ist der Akten-Export befugt? **M21-2-D:** Die Geltung verleiht die
        /// aktive Tafel — der Schluessel des Akten-Signierers muss als
        /// gültiger `akte`-Anker auf ihr stehen (`gaeltiger_anker`,
        /// fail-closed). Damit ist die Befugnis wechselbar und sperrbar wie
        /// jedes andere Vertrauen; die Quelltext-Konstante `BEWEIS_GEHEIM_ANLAGE`
        /// ist nur noch der Schlüssel-Speicher des Platzhalters (Verwahrung:
        /// offene Punkte in `docs/32`/`docs/39`), nicht mehr der Sitz der Geltung.
        fn akte_befugt() -> Result<(), &'static str> {
            let grund = match super::nvme::wurzel_bytes() {
                None => "keine gueltige Anker-Tafel — niemand beglaubigt den Export",
                Some(wurzel) => match rossanker::tafel::lese_tafel(wurzel) {
                    Err(_) => "Anker-Tafel unlesbar — niemand beglaubigt den Export",
                    Ok(t) => {
                        if t.gaeltiger_anker(
                            &akte::anker_der_anlage(),
                            rossanker::Zweck::Akte,
                            None,
                        ) {
                            return Ok(());
                        }
                        "kein gueltiger akte-Anker in der Tafel"
                    }
                },
            };
            Err(grund)
        }

        /// Die Akte wird erzeugt ([`akte::exportiere`] ist rein — kein I/O) und
        /// erst hier geschrieben, ausschließlich nachdem die Frage mit `E`
        /// beantwortet wurde **und** die aktive Tafel den Signierer als
        /// `akte`-Anker führt (M21-2-D). Rücklesung bestätigt; Abweichung
        /// bleibt benannt.
        fn exportieren() {
            if let Err(grund) = akte_befugt() {
                super::journal::melde_akte(grund);
                // S-3: der Fehlweg muss diesen Boot überleben — die reguläre
                // Journal-Sicherung liegt vor der Akte-Frage, also sichert
                // sich die Verweigerung hier selbst, noch vor der Konsole-
                // Meldung (wenn der Marker erscheint, steht alles auf Scheibe).
                sichere_auf_scheibe();
                uefi::println!("Akte: {grund} — Export verweigert (fail-closed).");
                return;
            }
            let Some(j) = anblick() else {
                uefi::println!("Akte: kein Journal — nichts zu exportieren.");
                return;
            };
            let bytes = akte::exportiere(j, &akte::BEWEIS_GEHEIM_ANLAGE);
            match super::nvme::akte_schreiben(&bytes) {
                Ok(()) => uefi::println!(
                    "Akte: signiert und exportiert — {} Byte, seq {} (Ruecklesung ok).",
                    bytes.len(),
                    j.kopf().map_or(0, |k| k.seq)
                ),
                Err(grund) => uefi::println!("Akte: Export gescheitert — {grund}."),
            }
        }
    }

    /// Vom UEFI-Firmware-Loader aufgerufen — bereits im Long Mode (64-Bit).
    #[entry]
    fn efi_main(_image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
        let mut st = system_table;
        if uefi::helpers::init(&mut st).is_err() {
            // Ohne init koennen wir weder println! noch Boot-Services sicher
            // nutzen — still zurückgeben, der Bootloader (§8) faellt auf Slot B.
            return Status::UNSUPPORTED;
        }

        uefi::println!("Ross kernel M0 — Long Mode erreicht.");
        uefi::println!("Ross = Rust open source System (GPL-3.0)");

        // M14-2: das Ereignisjournal bekommt seine RAM-Instanz, bevor der
        // erste Fund fällt. Die NVMe-State-Partition wird es im weiteren
        // Boot mit dem Stand des letzten Boot füllen (siehe nvme_suche).
        journal::einrichten();

        // M17 (docs/35): Geraete-Schau vor dem ersten Treiber — Inventar
        // zuerst, Verhalten spaeter. Der Report geht auf Konsole und
        // Seriellog; die Aufnahme legt die Bootsentscheidung ab, von der an
        // alle Treiber fragen (M17-2) — keiner deutet mehr selbst Klasse
        // oder Kennung.
        inventar::aufnahme(&st);

        // Feuerprobe des Modul-Mechanismus auf diesem Target (dieselbe
        // Routine wie im Host-Test): no_std + alloc durch echten Code.
        let mechanismus_ok = match ross_kernel::mechanism_selftest() {
            Ok(teile) => {
                uefi::println!("Modul-Mechanismus: Selbsttest OK ({teile}).");
                true
            }
            Err(fehler) => {
                uefi::println!("Modul-Mechanismus: SELBSTTEST FEHLER: {fehler}");
                false
            }
        };

        // Feuerprobe der Blockebene (GPT + Slot-Plan + Read-only-Root) —
        // dieselbe Routine wie im Host-Test.
        let speicher_ok = match ross_kernel::storage_selftest() {
            Ok(teile) => {
                uefi::println!("Speicher/GPT: Selbsttest OK ({teile}).");
                true
            }
            Err(fehler) => {
                uefi::println!("Speicher/GPT: SELBSTTEST FEHLER: {fehler}");
                false
            }
        };
        // M18-1-Beweis: Ross' eigener AHCI-Weg liest ein und dieselbe Datei
        // wie der UEFI-BlockIO-Pfad — nur identische SHA-256 lassen den
        // Treiber durch (docs/36). Der Controller wird dafuer ab- und nach
        // dem Beweis wieder angebunden; Fund, Fehlschlag und Abbruch werden
        // benannt, der Boot kippt nie. Die Reihenfolge ist Pflicht: die
        // Abmeldung entwertet alle BlockIO-Handles, die platten_suche
        // gesammelt haette — also Beweis erst, Plattenbilder danach.
        ahci::beweis(st.boot_services());
        // Realitaetsanschluss: die BlockIO-Geraete der Firmware durch die
        // echte rossblk-Ebene lesen — wer seine Platten nicht kennt, bootet
        // kein Systembild. Fund wie Nicht-Fund werden gemeldet; beides ist
        // fuer diesen Boot-Zustand okay (die ESP ist ein nacktes FAT-Volumen,
        // eine Ross-Platte traegt Root A/B + Scratch).
        disks::platten_suche(st.boot_services());
        // Ross' eigener NVMe-Weg (M2-10): PCI-Suche per PciIo, dann spricht
        // der rossnvme-Treiber den Controller selbst — Register, Ringe,
        // PRPs. Fund und Fehlschlag werden benannt; der Boot kippt nicht.
        nvme::nvme_suche(st.boot_services());
        // M21-2-B: Die Vertrauenswurzel entscheidet, bevor das erste fremde
        // Byte geprüft wird: Tafel-Stand von der State-Partition laden, dann
        // die Wechsel-Pforte fragen (nur bei vorbereitetem Kandidaten auf dem
        // Wechselmedium — nur Taste `T` wechselt), erst dann laufen die
        // A/B-Bahnen gegen die so bestimmte aktive Wurzel.
        nvme::tafel_stand_laden();
        nvme::tafel_pforte(&mut st);
        nvme::bahnen_abarbeiten();
        // Ross' eigener Audio-Weg (M2-14): HDA-Controller per PciIo suchen,
        // dann spricht der rosshda-Treiber Controller und Codec selbst —
        // Verb-Ring, Aufzaehlung, Wiedergabe-DMA. Fund wie Fehlschlag
        // werden benannt; der Boot kippt nicht.
        hda::hda_suche(st.boot_services());
        // §9 zuerst: die Modulsperrliste liegt auf der State-Partition und
        // gilt, bevor der erste Treiber anfaengt — was auf ihr steht, startet
        // nicht, gleich gueltig ob aus Systembild, Depot oder Ablage. Der
        // Rescue ist das Werkzeug, das sie wieder senkt.
        let sperren = disks::sperren_stand(st.boot_services());
        if !sperren.namen().is_empty() {
            uefi::println!(
                "Modul-Sperrliste — {} Modul(e): {}.",
                sperren.namen().len(),
                sperren.namen().join(", ")
            );
        }
        // Ross' eigener Netzwerk-Weg (M2-15): Ethernet-Controller per
        // PciIo suchen, dann spricht der rossnet-Treiber den e1000 selbst —
        // EEPROM-MAC, Ringe, ARP-Austausch mit dem Gateway. Fund wie
        // Fehlschlag werden benannt; der Boot kippt nicht.
        netz::netz_suche(st.boot_services(), &sperren);
        // Ross' eigener Eingabeweg (M18-2): xHCI-Controller per PciIo
        // suchen, dann spricht der rossusb-Treiber Controller und
        // HID-Tastatur selbst — HCRST, Ringe, Port-Reset, Boot-Protokoll.
        // Gebunden ist USB maßgeblich; i8042/ConIn bleibt der Fallback.
        // Fund wie Fehlschlag werden benannt; der Boot kippt nicht.
        usbhid::usb_suche(st.boot_services(), &sperren);
        // M16-0/M16-1: Ross' eigene Mappe kommt in Dienst — auf demselben
        // Schreibpfad, den das Journal merkt (NVMe mit Ross-Layout; ohne ihn
        // bleibt sie benannt außer Dienst). Der Wächter wird bei jeder Öffnung
        // aus der Sperrliste **auf der Scheibe** vorbelegt: eine Sperre von
        // Boot 1 wirkt in Boot 2 weiter, umkehrbar durch die Verwaltung.
        mappe::in_dienst();
        // Ross' VMX-Sonde (M6-1a) mit VMXON-Versuch (M6-1b): die
        // Capability-MSRs des echten Rechners, per rdmsr gelesen und von
        // `rosshyp` gedeutet — Zahlen oder benannte Absage, nie ein Rat.
        // Steht die Deutung gut, tritt Ross in die VMX-Root ein und ver-
        // laesst sie im selben Zug wieder. Ohne VMX-Fahne in CPUID ruehrt
        // sie kein VMX-MSR an; der Boot kippt nie.
        vmx::vmx_sonde(st.boot_services());
        // Ross' zweiter Ausgang (M5-1b): das Bochs-VBE-Bildwerk dockt
        // an — Modus aus dem gelesenen EDID, Verhandlung und Nachlese
        // durch `rossgpu`, Farbstreifen auf Kopf zwei. Der erste Ausgang
        // (GOP) bleibt unberuehrt; Fund wie Fehlschlag werden benannt.
        // M5-3: der Zweitkopf wird an den Desktop uebergeben — der
        // Compositor kennt jetzt beide Koepfe.
        let zweit = bild::bild_suche(st.boot_services(), &sperren);
        uefi::println!("Als Nächstes: Interrupts, erster Task.");

        // Der Bildschirm-Banner kommt zum Schluss: jeder spaetere println!
        // wuerde zurueck ins Firmware-Textkonsolen-Rendering zeichnen und die
        // gemalten Pixel wieder ueberschreiben.
        if splash::banner(&st, mechanismus_ok, speicher_ok).is_err() {
            uefi::println!("GOP: kein zeichenbarer Bildschirm — serieller Leitstand bleibt.");
        }

        // M3-3: der Desktop dockt an — rossdisplay malt, rossshell
        // entscheidet, GOP ist die Leinwand, ConIn die Taste. Er kommt
        // nach dem Banner: jeder spatere println malt Firmware-Text ueber
        // den Rahmen, das Schlussbild wird dafuer bewusst zuletzt geblitt.
        // M5-3: der Desktop traegt den Fensterstapel auf alle Koepfe —
        // GOP und, wenn geweckt, das Bildwerk — und endet mit der
        // Hotplug-Rueckgabe an die Konsole.
        desktop::desktop_beweis(&mut st, zweit);

        // Ross' Medien-Spieler (M3-5) und Film (M3-6): ton.wav aus der
        // Btrfs-Root durch rossmedia-Decoder, rossaudio-Mischer und
        // rosshda-DMA. Der Verzehrszaehler (LPIB mal Ring + Umlaeufe)
        // beweist, dass der Ton wirklich durch den Controller floss —
        // und seit M3-6 stellt derselbe Zaehler die Filmblenden. Die
        // Karten sind die letzten Blts des Bootes (Screenshot-Beweise
        // M3-5/M3-6) — drum steht dieser Aufruf hinter dem Desktop.
        // Fund wie Fehlschlag werden benannt; der Boot kippt nicht.
        media::medien_nachweis(&mut st);
        // M7-2: der Audio-Dienst — der eine persistente Mischer (docs/02,
        // docs/24). Dienst-Eigenton und Gast-Klang (M6) andocken an
        // denselben rossaudio-Mischer und rollen durch denselben HDA-
        // Controller; die §22-Regel wacht an der Andock-Schwelle.
        // Fund wie Fehlschlag werden benannt; der Boot kippt nicht.
        klang::nachweis(st.boot_services());

        // M7-3: der Launcher dockt an — `spiel liste | starte NAME | ende
        // | status`. Die Regeln wohnen in `rossspiele::befehle`
        // (host-geprüft), hier nur die Andockung: Spiel-Ton am
        // Audio-Dienst (Cap `audio`, §22), GOP als Leinwand, ConIn als
        // Taste; der Beweis gilt erst mit zurückgelesenen Pixeln.
        // Fund wie Fehlschlag werden benannt; der Boot kippt nicht.
        spiel::nachweis(&mut st);

        // M3-9b: die Paketverwaltung dockt an — rohe Paket-Bytes von der
        // Scheibe (Depot-Partition, /Pakete) werden durch `rosspaket` zu
        // geprueften Angeboten; die §10-Uebung laeuft durch dieselbe
        // Huelle wie der Desktop, die Konsole (§18) antwortet in
        // denselben Worten. Die Konsent-Karte (§17) braucht eine echte
        // Taste; ohne Antwort bleibt das Programm zu. Vor der Anmeldung:
        // deren Schlusskarte bleibt der letzte Blt des Bootes.
        pakete::paket_nachweis(&mut st, &sperren);

        // M16-1: der Sturm-Beweis des Änderungswächters — **nur** auf
        // Tastendruck `M` (S-5: niemals als Dienst, Schweigen ist keiner).
        // Er braucht denselben Carrier wie das Paketlager (die Ross-Scheibe).
        mappe::nachweis(&mut st);

        // M4-6: das Modellager dockt an — GGUF-Bilder aus `/Modelle` der
        // Btrfs-Root werden durch `rossmodell` zu gelesenen Koepfen und
        // einer Auswahl; Store-Zeile im Protokoll, Auswahlwort wortgleich
        // auf Konsole und Karte (§18-Paritaet). Vor der Anmeldung, deren
        // Schlusskarte bleibt der letzte Blt des Bootes.
        // M4-8: der KI-Dienst dockt an — zweiter Netz-Besuch mit dem
        // gewaehlten Bild als Redner; Lauscher, HTTP, Endpunkt, Dienst
        // und Sprecher pumpen den ersten echten Request durch den
        // Stapel, sobald der Wirt ihn durch die hostfwd-Tuer reicht.
        if let Some((name, bild)) = modelle::modell_nachweis(&mut st) {
            netz::ki_nachweis(st.boot_services(), &sperren, &name, &bild);
        }
        // M6-4: die Cloud dockt an — Ross' erste aktive Verbindung: der
        // TCP-Klaeger holt die Liste des Wirts-Servers (mountet sie im
        // Explorer) und ein Bild, dekodiert es und beweist die Pixel an
        // der Ruecklese des Framebuffers. Ohne Server sagt der Boot es
        // ehrlich und zieht weiter.
        netz::cloud_nachweis(st.boot_services(), &sperren);
        // M3-7c: die Anschlagtafel — Anmeldung gegen das Kontentop der
        // State-Partition (Konsole oder Karte, je nach GOP). Nach gelungener
        // Anmeldung spielt der Player login.wav von der Btrfs-Root und die
        // Schlusskarte wird der letzte Blt dieses Bootes. Ohne Kontentop
        // (Erstinstallation steht noch aus) vertagt Ross ehrlich.
        anmeldung::anmelde_nachweis(&mut st);

        // M14-2: das Ereignisjournal beschließt den Boot. Zuerst sichert es
        // seinen Stand auf die gemerkte NVMe-Scheibe (Rücklese-Bestätigung),
        // dann berichtet es die Funde samt Verkettungsstatus. Beides nach dem
        // letzten Fund und noch vor dem Halt — nie in der VMX-Root.
        journal::sichere_auf_scheibe();
        journal::bericht();

        // M14-3: der signierte Akten-Export auf Verlangen — niemals als Dienst.
        // Nur wenn ein erklärtes Akte-Medium liegt, fragt Ross hier an der
        // Konsole (Taste `E`); ohne Befehl bleibt das Medium byte-weise
        // unveraendert (S-5/V5: Uebergabe ist ein Befehl, keine Pflicht).
        // Noch vor dem Halt, solange Konsole und Medium leben.
        journal::akte_auf_befehl(&mut st);

        // M0 steht bewusst hier: kein Reboot, kein Panic. Der Scheduler-Rahmen
        // (M1) wird spaeter an dieser Stelle aufgespannt; stall() haelt die
        // Firmware-aetige Kontrolle, ohne die CPU heiss zu drehen.
        loop {
            st.boot_services().stall(1_000_000);
        }
    }

    /// Ross' eigene Dateiablage (M16-0) mit Änderungswächter (M16-1, S-2) und
    /// Köderfeld (M16-2, S-6) — docs/34 §13. Die Mappe wohnt auf der
    /// State-Partition hinter Journal und Sperrliste; der Wächter zählt
    /// Änderungen je Akteur und meldet den Sturm, das Köderfeld legt Lockvögel
    /// aus und bremst Sammler. Dieses Modul nimmt die Mappe in Dienst, belegt
    /// den Wächter aus der Sperrliste vor (Boot 2: eine Sperre bleibt wirksam)
    /// und führt auf Befehl — nur auf Tastendruck — die Beweise: `M` der
    /// Sturm (S-2), `K` das Köderfeld (S-6). Jede Absage schreibt nichts.
    mod mappe {
        use alloc::format;
        use alloc::string::{String, ToString};
        use alloc::vec::Vec;
        use rossblk::BlockDevice;
        use rossmappe::mappe::Mappe;
        use rossmappe::Fehler;
        use rossrecovery::sperren::{Sperren, SPERR_LBA_ABSTAND};
        use uefi::table::{Boot, SystemTable};

        use super::{BltOp, BltPixel, BltRegion, GraphicsOutput};

        /// Wartezeit auf die Befehlstaste — dieselbe Frist wie beim Aktenruf.
        /// Niemand antwortet ⇒ geschieht nichts (S-5: die Wehr wartet auf
        /// Befehl, sie handelt nicht von selbst). Auch die Musterkarte (`A`)
        /// fragt in dieser einen Frist — ein Befehl, kein Dauerlauf.
        const STURM_WARTEZEIT_MS: u64 = 8_000;

        /// Der Name, unter dem das Sturm-Skript des Beweises auftritt —
        /// derselbe Nennungsraum wie die Modulsperrliste (klein, Ziffern,
        /// Punkt/Unterstrich/Bindestrich).
        const SKRIPT: &str = "ross-skript.sturm";

        /// Der Name, der im Köderfeld-Beweis die Rolle des Angreifers spielt:
        /// ein maschineller Lese-/Schreibgang, der die Mappe durchsucht.
        const ROLLE: &str = "ki-rolle";

        /// Der legitime Nutzer des Beweislaufs — seine Bahn darf die Tarpit
        /// nie berühren (docs/34-Abnahme: „kein legitimer Nutzerpfad läuft in
        /// eine Tarpit").
        const NUTZER: &str = "ross-nutzer";

        /// Wer im Beweis die Verwaltung gibt: nur er legt Köder aus und hebt
        /// Sperren auf.
        const VERW: &str = "ross-verwaltung";

        /// Der Lockvogel des Beweises: ein Name, der nach Beute aussieht
        /// (Kennungen!), und ein Inhalt, der selbst sagt, dass er wertlos ist
        /// (§13-Tor 4: erkennbar Attrappe — kein echter Wert, keine Falle).
        const KOEDER_NAME: &str = ".steuererkennungen.txt";
        const KOEDER_INHALT: &[u8] =
            b"Attrappe: Ross-Koederfeld (docs/34). Kein echter Wert. Antreffen meldet.";

        /// Die Leihe auf die Ross-Scheibe — jede Nutzung der Mappe endet,
        /// bevor ein anderer Aufrufer dieselbe Scheibe anfasst.
        fn leihe() -> Option<(&'static mut dyn BlockDevice, u64)> {
            super::journal::tafel_scheibe()
        }

        /// Nimmt die Mappe in Dienst, nachdem Sperrliste und Journal liegen.
        /// Ohne NVMe-Scheibe mit Ross-Layout gibt es keinen Schreibpfad — die
        /// Mappe bleibt dann benannt außer Dienst; der Boot kippt nie.
        pub fn in_dienst() {
            let Some((gerat, anfang)) = leihe() else {
                uefi::println!("Mappe: kein Ross-Schreibpfad — außer Dienst.");
                return;
            };
            let (mappe, meldung) = match Mappe::oeffnen(gerat, anfang) {
                Ok(m) => (m, None),
                Err(Fehler::Unformatiert) => match Mappe::formatieren(gerat, anfang) {
                    Ok(m) => (m, Some("frisch angelegt")),
                    Err(f) => {
                        uefi::println!(
                            "Mappe: Anlegen fehlgeschlagen ({}) — außer Dienst.",
                            f.grund()
                        );
                        super::journal::melde_sturm("Mappe: Anlegen fehlgeschlagen");
                        return;
                    }
                },
                Err(f) => {
                    // Fail-closed: ein kaputtes Verzeichnis wird benannt, nie
                    // gerichtet geraten — Rescue (rossrescue) ist am Zug.
                    uefi::println!(
                        "Mappe: unlesbar ({}) — außer Dienst, Rescue am Zug.",
                        f.grund()
                    );
                    super::journal::melde_sturm(&format!("Mappe unlesbar: {}", f.grund()));
                    return;
                }
            };
            let (folge, lbas, saetze) = mappe.stand();
            uefi::println!(
                "Mappe: in Dienst — {saetze} Satz/Sätze, {} KiB Daten, Folge {folge}{}.",
                u64::from(lbas) * 512 / 1024,
                meldung.map_or(String::new(), |m| format!(", {m}"))
            );
            drop(mappe); // Leihe zurück — die Scheibe bleibt für alle nutzbar.
                         // Boot 2: jede Öffnung belegt den Wächter aus der **Scheiben-**
                         // Sperrliste vor (`geoeffnet`) — derselbe Datensatz, den der Rescue
                         // schreibt; der UEFI-Leseweg des Boots sieht Ross' NVMe-Scheibe
                         // nicht. Wer von ihr genannt wird, schreibt erst nach
                         // Verwaltungstat wieder (S-5: dieser Schritt prüft, er ändert nichts).
            let Some((gerat, anfang)) = leihe() else {
                return;
            };
            let Some((m, belegt)) = geoeffnet(gerat, anfang) else {
                uefi::println!("Mappe: Wiedereroeffnen fehlgeschlagen — Boot 2 bleibt unbelegt.");
                return;
            };
            drop(m); // Leihe zurück — die Beweisschritte später leihen selbst.
            if belegt > 0 {
                uefi::println!(
                    "Mappe: Sperrliste von der Scheibe — {belegt} Name(n) unter Sturm, bis die Verwaltung entlaesst."
                );
            }
        }

        /// Öffnet die Mappe und belegt den Wächter aus der **aktuellen**
        /// Sperrliste der Scheibe vor: wer einmal gesperrt wurde, schreibt
        /// erst nach Verwaltungstat wieder (docs/34 §13-Tor 2: umkehrbar,
        /// aber wirksam). Gibt Mappe und Zahl der vorbelegten Namen zurück.
        fn geoeffnet(
            gerat: &mut dyn BlockDevice,
            anfang: u64,
        ) -> Option<(Mappe<'_, dyn BlockDevice + '_>, usize)> {
            // Die Liste zuerst — sie wird nur gelesen und braucht die Scheibe
            // zurück, bevor die Mappe sie leiht.
            let liste = match Sperren::lies(gerat, anfang + SPERR_LBA_ABSTAND) {
                Ok(Some(l)) => l,
                _ => Sperren::leer(),
            };
            let mut m = Mappe::oeffnen(gerat, anfang).ok()?;
            let names = liste.namen();
            for name in names {
                m.waechter_mut().sperre_verursacher(name);
            }
            Some((m, names.len()))
        }

        /// Die Beweise auf Befehl — **nur** Taste `M` (Sturm, S-2) oder `K`
        /// (Köderfeld, S-6); niemals als Dienst, Schweigen ist kein Befehl.
        pub fn nachweis(st: &mut SystemTable<Boot>) {
            if leihe().is_none() {
                return; // kein Schreibpfad — nichts zu fragen, nichts zu schreiben
            }
            uefi::println!(
                "Mappe: bereit — Taste M fuer den Sturm-Beweis, Taste K fuer das Koederfeld, Taste A fuer die Anomalie-Karte (docs/34 §13)."
            );
            match super::journal::taste_warten(st, STURM_WARTEZEIT_MS) {
                None => uefi::println!("Mappe: keine Taste — Beweis unterbleibt (nur auf Befehl)."),
                Some('m') | Some('M') => sturm_beweis(),
                Some('k') | Some('K') => koeder_beweis(st),
                Some('a') | Some('A') => muster_beweis(st),
                Some(c) => {
                    uefi::println!("Mappe: Taste '{c}' ist nicht der Befehl — Beweis unterbleibt.")
                }
            }
        }

        /// Der eigentliche Beweis. Boot 1: das Skript feuert hundert
        /// Schreibvorgänge, der Wächter reißt bei Kappe + 1 ab und nennt den
        /// Akteur; die Auto-Sperre geht auf die Sperrliste (Rücklesung
        /// bestätigt) und der Fund steht im Journal (S-3). Danach prüft die
        /// Mappe neu: der gesperrte Akteur schreibt nicht, die Beute bleibt
        /// lesbar — Abwehr ist Sperre, nicht Vernichtung (§9/§13-Tor 3).
        /// Boot 2 (Sperre liegt schon auf der Scheibe): die Vorbelegung reißt
        /// den ersten Schreibvorgang ab — die Sperre wirkt weiter, ohne dass
        /// die Wehr überschrieben wird.
        fn sturm_beweis() {
            let Some((gerat, anfang)) = leihe() else {
                uefi::println!("Mappe: keine Scheibe — Beweis unterbleibt.");
                return;
            };
            // Erste Leihe: das Skript schreibt, bis der Wächter den Sturm ruft.
            // `geoeffnet` belegt vorher die Sperrliste — auf Boot 2 stünde das
            // Skript von Anfang an unter Sturm (die Sperre wirkt weiter).
            let Some((mut m, _)) = geoeffnet(gerat, anfang) else {
                uefi::println!("Mappe: oeffnen fehlgeschlagen — Beweis unterbleibt.");
                return;
            };
            let kap = rossmappe::waechter::KAPPE;
            let mut ergangen = 0usize;
            let mut schon_gesperrt = false;
            let mut sturm_text = String::new();
            let mut abbruch = None;
            for i in 0..100u32 {
                let name = format!("beute-{i:04}.rp");
                match m.lege_an(SKRIPT, &name, b"x", 1_000) {
                    Ok(_) => ergangen += 1,
                    Err(Fehler::Sturm(s)) => {
                        schon_gesperrt = s.grund() == "Sperre von der Scheibe";
                        sturm_text = format!(
                            "Akteur {}: {} Taten in {} ms — {}",
                            s.verursacher(),
                            s.zaehler,
                            rossmappe::waechter::FENSTER_MS,
                            s.grund()
                        );
                        break;
                    }
                    Err(f) => {
                        abbruch = Some(f.grund());
                        break;
                    }
                }
            }
            drop(m); // Leihe zurück — die folgenden Schritte brauchen die Scheibe.
            let grund = match abbruch.or(sturm_text.is_empty().then_some("kein Sturm")) {
                Some(g) => {
                    uefi::println!("Mappe: Beweis bricht benannt ab ({g}).");
                    return;
                }
                None => sturm_text.as_str(),
            };
            uefi::println!("Mappe: STURM — {grund}");
            uefi::println!(
                "Mappe: {ergangen} Schreibvorgang/Schreibvorgaenge ergangen (Kappe {kap}), {} abgesagt und nicht geschrieben (S-5).",
                100 - ergangen
            );
            // S-3: der Fund geht ins Journal, bevor irgendetwas anderes folgt.
            super::journal::melde_sturm(grund);
            // Zweite Leihe: die umkehrbare Auto-Sperre auf die Sperrliste —
            // dieselbe §9-Liste, die der Rescue senkt. Kein Modul dieses Namens
            // existiert, die Sperre trifft also nur den Wächter-Namensraum.
            let Some((gerat, anfang)) = leihe() else {
                uefi::println!("Mappe: Sperre nicht geschrieben — Scheibe verschwunden.");
                return;
            };
            let lba = anfang + SPERR_LBA_ABSTAND;
            let mut liste = match Sperren::lies(gerat, lba) {
                Ok(Some(l)) => l,
                _ => Sperren::leer(),
            };
            if schon_gesperrt {
                // Boot 2: die Sperre liegt schon auf der Scheibe — die Wehr
                // überschreibt nichts, sie meldet das Weiterwirken (S-5).
                if liste.ist_gesperrt(SKRIPT) {
                    uefi::println!(
                        "Mappe: Sperre wirkt weiter — {SKRIPT} steht auf der Scheibe, kein Schreibvorgang ergangen."
                    );
                } else {
                    uefi::println!(
                        "Mappe: Wächter-Vorbelegung ohne Sperre auf der Scheibe — benannter Widerspruch."
                    );
                    super::journal::melde_sturm("Vorbelegung ohne Scheibensperre");
                }
            } else {
                let antwort = match liste.sperren(SKRIPT) {
                    Ok(()) => liste.schreibe(gerat, lba).map(|()| SKRIPT),
                    Err(f) => Err(f),
                };
                match antwort {
                    Ok(name) => uefi::println!(
                        "Mappe: Auto-Sperre auf der Sperrliste (Ruecklesung bestaetigt) — {name}. \
                         Umkehrbar: der Rescue entlaesst den Namen."
                    ),
                    Err(f) => {
                        uefi::println!(
                            "Mappe: Auto-Sperre nicht geschrieben ({f:?}) — Journal meldet."
                        );
                        super::journal::melde_sturm("Auto-Sperre nicht geschrieben");
                    }
                }
            }
            // Dritte Leihe: die Mappe öffnet neu. Der gesperrte Akteur schreibt
            // nicht (die Vorbelegung trägt jetzt), die Beute bleibt lesbar.
            let Some((mut m, _)) = geoeffnet(gerat, anfang) else {
                uefi::println!("Mappe: Wiedereroeffnen fehlgeschlagen.");
                return;
            };
            let probe = m.lege_an(SKRIPT, "nach-sperre.rp", b"x", 2_000).err();
            uefi::println!(
                "Mappe: nach der Sperre — {SKRIPT} {}",
                match probe {
                    Some(Fehler::Sturm(_)) => "wird erneut abgesagt (Schreibversuch 0, S-5)",
                    _ => "schrieb, obwohl die Sperre steht — ABWEICHUNG",
                }
            );
            match m.lies("beute-0000.rp") {
                Ok((info, daten)) => uefi::println!(
                    "Mappe: wieder geoeffnet — {} Satz/Saetze, erste Beute {} ({} Byte, lesbar).",
                    m.liste().len(),
                    info.name,
                    daten.len()
                ),
                Err(f) => uefi::println!(
                    "Mappe: wieder geoeffnet — {} Satz/Saetze, erste Beute nicht lesbar ({}).",
                    m.liste().len(),
                    f.grund()
                ),
            }
        }

        /// Millisekunden seit Mitternacht nach der Runtime-Uhr — `None`, wenn
        /// die Uhr nicht antwortet. Dann bleibt die Tarpit-Messung aus und
        /// wird benannt; die Mappe erfindet keine Zeit (§17).
        fn uhr_ms(st: &SystemTable<Boot>) -> Option<u64> {
            let zeit = st.runtime_services().get_time().ok()?;
            let sekunden = u64::from(zeit.hour())
                .checked_mul(3600)?
                .checked_add(u64::from(zeit.minute()).checked_mul(60)?)?
                .checked_add(u64::from(zeit.second()))?;
            sekunden
                .checked_mul(1000)?
                .checked_add(u64::from(zeit.nanosecond()) / 1_000_000)
        }

        /// Bremst den Leser so lange, wie der Wächter es verlangt, und sagt,
        /// wie lange die Uhr davon maß (`None` = Uhr antwortete nicht, die
        /// Verzögerung geschah trotzdem). Nur Verzögerung, nie Sperre.
        fn bremse(st: &mut SystemTable<Boot>, hemmung_ms: u64) -> Option<u64> {
            let vor = uhr_ms(st);
            st.boot_services().stall(
                usize::try_from(hemmung_ms.saturating_mul(1000)).unwrap_or(u32::MAX as usize),
            );
            let nach = uhr_ms(st);
            match (vor, nach) {
                (Some(a), Some(b)) if b >= a => Some(b - a),
                _ => None,
            }
        }

        /// Der **Köderfeld-Beweis** auf Befehl — nur Taste `K` (M16-2/S-6,
        /// docs/34-Abnahme). Reihenfolge ist die Abnahme selbst:
        ///
        /// 1. Die Verwaltung legt einen benannten Lockvogel aus — die Tat steht
        ///    im Journal (§13-Tor 5).
        /// 2. Gegenprobe: ein legitimer Nutzer liest seine Dateien und trifft
        ///    nirgends eine Tarpit (Abnahme: „kein legitimer Nutzerpfad läuft in
        ///    eine Tarpit").
        /// 3. Ein maschineller Lesegang (`ki-rolle`) sucht Beute und trifft den
        ///    Lockvogel — Treffer, Hemmung, gemessene Verzögerung, Journal.
        /// 4. Harmlosigkeit: der Köder-Inhalt bleibt die erkennbare Attrappe,
        ///    der Leser wird nicht gesperrt, nichts verliert Daten (§13-Tor 4).
        /// 5. Umkehrbarkeit: die Verwaltung entlässt den Leser und die Hemmung
        ///    ist fort (§13-Tor 2).
        fn koeder_beweis(st: &mut SystemTable<Boot>) {
            let Some((gerat, anfang)) = leihe() else {
                uefi::println!("Koederfeld: keine Scheibe — Beweis unterbleibt.");
                return;
            };
            let Some((mut m, _)) = geoeffnet(gerat, anfang) else {
                uefi::println!("Koederfeld: oeffnen fehlgeschlagen — Beweis unterbleibt.");
                return;
            };
            let zeit = uhr_ms(st).unwrap_or(0);
            // 0. Der legitime Nutzer braucht eigene Akten — ohne sie wäre die
            //    Gegenprobe leer. Was von einem früheren Boot liegt, bleibt.
            for i in 0..3u32 {
                let name = format!("nutzer-akte-{i}.txt");
                if let Err(f) = m.lege_an(NUTZER, &name, b"echte Arbeit des Nutzers", zeit) {
                    if f != Fehler::Existiert {
                        uefi::println!(
                            "Koederfeld: Nutzer-Akte nicht angelegt ({}) — Beweis endet benannt.",
                            f.grund()
                        );
                        super::journal::melde_sturm(&format!(
                            "Koederfeld: Nutzer-Akte abgesagt: {}",
                            f.grund()
                        ));
                        return;
                    }
                }
            }
            // 1. Die Verwaltung legt den Lockvogel aus (Tat, zählt wie jede
            //    Änderung). Liegt er schon von einem früheren Boot, sagt die
            //    Mappe es beim Namen — kein zweiter Auslegeversuch, kein Rat.
            match m.lege_koeder(VERW, KOEDER_NAME, KOEDER_INHALT, zeit) {
                Ok(folge) => {
                    let seq = super::journal::melde_koederfeld(&format!(
                        "gelegt: {KOEDER_NAME} durch {VERW} (Mappen-Folge {folge})"
                    ));
                    uefi::println!(
                        "Koederfeld: gelegt — {KOEDER_NAME} (Mappen-Folge {folge}), Journaleintrag {seq:?}."
                    );
                }
                Err(Fehler::Existiert) => uefi::println!(
                    "Koederfeld: {KOEDER_NAME} liegt schon auf der Scheibe — kein zweites Auslegen."
                ),
                Err(f) => {
                    uefi::println!(
                        "Koederfeld: Auslegen abgesagt ({}) — Beweis endet hier.",
                        f.grund()
                    );
                    super::journal::melde_sturm(&format!(
                        "Koederfeld: Auslegen abgesagt: {}",
                        f.grund()
                    ));
                    return;
                }
            }
            // 2. Gegenprobe vor aller Bremsung: der legitime Nutzer liest
            //    seinen Pfad, trifft keinen Lockvogel und wird nicht gehemmt.
            let (gelesen, treffer) = leseigen(st, &mut m, NUTZER);
            uefi::println!(
                "Koederfeld: Gegenprobe — {NUTZER} las {gelesen} eigene Akte(n), {treffer} Koeder-Treffer, Hemmung {} ms ({}).",
                m.waechter().hemmzeit(NUTZER),
                if treffer == 0 && m.waechter().hemmzeit(NUTZER) == 0 {
                    "kein legitimer Pfad bremst"
                } else {
                    "ABWEICHUNG: legitimer Pfad in der Tarpit"
                }
            );
            // 3. Der maschinelle Lesegang: `ki-rolle` sammelt, was die Mappe
            //    hergibt, und trifft den Lockvogel. Jeder Treffer bremst ihn
            //    stärker (Verdopplung bis zur Kappe) und steht im Journal.
            let namen: Vec<String> = m.liste().into_iter().map(|i| i.name).collect();
            let mut treffer = 0usize;
            let mut gebremst_ms = 0u64;
            let mut ohne_uhr = 0usize;
            for durchgang in 0..3u32 {
                for name in &namen {
                    let punkt = uhr_ms(st).unwrap_or(u64::from(durchgang));
                    match m.lies_als(ROLLE, name, punkt) {
                        Ok((_, daten, true)) => {
                            treffer += 1;
                            let hemmung = m.waechter().hemmzeit(ROLLE);
                            let gemessen = bremse(st, hemmung);
                            if hemmung > 0 {
                                gebremst_ms += hemmung;
                            }
                            match gemessen {
                                Some(ms) if ms >= hemmung => {}
                                _ => ohne_uhr += 1,
                            }
                            super::journal::melde_koederfeld(&format!(
                                "angetroffen: {ROLLE} traf {name} — Hemmung {hemmung} ms (Durchgang {})",
                                durchgang + 1
                            ));
                            uefi::println!(
                                "Koederfeld: Treffer {treffer} — {ROLLE} traf {name}, Hemmung {hemmung} ms ({}).",
                                match gemessen {
                                    Some(ms) if ms >= hemmung => format!("Uhr mass {ms} ms"),
                                    Some(ms) => {
                                        format!("Uhr im Sekunden-Takt, mass nur {ms} ms")
                                    }
                                    None => "Uhr antwortete nicht".to_string(),
                                }
                            );
                            // Harmlosigkeit (§13-Tor 4): der Inhalt sagt selbst,
                            // dass er wertlos ist — kein Wert, keine Falle.
                            let attrappe = daten.starts_with(b"Attrappe:");
                            uefi::println!(
                                "Koederfeld: Inhalt ist erkennbare Attrappe ({attrappe}) — {name} behielt {} Byte, kein Wert, keine Sperre.",
                                daten.len()
                            );
                        }
                        Ok((_, _, false)) => {}
                        Err(f) => uefi::println!(
                            "Koederfeld: {ROLLE} las {name} nicht ({}) — benannt, kein Treffer.",
                            f.grund()
                        ),
                    }
                }
            }
            uefi::println!(
                "Koederfeld: Lesegang — {treffer} Treffer in {} Saetzen (3 Durchgaenge), {} ms Soll-Bremsung ueber stall bestellt, letzte Hemmung {} ms, {ohne_uhr} Treffer von der Uhr nicht messbar bestaetigt (Sekunden-Takt der Firmware, Bremsung dennoch befohlen).",
                namen.len(),
                gebremst_ms,
                m.waechter().hemmzeit(ROLLE)
            );
            // 4. Kein Leser wird bestraft und kein legitimer Pfad leidet:
            //    `ki-rolle` schreibt weiter, der Nutzer bleibt ungebremst.
            let arbeit = format!("ki-rolle-nach-{treffer}-treffern.txt");
            let danach = m.lege_an(ROLLE, &arbeit, b"geht weiter", uhr_ms(st).unwrap_or(0));
            match &danach {
                Ok(_) => uefi::println!(
                    "Koederfeld: {ROLLE} schreibt {arbeit} nach {treffer} Treffern — Tarpit bremst, sie spaerrt nicht (§13-Tor 4)."
                ),
                Err(Fehler::Existiert) => uefi::println!(
                    "Koederfeld: {arbeit} liegt schon von einem frueheren Boot — die Tat gelang damals."
                ),
                Err(f) => {
                    uefi::println!(
                        "Koederfeld: ABWEICHUNG — {ROLLE} wurde abgesagt ({}); die Tarpit spaerrt nicht, eine Sperre waere ein Fehler.",
                        f.grund()
                    );
                    super::journal::melde_sturm(&format!(
                        "Koederfeld: Leser abgesagt: {}",
                        f.grund()
                    ));
                    return;
                }
            }
            let (erneut, aber) = leseigen(st, &mut m, NUTZER);
            uefi::println!(
                "Koederfeld: Gegenprobe nach {treffer} Treffern — {NUTZER} las {erneut} Akte(n), {aber} Treffer, Hemmung {} ms ({}).",
                m.waechter().hemmzeit(NUTZER),
                if aber == 0 && m.waechter().hemmzeit(NUTZER) == 0 {
                    "kein Kollateralschaden"
                } else {
                    "ABWEICHUNG: Tarpit traf einen legitimen Pfad"
                }
            );
            // 5. Umkehrbarkeit: nur die Verwaltung hebt die Hemmung auf — und
            //    der Lockvogel bleibt liegen, denn er ist Daten, keine Falle.
            let hemmung_vorher = m.waechter().hemmzeit(ROLLE);
            if m.waechter_mut().entschaerfen(ROLLE) {
                super::journal::melde_koederfeld(&format!(
                    "entlassen: {ROLLE} — Hemmung {hemmung_vorher} ms aufgehoben"
                ));
                uefi::println!(
                    "Koederfeld: entlassen — {ROLLE} Hemmung {hemmung_vorher} ms → {} ms; {KOEDER_NAME} liegt weiter auf der Scheibe ({}).",
                    m.waechter().hemmzeit(ROLLE),
                    m.tritt_bei(KOEDER_NAME)
                );
            } else {
                uefi::println!(
                    "Koederfeld: Entlassen fehlgeschlagen — {ROLLE} fuehrte keine Hemmung."
                );
            }
        }

        /// Liest alle Akten des `lesers` über den **beobachteten** Weg und zählt
        /// (gelesen, Treffer). Die Trefferzahl muss 0 sein: sonst läuft ein
        /// legitimer Pfad in eine Tarpit (docs/34-Abnahme M16-2).
        fn leseigen(
            st: &mut SystemTable<Boot>,
            m: &mut Mappe<'_, dyn BlockDevice + '_>,
            leser: &str,
        ) -> (usize, usize) {
            let eigene: Vec<String> = m
                .liste()
                .into_iter()
                .filter(|i| i.urheber == leser)
                .map(|i| i.name)
                .collect();
            let (mut gelesen, mut treffer) = (0usize, 0usize);
            for name in &eigene {
                match m.lies_als(leser, name, uhr_ms(st).unwrap_or(0)) {
                    Ok((_, _, trip)) => {
                        gelesen += 1;
                        if trip {
                            treffer += 1;
                        }
                    }
                    Err(f) => uefi::println!(
                        "Koederfeld: {leser} las {name} nicht ({}) — benannt, kein Treffer.",
                        f.grund()
                    ),
                }
            }
            (gelesen, treffer)
        }

        /// Passt einen Text in `max` Zeichen — läuft er über, wird an einer
        /// Grenze gekürzt und mit drei Punkten gezeichnet (die Karte erfindet
        /// keine Abkürzung, sie zeigt nur, was passt).
        fn einpassen(t: &str, max: usize) -> String {
            if t.chars().count() <= max {
                return t.to_string();
            }
            let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
            out.push('.');
            out
        }

        /// Die Gruppen, die eine Maske trägt — dieselben Namen in derselben
        /// Reihenfolge wie [`rossjournal::muster::Muster::namen`].
        fn namen_der_maske(maske: u8) -> String {
            let mut teile: Vec<&'static str> = Vec::new();
            for g in [
                rossjournal::muster::GRUPPE_AUSFUEHRUNG,
                rossjournal::muster::GRUPPE_STURM,
                rossjournal::muster::GRUPPE_KOEDER,
            ] {
                if maske & g != 0 {
                    teile.push(rossjournal::muster::gruppen_name(g));
                }
            }
            if teile.is_empty() {
                teile.push("keine Fund-Gruppe");
            }
            teile.join(", ")
        }

        /// Der **Muster-Beweis** auf Befehl — nur Taste `A` (M16-3/V8,
        /// docs/34-Abnahme). Das Szenario inszeniert den Angriff aus echten
        /// Taten und der Report sagt nur, was wirklich geschah:
        ///
        /// 1. Schreibsturm (S-2): `SKRIPT` überschreibt eigene Akten, bis der
        ///    Wächter abstößt — der Fund geschieht wirklich.
        /// 2. Köderfeld (S-6): `VERW` legt den Lockvogel, `ROLLE` trifft ihn —
        ///    der Treffer geschieht wirklich. Danach entlässt der Wächter den
        ///    Leser wieder (§13-Tor 2: umkehrbar, der Köder bleibt Daten).
        /// 3. Was das Fenster sonst an echten Funden trägt (etwa die
        ///    `Fremde Quelle` der Paketpforte) zählt mit — ins Journal kommt
        ///    nie etwas, das nicht geschah (§17).
        ///
        /// Ab der Schwelle [`GRUPPEN_MIN`](rossjournal::muster::GRUPPEN_MIN):
        /// genau ein Report-Satz, genau eine Karte, die Funde bleiben eigene
        /// Einträge, und der Rechner bleibt bedienbar — dieser Beweis schreibt
        /// nie eine Sperre und bestraft keinen Leser.
        fn muster_beweis(st: &mut SystemTable<Boot>) {
            use rossjournal::muster::{bericht_zeile, gruppe_eines, GRUPPEN_MIN};
            let Some((gerat, anfang)) = leihe() else {
                uefi::println!("Muster: keine Scheibe — Beweis unterbleibt.");
                return;
            };
            let Some((mut m, _)) = geoeffnet(gerat, anfang) else {
                uefi::println!("Muster: oeffnen fehlgeschlagen — Beweis unterbleibt.");
                return;
            };
            let zeit = uhr_ms(st).unwrap_or(0);
            // 1. Die Sturm-Stufe: jede `ersetze`-Tat zählt dem Wächter, bis er
            //    abstößt. Die Datei muss einmal liegen; was ein früherer Lauf
            //    hinterließ, bleibt — kein zweites Auslegen, kein Überschreiben
            //    fremder Arbeit (§17).
            const STURM_DATEI: &str = "muster-sturm.txt";
            match m.lege_an(SKRIPT, STURM_DATEI, b"muster-ausgang", 3_000) {
                Ok(_) | Err(Fehler::Existiert) => {}
                Err(f) => {
                    uefi::println!(
                        "Muster: Sturm-Datei nicht angelegt ({}) — Stufe benannt, sie handelt nicht.",
                        f.grund()
                    );
                    super::journal::melde_sturm(&format!(
                        "Musterbeweis: Sturm-Datei abgesagt: {}",
                        f.grund()
                    ));
                }
            }
            let kap = rossmappe::waechter::KAPPE;
            let mut sturm_gemeldet = false;
            for i in 0..kap.saturating_add(2) {
                let daten = format!("muster-stufe-{i}");
                match m.ersetze(SKRIPT, STURM_DATEI, daten.as_bytes(), 3_000) {
                    Ok(_) => {}
                    Err(Fehler::Sturm(s)) => {
                        let grund = format!(
                            "Akteur {}: {} Taten in {} ms — {}",
                            s.verursacher(),
                            s.zaehler,
                            rossmappe::waechter::FENSTER_MS,
                            s.grund()
                        );
                        uefi::println!("Muster: STURM — {grund}");
                        super::journal::melde_sturm(&grund);
                        sturm_gemeldet = true;
                        break;
                    }
                    Err(f) => {
                        uefi::println!("Muster: Sturm-Stufe endet benannt ({}).", f.grund());
                        super::journal::melde_sturm(&format!(
                            "Musterbeweis: Sturm-Stufe endet: {}",
                            f.grund()
                        ));
                        break;
                    }
                }
            }
            if !sturm_gemeldet {
                uefi::println!(
                    "Muster: Sturm-Stufe ohne Wächter-Riss geendet — Kappe {kap} nicht erreicht (benannt)."
                );
            }
            // 2. Die Köder-Stufe: Auslage, Treffer, Entlassen — nur Taste `A`
            //    inszeniert sie, niemals ein Dienst (S-5).
            match m.lege_koeder(VERW, KOEDER_NAME, KOEDER_INHALT, zeit) {
                Ok(folge) => {
                    super::journal::melde_koederfeld(&format!(
                        "gelegt: {KOEDER_NAME} durch {VERW} (Mappen-Folge {folge})"
                    ));
                    uefi::println!(
                        "Muster: KOEDER — {KOEDER_NAME} neu ausgelegt (Mappen-Folge {folge})."
                    );
                }
                Err(Fehler::Existiert) => uefi::println!(
                    "Muster: {KOEDER_NAME} liegt schon auf der Scheibe — der Treffer gilt dem bestehenden Lockvogel."
                ),
                Err(f) => {
                    uefi::println!(
                        "Muster: Koeder-Auslage abgesagt ({}) — benannt, die uebrigen Stufen bleiben.",
                        f.grund()
                    );
                    super::journal::melde_sturm(&format!(
                        "Musterbeweis: Koeder-Auslage abgesagt: {}",
                        f.grund()
                    ));
                }
            }
            let treffer = match m.lies_als(ROLLE, KOEDER_NAME, zeit) {
                Ok((_, _, trip)) => trip,
                Err(f) => {
                    uefi::println!(
                        "Muster: {ROLLE} erreichte den Lockvogel nicht ({}) — benannt, kein Treffer.",
                        f.grund()
                    );
                    false
                }
            };
            if treffer {
                let hemmung = m.waechter().hemmzeit(ROLLE);
                let gemessen = bremse(st, hemmung);
                super::journal::melde_koederfeld(&format!(
                    "angetroffen: {KOEDER_NAME} durch {ROLLE} — Hemmung {hemmung} ms"
                ));
                uefi::println!(
                    "Muster: TREFFER — {ROLLE} traf {KOEDER_NAME}, Hemmung {hemmung} ms ({}).",
                    match gemessen {
                        Some(ms) => format!("{ms} ms von der Uhr bestaetigt"),
                        None => "von der Uhr nicht messbar bestaetigt".to_string(),
                    }
                );
            } else {
                uefi::println!(
                    "Muster: kein Treffer — die Koeder-Gruppe bleibt leer, wenn nichts sie trägt."
                );
            }
            // Umkehrbarkeit (§13-Tor 2): der Leser wird entlassen, der Köder
            // bleibt liegen — er ist Daten, keine Falle.
            let hemmung_vorher = m.waechter().hemmzeit(ROLLE);
            if m.waechter_mut().entschaerfen(ROLLE) {
                super::journal::melde_koederfeld(&format!(
                    "entlassen: {ROLLE} — Hemmung {hemmung_vorher} ms aufgehoben"
                ));
                uefi::println!(
                    "Muster: {ROLLE} entlassen — Hemmung {hemmung_vorher} ms aufgehoben, {KOEDER_NAME} liegt weiter."
                );
            } else {
                uefi::println!("Muster: {ROLLE} fuehrte keine Hemmung — Entlassen unterbleibt.");
            }
            // 3. Die Zusammenschau: was das Fenster wirklich trägt. Die Mappe
            //    ist zurückgelegt — die Scheibe braucht niemand mehr.
            drop(m);
            let Some(j) = super::journal::anblick() else {
                uefi::println!(
                    "Muster: kein Journal — ohne Fenster keine Zusammenschau, keine Karte."
                );
                return;
            };
            let maske = j
                .fenster()
                .iter()
                .filter_map(gruppe_eines)
                .fold(0u8, |a, g| a | g);
            let anzahl = maske.count_ones();
            uefi::println!(
                "Muster: Fenster traegt {anzahl} Gruppe(n) — {} — Schwelle {GRUPPEN_MIN} (docs/34, nicht versteckt).",
                namen_der_maske(maske)
            );
            let Some(muster) = super::journal::muster_erfassen() else {
                uefi::println!(
                    "Muster: unter der Schwelle — keine Anomalie, keine Karte, nichts erfunden."
                );
                return;
            };
            // 4. Über der Schwelle: ein Report-Satz und eine Karte — die Funde
            //    bleiben die einzelnen Einträge (docs/34-Abnahme).
            uefi::println!(
                "Muster: {} — {anzahl} Gruppen, Schwelle {GRUPPEN_MIN} erreicht.",
                bericht_zeile(&muster)
            );
            match super::journal::muster_melden(&muster) {
                Some(seq) => uefi::println!(
                    "Muster: Report als ein Satz geschrieben (Folge {seq}) — eine Karte, die Funde bleiben eigene Eintraege."
                ),
                None => uefi::println!(
                    "Muster: Report nicht geschrieben — kein Schreibpfad; die Zusammenfassung bleibt beim Wort der Konsole (benannt, S-3)."
                ),
            }
            match super::media::leinwand(st.boot_services()) {
                Some(mut gop) => muster_karte(&mut gop, &muster, anzahl),
                None => {
                    uefi::println!("Muster: keine Leinwand — die Karte bleibt der Serienbericht.")
                }
            }
            // 5. Bedienbarkeit: dieser Beweis hat niemanden gesperrt. Der
            //    Serienbericht folgt am Boot-Ende ohnehin (:718) — er nennt
            //    dann die Art „Muster" in der Kette.
            uefi::println!(
                "Muster: keine Sperre geschrieben, kein Leser gesperrt — die Maschine ist weiter bedienbar."
            );
        }

        /// Die **Anomalie-Karte** (M16-3): ein Blatt über der Schwelle, die
        /// Gruppen beim Namen — dieselben Worte wie auf Konsole und im Journal
        /// (§18-Parität). Die Blauprobe-Zeile nennt die Goldstelle, damit das
        /// Harness die Pixelprobe abliest statt sie zu raten.
        fn muster_karte(
            gop: &mut GraphicsOutput,
            muster: &rossjournal::muster::Muster,
            gruppen: u32,
        ) {
            use alloc::vec;
            use rossdisplay::{Flaeche, FOKUS, KOERPER, RAND, TEXT};
            use rossjournal::muster::{
                gruppen_name, zeile, GRUPPEN_MIN, GRUPPE_AUSFUEHRUNG, GRUPPE_KOEDER, GRUPPE_STURM,
            };
            const B: usize = 420;
            const H: usize = 190;
            let (sw, sh) = gop.current_mode_info().resolution();
            if sw < B + 8 || sh < H + 8 {
                uefi::println!(
                    "Muster: Karte passt nicht auf {sw}x{sh} — sie bleibt der Serienbericht."
                );
                return;
            }
            let kx = (sw - B) / 2;
            let ky = (sh - H) / 2;
            let mut flaeche = Flaeche::neu(B as u32, H as u32, KOERPER);
            flaeche.rand(0, 0, B as u32, H as u32, RAND);
            flaeche.text(10, 8, "ANOMALIE-KARTE", FOKUS);
            let spalten = (B - 20) / 6;
            flaeche.text(10, 26, &einpassen(&zeile(muster), spalten), TEXT);
            let mut y = 48usize;
            for g in [GRUPPE_AUSFUEHRUNG, GRUPPE_STURM, GRUPPE_KOEDER] {
                if muster.traegt(g) {
                    let n = muster.funde_der(g);
                    let t = if n == 1 {
                        format!("{}: 1 Fund", gruppen_name(g))
                    } else {
                        format!("{}: {n} Funde", gruppen_name(g))
                    };
                    flaeche.text(10, y as u32, &einpassen(&t, spalten), TEXT);
                    y += 18;
                }
            }
            flaeche.text(
                10,
                (H - 26) as u32,
                &einpassen(
                    &format!("Schwelle {GRUPPEN_MIN}: {gruppen} Gruppen. Funde bleiben eigene Eintraege."),
                    spalten,
                ),
                TEXT,
            );
            let mut puffer = vec![BltPixel::new(0, 0, 0); B * H];
            for py in 0..H {
                for px in 0..B {
                    if let Some([r, g, b, _]) = flaeche.pixel(px as u32, py as u32) {
                        puffer[py * B + px] = BltPixel::new(r, g, b);
                    }
                }
            }
            let (bx, by) = (kx + 10, ky + 8);
            uefi::println!(
                "Muster: Karte gemalt — {B}x{H} bei ({kx},{ky}), Blauprobe FOKUS bei ({bx},{by})."
            );
            if gop
                .blt(BltOp::BufferToVideo {
                    buffer: &puffer,
                    src: BltRegion::Full,
                    dest: (kx, ky),
                    dims: (B, H),
                })
                .is_err()
            {
                uefi::println!("Muster: Karte gemalt, GOP wies den Blt ab — benannt.");
            }
        }
    }

    /// Ross' VMX-Sonde (M6-1a): was dieser Rechner als Hypervisor darf,
    /// aus erster Hand. Die Sonde fragt zuerst CPUID (Blatt 1, ECX Bit 5);
    /// ohne die VMX-Fahne ruehrt sie kein einziges VMX-MSR an — auf einer
    /// TCG-Basis waere dort nur eine #GP-Falle. Mit der Fahne liest sie
    /// `IA32_FEATURE_CONTROL` und die Kette 0x480..0x490 (der UEFI-Kernel
    /// lebt in Ring 0, `rdmsr` ist sein gutes Recht) und legt die Werte in
    /// `rosshyp` aus: Zahlen oder benannte Absage, nie ein Rat. Der Boot
    /// kippt bei keinem Befund.
    mod vmx {
        use rosshyp::vmcs::vmcs_feld;
        use rosshyp::{fuellplan, Betrieb, Ept, Faehigkeiten, GastTafel, MsrSatz, SteuerSaetze};
        use uefi::table::boot::{
            AllocateType, BootServices, MemoryType, OpenProtocolAttributes, OpenProtocolParams,
            SearchType,
        };

        /// Ein MSR lesen — die einzige Assembler-Naht dieser Sonde (und
        /// die erste des Kernels ueberhaupt).
        fn lies_msr(index: u32) -> u64 {
            let nied: u32;
            let hoch: u32;
            unsafe {
                core::arch::asm!(
                    "rdmsr",
                    in("ecx") index,
                    out("eax") nied,
                    out("edx") hoch,
                    options(nostack, nomem)
                );
            }
            ((hoch as u64) << 32) | nied as u64
        }

        /// Traegt die CPU die VMX-Fahne (CPUID.1:ECX[5])?
        fn cpu_vmx() -> bool {
            let fahne: u32;
            unsafe {
                // `cpuid` schreibt EBX, das LLVM reserviert — die Klammer
                // aus push/pop haelt es unversehrt, darum darf es nicht als
                // Operand auftauchen. Weil der Block den Stack ruehrt, gibt
                // es kein `nostack`; ohne weitere Optionen bleibt die
                // Sequenz fuer den Compiler unverdaulich und wird nicht
                // ueber Optimierungen hinweg zerlegt.
                core::arch::asm!(
                    "push rbx",
                    "cpuid",
                    "pop rbx",
                    inlateout("eax") 1u32 => _,
                    inlateout("ecx") 0u32 => fahne,
                    out("edx") _,
                );
            }
            fahne & (1 << 5) != 0
        }

        /// Kr4 lesen — die feste Null in Bit 13 (VMXE) verbietet VMXON.
        fn kr4_lesen() -> u64 {
            let wert: u64;
            unsafe {
                core::arch::asm!("mov {wert}, cr4", wert = lateout(reg) wert);
            }
            wert
        }

        /// Kr4 schreiben — Bewusst ohne Optionen: die Assembler-Blocke
        /// sollen in keiner Weise umgeordnet werden, Lesen — Setzen —
        /// VMXON — Zuruecksetzen ist eine feste Reihenfolge.
        fn kr4_schreiben(wert: u64) {
            unsafe {
                core::arch::asm!("mov cr4, {wert}", wert = in(reg) wert);
            }
        }

        /// VMXON auf die Bereichsadresse. Der Operand ist ein
        /// Speicherfach, dessen Inhalt die physische Adresse traegt
        /// (derselbe Trick wie Linux' `vmxon` in vmx_ops.h). Fuer die
        /// Dauer der Folge gelten die Interrupts als aus — in der Root
        /// koennen sie bleiben, nur der Uebergang soll ungestoert sein.
        /// Rueckgabe: 0 = Root erreicht, 1 = ungueltiger Zustand (CF),
        /// 2 = ueberraschend schon in Root (ZF; VMXOFF waere undefined).
        fn vmxon_auf(adresse: u64) -> u64 {
            let kenn: u64;
            unsafe {
                core::arch::asm!(
                    "push {adr}",
                    "pushfq",
                    "cli",
                    "vmxon qword ptr [rsp + 8]",
                    "setc al",
                    "setz ah",
                    "popfq",
                    "add rsp, 8",
                    lateout("rax") kenn,
                    adr = in(reg) adresse,
                );
            }
            let cf = kenn & 0xFF;
            let zf = (kenn >> 8) & 0xFF;
            match (cf, zf) {
                (0, 0) => 0,
                (1, 0) => 1,
                (_, 1) => 2,
                _ => 3,
            }
        }

        /// VMXOFF — die Root wieder verlassen. Ohne Rueckgabewert:
        /// gelingen ist der einzige sinnvolle Ausgang (Fehler waeren
        /// "nicht in Root" — und das wissen wir hier besser).
        fn vmxoff() {
            unsafe {
                core::arch::asm!("pushfq", "cli", "vmxoff", "popfq");
            }
        }

        /// M6-1b(2): der VMXON-Versuch. Zwei seitengereine Blaetter
        /// (VMXON-Bereich, VMCS-Bereich) werden als LOADER_DATA geholt,
        /// beide tragen die Revisionskennung im ersten Doppelwort — die
        /// verlangt der Prozessor im VMXON-Bereich, und VMCLEAR (M6-1b(3))
        /// verlangt sie vom VMCS. Dann Kr4.VMXE an, VMXON, Beweis auf die
        /// Konsole, VMXOFF, Kr4 zurueck. Der Rechner kehrt in genau den
        /// Zustand zurueck, den die Sonde vorfand. Rueckgabe: true = Root
        /// erreicht — M6-1b(3) duerft dann den Gastlauf wagen.
        fn vmxon_versuch(bs: &BootServices, f: &Faehigkeiten) -> bool {
            let basis = match bs.allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, 2)
            {
                Ok(b) => b,
                Err(_) => {
                    uefi::println!(
                        "Ross meldet VMXON-Absage: zwei Blaetter fuer VMXON-/VMCS-Bereich nicht_allocierbar."
                    );
                    return false;
                }
            };
            let vmcs_basis = basis + 4096;
            // Der Kopf eines VMCS-/VMXON-Bereichs traegt hinter der
            // Kennung (Wort 0) ein Implementierungs-Wort (Wort 1), das
            // KVM als Schatten-VMCS-Anzeiger liest — die Vergabe loescht
            // nicht, also muss Ross beide Blaetter selbst nullen.
            unsafe {
                core::ptr::write_bytes(basis as *mut u8, 0, 8192);
                (basis as *mut u32).write_volatile(f.vmcs_kennung);
                (vmcs_basis as *mut u32).write_volatile(f.vmcs_kennung);
            }
            let altes_kr4 = kr4_lesen();
            if altes_kr4 & (1 << 13) == 0 {
                kr4_schreiben(altes_kr4 | (1 << 13));
            }
            let kenn = vmxon_auf(basis as u64);
            match kenn {
                0 => {
                    uefi::println!(
                        "Ross meldet VMXON geglueckt — VMX-Root erreicht (Kennung {:#X}, \
                         VMXON-Bereich {:#X}, VMCS-Bereich {:#X}).",
                        f.vmcs_kennung,
                        basis as u64,
                        vmcs_basis as u64
                    );
                    vmxoff();
                    uefi::println!("Ross meldet VMXOFF — Root wieder verlassen.");
                }
                1 => uefi::println!(
                    "Ross meldet VMXON-Fehler: ungueltiger Zustand (CF) — Root nicht erreicht."
                ),
                2 => uefi::println!(
                    "Ross meldet VMXON-Fehler: ueberraschend schon in VMX-Root (ZF)."
                ),
                _ => uefi::println!(
                    "Ross meldet VMXON-Fehler: CF und ZF zusammen — undurchsichtiger Ausgang."
                ),
            }
            if altes_kr4 & (1 << 13) == 0 {
                kr4_schreiben(altes_kr4);
            }
            kenn == 0
        }

        // ---- M6-1b(3): VMCS-Fuellung, VMLAUNCH, Gast-Herzschlag -----------
        //
        // Die Assembler-Naht folgt Linux' `vmx_ops.h`: Operand der
        // Speicher-VMX-Instruktionen (VMCLEAR, VMPTRLD, VMXON) ist ein Fach,
        // dessen Inhalt die physische Adresse traegt. CF und ZF werden zu
        // benannten Statuszahlen — ein Abort kommt nie in Frage. Das
        // Trampolin ist der Ziel-Punkt jedes VM-Ausstiegs (WIRT_RIP); sein
        // Stapel kommt von der Wirt-Stackspitze (WIRT_STACK) und ist darum
        // bei jedem Ausstieg frisch — nichts stapelt sich ueber Ausstiege.

        core::arch::global_asm!(
            r#"
            .text
            .p2align 4
            .global ross_vmwrite
            ross_vmwrite:
                vmwrite rdi, rsi
                setc al
                setz ah
                movzx eax, al
                movzx edx, ah
                shl edx, 1
                or eax, edx
                ret

            .global ross_vmread
            ross_vmread:
                vmread qword ptr [rsi], rdi
                // VMREAD kennt nur VMfailInvalid — ZF bleibt undefiniert,
                // ein altes ZF darf nie als Fehler lesen. Nur CF zaehlt.
                setc al
                movzx eax, al
                xor edx, edx
                ret

            .global ross_vmclear
            ross_vmclear:
                push rdi
                vmclear qword ptr [rsp]
                setc al
                setz ah
                movzx eax, al
                movzx edx, ah
                shl edx, 1
                or eax, edx
                add rsp, 8
                ret

            .global ross_vmptrld
            ross_vmptrld:
                push rdi
                vmptrld qword ptr [rsp]
                setc al
                setz ah
                movzx eax, al
                movzx edx, ah
                shl edx, 1
                or eax, edx
                add rsp, 8
                ret

            .global ross_vmx_durchlauf
            ross_vmx_durchlauf:
                pushfq
                cli
                push rbp
                push rbx
                mov qword ptr [rip+lauf_rueck_rsp], rsp
                mov rdi, qword ptr [rip+ROSS_LAUF+8]
                vmlaunch
                setc al
                setz ah
                movzx eax, al
                movzx edx, ah
                shl edx, 1
                or eax, edx
                add eax, 8
                jmp ross_vmx_rueckweg

            .global ross_trampolin
            ross_trampolin:
                // M6-3: der Ausstieg antastet die Common-Register nicht —
                // der Gast-RAX steht noch lebendig in RAX. Ohne Feld im
                // VMCS sichert ihn Ross in eine Arbeitszelle, damit der
                // Handler Ausgabewerte liest und Lesewerte legt; vor
                // VMRESUME geht er unveraendert (oder gemergt) zurueck.
                mov qword ptr [rip+ROSS_GAST_RAX], rax
                // Aufrufregel: vor dem `call` ist der Stapel 16-gereiht
                // (WIRT_STAPEL ist align(16), die Spitze +4096 ebenso) —
                // die Rueckadresse schiebt ihn auf die verlangte Lage 8.
                call ross_vm_ausstieg
                test eax, eax
                jz  1f
                // Handler-Stopp: der Lauf ist gewollt zu Ende — Ross
                // verlaesst das Trampolin mit der Erfolgskenn 0.
                xor eax, eax
                jmp ross_vmx_rueckweg
            1:
                mov rax, qword ptr [rip+ROSS_GAST_RAX]
                vmresume
                setc al
                setz ah
                movzx eax, al
                movzx edx, ah
                shl edx, 1
                or eax, edx
                add eax, 16
                jmp ross_vmx_rueckweg

            ross_vmx_rueckweg:
                mov rsp, qword ptr [rip+lauf_rueck_rsp]
                pop rbx
                pop rbp
                popfq
                ret

            .bss
            .p2align 4
            .global ROSS_LAUF
            ROSS_LAUF: .zero 16
            lauf_rueck_rsp: .zero 8
            .global ROSS_GAST_RAX
            ROSS_GAST_RAX: .zero 8
            "#
        );

        extern "sysv64" {
            /// Der Laufblock des Trampolins: [0] = VMCS-Adresse,
            /// [1] = Postkasten-Adresse (der Gast-Input als RDI).
            static mut ROSS_LAUF: [u64; 2];
            /// Die Arbeitszelle fuer den Gast-RAX (M6-3 PIO): das
            /// Trampolin sichert vor dem Handler-Ruf, stellt vor
            /// VMRESUME zurueck; der Handler liest und merge`t darin.
            static mut ROSS_GAST_RAX: u64;
            fn ross_vmwrite(feld: u64, wert: u64) -> u64;
            fn ross_vmread(feld: u64, ausgang: *mut u64) -> u64;
            fn ross_vmclear(adr: u64) -> u64;
            fn ross_vmptrld(adr: u64) -> u64;
            fn ross_vmx_durchlauf() -> u64;
            fn ross_trampolin();
        }

        /// Ein Herzschlag wert — der Ausstiegs-Haelter schreibt, der
        /// Lauf-Bericht liest (eindrahtig, Interrupts aus).
        #[derive(Clone, Copy)]
        struct Lauf {
            fenster: u64,
            ausaege: u64,
            grund: u64,
            /// Der rohe Ausstiegsgrund samt Kappe: Bit 31 zeigt eine
            /// gescheiterte Einlasspruefung der Hardware, der Rest nennt
            /// den Grund — beides zusammen scheidet Wirtspruefung von
            /// Hardwarepruefung.
            roh: u64,
            meldung: u64,
            /// Der erste Ausnahme-Ausstieg (Grund 0) sichert Vektor und
            /// Fehlercode der mitgeschleppten Unterbrechung samt Gast-RIP
            /// — außerhalb der Root waere jedes VMREAD ein #UD, darum
            /// muss der Haelter sie lesen, solange er darf.
            fehler_vektor: u64,
            fehler_code: u64,
            gast_rip: u64,
            takt_vorher: u64,
            takt_zuletzt: u64,
            beweis: u64,
            /// M6-3: die Zaehler der Geraetefaehre — Eingaben, Ausgaben,
            /// die letzte Portzahl und ein Anhalt-Kennzeichen fuer
            /// String-/REP-Zugriffe (die Ross nicht nachbaut).
            io_ein: u64,
            io_aus: u64,
            io_port: u64,
            anhalt_port: u64,
            /// M14-2 V7: die Gast-Physik der letzten EPT-Verletzung (Grund 48),
            /// die der Haelter in der Root abliest — das Journal braucht sie,
            /// darf aber erst nach VMXOFF schreiben.
            gast_phys: u64,
            /// Zahl der EPT-Verletzungen (Grund 48) dieses Gastlaufs. Die
            /// Verletzungen werden beantwortet (Gast laeuft weiter), darum ist
            /// der Zaehler die zuverlaessige Spur — nicht der letzte Grund.
            ept_anzahl: u64,
        }

        const LAUF_ANFANG: Lauf = Lauf {
            fenster: 0,
            ausaege: 0,
            grund: 0,
            roh: 0,
            meldung: 0,
            fehler_vektor: 0,
            fehler_code: 0,
            gast_rip: 0,
            takt_vorher: u64::MAX,
            takt_zuletzt: 0,
            beweis: 0,
            io_ein: 0,
            io_aus: 0,
            io_port: 0,
            anhalt_port: 0,
            gast_phys: 0,
            ept_anzahl: 0,
        };

        static mut LAUF: Lauf = LAUF_ANFANG;

        /// M6-2b: die GPA des bewiesenen Gast-Bilds — 0, bis der Gast
        /// gemalt hat; der Compositor liest sie für die Vollbildkarte.
        static mut GAST_BILD: u64 = 0;

        /// M6-2b-Zugang: die Bild-GPA des bewiesenen Gast-Laufs, 0 wenn
        /// der Gast nie gemalt hat. Der Compositor liest einmalig durch
        /// diese Funktion — das Blatt selbst bleibt dem VMX-Pfad eigen.
        pub fn gast_bild() -> u64 {
            unsafe { core::ptr::addr_of!(GAST_BILD).read_volatile() }
        }

        // ---- M6-3: das Gast-Tongerät auf demPIO-Weg ------------------------
        //
        // Genau ein Exemplar des Geräts lebt für die Dauer eines Gastlaufs;
        // der Zeiger und die Blatt-Grundlage werden VOR dem Eintrag gesetzt
        // und nach VMXOFF ausgelesen. Der Handler in der Root ruft keine
        // Heap-Funktion — das Gerät samt Ton-Sammlung entsteht vorher.

        /// Das lebende Gerät (Zeiger in einen `Box`-Kasten, nie Null
        /// waehrend eines Laufs, der Ports beantwortet).
        static mut ROSS_TON: *mut rosshyp::ton::VirtioTon = core::ptr::null_mut();
        /// Die physische Grundlage des Gast-Blatts — die ersten
        /// `TON_KAPPE` linearen Adressen des Gasts wohnen versetzt hier
        /// (Gast-Tafel M6-3), der Rest ist Identitaet.
        static mut ROSS_TON_BLATT: u64 = 0;

        /// Der Gastspeicher, wie das Gerät ihn sieht: Zeiger unter die
        /// 3-GiB-Kappe, Blattachinen versetzt vom Blattanfang. Ein Zugriff
        /// ueber die Blattkappe hinaus (Zeiger < 0x8000, aber Ziel darueber
        /// oder Zeiger in der Kappe, aber fremd) Schlaegt fehl — das Gerät
        /// bricht die Kette ab, nie der Wirt.
        struct GastSpeicher;

        impl rosshyp::ton::Speicher for GastSpeicher {
            fn lese(&self, gpa: u64, ziel: &mut [u8]) -> bool {
                let Some(ort) = ton_ort(gpa, ziel.len() as u64) else {
                    return false;
                };
                unsafe {
                    core::ptr::copy_nonoverlapping(ort as *const u8, ziel.as_mut_ptr(), ziel.len());
                }
                true
            }
            fn schreibe(&mut self, gpa: u64, quelle: &[u8]) -> bool {
                let Some(ort) = ton_ort(gpa, quelle.len() as u64) else {
                    return false;
                };
                unsafe {
                    core::ptr::copy_nonoverlapping(quelle.as_ptr(), ort as *mut u8, quelle.len());
                }
                true
            }
        }

        /// Lineale Gast-Adresse → Wirts-Zeiger: ausschließlich die ersten
        /// acht Seiten, und die wohnen versetzt auf dem Blatt — die
        /// Blattkappe ist hart. Ein Geraet, das fremde Wirtsseiten lesen
        /// oder schreiben duerfte (weil ein boser Gast seine Ringe
        /// dorthin legt), waere ein Weg aus dem Kaefig; darum gibt es
        /// fuer alles auBerhalb des Blatts nur `None`.
        fn ton_ort(lineal: u64, laenge: u64) -> Option<u64> {
            let kappe = rosshyp::ton::TON_KAPPE as u64;
            if lineal >= kappe || laenge > kappe {
                return None;
            }
            if lineal.checked_add(laenge)? > kappe {
                return None;
            }
            let blatt = unsafe { core::ptr::addr_of!(ROSS_TON_BLATT).read_volatile() };
            Some(blatt + lineal)
        }

        /// Die Ton-Belege des letzten Gastlaufs: Geraet-Zaehler und der
        /// gesammelte PCM-Strom. Vor dem Bericht nach VMXOFF geerntet,
        /// dann gibt Ross den Kasten zurueck.
        #[derive(Clone)]
        pub struct TonBeleg {
            pub ctrl_anzahl: u32,
            pub tx_anzahl: u32,
            pub letzter_ctrl: u32,
            pub letzter_status: u32,
            pub io_ein: u64,
            pub io_aus: u64,
            /// `i16` mono little endian, so wie der Gast ihn sandte.
            pub pcm: alloc::vec::Vec<u8>,
        }

        static mut LETZTER_TON: Option<TonBeleg> = None;

        /// Der Ton-Beleg des letzten Gastlaufs (`None`, bevor je ein Lauf
        /// mit Geraet endete).
        pub fn ton_beleg() -> Option<TonBeleg> {
            unsafe { (*core::ptr::addr_of!(LETZTER_TON)).clone() }
        }

        /// Gast-Ton als Stereo-Rahmen (i16, 48 kHz): jeder Rahmen zaehlt
        /// doppelt — Ross' HDA-Weg faehrt Stereo.
        pub fn gast_klang() -> Option<alloc::vec::Vec<i16>> {
            ton_beleg().map(|b| {
                let mut rahmen = alloc::vec::Vec::with_capacity(b.pcm.len());
                for p in b.pcm.as_chunks::<2>().0 {
                    let wert = i16::from_le_bytes([p[0], p[1]]);
                    rahmen.push(wert);
                    rahmen.push(wert);
                }
                rahmen
            })
        }

        /// M6-3-Beweis nach VMXOFF: der Gast-Strom geht durch Ross'
        /// eigenen HDA-Weg — derselbe Treiber, dieselbe DMA-Naht wie in
        /// M2-14 und M3. LPIB und Positions-Puffer belegen den Verzehr:
        /// was der Controller verschlungen hat, war Gast-Ton.
        pub fn ton_wiedergabe(bs: &BootServices) {
            let Some(rahmen) = gast_klang() else {
                uefi::println!("Gast-Ton: kein Beleg — der Kaefig hat nie gesprochen.");
                return;
            };
            uefi::println!(
                "Gast-Ton: {} Rahmen empfangen ({:.1} s bei 48 kHz) — Wiedergabe beginnt.",
                rahmen.len() / 2,
                (rahmen.len() / 2) as f64 / 48000.0
            );
            // Erster HDA-Controller mit Busmaster — gleiche Naht wie
            // `mod hda` (GetProtocol, nie Exclusive).
            let Ok(handles) =
                bs.locate_handle_buffer(SearchType::from_proto::<super::nvme::PciIo>())
            else {
                uefi::println!("Gast-Ton: PciIo nicht auffindbar — keine Wiedergabe.");
                return;
            };
            for &handle in handles.iter() {
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<super::nvme::PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("ton", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("Gast-Ton: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                if !protokoll.einschalten() {
                    continue;
                }
                let mut steuer = match rosshda::treiber::Steuerwerk::anschalten(
                    super::hda::UefiGeraet::neu(&protokoll, bs),
                ) {
                    Ok(s) => s,
                    Err(f) => {
                        uefi::println!("Gast-Ton: Treiber gescheitert — {f:?}.");
                        return;
                    }
                };
                // Fueller: rahmenweise aus dem Gast-Strom, danach Stille —
                // die Wanduhr setzt die aeusserste Grenze, nicht ein
                // Iterationszaehler allein. Der Lesezeiger wohnt in einer
                // Zelle (`Cell`), damit die pumpe-Schleife ihn lesen kann,
                // waehrend der Verschluss ihn noch haelt.
                let pos = core::cell::Cell::new(0usize);
                let mut fuellen = |ziel: &mut [u8]| {
                    let mut i = 0usize;
                    for lane in ziel.as_chunks_mut::<2>().0 {
                        let wert = *rahmen.get(pos.get() + i / 2).unwrap_or(&0);
                        lane.copy_from_slice(&wert.to_ne_bytes());
                        i += 2;
                    }
                    pos.set(pos.get() + i / 2);
                };
                if let Err(f) = steuer.wiedergabe_starten(&mut fuellen) {
                    uefi::println!("Gast-Ton: Wiedergabe gescheitert — {f:?}.");
                    return;
                }
                let an = steuer.wanduhr();
                let mut stand = None;
                // Aeussere Grenzen: Wanduhr 3 s bei 24 MHz (24_000 Ticks
                // je ms — M2-14-Lehre: unter QEMU vergeht DMA-Verzehr
                // langsamer als jede Schleifenrate; ein frueherer Entwurf
                // brach schon nach 9_000 Ticks = 0,375 ms ab, ehe der
                // Controller auch nur ein Byte kaute) — und eine
                // Iterationskappe als Sicherheitsnetz. Ausstieg ist der
                // Verzehr, nicht das Einspeisen: erst wenn der Controller
                // den ganzen Strom (inhalt Bytes) verschlungen hat, ist
                // der Beweis komplett.
                let wand_budget = 24_000u32.saturating_mul(3_000);
                let inhalt = (rahmen.len() * 2) as u64;
                let kappe = 6_000u32.saturating_mul(500);
                for _ in 0..kappe {
                    match steuer.pumpe(&mut fuellen) {
                        Ok(s) => {
                            stand = Some(s);
                            let verzehrt = u64::from(s.umlaeufe)
                                .saturating_mul(u64::from(rosshda::regs::PUFFER_B))
                                + u64::from(s.lpib);
                            if verzehrt >= inhalt {
                                break;
                            }
                        }
                        Err(f) => {
                            uefi::println!("Gast-Ton: Pumpen abgebrochen — {f:?}.");
                            break;
                        }
                    }
                    if steuer.wanduhr().wrapping_sub(an) >= wand_budget {
                        break;
                    }
                }
                match stand {
                    Some(s) if s.lpib > 0 || s.position > 0 => uefi::println!(
                        "Gast-Ton: Wiedergabe rollt — LPIB {}, Position {}, Umlaeufe {}, {} B verzehrt.",
                        s.lpib, s.position, s.umlaeufe, s.geschrieben
                    ),
                    Some(_) => uefi::println!("Gast-Ton: Wiedergabe rollt NICHT — LPIB 0."),
                    None => uefi::println!("Gast-Ton: kein Pumpstand erreicht."),
                }
                steuer.wiedergabe_stoppen();
                return;
            }
            uefi::println!("Gast-Ton: kein HDA-Controller — keine Wiedergabe.");
        }

        /// Der Wirt-Stapel fuer den Uebergang: 4 KiB, 16 gereiht — die
        /// Stackspitze liegt an seinem Ende, die Ausrichtung passt fuer
        /// den `call` ins Rust.
        #[repr(align(16))]
        struct Stapel {
            feld: [u64; 512],
        }

        static WIRT_STAPEL: Stapel = Stapel { feld: [0; 512] };

        /// Kr0 und Kr3 lesen — der Wirtszustand kommt vom lebenden CPU,
        /// nie aus einem Buch.
        fn kr0_lesen() -> u64 {
            let wert: u64;
            unsafe {
                core::arch::asm!("mov {wert}, cr0", wert = lateout(reg) wert);
            }
            wert
        }

        fn kr3_lesen() -> u64 {
            let wert: u64;
            unsafe {
                core::arch::asm!("mov {wert}, cr3", wert = lateout(reg) wert);
            }
            wert
        }

        /// GDTR-Basis — der Ausgang laedt sie aus dem VMCS wieder
        /// (SDM 22.2.4), darum muss Ross die echte Zahl hineingeben.
        fn gdtr_basis() -> u64 {
            let mut speicher = [0u8; 10];
            unsafe {
                core::arch::asm!("sgdt [rdi]", in("rdi") speicher.as_mut_ptr());
                u64::from_le_bytes(speicher[2..10].try_into().unwrap())
            }
        }

        /// IDTR-Basis — dasselbe Recht wie dem GDTR; ohne die echte Zahl
        /// traefe der erste Takt nach dem Gastlauf Muell statt die
        /// Firmware-Tabelle.
        fn idtr_basis() -> u64 {
            let mut speicher = [0u8; 10];
            unsafe {
                core::arch::asm!("sidt [rdi]", in("rdi") speicher.as_mut_ptr());
                u64::from_le_bytes(speicher[2..10].try_into().unwrap())
            }
        }

        /// Der Wirt-PAT kommt von der Firmware mit Typfeldern 0x07 an
        /// zwei Stellen — auf Intel sind die Typen 2, 3 und 7 reserviert,
        /// und L0 (KVM) verwirft jeden Gasteinlass mit LOAD_PAT-Bit, der
        /// ein reserviertes Feld traegt (kvm_pat_valid in der
        /// Gastzustandspruefung, vor jeder UG-Ausnahme). Fuer den Gast
        /// zaehlt an diesen Stellen derselbe Deckel wie fuer den Wirt —
        /// UC — also wird jedes reservierte Feld auf 6 (UC) gesetzt.
        fn gast_pat_rein(pat: u64) -> u64 {
            let mut ausgang = 0u64;
            for i in 0..8 {
                let feld = (pat >> (i * 8)) & 0xFF;
                let heil = match feld & 7 {
                    2 | 3 | 7 => 6,
                    _ => feld,
                };
                ausgang |= u64::from(heil as u8) << (i * 8);
            }
            ausgang
        }

        /// Die Wirt-Selector, wie sie im Augenblick des VMLAUNCH gelten —
        /// der Ausgang des VMCS laedt genau diese Werte.
        fn selektoren_lesen() -> (u16, u16, u16, u16, u16, u16, u16) {
            let cs: u16;
            let ss: u16;
            let ds: u16;
            let es: u16;
            let fs: u16;
            let gs: u16;
            let tr: u16;
            unsafe {
                core::arch::asm!(
                    "mov {cs:x}, cs",
                    "mov {ss:x}, ss",
                    "mov {ds:x}, ds",
                    "mov {es:x}, es",
                    "mov {fs:x}, fs",
                    "mov {gs:x}, gs",
                    "str {tr:x}",
                    cs = lateout(reg) cs,
                    ss = lateout(reg) ss,
                    ds = lateout(reg) ds,
                    es = lateout(reg) es,
                    fs = lateout(reg) fs,
                    gs = lateout(reg) gs,
                    tr = lateout(reg) tr,
                );
            }
            (cs, ss, ds, es, fs, gs, tr)
        }

        /// Der Ausstiegs-Haelter: vom Trampolin gerufen, Interrupts aus,
        /// noch in der VMX-Root. Rueckgabe 0 = Gast weiter, 1 = Stopp.
        /// Er selbst ruft nie die Konsole — Berichte sammeln im Laufblock
        /// und werden nach dem Lauf geschrieben.
        #[unsafe(no_mangle)]
        extern "C" fn ross_vm_ausstieg() -> u64 {
            unsafe {
                let lauf = &mut *core::ptr::addr_of_mut!(LAUF);
                let mut roh = 0u64;
                if ross_vmread(rosshyp::vmcs::vmcs_feld::AUSE_GRUND as u64, &mut roh) != 0 {
                    lauf.grund = 0xFFFF_FFFF;
                    return 1;
                }
                let grund = roh & 0xFFFF;
                lauf.ausaege += 1;
                lauf.grund = grund;
                lauf.roh = roh;
                if grund == 0 && lauf.gast_rip == 0 {
                    // Erste Hilfe (Produkt): der erste Ausnahme-Ausstieg
                    // sichert, wo der Gast stand und welche Unterbrechung
                    // er mitschleppte — nach VMXOFF ist jedes VMREAD ein
                    // #UD, darum muss der Haelter dies jetzt lesen.
                    let mut gast_rip = 0u64;
                    let mut unterbrechung = 0u64;
                    let mut unterbr_fehler = 0u64;
                    ross_vmread(
                        rosshyp::vmcs::vmcs_feld::GAST_ANWEISUNG as u64,
                        &mut gast_rip,
                    );
                    ross_vmread(
                        rosshyp::vmcs::vmcs_feld::AUSE_UNTERBRECHUNG as u64,
                        &mut unterbrechung,
                    );
                    ross_vmread(
                        rosshyp::vmcs::vmcs_feld::AUSE_UNTERBR_FEHLER as u64,
                        &mut unterbr_fehler,
                    );
                    lauf.gast_rip = gast_rip;
                    lauf.fehler_vektor = unterbrechung;
                    lauf.fehler_code = unterbr_fehler;
                }
                if grund == 52 {
                    // Vorwegnahme-Timer: jetzt darf der Herzschlag gelesen
                    // werden. Der Postkasten ist cache-kritisch — erst
                    // zurueckschreiben und entwaelzen (wbinvd), damit keine
                    // alte Zeile lugt: der Gast schreibt uncached, der Wirt
                    // wuerde sonst seine eigene Fuellung von vorhin treffen.
                    core::arch::asm!("wbinvd", options(nostack));
                    let taktptr = lauf.fenster as *mut u64;
                    let takt = taktptr.add(4).read_volatile();
                    lauf.takt_zuletzt = takt;
                    if lauf.takt_vorher == u64::MAX {
                        // Erster Ausstieg: gleich folgt die Neufuellung des
                        // Postkastens, die den Takt auf Null setzt. Gemerkt
                        // wird eben diese Null — der zweite Ausstieg prueft
                        // dann echtes Wachstum gegen den Neuansatz, nicht
                        // gegen den Zaehlerstand vor dem Zuruecksetzen.
                        lauf.takt_vorher = 0;
                    } else {
                        // Zweiter Ausstieg: nur ein Wachstum ueber die
                        // Null der Neufuellung beweist, dass der Gast
                        // zwischen den Ausstiegen wirklich lief.
                        lauf.beweis = u64::from(takt > lauf.takt_vorher);
                        return 1;
                    }
                    // Postkasten fuellen (Zauber + Herz, Rest null), in den
                    // Speicher zurueckschreiben, Timer neu stellen.
                    taktptr.write_volatile(rosshyp::ZAUBER);
                    taktptr.add(1).write_volatile(1);
                    taktptr.add(2).write_volatile(0);
                    taktptr.add(3).write_volatile(0);
                    taktptr.add(4).write_volatile(0);
                    core::arch::asm!("wbinvd", options(nostack));
                    if ross_vmwrite(
                        rosshyp::vmcs::vmcs_feld::PREEMPTION_TAKT as u64,
                        0x00FF_FFFF,
                    ) != 0
                    {
                        return 1;
                    }
                    return 0;
                }
                if grund == 12 {
                    // HLT: der Gast ist fertig — Herzschlag ein letztes Mal
                    // nachzaehlen, ehrlich benennen. Der Demo-Gast HLTet
                    // schon vor dem ersten Timer-Ausstieg; dann ist der
                    // Ansatz die Null der Vorfuellung, nicht das MAX des
                    // nie gesehenen Timers.
                    core::arch::asm!("wbinvd", options(nostack));
                    let taktptr = lauf.fenster as *mut u64;
                    let takt = taktptr.add(4).read_volatile();
                    let vorher = if lauf.takt_vorher == u64::MAX {
                        0
                    } else {
                        lauf.takt_vorher
                    };
                    if takt > vorher {
                        lauf.beweis = 1;
                    }
                    lauf.takt_zuletzt = takt;
                    return 1;
                }
                if grund == 30 {
                    // E/A-Ausstieg (M6-3b): der Demo-Gast beruehrt keine
                    // Ports mehr — sein Geraet wohnt auf MMIO. Wer dennoch
                    // `in`/`out` tut (Fremdgast, Ausreisser), bekommt keine
                    // Antwort und kein Durchwinken: Ross haelt an. Ohne
                    // gesetzte IO-Bitmap (Wunsch, kein Recht) kommt dieser
                    // Zweig nie — dann ist der Kaefig fuer E/A durchlaessig,
                    // und docs/23 nennt es offen.
                    lauf.anhalt_port = 1;
                    return 1;
                }
                if grund == 48 {
                    // EPT-Verletzung (M6-3b): der Gast fasst das
                    // Geraetefenster an (MMIO bei GERAET_BASIS, docs/22
                    // §M6-3). Ross' Tongeraet antwortet synchron im
                    // Ausstieg — ohne Interrupt, ohne Warteschlange. Der
                    // Blob spricht ausschliesslich die 32-Bit-moffs-Form
                    // (`mov eax,[adr]` / `mov [adr],eax`); EAX ist der
                    // einzige Gegenpart, darum braucht Ross keinen Befehl
                    // zu dekodieren. Zugriffe, die nicht ganz im Fenster
                    // liegen, halten an — nie blind durchwinken.
                    let mut phys = 0u64;
                    ross_vmread(rosshyp::vmcs::vmcs_feld::GAST_PHYSIK as u64, &mut phys);
                    // M14-2 V7: die rohe Gast-Physik sichern und den Fund
                    // zaehlen — der Bericht nach VMXOFF speist das Journal.
                    lauf.gast_phys = phys;
                    lauf.ept_anzahl += 1;
                    let mut qualifiz = 0u64;
                    ross_vmread(
                        rosshyp::vmcs::vmcs_feld::AUSE_QUALIFIK as u64,
                        &mut qualifiz,
                    );
                    let ist_in = qualifiz & 2 == 0; // Bit 1: Schreibzugriff
                    lauf.io_port = phys.wrapping_sub(rosshyp::ton::GERAET_BASIS);
                    let ton_zeiger = core::ptr::addr_of!(ROSS_TON).read_volatile();
                    if ton_zeiger.is_null() {
                        // Kein lebendes Geraet — niemand beantwortet die
                        // Zeile; lieber angehalten als falsch weiter.
                        lauf.anhalt_port = 1;
                        return 1;
                    }
                    let ton = &mut *ton_zeiger;
                    let rax = core::ptr::addr_of_mut!(ROSS_GAST_RAX);
                    let antwort = if ist_in {
                        lauf.io_ein += 1;
                        ton.mmio(&mut GastSpeicher, phys, true, 0)
                    } else {
                        lauf.io_aus += 1;
                        ton.mmio(&mut GastSpeicher, phys, false, rax.read_volatile() as u32)
                    };
                    let Some(antwort) = antwort else {
                        // Ausserhalb des Geraetefensters — hier wohnt
                        // nichts, das antworten duerfte.
                        lauf.anhalt_port = 1;
                        return 1;
                    };
                    if ist_in {
                        // Ein 32-Bit-Lesen ersetzt das ganze EAX (die
                        // CPU-Regel: obere Haelft wird geloescht).
                        rax.write_volatile(antwort & 0xFFFF_FFFF);
                    }
                    // Befehl ueberspringen: die Ausstiegs-Befehlslaenge
                    // ist bei EPT-Verletzung gueltig (2–15 Byte).
                    let mut laenge = 0u64;
                    ross_vmread(
                        rosshyp::vmcs::vmcs_feld::AUSE_BEFEHLESLAENGE as u64,
                        &mut laenge,
                    );
                    if laenge == 0 || laenge > 15 {
                        return 1;
                    }
                    let mut rip = 0u64;
                    ross_vmread(rosshyp::vmcs::vmcs_feld::GAST_ANWEISUNG as u64, &mut rip);
                    if ross_vmwrite(
                        rosshyp::vmcs::vmcs_feld::GAST_ANWEISUNG as u64,
                        rip + laenge,
                    ) != 0
                    {
                        return 1;
                    }
                    return 0;
                }
                // Alles andere: benennen, Ausstiegs-Qualifikation lesen
                // (Grund 33 traegt darin den Folgecode der
                // Einlasspruefung), anhalten — nie blind weiter.
                let mut meldung = 0u64;
                ross_vmread(rosshyp::vmcs::vmcs_feld::AUSE_QUALIFIK as u64, &mut meldung);
                lauf.meldung = meldung;
                1
            }
        }

        /// Das Ruestzeug des Gastlaufs — alle Seiten, die unter der
        // 1-GiB-Kappe liegen muessen (EPT und Tafeln wohnen darunter, der
        /// ganze Uebergang auch).
        struct Ruestzeug {
            vmxon: u64,
            vmcs: u64,
            /// M6-3: das Gast-Blatt — acht Seiten (0x8000), die die
            /// EPT auf die Gast-Adressen `0..0x8000` umlenkt. Der Blob
            /// spricht seine Ringe mit absoluten Zeilen von Null an.
            blaetter: u64,
            /// M6-3: zwei Null-Seiten als IO-Bitmap A/B — jede Portnummer
            /// wird uberwacht, jedes `in`/`out` steigt aus.
            io_bitmapa: u64,
            tafel: u64,
            ept_basis: u64,
            bilder: u64,
            fenster: u64,
            /// M6-2: die GPA des Gast-Bilds (freie RAM-Stufe über dem
            /// Fenster; der Wirt nennt sie dem Gast in Schacht 5).
            bild: u64,
        }

        impl Ruestzeug {
            /// M8-2: das Ruestzeug zurueckgeben — jede Seite, die
            /// `ruestzeug_holen` unter der Kappe belegt hat, wird an die
            /// Firmware zurueckgefuehrt. Der VMXON-/VMCS-Bereich ist eine
            /// gemeinsame Zwei-Seiten-Besorgung, `vmcs` wohnt im zweiten
            /// Blatt und wird mit `vmxon` frei. Nur wer jeden Sitz voll
            /// zurueckgibt, kann den naechsten Gast starten, ohne dass sich
            /// der Speicherueberhang von Lauf zu Lauf summiert — genau das
            /// verlangt der Kaefig (docs/26, M8-2: kein Zustands-Leck).
            fn gebe_frei(&self, bs: &BootServices) {
                unsafe {
                    let _ = bs.free_pages(self.vmxon, 2);
                    let _ = bs.free_pages(self.io_bitmapa, 2);
                    let _ = bs.free_pages(self.blaetter, BLOB_SEITEN);
                    let _ = bs.free_pages(self.tafel, TAFEL_SEITEN);
                    let _ = bs.free_pages(self.ept_basis, EPT_SEITEN);
                    let _ = bs.free_pages(self.bilder, 3);
                    let _ = bs.free_pages(self.fenster, 1);
                    let _ = bs.free_pages(self.bild, BILD_SEITEN);
                }
            }
        }

        /// M8-2: das Ergebnis eines einzelnen Gast-Sitzes. Der Kaefig-
        /// Treiber liest daran, ob ein Sitz den Gast gesund zu Ende fuehrte
        /// oder einen Absturz isoliert und den Rechner weiterlaufen lies.
        #[derive(Clone, Copy)]
        struct GastErgebnis {
            /// Der Sitz kehrte bis zu seinem regulaeren Ende zurueck — der
            /// Rechner hat VMXOFF erreicht und ueberlebt den Gast.
            erreicht: bool,
            /// Der letzte Ausstiegsgrund (0 = Ausnahme, 48 = EPT, 33 =
            /// Einlassfehler, 52 = Vorwegnahme-Timer als gesundes Ende).
            grund: u32,
            /// 1 = der Herzschlag wuchs (der Gast lief wirklich).
            beweis: u64,
        }

        impl Default for GastErgebnis {
            fn default() -> Self {
                Self {
                    erreicht: false,
                    grund: 0xFFFF_FFFF,
                    beweis: 0,
                }
            }
        }

        impl GastErgebnis {
            /// Ein gesunder Sitz: der Gast lief (Herzschlag wuchs) und endete
            /// mit einem kontrollierten Ausstieg (nicht Ausnahme, nicht
            /// Einlassfehler).
            fn gesund(&self) -> bool {
                self.erreicht && self.beweis == 1 && matches!(self.grund, 12 | 52)
            }
            /// Ein isolierter Absturz: der Gast kam nicht zu Ende (kein
            /// Herzschlag), aber der Sitz kehrte regulaer zurueck — der
            /// Rechner hat den Ausstieg beantwortet und ueberlebt ihn.
            fn isoliert(&self) -> bool {
                self.erreicht && self.beweis != 1 && matches!(self.grund, 0 | 33 | 48)
            }
        }

        /// Der Postkasten wohnt auf einer 2-MiB-Stufe, damit die EPT ihn
        /// als ganzes UC-Blatt ueberlagern kann; das Gast-Bild (M6-2)
        /// zwei Stufen darueber bleibt WB-RAM. Kandidaten sind frei
        /// waelzbare Adressen — ist eine besetzt, nimmt Ross die naechste.
        const FENSTER_KANDIDATEN: [u64; 3] = [0x0800_0000, 0x1000_0000, 0x2000_0000];
        /// Das Bild-Fenster wohnt vier MiB ueber dem Postkasten-Fenster.
        const BILD_ABSTAND: u64 = 2 * 0x20_0000;
        /// Seiten, die das Gast-Bild belegt (1,25 MiB).
        const BILD_SEITEN: usize = rosshyp::post::BILD_GROESSE / 4096;
        /// M6-3: die Maße des Gast-Blatts (docs/22 §M6-3, Zweitbau
        /// `scripts/mkguest.py`): acht Seiten, Palette-Echtheitsblock bei
        /// 0x800, Einstieg bei Null, Stackspitze bei 0x8000.
        const BLOB_GROESSE: usize = 0x8000;
        const BLOB_SEITEN: usize = BLOB_GROESSE / 4096;
        const PALETTE_AB: usize = 0x800;
        /// RAM-Deckel der EPT: alles darunter WB (Code, Daten, Tafeln).
        const RAM_BIS: u64 = 3 << 30;
        /// Raum-Deckel der EPT: darueber UC (Bildstreifen, Geratefenster,
        /// Firmware hoch oben) — der Wirt braucht in der Root beides.
        const RAUM_BIS: u64 = 64 << 30;
        /// Seiten fuer eine Tafel ueber `RAUM_BIS`: PML4 + eine PDPT-Seite
        /// je 512 GiB + eine PD-Seite je GiB-Rahmen.
        const TAFEL_SEITEN: usize =
            1 + (RAUM_BIS / (1 << 30)).div_ceil(512) as usize + (RAUM_BIS / (1 << 30)) as usize;
        /// M6-3: die EPT braucht eine PT-Seite mehr als die Gast-Tafel —
        /// die umgelenkte Null-Stufe wird in 4-KiB-Einträgen gespiegelt.
        const EPT_SEITEN: usize = TAFEL_SEITEN + 1;

        /// Ein Herzschlag wert frischen Speicher unter der Kappe — jede
        /// Allokation beim rechten Namen gemeldet, keine still.
        fn seiten_unten(
            bs: &BootServices,
            anzahl: usize,
            wer: &str,
        ) -> Result<u64, alloc::string::String> {
            bs.allocate_pages(
                AllocateType::MaxAddress(0x3FFF_FFFF),
                MemoryType::LOADER_DATA,
                anzahl,
            )
            .map_err(|_| alloc::format!("{wer}: {anzahl} Seiten unter der Kappe nicht_allocierbar"))
        }

        /// Das Ruestzeug holen: Seiten belegen, Postkasten auf einer
        /// 2-MiB-Stufe suchen, alles nullen, was der CPU sehen wird.
        fn ruestzeug_holen(bs: &BootServices) -> Result<Ruestzeug, alloc::string::String> {
            let vmxon = seiten_unten(bs, 2, "VMXON-/VMCS-Bereich")?;
            let io_bitmapa = seiten_unten(bs, 2, "IO-Bitmap A/B")?;
            let blaetter = seiten_unten(bs, BLOB_SEITEN, "Gast-Blatt")?;
            let tafel = seiten_unten(bs, TAFEL_SEITEN, "Gast-Seitentafel")?;
            let ept_basis = seiten_unten(bs, EPT_SEITEN, "EPT-Bild")?;
            let bilder = seiten_unten(bs, 3, "Bitmap-Seiten")?;
            // Fenster und Bild zusammen suchen: nur wer beide Stufen frei
            // vorfindet, wird genommen — ein halbes Ruestzeug bleibt nicht.
            let (fenster, bild) = FENSTER_KANDIDATEN
                .iter()
                .find_map(|&ort| {
                    bs.allocate_pages(AllocateType::Address(ort), MemoryType::LOADER_DATA, 1)
                        .ok()?;
                    match bs.allocate_pages(
                        AllocateType::Address(ort + BILD_ABSTAND),
                        MemoryType::LOADER_DATA,
                        BILD_SEITEN,
                    ) {
                        Ok(gpa) => Some((ort, gpa)),
                        Err(_) => {
                            unsafe {
                                let _ = bs.free_pages(ort, 1);
                            }
                            None
                        }
                    }
                })
                .ok_or_else(|| {
                    alloc::string::String::from("Postkasten/Bild: kein freies Fensterpaar")
                })?;
            unsafe {
                core::ptr::write_bytes(io_bitmapa as *mut u8, 0, 2 * 4096);
                core::ptr::write_bytes(bilder as *mut u8, 0, 3 * 4096);
                // Das Bild startet klar (0 = „kein Pixel gemalt") — die
                // Malprobe nach VMXOFF zaehlt nur echte Palette-Treffer.
                core::ptr::write_bytes(bild as *mut u8, 0, rosshyp::post::BILD_GROESSE);
            }
            Ok(Ruestzeug {
                vmxon,
                vmcs: vmxon + 4096,
                io_bitmapa,
                blaetter,
                tafel,
                ept_basis,
                bilder,
                fenster,
                bild,
            })
        }

        /// M8-2: der Gast-Kaefig. Der Demo-Gast laeuft nicht mehr nur
        /// einmal, sondern dreimal hinter einander im selben Boot: ein
        /// gesunder Sitz, ein absichtlich kaputter (Gast-Anweisungzeiger im
        /// ungemappten Niemandsland), wieder ein gesunder. Bewiesen wird
        /// damit, dass der Wirt einen abstuerzenden Gast **isoliert** —
        /// sauberer VMXOFF, das Ruestzeug wird je Sitz voll zurueckgegeben —
        /// und der **naechste Gast trotzdem startet**. Ein Fehlschlag wird
        /// nur benannt; der Boot kippt nie.
        fn gast_versuch(bs: &BootServices, f: &Faehigkeiten, saetze: &SteuerSaetze) {
            let Some(gast) = super::disks::datei_lesen(bs, "/guest.bin") else {
                uefi::println!(
                    "Ross meldet Gast-Absage: /guest.bin nicht in der Btrfs-Root — Kaefig vertagt."
                );
                return;
            };
            // Sitz 1 — gesund: der Demo-Gast malt und hebt den Herzschlag.
            uefi::println!("Ross meldet Gast-Kaefig: Sitz 1 (gesund) beginnt.");
            let mut e1 = GastErgebnis::default();
            gast_sitz(bs, f, saetze, &gast, false, &mut e1);
            // Sitz 2 — kaputt: derselbeBlob, aber der Einstieg liegt im
            // ungemappten Niemandsland; der Ausstieg muss den Rechner
            // ueberleben lassen, nicht den Boot kippen.
            uefi::println!("Ross meldet Gast-Kaefig: Sitz 2 (kaputt) beginnt.");
            let mut e2 = GastErgebnis::default();
            gast_sitz(bs, f, saetze, &gast, true, &mut e2);
            // Sitz 3 — gesund: startet nach dem Absturz wieder sauber durch,
            // beweist das der Kaefig keinen Blatt- oder VMX-Zustand leckt.
            uefi::println!("Ross meldet Gast-Kaefig: Sitz 3 (gesund) beginnt.");
            let mut e3 = GastErgebnis::default();
            gast_sitz(bs, f, saetze, &gast, false, &mut e3);

            let urteil = e1.gesund() && e2.isoliert() && e3.gesund();
            uefi::println!(
                "Ross meldet Gast-Kaefig: gesund1={} isoliert={} gesund2={} (Grund {}/{}/{}).",
                e1.gesund(),
                e2.isoliert(),
                e3.gesund(),
                e1.grund,
                e2.grund,
                e3.grund,
            );
            if urteil {
                uefi::println!(
                    "Ross meldet Gast-Kaefig: 3/3 — gesunder Gast, kaputter isoliert, naechster Gast startet. Wirt ueberlebt."
                );
            } else {
                uefi::println!(
                    "Ross meldet Gast-Kaefig: Abweichung — Rechner laeuft weiter, Kaefig-Urteil offen."
                );
            }
        }

        /// M8-2: ein einzelner Gast-Sitz — eine volle VMXON→Gast→VMXOFF-
        /// Sitzung mit dem übergebenen Gastbild. Das VMCS wird aus dem
        /// Fuellplan gebaut, VMLAUNCH treibt den Demo-Gast, und der
        /// Vorwegnahme-Timer hebt nach spaetestens zwei Ausstiegen den
        /// Herzschlag aus dem Postkasten (M6-1b(3)). `kaputt` stellt die
        /// Gast-Anweisungzeiger absichtlich ins ungemappte Niemandsland
        /// jenseits von `RAUM_BIS`, damit dieser Sitz deterministisch als
        /// Absturz endet (Ausnahme oder EPT-Verletzung) — der Weg, den der
        /// Käfig nutzt, um Isolation zu beweisen. Das Ergebnis landet in
        /// `ergebnis`; jede Abbruch- und Erfolgsbahn gibt das Rüstzeug
        /// vollständig zurück (kein Zustands-Leck über die Sitze).
        fn gast_sitz(
            bs: &BootServices,
            f: &Faehigkeiten,
            saetze: &SteuerSaetze,
            gast: &[u8],
            kaputt: bool,
            ergebnis: &mut GastErgebnis,
        ) {
            // Plausibilitätsprüfung gegen den Wortlaut des Zweitbaus
            // (scripts/mkguest.py, M6-3b): das Bild ist jetzt das volle
            // Gast-Blatt — acht Seiten, Einstieg bei Null. Wortlaut:
            // Einstieg `mov rsi,rdi` (48 89 FE), Fenster-Lesezug
            // `mov r10,[rsi+40]` (4C 8B 56 28 — REX.R traegt R10), der
            // echte Bildschreibzug `mov [r10],edx` (41 89 12 — rm=010 mit
            // REX.B; `mov [rdi],eax` als 89 07 waere die Register-Form,
            // und die ist hier nicht gemeint: der Blob malt ueber [r10])
            // und das unerreichte hlt (F4) im Code. Seit M6-3b wohnt das
            // Geraet auf MMIO: der Blob erreicht es nur in moffs-Form
            // (`67 A1`/`67 A3`, 32-Bit-Adresse), die Pruefkette verlangt
            // mindestens einen Schreibzug `mov [0xE000_0000],eax`
            // (67 A3 00 00 00 E0) — wer stattdessen noch E/A tut, ist ein
            // veralteter Blob und landet nie im Gast-RIP. Der Palette-
            // Echtheitsblock liegt fest bei 0x800; zwischen ihm und der
            // Ton-Tabelle bei 0x1000 darf nur Null wohnen.
            const PAL_BYTE: usize = rosshyp::post::PALETTE.len() * 4;
            let mut palette_bytes = [0u8; PAL_BYTE];
            for (i, wort) in rosshyp::post::PALETTE.iter().enumerate() {
                palette_bytes[i * 4..i * 4 + 4].copy_from_slice(&wort.to_le_bytes());
            }
            if gast.len() != BLOB_GROESSE
                || !gast.len().is_multiple_of(4)
                // Einstieg `mov rsi, rdi` (48 89 FE) muss im Code stehen.
                || !gast[..PALETTE_AB]
                    .windows(3)
                    .any(|feld| feld == [0x48, 0x89, 0xFE])
                || !gast[..PALETTE_AB]
                    .windows(4)
                    .any(|feld| feld == [0x4C, 0x8B, 0x56, 40])
                // Der Bildschreibzug muss die echte [r10]-Form tragen
                // (41 89 12): 89 07 (mod=00, rm=111) waerte die absolute
                // disp32-Adresse — der Gast malte ins Nichts.
                || !gast[..PALETTE_AB]
                    .windows(3)
                    .any(|feld| feld == [0x41, 0x89, 0x12])
                // M6-3b: der Geraetesprechzug muss in MMIO-moffs-Form
                // (67 A3 00 00 00 E0 = mov [0xE000_0000],eax) im Code
                // stehen — ein Blob ohne diesen Zug spricht kein Geraet.
                || !gast[..PALETTE_AB]
                    .windows(6)
                    .any(|feld| feld == [0x67, 0xA3, 0x00, 0x00, 0x00, 0xE0])
                || !gast[..PALETTE_AB].contains(&0xF4)
                || gast[PALETTE_AB..PALETTE_AB + PAL_BYTE] != palette_bytes
                || gast[PALETTE_AB + PAL_BYTE..0x1000].iter().any(|&b| b != 0)
            {
                uefi::println!(
                    "Ross meldet Gast-Absage: Bild unplausibel ({} Bytes) — VMLAUNCH vertagt.",
                    gast.len()
                );
                return;
            }
            let r = match ruestzeug_holen(bs) {
                Ok(r) => r,
                Err(wort) => {
                    uefi::println!("Ross meldet Gast-Absage: {wort}.");
                    return;
                }
            };
            unsafe {
                // Beide Bereiche erst voellig nullen — KVM liest beim
                // VMPTRLD auch das Wort hinter der Kennung als
                // Schatten-VMCS-Anzeiger, und die Vergabe loescht nicht.
                core::ptr::write_bytes(r.vmxon as *mut u8, 0, 4096);
                core::ptr::write_bytes(r.vmcs as *mut u8, 0, 4096);
                (r.vmxon as *mut u32).write_volatile(f.vmcs_kennung);
                (r.vmcs as *mut u32).write_volatile(f.vmcs_kennung);
                core::ptr::write_bytes(r.blaetter as *mut u8, 0, BLOB_GROESSE);
                core::ptr::copy_nonoverlapping(gast.as_ptr(), r.blaetter as *mut u8, gast.len());
            }
            let altes_kr4 = kr4_lesen();
            kr4_schreiben(altes_kr4 | (1 << 13));
            if vmxon_auf(r.vmxon) != 0 {
                uefi::println!("Ross meldet Gast-Absage: VMXON fuer den Gastlauf fehlgeschlagen.");
                kr4_schreiben(altes_kr4);
                r.gebe_frei(bs);
                return;
            }
            // Immer zurueck in die Nicht-Root — auch auf jedem Fehlweg.
            // M8-2: auf jedem dieser Wege geht das Ruestzeug voll zurueck,
            // damit ein abgebrochener Sitz dem naechsten keinen Speicher
            // unter der Kappe vorenthaelt.
            let ausstieg = |wort: alloc::string::String| {
                vmxoff();
                kr4_schreiben(altes_kr4);
                r.gebe_frei(bs);
                uefi::println!("Ross meldet Gast-Absage: {wort}.");
            };
            if unsafe { ross_vmclear(r.vmcs) } != 0 {
                ausstieg("VMCLEAR abgelehnt".into());
                return;
            }
            let kenn = unsafe { ross_vmptrld(r.vmcs) };
            if kenn != 0 {
                // Kenn 1 = CF, 2 = ZF (VMfailInvalid: Kennung, Ausrichtung
                // oder Kappe), 3 = beides.
                ausstieg(alloc::format!("VMPTRLD abgelehnt (Kenn {kenn})"));
                return;
            }
            // Der Wirtszustand wird JETZT gelesen — nach dem Kr4-VMXE,
            // damit die Pflichtbit des Gast-VMCS zur Wahrheit passt.
            let wirt_kr0 = kr0_lesen();
            let wirt_kr3 = kr3_lesen();
            let wirt_kr4 = kr4_lesen();
            let wirt_efer = lies_msr(0xC000_0080);
            let wirt_pat = lies_msr(0x277);
            let wirt_fs_basis = lies_msr(0xC000_0100);
            let wirt_gs_basis = lies_msr(0xC000_0101);
            let (cs, ss, ds, es, fs, gs, tr) = selektoren_lesen();
            let ept = match Ept::baue(
                r.ept_basis,
                RAM_BIS,
                RAUM_BIS,
                &[r.fenster],
                // M6-3: die Null-Stufe umgelenkt — die ersten acht
                // Gast-Seiten wohnen auf dem Blatt, der Blob braucht
                // seine absoluten Zeilen von Null an (docs/22 §M6-3).
                Some((r.blaetter, BLOB_SEITEN)),
                // M6-3b: das Geraetefenster als Loch — die Stufe bei
                // GERAET_BIS traegt keinen Eintrag, jede Berührung ist
                // ein EPT-Ausstieg, den Ross beantwortet (docs/22).
                Some(rosshyp::ton::GERAET_BASIS),
            ) {
                Ok(e) => e,
                Err(g) => {
                    ausstieg(alloc::format!("EPT-Bau {g:?}"));
                    return;
                }
            };
            if ept.seitenanzahl > EPT_SEITEN {
                ausstieg("EPT-Bild ueberragt die bestellten Seiten".into());
                return;
            }
            let gasttafel = match GastTafel::baue(r.tafel, RAUM_BIS) {
                Ok(t) => t,
                Err(g) => {
                    ausstieg(alloc::format!("Gast-Tafel-Bau {g:?}"));
                    return;
                }
            };
            if gasttafel.seitenanzahl > TAFEL_SEITEN {
                ausstieg("Gast-Tafel ueberragt die bestellten Seiten".into());
                return;
            }
            unsafe {
                core::ptr::copy_nonoverlapping(
                    ept.bild.as_ptr(),
                    r.ept_basis as *mut u64,
                    ept.bild.len(),
                );
                core::ptr::copy_nonoverlapping(
                    gasttafel.bild.as_ptr(),
                    r.tafel as *mut u64,
                    gasttafel.bild.len(),
                );
            }
            let betrieb = Betrieb {
                saetze: *saetze,
                eptp: Ept::zeiger(r.ept_basis),
                io_bitmapa: r.io_bitmapa,
                gast_kr3: GastTafel::zeiger(r.tafel),
                gast_rip: if kaputt {
                    // M8-2-Isolationsbeweis: jenseits von RAUM_BIS liegt
                    // weder in der Gast-Tafel noch in der EPT ein Rahmen —
                    // der erste Instruktionssprung des Gasts steigt als
                    // Ausnahme oder EPT-Verletzung aus, nie als stummer
                    // Dreifachfehler. Der Halteweg laeuft durch denselben
                    // Ausstiegs-Haelter wie jeder gesunde Gast.
                    RAUM_BIS + 0x1000
                } else {
                    0
                },
                gast_stack_spitze: BLOB_GROESSE as u64,
                gast_pat: gast_pat_rein(wirt_pat),
                // Diagnose M6-2a: #BP(3), #UD(6), #GP(13), #PF(14) werden
                // zu Ausstiegen (Grund 0) — sonst baut jeder davon im
                // Gast still einen Triple Fault, und der Wirt sieht nur
                // Grund 2 ohne jeden Vektor.
                ausnahme_bild: (1 << 3) | (1 << 6) | (1 << 13) | (1 << 14),
                wirt_kr0,
                wirt_kr3,
                wirt_kr4,
                wirt_pat,
                wirt_efer,
                wirt_cs: cs,
                wirt_ss: ss,
                wirt_ds: ds,
                wirt_es: es,
                wirt_fs: fs,
                wirt_gs: gs,
                wirt_tr: tr,
                wirt_fs_basis,
                wirt_gs_basis,
                wirt_gdtr_basis: gdtr_basis(),
                wirt_idtr_basis: idtr_basis(),
                wirt_rip: ross_trampolin as *const () as u64,
                wirt_stack_spitze: core::ptr::addr_of!(WIRT_STAPEL.feld) as u64 + 4096,
                preemption_wert: 0x00FF_FFFF,
            };
            let plan = match fuellplan(&betrieb, f) {
                Ok(p) => p,
                Err(g) => {
                    ausstieg(alloc::format!("Fuellplan {g:?}"));
                    return;
                }
            };
            if let Err(g) = plan.pruefe_eingang() {
                ausstieg(alloc::format!("Vorpruefung {g:?}"));
                return;
            }
            // IO- und MSR-Bitmaps: drei Null-Seiten — der Demo-Gast soll
            // weder an Ports noch an MSRs ruetteln, und die Einlasspruefung
            // verlangt gueltige Adressen, wenn die Steuerbits sie nutzen.
            let bitmaps = [
                (u64::from(vmcs_feld::IO_BITMAP_A), r.bilder),
                (u64::from(vmcs_feld::IO_BITMAP_B), r.bilder + 4096),
                (u64::from(vmcs_feld::MSR_BITMAP), r.bilder + 8192),
            ];
            // Ein Anlauf genuegt: der Fuellplan schaerft die zweite Hand
            // mit Bit 31 der ersten, wie KVMs `nested_cpu_has2` es
            // verlangt — ohne dieses Bit liest der Wirt EPT und UG gar
            // nicht, und jeder Einlass endete als „ungueltiger
            // Gastzustand" (Grund 33, Folge 0). Beweis M6-1b(3): der
            // Herzschlag waechst ueber zwei Ausstiege (Vorwegnahme-
            // Timer, Grund 52).
            let kenn: u64;
            let lauf;
            unsafe {
                // VMCLEAR entlaedt den Startvermerk des letzten Ausstiegs,
                // VMPTRLD setzt das VMCS wieder als aktuell — dann
                // erzaehlt der Plan alle Felder neu.
                if ross_vmclear(r.vmcs) != 0 {
                    ausstieg("Anlauf: VMCLEAR abgelehnt".into());
                    return;
                }
                if ross_vmptrld(r.vmcs) != 0 {
                    ausstieg("Anlauf: VMPTRLD abgelehnt".into());
                    return;
                }
                for (kod, wert) in plan.eintraege() {
                    let vk = ross_vmwrite(u64::from(*kod), *wert);
                    if vk != 0 {
                        // Kenn 1 = CF (VMfailInvalid — kein aktuelles
                        // VMCS), 2 = ZF (VMfailValid — Feldkodierung
                        // reserviert oder verwaist), 3 = beides.
                        ausstieg(alloc::format!(
                            "Anlauf: VMWRITE bei Feld {kod:#010X} abgelehnt (Kenn {vk})"
                        ));
                        return;
                    }
                }
                for (kod, ort) in bitmaps {
                    let vk = ross_vmwrite(kod, ort);
                    if vk != 0 {
                        ausstieg(alloc::format!(
                            "Anlauf: VMWRITE Bitmap {kod:#06X} abgelehnt (Kenn {vk})"
                        ));
                        return;
                    }
                }
                // Selbsttest nach der Fuellung (Lehre aus M6-1b):
                // VMWRITEs auf reservierte Feldendungen verwirft KVM
                // still — dieser Abgleich holt jeden solchen Fehlwurf
                // als genauen Feldbeleg zurueck.
                for pflicht in [
                    vmcs_feld::WIRT_TR,
                    vmcs_feld::WIRT_KR0,
                    vmcs_feld::WIRT_KR4,
                    vmcs_feld::WIRT_EFER,
                    vmcs_feld::WIRT_RIP,
                ] {
                    let Some(erwartet) = plan
                        .eintraege()
                        .iter()
                        .find(|e| e.0 == pflicht)
                        .map(|e| e.1)
                    else {
                        ausstieg(alloc::format!(
                            "Anlauf: Selbsttest-Feld {pflicht:#010X} fehlt im Plan"
                        ));
                        return;
                    };
                    let mut gesehen = 0u64;
                    let vk = ross_vmread(u64::from(pflicht), &mut gesehen);
                    if vk != 0 || gesehen != erwartet {
                        ausstieg(alloc::format!(
                            "Anlauf: Selbsttest {pflicht:#010X}: VMCS zeigt {gesehen:#018X}, erwartet {erwartet:#018X} (Kenn {vk})"
                        ));
                        return;
                    }
                }
                // Postkasten fuellen und in den Speicher zurueckholen,
                // damit der Gast nicht auf einer Cache-Zeile alter
                // Fuellung laeuft; Laufblock und Trampolin-Block laden.
                *core::ptr::addr_of_mut!(LAUF) = Lauf {
                    fenster: r.fenster,
                    ..LAUF_ANFANG
                };
                let fk = r.fenster as *mut u64;
                fk.write_volatile(rosshyp::ZAUBER);
                fk.add(1).write_volatile(1);
                fk.add(2).write_volatile(0);
                fk.add(3).write_volatile(0);
                fk.add(4).write_volatile(0);
                // M6-2: Schacht 5 traegt die Bild-GPA — der Gast liest sie
                // als einzige Kunde davon, wohin er malt (§23 V7).
                fk.add(5).write_volatile(r.bild);
                // Kanarienvoegel: das ganze Bild traegt 0xCAFEB0BA —
                // bleibt es blaupaletten-frei, hat der Gast nie aufgerufen;
                // jedes Palette-Wort nach dem Lauf stammt von ihm allein.
                let k = r.bild as *mut u32;
                for i in 0..rosshyp::post::BILD_GROESSE / 4 {
                    k.add(i).write_volatile(0xCAFE_B0BA);
                }
                core::arch::asm!("wbinvd", options(nostack));
                let zeiger = core::ptr::addr_of_mut!(ROSS_LAUF);
                (*zeiger)[0] = r.vmcs;
                (*zeiger)[1] = r.fenster;
                // M6-3: das lebende Geraet ueber den Lauf legen — der
                // Handler holt es aus der Zelle und fasst nie selbst den
                // Heap an; das Blatt ist die Grundlage seiner Zugriffe.
                let ton_kaestchen = alloc::boxed::Box::new(rosshyp::ton::VirtioTon::neu());
                core::ptr::addr_of_mut!(ROSS_TON)
                    .write_volatile(alloc::boxed::Box::into_raw(ton_kaestchen));
                core::ptr::addr_of_mut!(ROSS_TON_BLATT).write_volatile(r.blaetter);
                kenn = ross_vmx_durchlauf();
                lauf = *core::ptr::addr_of!(LAUF);
            }
            // M6-3: Geraete-Belege ernten — Zahlen und Strom, danach gibt
            // Ross den Kasten zurueck und die Zelle wird wieder leer: kein
            // Port findet spaeter je ein lebendes Geraet. Die lokale Ernte
            // fuehrt keinen Namen, der die gleichnamige Function
            // (`ton_beleg()`) verdecken koennte.
            let ton_ernte = unsafe {
                let zeiger = core::ptr::addr_of!(ROSS_TON).read_volatile();
                if zeiger.is_null() {
                    None
                } else {
                    let ton = &*zeiger;
                    let beleg = TonBeleg {
                        ctrl_anzahl: ton.ctrl_anzahl,
                        tx_anzahl: ton.tx_anzahl,
                        letzter_ctrl: ton.letzter_ctrl,
                        letzter_status: ton.letzter_status,
                        io_ein: lauf.io_ein,
                        io_aus: lauf.io_aus,
                        pcm: ton.gast_ton().to_vec(),
                    };
                    core::ptr::addr_of_mut!(ROSS_TON).write_volatile(core::ptr::null_mut());
                    drop(alloc::boxed::Box::from_raw(zeiger));
                    Some(beleg)
                }
            };
            unsafe { core::ptr::addr_of_mut!(LETZTER_TON).write(ton_ernte.clone()) };
            uefi::println!(
                "Ross meldet Anlauf: Kenn {kenn} roh {:#X} Grund {:#X} Folge {:#X} Beweis {}.",
                lauf.roh,
                lauf.grund,
                lauf.meldung,
                lauf.beweis
            );
            // Der Instruktions-Fehler wird VOR VMXOFF gelesen: ausserhalb
            // der Root waere VMREAD verboten (#UD) und der Fehlerbericht
            // wuerde selbst zum Absturz. Bei VMfailInvalid (ZF, kenn & 2)
            // gibt es kein aktuelles VMCS — jedes VMREAD waere dort selbst
            // ein #UD.
            let irr = if kenn != 0 && kenn & 2 == 0 {
                let mut wert = 0u64;
                unsafe {
                    ross_vmread(u64::from(vmcs_feld::BEFEHLS_FEHLER), &mut wert);
                }
                wert
            } else {
                0
            };
            vmxoff();
            kr4_schreiben(altes_kr4);
            if kenn != 0 {
                let was = if kenn <= 11 { "VMLAUNCH" } else { "VMRESUME" };
                uefi::println!(
                    "Ross meldet {was}-Fehler (Kenn {kenn}, Instruktionsfehler {irr:#X}) — Gastlauf nicht angetreten."
                );
                r.gebe_frei(bs);
                return;
            }
            let grund_wort = match lauf.grund {
                0 => alloc::format!(
                    "Ausnahme (Vektor {:#X}, Fehlercode {:#X}, Gast-RIP {:#X}, Meldung {:#X})",
                    lauf.fehler_vektor & 0xFF,
                    lauf.fehler_code,
                    lauf.gast_rip,
                    lauf.meldung
                ),
                48 => "EPT-Verletzung".into(),
                12 => "HLT".into(),
                33 => alloc::format!(
                    "Einlassfehler: ungültiger Gastzustand (Folge {:#X})",
                    lauf.meldung
                ),
                52 => "Vorwegnahme-Timer".into(),
                0xFFFF_FFFF => "VMREAD-Fehler".into(),
                g => alloc::format!(
                    "Grund {g} (Meldung {:#X}, roh {:#X})",
                    lauf.meldung,
                    lauf.roh
                ),
            };
            uefi::println!(
                "Ross meldet Gast-Ausstieg: {} Ausstaege, zuletzt {grund_wort}.",
                lauf.ausaege
            );
            // M14-2 V7: jeder beantwortete EPT-Ausstieg (Grund 48) dieses
            // Gastlaufs ist ein Fund. Der Haelter zaehlte in der Root; erst
            // hier, nach VMXOFF, darf geschrieben werden (kein Druck in der
            // Root). Ohne EPT im Lauf bleibt das Journal unberuehrt (§17:
            // kein Fund erfinden). Ein Satz pro Lauf, mit letzter Gast-Physik.
            if lauf.ept_anzahl > 0 {
                super::journal::melde_gast(48, lauf.gast_phys);
            }
            if lauf.beweis == 1 {
                uefi::println!(
                    "Ross meldet Gast-Schlag: Takt {} -> {} — der Herzschlag wuchs ueber zwei Ausstaege.",
                    lauf.takt_vorher, lauf.takt_zuletzt
                );
            } else {
                uefi::println!(
                    "Ross meldet: kein Gast-Schlag sichtbar (Takt {} -> {}).",
                    lauf.takt_vorher,
                    lauf.takt_zuletzt
                );
            }
            // M6-2a: Hat der Gast gemalt? Der Wirt liest nach VMXOFF drei
            // Zeilen je Streifen an drei Spalten — erst wenn alle 72
            // Stichproben die Palette zeigen, gilt das Bild als bewiesen
            // und M6-2b (die Vollbildkarte) darf es zeigen. Der Postkasten
            // ist cache-kritisch: erst entwaelzen (wbinvd), dann lesen.
            unsafe { core::arch::asm!("wbinvd", options(nostack)) };
            // Bild-Auszahlen: der Kanarienstein (0xCAFEB0BA) muss voll
            // uebermalt sein (Kanarie 0) und jedes Band genau so viele
            // Worte tragen, wie ihm zustehen — lückenlos gemalt, nicht
            // stueckwerk. Die Zahlengenugtuung fuehrt drei Bandfarben;
            // den Rest beweisen die 72 Stichproben.
            let mut kanarie = 0u64;
            let mut blau = 0u64;
            let mut weiss = 0u64;
            let mut schwarz = 0u64;
            unsafe {
                let k = r.bild as *const u32;
                for i in 0..rosshyp::post::BILD_GROESSE / 4 {
                    match k.add(i).read_volatile() {
                        0xCAFE_B0BA => kanarie += 1,
                        0xFF00_00FF => blau += 1,
                        0xFFFF_FFFF => weiss += 1,
                        0xFF00_0000 => schwarz += 1,
                        _ => {}
                    }
                }
            }
            uefi::println!(
                "Ross meldet Bildzaehlung: Kanarie {kanarie} Blau {blau} Weiss {weiss} Schwarz {schwarz}.",
            );
            let mut treffer = 0usize;
            let mut gesamt = 0usize;
            for streifen in 0..rosshyp::post::BILD_STREIFEN {
                for zeile in [0usize, 32, 63] {
                    for spalte in [0usize, 319, 639] {
                        let y = streifen * rosshyp::post::BILD_ZEILEN_PRO_STREIFEN + zeile;
                        let ort = r.bild as usize + (y * rosshyp::post::BILD_BREITE + spalte) * 4;
                        let wert = unsafe { (ort as *const u32).read_volatile() };
                        gesamt += 1;
                        if wert == rosshyp::post::PALETTE[streifen] {
                            treffer += 1;
                        }
                    }
                }
            }
            if treffer == gesamt {
                unsafe { core::ptr::addr_of_mut!(GAST_BILD).write(r.bild) };
                uefi::println!(
                    "Ross meldet Gast-Bild: {treffer}/{gesamt} Probe-Pixel wie die Palette — der Gast malt."
                );
            } else {
                uefi::println!(
                    "Ross meldet Gast-Bild: {treffer}/{gesamt} Probe-Pixel wie die Palette — kein Mal-Beweis."
                );
            }
            // M6-3: Geraete-Belege — was der Kaefig am Tongeraet tat, und
            // der empfangene Strom durch Ross' eigenen HDA-Weg. Der
            // Verzehr (LPIB, Position) ist der Beweis, dass der Ton vom
            // Gast kam und den Controller wirklich durchfloss.
            match ton_beleg() {
                Some(beleg) => {
                    uefi::println!(
                        "Ross meldet Gast-Audio: Steuer {} TX {} — letzte Steuer {:#X}, Status {:#X}; E/A {} rein, {} raus, {} B PCM.",
                        beleg.ctrl_anzahl,
                        beleg.tx_anzahl,
                        beleg.letzter_ctrl,
                        beleg.letzter_status,
                        beleg.io_ein,
                        beleg.io_aus,
                        beleg.pcm.len()
                    );
                    if !beleg.pcm.is_empty() {
                        ton_wiedergabe(bs);
                    }
                }
                None => uefi::println!(
                    "Ross meldet Gast-Audio: kein Geraet erlebt — keine Port-Antwort geflossen."
                ),
            }
            // M8-2: der Sitz ist zu Ende — gesund oder isoliert abgestuerzt,
            // in beiden Faellen hat der Rechner VMXOFF erreicht. Ergebnis
            // ablegen und das Ruestzeug voll zurueckgeben, damit der
            // naechste Sitz im Kaefig frischen Raum vorfindet.
            *ergebnis = GastErgebnis {
                erreicht: true,
                grund: lauf.grund as u32,
                beweis: lauf.beweis,
            };
            r.gebe_frei(bs);
        }

        /// Die Sonde selbst: lesen, deuten, melden.
        pub fn vmx_sonde(bs: &BootServices) {
            if !cpu_vmx() {
                uefi::println!(
                    "VMX-Sonde (M6-1): kein VMX am CPU (Blatt 1, ECX Bit 5 null) — \
                     keine MSR-Ruehrung; Hypervisor-Raste bleibt zu."
                );
                return;
            }
            let m = MsrSatz {
                merkmale: lies_msr(0x3A),
                grund: lies_msr(0x480),
                anker_nadel: lies_msr(0x481),
                anker_trieb: lies_msr(0x482),
                anker_ause: lies_msr(0x483),
                anker_ein: lies_msr(0x484),
                sonstiges: lies_msr(0x485),
                kr0_fixed0: lies_msr(0x486),
                kr0_fixed1: lies_msr(0x487),
                kr4_fixed0: lies_msr(0x488),
                kr4_fixed1: lies_msr(0x489),
                aufzaehlung: lies_msr(0x48A),
                trieb_zweitens: lies_msr(0x48B),
                ept_vpid: lies_msr(0x48C),
                echt_nadel: lies_msr(0x48D),
                echt_trieb: lies_msr(0x48E),
                echt_ause: lies_msr(0x48F),
                echt_ein: lies_msr(0x490),
            };
            // Rohteile für den Leitstand: jede Steuerstufe in Nieder- und
            // Oberhälfte — die Deutung unten ist gegen diese Zeile prüfbar.
            uefi::println!(
                "VMX-Sonde (M6-1) Roh: merkmale {:#018X} nadel {:#018X} trieb {:#018X} \
                 aus {:#018X} ein {:#018X} zweit {:#018X}.",
                m.merkmale,
                m.echt_nadel,
                m.echt_trieb,
                m.echt_ause,
                m.echt_ein,
                m.trieb_zweitens
            );
            uefi::println!(
                "VMX-Sonde (M6-1) Roh2: grund {:#018X} ept_vpid {:#018X} \
                 kr0 {:#018X}/{:#018X} kr4 {:#018X}/{:#018X}.",
                m.grund,
                m.ept_vpid,
                m.kr0_fixed0,
                m.kr0_fixed1,
                m.kr4_fixed0,
                m.kr4_fixed1
            );
            match Faehigkeiten::deute(&m) {
                Ok(f) => {
                    uefi::println!(
                        "VMX-Sonde (M6-1): Kennung {:#X} Groesse {} echte Steuerung {} \
                         — EPT P4 {} 2MiB {} 1GiB {} WB {} Sperre {:#X}.",
                        f.vmcs_kennung,
                        f.vmcs_groesse,
                        f.echte_steurungen,
                        f.ept_geh4,
                        f.ept_2mib,
                        f.ept_1gib,
                        f.ept_wb,
                        m.merkmale & 0b111
                    );
                    let saetze = match SteuerSaetze::demo(&m) {
                        Ok(s) => {
                            uefi::println!(
                                "VMX-Sonde (M6-1): Steuerpaare — nadel {:#X} trieb {:#X} \
                                 zweit {:#X} aus {:#X} ein {:#X} — EPT-Bahn steht.",
                                s.nadel,
                                s.trieb,
                                s.trieb_zweitens,
                                s.ause,
                                s.ein
                            );
                            Some(s)
                        }
                        Err(g) => {
                            uefi::println!("VMX-Sonde (M6-1): Absage — {g:?}");
                            None
                        }
                    };
                    // M6-1b(2): hat die Deutung alles gesagt, darf Ross
                    // in die VMX-Root eintreten — und verlaesst sie im
                    // selben Zug wieder. Der Versuch kann nur scheitern
                    // oder gelingen, nie den Boot kippen lassen.
                    // M6-1b(3): steht die Root, folgt der Gastlauf — das
                    // VMCS wird aus dem Fuellplan gefuellt, VMLAUNCH treibt
                    // den Demo-Gast, und der Vorwegnahme-Timer hebt den
                    // Herzschlag aus dem Postkasten.
                    if vmxon_versuch(bs, &f) {
                        if let Some(s) = &saetze {
                            gast_versuch(bs, &f, s);
                        }
                    }
                }
                Err(g) => uefi::println!("VMX-Sonde (M6-1): Absage — {g:?}"),
            }
        }
    }

    /// Minimale 8x8-Bitmap-Schrift (MSB = linkes Pixel), nur die Zeichen des
    /// Banners. Eine echte Font-Engine (mit Umlauten und Groessen) kommt mit
    /// dem UI-Layer (§19) — fuer M0 reicht dieser Satz, und er dokumentiert
    /// die Regel: der Kernel zeichnet selbst, noch vor jedem Userspace.
    const FONT: &[(u8, [u8; 8])] = &[
        (b' ', [0; 8]),
        (b'0', [0x38, 0x44, 0x8A, 0x92, 0xA2, 0x44, 0x38, 0x00]),
        (b'A', [0x38, 0x44, 0x82, 0x82, 0xFE, 0x82, 0x82, 0x00]),
        (b'C', [0x3C, 0x42, 0x80, 0x80, 0x80, 0x42, 0x3C, 0x00]),
        (b'D', [0xF8, 0x84, 0x82, 0x82, 0x82, 0x84, 0xF8, 0x00]),
        (b'E', [0xFC, 0x80, 0x80, 0xF8, 0x80, 0x80, 0xFC, 0x00]),
        (b'F', [0xFC, 0x80, 0x80, 0xF8, 0x80, 0x80, 0x80, 0x00]),
        (b'G', [0x3C, 0x42, 0x80, 0x8E, 0x82, 0x42, 0x3C, 0x00]),
        (b'H', [0x82, 0x82, 0x82, 0xFE, 0x82, 0x82, 0x82, 0x00]),
        (b'I', [0xFE, 0x18, 0x18, 0x18, 0x18, 0x18, 0xFE, 0x00]),
        (b'K', [0x84, 0x88, 0x90, 0xE0, 0x90, 0x88, 0x84, 0x00]),
        (b'L', [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0xFC, 0x00]),
        (b'M', [0x82, 0xC6, 0xAA, 0x92, 0x82, 0x82, 0x82, 0x00]),
        (b'N', [0x82, 0xC2, 0xA2, 0x92, 0x8A, 0x86, 0x82, 0x00]),
        (b'O', [0x38, 0x44, 0x82, 0x82, 0x82, 0x44, 0x38, 0x00]),
        (b'R', [0x7C, 0x82, 0x82, 0x7C, 0x88, 0x84, 0x82, 0x00]),
        (b'S', [0x3C, 0x42, 0x40, 0x3C, 0x02, 0x42, 0x3C, 0x00]),
    ];

    /// Banner auf den GOP-Framebuffer zeichnen. Ueber den BLT-Pfad
    /// (`BltPixel`), damit Pixelformat und Stride die Firmware konvertiert —
    /// ohne unsafe, ohne Format-Weichen.
    mod splash {
        use super::{vec, BltOp, BltPixel, BltRegion, GraphicsOutput, FONT};
        use uefi::prelude::*;

        const SCALE: usize = 3;
        /// 8 Bitmap-Spalte + 2 Spalten Abstand, skaliert.
        const ADVANCE: usize = 10 * SCALE;

        fn glyph(c: u8) -> [u8; 8] {
            for &(k, rows) in FONT {
                if k == c {
                    return rows;
                }
            }
            [0; 8]
        }

        fn px(buf: &mut [BltPixel], w: usize, x: usize, y: usize, c: BltPixel) {
            if x < w && y * w + x < buf.len() {
                buf[y * w + x] = c;
            }
        }

        fn text(buf: &mut [BltPixel], w: usize, s: &[u8], x0: usize, y0: usize, color: BltPixel) {
            for (i, &c) in s.iter().enumerate() {
                let rows = glyph(c);
                for (r, &row) in rows.iter().enumerate() {
                    for b in 0..8 {
                        if (row >> (7 - b)) & 1 == 1 {
                            for dy in 0..SCALE {
                                for dx in 0..SCALE {
                                    px(
                                        buf,
                                        w,
                                        x0 + i * ADVANCE + b * SCALE + dx,
                                        y0 + r * SCALE + dy,
                                        color,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        fn rect(
            buf: &mut [BltPixel],
            w: usize,
            x0: usize,
            y0: usize,
            wid: usize,
            hei: usize,
            c: BltPixel,
        ) {
            for y in y0..y0 + hei {
                for x in x0..x0 + wid {
                    px(buf, w, x, y, c);
                }
            }
        }

        pub fn banner(
            st: &SystemTable<Boot>,
            mechanismus_ok: bool,
            speicher_ok: bool,
        ) -> Result<(), ()> {
            let bs = st.boot_services();
            let handle = bs
                .get_handle_for_protocol::<GraphicsOutput>()
                .map_err(|_| ())?;
            let mut gop = bs
                .open_protocol_exclusive::<GraphicsOutput>(handle)
                .map_err(|_| ())?;
            let info = gop.current_mode_info();
            let (w, h) = info.resolution();

            let l1 = b"ROSS KERNEL M0";
            let l2 = b"LONG MODE OK";
            let l3: &[u8] = if mechanismus_ok {
                b"MECHANISM OK"
            } else {
                b"MECHANISM FAIL"
            };
            let l4: &[u8] = if speicher_ok {
                b"STORAGE OK"
            } else {
                b"STORAGE FAIL"
            };
            let tw1 = l1.len() * ADVANCE - 2 * SCALE;
            let tw2 = l2.len() * ADVANCE - 2 * SCALE;
            let tw3 = l3.len() * ADVANCE - 2 * SCALE;
            let tw4 = l4.len() * ADVANCE - 2 * SCALE;
            // Zu kleiner Schirm: Malen sauber verweigern statt an usize-
            // Unterlauf (Release: Wraparound) zu glauben. Ab M1 meldet das
            // der Fehlerpfad des Kernels, hier gilt: kein Zeichen, kein Panic.
            // Zeile 4 sitzt bei y3 + 9*SCALE, ihr Fuss bei h/2 + 29*SCALE;
            // die Breite decken l1/l3 ab (beide länger als l4).
            if w < tw1 + 4 * SCALE || h < 58 * SCALE {
                return Err(());
            }

            // Puffer in Fuchsbau-Dunkel, Texte in Knochenweiss und Fuchsorange.
            let mut buf = vec![BltPixel::new(24, 16, 13); w * h];
            let white = BltPixel::new(240, 238, 235);
            let fox = BltPixel::new(232, 89, 12);
            let rot = BltPixel::new(205, 64, 48);

            let y1 = h / 2 - 10 * SCALE;
            let ybar = h / 2 - SCALE;
            let y2 = h / 2 + 3 * SCALE;
            let y3 = h / 2 + 12 * SCALE; // Zeilenhoehe ist 8*SCALE — klare Lücke
            let y4 = h / 2 + 21 * SCALE;

            text(&mut buf, w, l1, (w - tw1) / 2, y1, white);
            rect(&mut buf, w, (w - tw1) / 2, ybar, tw1, SCALE, fox);
            text(&mut buf, w, l2, (w - tw2) / 2, y2, fox);
            // Zeile 3 fuehrt den Selbsttest sichtbar vor — eine Maschine, die
            // ihre eigenen Regeln nicht mehr prueft, darf das nicht unbemerkt tun.
            text(
                &mut buf,
                w,
                l3,
                (w - tw3) / 2,
                y3,
                if mechanismus_ok { white } else { rot },
            );
            text(
                &mut buf,
                w,
                l4,
                (w - tw4) / 2,
                y4,
                if speicher_ok { white } else { rot },
            );

            gop.blt(BltOp::BufferToVideo {
                buffer: &mut buf,
                src: BltRegion::Full,
                dest: (0, 0),
                dims: (w, h),
            })
            .map_err(|_| ())
        }
    }

    /// Firmware-BlockIO auf Ross' `BlockDevice` gemuenzt — der erste echte
    /// Geraetestapel (M2). Ross liest hier nur: geschrieben wird spaeter ueber
    /// eigene Treiber, nicht ueber die Firmware, darum bleibt `write_blocks`
    /// beim ReadOnly-Default. Ein Adapter, der luegt (`Io` statt Abweisung),
    /// wuerde die Read-only-Root zur Deklaration machen — deshalb wird der
    /// Firmware-Fehler 1:1 durchgereicht.
    mod disks {
        use alloc::vec;
        use alloc::vec::Vec;
        use rossblk::probe;
        use rossblk::{gpt, plan, BlockDevice, BlockError};
        use rossbtrfs::Btrfs;
        use rossrecovery::sperren::{Sperren, SPERR_LBA_ABSTAND};
        use uefi::proto::media::block::BlockIO;
        use uefi::table::boot::{BootServices, SearchType};

        /// Ein BlockIO-Handle der Firmware, gekapselt als read-only Ross-Platte.
        pub struct UefiDisk<'a> {
            io: &'a BlockIO,
            media_id: u32,
            bytes_per_lba: usize,
            lbas: u64,
        }

        impl<'a> UefiDisk<'a> {
            /// None, wenn das Geraet kein brauchbares Medium meldet
            /// (kein Medium, Blockgroesse 0, Markierung LastBlock = u64::MAX).
            pub fn new(io: &'a BlockIO) -> Option<Self> {
                let media = io.media();
                if !media.is_media_present() {
                    return None;
                }
                let bytes = media.block_size() as usize;
                if bytes == 0 || media.last_block() == u64::MAX {
                    return None;
                }
                Some(UefiDisk {
                    io,
                    media_id: media.media_id(),
                    bytes_per_lba: bytes,
                    lbas: media.last_block() + 1,
                })
            }
        }

        impl BlockDevice for UefiDisk<'_> {
            fn block_size(&self) -> usize {
                self.bytes_per_lba
            }

            fn block_count(&self) -> u64 {
                self.lbas
            }

            fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
                if out.is_empty() || !out.len().is_multiple_of(self.bytes_per_lba) {
                    return Err(BlockError::BadLength);
                }
                let n = (out.len() / self.bytes_per_lba) as u64;
                let ende = first_lba.checked_add(n).ok_or(BlockError::OutOfRange)?;
                if ende > self.lbas {
                    return Err(BlockError::OutOfRange);
                }
                // Medien-ID mitgeben: wechselt das Medium, scheitert der Read
                // an der Firmware, statt ins neue Medium zu lesen.
                self.io
                    .read_blocks(self.media_id, first_lba, out)
                    .map_err(|_| BlockError::Io)
            }
            // Kein write_blocks: Ross schreibt spaeter selbst — Read-only-Ansicht.
        }

        /// Die Modulsperrliste (§9) ueber alle Ross-Platten dieses Rechners,
        /// zusammengelesen: erst lesen, dann verbraucht der Boot sie — eine
        /// Liste, die niemand liest, ist kein Schutz. Frische Medien melden
        /// `Ok(None)` (leere Liste), ein beschaedigter Datensatz wird benannt
        /// (der Rescue kann ihn reparieren) und der Boot laeuft mit dem
        /// Vertraulichen weiter. Doppelungen zweier Scheiben sind derselbe
        /// Wille — die Liste nimmt sie ohnehin nur einmal auf.
        pub fn sperren_stand(bs: &BootServices) -> Sperren {
            let mut gesamt = Sperren::leer();
            let Ok(handles) = bs.locate_handle_buffer(SearchType::from_proto::<BlockIO>()) else {
                return gesamt;
            };
            for &handle in handles.iter() {
                let Ok(io) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                    continue;
                };
                let Some(dev) = UefiDisk::new(&io) else {
                    continue;
                };
                let dev = &dev as &dyn BlockDevice;
                let Ok(tabelle) = gpt::parse(dev) else {
                    continue;
                };
                let Ok(layout) = plan::resolve(&tabelle) else {
                    continue;
                };
                let Some(state) = layout.state else {
                    continue;
                };
                // Geprüft addiert wie beim Kontentop: eine korrupte Tabelle
                // mit first_lba nahe u64::MAX darf nicht umlaufen.
                let Some(lba) = state.first_lba.checked_add(SPERR_LBA_ABSTAND) else {
                    uefi::println!("Sperrliste: State-Anfang unplausibel — Scheibe uebergangen.");
                    continue;
                };
                match Sperren::lies(dev, lba) {
                    Ok(Some(liste)) => {
                        for name in liste.namen() {
                            let _ = gesamt.sperren(name);
                        }
                    }
                    Ok(None) => {}
                    Err(f) => {
                        uefi::println!(
                            "Sperrliste: Datensatz unlesbar ({f:?}) — Scheibe uebergangen."
                        )
                    }
                }
            }
            gesamt
        }

        /// Groesse einer Platte in MiB — fuer Meldungen, nie fuer Grenzen.
        fn groesse_mb(dev: &dyn BlockDevice) -> u64 {
            dev.block_count().saturating_mul(dev.block_size() as u64) / 1_048_576
        }

        /// Was ueber einer Platte bekannt ist: GPT-Pruefung, Ross-Rollen,
        /// sonst Inhalts-Tipp. `wer` nennt die Quelle in der Meldung.
        pub fn platten_nennen(dev: &dyn BlockDevice, wer: &str) {
            let mb = groesse_mb(dev);
            match gpt::parse(dev) {
                Ok(tabelle) => match plan::resolve(&tabelle) {
                    Ok(layout) => {
                        uefi::println!(
                            "{wer}: {mb} MB — Ross-Layout (Root A ab LBA {}, Root B ab LBA {}, Scratch ab LBA {}).",
                            layout.root_a.first_lba,
                            layout.root_b.first_lba,
                            layout.scratch.first_lba
                        );
                        btrfs_wurzel(dev, wer, &layout);
                    }
                    Err(grund) => {
                        uefi::println!("{wer}: {mb} MB — GPT ohne Ross-Rollen ({grund:?}).");
                        benenne_partitionen(dev, &tabelle);
                    }
                },
                Err(grund) => {
                    // Kein GPT: immerhin den Platteninhalt benennen
                    // (z.B. nacktes FAT-ESP oder eine MBR-Datenplatte).
                    let inhalt = match dev.block_count().checked_sub(1) {
                        Some(letzter) => probe::fs_typ(dev, 0, letzter),
                        None => probe::Fs::Unknown,
                    };
                    uefi::println!(
                        "{wer}: {mb} MB — keine Ross-GPT ({grund:?}, Inhalt: {}).",
                        inhalt.name()
                    );
                }
            }
        }

        /// M2-11: dritter Blick auf die Ross-Platte — tragt eine der
        /// Slot-Partitionen ein mountbares Btrfs? Read-only mounten,
        /// Wurzeleintraege zahlen und `hallo.txt` ueber den
        /// datenpruefsummen-gedeckten Weg lesen und zeigen. Fehlende
        /// Volume-Magie bleibt still (leere Slots sind Normalzustand),
        /// ein angemeckertes Bild wird benannt — der Boot laeuft weiter.
        fn btrfs_wurzel(dev: &dyn BlockDevice, wer: &str, layout: &plan::Layout) {
            for (slot, part) in [("A", &layout.root_a), ("B", &layout.root_b)] {
                let fs = match Btrfs::oeffnen(dev, part.first_lba) {
                    Ok(fs) => fs,
                    Err(rossbtrfs::BtrfsError::KeinBtrfs) => continue,
                    Err(f) => {
                        uefi::println!(
                            "{wer}: Btrfs-Root (Slot {slot}): Mount abgewiesen — {f:?}."
                        );
                        continue;
                    }
                };
                let Ok(eintraege) = fs.liste("/") else {
                    uefi::println!("{wer}: Btrfs-Root (Slot {slot}): Wurzelverzeichnis unlesbar.");
                    continue;
                };
                let mut puffer = [0u8; 64];
                let text = match fs.lies_datei("/hallo.txt", &mut puffer) {
                    Ok(n) => match core::str::from_utf8(&puffer[..n]) {
                        Ok(t) => alloc::string::String::from(t.trim_end()),
                        Err(_) => "(nicht UTF-8)".into(),
                    },
                    Err(_) => "(hallo.txt fehlt)".into(),
                };
                uefi::println!(
                    "{wer}: Btrfs-Root (Slot {slot}): {} Eintraege unter /, /hallo.txt = '{text}'.",
                    eintraege.len()
                );
            }
        }

        /// M3-5: eine Datei bytegenau aus der Btrfs-Root dieser Maschine
        /// lesen — Platte fuer Platte, erst Slot A, dann Slot B. Der
        /// Medien-Spieler (`mod media`) braucht den vollen Inhalt im RAM;
        /// Stuecke ueber 16 MiB gibt der Leser nicht heraus (sie gehoeren
        /// nicht an den DMA-Pfad des Bootvorgangs). None heisst: keine
        /// Ross-Platte traegt die Datei vollstaendig.
        /// Liest `pfad` auf **einer** Platte: GPT, Ross-Plan, Btrfs in Root A
        /// oder B. Dieselbe Logik fuehrt der AHCI-Beweis (M18-1) — identischer
        /// Stapel, getauscht wird nur das Backend; ein Treiberfehler muss den
        /// Inhalt dann aendern, wenn er ihn ueberhaupt aendert.
        pub fn datei_lesen_auf(dev: &dyn BlockDevice, pfad: &str) -> Option<Vec<u8>> {
            const MAX_GROESSE: u64 = 16 * 1024 * 1024;
            let tabelle = gpt::parse(dev).ok()?;
            let layout = plan::resolve(&tabelle).ok()?;
            for part in [&layout.root_a, &layout.root_b] {
                let fs = match Btrfs::oeffnen(dev, part.first_lba) {
                    Ok(fs) => fs,
                    Err(_) => continue,
                };
                let Ok(info) = fs.info(pfad) else {
                    continue;
                };
                if info.groesse == 0 || info.groesse > MAX_GROESSE {
                    continue;
                }
                let mut puffer = vec![0u8; info.groesse as usize];
                if let Ok(n) = fs.lies_datei(pfad, &mut puffer) {
                    if n == info.groesse as usize {
                        return Some(puffer);
                    }
                }
            }
            None
        }

        pub fn datei_lesen(bs: &BootServices, pfad: &str) -> Option<Vec<u8>> {
            let handles = bs
                .locate_handle_buffer(SearchType::from_proto::<BlockIO>())
                .ok()?;
            for &handle in handles.iter() {
                let Ok(io) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                    continue;
                };
                let Some(dev) = UefiDisk::new(&io) else {
                    continue;
                };
                if let Some(inhalt) = datei_lesen_auf(&dev as &dyn BlockDevice, pfad) {
                    // `&dyn BlockDevice` traegt das Trait (rossblk), der
                    // konkrete Zeiger nicht — dieselbe Umwandlung wie in
                    // `btrfs_wurzel`.
                    return Some(inhalt);
                }
            }
            None
        }

        /// Anfang der Scratch-Partition (LBA), falls diese Platte ein
        /// Ross-Layout traegt — Ross' eigenes Schreibgebiet (§7: bei jedem
        /// Boot geleert, kein Verlust durch Schreiben).
        pub fn scratch_anfang(dev: &dyn BlockDevice) -> Option<u64> {
            gpt::parse(dev)
                .ok()
                .and_then(|t| plan::resolve(&t).ok())
                .map(|l| l.scratch.first_lba)
        }

        /// Rollen-Karte einer Ross-Platte (M2-13): die LBA-Bereiche aller
        /// §8-Rollen, State und Depot optional. Grundlage der A/B-Bahn.
        /// (Der Scratch-Bereich steht separat bei `scratch_anfang`.)
        #[derive(Copy, Clone, Debug)]
        pub struct Rollenkarte {
            pub root_a: (u64, u64),
            pub root_b: (u64, u64),
            pub state: Option<u64>,
            /// Letzter LBA der State-Partition (`None` ohne State-Rolle) — die
            /// harte Obergrenze, über die das Journal nie schreiben darf (§17:
            /// keine Nachbarn-Partition über die eigene Grenze hinaus anfassen).
            pub state_letzte: Option<u64>,
            pub depot: Option<(u64, u64)>,
        }

        impl Rollenkarte {
            /// LBA-Bereich der Root-Partition eines Slots.
            pub fn root_fuer(&self, slot: rosslib::Slot) -> (u64, u64) {
                match slot {
                    rosslib::Slot::A => self.root_a,
                    rosslib::Slot::B => self.root_b,
                }
            }
        }

        pub fn rollenkarte(dev: &dyn BlockDevice) -> Option<Rollenkarte> {
            let l = gpt::parse(dev).ok().and_then(|t| plan::resolve(&t).ok())?;
            Some(Rollenkarte {
                root_a: (l.root_a.first_lba, l.root_a.last_lba),
                root_b: (l.root_b.first_lba, l.root_b.last_lba),
                state: l.state.map(|p| p.first_lba),
                state_letzte: l.state.map(|p| p.last_lba),
                depot: l.depot.map(|p| (p.first_lba, p.last_lba)),
            })
        }

        /// Alle BlockIO-Geraete aufraeumen und jedem eine Ross-GPT-Pruefung
        /// antun. Meldungen gehen auf die serielle Konsole; ein Fehler hier
        /// kippt den Boot nie — Unwissenheit ist heute noch erlaubter Zustand,
        /// Luege nicht.
        pub fn platten_suche(bs: &BootServices) {
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<BlockIO>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!("Speicher-Suche: BlockIO-Protokoll nicht auffindbar.");
                    return;
                }
            };
            if handles.is_empty() {
                uefi::println!("Speicher-Suche: keine BlockIO-Geraete gemeldet.");
                return;
            }
            for (i, &handle) in handles.iter().enumerate() {
                let io = match bs.open_protocol_exclusive::<BlockIO>(handle) {
                    Ok(io) => io,
                    Err(_) => {
                        uefi::println!("Speicher-Suche: Disk {i}: BlockIO nicht oeffnbar.");
                        continue;
                    }
                };
                let Some(dev) = UefiDisk::new(&io) else {
                    uefi::println!("Speicher-Suche: Disk {i}: kein brauchbares Medium.");
                    continue;
                };
                platten_nennen(&dev, &alloc::format!("Speicher-Suche: Disk {i}"));
            }
        }

        /// Zeigt bei einer GPT ohne Ross-Rollen, was draufsteht: Typ-GUID
        /// (Tabelle) und Superblock-Magic pro Partition. Reine
        /// Erkennung — gelesen wird dafuer nichts Fremdes.
        fn benenne_partitionen(dev: &dyn BlockDevice, tabelle: &gpt::Gpt) {
            for (j, part) in tabelle.parts().iter().enumerate() {
                let rolle = plan::rollen_name(part.type_guid)
                    .or_else(|| probe::beschreibung(part.type_guid))
                    .unwrap_or("unbekannter Typ");
                let inhalt = probe::fs_typ(dev, part.first_lba, part.last_lba);
                uefi::println!(
                    "  Partition {j}: {rolle} — {} (LBA {}..{})",
                    inhalt.name(),
                    part.first_lba,
                    part.last_lba
                );
            }
        }
    }

    /// Ross' eigener NVMe-Weg (M2-10, docs/07): PCI-Suche ueber das
    /// PciIo-Protokoll der Firmware, dann spricht der Treiber den Controller
    /// selbst — Register, Ringe, PRPs. Das `uefi`-Crate (0.30) kennt PciIo
    /// nicht, darum liegt die Funktionstabelle hier als handgepruefte
    /// Roh-Bindung (PI-Spec; gegen das gebuendelte OVMF edk2-2025.02 aus
    /// MdePkg/Include/Protocol/PciIo.h Feld fuer Feld verglichen).
    mod nvme {
        use super::disks;
        use alloc::format;
        use alloc::string::String;
        use alloc::vec;
        use core::cell::RefCell;
        use core::ffi::c_void;
        use rossblk::zustand::{Bootzustand, MAX_VERSUCHE};
        use rossblk::{BlockDevice, BlockError};
        use rossbtrfs::Btrfs;
        use rosslib::Slot;
        use rossmod::container::Package;
        use rossmod::depot;
        use rossnvme::{Fehler, Geraet, Konfig, Treiber};
        use uefi::proto::unsafe_protocol;
        use uefi::table::boot::{
            AllocateType, BootServices, MemoryType, OpenProtocolAttributes, OpenProtocolParams,
            SearchType,
        };
        use uefi::Status;

        // ---- Roh-Bindung EFI_PCI_IO_PROTOCOL -------------------------------
        //
        // Argument-Typen nach PciIo.h: Width und Operation sind Enums
        // (ABI: u32), Offset bei Pci-Config UINT32, sonst UINT64; Count ist
        // UINTN; EFIAPI-Rufkonvention.

        type FnPoll =
            unsafe extern "efiapi" fn(*mut PciIo, u32, u8, u64, u64, u64, u64, *mut u64) -> Status;
        type FnIoMem =
            unsafe extern "efiapi" fn(*mut PciIo, u32, u8, u64, usize, *mut c_void) -> Status;
        type FnCfg = unsafe extern "efiapi" fn(*mut PciIo, u32, u32, usize, *mut c_void) -> Status;
        type FnCopyMem =
            unsafe extern "efiapi" fn(*mut PciIo, u32, u8, u64, u8, u64, usize) -> Status;
        type FnMap = unsafe extern "efiapi" fn(
            *mut PciIo,
            u32,
            *mut c_void,
            *mut usize,
            *mut u64,
            *mut *mut c_void,
        ) -> Status;
        type FnUnmap = unsafe extern "efiapi" fn(*mut PciIo, *mut c_void) -> Status;
        type FnAllocBuf =
            unsafe extern "efiapi" fn(*mut PciIo, u32, u32, usize, *mut *mut c_void, u64) -> Status;
        type FnFreeBuf = unsafe extern "efiapi" fn(*mut PciIo, usize, *mut c_void) -> Status;
        type FnFlush = unsafe extern "efiapi" fn(*mut PciIo) -> Status;
        type FnGetLoc = unsafe extern "efiapi" fn(
            *mut PciIo,
            *mut usize,
            *mut usize,
            *mut usize,
            *mut usize,
        ) -> Status;
        type FnAttrs = unsafe extern "efiapi" fn(*mut PciIo, u32, u64, *mut u64) -> Status;
        /// Die Spec-Rueckgabe ist ein Status; der HostAddress-Ausgang
        /// traegt die physische BAR-Basis. Ross braucht beides nicht —
        /// die `mem`-Zugriffe rechnen die Basis selbst (nach BAR-Nummer),
        /// und der Linearspeicher kommt aus dem Konfigurationswort.
        /// Der Eintrag erhaelt nur die Vtabelle-Position.
        type FnGetBarAttrs =
            unsafe extern "efiapi" fn(*mut PciIo, u8, *mut *mut c_void, *mut u64) -> Status;
        type FnSetBarAttrs =
            unsafe extern "efiapi" fn(*mut PciIo, u64, u8, *mut u64, *mut u64) -> Status;

        #[repr(C)]
        struct Access {
            read: FnIoMem,
            write: FnIoMem,
        }

        #[repr(C)]
        struct CfgAccess {
            read: FnCfg,
            write: FnCfg,
        }

        /// Das Interface, wie es am Handle haengt. Die Feldreihenfolge ist
        /// die Spec — ungelesene Zeiger sind Layout, nicht Ballast.
        #[repr(C)]
        #[allow(dead_code)]
        #[unsafe_protocol("4cf5b200-68b8-4ca5-9eec-b23e3f50029a")]
        pub struct PciIo {
            poll_mem: FnPoll,
            poll_io: FnPoll,
            mem: Access,
            io: Access,
            pci: CfgAccess,
            copy_mem: FnCopyMem,
            map: FnMap,
            unmap: FnUnmap,
            allocate_buffer: FnAllocBuf,
            free_buffer: FnFreeBuf,
            flush: FnFlush,
            get_location: FnGetLoc,
            attributes: FnAttrs,
            get_bar_attributes: FnGetBarAttrs,
            set_bar_attributes: FnSetBarAttrs,
            rom_size: u64,
            rom_image: *mut c_void,
        }

        /// Width-Wert fuer 32-Bit-Zugriffe (EfiPciIoWidthUint32).
        const W32: u32 = 2;
        /// Width-Wert fuer 16-Bit-Zugriffe (EfiPciIoWidthUint16) — HDA
        /// Register sind nicht breit austauschbar (M2-14).
        const W16: u32 = 1;
        /// Width-Wert fuer 8-Bit-Zugriffe (EfiPciIoWidthUint8).
        const W8: u32 = 0;
        /// Attribute-Maske: IO- und Memory-Decode plus Busmaster.
        const EIN_SCHALTEN: u64 = 0x0100 | 0x0200 | 0x0400;
        /// EfiPciIoAttributeOperationEnable.
        const OP_ENABLE: u32 = 2;
        // M17-2: die Klassen-Konstanten (NVMe, HDA, Netz, Bildwerk) sind
        // weg — kein Treiber deutet mehr selbst am Konfigraum. Zuständig
        // ist allein das Inventar: Bindung in `treiber_tafel`, Fähigkeit
        // in `faehigkeits_tafel`; die Naht fragt `inventar::schleusse`.

        impl PciIo {
            fn ptr(&self) -> *mut PciIo {
                (self as *const PciIo).cast_mut()
            }

            /// 32-Bit-Wort aus dem PCI-Konfigurationsraum.
            unsafe fn cfg(&self, offset: u32) -> Option<u32> {
                let mut wert = 0u32;
                let status = (self.pci.read)(
                    self.ptr(),
                    W32,
                    offset,
                    1,
                    core::ptr::addr_of_mut!(wert).cast(),
                );
                (status == Status::SUCCESS).then_some(wert)
            }

            pub fn hersteller(&self) -> Option<(u16, u16)> {
                unsafe {
                    let id = self.cfg(0)?;
                    Some((id as u16, (id >> 16) as u16))
                }
            }

            /// Roher BAR-Wort aus dem Konfigurationsraum (Diagnose:
            /// hat die Firmware den BAR ueberhaupt zugewiesen?).
            pub fn bar_wort(&self, nr: u8) -> Option<u32> {
                unsafe { self.cfg(0x10 + 4 * nr as u32) }
            }

            /// 32-Bit-Lesung an freier Stelle des Konfigurationsraums —
            /// der Inventar-Walk (M17-1) liest damit Kopf und BARs.
            pub fn cfg_wort(&self, offset: u32) -> Option<u32> {
                unsafe { self.cfg(offset) }
            }

            /// 32-Bit-Schreibung in den Konfigurationsraum. Der Inventar-
            /// Walk braucht sie nur fuer die BAR-Vermessung und zieht den
            /// Ist-Wert sofort wieder zurueck.
            pub fn cfg_schreiben(&self, offset: u32, wert: u32) -> bool {
                let mut wert = wert;
                unsafe {
                    (self.pci.write)(
                        self.ptr(),
                        W32,
                        offset,
                        1,
                        core::ptr::addr_of_mut!(wert).cast(),
                    ) == Status::SUCCESS
                }
            }

            /// Sitz des Geraets (Segment, Bus, Device, Function) direkt von
            /// der Firmware erfragt — das Inventar fuehrt keine eigene
            /// Busnummer.
            pub fn sitz(&self) -> Option<(u8, u8, u8)> {
                let mut segment = 0usize;
                let mut bus = 0usize;
                let mut geraet = 0usize;
                let mut funktion = 0usize;
                let status = unsafe {
                    (self.get_location)(
                        self.ptr(),
                        core::ptr::addr_of_mut!(segment),
                        core::ptr::addr_of_mut!(bus),
                        core::ptr::addr_of_mut!(geraet),
                        core::ptr::addr_of_mut!(funktion),
                    )
                };
                if status != Status::SUCCESS {
                    return None;
                }
                let eng = |wert: usize| u8::try_from(wert).ok();
                Some((eng(bus)?, eng(geraet)?, eng(funktion)?))
            }

            /// Physische Basis eines 32-Bit-Speicher-BARs aus dem
            /// Konfigurationsraum (Typ-Bits abgeblendet, 64-Bit-Slots
            /// werden nicht Unterstuetzt — das Bildwerk fuehrt keiner).
            /// Fuer den Linearspeicher gilt bis ExitBootServices das
            /// 1:1-Identity-Mapping der UEFI-Spec, derselbe Zeiger gilt
            /// fuer CPU und Gerat.
            pub fn bar_basis(&self, nr: u8) -> Option<u64> {
                if !matches!(nr, 0 | 2 | 4) {
                    return None;
                }
                let wert = unsafe { self.cfg(0x10 + 4 * nr as u32)? };
                let basis = (wert & !0xF) as u64;
                (basis != 0).then_some(basis)
            }

            /// Memory-, IO- und Busmaster-Decode einschalten.
            pub fn einschalten(&self) -> bool {
                unsafe {
                    (self.attributes)(self.ptr(), OP_ENABLE, EIN_SCHALTEN, core::ptr::null_mut())
                        == Status::SUCCESS
                }
            }

            /// 32-Bit-Wort aus einem beliebigen Speicher-BAR. Achtung
            ///ABI (M5-1b, am EDK2-Vorbild verifiziert): Das Protokoll
            /// nimmt den dritten Argument-Slot als BAR-Nummer und den
            /// Offset innerhalb dieses BARs — es rechnet die BAR-Basis
            /// selbst hinzu und prueft die Grenze. Ross' fruehere
            /// Zugriffe fuhren fest BAR 0; das Bildwerk liegt mit seinen
            /// Feldern auf BAR 2. Ein abgelehnter Zugriff liefert
            /// `0xFFFF_FFFF`.
            pub fn bar_lesen(&self, bar: u8, off: u64) -> u32 {
                let mut wert = 0xFFFF_FFFFu32;
                let status = unsafe {
                    (self.mem.read)(
                        self.ptr(),
                        W32,
                        bar,
                        off,
                        1,
                        core::ptr::addr_of_mut!(wert).cast(),
                    )
                };
                if status == Status::SUCCESS {
                    wert
                } else {
                    0xFFFF_FFFF
                }
            }

            pub fn bar_schreiben(&self, bar: u8, off: u64, wert: u32) {
                unsafe {
                    let mut wert = wert;
                    let _ = (self.mem.write)(
                        self.ptr(),
                        W32,
                        bar,
                        off,
                        1,
                        core::ptr::addr_of_mut!(wert).cast(),
                    );
                }
            }

            /// 16-Bit-Wort aus einem beliebigen Speicher-BAR — die
            /// Bochs-Felder sind 16 Bit breit; ein 32-Bit-Griff wuerfe
            /// Muell ins Nachbarregister. Abgelehnter Zugriff: 0xFFFF.
            pub fn bar_lesen16(&self, bar: u8, off: u64) -> u16 {
                let mut wert = 0xFFFFu16;
                let status = unsafe {
                    (self.mem.read)(
                        self.ptr(),
                        W16,
                        bar,
                        off,
                        1,
                        core::ptr::addr_of_mut!(wert).cast(),
                    )
                };
                if status == Status::SUCCESS {
                    wert
                } else {
                    0xFFFF
                }
            }

            pub fn bar_schreiben16(&self, bar: u8, off: u64, wert: u16) {
                unsafe {
                    let mut wert = wert;
                    let _ = (self.mem.write)(
                        self.ptr(),
                        W16,
                        bar,
                        off,
                        1,
                        core::ptr::addr_of_mut!(wert).cast(),
                    );
                }
            }

            /// 8-Bit-Byte aus einem beliebigen Speicher-BAR (EDID-Fenster
            /// wie Schaltbytes). Abgelehnter Zugriff: 0xFF.
            pub fn bar_lesen8(&self, bar: u8, off: u64) -> u8 {
                let mut wert = 0xFFu8;
                let status = unsafe {
                    (self.mem.read)(
                        self.ptr(),
                        W8,
                        bar,
                        off,
                        1,
                        core::ptr::addr_of_mut!(wert).cast(),
                    )
                };
                if status == Status::SUCCESS {
                    wert
                } else {
                    0xFF
                }
            }

            /// 8-Bit-Byte in einen beliebigen Speicher-BAR.
            pub fn bar_schreiben8(&self, bar: u8, off: u64, wert: u8) {
                unsafe {
                    let mut wert = wert;
                    let _ = (self.mem.write)(
                        self.ptr(),
                        W8,
                        bar,
                        off,
                        1,
                        core::ptr::addr_of_mut!(wert).cast(),
                    );
                }
            }

            /// 32-Bit-Register aus BAR0 (MMIO-Fenster des Controllers).
            pub fn reg_lesen(&self, off: u64) -> u32 {
                self.bar_lesen(0, off)
            }

            pub fn reg_schreiben(&self, off: u64, wert: u32) {
                self.bar_schreiben(0, off, wert);
            }

            /// 16-Bit-Wort aus BAR0 — HDA-Zeigerregister (CORBWP/RIRBWP).
            pub fn reg_lesen16(&self, off: u64) -> u16 {
                self.bar_lesen16(0, off)
            }

            pub fn reg_schreiben16(&self, off: u64, wert: u16) {
                self.bar_schreiben16(0, off, wert);
            }

            /// 8-Bit-Byte aus BAR0 (Schalt- und Statusbytes wie CORBCTL,
            /// RIRBSTS).
            pub fn reg_lesen8(&self, off: u64) -> u8 {
                self.bar_lesen8(0, off)
            }

            pub fn reg_schreiben8(&self, off: u64, wert: u8) {
                self.bar_schreiben8(0, off, wert);
            }
        }

        // ---- Ross' Geraet-Naht auf UEFI ------------------------------------

        /// Das `rossnvme`-Geraet auf echtem Blech: Register laufen durch
        /// PciIo-BAR0, Speicherzugriffe direkt — bis ExitBootServices ist
        /// der Adressraum 1:1 identisch gemappt (UEFI-Spec), dieselbe
        /// Seitenadresse gilt fuer CPU und Controller.
        pub struct UefiGeraet<'a> {
            pci: &'a PciIo,
            bs: &'a BootServices,
        }

        impl Geraet for UefiGeraet<'_> {
            fn reg_lesen(&mut self, off: u32) -> u32 {
                self.pci.reg_lesen(u64::from(off))
            }

            fn reg_schreiben(&mut self, off: u32, wert: u32) {
                self.pci.reg_schreiben(u64::from(off), wert);
            }

            fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
                // Identisches Mapping garantiert; Quellen sind Boot-Services-
                // Speicher und unsere eigenen Seiten (M2-10-Tor).
                let quelle = unsafe { core::slice::from_raw_parts(adr as *const u8, ziel.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
                let ziel = unsafe { core::slice::from_raw_parts_mut(adr as *mut u8, quelle.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
                // Der Vertrag von `Geraet::seite_allozieren`: Seiten kommen
                // nullgefuellt — UEFI garantiert das nicht, Ross schon. Der
                // Phasen-Zaehler der Completion-Ringe setzt Null voraus.
                let adr = self
                    .bs
                    .allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, 1)
                    .map_err(|_| Fehler::SeiteVoll)?;
                unsafe { core::ptr::write_bytes(adr as *mut u8, 0, 4096) };
                Ok(adr)
            }
        }

        /// Prallpuffer in Seiten (128 KiB): die rossblk-Leser liefern
        /// beliebige Heap-Puffer; PRP verlangt Ausrichtung, also laeuft
        /// jeder Transfer ueber diese fest zugewiesenen Seiten.
        const PRALL_SEITEN: usize = 32;

        /// Der Controller als read-only Ross-Platte: der Treiber verlangt
        /// `&mut`, die rossblk-Ebene liest ueber `&self` — die Bruelle ist
        /// ein RefCell (die Boot-Suche laeuft eindrahtig).
        struct NvmePlatte<'a> {
            treiber: RefCell<Treiber<UefiGeraet<'a>>>,
            bs: &'a BootServices,
            pci: &'a PciIo,
            prall: u64,
            block: usize,
            nsze: u64,
        }

        /// Die Seriennummer, die eine NVMe-Platte als Ross' **Akte-Medium**
        /// erklärt (M14-3): was der Betreiber ihr physisch eingestanzt hat
        /// (QEMU: `-device nvme,serial=...`) — Geräte-Identität, kein Deuten
        /// aus Name oder Länge (§17). Nichts folgt aus ihr, insbesondere kein
        /// Export: der geschieht nur auf ausdrücklichen Nutzerbefehl am
        /// Boot-Ende (`journal::akte_auf_befehl`, S-5/V5).
        const WECHSEL_SN: &str = "ROSSJOURNL2";

        /// Die gemerkte Akte-Platte — dieselbe Zeiger-Annahme wie das Journal
        /// seine `SCHEIBE` merkt: gültig bis `ExitBootServices`; der Export
        /// geschieht zuvor.
        static mut WECHSEL: Option<*mut NvmePlatte<'static>> = None;

        /// Gibt es ein erklärtes Akte-Medium? Entscheidet, ob das Boot-Ende
        /// überhaupt fragt — ohne Medium bleibt der Schritt stumm.
        pub fn wechsel_vorhanden() -> bool {
            // Der Wert wird kopiert, nicht referenziert (`static_mut_refs`):
            // dieselbe Naht-Führung wie das Journal seine `SCHEIBE` liest.
            unsafe { WECHSEL }.is_some()
        }

        /// Schreibt die Akte als zusammenhängenden Block an den Anfang des
        /// erklärten Akte-Mediums (LBA 0 — diese Platte trägt kein Ross-Layout,
        /// sonst wäre sie kein Medium geworden, siehe `besuche_controller`),
        /// auf Sektorgröße gepolstert, und bestätigt durch Rücklesung.
        /// Fail-closed an jeder Naht: kein Medium, fehlende Sektorgröße,
        /// Kapazitätsüberschreitung, IO-Fehler oder abweichendes Rücklesebild
        /// ⇒ dann gilt nichts als exportiert (M14-3).
        pub fn akte_schreiben(bytes: &[u8]) -> Result<(), String> {
            unsafe {
                let Some(raw) = WECHSEL else {
                    return Err("kein Akte-Medium vorhanden".into());
                };
                let platte = &mut *raw;
                if bytes.is_empty() || platte.block == 0 {
                    return Err("leere Akte oder fehlende Sektorgroesse".into());
                }
                let gefuellt = bytes.len().div_ceil(platte.block) * platte.block;
                if (gefuellt / platte.block) as u64 > platte.nsze {
                    return Err(format!(
                        "Akte ist {} Byte — uebersteigt das Medium ({} Byte)",
                        bytes.len(),
                        platte.nsze.saturating_mul(platte.block as u64)
                    ));
                }
                let mut gepolstert = bytes.to_vec();
                gepolstert.resize(gefuellt, 0);
                if let Err(f) = platte.write_blocks(0, &gepolstert) {
                    return Err(format!("Schreiben gescheitert — {f:?}"));
                }
                let mut zurueck = alloc::vec![0u8; gefuellt];
                if let Err(f) = platte.read_blocks(0, &mut zurueck) {
                    return Err(format!("Ruecklesung gescheitert — {f:?}"));
                }
                if zurueck != gepolstert {
                    return Err("Ruecklesebild weicht ab — Akte gilt nicht".into());
                }
                Ok(())
            }
        }

        impl BlockDevice for NvmePlatte<'_> {
            fn block_size(&self) -> usize {
                self.block
            }

            fn block_count(&self) -> u64 {
                self.nsze
            }

            fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
                if out.is_empty() || !out.len().is_multiple_of(self.block) {
                    return Err(BlockError::BadLength);
                }
                if first_lba
                    .checked_add((out.len() / self.block) as u64)
                    .ok_or(BlockError::OutOfRange)?
                    > self.nsze
                {
                    return Err(BlockError::OutOfRange);
                }
                match self.lies_stuecke(first_lba, out) {
                    Err(BlockError::Io) if self.erneuaufbau() => {
                        uefi::println!(
                            "NVMe: Controller fremd zurueckgesetzt — Treiber neu aufgebaut, Bahn wieder offen."
                        );
                        self.lies_stuecke(first_lba, out)
                    }
                    r => r,
                }
            }
            // M2-12: Schreibpfad — der Treiber kann, was er beim Lesen schon
            // bewies: Stueck um Stueck durch den Prallpuffer. Ross' Update-
            // Bahn (§8) schreibt spaeter nur in inaktive Slots und Scratch;
            // die Read-only-Wurzel bleibt Sache der Aufrufer-Disziplin.
            fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
                if data.is_empty() || !data.len().is_multiple_of(self.block) {
                    return Err(BlockError::BadLength);
                }
                let ende = first_lba
                    .checked_add((data.len() / self.block) as u64)
                    .ok_or(BlockError::OutOfRange)?;
                if ende > self.nsze {
                    return Err(BlockError::OutOfRange);
                }
                match self.schreibe_stuecke(first_lba, data) {
                    Err(BlockError::Io) if self.erneuaufbau() => {
                        uefi::println!(
                            "NVMe: Controller fremd zurueckgesetzt — Treiber neu aufgebaut, Bahn wieder offen."
                        );
                        self.schreibe_stuecke(first_lba, data)
                    }
                    r => r,
                }
            }
        }

        impl NvmePlatte<'_> {
            /// Lese-Rundgang Stueck fuer Stueck ueber den Prallpuffer.
            fn lies_stuecke(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
                let kap = (PRALL_SEITEN * 4096) / self.block;
                let mut treiber = self.treiber.borrow_mut();
                let mut lba = first_lba;
                let mut rest = out;
                while !rest.is_empty() {
                    let n = usize::min(kap, rest.len() / self.block);
                    let stueck = n * self.block;
                    treiber
                        .leseblocke(lba, n as u64, self.prall)
                        .map_err(|_| BlockError::Io)?;
                    let quelle =
                        unsafe { core::slice::from_raw_parts(self.prall as *const u8, stueck) };
                    rest[..stueck].copy_from_slice(quelle);
                    rest = &mut rest[stueck..];
                    lba += n as u64;
                }
                Ok(())
            }

            /// Schreib-Rundgang, Gegenstueck zu `lies_stuecke`.
            fn schreibe_stuecke(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
                let kap = (PRALL_SEITEN * 4096) / self.block;
                let mut treiber = self.treiber.borrow_mut();
                let mut lba = first_lba;
                let mut rest = data;
                while !rest.is_empty() {
                    let n = usize::min(kap, rest.len() / self.block);
                    let stueck = n * self.block;
                    let prall =
                        unsafe { core::slice::from_raw_parts_mut(self.prall as *mut u8, stueck) };
                    prall.copy_from_slice(&rest[..stueck]);
                    treiber
                        .schreibeblocke(lba, n as u64, self.prall)
                        .map_err(|_| BlockError::Io)?;
                    rest = &rest[stueck..];
                    lba += n as u64;
                }
                Ok(())
            }

            /// M14-2 Nebenbefund (26.12.2026, echter KVM-Boot): der
            /// UEFI-eigene NVMe-Treiber kann den Controller mitten im Boot
            /// neu aufziehen — alle eigenen Queues sind dann fort und die
            /// Tueren ins Leere geklingelt (Schreib timeout). Bewiesen: ein
            /// kompletter Treiber-Neubau bringt die Bahn zurueck. Gilt der
            /// Fehlschlag als fremder Reset, wird genau einmal aufgebaut.
            fn erneuaufbau(&self) -> bool {
                let neu = Treiber::initialisieren(
                    UefiGeraet {
                        pci: self.pci,
                        bs: self.bs,
                    },
                    Konfig::default(),
                )
                .and_then(besorge_namespace);
                match neu {
                    Ok(t) => {
                        *self.treiber.borrow_mut() = t;
                        true
                    }
                    Err(_) => false,
                }
            }
        }

        /// Suche nach NVMe-Controllern und Vorfuehrung des eigenen Treibers:
        /// gemeldet wird Fund wie Fehlschlag, benannt und ohne den Boot zu
        /// kippen.
        pub fn nvme_suche(bs: &BootServices) {
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!("NVMe-Suche: PciIo-Protokoll nicht auffindbar.");
                    return;
                }
            };
            let mut funde = 0usize;
            for &handle in handles.iter() {
                // Ross klassiert jeden PciIo-Kandidaten per GetProtocol-Zugriff
                // und treibt ihn von dort aus selbst. Den frueher zuerst
                // versuchten EXCLUSIVE-Open hat Ross am 18.12.2026 verworfen:
                // er haengt bei dieser OVMF-Version auf dem ICH9-LPC-Handle
                // (Firmware-Schleife in einer Warteschleife auf Port 0x608)
                // und legte still den ganzen Boot still — docs/07. Auf den
                // Controllerklassen (NVMe, HDA) sitzt in dieser Umgebung kein
                // Firmware-Treiber; der Treiber-Reset entlaedt die Firmware
                // zusaetzlich — ihr BlockIO-Handle altert weiter, neue
                // Zugriffe darauf scheitern.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("nvme", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("NVMe-Suche: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                funde += 1;
                if !protokoll.einschalten() {
                    uefi::println!("NVMe: Busmaster nicht aktivierbar — uebersprungen.");
                    continue;
                }
                besuche_controller(bs, &protokoll);
            }
            if funde == 0 {
                uefi::println!("NVMe-Suche: kein NVMe-Controller (Klasse 0108.02) gefunden.");
            }
        }

        /// Ein Controllerbesuch: initialisieren, Visitenkarte, Namespace
        /// pruefen, IO-Queue erzeugen, dann ueber die rossblk-Ebene die
        /// Partitionstafel lesen — das ist die Feuerprobe des eigenen Rings.
        fn besuche_controller(bs: &BootServices, pci: &PciIo) {
            let vid = pci
                .hersteller()
                .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                .unwrap_or_else(|| "unbekannt".into());
            let treiber = match Treiber::initialisieren(UefiGeraet { pci, bs }, Konfig::default()) {
                Ok(t) => t,
                Err(f) => {
                    uefi::println!("NVMe ({vid}): eigener Treiber gescheitert — {f}.");
                    return;
                }
            };
            let wechsel = {
                let karte = treiber.identifikation();
                uefi::println!(
                    "NVMe ({vid}): eigener Treiber steht — SN '{}' MN '{}' NN {}.",
                    karte.sn,
                    karte.mn,
                    karte.nn
                );
                // M14-3: Die Seriennummer erklärt diese Platte zum Akte-Medium.
                // Weiteres folgt aus ihr nicht — schon gar nicht die Erlaubnis
                // zu schreiben (S-5).
                karte.sn == WECHSEL_SN
            };
            let treiber = match besorge_namespace(treiber) {
                Ok(t) => t,
                Err(f) => {
                    uefi::println!("NVMe ({vid}): {f}.");
                    return;
                }
            };
            let Some(ns) = treiber.namespace() else {
                uefi::println!("NVMe ({vid}): kein brauchbarer Namespace.");
                return;
            };
            let prall = match bs.allocate_pages(
                AllocateType::AnyPages,
                MemoryType::LOADER_DATA,
                PRALL_SEITEN,
            ) {
                Ok(a) => a,
                Err(_) => {
                    uefi::println!("NVMe ({vid}): kein Prallpuffer — Stopp.");
                    return;
                }
            };
            let platte: &'static mut NvmePlatte<'static> = unsafe {
                // M14-2: das Journal braucht ein Schreibgerät bis zum Boot-Ende.
                // Die Boot-Services-Tabelle und das PciIo-Protokoll gelten bis
                // ExitBootServices; die 'static-Kappe ist dieselbe bewusste
                // Lüge wie bei ROSS_TON — sicher, solange nichts zuvor die
                // Services verlässt (Ross verlässt sie nicht, „Kein Exit").
                core::mem::transmute::<&mut NvmePlatte<'_>, &'static mut NvmePlatte<'static>>(
                    alloc::boxed::Box::leak(alloc::boxed::Box::new(NvmePlatte {
                        treiber: RefCell::new(treiber),
                        bs,
                        pci,
                        prall,
                        block: ns.block_groesse,
                        nsze: ns.nsze,
                    })),
                )
            };
            // Ab hier läuft alles über den Roh-Zeiger auf dieses geleakte
            // Objekt: die Journal-In-Dienst-Nahme verbraucht die 'static-Leihgabe
            // (`biete_scheibe_an`), das Akte-Medium (M14-3) soll sie behalten —
            // sequenzielle Nutzung, kein gleichzeitiger Alias.
            let rohpunkt = platte as *mut NvmePlatte<'static>;
            unsafe {
                disks::platten_nennen(&*rohpunkt, "NVMe (eigen)");
                schreibpfad_feuerprobe(&mut *rohpunkt, &vid);
                // M21-2-B: die A/B-Bahn läuft nicht mehr hier — sie wartet,
                // bis die **aktive** Tafel entschieden ist (Stand geladen,
                // Wechsel gefragt). Bis dahin ist sie nur vorgemerkt.
                bahn_merken(rohpunkt, vid.clone());
                // M14-2: die Scheibe wird als Journal-Speicher in Dienst genommen
                // (Vorläufer geladen, Gerät gemerkt) — ohne State-Rolle ein Ruheklang.
                super::journal::biete_scheibe_an(&mut *rohpunkt, &vid);
                // M14-3: eine Platte mit Akte-Seriennummer wird nur dann zum
                // Wechselmedium, wenn sie nackt ist — ein Ross-Layout trägt kein
                // Wechselmedium (fail-closed: nie wird eine Systemplatte zum
                // Exportziel, gleich welche Seriennummer sie nennt).
                if wechsel {
                    if disks::rollenkarte(&*rohpunkt).is_some() {
                        uefi::println!(
                            "NVMe ({vid}): Akte-Medium abgelehnt — Traeger hat ein Ross-Layout."
                        );
                    } else {
                        WECHSEL = Some(rohpunkt);
                        uefi::println!(
                            "NVMe ({vid}): Akte-Medium erkannt — nacktes Medium gemerkt, geschrieben wird nur auf Befehl."
                        );
                    }
                }
            }
        }

        /// Die vorgemerkten A/B-Bahnen (Gerätezeiger + Name) — abgearbeitet
        /// erst, wenn die Vertrauenswurzel dieses Boots feststeht (M21-2-B).
        static mut BAHNEN: alloc::vec::Vec<(*mut NvmePlatte<'static>, String)> =
            alloc::vec::Vec::new();

        fn bahn_merken(punkt: *mut NvmePlatte<'static>, wer: String) {
            unsafe {
                let liste = core::ptr::addr_of_mut!(BAHNEN);
                (*liste).push((punkt, wer));
            }
        }

        /// Arbeitet alle vorgemerkten A/B-Bahnen ab — der Aufrufer ruft es
        /// **nach** [`tafel_stand_laden`] und [`tafel_pforte`]: das Depot wird
        /// gegen die aktive Wurzel geprüft, nicht gegen einen vergangenen Stand.
        pub fn bahnen_abarbeiten() {
            unsafe {
                let liste = core::ptr::addr_of_mut!(BAHNEN);
                for (punkt, wer) in (*liste).drain(..) {
                    a_b_bahn(&mut *punkt, &wer);
                }
            }
        }

        /// M2-12 Feuerprobe des Schreibwegs: 4 KiB Muster durch Ross'
        /// eigenen IO-Ring in die Scratch-Partition (LBA) schreiben und
        /// zuruecklesen — nur Bytes-Gleichheit beweist, dass DMA-write,
        /// Tueren und Phasen auch in Gegenrichtung sitzen. Scratch ist
        /// Ross' eigenes, fluechtiges Gebiet (§7), darum ist der Test
        /// verlustfrei. Alles andere als Gleichheit bleibt benannt.
        fn schreibpfad_feuerprobe(platte: &mut NvmePlatte<'_>, vid: &str) {
            let Some(scratch) = disks::scratch_anfang(platte) else {
                uefi::println!("NVMe ({vid}): kein Ross-Layout — Schreibpfad ungeprueft.");
                return;
            };
            let muster: alloc::vec::Vec<u8> = (0..4096u32).map(|i| (i * 7 + 13) as u8).collect();
            if let Err(f) = platte.write_blocks(scratch, &muster) {
                uefi::println!("NVMe ({vid}): Schreibpfad gescheitert — {f:?}.");
                return;
            }
            let mut zurueck = alloc::vec![0u8; 4096];
            if let Err(f) = platte.read_blocks(scratch, &mut zurueck) {
                uefi::println!("NVMe ({vid}): Ruecklesung gescheitert — {f:?}.");
                return;
            }
            if zurueck != muster {
                uefi::println!("NVMe ({vid}): Schreibpfad-Trugschluss — Ruecklesebild weicht ab.");
                return;
            }
            uefi::println!(
                "NVMe ({vid}): Schreibpfad OK — 4 KiB Muster in Scratch (LBA {scratch}) geschrieben und zurueckgelesen."
            );
        }

        // ---- A/B-Bahn auf echtem Medium (M2-13, §8) --------------------------
        //
        // Zustand (rossblk::zustand) auf der State-Partition, Depot
        // (rossmod::depot) auf der Depot-Partition, Schreiben durch den
        // eigenen IO-Ring. Pruefreihenfolge ist Sicherheitsentscheidung:
        // Pruefsumme (Transport), dann Signatur (Bindung), dann Struktur,
        // dann Anti-Rollback — erst danach wird ein Byte geschrieben.

        fn slot_name(s: Slot) -> &'static str {
            match s {
                Slot::A => "A",
                Slot::B => "B",
            }
        }

        /// Die Vertrauenswurzel der A/B-Bahn (M21-2, S-10): die **Starttafel**
        /// (ROSTAF, seq 1) — nicht mehr ein einzelner Schlüssel als Konstante.
        /// Eingebettet ist genau die Datei, die `rossanker/tests/starttafel.rs`
        /// prüft: sie trägt den Verlagsanker aus M13 als `update`-Anker
        /// (Schlüssel unverändert — die Wurzel wird Tafel, das Vertrauen wird
        /// nicht stillschweigend neu gesetzt), den Anlagen-Anker als `akte`-
        /// Anker (M21-2-D: die Geltung des Akten-Signierers kommt aus der
        /// Tafel, nicht mehr aus der Quelltext-Konstante) und einen
        /// `tafel`-Verwaltungsanker (Platzhalter-Saame bis zur besprochenen
        /// Besetzung, docs/39,
        /// offener Punkt 1). Fail-closed: unlesbare Tafel oder kein gültiger
        /// `update`-Anker ⇒ niemand wird beglaubigt (Prüfung != Beglaubigung,
        /// §13-Tor M13 Punkt 5); ein Unbekannt-Schluessel mit gültiger
        /// Signatur fällt durch die Tafel, nicht durch die Krypto allein.
        pub(super) const STARTTAFEL: &[u8] =
            include_bytes!("../../rossanker/fixtures/starttafel.bin");

        /// Die **aktive** Wurzel (M21-2-B): `None` = die eingebrannte Starttafel
        /// gilt, `Some` = eine gewechselte Tafel vom Standgebiet. `WURZEL_LOS`
        /// ist der Fail-closed-Zustand: der Stand meldete einen neueren Stand,
        /// der nicht lesbar gilt — dann kommt **auch die Starttafel nicht mehr**
        /// ins Spiel, denn das wäre ein stilles Rückspiel (docs/39: eine ältere
        /// Tafel gilt nie; Rescue bleibt der einzige Ausweg). Die `'static`-Kappe
        /// ist dieselbe bewusste Annahme wie bei `SCHEIBE` und `WECHSEL`.
        static mut WURZEL: Option<&'static [u8]> = None;
        static mut WURZEL_LOS: bool = false;

        /// Die Bytes der aktuell gültigen Tafel — `None` bedeutet Fail-closed
        /// (keine Wurzel, niemand wird beglaubigt).
        pub(super) fn wurzel_bytes() -> Option<&'static [u8]> {
            unsafe {
                if WURZEL_LOS {
                    return None;
                }
                match WURZEL {
                    Some(stand) => Some(stand),
                    None => Some(STARTTAFEL),
                }
            }
        }

        /// Macht eine geprüfte Tafel-Bytesfolge zur aktiven Wurzel dieses Boots.
        fn wurzel_setzen(bytes: alloc::vec::Vec<u8>) {
            let gesichert: &'static [u8] = alloc::boxed::Box::leak(bytes.into_boxed_slice());
            unsafe { WURZEL = Some(gesichert) };
        }

        /// Benannter Fail-closed-Zustand: kein Stand gilt, niemand wird
        /// beglaubigt; das Ereignis bleibt im Journal (S-3).
        fn stand_defekt(grund: &str) {
            unsafe { WURZEL_LOS = true };
            uefi::println!("Anker-Tafel: {grund} — niemand beglaubigt (fail-closed).");
            super::journal::melde_tafel(grund);
        }

        // Die Grunde der Signatur- und der Verlegerstufe nennt seit M15-2
        // die Pforte selbst — `rosspaket::pforte::Abweisung::grund` trägt
        // den fertigen Journal-Text. Der Kernel legt keine eigene
        // Grund-Raterei mehr neben die Entscheidung (§13-Tor: eine
        // Entscheidung, ein Grund; docs/33).

        /// Alle gültigen Anker, die auf der **aktiven** Tafel die
        /// Verlegerpflicht tragen: das gültige `update` (System) und die
        /// gültigen `modul`-Anker (Pakete). Seit M15-2 prüft die Pforte je
        /// Fund pflichtgebunden gegen dieselbe Tafel (docs/33) — diese
        /// Aufzählung ist nur der **Frühcheck**, ob die Paketverwaltung
        /// überhaupt ruhen muss: ohne einen einzigen bürgenden Anker hätte
        /// die Pforte nichts, wogegen sie prüfen könnte (fail-closed wie seit
        /// M21-2-B; S-10: die Tafel **ist** die Allowliste).
        pub(super) fn verleger_anker() -> Result<alloc::vec::Vec<[u8; 32]>, ()> {
            let wurzel = wurzel_bytes().ok_or(())?;
            let tafel = rossanker::tafel::lese_tafel(wurzel).map_err(|_| ())?;
            let mut out = alloc::vec::Vec::new();
            for e in tafel.eintraege() {
                if matches!(e.zweck, rossanker::Zweck::Update | rossanker::Zweck::Modul)
                    && e.ist_gueltig(None)
                {
                    out.push(*e.schluessel);
                }
            }
            Ok(out)
        }

        // ---- M21-2-B: Wechsel-Pforte — Tafel neben dem Journal, Kandidat auf dem Medium ----

        /// LBAs Abstand vom Anfang der State-Partition bis zum Tafel-Rahmen:
        /// direkt hinter dem Journal (Kopf-LBA + `KAP` Sätze à 256 B).
        pub const TAFEL_ABSTAND: u64 =
            super::journal::JOURNAL_ABSTAND + 1 + (super::journal::KAP as u64) / 2;

        /// Größe des Tafel-Gebiets (nach dem Rahmen-Kopf): 16 KiB — größer kann
        /// eine ROSTAF nicht sein (64 Einträge, 64 Signaturen).
        const TAFEL_GEBIET: usize = 32 * 512;

        /// Das Kandidatengebiet auf dem Wechselmedium: LBA 2048 (1 MiB) — der
        /// Akte-Export (M14-3) schreibt ab LBA 0, beide fassen sich nie an.
        const KANDIDAT_LBA: u64 = 2048;

        /// Wie lange die Pforte auf die Wechsel-Taste wartet — Schweigen ist
        /// kein Befehl (S-5).
        const TAFEL_WARTEZEIT_MS: u64 = 8_000;

        /// **M21-2-C — die Zählregel (V1, docs/39 offener Punkt 3):** wie viele
        /// unabhängige, gültige `pruefung`-Urkunden ein Fremd-Paket braucht, um
        /// überhaupt angeboten zu werden. Eins ist die ehrliche Untergrenze
        /// („irgendwer hat es gegen geprüft, nicht der Autor"); eine Zahl je
        /// Paketklasse entscheidet der Betreiber mit der nächsten Tafel.
        pub(super) const GEGENPRUEFUNGEN_MIN: usize = 1;

        /// Der **Boden** direkt hinter dem Tafelgebiet: der gemerkte höchste
        /// `seq`, der auf diesem Gerät je galt (Anti-Rollback, derselbe Gedanke
        /// wie `boden_nonce` in `rossblk::zustand`). Er fängt den Rückbau des
        /// Standgebiets auf eine alte Tafel; er kann einen Rückkopie der
        /// *ganzen* Partition nicht schlagen — dasselbe ehrliche Maß wie beim
        /// Journal-Boden (docs/39).
        const BODEN_ABSTAND: u64 = TAFEL_ABSTAND + 32;

        /// Liest den gemerkten Boden. `Ok(None)` = nie geschrieben (fremde oder
        /// leere Bytes — auf einem ungewechselten Gerät der Normalfall);
        /// `Err` = ein Boden ist da, aber unlesbar (fail-closed, nie raten).
        fn boden_lesen(
            scheibe: &mut dyn rossblk::BlockDevice,
            state_anfang: u64,
        ) -> Result<Option<u64>, rossanker::datei::Rahmenfehler> {
            let mut b = alloc::vec![0u8; 512];
            if scheibe
                .read_blocks(state_anfang + BODEN_ABSTAND, &mut b)
                .is_err()
            {
                return Ok(None); // nicht lesbar == nichts gemerkt
            }
            match rossanker::datei::boden_lesen(&b) {
                Ok(seq) => Ok(Some(seq)),
                Err(rossanker::datei::Rahmenfehler::MagieFremd) => Ok(None),
                Err(f) => Err(f),
            }
        }

        /// Merkt den Boden (nach einem vollzogenen Wechsel) und bestätigt durch
        /// Rücklesung. Ein Fehlschlag wird benannt — er schwächt die
        /// Rückbau-Wehr, aber er widerruft keinen geprüften Wechsel.
        fn boden_merken(scheibe: &mut dyn rossblk::BlockDevice, state_anfang: u64, seq: u64) {
            let mut rahmen = rossanker::datei::boden_bauen(seq);
            rahmen.resize(512, 0);
            let basis = state_anfang + BODEN_ABSTAND;
            if scheibe.write_blocks(basis, &rahmen).is_err() {
                uefi::println!("Anker-Tafel: Boden nicht geschrieben — Rückbau-Wehr ohne Gewähr.");
                super::journal::melde_tafel("Boden nicht geschrieben — Rückbau-Wehr ohne Gewähr");
                return;
            }
            let mut zurueck = alloc::vec![0u8; 512];
            if scheibe.read_blocks(basis, &mut zurueck).is_err() || zurueck != rahmen {
                uefi::println!(
                    "Anker-Tafel: Boden-Ruecklesung weicht ab — Rückbau-Wehr ohne Gewähr."
                );
                super::journal::melde_tafel(
                    "Boden-Ruecklesung weicht ab — Rueckbau-Wehr ohne Gewähr",
                );
            }
        }

        /// Liest den auf der State-Partition gespeicherten Tafelstand und macht
        /// ihn zur aktiven Wurzel. Ohne gemerkten Stand gilt die eingebrannte
        /// Starttafel weiter; ein Stand, der mehr meldet als er hält, setzt die
        /// Wurzel fail-closed außer Kraft (`stand_defekt`).
        pub fn tafel_stand_laden() {
            let Some((scheibe, state_anfang)) = super::journal::tafel_scheibe() else {
                return; // kein Ross-Träger mit State-Rolle — Starttafel bleibt
            };
            // Der Boden zuerst: was hier je galt, schließt einen Rückfall aus.
            let boden = match boden_lesen(scheibe, state_anfang) {
                Ok(b) => b,
                Err(f) => {
                    return stand_defekt(&alloc::format!("Boden des Tafelstands unlesbar ({f:?})"))
                }
            };
            let basis = state_anfang + TAFEL_ABSTAND;
            let mut kopf = alloc::vec![0u8; 512];
            if scheibe.read_blocks(basis, &mut kopf).is_err() {
                uefi::println!(
                    "Anker-Tafel: Kopf-LBA des Stands nicht lesbar — Starttafel bleibt."
                );
                return;
            }
            let (seq, len) =
                match rossanker::datei::kopf_lesen(&kopf, rossanker::datei::STAND_MAGIE) {
                    Ok(v) => v,
                    // Kein Stand — aber einer, der nie geschrieben wurde. Hat der
                    // Boden einen gemerkt, ist das Fehlen selbst der Rückbau:
                    // fail-closed, nie still zurück auf die Starttafel.
                    Err(rossanker::datei::Rahmenfehler::MagieFremd) => match boden {
                        Some(gemerkt) => {
                            return stand_defekt(&alloc::format!(
                                "Tafelstand fehlt, Boden merkt seq {gemerkt}"
                            ))
                        }
                        None => return,
                    },
                    Err(_) => return stand_defekt("Kopf des Tafelstands unlesbar"),
                };
            if rossanker::datei::KOPF_BYTES + len > TAFEL_GEBIET {
                return stand_defekt("Tafelstand über der Gebietsgrenze");
            }
            let mut rahmen =
                alloc::vec![0u8; (rossanker::datei::KOPF_BYTES + len).div_ceil(512) * 512];
            if scheibe.read_blocks(basis, &mut rahmen).is_err() {
                return stand_defekt("Tafelstand nicht lesbar");
            }
            let (wieder, leib) =
                match rossanker::datei::rahmen_lesen(&rahmen, rossanker::datei::STAND_MAGIE) {
                    Ok(v) => v,
                    Err(_) => return stand_defekt("Tafelstand abgeschnitten"),
                };
            if wieder != seq {
                return stand_defekt("Tafelstand nennt eine andere seq als sein Kopf");
            }
            if let Some(gemerkt) = boden {
                if seq < gemerkt {
                    return stand_defekt(&alloc::format!(
                        "Tafelstand seq {seq} liegt unter dem gemerkten Boden {gemerkt}"
                    ));
                }
            }
            match rossanker::tafel::lese_tafel(leib) {
                Ok(t) if t.seq() == seq => {
                    uefi::println!(
                        "Anker-Tafel: Stand von der Scheibe — seq {} ({} Einträge, Quorum {}).",
                        seq,
                        t.anzahl(),
                        t.quorum()
                    );
                    // Nur der Leib ist die Wurzel — Kopf und Sektor-Auffüllung
                    // bleiben draußen (`lese_tafel` prüft ohnehin auf Länge).
                    wurzel_setzen(leib.to_vec());
                }
                Ok(_) => stand_defekt("Tafelstand widerspricht seinem Kopf (seq)"),
                Err(_) => stand_defekt("Tafelstand unlesbar"),
            }
        }

        /// **Die Wechsel-Pforte (M21-2-B, S-5):** liegt auf dem Wechselmedium
        /// ein Kandidat (`ROSSAFK1`-Rahmen bei LBA 2048), fragt der Kernel an
        /// der Konsole — **nur die Taste `T`** vollzieht den Wechsel, und nur
        /// wenn der Kandidat das Quorum der **aktiven** Tafel hat
        /// (`tausch_pruefen`: je weniger, je gesperrt, fremd ⇒ gilt nicht).
        /// Ohne Medium, ohne Kandidat, ohne Taste bleibt jedes Byte liegen, wo
        /// es ist; jede Absage ist benannt und bleibt im Journal (S-3).
        pub fn tafel_pforte(st: &mut uefi::table::SystemTable<uefi::table::Boot>) {
            let Some(raw) = (unsafe { WECHSEL }) else {
                return; // kein Wechselmedium — nichts zu fragen
            };
            let platte = unsafe { &mut *raw };
            let mut kopf = alloc::vec![0u8; 512];
            if platte.read_blocks(KANDIDAT_LBA, &mut kopf).is_err() {
                uefi::println!("Anker-Tafel: Medium nicht lesbar — keine Frage.");
                return;
            }
            let (seq_k, len) =
                match rossanker::datei::kopf_lesen(&kopf, rossanker::datei::KANDIDAT_MAGIE) {
                    Ok(v) => v,
                    Err(rossanker::datei::Rahmenfehler::MagieFremd) => return,
                    Err(_) => {
                        uefi::println!(
                            "Anker-Tafel: Kandidaten-Kopf unlesbar — Wechsel abgelehnt."
                        );
                        super::journal::melde_tafel("Kandidaten-Kopf unlesbar — Wechsel abgelehnt");
                        return;
                    }
                };
            if rossanker::datei::KOPF_BYTES + len > TAFEL_GEBIET {
                uefi::println!("Anker-Tafel: Kandidat über der Gebietsgrenze — Wechsel abgelehnt.");
                super::journal::melde_tafel("Kandidat über der Gebietsgrenze — Wechsel abgelehnt");
                return;
            }
            let mut rahmen =
                alloc::vec![0u8; (rossanker::datei::KOPF_BYTES + len).div_ceil(512) * 512];
            if platte.read_blocks(KANDIDAT_LBA, &mut rahmen).is_err() {
                uefi::println!("Anker-Tafel: Kandidat nicht lesbar — Wechsel abgelehnt.");
                return;
            }
            let kandidat =
                match rossanker::datei::rahmen_lesen(&rahmen, rossanker::datei::KANDIDAT_MAGIE) {
                    Ok((_, leib)) => leib.to_vec(),
                    Err(_) => {
                        uefi::println!("Anker-Tafel: Kandidaten-Leib fehlt — Wechsel abgelehnt.");
                        super::journal::melde_tafel("Kandidaten-Leib fehlt — Wechsel abgelehnt");
                        return;
                    }
                };
            let Some(wurzel) = wurzel_bytes() else {
                uefi::println!(
                    "Anker-Tafel: eigener Stand außer Kraft — Wechsel nicht möglich (Rescue)."
                );
                return;
            };
            let akutuell = match rossanker::tafel::lese_tafel(wurzel) {
                Ok(t) => t,
                Err(_) => return stand_defekt("eigene Wurzel unlesbar — Wechsel nicht möglich"),
            };
            let neu = match rossanker::tafel::lese_tafel(&kandidat) {
                Ok(t) => t,
                Err(_) => {
                    uefi::println!(
                        "Anker-Tafel: Kandidat seq {seq_k} unlesbar — Wechsel abgelehnt."
                    );
                    super::journal::melde_tafel("Kandidat unlesbar — Wechsel abgelehnt");
                    return;
                }
            };
            match rossanker::tafel::tausch_pruefen(&neu, &akutuell, None) {
                Err(f) => {
                    uefi::println!(
                        "Anker-Tafel: Kandidat seq {seq_k} gilt nicht — Wechsel abgelehnt ({f:?})."
                    );
                    super::journal::melde_tafel("Kandidat gilt nicht — Wechsel abgelehnt");
                }
                Ok(gezahlt) => {
                    uefi::println!(
                        "Anker-Tafel: Kandidat seq {} -> {} — Quorum {} von {} der alten Tafel. Taste T fuer Wechsel.",
                        akutuell.seq(),
                        seq_k,
                        gezahlt,
                        akutuell.quorumgrundlage(None)
                    );
                    for i in 0..neu.anzahl() {
                        if let Some(e) = neu.eintrag(i) {
                            if akutuell.findet(e.schluessel).is_none() {
                                let hex: String =
                                    e.schluessel.iter().map(|b| format!("{b:02x}")).collect();
                                uefi::println!("  neuer Anker: {} {hex}", e.zweck.as_str());
                            }
                        }
                    }
                    match super::journal::taste_warten(st, TAFEL_WARTEZEIT_MS) {
                        Some('t') | Some('T') => {
                            wechsel_vollziehen(kandidat, seq_k, akutuell.seq(), gezahlt)
                        }
                        Some(c) => uefi::println!(
                            "Anker-Tafel: Taste '{c}' ist nicht der Wechselbefehl — Wechsel unterbleibt."
                        ),
                        None => uefi::println!(
                            "Anker-Tafel: keine Taste — Wechsel unterbleibt (nur auf Befehl)."
                        ),
                    }
                }
            }
        }

        /// Der vollzogene Wechsel: Leib und Kopf auf das Standgebiet schreiben,
        /// durch Rücklesung bestätigen — **erst dann** wird die neue Tafel die
        /// aktive Wurzel und erst das kommt ins Journal. Ein Riss im Schreibwerk
        /// bleibt benannt; die alte Wurzel gilt für diesen Boot weiter.
        fn wechsel_vollziehen(bytes: alloc::vec::Vec<u8>, seq: u64, alt_seq: u64, gezahlt: usize) {
            let Some((scheibe, state_anfang)) = super::journal::tafel_scheibe() else {
                uefi::println!("Anker-Tafel: kein Stand-Gerät — Wechsel nicht gesichert.");
                return;
            };
            let mut rahmen =
                rossanker::datei::rahmen_bauen(rossanker::datei::STAND_MAGIE, seq, &bytes);
            rahmen.resize(rahmen.len().div_ceil(512) * 512, 0);
            let basis = state_anfang + TAFEL_ABSTAND;
            if scheibe.write_blocks(basis, &rahmen).is_err() {
                uefi::println!("Anker-Tafel: Stand nicht geschrieben — Wechsel unterbleibt.");
                return;
            }
            let mut zurueck = alloc::vec![0u8; rahmen.len()];
            if scheibe.read_blocks(basis, &mut zurueck).is_err() || zurueck != rahmen {
                uefi::println!(
                    "Anker-Tafel: Ruecklesung des Stands weicht ab — neuer Stand gilt nichts (fail-closed)."
                );
                stand_defekt("Tafelwechsel geschrieben, Ruecklesung abweichend");
                return;
            }
            wurzel_setzen(bytes);
            uefi::println!(
                "Anker-Tafel: gewechselt — seq {alt_seq} -> {seq} (Quorum {gezahlt}, gesichert)."
            );
            super::journal::melde_tafel(&alloc::format!("gewechselt seq {alt_seq} -> {seq}"));
            boden_merken(scheibe, state_anfang, seq);
        }

        /// **M21-2-C — die dritte Frage (Gegenprüfung).** Zaehlt die
        /// unabhaengigen, gueltigen Pruefer-Urkunden der mitgelesenen Buendel
        /// fuer genau diese Paket-Bytes: der Digest ist die Bindung (§17 —
        /// der Dateiname des Buendels besagt nichts), die Grundlage ist die
        /// **aktive Tafel**. Der Autor des Pakets (sein Schluessel aus dem
        /// Signaturblock) wird uebergeben, damit er nie als eigener Pruefer
        /// zaehlt. Die Pflicht liegt beim Zweck des Autoren-Ankers: ein
        /// `modul`-Anker braucht Gegenpruefung; ein System-Verlag (`update`)
        /// liefert das System selbst — seine Pakete tragen keine. Buendel mit
        /// fremder Magie oder falschem Raster zaehlen nicht und werden
        /// benannt. Fail-closed: ohne gueltige Wurzel zaehlt nichts.
        pub(super) fn urkunden_gegen_tafel(
            paket_bytes: &[u8],
            buendel: &[alloc::vec::Vec<u8>],
        ) -> (usize, alloc::vec::Vec<String>) {
            let mut gruende = alloc::vec::Vec::new();
            let Some(wurzel) = wurzel_bytes() else {
                gruende.push(String::from("keine gueltige Wurzel — es zaehlt nichts"));
                return (0, gruende);
            };
            let Ok(tafel) = rossanker::tafel::lese_tafel(wurzel) else {
                gruende.push(String::from("Tafel unlesbar — es zaehlt nichts"));
                return (0, gruende);
            };
            let Some(autor) = paket_autor(paket_bytes) else {
                gruende.push(String::from("Autoren-Schluessel der Signatur unlesbar"));
                return (0, gruende);
            };
            let pflicht = match tafel.findet(&autor) {
                Some(e) => e.zweck,
                None => {
                    gruende.push(String::from("Autorenschluessel nicht auf der Tafel"));
                    return (0, gruende);
                }
            };
            if pflicht == rossanker::Zweck::Update {
                return (1, alloc::vec::Vec::new()); // der System-Verlag liefert — keine Gegenpruefung
            }
            use rossmod::Digester as _;
            let digest = rossmod::Sha256Digester.digest(paket_bytes);
            let mut stuecke: alloc::vec::Vec<&[u8]> = alloc::vec::Vec::new();
            for (i, b) in buendel.iter().enumerate() {
                match rossanker::urkunde::buendel_lesen(b) {
                    Ok(s) => stuecke.extend(s),
                    Err(f) => gruende.push(alloc::format!("Buendel {i}: {}", buendel_text(&f))),
                }
            }
            let zeugnisse: alloc::vec::Vec<rossanker::urkunde::Urkunde> = stuecke
                .iter()
                .filter_map(|bytes| rossanker::urkunde::lese_urkunde(bytes).ok())
                .collect();
            if zeugnisse.len() != stuecke.len() {
                gruende.push(String::from(
                    "Urkunde im Buendel unlesbar — sie zaehlt nicht",
                ));
            }
            let halte: alloc::vec::Vec<&rossanker::urkunde::Urkunde> = zeugnisse.iter().collect();
            let z = rossanker::urkunde::zaehle_pruefer(
                &halte,
                &tafel,
                &digest,
                pflicht,
                Some(&autor),
                None,
            );
            for (i, f) in z.gruende {
                gruende.push(alloc::format!("Urkunde {}: {}", i + 1, urkunden_text(&f)));
            }
            (z.gezahlt, gruende)
        }

        /// Der Schluessel, der das Paket zeichnete: die 32 Byte der
        /// Schluesselkennung aus dem Signaturblock — nur wenn die Laenge exakt
        /// passt (§17: aus einer anderen Laenge wird nichts gedeutet).
        fn paket_autor(paket: &[u8]) -> Option<[u8; 32]> {
            let inhalt = Package::inspect(paket).ok()?;
            let b = &inhalt.sig_block;
            if b.len() < 2 {
                return None;
            }
            let idlen = u16::from_le_bytes([b[0], b[1]]) as usize;
            if idlen != 32 {
                return None;
            }
            let kid = b.get(2..34)?;
            kid.try_into().ok()
        }

        /// Benannter Grund eines Buendel-Bruchs (§17).
        fn buendel_text(f: &rossanker::urkunde::Buendelfehler) -> &'static str {
            use rossanker::urkunde::Buendelfehler as B;
            match f {
                B::Rahmen(_) => "kein Urkunden-Buendel (fremde Magie oder Riss)",
                B::Leer => "leeres Buendel — keine Beilage",
                B::RasterFremd => "Urkunden-Raster fremd",
                B::ZuViele => "Buendel ueber der Kappe",
            }
        }

        /// Benannter Grund, warum eine Urkunde nicht zaehlte (§17).
        fn urkunden_text(f: &rossanker::urkunde::Urkundenfehler) -> &'static str {
            use rossanker::urkunde::Urkundenfehler as U;
            match f {
                U::Format => "unlesbar",
                U::ZweckPasstNicht => "gilt einem anderen Zweck — sie zaehlt hier nicht",
                U::DigestPasstNicht => "gilt einem anderen Paket — sie zaehlt hier nicht",
                U::SignaturFalsch => "Signatur ungueltig",
                U::IstAutor => "der Autor prueft nie sich selbst",
                U::Fremd => "Schluessel nicht auf der Tafel",
                U::Gesperrt => "Prueferschluessel gesperrt",
                U::ZweckFehlt => "Schluessel traegt nicht den Zweck pruefung",
                U::AusserhalbDerFrist => "ausserhalb der Frist",
                U::Doppeleintrag => "derselbe Pruefer — gezaehlt wird er einmal",
            }
        }

        /// Sammelt die Urkunden-Buendel (`.rpk`) aus der Paket-Ablage jeder
        /// Platte — die Seitenstuecke zur dritten Frage. Kein Buendel ist
        /// Vertrauensgegenstand (er enthaelt nur Zeugnisse), darum keine
        /// Sperrliste; unlesbare und uebergrosse Rahmen zaehlen nicht und
        /// bleiben benannt.
        pub(super) fn buendel_suchen(bs: &BootServices) -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
            use rossblk::{gpt, plan};
            use rossbtrfs::Art;
            use uefi::proto::media::block::BlockIO;
            use uefi::table::boot::SearchType;
            const RPZ: &str = ".rpk";
            const RPZ_MAX: u64 = 8 * 1024; // 32 × 144 Byte + Kopf, gerundet
            let mut out = alloc::vec::Vec::new();
            let Ok(handles) = bs.locate_handle_buffer(SearchType::from_proto::<BlockIO>()) else {
                return out;
            };
            for &handle in handles.iter() {
                let Ok(io) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                    continue;
                };
                let Some(dev) = super::disks::UefiDisk::new(&io) else {
                    continue;
                };
                let dev = &dev as &dyn BlockDevice;
                let Ok(tabelle) = gpt::parse(dev) else {
                    continue;
                };
                let Ok(layout) = plan::resolve(&tabelle) else {
                    continue;
                };
                // wie die Paket-Ablage: die erste geoeffnete Root zaehlt.
                let fs = match Btrfs::oeffnen(dev, layout.root_a.first_lba) {
                    Ok(fs) => fs,
                    Err(_) => match Btrfs::oeffnen(dev, layout.root_b.first_lba) {
                        Ok(fs) => fs,
                        Err(_) => continue,
                    },
                };
                let Ok(eintraege) = fs.liste(super::pakete::ABLAGE) else {
                    continue;
                };
                for e in eintraege {
                    let Some(name) = core::str::from_utf8(&e.name).ok() else {
                        continue;
                    };
                    if e.art != Art::Datei || !name.ends_with(RPZ) {
                        continue;
                    }
                    let pfad = alloc::format!("{}/{}", super::pakete::ABLAGE, name);
                    if e.groesse < rossanker::datei::KOPF_BYTES as u64 || e.groesse > RPZ_MAX {
                        uefi::println!(
                            "Gegenpruefung: {pfad} ausserhalb der Groessenkappe — es zaehlt nicht."
                        );
                        continue;
                    }
                    let mut puffer = alloc::vec![0u8; e.groesse as usize];
                    match fs.lies_datei(&pfad, &mut puffer) {
                        Ok(n) if n == e.groesse as usize => out.push(puffer),
                        _ => uefi::println!(
                            "Gegenpruefung: {pfad} nicht vollstaendig gelesen — es zaehlt nicht."
                        ),
                    }
                }
            }
            out
        }

        /// Beweist, dass ein Slot ein bootfaehiges Ross-Bild traegt: Btrfs
        /// mounten, Wurzelverzeichnis lesen und den Text von `/hallo.txt`
        /// zurueckgeben. Ein Slot, der das nicht liefert, ist kein System —
        /// halbe Wahrheit fuehrt zu keinem/bootfaehig-Protokoll.
        fn slot_bild(platte: &dyn BlockDevice, lba: u64) -> Option<String> {
            let fs = Btrfs::oeffnen(platte, lba).ok()?;
            fs.liste("/").ok()?;
            let mut puffer = [0u8; 64];
            let n = fs.lies_datei("/hallo.txt", &mut puffer).ok()?;
            let text = core::str::from_utf8(&puffer[..n]).ok()?;
            Some(String::from(text.trim_end()))
        }

        /// Liest das Depot und legt das Paket, wenn es alles uebersteht, auf
        /// den inaktiven Slot: Pruefsumme -> Signatur -> Struktur ->
        /// Anti-Rollback -> Groesse -> Schreiben -> Ruecklesung -> Vormerkung.
        /// Jeder Fehlschlag benannt, keinesfalls ein Byte geschrieben.
        fn depot_anlegen(
            platte: &mut NvmePlatte<'_>,
            karte: &disks::Rollenkarte,
            zustand: &mut Bootzustand,
            state_lba: u64,
            vid: &str,
        ) {
            let Some((depot_first, depot_last)) = karte.depot else {
                uefi::println!("NVMe ({vid}): A/B-Depot: keins (Rolle fehlt).");
                return;
            };
            let kapazitaet = (depot_last - depot_first + 1) * 512;
            let mut kopf = [0u8; depot::KOPF_GROESSE];
            if platte.read_blocks(depot_first, &mut kopf).is_err() {
                uefi::println!("NVMe ({vid}): A/B-Depot: Kopf unlesbar.");
                return;
            }
            let Some(k) = depot::kopf_lesen(&kopf, kapazitaet) else {
                uefi::println!("NVMe ({vid}): A/B-Depot: keins.");
                return;
            };
            // Laenge in LBAs aufrunden — die Scheibe spricht nur ganze LBAs.
            let runden = (k.paket_len as usize).div_ceil(512) * 512;
            let mut puffer = vec![0u8; runden];
            if platte.read_blocks(depot_first + 1, &mut puffer).is_err() {
                uefi::println!("NVMe ({vid}): A/B-Depot: Paketbody unlesbar.");
                return;
            }
            let paket = &puffer[..k.paket_len as usize];
            if !depot::paket_passt(&k, paket) {
                uefi::println!("NVMe ({vid}): A/B-Depot: Pruefsumme falsch — Paket ignoriert.");
                return;
            }
            // M15-2 (V3): dieser Weg ist der einzige, auf dem im Boot
            // Paket-Bytes zu geschriebenem Code werden — er geht durch die
            // Pforte. Die Pflicht eines Depots ist `update`: nur ein gültiger
            // `update`-Anker buergt, ein `modul`-Anker nie (docs/33). Weil die
            // Pforte fuer Modul-Pakete auch den `update`-Anker zulaesst
            // (Unterordnung), wird hier zusaetzlich die Pflicht verlangt:
            // ein Modul-Paket des Verlags schreibt den Slot nicht.
            let Some(wurzel) = wurzel_bytes() else {
                uefi::println!(
                    "NVMe ({vid}): A/B-Depot: Anker-Tafel ohne gueltigen Stand — niemand beglaubigt, Depot nicht angelegt."
                );
                super::journal::melde_start(
                    "A/B-Depot abgewiesen — keine gueltige Anker-Tafel — niemand beglaubigt den Start",
                );
                return;
            };
            let freigabe = match rosspaket::pforte::erlaube(paket, wurzel, None) {
                Ok(f) if matches!(f.pflicht, rossanker::Zweck::Update) => f,
                Ok(f) => {
                    // Die Pforte liesse es als *Modul* durch — als Depot nicht.
                    uefi::println!(
                        "NVMe ({vid}): A/B-Depot: {} ist kein Kernel-Ziel — Depot nicht angelegt.",
                        f.angebot.name
                    );
                    return;
                }
                Err(a) => {
                    let grund = a.grund();
                    uefi::println!("NVMe ({vid}): A/B-Depot: {grund} — Paket ignoriert.");
                    // Vertrauenssache ⇒ V3-Fund (`Art::FremdeQuelle`), sonst
                    // die Absage der bisherigen Art (docs/33).
                    if a.ist_vertrauenssache() {
                        super::journal::melde_start(&alloc::format!(
                            "A/B-Depot abgewiesen — {grund}"
                        ));
                    } else {
                        super::journal::melde_signatur(&alloc::format!(
                            "A/B-Depot abgewiesen — {grund}"
                        ));
                    }
                    return;
                }
            };
            let Ok(inhalt) = Package::inspect(paket) else {
                uefi::println!("NVMe ({vid}): A/B-Depot: Struktur verworfen — Paket ignoriert.");
                return;
            };
            let nonce = freigabe.angebot.nonce;
            if nonce <= zustand.boden_nonce {
                uefi::println!(
                    "NVMe ({vid}): A/B-Depot: nonce {} <= Boden {} — Anti-Rollback verwirft.",
                    nonce,
                    zustand.boden_nonce
                );
                return;
            }
            let Some(eintrag) = inhalt.entries.iter().find(|e| e.path == b"root.bin") else {
                uefi::println!("NVMe ({vid}): A/B-Depot: root.bin fehlt — Paket ignoriert.");
                return;
            };
            let ziel = match zustand.aktiv {
                Slot::A => Slot::B,
                Slot::B => Slot::A,
            };
            let (ziel_first, ziel_last) = karte.root_fuer(ziel);
            let kapazitaet = (ziel_last - ziel_first + 1) * 512;
            let daten = &eintrag.data;
            if daten.is_empty()
                || !daten.len().is_multiple_of(512)
                || daten.len() as u64 > kapazitaet
            {
                uefi::println!(
                    "NVMe ({vid}): A/B-Depot: root.bin unpassend ({} B) — Paket ignoriert.",
                    daten.len()
                );
                return;
            }
            uefi::println!(
                "NVMe ({vid}): A/B-Update: Signatur geprueft, nonce {} ueber Boden {}.",
                nonce,
                zustand.boden_nonce
            );
            if let Err(f) = platte.write_blocks(ziel_first, daten) {
                uefi::println!(
                    "NVMe ({vid}): A/B-Update: Schreiben auf Slot {} gescheitert — {f:?}.",
                    slot_name(ziel)
                );
                return;
            }
            let mut zurueck = vec![0u8; daten.len()];
            if platte.read_blocks(ziel_first, &mut zurueck).is_err() || zurueck != *daten {
                uefi::println!(
                    "NVMe ({vid}): A/B-Update: Ruecklesebild auf Slot {} weicht ab — Vormerkung unterbleibt.",
                    slot_name(ziel)
                );
                return;
            }
            uefi::println!(
                "NVMe ({vid}): A/B-Update: Slot {} geschrieben und zurueckgelesen ({} B).",
                slot_name(ziel),
                daten.len()
            );
            zustand.gut = zustand.aktiv;
            zustand.aktiv = ziel;
            zustand.versuche = MAX_VERSUCHE;
            zustand.anhaenge_nonce = nonce;
            zustand.generation += 1;
            match zustand.schreibe(platte, state_lba) {
                Ok(()) => uefi::println!(
                    "NVMe ({vid}): A/B-Update: Slot {} vorgemerkt ({} Versuche).",
                    slot_name(ziel),
                    zustand.versuche
                ),
                Err(f) => uefi::println!(
                    "NVMe ({vid}): A/B-Update: Slot {} steht, doch der Zustand blieb nicht — {f:?}.",
                    slot_name(ziel)
                ),
            }
        }

        /// Der ganze A/B-Ablauf eines Boots: Zustand lesen, versuchten
        /// Anhang entscheiden (bestaetigen/verfallenzzaehlen/rueckfallen),
        /// dann — nur auf ungestoertem Boot — das Depot anlegen.
        fn a_b_bahn(platte: &mut NvmePlatte<'_>, vid: &str) {
            let Some(karte) = disks::rollenkarte(platte) else {
                uefi::println!("NVMe ({vid}): kein Ross-Layout — A/B-Bahn aus.");
                return;
            };
            let Some(state_lba) = karte.state else {
                uefi::println!("NVMe ({vid}): keine State-Rolle — A/B-Bahn aus.");
                return;
            };
            let mut zustand = match Bootzustand::lies(platte, state_lba) {
                Some(z) => z,
                None => {
                    uefi::println!(
                        "NVMe ({vid}): A/B-Zustand: keins gelesen — Annahme Slot A (Neutral)."
                    );
                    Bootzustand::anfang()
                }
            };
            // Ein anhaengender Versuch: der Zaehler faellt sofort und wird
            // festgehalten — ein Absturz mitten im Versuch verbraucht ihn.
            let war_anhaengig = zustand.versuche > 0;
            if war_anhaengig {
                zustand.versuche -= 1;
                zustand.generation += 1;
                if let Err(f) = zustand.schreibe(platte, state_lba) {
                    uefi::println!("NVMe ({vid}): A/B: Zustand nicht festgehalten — {f:?}.");
                    return;
                }
            }
            let lba_von = |s: Slot| karte.root_fuer(s).0;
            match slot_bild(platte, lba_von(zustand.aktiv)) {
                Some(text) => {
                    uefi::println!(
                        "NVMe ({vid}): A/B-System: Slot {} traegt das Bild ('{text}').",
                        slot_name(zustand.aktiv)
                    );
                    if war_anhaengig {
                        zustand.gut = zustand.aktiv;
                        zustand.boden_nonce = zustand.boden_nonce.max(zustand.anhaenge_nonce);
                        zustand.anhaenge_nonce = 0;
                        zustand.versuche = 0;
                        zustand.generation += 1;
                        match zustand.schreibe(platte, state_lba) {
                            Ok(()) => uefi::println!(
                                "NVMe ({vid}): A/B-Update: Slot {} bestaetigt (Boden {}).",
                                slot_name(zustand.aktiv),
                                zustand.boden_nonce
                            ),
                            Err(f) => uefi::println!(
                                "NVMe ({vid}): A/B-Update: bestaetigt im RAM, aber der Zustand blieb nicht — {f:?}."
                            ),
                        }
                    }
                }
                None if zustand.versuche > 0 => uefi::println!(
                    "NVMe ({vid}): A/B-Versuch: Slot {} scheitert, {} Versuche bleiben.",
                    slot_name(zustand.aktiv),
                    zustand.versuche
                ),
                None => {
                    // Versuche verausgabt: Rettungsstand uebernehmen. Der
                    // abgelehnte Nonce hebt den Boden — derselbe kaputte
                    // Build wird nie wieder vorgemerkt.
                    let bisher = zustand.aktiv;
                    let ziel = if zustand.gut != bisher {
                        zustand.gut
                    } else {
                        match bisher {
                            Slot::A => Slot::B,
                            Slot::B => Slot::A,
                        }
                    };
                    match slot_bild(platte, lba_von(ziel)) {
                        Some(text) => {
                            zustand.boden_nonce = zustand.boden_nonce.max(zustand.anhaenge_nonce);
                            zustand.anhaenge_nonce = 0;
                            zustand.aktiv = ziel;
                            zustand.gut = ziel;
                            zustand.versuche = 0;
                            zustand.generation += 1;
                            let boden = zustand.boden_nonce;
                            if let Err(f) = zustand.schreibe(platte, state_lba) {
                                uefi::println!(
                                    "NVMe ({vid}): A/B-Rueckfall: Zustand nicht festgehalten — {f:?}."
                                );
                            }
                            uefi::println!(
                                "NVMe ({vid}): A/B-Rueckfall: Slot {} bootet nicht — Rettungsstand {} uebernommen (Boden {boden}).",
                                slot_name(bisher),
                                slot_name(ziel)
                            );
                            uefi::println!(
                                "NVMe ({vid}): A/B-System: Slot {} traegt das Bild ('{text}').",
                                slot_name(ziel)
                            );
                        }
                        None => uefi::println!(
                            "NVMe ({vid}): A/B-Rueckfall: beide Slots unbrauchbar — kein bootfaehiges Bild."
                        ),
                    }
                }
            }
            // Depot nur auf ungestoertem Boot anlegen — wer gerade einen
            // Versuch kaempft oder rueckfaellt, faehrt kein zweites Gleis.
            if war_anhaengig {
                return;
            }
            depot_anlegen(platte, &karte, &mut zustand, state_lba, vid);
        }

        /// Namespace-Liste, Pruefung und IO-Queues — das Paket, das die
        /// Feuerprobe braucht. Fehler bleiben benannt erhalten.
        fn besorge_namespace(
            mut treiber: Treiber<UefiGeraet<'_>>,
        ) -> Result<Treiber<UefiGeraet<'_>>, Fehler> {
            let nsid = treiber
                .namespaces()?
                .into_iter()
                .next()
                .ok_or(Fehler::KeinNamespace)?;
            treiber.namespace_pruefen(nsid)?;
            // Nicht Paar 1: der UEFI-eigene NVMe-Treiber hat es im BDS belegt
            // und mit unvollendeten Kommandos hinterlassen — dessen Spaetlinge
            // wuerden unseren Ring verstopfen. Ein frisches Paar (hier 32) hat
            // keinen Altballast; Set Features hat 32 Paare bewilligt.
            treiber.io_erzeugen_auf(32, 32)?;
            Ok(treiber)
        }
    }

    /// M17-1 (docs/35): die Geräte-Schau. Die Naht liegt hier, das Deuten
    /// dort: dieses Modul liest PCI-Konfigräume über das PciIo-Protokoll
    /// der Firmware und ACPI-Tafeln über den UEFI-Config-Tafel-Eintrag;
    /// `rossinventar` prüft (Grenze → Kennung → Länge → Prüfsumme) und
    /// bindet nach der Treiber-Tafel. Ross meldet nur — kein Treiber
    /// fasst hier ein Gerät an, keine BAR wird verstellt, ohne dass der
    /// Ist-Wort sofort zurückkehrt. Jeder Fehlweg nennt sich auf Konsole
    /// und Seriellog (S-3); nichts panics (§13-Tor 1).
    mod inventar {
        use super::nvme::PciIo;
        use alloc::boxed::Box;
        use alloc::format;
        use alloc::string::String;
        use alloc::vec::Vec;
        use rossinventar::akpi;
        use rossinventar::bindung::{kann_treiben, treiber_tafel, Inventar, Ort};
        use rossinventar::pci::{self, Bar, BarTyp, Kopf};
        use uefi::table::boot::{
            BootServices, OpenProtocolAttributes, OpenProtocolParams, SearchType,
        };
        use uefi::table::cfg::{ConfigTableEntry, ACPI_GUID};
        use uefi::table::{Boot, SystemTable};
        use uefi::{guid, Guid};

        /// GUID des Config-Tafel-Eintrags „ACPI 2 Table“ (zeigt auf eine
        /// RSDP-Aufnahme ab Fassung 2). Ältere Firmware meldet stattdessen
        /// „ACPI Table“ (`ACPI_GUID`, RSDP Fassung 1 mit nur RSDT).
        const AKPI_ZWEI: Guid = guid!("8868e871-e8f1-11d4-bc78-00bb06b50ea2");
        /// Trägerlänge der RSDP-Aufnahme in Fassung 1 — ohne gültigen
        /// Fassung-2-Nachweis liest die Naht nicht mehr.
        const RSDP_GRUND: usize = 20;
        /// Wie weit die Naht einer ACPI-Längenangabe folgen darf. Echte
        /// Tafeln bleiben weit darunter; die Kappe sichert nur gegen ein
        /// vergiftetes Längenfeld, das Deuten prüft danach trotzdem nach.
        const TAFEL_KAPPE: usize = 64 * 1024;

        /// Die abgelegte Bootsentscheidung (M17-2): der Walk legt das Inventar
        /// einmal ab, von da an fragen alle Treiber **hier** — keiner deutet
        /// mehr selbst Klasse oder Kennung. Dieselbe Regel wie beim Journal:
        /// ein Mal geleakt, Boot-lebig.
        static mut BESTAND: *const Inventar = core::ptr::null();

        fn bestand() -> Option<&'static Inventar> {
            unsafe {
                if BESTAND.is_null() {
                    None
                } else {
                    Some(&*BESTAND)
                }
            }
        }

        /// Was die Bootsentscheidung über ein Gerät sagt, plus ob der gebaute
        /// Code es antreiben kann — die zwei Fragen des M17-2-Tauschbeweises.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Bescheid {
            /// Mir Binding zugeteilt **und** fähig — der Treiber darf losfahren.
            Anmelden,
            /// Der Ort gehört einem anderen Treiber — nicht mein Gerät.
            AndererTreiber(&'static str),
            /// Das Inventar nennt keinen Treiber für dieses Gerät (z. B. VGA).
            KeinTreiber,
            /// Als dieser Treiber gebunden, aber Ross' gebauter Code kann
            /// diesen Chip nicht treiben — die Absage wird benannt (S-3).
            OhneHand,
            /// Dieser Ort steht nicht im Inventar (verworfen/Phantom-Handle).
            NichtImInventar,
            /// Das Inventar wurde nie aufgenommen — kein Treiber fährt los
            /// (fail-closed, im Text benannt).
            KeinInventar,
        }

        /// Die Treiber-Frage an die Bootsentscheidung (M17-2): hat das
        /// Inventar `treiber` an diesen Ort gebunden **und** kann der gebaute
        /// Code das Blech treiben? Der Treiber liest keine Klasse mehr selbst —
        /// das Inventar ist die einzige Geräte-Wahrheit (§17: kein Deuten im
        /// Treiber, Fragen an die Tafel).
        #[must_use]
        pub fn angesprochen(treiber: &'static str, schacht: &PciIo) -> Bescheid {
            let Some(inventar) = bestand() else {
                return Bescheid::KeinInventar;
            };
            let Some((bus, geraet, funktion)) = schacht.sitz() else {
                return Bescheid::NichtImInventar;
            };
            let Some(karte) = inventar.karte_am(Ort {
                bus,
                geraet,
                funktion,
            }) else {
                return Bescheid::NichtImInventar;
            };
            match karte.treiber {
                Some(t) if t == treiber => {
                    if kann_treiben(treiber, &karte.kopf) {
                        Bescheid::Anmelden
                    } else {
                        Bescheid::OhneHand
                    }
                }
                Some(t) => Bescheid::AndererTreiber(t),
                None => Bescheid::KeinTreiber,
            }
        }

        /// Was die Durchlass-Regel an der Schleuse heißt — dorthin, wo ein
        /// Treiber ohne passende Karte nicht einfach durchfallen darf.
        #[must_use]
        pub enum Durchlass {
            /// Das Inventar meldet dich an — ab in die Arbeitsschleife.
            Los,
            /// Nicht dein Gerät (andere Bindung, keine Bindung, nicht im
            /// Inventar) — schweigend weitergehen; das Inventar hat jedes
            /// solche Gerät in seinem Report für alle benannt.
            Still,
            /// Deine Klasse, aber ein benannter Grund, nicht loszufahren —
            /// dieser Text gehört ins Log (S-3: kein Fehlweg schweigt).
            Absage(String),
        }

        /// Die Schleuse für jede Treiber-Schleife: sie trennt die drei Wege
        /// eines Handles — vorfahren, still gehen, Absage mit Namen. Ein
        /// Treiber, der statt `Still` vorfährt, greift blind in fremde
        /// Register; darum entscheidet hier allein die Bootsentscheidung.
        pub fn schleusse(treiber: &'static str, schacht: &PciIo) -> Durchlass {
            match angesprochen(treiber, schacht) {
                Bescheid::Anmelden => Durchlass::Los,
                Bescheid::OhneHand => {
                    let sitz = schacht
                        .sitz()
                        .map(|(b, g, f)| format!("{b:02x}:{g:02x}.{f:x}"))
                        .unwrap_or_else(|| "ortlos".into());
                    let vid = schacht
                        .hersteller()
                        .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                        .unwrap_or_else(|| "unbekannt".into());
                    Durchlass::Absage(format!(
                        "{vid} am Ort {sitz}: als '{treiber}' gebunden, aber Ross' {treiber}-Code kann diesen Chip nicht treiben — Absage benannt."
                    ))
                }
                Bescheid::KeinInventar => Durchlass::Absage(format!(
                    "Inventar nicht aufgenommen — {treiber}-Treiber bleibt zu (fail-closed)."
                )),
                _ => Durchlass::Still,
            }
        }

        /// Boot-Naht: erst ACPI-Schau, dann PCI-Walk, dann der Report.
        pub fn aufnahme(st: &SystemTable<Boot>) {
            uefi::println!("Inventar — M17: Geraete-Schau (docs/35).");
            akpi_schau(st);
            pci_schau(st.boot_services());
        }

        /// Holt die RSDP-Aufnahme aus dem Config-Tafel-Eintrag und prüft
        /// sie. Bei Absage steht das Inventar benannt ohne ACPI da —
        /// gedeutet wird nur, was die Prüfung bestand.
        fn akpi_schau(st: &SystemTable<Boot>) {
            let tafel = st.config_table();
            let eintrag = tafel
                .iter()
                .find(|t| t.guid == AKPI_ZWEI)
                .or_else(|| tafel.iter().find(|t| t.guid == ACPI_GUID));
            let Some(eintrag) = eintrag else {
                uefi::println!("akpi: kein Config-Eintrag — Inventar ohne ACPI.");
                return;
            };
            match akpi::rsdp(rsdp_scheibe(eintrag)) {
                Ok(fund) => match fund.wurzel() {
                    Some((name, zeiger)) => {
                        wurzel_schau(name, usize::try_from(zeiger).unwrap_or(0))
                    }
                    None => uefi::println!(
                        "akpi: Wurzel-Tafel bei {:#x} leer — Inventar ohne ACPI.",
                        eintrag.address as usize
                    ),
                },
                Err(g) => uefi::println!("akpi: RSDP-Aufnahme abgesagt — {g}. Inventar ohne ACPI."),
            }
        }

        /// Die RSDP-Scheibe so schneiden, wie `akpi::rsdp` sie erwartet:
        /// 20 Byte Grundlänge; nur wenn die Fassung ≥ 2 ist und ihr
        /// Längenfeld (Offset 20) eine plausible Größe nennt, folgt die
        /// erweiterte Aufnahme bis zur Längenangabe — enge Kappe 256.
        fn rsdp_scheibe(eintrag: &ConfigTableEntry) -> &[u8] {
            // SAFETY: Die Firmware sichert der RSDP mindestens 20 Byte zu;
            // das Längenfeld einer Fassung-2-Aufnahme liegt innerhalb der
            // von ihr selbst erklärten 36 Byte. Alles Weitere prüft
            // `akpi::rsdp` an der geschnittenen Scheibe nach.
            unsafe {
                let grund = eintrag.address.cast::<u8>();
                let fassung = *grund.add(15);
                let mut laenge = RSDP_GRUND;
                if fassung >= 2 {
                    let gemeldet = core::ptr::read_unaligned(eintrag.address.cast::<u32>().add(5));
                    if let Ok(gemeldet) = usize::try_from(gemeldet) {
                        if (akpi::KOPF_LEN..=256).contains(&gemeldet) {
                            laenge = gemeldet;
                        }
                    }
                }
                core::slice::from_raw_parts(grund, laenge)
            }
        }

        /// Eine ACPI-Tafel an ihrer Adresse als Byte-Scheibe: das Längenfeld
        /// (Offset 4) wird nur bis zur Kappe geglaubt; `akpi::tafelkopf`
        /// prüft Grenze, Kennung und Quersumme erst danach.
        unsafe fn tafel_scheibe(zeiger: usize) -> Option<&'static [u8]> {
            if zeiger == 0 || zeiger > isize::MAX as usize {
                return None;
            }
            let ort = zeiger.checked_add(4)?;
            let laenge = usize::try_from(core::ptr::read_unaligned(ort as *const u32)).ok()?;
            if !(akpi::KOPF_LEN..=TAFEL_KAPPE).contains(&laenge) {
                return None;
            }
            // SAFETY: Die Länge liegt in der Kappe und die Firmware hat
            // das ACPI-Gebiet seit dem Boot durchgehend abgebildet.
            Some(core::slice::from_raw_parts(zeiger as *const u8, laenge))
        }

        /// Wurzeltafel (XSDT) prüfen und jede Untertafel mit Kopf-Prüfung
        /// besuchen. Der Report nennt Kennungen und Zahlen — was die
        /// Tafeln enthalten, entscheidet erst M17-2.
        fn wurzel_schau(name: &str, zeiger: usize) {
            let Some(scheibe) = (unsafe { tafel_scheibe(zeiger) }) else {
                uefi::println!("akpi: {name} ausser Reichweite — Inventar ohne ACPI.");
                return;
            };
            let erwartet = name.as_bytes().try_into().ok();
            if let Err(g) = akpi::tafelkopf(scheibe, erwartet) {
                uefi::println!("akpi: {name} abgesagt — {g}. Inventar ohne ACPI.");
                return;
            }
            let saetze = match if name == "RSDT" {
                akpi::rsdt_eintraege(scheibe)
            } else {
                akpi::xsdt_eintraege(scheibe)
            } {
                Ok(s) => s,
                Err(g) => {
                    uefi::println!("akpi: {name} ohne gueltige Saetze — {g}. Inventar ohne ACPI.");
                    return;
                }
            };
            let mut kennungen = String::new();
            let mut geprueft = 0usize;
            let mut absagen = 0usize;
            for satz in &saetze {
                let ort = usize::try_from(*satz).unwrap_or(0);
                match unsafe { tafel_scheibe(ort) }.map(|s| akpi::tafelkopf(s, None)) {
                    Some(Ok(kopf)) => {
                        geprueft += 1;
                        kennungen.push(' ');
                        kennungen.push_str(&String::from_utf8_lossy(&kopf.kennung));
                    }
                    Some(Err(g)) => {
                        absagen += 1;
                        uefi::println!("akpi: Tafel bei {ort:#x} abgesagt — {g}.");
                    }
                    None => {
                        absagen += 1;
                        uefi::println!("akpi: Tafel bei {ort:#x} ausser Reichweite.");
                    }
                }
            }
            uefi::println!(
                "akpi: {name} nennt {} Tabellen — geprueft {geprueft}, absagen {absagen}.",
                saetze.len()
            );
            if !kennungen.is_empty() {
                uefi::println!("akpi:{kennungen}");
            }
        }

        /// PCI-Walk über alle PciIo-Handles: die Naht liest den 64-Byte-
        /// Kopf Wort für Wort und vermisst die BARs, `rossinventar` deutet
        /// beides. Leere Slots und ungedeutete Köpfe fallen still heraus —
        /// die Zahl der verworfenen Handles wird trotzdem genannt.
        fn pci_schau(bs: &BootServices) {
            let Ok(handles) = bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) else {
                uefi::println!("pci: PciIo-Protokoll nicht auffindbar — kein Gerate-Inventar.");
                return;
            };
            let tafel = treiber_tafel();
            let mut inventar = Inventar::neu();
            let mut verworfen = 0usize;
            for &handle in handles.iter() {
                // Derselbe GetProtocol-Zugriff wie bei NVMe und HDA —
                // Ross schaut nur, er beansprucht nichts (docs/07-Lehre).
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    verworfen += 1;
                    continue;
                };
                let Some((bus, geraet, funktion)) = protokoll.sitz() else {
                    verworfen += 1;
                    uefi::println!("pci: ein Handle nennt seinen Sitz nicht — verworfen.");
                    continue;
                };
                let Some(kopf_scheibe) = kopf_lesen(&protokoll) else {
                    verworfen += 1;
                    continue;
                };
                let Some(kopf) = Kopf::aus(&kopf_scheibe) else {
                    // Leerer Slot (0000/FFFF): die Firmware meldet einen
                    // Phantom-Handle — gehen lassen, er ist kein Gerät.
                    verworfen += 1;
                    continue;
                };
                let bars = bars_vermessen(&protokoll, &kopf_scheibe, &kopf);
                inventar.aufnehme(
                    Ort {
                        bus,
                        geraet,
                        funktion,
                    },
                    kopf,
                    bars,
                    &tafel,
                );
            }
            inventar.sortiere();
            uefi::println!(
                "pci: {} PciIo-Handles gelesen, {verworfen} verworfen.",
                handles.len()
            );
            for zeile in inventar.zeilen() {
                uefi::println!("{zeile}");
            }
            uefi::println!("{}", inventar.zusammenfassung());
            // M17-2: Die Entscheidung bleibt liegen — von nun an fragen alle
            // Treiber dieses Inventar, keiner deutet mehr selbst am Konfigraum.
            unsafe { BESTAND = Box::leak(Box::new(inventar)) as *const Inventar };
        }

        /// Den Standardkopf lesen: 16 Langworte ab 0x00 — genau die
        /// Scheibe, die `Kopf::aus` und `bar_plan` erwarten.
        fn kopf_lesen(schacht: &PciIo) -> Option<[u8; pci::KOPF_LEN]> {
            let mut scheibe = [0u8; pci::KOPF_LEN];
            for i in 0..16usize {
                let wort = schacht.cfg_wort(u32::try_from(4 * i).ok()?)?;
                scheibe[4 * i..4 * i + 4].copy_from_slice(&wort.to_le_bytes());
            }
            Some(scheibe)
        }

        /// Vermessung je geplantem Slot: Ist-Wort notieren, Maske
        /// schreiben, Rückwort lesen, Ist-Wort sofort zurück. Das Paar
        /// deutet allein `rossinventar` (`bar_messen`, `bar_messen_breit`);
        /// was es verwirft, erscheint nicht im Inventar.
        fn bars_vermessen(schacht: &PciIo, scheibe: &[u8], kopf: &Kopf) -> Vec<Bar> {
            let Ok(plan) = pci::bar_plan(scheibe, kopf) else {
                return Vec::new();
            };
            let mut bars = Vec::new();
            for slot in plan {
                let anfang = 0x10 + 4 * u32::from(slot);
                let Some(ist) = schacht.cfg_wort(anfang) else {
                    continue;
                };
                if ist == 0 {
                    continue; // von der Firmware nicht zugewiesen
                }
                let typ = pci::bar_typ(ist);
                // Maskenwerte, die die Typ-Bits unangetastet lassen:
                // io behaelt Bit 0, mem64 unten liest 10 in den Bits 2:1.
                let (maske_unten, maske_oben) = match typ {
                    BarTyp::EingangAusgabe => (0xFFFF_FFFD, None),
                    BarTyp::Speicher { breit: true, .. } if slot < 5 => {
                        (0xFFFF_FFF4, Some(0xFFFF_FFFF))
                    }
                    BarTyp::Speicher { .. } => (0xFFFF_FFF0, None),
                };
                if !schacht.cfg_schreiben(anfang, maske_unten) {
                    continue;
                }
                let rueck_unten = schacht.cfg_wort(anfang).unwrap_or(0);
                schacht.cfg_schreiben(anfang, ist);
                let bar = match maske_oben {
                    Some(maske_oben) => {
                        let oben_anfang = anfang + 4;
                        let ist_oben = schacht.cfg_wort(oben_anfang).unwrap_or(0);
                        if schacht.cfg_schreiben(oben_anfang, maske_oben) {
                            let rueck_oben = schacht.cfg_wort(oben_anfang).unwrap_or(0);
                            schacht.cfg_schreiben(oben_anfang, ist_oben);
                            pci::bar_messen_breit(ist, ist_oben, rueck_unten, rueck_oben)
                        } else {
                            pci::bar_messen(ist, rueck_unten)
                        }
                    }
                    None => pci::bar_messen(ist, rueck_unten),
                };
                if let Some(bar) = bar {
                    bars.push(bar);
                }
            }
            bars
        }
    }

    /// Ross' Audio-Geraet (M2-14): Andockstelle des `rosshda`-Treibers.
    /// Dieselbe Architektur wie `mod nvme` — handgepruefte Roh-Bindung,
    /// Geraet-Naht, dann reine no_std-Logik aus dem Crate.
    mod hda {
        use super::nvme::PciIo;
        use alloc::format;
        use rossaudio::Mixer;
        use rosshda::treiber::{Geraet, Steuerwerk};
        use rosshda::Fehler;
        use uefi::table::boot::{
            AllocateType, BootServices, MemoryType, OpenProtocolAttributes, OpenProtocolParams,
            SearchType,
        };

        /// Das `rosshda`-Geraet auf echtem Blech: Register laufen durch
        /// PciIo-BAR0 (in der spezifizierten Breite!), Speicherzugriffe
        /// direkt — bis ExitBootServices ist der Adressraum 1:1 identisch
        /// gemappt, dieselbe Seitenadresse gilt fuer CPU und Controller.
        pub struct UefiGeraet<'a> {
            pci: &'a PciIo,
            bs: &'a BootServices,
        }

        impl<'a> UefiGeraet<'a> {
            /// Die Naht fuer ein anderes Kern-Modul (M3-5: `mod media`) —
            /// dasselbe Geraet, ein zweiter Blick auf denselben Controller.
            pub fn neu(pci: &'a PciIo, bs: &'a BootServices) -> Self {
                Self { pci, bs }
            }
        }

        impl Geraet for UefiGeraet<'_> {
            fn reg_lesen8(&mut self, off: u32) -> u8 {
                self.pci.reg_lesen8(u64::from(off))
            }

            fn reg_lesen16(&mut self, off: u32) -> u16 {
                self.pci.reg_lesen16(u64::from(off))
            }

            fn reg_lesen(&mut self, off: u32) -> u32 {
                self.pci.reg_lesen(u64::from(off))
            }

            fn reg_schreiben8(&mut self, off: u32, wert: u8) {
                self.pci.reg_schreiben8(u64::from(off), wert);
            }

            fn reg_schreiben16(&mut self, off: u32, wert: u16) {
                self.pci.reg_schreiben16(u64::from(off), wert);
            }

            fn reg_schreiben(&mut self, off: u32, wert: u32) {
                self.pci.reg_schreiben(u64::from(off), wert);
            }

            fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
                // Identisches Mapping garantiert; Quellen sind Boot-
                // Services-Speicher und unsere eigenen Seiten (M2-10-Tor).
                let quelle = unsafe { core::slice::from_raw_parts(adr as *const u8, ziel.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
                let ziel = unsafe { core::slice::from_raw_parts_mut(adr as *mut u8, quelle.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
                let adr = self
                    .bs
                    .allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, 1)
                    .map_err(|_| Fehler::GeraetAntwortetNicht("kein Seitenrahmen"))?;
                unsafe { core::ptr::write_bytes(adr as *mut u8, 0, 4096) };
                Ok(adr)
            }
        }

        /// Suche nach HDA-Controllern; Fund wie Fehlschlag werden benannt.
        pub fn hda_suche(bs: &BootServices) {
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!("Audio-Suche: PciIo-Protokoll nicht auffindbar.");
                    return;
                }
            };
            let mut funde = 0usize;
            for &handle in handles.iter() {
                // Wie bei NVMe (M2-14-Lektion): nur GetProtocol — der
                // Exclusive-Open haengt auf manchen Firmware-Handles.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("ton", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("Audio-Suche: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                funde += 1;
                if !protokoll.einschalten() {
                    uefi::println!("Audio: Busmaster nicht aktivierbar — uebersprungen.");
                    continue;
                }
                besuche_audio(bs, &protokoll);
            }
            if funde == 0 {
                uefi::println!("Audio-Suche: kein HDA-Controller (Klasse 0403.00) gefunden.");
            }
        }

        /// Ein Controllerbesuch: Treiber hochfahren, Visitenkarte, dann
        /// Wiedergabebetrieb mit DMA-Verzehrsnachweis (LPIB und Positions-
        /// puffer). Jeder Fehlschlag bleibt benannt.
        fn besuche_audio(bs: &BootServices, pci: &PciIo) {
            let vid = pci
                .hersteller()
                .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                .unwrap_or_else(|| "unbekannt".into());
            let mut steuer = match Steuerwerk::anschalten(UefiGeraet { pci, bs }) {
                Ok(s) => s,
                Err(f) => {
                    uefi::println!("Audio ({vid}): eigener Treiber gescheitert — {f:?}.");
                    return;
                }
            };
            let b = &steuer.befund;
            let pin = b
                .pin
                .map(|p| alloc::string::ToString::to_string(&p))
                .unwrap_or_else(|| "keiner".into());
            uefi::println!(
                "Audio ({vid}): eigener Treiber steht — Codec {:04x}:{:04x} (Cad {}, Funktion {}, {} Widgets), DAC {}, Pin {}.",
                b.hersteller, b.geraet, b.cad, b.funktion, b.widget_zahl, b.dac, pin
            );
            wiedergabe_nachweis(&mut steuer, &vid);
        }

        /// Wiedergabebeweis: Stream fuellen (Mixer — noch ohne Spur, also
        /// Stille), RUN hissen und zusehen, wie LPIB und Positions-Puffer
        /// laufen. Der Mixer-Zapfhahn traegt 1024 Frames (2048 B Periode,
        /// 16 Bit stereo); Inhalt mit echten Spuren folgt in M3.
        fn wiedergabe_nachweis(steuer: &mut Steuerwerk<UefiGeraet<'_>>, vid: &str) {
            let mut mixer = Mixer::new();
            let mut fuellen = |ziel: &mut [u8]| {
                // Kein Cast der Byte-Zielscheibe auf i16 — ihre Ausrichtung
                // ist nicht garantiert. Rahmen in garantierter i16-Ordnung
                // fuellen und Byte fuer Byte heruebertragen (x86-DMA ist
                // little-endian, der Rechner auch — to_ne_bytes passt).
                let mut rahmen = [0i16; 1024];
                mixer.pull(&mut rahmen);
                for (byte, sample) in ziel.as_chunks_mut::<2>().0.iter_mut().zip(rahmen.iter()) {
                    byte.copy_from_slice(&sample.to_ne_bytes());
                }
            };
            if let Err(f) = steuer.wiedergabe_starten(&mut fuellen) {
                uefi::println!("Audio ({vid}): Wiedergabe gescheitert — {f:?}.");
                return;
            }
            // ~60 ms echte Zeit vergehen lassen und pumpen: QEMU verbraucht
            // im Sekundentakt (48 kHz * 16 Bit * 2 Kanale = 192 B/ms).
            let an = steuer.wanduhr();
            let mut stand = None;
            for _ in 0..2000 {
                match steuer.pumpe(&mut fuellen) {
                    Ok(s) => stand = Some(s),
                    Err(f) => {
                        uefi::println!("Audio ({vid}): Pumpen abgebrochen — {f:?}.");
                        return;
                    }
                }
                if steuer.wanduhr().wrapping_sub(an) >= 24_000 * 60 {
                    break;
                }
            }
            let Some(s) = stand else {
                uefi::println!("Audio ({vid}): kein Pumpstand erreicht.");
                return;
            };
            if s.lpib > 0 || s.position > 0 {
                uefi::println!(
                    "Audio ({vid}): Wiedergabe rollt — LPIB {}, Position {}, Umlaeufe {}, {} B geliefert.",
                    s.lpib, s.position, s.umlaeufe, s.geschrieben
                );
            } else {
                uefi::println!("Audio ({vid}): Wiedergabe rollt NICHT — LPIB 0.");
            }
            steuer.wiedergabe_stoppen();
            uefi::println!("Audio ({vid}): Strom gestoppt.");
        }
    }

    /// Ross' Medien-Spieler (M3-5): `ton.wav` aus der Btrfs-Root durch
    /// `rossmedia` (Decoder + Spieler) in den `rossaudio`-Mischer und von
    /// dort durch den `rosshda`-DMA. Die Griffe sind eigen: die Datei holt
    /// `mod disks`, den PciIo-Controller sucht dieser Mod selbst —
    /// derselbe Schnitt wie bei M2-14. Kein Stueck wird geraten: jede
    /// Ablehnung nennt Grund und Stelle, der Boot kippt nie.
    /// Ross' Audio-Dienst (M7-2): der eine Mischer, an den alle Ton-Clients
    /// andocken (docs/02 §„ein Mischer", docs/24). Bisher baute jeder
    /// Nachweis seinen eigenen Mischer und schob seinen Strom direkt in
    /// den Controller; hier wohnt zum ersten Mal ein persistenter Mischer
    /// im Kernel, und derselbe Weg gilt für Dienst-Eigenton, Gast-Klang
    /// (M6) und später das Spiel (M7-3, über das Manifest-Rechtsschild).
    /// Die Andockregel bleibt die §22-Mechanik: ohne Capability `audio`
    /// im Rechtsschild gibt es keinen Stream.
    mod klang {
        use super::hda::UefiGeraet;
        use super::nvme::PciIo;
        use super::vmx::ton_beleg;
        use alloc::vec::Vec;
        use rossaudio::{AudioError, Latency, Mixer, RT_FRAMES};
        use rosslib::Class;
        use rossmod::manifest;
        use rossmod::policy::AllowList;
        use uefi::table::boot::{BootServices, SearchType};

        /// Frames je Mischer-Takt: die Realtime-Kappe, die exakt zu einer
        /// HDA-Periode passt (`rosshda::regs::PERIODE_B / 4`).
        const TAKT: usize = RT_FRAMES;

        static mut MISCHER: Option<Mixer> = None;

        fn mischer() -> &'static mut Mixer {
            // Einzeldrahtiger UEFI-Loop (docs/24, Grenze M7): Zugriff nur
            // vom Boot-Faden, dieselbe statisch-mutable-Naht wie `mod vmx`.
            let m = unsafe { &mut *core::ptr::addr_of_mut!(MISCHER) };
            if m.is_none() {
                *m = Some(Mixer::new());
            }
            m.as_mut().expect("Mischer steht")
        }

        /// Das Rechtsschild eines Fremdton-Clients (Spiel wie später
        /// Gast-Klient) aus seinem Manifest-Text: Klasse aus dem Manifest,
        /// Capabilityn aus seiner Liste — das Kind bekommt nicht mehr
        /// Recht als je deklariert sind (§5, §22). Ungültige Manifeste
        /// erzeugen ein leeres Schild, also keinen Stream.
        pub fn recht_schild(text: &str) -> (Class, AllowList) {
            match manifest::parse(text) {
                Ok(m) => {
                    let mut liste = AllowList::new();
                    for cap in &m.capabilities {
                        liste = liste.allow(m.class, &[cap.as_str()]);
                    }
                    (m.class, liste)
                }
                Err(_) => (Class::Optional, AllowList::new()),
            }
        }

        /// Andocken über das Rechtsschild — die §22-Regel als Schwelle
        /// dieses Dienstes; ohne `audio` im Schild bleibt der Stream aus.
        pub fn docke(schild: &(Class, AllowList)) -> Result<u32, AudioError> {
            mischer().dock(schild.0, &schild.1, Latency::Realtime)
        }

        /// Samples in einen Stream schieben, so viel der Ring fasst;
        /// `true` heißt: alles ist drin, `false`: der Ring quillt über
        /// (der Schieber muss im nächsten Takt erneut versuchen).
        pub fn schiebe(id: u32, daten: &[i16]) -> bool {
            let m = mischer();
            let mut rest = daten;
            while !rest.is_empty() {
                match m.submit(id, rest) {
                    Ok(()) => return true,
                    Err(AudioError::Full) => {
                        let n = rest.len() / 2;
                        if n == 0 {
                            return false;
                        }
                        match m.submit(id, &rest[..n]) {
                            Ok(()) => rest = &rest[n..],
                            Err(_) => return false,
                        }
                    }
                    Err(_) => return false,
                }
            }
            true
        }

        /// Stream abdocken — der Platz im Mischer wird frei (Launcher:
        /// `spiel ende`, Dienst: nach dem Nachweis).
        pub fn los(id: u32) {
            mischer().undock(id);
        }

        /// Strom-Ende erklären: der Client sendet nichts mehr, aber der
        /// Stream bleibt gedockt und läuft stumm aus, ohne Underruns zu
        /// häufen (endliche Klänge — Gast-Ton, Eigenton — nennen ihr Ende
        /// hier; Lehre Beweislauf M7-4).
        pub fn strom_zu(id: u32) {
            mischer().close(id);
        }

        /// Ein Rechteck-Klang mit Abklinghuelle, ganzzahlig (dieselbe
        /// Mechanik wie `rossspiele::raider::Klang`, hier für den
        /// Dienst-Eigenton): schritt = frequenz · 2³² / taktrate.
        struct Ton {
            phase: u32,
            schritt: u32,
            lautstaerke: i16,
        }

        impl Ton {
            fn neu(frequenz: u32, taktrate: u32, lautstaerke: i16) -> Self {
                let schritt = ((frequenz as u64) << 32) / u64::from(taktrate.max(1));
                Ton {
                    phase: 0,
                    schritt: schritt as u32,
                    lautstaerke,
                }
            }

            fn abtast(&mut self) -> i16 {
                self.phase = self.phase.wrapping_add(self.schritt);
                let welle = self.phase >> 26; // 0..63
                let dreieck = if welle < 32 {
                    welle as i32
                } else {
                    63 - welle as i32
                };
                // Die Multiplikation lebt in i32: (dreieck - 16) erreicht 15,
                // mal Lautstaerke 9000 waere in i16 ein Überlauf (Lehre aus
                // dem Beweislauf M7-4 — der erste echte Boot traf diese Zeile).
                (((dreieck - 16) * i32::from(self.lautstaerke)) / 16).clamp(-32767, 32767) as i16
            }

            fn fuellen(&mut self, ziel: &mut [i16]) {
                for x in ziel.iter_mut() {
                    *x = self.abtast();
                }
            }
        }

        /// HDA-Controller finden, bestromen und `arbeit` an ihm üben —
        /// dieselbe Naht wie der Gast-Ton (GetProtocol, nie Exclusive).
        /// Der Strom endet nach der Arbeit; `false` heißt ehrlich:
        /// keine Karte, kein Besuch.
        pub fn karte(
            bs: &BootServices,
            mut arbeit: impl FnMut(&mut rosshda::treiber::Steuerwerk<UefiGeraet<'_>>),
        ) -> bool {
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => return false,
            };
            for &handle in handles.iter() {
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        uefi::table::boot::OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        uefi::table::boot::OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("ton", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("Audio-Dienst: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                if !protokoll.einschalten() {
                    continue;
                }
                match rosshda::treiber::Steuerwerk::anschalten(UefiGeraet::neu(&protokoll, bs)) {
                    Ok(mut steuer) => {
                        arbeit(&mut steuer);
                        return true;
                    }
                    Err(f) => {
                        uefi::println!("Audio-Dienst: Treiber gescheitert — {f:?}.");
                        return false;
                    }
                }
            }
            false
        }

        /// Ein Strom aus dem Mischer, durch den einen Controller: die
        /// Periode wird je Takt gefüllt (`nachfuellen`), dann mono→stereo
        /// verbreitert und nachgelegt, bis `budget_bytes` verzehrt ist,
        /// die Wanduhr `wand_ms` ruft oder `abbruch` ja sagt (Launcher:
        /// Taste oder Spiel-Ende). Rückgabe: (Verzehr, Underruns).
        pub fn durch_mischer(
            steuer: &mut rosshda::treiber::Steuerwerk<UefiGeraet<'_>>,
            budget_bytes: u64,
            wand_ms: u32,
            mut nachfuellen: impl FnMut(),
            mut abbruch: impl FnMut() -> bool,
        ) -> (u64, u32) {
            let mut randel = [0i16; TAKT];
            let mut fuellen = |ziel: &mut [u8]| {
                // Der Client fuellt zuerst — seine Ausleihe endet mit ihm.
                // Erst DANNA leiht dieser Pfad den Mischer, frisch und kurz:
                // eine gehobene Ausleihe, die den Client-Rueckruf ueberdauert,
                // waere die zweite gleichzeitige `&mut` auf dem einen
                // statischen Mischer (Tor M7, Fund F1: gestapelte Anleihen,
                // vom Compiler zu lautem Caching erlaubt).
                nachfuellen();
                mischer().pull(&mut randel);
                for (rahmen, klang) in ziel.as_chunks_mut::<4>().0.iter_mut().zip(randel) {
                    let b = klang.to_le_bytes();
                    rahmen.copy_from_slice(&[b[0], b[1], b[0], b[1]]);
                }
            };
            if steuer.wiedergabe_starten(&mut fuellen).is_err() {
                return (0, mischer().total_underruns());
            }
            let an = steuer.wanduhr();
            let wand_budget = 24_000u32.saturating_mul(wand_ms);
            let mut verzehrt = 0u64;
            // Iterationskappe ist Nur-Sicherheitsnetz (taube Wanduhr), nie
            // Ausstieg: eine Runde kostet unter QEMU ~75 µs (MMIO-Leset +
            // 2048-B-Schreiben), 10 s Strom brauchen ~130 000 Runden.
            // (Lehre Beweislauf M7-4: ein Kappe von 2000 schnitt jeden Strom
            // nach ~150 ms ab — die Wanduhr und der Verzehr beenden den Lauf.)
            for _ in 0..300_000u32 {
                if abbruch() {
                    break;
                }
                match steuer.pumpe(&mut fuellen) {
                    Ok(s) => {
                        verzehrt = u64::from(s.umlaeufe)
                            .saturating_mul(u64::from(rosshda::regs::PUFFER_B))
                            + u64::from(s.lpib);
                        if verzehrt >= budget_bytes {
                            break;
                        }
                    }
                    Err(f) => {
                        uefi::println!("Audio-Dienst: Strom bricht nach {verzehrt} B — {f:?}.");
                        break;
                    }
                }
                if steuer.wanduhr().wrapping_sub(an) >= wand_budget {
                    uefi::println!("Audio-Dienst: Wandbudget ruft nach {verzehrt} B.");
                    break;
                }
            }
            steuer.wiedergabe_stoppen();
            (verzehrt, mischer().total_underruns())
        }

        /// Der Dienst-Nachweis beim Boot: beide Ton-Clients — Dienst-
        /// Eigenton (440 Hz) und Gast-Klang (M6) — docken an denselben
        /// persistenten Mischer und rollen in einem Strom durch denselben
        /// Controller; der Mischer mischt, die Underrun-Zahl steht im
        /// Laufbericht. Fund wie Fehlschlag werden benannt; der Boot
        /// kippt nicht.
        pub fn nachweis(bs: &BootServices) {
            uefi::println!("Audio-Dienst: Mischer läuft — ein Mischer, alle Ton-Clients (§22).");
            // 1) Dienst-Eigenton andocken: 1 s 440 Hz, Recht aus seinem
            //    Manifest — keine Sonderrechte (dieselbe §22-Schwelle).
            let mut dienst_id = None;
            match docke(&recht_schild(rossspiele::DIENST_MANIFEST)) {
                Ok(id) => dienst_id = Some(id),
                Err(f) => uefi::println!("Audio-Dienst: Eigenton abgewiesen — {f:?}."),
            }
            // 2) Gast-Klang (M6): derselbe Mischer, zweiter Client. Der
            //    Mischer mischt mono und verbreitert unten zu stereo —
            //    darum nimmt der Dienst den rohen Mono-Strom des Kaefigs.
            let gast = ton_beleg().map(|b| {
                b.pcm
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| i16::from_le_bytes([p[0], p[1]]))
                    .collect::<Vec<i16>>()
            });
            let mut gast_id = None;
            if gast.is_some() {
                match docke(&recht_schild(rossspiele::GAST_MANIFEST)) {
                    Ok(id) => gast_id = Some(id),
                    Err(f) => uefi::println!("Audio-Dienst: Gast abgewiesen — {f:?}."),
                }
            } else if dienst_id.is_some() {
                uefi::println!("Audio-Dienst: kein Gast-Klang beantragt — nur Eigenton.");
            }
            if dienst_id.is_none() && gast_id.is_none() {
                uefi::println!("Audio-Dienst: kein Client gedockt — kein Strom.");
                return;
            }
            if !karte(bs, |steuer| {
                let mut ton = Ton::neu(440, 48_000, 9_000);
                let gesamt = 48_000u64;
                let mut geschoben = 0u64;
                let mut zeiger = 0usize;
                let budget = (gesamt + gast.as_deref().map_or(0, |g| g.len()) as u64) * 4;
                let (verzehrt, underruns) = durch_mischer(
                    steuer,
                    budget,
                    6_000,
                    || {
                        if let Some(id) = dienst_id {
                            while geschoben < gesamt {
                                let mut sack = [0i16; TAKT];
                                ton.fuellen(&mut sack);
                                let n = usize::try_from((gesamt - geschoben).min(TAKT as u64))
                                    .unwrap_or(TAKT);
                                if !schiebe(id, &sack[..n]) {
                                    break; // Ring voll: der Takt war schneller
                                }
                                geschoben += n as u64;
                            }
                            if geschoben >= gesamt {
                                strom_zu(id); // fertiger Eigenton rauscht nicht
                            }
                        }
                        if let Some(id) = gast_id {
                            let rahmen = gast.as_deref().unwrap_or_default();
                            while zeiger < rahmen.len() {
                                let ende = (zeiger + TAKT).min(rahmen.len());
                                if !schiebe(id, &rahmen[zeiger..ende]) {
                                    break;
                                }
                                zeiger = ende;
                            }
                            if zeiger >= rahmen.len() {
                                strom_zu(id); // endlicher Gast-Klang, kein Muell
                            }
                        }
                    },
                    || false,
                );
                if dienst_id.is_some() {
                    uefi::println!(
                        "Audio-Dienst: Eigenton 440 Hz — {} B verzehrt, Underruns {}.",
                        verzehrt,
                        underruns
                    );
                }
                if gast_id.is_some() {
                    uefi::println!(
                        "Audio-Dienst: Gast-Klang durch denselben Mischer — {} B verzehrt, Underruns {}.",
                        verzehrt, underruns
                    );
                }
            }) {
                uefi::println!("Audio-Dienst: kein HDA-Controller — Mischer wartet ohne Strom.");
            }
            for id in dienst_id.into_iter().chain(gast_id) {
                mischer().undock(id);
            }
        }
    }
    // — Ross Spiel-Launcher (M7-3) —

    /// Launcher im Kernel: `spiel liste | starte NAME | ende | status`.
    /// Die Regeln wohnen in `rossspiele::befehle` (host-geprüft, Konsole
    /// und Karte in denselben Worten, §18) — hier nur die Andockung:
    /// ConIn ist die Taste, GOP die Leinwand, der Audio-Dienst
    /// (`mod klang`) der eine Strom; das Spiel bekommt Ton allein aus
    /// seinem Manifest-Schild (Cap `audio`, §22). Beweis ist der echte
    /// Bildtakt mit Rücklese-Guard: ein Blt ist kein Bild, bis die
    /// Pixel vom Rahmen zurückerkommen. Fund wie Fehlschlag werden
    /// benannt; der Boot kippt nicht.
    mod spiel {
        use super::{klang, vec, BltOp, BltPixel, BltRegion, Boot, GraphicsOutput, SystemTable};
        use alloc::string::{String, ToString};
        use alloc::vec::Vec;
        use core::cell::Cell;
        use rossaudio::RT_FRAMES;
        use rossdisplay::{Flaeche, DUNKEL};
        use rossspiele::befehle::Launcher;
        use rossspiele::{manifest_fuer, raider, Taste};
        use uefi::proto::console::text::{Key, ScanCode};
        use uefi::table::boot::BootServices;
        use uefi::Handle;

        /// Bildtakt: eine HDA-Periode fasst 512 Frames bei 48 kHz ≈ 11 ms.
        const TICK_MS: u64 = 11;
        /// Jeder vierte Takt malt (≈ 22 Bilder/s) — der Ton ist der schnellere Takt.
        const BILD_JEDEN: u64 = 4;
        /// Tonbudget eines Laufs: ≈ 10 s (48 000 Frames/s · 4 B je Rahmen).
        const KLANG_B: u64 = 48_000 * 4 * 10;
        /// Wanduhr-Obergrenze eines Laufs in ms: ein hängendes Bildwerk
        /// darf den Boot nicht aufhalten.
        const WANDBUDGET_MS: u32 = 15_000;

        /// Die UEFI-Taste auf den Spielvertrag gemappt (§21: jeder
        /// Bedienweg landet bei derselben Aktion). Pfeile lenken,
        /// Enter/Leertaste schießt, F12 ist der Rückweg.
        fn tastenbelegung(ev: Key) -> Option<Taste> {
            match ev {
                Key::Special(ScanCode(0x004B | 0xE04B)) => Some(Taste::Links),
                Key::Special(ScanCode(0x004D | 0xE04D)) => Some(Taste::Rechts),
                Key::Special(ScanCode(0x0016 | 0xE016)) => Some(Taste::Ende),
                Key::Printable(c) => match u16::from(c) {
                    0x000D | 0x000A | 0x0020 => Some(Taste::Schuss),
                    _ => None,
                },
                _ => None,
            }
        }

        /// Das Spielfeld auf die Fläche, dann als Rechteck mittig auf den
        /// Schirm geblitt — nur die Spielfläche (320×200 = 256 KB), nie
        /// der ganze Schirm: ein 4-MB-Vollbild-Blit je Takt würde dem
        /// Tonstrom die Zeit wegnehmen. Der Rücklese-Guard holt dasselbe
        /// Rechteck pixelweise vom echten Framebuffer zurück: ein nicht
        /// dunkles Pixel im Feld zählt als Bild. Fund wie Fehlschlag
        /// werden benannt; der Boot kippt nicht.
        fn zeichne_rahmen(bs: &BootServices, handle: Handle, l: &mut Launcher, pixel: &Cell<bool>) {
            let Some(spiel) = l.spiel() else { return };
            let mut feld = Flaeche::neu(raider::BREITE, raider::HOEHE, DUNKEL);
            spiel.zeichne(&mut feld);
            let Ok(mut kopf) = bs.open_protocol_exclusive::<GraphicsOutput>(handle) else {
                return;
            };
            let (sw, sh) = kopf.current_mode_info().resolution();
            if sw == 0 || sh == 0 {
                return;
            }
            let (Ok(fbw), Ok(fbh)) = (
                usize::try_from(raider::BREITE),
                usize::try_from(raider::HOEHE),
            ) else {
                return;
            };
            let (bw, bh) = (fbw.min(sw), fbh.min(sh));
            let (x0, y0) = ((sw - bw) / 2, (sh - bh) / 2);
            let Some(gesamt) = bw.checked_mul(bh) else {
                return;
            };
            let mut puffer = vec![BltPixel::new(0, 0, 0); gesamt];
            for y in 0..bh {
                let Ok(fy) = u32::try_from(y) else { continue };
                for x in 0..bw {
                    let Ok(fx) = u32::try_from(x) else { continue };
                    if let Some([r, g, b, _]) = feld.pixel(fx, fy) {
                        if let Some(p) = puffer.get_mut(y * bw + x) {
                            *p = BltPixel::new(r, g, b);
                        }
                    }
                }
            }
            if kopf
                .blt(BltOp::BufferToVideo {
                    buffer: &puffer,
                    src: BltRegion::Full,
                    dest: (x0, y0),
                    dims: (bw, bh),
                })
                .is_err()
            {
                return;
            }
            let mut rueck = vec![BltPixel::new(0, 0, 0); gesamt];
            if kopf
                .blt(BltOp::VideoToBltBuffer {
                    buffer: &mut rueck,
                    src: (x0, y0),
                    dest: BltRegion::Full,
                    dims: (bw, bh),
                })
                .is_ok()
            {
                // Beweispixel: ein Pixel heller als die Grundfarbe des
                // Feldes — Schiffe, Steine, Schüsse sind alle heller.
                let [d0, d1, d2, _] = DUNKEL;
                if rueck.iter().any(|p| {
                    i32::from(p.red) + i32::from(p.green) + i32::from(p.blue)
                        > i32::from(d0) + i32::from(d1) + i32::from(d2)
                }) {
                    pixel.set(true);
                }
            }
        }

        /// Das aktive Spiel laufen lassen, bis es selbst endigt, die
        /// Taste ruft (F12) oder ein Budget läuft aus: ein Takt ist eine
        /// HDA-Periode — Ton schieben, Welt schrittweisen, Bild malt
        /// jede vierte Periode. Andockung nur über das Manifest-Schild
        /// (§22); ohne HDA-Karte bleibt der Ton benannt aus. Die Taste
        /// holt sich jeder Takt aus der Boot-Tabelle (eigener Handle —
        /// dieselbe Maschine, kein Leihgabe-Streit mit `bs`).
        fn spiele(bs: &BootServices, l: &mut Launcher) {
            let Some(name) = l.spiel().map(|s| s.name().to_string()) else {
                uefi::println!("Spiel: keins läuft — `spiel starte NAME` beginnt eins.");
                return;
            };
            let Some(text) = manifest_fuer(&name) else {
                uefi::println!("Spiel: {name} führt kein Katalog-Manifest — kein Strom.");
                return;
            };
            let Ok(id) = klang::docke(&klang::recht_schild(text)) else {
                uefi::println!("Spiel: {name} dockt nicht an — der Audio-Dienst wies ab (§22).");
                return;
            };
            let bildwerk = bs.get_handle_for_protocol::<GraphicsOutput>().ok();
            if bildwerk.is_none() {
                uefi::println!("Spiel: kein Bildwerk — die Welt läuft ohne Bild.");
            }
            let laufen = Cell::new(true);
            let pixel = Cell::new(false);
            let verzehrt = Cell::new(0u64);
            let underruns = Cell::new(0u32);
            let karte_da = klang::karte(bs, |steuer| {
                let (v, u) = klang::durch_mischer(
                    steuer,
                    KLANG_B,
                    WANDBUDGET_MS,
                    || {
                        // Ein Takt: Taste, Welt, Ton — und Bild nach Takt.
                        if let Some(mut st) = uefi::table::system_table_boot() {
                            if let Ok(Some(ev)) = st.stdin().read_key() {
                                if let Some(t) = tastenbelegung(ev) {
                                    l.taste(t);
                                }
                            }
                        }
                        l.schritt(TICK_MS);
                        let Some(s) = l.spiel() else {
                            // Das Spiel ist vorbei (tod, verlassen): vor dem
                            // Abtritt Strom-Ende erklaeren — sonst pullt der
                            // naechste Takt in einen leeren Ring und der
                            // Bericht zaehlt eine ganze Periode Underruns aus
                            // Abschiedsstille (Lehre Beweislauf M7-4: 512).
                            klang::strom_zu(id);
                            laufen.set(false);
                            return;
                        };
                        let pcm = s.ton(RT_FRAMES);
                        if pcm.is_empty() {
                            // Das Spiel hat nichts mehr zu sagen (tot, Klänge
                            // verhallt): Strom-Ende — Stille bis zum Budget,
                            // aber kein Underrun-Regen (Vertrag in docs/24).
                            klang::strom_zu(id);
                        } else {
                            klang::schiebe(id, &pcm);
                        }
                        if let Some(handle) = bildwerk {
                            if l.rahmen().is_multiple_of(BILD_JEDEN) {
                                zeichne_rahmen(bs, handle, l, &pixel);
                            }
                        }
                    },
                    || !laufen.get(),
                );
                verzehrt.set(v);
                underruns.set(u);
            });
            klang::los(id);
            uefi::println!(
                "Spiel: {name} — {} Rahmen, {} B Ton {}, Underruns {}, Bild {}.",
                l.rahmen(),
                verzehrt.get(),
                if karte_da { "verzehrt" } else { "ohne Karte" },
                underruns.get(),
                if pixel.get() {
                    "zurückgelesen"
                } else {
                    "unbewiesen"
                },
            );
        }

        /// Der Launcher-Nachweis beim Boot: der scriptede Weg `liste →
        /// starte game.raider → Lauf mit Ton und Bild → ende → status`.
        /// Die Antworten liefert `rossspiele::befehle` — dieselben Worte,
        /// die die Konsole später spricht; der Lauf geht durch den
        /// Audio-Dienst und GOP. Ohne HDA oder ohne Taste bleibt alles
        /// benannt; der Boot kippt nicht.
        pub fn nachweis(st: &mut SystemTable<Boot>) {
            let mut l = Launcher::neu();
            l.seed = 7;
            let protokoll: Vec<String> = ["spiel liste", "spiel starte game.raider"]
                .into_iter()
                .filter_map(|zeile| l.geben(zeile))
                .collect();
            for antwort in protokoll {
                uefi::println!("Spiel (Konsole): {antwort}");
            }
            if l.hat_spiel() {
                spiele(st.boot_services(), &mut l);
            }
            for zeile in ["spiel ende", "spiel status"] {
                if let Some(antwort) = l.geben(zeile) {
                    uefi::println!("Spiel (Konsole): {antwort}");
                }
            }
        }
    }

    mod media {
        use super::hda::UefiGeraet;
        use super::nvme::PciIo;
        use super::{vec, BltOp, BltPixel, BltRegion, Boot, GraphicsOutput, SystemTable};
        use alloc::format;
        use alloc::string::String;
        use alloc::vec::Vec;
        use rossaudio::{Latency, Mixer};
        use rossdisplay::{Flaeche, DUNKEL, FOKUS, KOERPER, RAND, TEXT};
        use rosshda::regs::PUFFER_B;
        use rosshda::treiber::Steuerwerk;
        use rosslib::Class;
        use rossmedia::{dekodieren, Spieler, Wav};
        use rossmod::policy::AllowList;
        use rossvideo::{dekodieren as dekodiere_jpeg, Bild, Takt};
        use uefi::table::boot::{
            BootServices, OpenProtocolAttributes, OpenProtocolParams, ScopedProtocol, SearchType,
        };

        /// Proben je Misch-Aufruf: eine DMA-Periode (2048 B = 1024 i16).
        const PERIODE_PROBEN: usize = 1024;

        /// Karte in Pixeln — mittig, weit weg vom Goldring (8,8) und dem
        /// Menue bei (40,159); die Screenshot-Pixelprobe tastet genau die
        /// hier benannten Stellen ab.
        const KARTE_B: usize = 320;
        const KARTE_H: usize = 72;

        /// Film (M3-6): drei Blenden, 2× vergrößert, Bildrate am
        /// Audio-Zähler — Blendenwechsel alle `rate / FILM_FPS` Proben.
        const FILM_FPS: u32 = 10;
        const FILM_SKALA: usize = 2;
        const FILM_KARTE_B: usize = 320;
        const FILM_KARTE_H: usize = 140;
        /// Bildansatz in der Filmkarte (Pixel).
        const FILM_BILD_X: usize = 10;
        const FILM_BILD_Y: usize = 24;

        /// Der Beweis: Datei lesen, dekodieren, Spur andocken, spielen —
        /// bis der Verzehrszaehler des Controllers das Stueck ganz
        /// verschlungen hat. Als Schlusspunkt malt der Player seine Karte
        /// (Screenshot-Beweis) — sie ist der letzte Blt des Bootes.
        pub fn medien_nachweis(st: &mut SystemTable<Boot>) {
            let bs = st.boot_services();
            let Some(daten) = super::disks::datei_lesen(bs, "/ton.wav") else {
                uefi::println!(
                    "Medien: /ton.wav auf keiner Btrfs-Root gelesen — Spielerkarte entfaellt."
                );
                return;
            };
            let stueck = match dekodieren(&daten) {
                Ok(w) => w,
                Err(f) => {
                    uefi::println!("Medien: ton.wav verworfen — {f:?}; Spielerkarte entfaellt.");
                    return;
                }
            };
            uefi::println!(
                "Medien: ton.wav gelesen — {} Hz, {} Kanal, {} Rahmen, Spitze {}.",
                stueck.rate,
                stueck.kanale,
                stueck.rahmen_zahl(),
                stueck.spitze()
            );
            // §22: eine Spur andocken geht nur mit `audio` in der Allowliste.
            let liste = AllowList::new().allow(Class::System, &["audio"]);
            let mut mixer = Mixer::new();
            let Ok(spur) = mixer.dock(Class::System, &liste, Latency::Buffered) else {
                uefi::println!(
                    "Medien: der Mischer hat die Spur abgewiesen — Spielerkarte entfaellt."
                );
                return;
            };
            // M3-6: der Film haengt an demselben Zaehler — dieselbe
            // Wiedergabe treibt den DMA, und jede Blenden grenze schaltet
            // das Bild um. Ohne Film laeuft der Ton allein (M3-5-Art).
            let mut film = film_laden(bs).and_then(|bilder| {
                let takt = Takt::neu(stueck.rate, FILM_FPS, bilder.len())?;
                Some(Film {
                    bilder,
                    takt,
                    grenzen: Vec::new(),
                })
            });
            if film.is_none() {
                uefi::println!("Medien: kein Film — der Ton laeuft allein.");
            }
            let mut leinwand = leinwand(bs);
            let gespielt = suche_controller(
                bs,
                &mut mixer,
                spur,
                &stueck,
                "ton.wav",
                3_000,
                film.as_mut(),
                leinwand.as_mut(),
            );
            if gespielt {
                // Meldungen zuerst, Karten zuletzt: jedes spaetere println
                // setzte Firmware-Text auf die gemalten Pixel.
                if let Some(f) = film.as_ref() {
                    if f.grenzen.len() == f.takt.anzahl() {
                        let grenzen =
                            f.grenzen
                                .iter()
                                .enumerate()
                                .fold(String::new(), |acc, (n, g)| {
                                    if n == 0 {
                                        format!("{g}")
                                    } else {
                                        format!("{acc}/{g}")
                                    }
                                });
                        uefi::println!(
                            "Medien: Film gespielt — {} Blenden synchron bei Proben {}.",
                            f.takt.anzahl(),
                            grenzen
                        );
                    } else {
                        uefi::println!(
                            "Medien: Film hielt nicht mit — {} von {} Blenden gezeigt.",
                            f.grenzen.len(),
                            f.takt.anzahl()
                        );
                    }
                }
                match leinwand.as_mut() {
                    Some(g) => {
                        spieler_karte(
                            g,
                            &format!(
                                "ton.wav - {} Hz - {} Rahmen",
                                stueck.rate,
                                stueck.rahmen_zahl()
                            ),
                        );
                        if let Some(f) = film.as_ref() {
                            // Die Filmkarte ist der allerletzte Blt des
                            // Bootes — ihr folgt nur noch die stall-Schleife.
                            film_karte(g, f);
                        }
                    }
                    None => uefi::println!("Medien: Karten entfallen — keine Leinwand."),
                }
            } else {
                uefi::println!("Medien: Spielerkarte entfaellt — Stueck nicht gespielt.");
            }
        }

        /// M3-7: Der Gruessungsklang nach gelungener Anmeldung — derselbe
        /// Weg wie der Beweiston: lesen, dekodieren, mischen, bis der DMA
        /// alles verschlungen hat. Ohne Film, ohne Spielerkarte (die
        /// Login-Karte ist das Schlussbild). Rueckgabe: hat der Controller
        /// das Stueck wirklich ganz gehoert?
        pub(super) fn login_klang(bs: &BootServices) -> bool {
            let Some(daten) = super::disks::datei_lesen(bs, "/login.wav") else {
                uefi::println!(
                    "Login: /login.wav auf keiner Btrfs-Root gelesen — Gruessungsklang entfaellt."
                );
                return false;
            };
            let stueck = match dekodieren(&daten) {
                Ok(w) => w,
                Err(f) => {
                    uefi::println!(
                        "Login: login.wav verworfen — {f:?}; Gruessungsklang entfaellt."
                    );
                    return false;
                }
            };
            uefi::println!(
                "Login: login.wav gelesen — {} Hz, {} Kanal, {} Rahmen.",
                stueck.rate,
                stueck.kanale,
                stueck.rahmen_zahl()
            );
            let liste = AllowList::new().allow(Class::System, &["audio"]);
            let mut mixer = Mixer::new();
            let Ok(spur) = mixer.dock(Class::System, &liste, Latency::Buffered) else {
                uefi::println!(
                    "Login: der Mischer hat die Spur abgewiesen — Gruessungsklang entfaellt."
                );
                return false;
            };
            // Budget nach Stuecklaenge, nie nach Rate: der HDA-DMA verzehrt
            // unter diesem Grund langsamer, als die Wanduhr anzeigt (gemessen
            // ~81 % der Echtzeit), ein hartes 12-s-Zahl liesse 9,6 s Klang
            // deshalb immer bei ~97 % haengen — und „STUCK" waere eine Luege
            // ueber die eigene Budgetrechnung, nicht ueber die Karte. Also
            // doppelte Stuecklaenge plus Rand; abgebrochen wird spaetestens
            // trotzdem (Wanduhr-Budget).
            let dauer_ms = stueck
                .rahmen_zahl()
                .saturating_mul(1000)
                .checked_div(usize::try_from(stueck.rate).unwrap_or(1))
                .unwrap_or(0);
            let budget_ms = dauer_ms
                .saturating_mul(2)
                .saturating_add(5_000)
                .min(usize::try_from(u32::MAX).unwrap_or(usize::MAX))
                as u32;
            suche_controller(
                bs,
                &mut mixer,
                spur,
                &stueck,
                "login.wav",
                budget_ms,
                None,
                None,
            )
        }

        /// Der Film auf der Btrfs-Root: drei Inline-JPEGs aus dem Gold-
        /// bild. Fehlt oder taugt auch nur eine Blende, gibt es None
        /// (benannt) — dann laeuft der Ton allein.
        fn film_laden(bs: &BootServices) -> Option<Vec<Bild>> {
            let mut bilder = Vec::new();
            for name in ["/film-0.jpg", "/film-1.jpg", "/film-2.jpg"] {
                let Some(daten) = super::disks::datei_lesen(bs, name) else {
                    uefi::println!("Medien: {name} nicht gelesen — Film entfaellt.");
                    return None;
                };
                match dekodiere_jpeg(&daten) {
                    Ok(b) => bilder.push(b),
                    Err(f) => {
                        uefi::println!("Medien: {name} verworfen — {f}.");
                        return None;
                    }
                }
            }
            Some(bilder)
        }

        /// Die erste oeffnbare GOP — die Leinwand der Karten. Ohne sie
        /// fehlen nur die Karten; Ton und Filmlogik bleiben.
        pub(super) fn leinwand(bs: &BootServices) -> Option<ScopedProtocol<'_, GraphicsOutput>> {
            let Ok(handles) = bs.locate_handle_buffer(SearchType::from_proto::<GraphicsOutput>())
            else {
                return None;
            };
            for &handle in handles.iter() {
                if let Ok(gop) = bs.open_protocol_exclusive::<GraphicsOutput>(handle) {
                    return Some(gop);
                }
            }
            None
        }

        /// Ein Film: Blenden, Takt und die aufgezeichneten Grenzen — wann
        /// der Audio-Zaehler die je naechste Blende freigab.
        struct Film {
            bilder: Vec<Bild>,
            takt: Takt,
            grenzen: Vec<u32>,
        }

        impl Film {
            /// Hat der Audio-Zaehler die naechste Blende erreicht: sie
            /// weiterzaehlen und melden. Nach einer langen Periode kann
            /// der Naechstenlauf mehrere verlangen — die Schleife beim
            /// Aufrufer zeigt sie der Reihe nach.
            fn naechste(&mut self, proben: u64) -> Option<usize> {
                let i = self.grenzen.len();
                if i < self.bilder.len() && self.takt.rahmen(proben) >= i {
                    self.grenzen.push(proben.min(u32::MAX as u64) as u32);
                    Some(i)
                } else {
                    None
                }
            }
        }

        /// Lage der Filmkarte: mittig unter der Spielerkarte — beide in
        /// derselben Breite, keins ueberlappt. Zu kleiner Schirm: None,
        /// dann gibt es nur die Spielerkarte.
        fn film_layout(sw: usize, sh: usize) -> Option<(usize, usize)> {
            if sw < KARTE_B + 8 || sh < KARTE_H + FILM_KARTE_H + 24 {
                return None;
            }
            Some(((sw - KARTE_B) / 2, (sh - KARTE_H) / 2 + KARTE_H + 16))
        }

        /// Eine Blende 2× nearest-neighbour hochskalieren und bliten —
        /// beim Abspiel wie in der Karte. Ein abgewiesener Blt bleibt hier
        /// stumm: die Karte meldet ihren eigenen.
        fn zeige_blende(gop: &mut GraphicsOutput, bild: &Bild, x: usize, y: usize) {
            let (bw, bh) = (
                usize::from(bild.breite) * FILM_SKALA,
                usize::from(bild.hoehe) * FILM_SKALA,
            );
            let mut puffer = vec![BltPixel::new(0, 0, 0); bw * bh];
            for j in 0..usize::from(bild.hoehe) {
                for i in 0..usize::from(bild.breite) {
                    let o = (j * usize::from(bild.breite) + i) * 3;
                    let p = BltPixel::new(bild.rgb[o], bild.rgb[o + 1], bild.rgb[o + 2]);
                    for dy in 0..FILM_SKALA {
                        for dx in 0..FILM_SKALA {
                            puffer[(j * FILM_SKALA + dy) * bw + i * FILM_SKALA + dx] = p;
                        }
                    }
                }
            }
            let _ = gop.blt(BltOp::BufferToVideo {
                buffer: &puffer,
                src: BltRegion::Full,
                dest: (x, y),
                dims: (bw, bh),
            });
        }

        /// Der erste HDA-Controller traegt den Beweis; Fund wie
        /// Nicht-Fund bleiben benannt (gleiche PciIo-Naht wie `mod hda`).
        /// Rueckgabe: war das Stueck durch den DMA? (Karten-Erlaubnis)
        /// `titel` nennt das Stueck in der Meldung, `budget_ms` ist die
        /// aeusserste Wanduhr — der kurze Beweiston braucht 3 s, der
        /// 9,6-s-Gruessungsklang (M3-7) bekommt 12 s.
        // Die Media-Plumbing-Naht: alle Felder sind je Aufruf
        // verschieden — ein Parameterbündel waere Zeremonie ohne Sinn.
        #[allow(clippy::too_many_arguments)]
        fn suche_controller(
            bs: &BootServices,
            mixer: &mut Mixer,
            spur: u32,
            stueck: &Wav,
            titel: &str,
            budget_ms: u32,
            film: Option<&mut Film>,
            leinwand: Option<&mut ScopedProtocol<'_, GraphicsOutput>>,
        ) -> bool {
            let Ok(handles) = bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) else {
                uefi::println!("Medien: PciIo-Protokoll nicht auffindbar.");
                return false;
            };
            for &handle in handles.iter() {
                // M2-14-Lektion gilt weiter: nur GetProtocol oeffnen.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("ton", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("Medien: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                if !protokoll.einschalten() {
                    uefi::println!("Medien: Busmaster nicht aktivierbar — Stueck ungespielt.");
                    return false;
                }
                let vid = protokoll
                    .hersteller()
                    .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                    .unwrap_or_else(|| "unbekannt".into());
                let mut steuer = match Steuerwerk::anschalten(UefiGeraet::neu(&protokoll, bs)) {
                    Ok(s) => s,
                    Err(f) => {
                        uefi::println!("Medien ({vid}): Treiber versagt — {f:?}.");
                        return false;
                    }
                };
                return spiele(
                    &mut steuer,
                    mixer,
                    spur,
                    stueck,
                    &vid,
                    titel,
                    budget_ms,
                    film,
                    leinwand,
                );
            }
            uefi::println!("Medien: kein HDA-Controller — Stueck unbelauscht.");
            false
        }

        /// Spieler -> Mischer -> DMA: der Fueller speist je Periode die
        /// naechsten Rahmen des Spielers in die Spur und zapft dann den
        /// Mischer ab — der DMA sieht nur Mischwerk. Gepocht wird, bis der
        /// Verzehrszaehler (Umlaeufe mal Ringlaenge + LPIB) das Stueck
        /// ganz verschlungen hat; erst dann ist der letzte Rahmen wirklich
        /// durch den Controller geflossen. Seit M3-6 haelt dieselbe
        /// Schleife den Film: was der DMA verzehrt hat, stellt die Blende.
        // wie oben: die Wiedergabe-Naht traegt Ton, Film und Karte
        // in festen Händen — ein Bundel waere Zeremonie ohne Sinn.
        #[allow(clippy::too_many_arguments)]
        fn spiele(
            steuer: &mut Steuerwerk<UefiGeraet<'_>>,
            mixer: &mut Mixer,
            spur: u32,
            stueck: &Wav,
            vid: &str,
            titel: &str,
            budget_ms: u32,
            mut film: Option<&mut Film>,
            mut leinwand: Option<&mut ScopedProtocol<'_, GraphicsOutput>>,
        ) -> bool {
            // Wo die Blenden haengen: an der Stelle, die spaeter auch die
            // Filmkarte nennt — Raterei gibt es nicht.
            let filmort = match (film.as_ref(), leinwand.as_ref()) {
                (Some(_), Some(g)) => {
                    let (sw, sh) = g.current_mode_info().resolution();
                    film_layout(sw, sh).map(|(kx, ky)| (kx + FILM_BILD_X, ky + FILM_BILD_Y))
                }
                _ => None,
            };
            let mut spieler = Spieler::neu(stueck);
            let inhalt_b = stueck.rahmen_zahl().saturating_mul(4).max(1); // Stereo 16 Bit
            let mut fuellen = |ziel: &mut [u8]| {
                let n = (ziel.len() / 2).min(PERIODE_PROBEN);
                let mut einspeis = [0i16; PERIODE_PROBEN];
                let mut gesendet = 0usize;
                while gesendet + 2 <= n {
                    match spieler.naechster() {
                        Some([l, r]) => {
                            einspeis[gesendet] = l;
                            einspeis[gesendet + 1] = r;
                            gesendet += 2;
                        }
                        None => break,
                    }
                }
                if gesendet > 0 {
                    // Volle Spur ist hier kein Grund zu werfen: der Rest
                    // waere Stille gewesen, und Stille liefert der Mischer
                    // selbst (Underrun-Zaehler zahlt honest mit).
                    let _ = mixer.submit(spur, &einspeis[..gesendet]);
                }
                let mut gemischt = [0i16; PERIODE_PROBEN];
                mixer.pull(&mut gemischt[..n]);
                for (byte, probe) in ziel
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(gemischt[..n].iter())
                {
                    byte.copy_from_slice(&probe.to_ne_bytes());
                }
            };
            if let Err(f) = steuer.wiedergabe_starten(&mut fuellen) {
                uefi::println!("Medien ({vid}): Wiedergabe gescheitert — {f:?}.");
                return false;
            }
            let an = steuer.wanduhr();
            let mut stand = None;
            let mut fertig = false;
            // Getrieben wird von der Controller-Wanduhr, nicht von
            // Zaehlungen: unter QEMU-TCG vergeht DMA-Verzehr langsamer als
            // jede Schleifenrate, ein Iterations-Zaehler waere ein Rat.
            // Das Wanduhr-Budget setzt der Aufrufer (kurzer Beweis: 3 s;
            // Gruessungsklang: 12 s) — die Iterationskappe laeuft mit.
            let kappe = budget_ms.saturating_mul(500).max(200_000);
            for _ in 0..kappe {
                match steuer.pumpe(&mut fuellen) {
                    Ok(s) => {
                        let verzehrt = u64::from(s.umlaeufe).saturating_mul(u64::from(PUFFER_B))
                            + u64::from(s.lpib);
                        stand = Some(s);
                        // M3-6: derselbe Zaehler fuer Ton und Bild —
                        // was der DMA verzehrt hat, stellt die Blende um.
                        if let (Some(f), Some(g), Some((x, y))) =
                            (film.as_mut(), leinwand.as_mut(), filmort)
                        {
                            let proben = verzehrt / 4; // Stereo-Rahmen, 16 Bit
                            while let Some(i) = f.naechste(proben) {
                                zeige_blende(g, &f.bilder[i], x, y);
                            }
                        }
                        if verzehrt >= inhalt_b as u64 {
                            fertig = true;
                        }
                    }
                    Err(f) => {
                        uefi::println!("Medien ({vid}): Pumpen abgebrochen — {f:?}.");
                        steuer.wiedergabe_stoppen();
                        return false;
                    }
                }
                if fertig {
                    break;
                }
                if steuer.wanduhr().wrapping_sub(an) >= 24_000 * budget_ms {
                    break; // Wanduhr-Budget — mehr Zeit nimmt kein Beweis
                }
            }
            steuer.wiedergabe_stoppen();
            let Some(s) = stand else {
                uefi::println!("Medien ({vid}): kein Pumpstand — Stueck ungehoert.");
                return false;
            };
            let verzehrt =
                u64::from(s.umlaeufe).saturating_mul(u64::from(PUFFER_B)) + u64::from(s.lpib);
            if verzehrt >= inhalt_b as u64 {
                uefi::println!(
                    "Medien ({vid}): {titel} gespielt — {} Rahmen, {} B von {} B verzehrt, LPIB {}, Umlaeufe {}, Underruns {}.",
                    stueck.rahmen_zahl(),
                    verzehrt,
                    inhalt_b,
                    s.lpib,
                    s.umlaeufe,
                    mixer.total_underruns()
                );
                true
            } else {
                uefi::println!(
                    "Medien ({vid}): ton.wav STUCK — nur {} B von {} B verzehrt, LPIB {}.",
                    verzehrt,
                    inhalt_b,
                    s.lpib
                );
                false
            }
        }

        /// Die Spielerkarte (M3-5 Screenshot-Beweis): mittig auf die freie
        /// Flaeche, Goldbalken ganz — das Stueck ist durch. Sie malt vor
        /// der Filmkarte; beide zusammen sind der Schlusspunkt, denn
        /// jedes spaetere println setzt Firmware-Text auf die gemalten
        /// Pixel. Fehlt die Leinwand, fehlen die Karten — der Ton bleibt.
        fn spieler_karte(gop: &mut GraphicsOutput, titel: &str) {
            let (sw, sh) = gop.current_mode_info().resolution();
            if sw < KARTE_B + 8 || sh < KARTE_H + 8 {
                uefi::println!("Medien: Spielerkarte passt nicht auf {sw}x{sh}.");
                return;
            }
            let kx = (sw - KARTE_B) / 2;
            let ky = (sh - KARTE_H) / 2;
            let mut flaeche = Flaeche::neu(KARTE_B as u32, KARTE_H as u32, KOERPER);
            flaeche.rand(0, 0, KARTE_B as u32, KARTE_H as u32, RAND);
            flaeche.text(10, 8, "ROSS PLAYER", TEXT);
            flaeche.text(10, 24, titel, TEXT);
            flaeche.text(10, 40, "Fortschritt 1000/1000", FOKUS);
            // Balken: Grundrille dunkel, Fuellung Gold — bei 1000/1000
            // deckt die Fuellung die Rille ganz. Pixelprobe (M3-5):
            // (kx+12, ky+55) muss Gold sehen, (kx+12, ky+66) Koerpergrau.
            flaeche.rechteck(10, 52, (KARTE_B - 20) as u32, 8, DUNKEL);
            flaeche.rechteck(10, 52, (KARTE_B - 20) as u32, 8, FOKUS);
            let mut puffer = vec![BltPixel::new(0, 0, 0); KARTE_B * KARTE_H];
            for y in 0..KARTE_H {
                for x in 0..KARTE_B {
                    if let Some([r, g, b, _]) = flaeche.pixel(x as u32, y as u32) {
                        puffer[y * KARTE_B + x] = BltPixel::new(r, g, b);
                    }
                }
            }
            let kb = kx + 12;
            let kyb = ky + 55;
            uefi::println!(
                "Medien: Spielerkarte gemalt — {KARTE_B}x{KARTE_H} bei ({kx},{ky}), Goldbalken bei ({kb},{kyb})."
            );
            if gop
                .blt(BltOp::BufferToVideo {
                    buffer: &puffer,
                    src: BltRegion::Full,
                    dest: (kx, ky),
                    dims: (KARTE_B, KARTE_H),
                })
                .is_err()
            {
                uefi::println!("Medien: Spielerkarte — GOP wies den Blt ab.");
            }
        }

        /// Die Filmkarte (M3-6 Screenshot-Beweis): letzte Blende im
        /// Maßstab 2×, Kopf- und Fortschrittszeile, Rand — und die
        /// serielle Zeile nennt das Blauprobe-Pixel, damit das Boot-
        /// Skript die Lage nicht rät, sondern abliest. Sie ist der
        /// allerletzte Blt des Bootes.
        fn film_karte(gop: &mut GraphicsOutput, film: &Film) {
            let (sw, sh) = gop.current_mode_info().resolution();
            let Some((kx, ky)) = film_layout(sw, sh) else {
                uefi::println!("Medien: Filmkarte passt nicht auf {sw}x{sh}.");
                return;
            };
            let Some(letzte) = film.bilder.last() else {
                return;
            };
            let (bw, bh) = (
                usize::from(letzte.breite) * FILM_SKALA,
                usize::from(letzte.hoehe) * FILM_SKALA,
            );
            if FILM_BILD_X + bw + 10 > FILM_KARTE_B || FILM_BILD_Y + bh + 16 > FILM_KARTE_H {
                uefi::println!("Medien: Film {bw}x{bh} passt nicht in die Karte.");
                return;
            }
            let mut flaeche = Flaeche::neu(FILM_KARTE_B as u32, FILM_KARTE_H as u32, KOERPER);
            flaeche.rand(0, 0, FILM_KARTE_B as u32, FILM_KARTE_H as u32, RAND);
            flaeche.text(10, 8, "ROSS FILM", TEXT);
            let zeile = format!(
                "Blende {}/{} - alle {} Proben",
                film.grenzen.len().min(film.takt.anzahl()),
                film.takt.anzahl(),
                film.takt.schritt()
            );
            flaeche.text(10, (FILM_BILD_Y + bh + 6) as u32, &zeile, FOKUS);
            let mut puffer = vec![BltPixel::new(0, 0, 0); FILM_KARTE_B * FILM_KARTE_H];
            for y in 0..FILM_KARTE_H {
                for x in 0..FILM_KARTE_B {
                    if let Some([r, g, b, _]) = flaeche.pixel(x as u32, y as u32) {
                        puffer[y * FILM_KARTE_B + x] = BltPixel::new(r, g, b);
                    }
                }
            }
            // Das Bild liegt über der Fläche — dieselbe 2×-Nearest-
            // Nachbar-Skalierung wie beim Abspiel.
            for j in 0..usize::from(letzte.hoehe) {
                for i in 0..usize::from(letzte.breite) {
                    let o = (j * usize::from(letzte.breite) + i) * 3;
                    let p = BltPixel::new(letzte.rgb[o], letzte.rgb[o + 1], letzte.rgb[o + 2]);
                    for dy in 0..FILM_SKALA {
                        for dx in 0..FILM_SKALA {
                            puffer[(FILM_BILD_Y + j * FILM_SKALA + dy) * FILM_KARTE_B
                                + FILM_BILD_X
                                + i * FILM_SKALA
                                + dx] = p;
                        }
                    }
                }
            }
            // Blauprobe: Mitte des 2×-Blocks von Quel pixel (2,20) — bei
            // film-2.jpg das blaue Band (50,70,200), zur Hälfte übermalt
            // vom Band, immerhin dominiert Blau. Das Skript prüft Dominanz,
            // nicht Exaktheit: JPEG ist verlustbehaftet.
            let px = kx + FILM_BILD_X + 2 * FILM_SKALA + 1;
            let py = ky + FILM_BILD_Y + 20 * FILM_SKALA + 1;
            uefi::println!(
                "Medien: Filmkarte gemalt — {FILM_KARTE_B}x{FILM_KARTE_H} bei ({kx},{ky}), Blauprobe bei ({px},{py})."
            );
            if gop
                .blt(BltOp::BufferToVideo {
                    buffer: &puffer,
                    src: BltRegion::Full,
                    dest: (kx, ky),
                    dims: (FILM_KARTE_B, FILM_KARTE_H),
                })
                .is_err()
            {
                uefi::println!("Medien: Filmkarte — GOP wies den Blt ab.");
            }
        }
    }

    /// Ross' Netzwerk-Geraet (M2-15): Andockstelle des `rossnet`-Treibers.
    /// Dieselbe Architektur wie `mod nvme`/`mod hda` — Roh-Bindung,
    /// Geraet-Naht, dann reine no_std-Logik aus dem Crate.
    mod netz {
        use super::nvme::PciIo;
        use super::{vec, GraphicsOutput};
        use alloc::boxed::Box;
        use alloc::format;
        use alloc::string::String;
        use alloc::vec::Vec;
        use rossai::dienst::Dienst;
        use rossai::endpunkt::Endpunkt;
        use rossai::geraet::CpuRechner;
        use rossai::sprecher::Sprecher;
        use rossnet::http::{self, Schritt};
        use rossnet::lausch::{Lausch, Rauschung, Zustand};
        use rossnet::paket::Segment;
        use rossnet::verbindung::{Stand, Verbindung};
        use rossnet::{Eingang, Fehler, Geraet, Rahmen, Steuerwerk};
        use rossshell::Wolke;
        use rossvideo::dekodieren;
        use uefi::proto::console::gop::{BltOp, BltPixel, BltRegion};
        use uefi::table::boot::{
            AllocateType, BootServices, MemoryType, OpenProtocolAttributes, OpenProtocolParams,
            SearchType,
        };

        /// Das `rossnet`-Geraet auf echtem Blech: Register durch PciIo-
        /// BAR0 (32 Bit — der e1000 hat nur volle Wortgriffe), Speicher
        /// direkt (bis ExitBootServices 1:1 identisch gemappt), die
        /// Wanduhr aus dem TSC (der e1000 fuehrt keinen freien Zaehler;
        /// QEMUs TARC-Register sind nicht emuliert).
        pub struct UefiGeraet<'a> {
            pci: &'a PciIo,
            bs: &'a BootServices,
            /// TSC-Ticks je Millisekunde (Kalibrierung in netz_suche).
            ticker: u64,
        }

        impl Geraet for UefiGeraet<'_> {
            fn reg_lesen(&mut self, off: u32) -> u32 {
                self.pci.reg_lesen(u64::from(off))
            }

            fn reg_schreiben(&mut self, off: u32, wert: u32) {
                self.pci.reg_schreiben(u64::from(off), wert);
            }

            fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
                let quelle = unsafe { core::slice::from_raw_parts(adr as *const u8, ziel.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
                let ziel = unsafe { core::slice::from_raw_parts_mut(adr as *mut u8, quelle.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
                let adr = self
                    .bs
                    .allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, 1)
                    .map_err(|_| Fehler::GeraetAntwortetNicht("kein Seitenrahmen"))?;
                unsafe { core::ptr::write_bytes(adr as *mut u8, 0, 4096) };
                Ok(adr)
            }

            fn millis(&mut self) -> u64 {
                // Der TSC laeuft unter QEMU wie auf echtem Blech mit;
                // die Kalibrierung in netz_suche gibt die Waehrung.
                (unsafe { core::arch::x86_64::_rdtsc() }) / self.ticker.max(1)
            }
        }

        /// Takt der Wanduhr: 10 ms BootServices-Stall gegen den TSC.
        pub(super) fn kalibriere_ticker(bs: &BootServices) -> u64 {
            let t0 = unsafe { core::arch::x86_64::_rdtsc() };
            bs.stall(10_000);
            let t1 = unsafe { core::arch::x86_64::_rdtsc() };
            t1.saturating_sub(t0) / 10
        }

        /// Suche nach Ethernet-Controllern; Fund wie Fehlschlag benannt.
        /// Die Sperrliste (§9) spricht zuerst: ein gesperrter Controller
        /// wird nicht einmal gesucht — die Liste entscheidet vor der Arbeit.
        pub fn netz_suche(bs: &BootServices, sperren: &rossrecovery::Sperren) {
            if sperren.ist_gesperrt("netz.e1000") {
                uefi::println!(
                    "Netz: netz.e1000 steht auf der Sperrliste — Treiber bleibt zu (§9)."
                );
                return;
            }
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!("Netz-Suche: PciIo-Protokoll nicht auffindbar.");
                    return;
                }
            };
            let ticker = kalibriere_ticker(bs);
            let mut funde = 0usize;
            for &handle in handles.iter() {
                // M2-14-Lektion: nur GetProtocol — der Exclusive-Open
                // haengt auf manchen Firmware-Handles.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("netz", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("Netz-Suche: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                funde += 1;
                if !protokoll.einschalten() {
                    uefi::println!("Netz: Busmaster nicht aktivierbar — uebersprungen.");
                    continue;
                }
                besuche_netz(bs, &protokoll, ticker);
            }
            if funde == 0 {
                uefi::println!("Netz-Suche: kein Ethernet-Controller (Klasse 02h) gefunden.");
            }
        }

        /// Ein Controllerbesuch: Treiber hoch, Visitenkarte, dann der
        /// Austausch-Beweis (ARP-Anfrage -> Antwort des Gateways).
        /// M22-1: Welcher Kern welches Blech spricht, entscheidet die
        /// genannte Kennung — der 82599ES fährt `rossnet::neun_zehn`
        /// (ixgbe-Register), niemals der e1000-Kern (§17: kein Raten).
        fn besuche_netz(bs: &BootServices, pci: &PciIo, ticker: u64) {
            let ids = pci.hersteller();
            let vid = ids
                .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                .unwrap_or_else(|| "unbekannt".into());
            if ids == Some((0x8086, 0x10FB)) {
                besuch_neun_zehn(bs, pci, ticker, &vid);
                return;
            }
            let mut geraet = UefiGeraet { pci, bs, ticker };
            let mut steuer = match Steuerwerk::anschalten(&mut geraet) {
                Ok(s) => s,
                Err(f) => {
                    uefi::println!("Netz ({vid}): eigener Treiber gescheitert — {f:?}.");
                    return;
                }
            };
            let m = steuer.mac();
            uefi::println!(
                "Netz ({vid}): eigener Treiber steht — MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} aus EEPROM, Ringe geruestet.",
                m[0], m[1], m[2], m[3], m[4], m[5]
            );
            austausch_nachweis(&mut steuer, &vid);
            steuer.abschalten();
            uefi::println!("Netz ({vid}): Werke gestellt.");
        }

        /// 82599ES-Besuch (M22-1, docs/41): der zweite Kern — Reset am
        /// echten Silizium, Visitenkarte aus `RAL(0)/RAH(0)`, Link-Stand.
        /// Ohne Link ist jede Bahn eine **benannte Absage**, kein
        /// Abbruch (§17: Ross glaubt kein Medium hinein). Der Paket-
        /// austausch über diese Bahn ist M22-3; hier gilt: Bindung,
        /// BAR0 erreicht, Reset quittiert, MAC gelesen.
        fn besuch_neun_zehn(bs: &BootServices, pci: &PciIo, ticker: u64, vid: &str) {
            let geraet = UefiGeraet { pci, bs, ticker };
            let mut werk = rossnet::neun_zehn::Steuerwerk::neues(geraet);
            if let Err(f) = werk.anschalten() {
                uefi::println!("Netz ({vid}): 82599-Kern gescheitert — {f:?}.");
                return;
            }
            let m = werk.mac();
            uefi::println!(
                "Netz ({vid}): 82599-Kern steht — MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} aus RAL, Reset quittiert.",
                m[0], m[1], m[2], m[3], m[4], m[5]
            );
            if werk.link_schau() {
                uefi::println!(
                    "Netz ({vid}): Link oben — die Bahn waere bereit (Paket-Beweis: M22-3)."
                );
            } else {
                uefi::println!(
                    "Netz ({vid}): kein Link — benannte Absage: kein Glas-Partner am Port."
                );
            }
            match werk.abschalten() {
                Ok(()) => uefi::println!("Netz ({vid}): Werke gestellt."),
                Err(f) => uefi::println!("Netz ({vid}): 82599-Abschaltung meldet {f:?}."),
            }
        }

        /// Austausch-Beweis: wer hat 10.0.2.2? (QEMUs User-Mode-Netz
        /// antwortet als Gateway). Der Tuersteher ist der RX-Ring des
        /// Treibers — gesehen heisst: DMA-Rahmen lag wirklich im Puffer.
        /// Budget-Fact (QEMU-Spiegel): Jede RCTL-Schreibung bewaffnet
        /// den `flush_queue_timer` auf 1000 ms virtuelle Uhr — bis dahin
        /// ist `can_receive` false und die Antwort haelt in der
        /// Net-Core-Warteschlange. Echte Hardware kennt das nicht;
        /// das Budget ist Umgebungs-Spielraum, keine Treibersemantik.
        fn austausch_nachweis(steuer: &mut Steuerwerk<UefiGeraet<'_>>, vid: &str) {
            if let Err(f) = steuer.wer_frage([10, 0, 2, 15], [10, 0, 2, 2]) {
                uefi::println!("Netz ({vid}): ARP-Anfrage gescheitert — {f:?}.");
                return;
            }
            let an = steuer.wanduhr();
            let mut antwort = None;
            let mut daneben = 0u32;
            loop {
                match steuer.rahmen_abholen() {
                    Ok(Some(Rahmen::ArpAntwort { senden })) => {
                        antwort = Some(senden);
                        break;
                    }
                    Ok(Some(anderer)) => {
                        daneben += 1;
                        uefi::println!("Netz ({vid}): Rahmen {anderer:?}.");
                        if daneben > 16 {
                            break;
                        }
                    }
                    Ok(None) => {}
                    Err(f) => uefi::println!("Netz ({vid}): Rahmen verworfen — {f:?}."),
                }
                if steuer.wanduhr().wrapping_sub(an) > 2000 {
                    break;
                }
                core::hint::spin_loop();
            }
            match antwort {
                Some(a) => {
                    uefi::println!(
                        "Netz ({vid}): Austausch rollt — ARP-Antwort von {}.{}.{}.{} (MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}), gesendet {}, empfangen {}.",
                        a.ip[0],
                        a.ip[1],
                        a.ip[2],
                        a.ip[3],
                        a.mac[0],
                        a.mac[1],
                        a.mac[2],
                        a.mac[3],
                        a.mac[4],
                        a.mac[5],
                        steuer.befund.gesendet,
                        steuer.befund.empfangen
                    );
                    udp_nachweis(steuer, vid, &a.mac);
                }
                None => {
                    uefi::println!("Netz ({vid}): keine ARP-Antwort im Budget — Austausch aus.");
                }
            }
        }

        /// UDP-Beweis (M3-4): ein Datagramm durch den echten Ring. Bau,
        /// Abschicken und DD-Quittung sind Pflicht; Empfang ist ehrliche
        /// Kuer — die Antwort haengt von der Umgebung ab (die QEMU-User-
        /// Netze haben keinen garantierten Echo-Dienst). Dass der
        /// Empfangspfad selbstfaehig ist, beweist der Mock-Betrieb mit
        /// SLIRP-Echo-Rolle (`rossnet/tests/mockbetrieb.rs`).
        fn udp_nachweis(steuer: &mut Steuerwerk<UefiGeraet<'_>>, vid: &str, gateway: &[u8; 6]) {
            let marke = rossnet::paket::Marke {
                quell_ip: [10, 0, 2, 15],
                ziel_ip: [10, 0, 2, 2],
                quell_port: 5555,
                ziel_port: 7,
            };
            if let Err(f) = steuer.udp_abschicken(gateway, &marke, b"ROSS-M3-4") {
                uefi::println!("Netz ({vid}): UDP-Rahmen gescheitert — {f:?}.");
                return;
            }
            uefi::println!(
                "Netz ({vid}): UDP-Rahmen draht — 9 Byte Nutzdaten IPv4/UDP, DD quittiert, gesendet {}.",
                steuer.befund.gesendet
            );
            // Kuer: eine Antwort abholen, wenn eine kommt (Budget 2 s).
            let an = steuer.wanduhr();
            loop {
                match steuer.udp_abholen() {
                    Ok(Some(f)) => {
                        uefi::println!(
                            "Netz ({vid}): UDP-Antwort durch den Ring — {} Byte, Pruefsumme {}.",
                            f.laenge,
                            if f.geprueft {
                                "bestaetigt"
                            } else {
                                "nicht berechnet"
                            }
                        );
                        return;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        uefi::println!("Netz ({vid}): UDP-Rahmen verworfen — {e:?}.");
                        return;
                    }
                }
                if steuer.wanduhr().wrapping_sub(an) > 2000 {
                    uefi::println!(
                        "Netz ({vid}): keine UDP-Antwort im Budget — Ring bleibt sauber."
                    );
                    return;
                }
                core::hint::spin_loop();
            }
        }

        // — KI-Dienst (M4-8): Lauscher, HTTP, Endpunkt, Dienst, Sprecher —

        /// Ross' eigene IPv4 im QEMU-User-Netz (SLIRP vergibt sie fest).
        const ROSS_IPV4: [u8; 4] = [10, 0, 2, 15];
        /// Dienst-Port — der OpenAI-Endpunkt lauscht auf 8080.
        const KI_PORT: u16 = 8080;
        /// Ross' feste Aufmach-Kennung: kein Zufall, der nachspielen koennte.
        const KI_ISN: u32 = 20_261_219;
        /// Lesekappe des Stromlesers: 512 Byte haelt der Stapel je Blick
        /// fest im Haus — der Strom selbst waechst bis zur HTTP-Kappe.
        const KI_LESE_B: usize = 512;
        /// Schlauch-Stellungen ueber alle Bitten derselben Dienstzeit.
        const KI_SCHLAUCH: usize = 24;
        /// Quota des Nachweisbetriebes: Token je Minute und Geraet.
        const KI_KAPPE: u64 = 120;
        /// Budget des Lauschpumpens: 120 s Wanduhr — kommt kein Request,
        /// sagt der Boot das ehrlich und der Bootzug zieht weiter.
        const KI_BUDGET_MS: u64 = 120_000;

        /// Der Boot-Anschluss des KI-Dienstes: zweiter Besuch beim
        /// Ethernet-Controller (derselbe Weg wie `netz_suche`, Sperrliste
        /// zuerst!), dann pumpt Ross seinen ersten eigenen Dienst —
        /// Lauscher, HTTP-Leser, Endpunkt, Dienst und Sprecher aus den
        /// host-geprueften Crates. Die Consent-Zeile fuer das Nachweis-
        /// geraet wird offen gesprochen: Consent ist eine Tat, kein
        /// Zufall — sie steht mit Urheber im Protokoll.
        pub fn ki_nachweis(
            bs: &BootServices,
            sperren: &rossrecovery::Sperren,
            name: &str,
            stoff: &[u8],
        ) {
            if sperren.ist_gesperrt("netz.e1000") {
                uefi::println!(
                    "KI-Dienst: netz.e1000 steht auf der Sperrliste — Dienst bleibt zu (§9)."
                );
                return;
            }
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!(
                        "KI-Dienst: PciIo-Protokoll nicht auffindbar — Dienst bleibt zu."
                    );
                    return;
                }
            };
            let ticker = kalibriere_ticker(bs);
            for &handle in handles.iter() {
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("netz", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("KI-Dienst: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                if !protokoll.einschalten() {
                    continue;
                }
                let vid = protokoll
                    .hersteller()
                    .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                    .unwrap_or_else(|| "unbekannt".into());
                ki_besuch(bs, &protokoll, ticker, &vid, name, stoff);
                return;
            }
            uefi::println!("KI-Dienst: kein Ethernet-Controller — Dienst bleibt zu.");
        }

        /// Ein KI-Besuch: Treiber hoch, Bild als Redner aufrichten,
        /// Consent sprechen, dann die Pumpe. Jede Absage benennt sich;
        /// der Boot kippt nie.
        #[allow(clippy::too_many_arguments)]
        fn ki_besuch(
            bs: &BootServices,
            pci: &PciIo,
            ticker: u64,
            vid: &str,
            name: &str,
            stoff: &[u8],
        ) {
            // M22-1: der e1000-Kern trägt ARP/HTTP/Dienst — auf ixgbe-
            // Registern darf er nie laufen (benannte Absage statt
            // Blindgriff, §17). M22-4 dockt den 10G-Kern an.
            if pci.hersteller() == Some((0x8086, 0x10FB)) {
                uefi::println!(
                    "KI-Dienst ({vid}): 82599-Bahn trägt noch keinen Dienst — Absage benannt (M22-4)."
                );
                return;
            }
            let mut geraet = UefiGeraet { pci, bs, ticker };
            let mut steuer = match Steuerwerk::anschalten(&mut geraet) {
                Ok(s) => s,
                Err(f) => {
                    uefi::println!("KI-Dienst ({vid}): Treiber gescheitert — {f:?}.");
                    return;
                }
            };
            // Damit der Wirt Ross ueberhaupt adressieren kann, muss das
            // User-Netz Ross' MAC zu seiner IP kennen — derselbe Weg wie
            // M3-4: eine ARP-Anfrage vors Gateway, seine Antwort ist
            // Ballast fuer den Lauscher. Ohne diese Tat bleibt jeder
            // hostfwd-SYN in der Net-Core-Warteschlange stecken.
            if let Err(f) = steuer.wer_frage(ROSS_IPV4, [10, 0, 2, 2]) {
                uefi::println!("KI-Dienst ({vid}): ARP-Anfrage gescheitert — {f:?}.");
                steuer.abschalten();
                return;
            }
            // M5-4: der Redner laeuft ueber die M5-2-Schiene — eine
            // Maschine (hier die CPU-Referenz, das Geraet folgt mit M6)
            // fuehrt jeden Vorwaertsschritt als Zug aus. Dieselbe Maschine
            // rechnet bitgleich wie der direkte Pfad (von der M5-2-Randwacht
            // gehalten und hier am vollen Bild belegt), also ist die Antwort
            // wortgleich — die Beweiszeile nennt die Maschine beim Namen.
            let mut rot =
                match Sprecher::mit_rechner(stoff, KI_SCHLAUCH, Box::new(CpuRechner::neu())) {
                    Ok(r) => r,
                    Err(f) => {
                        uefi::println!("KI-Dienst ({vid}): Bild spricht nicht — {f}");
                        steuer.abschalten();
                        return;
                    }
                };
            uefi::println!(
                "KI-Dienst ({vid}): Redner steht — {name} mit {} Woertern am Schlauch {KI_SCHLAUCH} auf der Schiene, Rechner '{}'.",
                rot.vokabel().umfang(),
                rot.maschine()
            );
            let mut dienst = Dienst::neu(KI_KAPPE);
            dienst.modell_setzen(name);
            // Consent des Nachweisgeraets (wer=1) — durch die Dienstpforte,
            // offen protokolliert, nicht still gesetzt.
            let frage = format!("consent 1 ja {name}");
            let antwort = dienst.sprich(&mut rot, 1_000, frage.as_bytes());
            uefi::println!("KI-Dienst ({vid}): {antwort}");
            let mut porte = Endpunkt::neu();
            let mut lausch = Lausch::neu(ROSS_IPV4, KI_PORT, KI_ISN);
            // Sammel-Kappe: Die Pumpe holt jedes Segment voll ab, damit
            // kappt der Lausch nur ungelesene Bytes — ueber den Strom
            // wuerfe ein Gast sonst beliebig viel Haufen (bis zum
            // Allocator-Tod). HTTP-Kopf + Leib ist, was der Leser je
            // vertragen kann; mehr zu sammeln waehre luegen.
            const STROM_MAX: usize = http::KOPF_KAPPE + http::KOERPER_KAPPE;
            let mut strom: Vec<u8> = Vec::new();
            let mut puffer = [0u8; KI_LESE_B];
            let an = steuer.wanduhr();
            let mut beantwortet = false;
            let mut abgewiesen = false;
            let mut verworfen = false;
            let mut arp_gemeldet = false;
            let mut gez_arp = 0u32;
            let mut gez_tcp = 0u32;
            let mut gez_schaden = 0u32;
            loop {
                match steuer.eingang_abholen() {
                    Ok(Some(Eingang::Arp(frage))) => {
                        gez_arp += 1;
                        if frage.wer_ip == ROSS_IPV4 {
                            match steuer.antworte_arp(&frage, &ROSS_IPV4) {
                                Ok(()) => {
                                    if !arp_gemeldet {
                                        arp_gemeldet = true;
                                        uefi::println!(
                                            "KI-Dienst ({vid}): ARP beantwortet — {}.{}.{}.{} will Ross erreichen.",
                                            frage.quell_ip[0],
                                            frage.quell_ip[1],
                                            frage.quell_ip[2],
                                            frage.quell_ip[3]
                                        );
                                    }
                                }
                                Err(f) => {
                                    uefi::println!(
                                        "KI-Dienst ({vid}): ARP-Antwort gescheitert — {f:?}."
                                    );
                                }
                            }
                        }
                    }
                    Ok(Some(Eingang::Tcp(fang))) => {
                        gez_tcp += 1;
                        let seg = Segment {
                            quell_mac: fang.quell_mac,
                            marke: fang.marke,
                            sequenz: fang.sequenz,
                            bestaetigung: fang.bestaetigung,
                            fahnen: fang.fahnen,
                            fenster: fang.fenster,
                            daten: &fang.daten[..fang.laenge],
                        };
                        for r in lausch.verarbeite(&seg) {
                            let _ = steuer.tcp_abschicken(
                                &r.ziel_mac,
                                &r.marke,
                                r.sequenz,
                                r.bestaetigung,
                                r.fahnen,
                                r.fenster,
                                &r.daten,
                            );
                        }
                        loop {
                            let n = lausch.nimm(&mut puffer);
                            if n == 0 {
                                break;
                            }
                            if verworfen || beantwortet {
                                continue; // empfangen und quittiert, aber nicht mehr gesammelt
                            }
                            if strom.len() + n > STROM_MAX {
                                let rest = STROM_MAX - strom.len();
                                strom.extend_from_slice(&puffer[..rest.min(n)]);
                                verworfen = true;
                                uefi::println!(
                                    "KI-Dienst ({vid}): Bitte ueber der Sammelkappe — Verbindung wird geschlossen."
                                );
                                if let Some(r) = lausch.schliessen() {
                                    let _ = steuer.tcp_abschicken(
                                        &r.ziel_mac,
                                        &r.marke,
                                        r.sequenz,
                                        r.bestaetigung,
                                        r.fahnen,
                                        r.fenster,
                                        &r.daten,
                                    );
                                }
                                continue;
                            }
                            strom.extend_from_slice(&puffer[..n]);
                        }
                        if !beantwortet && !verworfen {
                            match http::lese(&strom) {
                                Schritt::Fertig(anfrage) => {
                                    beantwortet = true;
                                    let zeit = 2_000 + steuer.wanduhr().wrapping_sub(an);
                                    let (status, grund, leib) =
                                        porte.behandele(&mut dienst, &mut rot, zeit, 1, &anfrage);
                                    uefi::println!(
                                    "KI-Dienst ({vid}): KI-Beweis: {status} {grund} — {} Bytes Bitte, {} Bytes Antwort durch den echten Stapel.",
                                    anfrage.koerper.len(),
                                    leib.len()
                                );
                                    uefi::println!("KI-Dienst ({vid}): Antwort: {grund}");
                                    let feld =
                                        http::antwort(status, grund, "application/json", &leib);
                                    for r in lausch.senden(&feld) {
                                        let _ = steuer.tcp_abschicken(
                                            &r.ziel_mac,
                                            &r.marke,
                                            r.sequenz,
                                            r.bestaetigung,
                                            r.fahnen,
                                            r.fenster,
                                            &r.daten,
                                        );
                                    }
                                    if let Some(r) = lausch.schliessen() {
                                        let _ = steuer.tcp_abschicken(
                                            &r.ziel_mac,
                                            &r.marke,
                                            r.sequenz,
                                            r.bestaetigung,
                                            r.fahnen,
                                            r.fenster,
                                            &r.daten,
                                        );
                                    }
                                }
                                Schritt::Misslungen(g) => {
                                    if !abgewiesen {
                                        abgewiesen = true;
                                        uefi::println!("KI-Dienst ({vid}): HTTP verworfen — {g}");
                                        if let Some(r) = lausch.schliessen() {
                                            let _ = steuer.tcp_abschicken(
                                                &r.ziel_mac,
                                                &r.marke,
                                                r.sequenz,
                                                r.bestaetigung,
                                                r.fahnen,
                                                r.fenster,
                                                &r.daten,
                                            );
                                        }
                                    }
                                    verworfen = true; // nie erneut ueber den ganzen Strom parsen
                                }
                                Schritt::BrauchtMehr => {}
                            }
                        }
                    }
                    Ok(None) => {
                        steuer.wanduhr();
                    }
                    Err(e) => {
                        // Schad-Rahmen sind Ballast, kein Dienst-Ende: Ein
                        // einzelter Stoerer (IHL-Trick, Wackel-Pruefsumme,
                        // Rand-Rahmen) darf den Dienst nicht fuer den Rest
                        // des Bootes toeten. Meldet dreimal, dann still.
                        gez_schaden += 1;
                        if gez_schaden <= 3 {
                            uefi::println!(
                                "KI-Dienst ({vid}): Schad-Rahmen uebergangen ({gez_schaden}): {e:?}."
                            );
                        }
                    }
                }
                if beantwortet && lausch.zustand() == Zustand::Lauschend {
                    uefi::println!("KI-Dienst ({vid}): Verbindung geschlossen — Dienst pumpte bis zum Gast-FIN.");
                    break;
                }
                if steuer.wanduhr().wrapping_sub(an) > KI_BUDGET_MS {
                    if beantwortet {
                        break;
                    }
                    uefi::println!(
                        "KI-Dienst ({vid}): kein Request im Budget — Boot-Beweis bleibt schuldig."
                    );
                    break;
                }
                core::hint::spin_loop();
            }
            steuer.abschalten();
            uefi::println!(
                "KI-Dienst ({vid}): Zaehlwerk — TCP {gez_tcp}, ARP {gez_arp}, Schad {gez_schaden}, Rahmen durch den Cursor {}.",
                steuer.befund.empfangen
            );
            uefi::println!("KI-Dienst ({vid}): Werke gestellt.");
        }

        // — Cloud (M6-4): Ross klagt draussen — HTTP-Ordnermount —

        /// Der Wolke-Dienst wohnt auf dem Wirt: SLIRP' 10.0.2.2 ist der
        /// Wirt selbst (Gast → Wirt ohne hostfwd-Tuer; die hostfwd-Tuer
        /// gilt nur umgekehrt).
        const WIRT: [u8; 4] = [10, 0, 2, 2];
        /// Port des Wirts-Servers im Boot-Skript.
        const WOLKE_PORT: u16 = 8099;
        /// Ross' Kundenport — je Abholung einer hoeher, damit zwei
        /// Bitten nie dieselbe Marke teilen.
        const WOLKE_KUNDE: u16 = 51000;
        /// Aufmach-Kennung des Klaegers: kein Zufall, der nachspielen koennte.
        const WOLKE_ISN: u32 = 20_261_224;
        /// Aeusserste Wanduhr je Abholung: Handlauf, Bitte, Antwort, Ende.
        const WOLKE_BUDGET_MS: u64 = 20_000;
        /// Host-Kennung in der Anfrage (nur Text, kein Anschluss).
        const WOLKE_HOST: &str = "10.0.2.2:8099";

        /// Abholung durch die aktive Verbindung: Handlauf, GET, Leib.
        /// Der Fehlschlag nennt sich als Wort; der Boot kippt nie.
        fn hole(
            steuer: &mut Steuerwerk<UefiGeraet<'_>>,
            ziel_mac: &[u8; 6],
            kunde_port: u16,
            pfad: &str,
        ) -> Result<http::Antwort, String> {
            /// Ein Rauschungsrahmen auf den Draht.
            fn schicke(
                steuer: &mut Steuerwerk<UefiGeraet<'_>>,
                r: &Rauschung,
            ) -> Result<(), String> {
                steuer
                    .tcp_abschicken(
                        &r.ziel_mac,
                        &r.marke,
                        r.sequenz,
                        r.bestaetigung,
                        r.fahnen,
                        r.fenster,
                        &r.daten,
                    )
                    .map_err(|f| format!("der Rahmen kam nicht hinaus — {f:?}."))
            }
            let mut v = Verbindung::neu(
                ROSS_IPV4, kunde_port, WIRT, WOLKE_PORT, *ziel_mac, WOLKE_ISN,
            );
            let r = v
                .oeffne()
                .ok_or_else(|| String::from("das SYN ging nicht hinaus."))?;
            schicke(steuer, &r)?;
            let mut gesendet = false;
            let mut strom: Vec<u8> = Vec::new();
            let mut brocken = [0u8; 4096];
            let an = steuer.wanduhr();
            loop {
                match steuer.eingang_abholen() {
                    Ok(Some(Eingang::Tcp(fang))) => {
                        let seg = Segment {
                            quell_mac: fang.quell_mac,
                            marke: fang.marke,
                            sequenz: fang.sequenz,
                            bestaetigung: fang.bestaetigung,
                            fahnen: fang.fahnen,
                            fenster: fang.fenster,
                            daten: &fang.daten[..fang.laenge],
                        };
                        for r in v.verarbeite(&seg) {
                            schicke(steuer, &r)?;
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => {}
                    Err(f) => return Err(format!("ein Rahmen fiel durch — {f:?}.")),
                }
                if !gesendet && v.stand() == Stand::Offen {
                    gesendet = true;
                    let bitte = http::anfrage(http::Methode::Get, WOLKE_HOST, pfad);
                    for r in v.senden(&bitte) {
                        schicke(steuer, &r)?;
                    }
                }
                loop {
                    let n = v.nimm(&mut brocken);
                    if n == 0 {
                        break;
                    }
                    strom.extend_from_slice(&brocken[..n]);
                }
                match http::lese_antwort(&strom) {
                    http::Antwortschritt::Fertig(a) => return Ok(a),
                    http::Antwortschritt::Misslungen(g) => return Err(g),
                    http::Antwortschritt::BrauchtMehr => {
                        if v.stand() == Stand::Zu {
                            return Err(String::from(
                                "die Verbindung endete vor der vollen Antwort.",
                            ));
                        }
                    }
                }
                if steuer.wanduhr().wrapping_sub(an) > WOLKE_BUDGET_MS {
                    return Err(String::from("kein Erfolg im Zeitbudget."));
                }
                core::hint::spin_loop();
            }
        }

        /// Die Wolkenkarte: das Wirtsbild 1:1 oben rechts, dann die
        /// Realitaetsprobe — zurueckgelesene Pixel muessen den
        /// dekodierten treffen (Stichprobe auf dem 4er-Raster).
        fn cloud_karte(gop: &mut GraphicsOutput, bild: &rossvideo::Bild, name: &str, vid: &str) {
            let (sw, sh) = gop.current_mode_info().resolution();
            let (bw, bh) = (usize::from(bild.breite), usize::from(bild.hoehe));
            if bw + 16 > sw || bh + 48 > sh {
                uefi::println!("Cloud ({vid}): das Bild passt nicht auf {sw}x{sh} — Karte zu.");
                return;
            }
            let (x, y) = (sw - bw - 8, 40);
            let mut puffer = vec![BltPixel::new(0, 0, 0); bw * bh];
            for j in 0..bh {
                for i in 0..bw {
                    let o = (j * bw + i) * 3;
                    puffer[j * bw + i] =
                        BltPixel::new(bild.rgb[o], bild.rgb[o + 1], bild.rgb[o + 2]);
                }
            }
            if gop
                .blt(BltOp::BufferToVideo {
                    buffer: &puffer,
                    src: BltRegion::Full,
                    dest: (x, y),
                    dims: (bw, bh),
                })
                .is_err()
            {
                uefi::println!("Cloud ({vid}): der Blt wurde abgewiesen — Karte aus.");
                return;
            }
            let mut screen = vec![BltPixel::new(0, 0, 0); bw * bh];
            if gop
                .blt(BltOp::VideoToBltBuffer {
                    buffer: &mut screen,
                    src: (x, y),
                    dest: BltRegion::Full,
                    dims: (bw, bh),
                })
                .is_err()
            {
                uefi::println!("Cloud ({vid}): die Ruecklese wurde abgewiesen — Pixel unbewiesen.");
                return;
            }
            let mut treff = 0usize;
            for dy in 0..5 {
                for dx in 0..5 {
                    let px = usize::min((bw / 4) * dx, bw - 1);
                    let py = usize::min((bh / 4) * dy, bh - 1);
                    let (r, g, b) = bild.pixel(px as u16, py as u16);
                    let p = &screen[py * bw + px];
                    if p.red == r && p.green == g && p.blue == b {
                        treff += 1;
                    }
                }
            }
            uefi::println!(
                "Cloud ({vid}): /{name} geblitt bei ({x},{y}) — Wiederkunft {treff}/25 Pixel treffen die Dekodierung.",
            );
        }

        /// Ein Wolkenbesuch: Treiber hoch, das Gateway erfragen, Liste
        /// holen und haerten, dem Explorer zeigen, ein Bild holen und
        /// dekodieren, auf den Schirm heben und die Pixel zuruecklesen.
        /// Jeder Fehlschlag benennt sich; der Boot kippt nie.
        fn cloud_besuch(bs: &BootServices, pci: &PciIo, ticker: u64, vid: &str) {
            // M22-1: Die Dienst-Bahn (ARP/UDP/HTTP) läuft auf dem
            // e1000-Kern. Der 82599-Kern spricht ixgbe-Register und trägt
            // den Dienst noch nicht — eigene, benannte Absage statt
            // Blindgriff in ein fremdes Raster (§17). M22-4 dockt an.
            if pci.hersteller() == Some((0x8086, 0x10FB)) {
                uefi::println!(
                    "Cloud ({vid}): 82599-Bahn trägt noch keinen Dienst — Absage benannt (M22-4)."
                );
                return;
            }
            let mut geraet = UefiGeraet { pci, bs, ticker };
            let mut steuer = match Steuerwerk::anschalten(&mut geraet) {
                Ok(s) => s,
                Err(f) => {
                    uefi::println!("Cloud ({vid}): Treiber gescheitert — {f:?}.");
                    return;
                }
            };
            // Wer hat 10.0.2.2? Das User-Netz antwortet als Gateway
            // (derselbe Austausch wie M3-4).
            if let Err(f) = steuer.wer_frage(ROSS_IPV4, WIRT) {
                uefi::println!("Cloud ({vid}): ARP-Anfrage gescheitert — {f:?}.");
                steuer.abschalten();
                return;
            }
            let mut ziel_mac = None;
            let an = steuer.wanduhr();
            loop {
                match steuer.rahmen_abholen() {
                    Ok(Some(Rahmen::ArpAntwort { senden })) if senden.ip == WIRT => {
                        ziel_mac = Some(senden.mac);
                        break;
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => {}
                    Err(_) => {}
                }
                if steuer.wanduhr().wrapping_sub(an) > 3_000 {
                    break;
                }
                core::hint::spin_loop();
            }
            let Some(mac) = ziel_mac else {
                uefi::println!("Cloud ({vid}): das Gateway antwortet nicht — die Wolke bleibt zu.");
                steuer.abschalten();
                return;
            };
            // 1) Die Liste: was die Wolke nennt, haertet der Mount.
            let liste = match hole(&mut steuer, &mac, WOLKE_KUNDE, "/liste") {
                Ok(a) => a,
                Err(g) => {
                    uefi::println!("Cloud ({vid}): die Liste kam nicht — {g}");
                    steuer.abschalten();
                    return;
                }
            };
            let wolke = match Wolke::aus_liste(&liste.koerper) {
                Ok(w) => w,
                Err(f) => {
                    uefi::println!("Cloud ({vid}): die Liste mountet nicht — {f:?}.");
                    steuer.abschalten();
                    return;
                }
            };
            // 2) Der Explorer: das Mount haelt der Rollenregel stand.
            let mut entdecker = rossshell::Entdecker::neu(&["anna"]);
            entdecker.wolke_anklemmen(Some(wolke.clone()));
            let zeiger = rossmod::User::new("anna", rossmod::Role::Standard)
                .ok()
                .map(|u| rossshell::Sitzung::neu(u, rossshell::Ziel::Desktop));
            let zeiger = match zeiger {
                Some(s) => s,
                None => {
                    uefi::println!(
                        "Cloud ({vid}): keine Sitzung zum Schauen — der Explorer bleibt unbewiesen."
                    );
                    steuer.abschalten();
                    return;
                }
            };
            match entdecker.zeige(&zeiger, "/Wolke") {
                Ok(a) => uefi::println!(
                    "Cloud ({vid}): /Wolke gemontert — {} Eintraege, der Explorer zeigt {} Kinder.",
                    wolke.eintraege.len(),
                    a.kinder.len()
                ),
                Err(_) => {
                    uefi::println!("Cloud ({vid}): der Explorer wies /Wolke ab — Beweis aus.");
                    steuer.abschalten();
                    return;
                }
            }
            // 3) Das Bild: Bytes durch den eigenen Stapel, dekodiert, geblitt.
            let Some(bild_name) = wolke
                .eintraege
                .iter()
                .find(|e| e.name.ends_with(".jpg"))
                .map(|e| e.name.clone())
            else {
                uefi::println!("Cloud ({vid}): die Liste nennt kein Bild (.jpg) — Beweis halb.");
                steuer.abschalten();
                return;
            };
            let pfad = format!("/{bild_name}");
            let stoff = match hole(&mut steuer, &mac, WOLKE_KUNDE + 1, &pfad) {
                Ok(a) => a.koerper,
                Err(g) => {
                    uefi::println!("Cloud ({vid}): das Bild kam nicht — {g}");
                    steuer.abschalten();
                    return;
                }
            };
            let bild = match dekodieren(&stoff) {
                Ok(b) => b,
                Err(f) => {
                    uefi::println!("Cloud ({vid}): der Decoder wies die Bytes ab — {f:?}.");
                    steuer.abschalten();
                    return;
                }
            };
            uefi::println!(
                "Cloud ({vid}): /{bild_name} — {} Bytes durch den eigenen Stapel, dekodiert zu {}x{} Pixeln.",
                stoff.len(),
                bild.breite,
                bild.hoehe
            );
            steuer.abschalten();
            // 4) Die Karte: Realitaetsprobe am Framebuffer.
            match super::media::leinwand(bs) {
                Some(mut gop) => cloud_karte(&mut gop, &bild, &bild_name, vid),
                None => {
                    uefi::println!("Cloud ({vid}): keine Leinwand — die Pixel bleiben unbewiesen.")
                }
            }
        }

        /// Andockung der Cloud (M6-4): Ross' erste aktive Verbindung —
        /// HTTP-Ordnermount vom Wirts-Server. Die Sperrliste spricht
        /// zuerst (§9): ein gesperrter Controller wird nicht gesucht.
        pub fn cloud_nachweis(bs: &BootServices, sperren: &rossrecovery::Sperren) {
            if sperren.ist_gesperrt("netz.e1000") {
                uefi::println!(
                    "Cloud: netz.e1000 steht auf der Sperrliste — die Wolke bleibt zu (§9)."
                );
                return;
            }
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!(
                        "Cloud: PciIo-Protokoll nicht auffindbar — die Wolke bleibt zu."
                    );
                    return;
                }
            };
            let ticker = kalibriere_ticker(bs);
            for &handle in handles.iter() {
                // M2-14-Lektion: nur GetProtocol — der Exclusive-Open
                // haengt auf manchen Firmware-Handles.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("netz", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("Cloud: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                if !protokoll.einschalten() {
                    continue;
                }
                let vid = protokoll
                    .hersteller()
                    .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                    .unwrap_or_else(|| "unbekannt".into());
                cloud_besuch(bs, &protokoll, ticker, &vid);
                return;
            }
            uefi::println!("Cloud: kein Ethernet-Controller — die Wolke bleibt zu.");
        }
    }

    // — Ross' eigene USB-Tastatur (M18-2) —

    /// Andockstelle von Ross' eigenem xHCI-Treiber (Crate `rossusb`).
    /// Dieselbe Architektur wie `mod netz`/`mod nvme`: Roh-Bindung über die
    /// Schleuse, Geraet-Naht, dann reine no_std-Logik — HCRST, Ringe,
    /// Port-Reset und die Boot-Protokoll-Kette liegen in `rossusb`, nicht
    /// hier. Die Schleuse entscheidet (docs/35): nur xHCI (Progif 30h) hat
    /// eine erwiesene Treiber-Hand; UHCI/OHCI/EHCI bleiben benannte Absage.
    ///
    /// Gebunden ist dieser Weg **maßgeblich** für die Eingabe: wer auf der
    /// USB-Tastatur tippt, bekommt Antwort aus Ross' eigenem Treiber — mit
    /// benannter Logzeile je Anschlag. ConIn (der i8042-Pfad der Firmware)
    /// bleibt ausschließlich Fallback: solange das Werk gebunden ist, wird
    /// ConIn nicht gelesen; endet der Pfad (Gerät weg, Endpunktfehler), wird
    /// das benannt und die Konsole fällt auf den Fallback zurück — der
    /// USB-Pfad versucht nichts nach. Eine Vermischung der Pfade gibt es in
    /// keine Richtung (§17).
    mod usbhid {
        use super::nvme::PciIo;
        use alloc::boxed::Box;
        use alloc::format;
        use rossusb::{Fehler, Geraet, Steuerwerk};
        use uefi::table::boot::{
            AllocateType, BootServices, MemoryType, OpenProtocolAttributes, OpenProtocolParams,
            SearchType,
        };
        use uefi::Handle;

        /// Ross' Anspruch auf den Controller anmelden, **bevor** er die
        /// Register anfasst: `DisconnectController` wirft OVMFs XhciDxe
        /// samt seiner Kinder (UsbBus, HID) vom Gerät.
        ///
        /// Warum das sein muss und nicht blof eine Schutzfrist: Ross
        /// verlasst Boot-Services nie ("Kein Exit"), also lebt der
        /// Firmware-Treiber die ganze Laufzeit weiter. Bei jedem Takt —
        /// und jeder Takt ist schon ein `println!` ber ConOut — schreibt
        /// XhciDxe sein *eigenes* ERDP in den Controller. QEMU prft bei
        /// JEDEM Ereignis die Ringgrenzen gegen diesen Zeiger: ein
        /// einziger solcher Stich wirft Ross' Zeiger aus dem Ring, und
        /// das nachste Anschlag-Ereignis wird still verworfen und setzt
        /// HCE (im Probelauf 6018 Stiche gegenber Ross' eigenem Ping —
        /// keinen Wettlauf, den Ross hier gewinnen kann). Abmeldung ist
        /// der vorgesehene Weg; Ross' Ping und Erholung (rossusb) bleiben
        /// als Netz unter dem Netz stehen, weil echtes Blech sich nicht
        /// an QEMUs Prfregel halten muss.
        ///
        /// Scheitert die Abmeldung, ist das eine benannte Warnung, kein
        /// Abbruch: Ross' Erholung trgt den Wettlauf dann allein, und
        /// der ConIn-Fallback bleibt sogar am Leben. Ross offnet PciIo
        /// nur mit GetProtocol — das PciIo-Protokoll liefert PciBusDxe am
        /// Eltern-Handle, es berlebt die Abmeldung.
        fn firmware_trennen(bs: &BootServices, handle: Handle) {
            match bs.disconnect_controller(handle, None, None) {
                Ok(()) => uefi::println!(
                    "USB: Firmware-Treiber von Ross' xHCI abgemeldet — kein Mitfahrer schreibt mehr in die Register."
                ),
                Err(f) => uefi::println!(
                    "USB: Firmware-Treiber nicht abgemeldet — {f:?} — Ross fhrt den Controller gegen seine Striche."
                ),
            }
        }

        /// Gabe zurck: scheitert Ross' Bindung, bekommt die Firmware ihren
        /// Treiber wieder (`ConnectController`, rekursiv). Ross will ihr
        /// nie den ConIn-Fallback wegnehmen — die Abmeldung gilt nur fr
        /// den Controller, den Ross auch wirklich fhrt.
        fn firmware_zuruck(bs: &BootServices, handle: Handle) {
            match bs.connect_controller(handle, None, None, true) {
                Ok(()) => uefi::println!(
                    "USB: Firmware-Treiber zurckangebunden — der ConIn-Weg ist wieder offen."
                ),
                Err(f) => uefi::println!("USB: Firmware-Treiber nicht zurckzubinden — {f:?}."),
            }
        }

        /// Das `rossusb`-Geraet auf echtem Blech: Register durch PciIo-BAR 0
        /// (xHCIs BAR0 ist 64 Bit — fuer `bar_basis` waere er tabu; das
        /// Protokoll rechnet die Basis selbst), RAM direkt (bis
        /// ExitBootServices 1:1 identisch gemappt), die Wanduhr aus dem TSC.
        pub struct UefiGeraet<'a> {
            pci: &'a PciIo,
            bs: &'a BootServices,
            /// TSC-Ticks je Millisekunde (Kalibrierung in usb_suche).
            ticker: u64,
        }

        impl Geraet for UefiGeraet<'_> {
            fn reg_lesen(&self, off: u32) -> u32 {
                self.pci.reg_lesen(u64::from(off))
            }

            fn reg_schreiben(&mut self, off: u32, wert: u32) {
                self.pci.reg_schreiben(u64::from(off), wert);
            }

            fn phys_lesen(&self, adr: u64) -> u64 {
                // volatile: was der Controller ein-DMA't, darf ein Poll-Loop
                // nicht in ein Register cachen — der Treiber liest dasselbe
                // Wort mehrfach, bis das Ereignis eintrifft.
                unsafe { (adr as *const u64).read_volatile() }
            }

            fn phys_schreiben(&mut self, adr: u64, wert: u64) {
                unsafe { (adr as *mut u64).write_volatile(wert) };
            }

            fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
                let adr = self
                    .bs
                    .allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, 1)
                    .map_err(|_| Fehler::KeineSeite)?;
                unsafe { core::ptr::write_bytes(adr as *mut u8, 0, 4096) };
                Ok(adr)
            }

            fn millis(&self) -> u64 {
                // Der TSC laeuft unter QEMU wie auf echtem Blech mit; die
                // Kalibrierung in usb_suche gibt die Waehrung.
                (unsafe { core::arch::x86_64::_rdtsc() }) / self.ticker.max(1)
            }
        }

        /// Das gebundene Tastaturwerk — dieselbe 'static-Kappe wie die
        /// NVMe-Scheibe und ROSS_TON (M14-2): Boot-Services und PciIo gelten
        /// bis ExitBootServices, und Ross verlaesst sie nie („Kein Exit").
        static mut WERK: Option<*mut Steuerwerk<'static, UefiGeraet<'static>>> = None;

        /// Der Controller, den Ross der Firmware abgenommen hat (Handle +
        /// Boot-Services): endet Ross' eigener Weg, gibt `taste` ihn ueber
        /// dieses Merkur zurueck, damit der ConIn-Fallback kein leeres
        /// Versprechen bleibt, sondern ein wiederangebundener Weg.
        static mut EIGENTUM: Option<(Handle, &'static BootServices)> = None;

        fn zugriff() -> Option<&'static mut Steuerwerk<'static, UefiGeraet<'static>>> {
            unsafe { WERK.map(|p| &mut *p) }
        }

        /// Ist Ross' eigene Tastatur gebunden? Nur dann ist der USB-Pfad
        /// maßgeblich und ConIn mundtot.
        #[must_use]
        pub fn bereit() -> bool {
            // Roh-Lese statt shared Referenz (static_mut_refs-Kappe).
            unsafe { core::ptr::addr_of!(WERK).read().is_some() }
        }

        /// Pollt einen Anschlag auf dem USB-Pfad — der Buchstabe der
        /// Druckflanke oder `None` (Loslassflanke, blinder Modifikator,
        /// nichts da). Jeder Druck wird benannt; `maskiert` (Kennwortfeld)
        /// nennt nur den Anschlag, nie die Taste — bewiesen ist der Pfad
        /// zeile fuer Zeile, das Kennwort bleibt privat. Endet der Pfad,
        /// endet er benannt und die Konsole faellt auf den ConIn-Fallback.
        pub fn taste(maskiert: bool) -> Option<char> {
            let werk = zugriff()?;
            // Eine Heilung im Poll ist sonst ein stilles `Ok(None)` — die
            // Konsole nennt sie als Ereignis (mit Anlaufzahl), damit der
            // verlorene Anschlag sichtbar ist und nicht verschwindet.
            let vorher = werk.wiederaufbauzaehler();
            let erg = werk.abfrage();
            if werk.wiederaufbauzaehler() != vorher {
                uefi::println!(
                    "USB-Tastatur: Erholung Nr. {} — ein Anschlag ging verloren, der Weg lebt.",
                    werk.wiederaufbauzaehler()
                );
            }
            match erg {
                Ok(Some(t)) => {
                    if !t.drueckt {
                        return None;
                    }
                    if maskiert {
                        uefi::println!("USB-Tastatur: Anschlag ueber Ross' xHCI (maskiert).");
                    } else {
                        match t.text() {
                            Some(c) => uefi::println!(
                                "USB-Tastatur: '{c}' ueber Ross' xHCI (Usage {:#04x}).",
                                t.benutzung
                            ),
                            None => uefi::println!(
                                "USB-Tastatur: '{}' ueber Ross' xHCI (kein Zeichen).",
                                t.name
                            ),
                        }
                    }
                    t.text()
                }
                Ok(None) => None,
                Err(f) => {
                    uefi::println!(
                        "USB-Tastatur: Ross' Pfad endet — {f:?} — Konsole faellt auf ConIn zurueck."
                    );
                    unsafe { WERK = None };
                    // Wort halten: die Firmware bekommt den Controller
                    // zurueck — ohne ihren Treiber wuerde niemand mehr die
                    // Tastatur pollern, der ConIn-Satz waere ein leeres
                    // Versprechen.
                    let eigentum = unsafe { EIGENTUM };
                    if let Some((handle, bs)) = eigentum {
                        unsafe { EIGENTUM = None };
                        firmware_zuruck(bs, handle);
                    }
                    None
                }
            }
        }

        /// Suche nach xHCI-Controllern; Fund wie Fehlschlag benannt. Die
        /// Sperrliste (§9) spricht zuerst, dann die Schleuse (docs/35):
        /// vorfaehrt nur, was das Inventar als `usb` bindet **und** was
        /// Ross' Treiber-Hand kann (xHCI, Progif 30h).
        pub fn usb_suche(bs: &BootServices, sperren: &rossrecovery::Sperren) {
            if sperren.ist_gesperrt("usb.xhci") {
                uefi::println!("USB: usb.xhci steht auf der Sperrliste — Treiber bleibt zu (§9).");
                return;
            }
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!("USB-Suche: PciIo-Protokoll nicht auffindbar.");
                    return;
                }
            };
            let ticker = super::netz::kalibriere_ticker(bs);
            let mut gebunden = false;
            for &handle in handles.iter() {
                // M2-14-Lektion: nur GetProtocol — der Exclusive-Open
                // haengt auf manchen Firmware-Handles.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("usb", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("USB-Suche: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                firmware_trennen(bs, handle);
                if !protokoll.einschalten() {
                    uefi::println!("USB: Busmaster nicht aktivierbar — uebersprungen.");
                    firmware_zuruck(bs, handle);
                    continue;
                }
                if besuche_usb(bs, &protokoll, ticker) {
                    gebunden = true;
                    // Ab jetzt haelt Ross das Wort — und das Eigentum: endet
                    // sein Pfad, loest `taste` dieses Merkur ein und gibt
                    // den Controller an die Firmware zurueck.
                    unsafe {
                        EIGENTUM = Some((
                            handle,
                            core::mem::transmute::<&BootServices, &'static BootServices>(bs),
                        ))
                    };
                    break;
                }
                // Ross fährt diesen Controller nicht — dann soll es die
                // Firmware wieder tun dürfen: der ConIn-Fallback ist ein
                // Versprechen, kein Rest.
                firmware_zuruck(bs, handle);
            }
            if !gebunden {
                uefi::println!(
                    "USB-Suche: keine Tastatur an Ross' xHCI — Eingabe bleibt auf dem ConIn-Fallback."
                );
            }
        }

        /// Ein Controllerbesuch: der Treiber laeuft die volle Boot-Protokoll-
        /// Kette gegen das echte Blech. Erfolg heisst: das Werk wird geleakt
        /// und ist ab jetzt maßgeblich; Misserfolg bleibt die benannte Absage.
        fn besuche_usb(bs: &BootServices, pci: &PciIo, ticker: u64) -> bool {
            let vid = pci
                .hersteller()
                .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                .unwrap_or_else(|| "unbekannt".into());
            let geraet: &'static mut UefiGeraet<'static> = unsafe {
                core::mem::transmute::<&mut UefiGeraet<'_>, &'static mut UefiGeraet<'static>>(
                    Box::leak(Box::new(UefiGeraet { pci, bs, ticker })),
                )
            };
            match Steuerwerk::anschalten(geraet) {
                Ok(werk) => {
                    let kennung = werk.kennung();
                    let werk: &'static mut Steuerwerk<'static, UefiGeraet<'static>> =
                        Box::leak(Box::new(werk));
                    unsafe { WERK = Some(werk as *mut _) };
                    uefi::println!(
                        "USB-Tastatur ({vid}): Ross' xHCI steht — HID-Boot-Protokoll an Schnittstelle {}, Paket {} Byte; Eingabe ist maßgeblich.",
                        kennung.schnittstelle, kennung.paketgroesse
                    );
                    true
                }
                Err(f) => {
                    uefi::println!(
                        "USB-Tastatur ({vid}): eigener Treiber gescheitert — {f:?} — ConIn-Fallback bleibt."
                    );
                    false
                }
            }
        }
    }

    /// Ross' eigener AHCI-Weg (M18-1): das Crate `rossahci` spricht den
    /// SATA-Controller selbst — Register, Kommando-Listen, PRDT, DMA, ohne
    /// die Firmware als Dolmetscher. Der Meilenstein-Beweis faedt beide
    /// Pfade an dieselbe Platte: UEFI-BlockIO (Firmware-Treiber) und Ross'
    /// AHCI lesen ein- und dieselbe Datei; nur derselbe SHA-256 laesst den
    /// Treiber durch (docs/36 M18-1). Die Firmware wird dafuer ab- und nach
    /// dem Beweis wieder angebunden — die dauerhafte Entthronung ist M18-3,
    /// nicht dieser Schritt. Fund, Fehlschlag und Abbruch werden benannt;
    /// der Boot kippt nie.
    mod ahci {
        use super::disks;
        use super::nvme::PciIo;
        use alloc::format;
        use alloc::string::String;
        use core::cell::RefCell;
        use rossahci::{Fehler, Geraet, Steuerwerk, SEKTOR_GROESSE};
        use rossblk::{gpt, BlockDevice, BlockError, Guid};
        use uefi::proto::media::block::BlockIO;
        use uefi::table::boot::{
            AllocateType, BootServices, MemoryType, OpenProtocolAttributes, OpenProtocolParams,
            SearchType,
        };
        use uefi::Handle;

        /// Die Beweisdatei: 1,8 MiB Binaerdaten von der Btrfs-Root. Sie ist
        /// grosser als jeder Einzelpuffer des Treibers (128 KiB), also zwingt
        /// ihr Lesen das Chunker ueber viele READ-DMA-Commands — und ein
        /// einzelner falscher Sektor aendert den SHA-256 sichtbar.
        const DATEI: &str = "/login.wav";

        /// Das `rossahci`-Geraet auf echtem Blech: Register durch PciIo-BAR 5
        /// (ICH9 legt den AHCI-Registerblock in BAR5, 4 KiB Memory), RAM
        /// direkt (bis ExitBootServices 1:1 identisch gemappt), die Wanduhr
        /// aus dem TSC — dieselbe Bauform wie `netz::UefiGeraet`.
        struct Blech<'a> {
            pci: &'a PciIo,
            bs: &'a BootServices,
            /// TSC-Ticks je Millisekunde (Kalibrierung durch `netz`).
            ticker: u64,
        }

        impl Geraet for Blech<'_> {
            fn reg_lesen(&mut self, off: u32) -> u32 {
                self.pci.bar_lesen(5, u64::from(off))
            }

            fn reg_schreiben(&mut self, off: u32, wert: u32) {
                self.pci.bar_schreiben(5, u64::from(off), wert);
            }

            fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
                let quelle = unsafe { core::slice::from_raw_parts(adr as *const u8, ziel.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
                let ziel = unsafe { core::slice::from_raw_parts_mut(adr as *mut u8, quelle.len()) };
                ziel.copy_from_slice(quelle);
            }

            fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
                self.bs
                    .allocate_pages(AllocateType::AnyPages, MemoryType::LOADER_DATA, 1)
                    .map(|adr| {
                        unsafe { core::ptr::write_bytes(adr as *mut u8, 0, 4096) };
                        adr
                    })
                    .map_err(|_| Fehler::KeineSeite)
            }

            fn millis(&mut self) -> u64 {
                (unsafe { core::arch::x86_64::_rdtsc() }) / self.ticker.max(1)
            }
        }

        /// Ross' Scheibe als `BlockDevice` — darueber laeuft der
        /// unveraenderte Stapel (GPT, Ross-Plan, Btrfs) gegen Ross' eigenen
        /// Treiber. Die `read_blocks`-Naht ist `&self`, der Treiber braucht
        /// `&mut` — dasselbe Innehalbaren-Zellen-Muster wie `NvmePlatte`;
        /// sequenzielle Nutzung, kein gleichzeitiger Alias.
        struct AhciPlatte<'a> {
            werk: RefCell<&'a mut Steuerwerk<'a, Blech<'a>>>,
            kapazitaet: u64,
        }

        impl BlockDevice for AhciPlatte<'_> {
            fn block_size(&self) -> usize {
                SEKTOR_GROESSE
            }

            fn block_count(&self) -> u64 {
                self.kapazitaet
            }

            fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
                if out.is_empty() || !out.len().is_multiple_of(SEKTOR_GROESSE) {
                    return Err(BlockError::BadLength);
                }
                if first_lba
                    .checked_add((out.len() / SEKTOR_GROESSE) as u64)
                    .ok_or(BlockError::OutOfRange)?
                    > self.kapazitaet
                {
                    return Err(BlockError::OutOfRange);
                }
                self.werk
                    .borrow_mut()
                    .lies(first_lba, out)
                    .map_err(|_| BlockError::Io)
            }
        }

        /// Ross' Anspruch auf den Controller: `DisconnectController` wirft
        /// OVMFs AhciDxe samt DiskIo/BlockIO vom Geraet, bevor die erste
        /// Registerberuehrung geschieht — dieselbe Lektion wie bei USB:
        /// ein Mitfahrer, der zurueckbleibt, schreibt in dieselben Ports.
        /// Scheitert die Abmeldung, bleibt Ross fern (Beweis hinfallen
        /// lassen ist billiger als ein Beweis gegen fremde Striche).
        fn firmware_trennen(bs: &BootServices, handle: Handle) -> bool {
            match bs.disconnect_controller(handle, None, None) {
                Ok(()) => {
                    uefi::println!(
                        "AHCI: Firmware-Treiber von Ross' AHCI abgemeldet — kein Mitfahrer schreibt mehr in die Register."
                    );
                    true
                }
                Err(f) => {
                    uefi::println!(
                        "AHCI: Firmware-Treiber nicht abgemeldet — {f:?} — Ross faehrt den Beweis nicht gegen ihre Striche."
                    );
                    false
                }
            }
        }

        /// Gabe zurueck: nach dem Beweis (oder jeder Absage) bekommt die
        /// Firmware ihren Treiber wieder — `ConnectController` rekursiv, die
        /// BlockIO-Wege des restlichen Boots (Journal, Klange) sollen leben.
        fn firmware_zuruck(bs: &BootServices, handle: Handle) {
            match bs.connect_controller(handle, None, None, true) {
                Ok(()) => uefi::println!(
                    "AHCI: Firmware-Treiber zurueckangebunden — der BlockIO-Weg ist wieder offen."
                ),
                Err(f) => uefi::println!("AHCI: Firmware-Treiber nicht zurueckzubinden — {f:?}."),
            }
        }

        /// SHA-256 als Hexfolge — das Protokoll vergleicht Zeichenfolgen,
        /// keine Bytes, damit das Log den Beweis selbst tragen kann.
        fn hex(hash: &[u8; 32]) -> String {
            hash.iter().fold(String::new(), |mut a, b| {
                a.push_str(&format!("{b:02x}"));
                a
            })
        }

        /// GPT-Platten-GUID als Hexfolge (roh, gemässrossblk-Speicherbild) —
        /// nur fuer die Logzeile; verglichen wird das Bytefeld selbst.
        fn guid_text(g: &Guid) -> String {
            g.0.iter().fold(String::new(), |mut a, b| {
                a.push_str(&format!("{b:02x}"));
                a
            })
        }

        /// Pfad 1: die Datei ueber den Firmware-BlockIO lesen und hashen,
        /// zusammen mit der GPT-Platten-GUID der Fundplatte. Die GUID ist
        /// der Anker, dass Pfad 2 auf derselben Scheibe liest — Kapazitaet
        /// oder Name taugen dafuer nicht (zwei Bilder gleichen Zuschnitts
        /// sind kapazitiv gleich, aber nie GUID-gleich; S-17 liesse aus
        /// dem Rest nichts folgern). Kein Fund: `None`.
        fn festigung_ueber_blockio(bs: &BootServices) -> Option<([u8; 32], Guid)> {
            let handles = bs
                .locate_handle_buffer(SearchType::from_proto::<BlockIO>())
                .ok()?;
            for &handle in handles.iter() {
                let Ok(io) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                    continue;
                };
                let Some(dev) = disks::UefiDisk::new(&io) else {
                    continue;
                };
                let Some(inhalt) = disks::datei_lesen_auf(&dev as &dyn BlockDevice, DATEI) else {
                    continue;
                };
                // Die Fundplatte ist nur beweiskraeftig, wenn sie eine
                // GUID fuehrt — ohne Anker bleibt die Vergleichsscheibe
                // unbestimmt, und ein ratselnder Beweis ist keiner.
                let Ok(tabelle) = gpt::parse(&dev as &dyn BlockDevice) else {
                    continue;
                };
                return Some((rosslib::sha::sha256(&inhalt), tabelle.disk_guid));
            }
            None
        }

        /// Der Beweislauf; jede Abbruchsstelle ist eine benannte Zeile.
        pub fn beweis(bs: &BootServices) {
            // 1. Der Firmware-Weg liest zuerst: ihr gehoert der Controller
            //    noch, keine Register ist angefasst. Ohne Datei kein Band —
            //    das ist ein benannter Grund, nicht heimliches Weglassen.
            let Some((hash_fremd, guid_ziel)) = festigung_ueber_blockio(bs) else {
                uefi::println!("AHCI-Beweis: keine Datei {DATEI} auf einem BlockIO-Laufwerk — Beweis entfaellt.");
                return;
            };
            // 2. Ross' Controller suchen — Bindung durchs Inventar; die
            //    Faehigkeits-Zeile 01h/06h/01h haelt den IDE-Kopf fern.
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!(
                        "AHCI-Beweis: PciIo-Protokoll nicht auffindbar — Beweis entfaellt."
                    );
                    return;
                }
            };
            let mut sah_controller = false;
            for &handle in handles.iter() {
                // M2-14-Lektion: nur GetProtocol — Exclusive-Others haengen.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("ahci", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("AHCI-Suche: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                sah_controller = true;
                let vid = protokoll
                    .hersteller()
                    .map(|(v, d)| format!("{v:04x}:{d:04x}"))
                    .unwrap_or_else(|| "unbekannt".into());
                // 3. Firmware abmelden, Busmaster wecken — ohne Busmaster
                //    nimmt der Controller keine DMA-Listen an.
                if !firmware_trennen(bs, handle) {
                    continue;
                }
                if !protokoll.einschalten() {
                    uefi::println!("AHCI: Busmaster nicht aktivierbar — uebersprungen.");
                    firmware_zuruck(bs, handle);
                    continue;
                }
                let ticker = super::netz::kalibriere_ticker(bs);
                let mut blech = Blech {
                    pci: &protokoll,
                    bs,
                    ticker,
                };
                match Steuerwerk::anschalten(&mut blech) {
                    Ok(mut werk) => {
                        let Some(scheibe) = werk.scheibe().cloned() else {
                            uefi::println!("AHCI ({vid}): Treiber steht, aber ohne Scheibe — naechste Steuerung.");
                            firmware_zuruck(bs, handle);
                            continue;
                        };
                        uefi::println!(
                            "AHCI-Controller ({vid}): Ross' AHCI steht — Port {}, Scheibe {:?}, {} Sektoren, Konformitaet {:x}.{:x}.",
                            scheibe.port,
                            scheibe.modell(),
                            scheibe.kapazitaet,
                            scheibe.fassung >> 16,
                            scheibe.fassung & 0xffff
                        );
                        let platte = AhciPlatte {
                            werk: RefCell::new(&mut werk),
                            kapazitaet: scheibe.kapazitaet,
                        };
                        // 4. Anker pruefen: nur die GUID erklaert diese
                        //    Scheibe zur Fundplatte. Eine andere Platte am
                        //    Bus ist kein Fehler, nur nicht das Beweisstuick.
                        let anker_gleich = match gpt::parse(&platte as &dyn BlockDevice) {
                            Ok(t) if t.disk_guid == guid_ziel => true,
                            Ok(t) => {
                                uefi::println!(
                                    "AHCI ({vid}): andere Platte (GUID {}) — weiter zur naechsten Steuerung.",
                                    guid_text(&t.disk_guid)
                                );
                                false
                            }
                            Err(f) => {
                                uefi::println!(
                                    "AHCI ({vid}): keine GPT-Platte — {f:?} — weiter zur naechsten Steuerung."
                                );
                                false
                            }
                        };
                        if !anker_gleich {
                            firmware_zuruck(bs, handle);
                            continue;
                        }
                        // 5. Pfad 2: derselbe Stapel, Ross' Backend.
                        match disks::datei_lesen_auf(&platte as &dyn BlockDevice, DATEI) {
                            Some(inhalt) => {
                                let hash_eigen = rosslib::sha::sha256(&inhalt);
                                drop(inhalt);
                                if hash_eigen == hash_fremd {
                                    uefi::println!(
                                        "AHCI-Beweis: {DATEI} ueber BlockIO und Ross' AHCI — derselbe SHA-256 {}.",
                                        hex(&hash_eigen)
                                    );
                                } else {
                                    uefi::println!(
                                        "AHCI-Beweis: SHA-256 verschieden — BlockIO {}, AHCI {} — der Treiber liefert falsche Bytes.",
                                        hex(&hash_fremd),
                                        hex(&hash_eigen)
                                    );
                                }
                            }
                            None => uefi::println!(
                                "AHCI-Beweis: {DATEI} ueber Ross' AHCI nicht gelesen — der Treiberpfad bleibt unbewiesen."
                            ),
                        }
                        // 6. Rueckgabe: die Firmware soll ihren Weg zurueckhaben.
                        firmware_zuruck(bs, handle);
                        return;
                    }
                    Err(f) => uefi::println!(
                        "AHCI-Controller ({vid}): eigener Treiber gescheitert — {f:?}."
                    ),
                }
                firmware_zuruck(bs, handle);
            }
            if sah_controller {
                uefi::println!(
                    "AHCI-Beweis: kein AHCI-Laufwerk traegt die Fundplatte (GUID {}) — Beweis entfaellt.",
                    guid_text(&guid_ziel)
                );
            } else {
                uefi::println!(
                    "AHCI-Beweis: kein SATA-Controller (Klasse 01h/06h/Progif 01h) gefunden — Beweis entfaellt."
                );
            }
        }
    }

    // — Ross zweiter Ausgang (M5-1b) —

    /// Andockung des Bochs-VBE-Bildwerks. Die Geraetekunde liegt in
    /// `rossgpu` (host-geprueft gegen einen QEMU-treuen Spiegel); dieses
    /// Modul ist die Andockstelle: PciIo-Handle der Klasse „Bildwerk ohne
    /// VGA-Bios" (QEMU `secondary-vga`, 1234:1111) suchen, BAR2 (Register-
    /// felder und EDID im MMIO) und BAR0 (Linearspeicher) erschliessen,
    /// den Modus durch `rossgpu` verhandeln und zuruecklesen lassen, dann
    /// Farbstreifen ins Linearspeicher-Fenster legen: Puffer 0 die
    /// Streifenfolge, Puffer 1 dieselbe Folge um vier Plaetze gedreht —
    /// und angefahren. Der Screendump des zweiten Kopfes ist damit am
    /// Pixel von Puffer 0 unterscheidbar: der Wechsel ist bewiesen, nicht
    /// nur geschrieben. Der erste Ausgang bleibt unberuehrt — GOP und
    /// Desktop zeichnen weiter, wohin sie immer gezeichnet haben, und
    /// dieses Bild erreicht den Primarkopf nicht. Fund wie Fehlschlag
    /// werden benannt; der Boot kippt nicht.
    mod bild {
        use super::nvme::PciIo;
        use alloc::vec::Vec;
        use rossgpu::{
            edid, kennung, puffer_anfahren, rahmen_setzen, Naht, Rahmen, ID_MARKE, NAHT_BOCHS,
            NAHT_EDID, NAHT_QEXT, PCI_ANBIETER, PCI_BILDWERK, QEXT_KLEIN,
        };
        use uefi::table::boot::{
            BootServices, OpenProtocolAttributes, OpenProtocolParams, SearchType,
        };

        /// QEXT-Feld fuer die Byteordnung: dword bei BAR2 + 0x604
        /// (QEMU `vga-pci.c`: QEXT-Fenster bei 0x600, Groesse bei +0,
        /// Byteordnung bei +4).
        const QEXT_BYTEORDNUNG: u64 = NAHT_QEXT as u64 + 4;

        /// Acht Farbstreifen in Linearspeicher-Schreibung (dword
        /// 0x00RRGGBB — little-endian abgelegt, das ergibt die Bytes
        /// B/G/R/0, dieselbe Folge, die Ross' GOP-Flaechen traegt).
        const STREIFEN: [u32; 8] = [
            0x00FF_FFFF, // weiss
            0x00FF_FF00, // gelb
            0x0000_FFFF, // cyan
            0x0000_FF00, // gruen
            0x00FF_00FF, // magenta
            0x00FF_0000, // rot
            0x0000_00FF, // blau
            0x0000_0000, // schwarz
        ];

        /// Speicher-BAR des Bildwerks mit den Feldern (QEMU `vga-pci.c`:
        /// EDID bei +0x000, Bochs bei +0x500, QEXT bei +0x600).
        const BAR_FELDER: u8 = 2;

        /// Die Dispi-Naht auf UEFI: 16-Bit-Felder bei BAR2 + 0x500 +
        /// 2*Feld. Das PciIo-Protokoll rechnet die BAR-Basis selbst —
        /// Ross fuehrt nur den Offset innerhalb des BARs.
        struct Dispi<'a> {
            pci: &'a PciIo,
        }

        impl Naht for Dispi<'_> {
            fn schreib(&mut self, feld: u16, wert: u16) {
                self.pci
                    .bar_schreiben16(BAR_FELDER, NAHT_BOCHS as u64 + 2 * feld as u64, wert);
            }
            fn lies(&mut self, feld: u16) -> u16 {
                self.pci
                    .bar_lesen16(BAR_FELDER, NAHT_BOCHS as u64 + 2 * feld as u64)
            }
        }

        /// Streifenfarbe an Punkt `x`: Puffer 0 die Grundfolge, Puffer 1
        /// um vier Plaetze gedreht — beide Beweisbilder sind an jedem
        /// Streifen unterscheidbar. Dem Desktop (M5-3) dient dieselbe
        /// Tafel als Tapete seines Zweitkopf-Fensters.
        pub(super) fn streifen_farbe(puffer: u32, x: u32, breite: u32) -> u32 {
            let i = (x * 8 / breite.max(1)) % 8;
            STREIFEN[if puffer == 1 { (i + 4) % 8 } else { i } as usize]
        }

        /// Einen Rahmen ins Linearspeicher-Fenster legen. Jede Adresse
        /// laeuft durch `Rahmen::zelle_adr` — grenzgeprueft, ohne Umlauf;
        /// ein Rahmen jenseits der verhandelten Zahl wird nicht gemalt.
        /// Volatile, weil der Bildspeicher dem Geraet gehoert.
        unsafe fn rahmen_malen(lfb: *mut u8, rahmen: &Rahmen, puffer: u32) {
            for y in 0..rahmen.hoehe as u32 {
                for x in 0..rahmen.breite as u32 {
                    let Some(ort) = rahmen.zelle_adr(puffer, x, y) else {
                        continue;
                    };
                    let farbe = streifen_farbe(puffer, x, rahmen.breite as u32);
                    core::ptr::write_volatile(lfb.add(ort).cast::<u32>(), farbe);
                }
            }
        }

        /// EDID-Grundblock lesen: Byte-Fenster bei BAR2 + 0x000 — die
        /// QEMU-Naht (`edid-region.c`) liest direkt, ohne Index-Schema.
        fn edid_lesen(pci: &PciIo) -> Option<edid::Edid> {
            let mut block = Vec::with_capacity(edid::BLOCK_LEN);
            for i in 0..edid::BLOCK_LEN as u64 {
                block.push(pci.bar_lesen8(BAR_FELDER, NAHT_EDID as u64 + i));
            }
            edid::lesen(&block).ok()
        }

        /// Der geschaltete Zweitkopf als Uebergabe an den Compositor
        /// (M5-3): der verhandelte Rahmen, die Linearspeicher-Basis
        /// und welcher Puffer gerade gezeigt wird.
        #[derive(Debug, Clone, Copy)]
        pub struct Zweitkopf {
            pub rahmen: Rahmen,
            /// Linearspeicher-Basis — dieselbe Waehrung wie `bar_basis`.
            pub lfb_basis: u64,
            pub puffer_gezeigt: u32,
        }

        /// Maß verhandeln, Streifen malen, Status melden. Jede Absage
        /// bleibt ein benannter Wort — der naechste Kandidat kann noch
        /// gelingen.
        fn ausgang_schalten(pci: &PciIo) -> Option<Zweitkopf> {
            // BAR-Erschliessung: BAR2 traegt die Felder (EDID, Bochs,
            // QEXT) — die `bar_*`-Zugriffe des Protokolls laufen dort
            // BAR-weise, das PciIo rechnet Basis und Grenze selbst.
            // BAR0 traegt den Linearspeicher; seine Basis holt Ross aus
            // dem Konfigurationswort (bis ExitBootServices 1:1 gueltig).
            let Some(lfb_basis) = pci.bar_basis(0) else {
                uefi::println!(
                    "Bild: BAR0 nicht zugewiesen (Wort {:#010x}) — Ausgang zu.",
                    pci.bar_wort(0).unwrap_or(0xFFFF_FFFF)
                );
                return None;
            };
            let mut gerat = Dispi { pci };
            // Erst die Identitaet: das Geraet muss die Version marke
            // zurueckmelden — Ross malt nicht auf einem Fremdkoerper.
            let marke = gerat.lies(kennung::ID);
            if marke != ID_MARKE {
                uefi::println!("Bild: fremdes Id-Feld {marke:#06x} — Ausgang zu.");
                return None;
            }
            // Byteordnung: Ross schreibt B/G/R/0 — der Linearspeicher
            // muss little endian lesen. Steht sie anders, einmal setzen;
            // hilft das nicht, bleibt der Ausgang zu (Fehler::FremdeSchrift).
            if pci.bar_lesen(BAR_FELDER, QEXT_BYTEORDNUNG) != QEXT_KLEIN {
                pci.bar_schreiben(BAR_FELDER, QEXT_BYTEORDNUNG, QEXT_KLEIN);
                if pci.bar_lesen(BAR_FELDER, QEXT_BYTEORDNUNG) != QEXT_KLEIN {
                    uefi::println!("Bild: fremde Schreibung im Linearspeicher — Ausgang zu.");
                    return None;
                }
            }
            // Bildwerfer: die Geraetemeldung (Feld 0xa, 64-KiB-Einheiten)
            // — gemalt wird nie weiter, als das Geraet selbst verbuergt.
            let gemeldet = usize::from(gerat.lies(kennung::GROESSE_64K)) * 64 * 1024;
            if gemeldet == 0 {
                uefi::println!("Bild: Geraet meldet keinen Bildspeicher — Ausgang zu.");
                return None;
            }
            let werfer = gemeldet;
            // EDID: das native Maß des Geraets, wenn es lesbar ist.
            let vorzug = edid_lesen(pci);
            let (vb, vh) = match &vorzug {
                Some(e) => (e.breite, e.hoehe),
                None => (0, 0),
            };
            match &vorzug {
                Some(e) => uefi::println!(
                    "Bild: EDID gelesen — {} {}x{}.",
                    core::str::from_utf8(&e.hersteller).unwrap_or("???"),
                    e.breite,
                    e.hoehe
                ),
                None => uefi::println!("Bild: EDID unlesbar — Rueckfall auf 1024x768."),
            }
            // Verhandlung: natives Maß doppelt, einfach, dann der
            // Rueckfall — die erste Setzung, die das Geraet wirklich
            // zurueckgibt, gewinnt (`rossgpu` liest jede Zahl nach).
            let kandidaten = [
                (vb, vh, 2u32),
                (vb, vh, 1),
                (1024u16, 768u16, 2),
                (1024, 768, 1),
            ];
            let letzter = kandidaten.iter().find_map(|&(b, h, p)| {
                if b == 0 {
                    return None;
                }
                rahmen_setzen(b, h, p, werfer, &mut gerat).ok()
            });
            let Some(rahmen) = letzter else {
                uefi::println!("Bild: keine Setzung bestaetigt — Ausgang zu.");
                return None;
            };
            let angezeigt = unsafe {
                let lfb = lfb_basis as *mut u8;
                rahmen_malen(lfb, &rahmen, 0);
                if rahmen.anzahl == 2 {
                    rahmen_malen(lfb, &rahmen, 1);
                    if puffer_anfahren(&rahmen, 1, werfer, &mut gerat).is_ok() {
                        uefi::println!(
                            "Bild: zweiter Ausgang {}x{} — Doppel-Puffer, Puffer 1 gezeigt.",
                            rahmen.breite,
                            rahmen.hoehe
                        );
                        1u32
                    } else {
                        uefi::println!(
                            "Bild: zweiter Ausgang {}x{} — Wechsel abgelehnt, Puffer 0 bleibt.",
                            rahmen.breite,
                            rahmen.hoehe
                        );
                        0u32
                    }
                } else {
                    uefi::println!(
                        "Bild: zweiter Ausgang {}x{} — einfacher Puffer.",
                        rahmen.breite,
                        rahmen.hoehe
                    );
                    0u32
                }
            };
            Some(Zweitkopf {
                rahmen,
                lfb_basis,
                puffer_gezeigt: angezeigt,
            })
        }

        /// PCI-Suche nach Ross' Bildwerk und Schaltung des zweiten
        /// Kopfes. Die Sperrliste (§9) gilt auch hier. Rueckgabe: der
        /// erstgeweckte Zweitkopf fuer den Compositor (M5-3) — oder
        /// `None`, wenn Ross einkopfig faehrt.
        pub fn bild_suche(bs: &BootServices, sperren: &rossrecovery::Sperren) -> Option<Zweitkopf> {
            if sperren.ist_gesperrt("bild.bochs") {
                uefi::println!(
                    "Bild: bild.bochs steht auf der Sperrliste — Treiber bleibt zu (§9)."
                );
                return None;
            }
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<PciIo>()) {
                Ok(h) => h,
                Err(_) => {
                    uefi::println!("Bild-Suche: PciIo-Protokoll nicht auffindbar.");
                    return None;
                }
            };
            let mut funde = 0usize;
            let mut geweckt = None;
            for &handle in handles.iter() {
                // M2-14-Lektion: nur GetProtocol.
                let Ok(protokoll) = (unsafe {
                    bs.open_protocol::<PciIo>(
                        OpenProtocolParams {
                            handle,
                            agent: bs.image_handle(),
                            controller: None,
                        },
                        OpenProtocolAttributes::GetProtocol,
                    )
                }) else {
                    continue;
                };
                match super::inventar::schleusse("bildwerk", &protokoll) {
                    super::inventar::Durchlass::Los => {}
                    super::inventar::Durchlass::Absage(grund) => {
                        uefi::println!("Bild: {grund}");
                        continue;
                    }
                    super::inventar::Durchlass::Still => continue,
                }
                funde += 1;
                if !protokoll.einschalten() {
                    uefi::println!("Bild: Decode des Bildwerks nicht einschalbar — Ausgang zu.");
                    continue;
                }
                if let Some(z) = ausgang_schalten(&protokoll) {
                    geweckt.get_or_insert(z);
                }
            }
            if funde == 0 {
                uefi::println!(
                    "Bild: kein Bildwerk {:04x}:{:04x} (Klasse 0380) — Ross faehrt einkopfig.",
                    PCI_ANBIETER,
                    PCI_BILDWERK
                );
            }
            geweckt
        }
    }

    // — Ross Anmeldung (M3-7c) —

    /// Die Anschlagtafel: Anmeldung gegen das Kontentop der State-Partition.
    ///
    /// Dieselbe Maschine (`rossinstall::anmeldung`) bedient die Konsole (Text,
    /// Echo) und den Desktop (Karte uber GOP) — beide Ziele verhalten sich
    /// identisch (§18), die Entscheidung fllt der host-geprufte Automat, hier
    /// wohnen nur Andock und Beweis.
    ///
    /// Nach gelungener Anmeldung spielt der Player `login.wav` von der
    /// Btrfs-Root (derselbe DMA-Weg wie der Beweiston aus M3-5) und die
    /// Schlusskarte ist der letzte Blt des Bootes — der Pixelbeweis von M3-7d
    /// sitzt genau auf ihr.
    mod anmeldung {
        use super::{vec, BltOp, BltPixel, BltRegion, GraphicsOutput};
        use alloc::format;
        use alloc::string::{String, ToString};
        use alloc::vec::Vec;
        use rossblk::{gpt, plan, BlockDevice};
        use rossdisplay::{Flaeche, DUNKEL, FOKUS, KOERPER, RAND, TEXT};
        use rossinstall::anmeldung::{Anmeldung, Ereignis, Feld, Grund};
        use rossinstall::nutzer::{Kontentop, KONTO_LBA_ABSTAND};
        use rossmod::identity::Role;
        use uefi::prelude::*;
        use uefi::proto::console::text::Key;
        use uefi::proto::media::block::BlockIO;
        use uefi::table::boot::{BootServices, SearchType};
        use uefi::table::SystemTable;

        /// Zeit fuer die ganze Eingabe: 60 s — das Boot-Skript tippt Name und
        /// Kennwort per QMP. Kommt nichts, vertagt Ross die Anmeldung und sagt
        /// es ehrlich (kein Anmeldeautomat, der etwas raeet).
        const BUDGET_MS: u64 = 60_000;
        /// Poll-Abstand: stall in Mikrosekunden (10 ms = 10_000).
        const POLL: usize = 10_000;
        /// Poll-Fortschritt in ms — der Zaehler, der BUDGET_MS errechnet.
        const SCHRITT_MS: u64 = 10;
        /// Login-Karte in Pixeln. Bei 1024x768 sitzt ihr linker oberer
        /// Eckpixel bei (332, 336) — der Pixelbeweis greift genau dort zu,
        /// weil die Karte hier steht und nicht irgendwo.
        const KARTE_B: usize = 360;
        const KARTE_H: usize = 96;

        /// Das Kontentop der ersten Ross-Platte mit State-Partition. Ein
        /// unlesbares Top ist kein Grund zum Weiterbochen: benannt und weg.
        pub(super) fn kontentop_finden(bs: &BootServices) -> Option<Kontentop> {
            let handles = bs
                .locate_handle_buffer(SearchType::from_proto::<BlockIO>())
                .ok()?;
            for &handle in handles.iter() {
                let Ok(io) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                    continue;
                };
                let Some(dev) = super::disks::UefiDisk::new(&io) else {
                    continue;
                };
                let dev = &dev as &dyn BlockDevice;
                let Ok(tabelle) = gpt::parse(dev) else {
                    continue;
                };
                let Ok(layout) = plan::resolve(&tabelle) else {
                    continue;
                };
                let Some(state) = layout.state else {
                    continue;
                };
                // Geprüft addiert: eine korrupte Tabelle mit first_lba nahe
                // u64::MAX darf nicht still umlaufen (Debug-Panik, Release
                // läse eine Scheibe jenseits aller LBAs).
                let Some(konto_lba) = state.first_lba.checked_add(KONTO_LBA_ABSTAND) else {
                    uefi::println!("Login: State-Anfang unplausibel — Konto-LBA überlaufend.");
                    continue;
                };
                match Kontentop::lies(dev, konto_lba) {
                    Ok(Some(top)) => return Some(top),
                    Ok(None) => {}
                    Err(f) => uefi::println!("Login: Kontentop-Block unlesbar — {f:?}."),
                }
            }
            None
        }

        fn rolle_text(rolle: Role) -> &'static str {
            match rolle {
                Role::Admin => "Admin",
                Role::Standard => "Standard",
            }
        }

        /// Warum eine Eingabe ablehnte — die Karte malt den Text, die
        /// Maschine entscheidet ihn (derselbe Text an Konsole und Karte).
        fn grund_text(g: Grund, versuche: u8) -> String {
            match g {
                Grund::KeinNutzer => "Erst den Nutzer eintippen".to_string(),
                Grund::NameUngueltig => "Name ungueltig".to_string(),
                Grund::KennwortFalsch => format!("Kennwort falsch (Versuch {versuche}/5)"),
                Grund::Gesperrt => "Zu viele Versuche — bis Neustart gesperrt".to_string(),
            }
        }

        // ------------------------------------------------------------ Karte

        /// Flaeche -> BltPuffer: Ross' RGBA in das BGRX der Firmware.
        fn puffer(flaeche: &Flaeche) -> Vec<BltPixel> {
            let (w, h) = (flaeche.breite() as usize, flaeche.höhe() as usize);
            let mut buf = vec![BltPixel::new(0, 0, 0); w * h];
            for y in 0..h {
                for x in 0..w {
                    if let Some([r, g, b, _]) = flaeche.pixel(x as u32, y as u32) {
                        buf[y * w + x] = BltPixel::new(r, g, b);
                    }
                }
            }
            buf
        }

        fn blite(gop: &mut GraphicsOutput, f: &Flaeche) {
            let (w, h) = (f.breite() as usize, f.höhe() as usize);
            let buf = puffer(f);
            let _ = gop.blt(BltOp::BufferToVideo {
                buffer: &buf,
                src: BltRegion::Full,
                dest: (0, 0),
                dims: (w, h),
            });
        }

        /// Die Kartenlage auf diesem Bildschirm: None ohne GOP, auf einer
        /// unvertretbar grossen Zahl (theoretisch) oder auf einer Aufloesung,
        /// die die Karte nicht ganz faesst.
        fn lage(gop: &GraphicsOutput) -> Option<(u32, u32)> {
            let (w, h) = gop.current_mode_info().resolution();
            let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
            (w as usize >= KARTE_B && h as usize >= KARTE_H).then_some((w, h))
        }

        /// Der Rahmen: die Flaeche kennt `rand` selbst — hier nur der
        /// Aufruf mit Ross' Randfarbe.
        fn karte(f: &mut Flaeche) -> (u32, u32) {
            let (w, h) = (f.breite(), f.höhe());
            f.rechteck(0, 0, w, h, DUNKEL);
            let kx = (w as usize - KARTE_B) as u32 / 2;
            let ky = (h as usize - KARTE_H) as u32 / 2;
            f.rechteck(kx, ky, KARTE_B as u32, KARTE_H as u32, KOERPER);
            f.rand(kx, ky, KARTE_B as u32, KARTE_H as u32, RAND);
            f.text(kx + 8, ky + 6, "Ross Login", FOKUS);
            (kx, ky)
        }

        /// Die Karte WAHREND der Eingabe: beide Felder, Caret als gefuellter
        /// Block, Punktezahl statt Kennwort, Statuszeile.
        fn male_eingabe(f: &mut Flaeche, maschine: &Anmeldung, status: &str) {
            let (kx, ky) = karte(f);
            let nutzer = format!("Nutzer: {}", maschine.nutzer_eingabe());
            let kennwort = format!("Kennwort: {}", "*".repeat(maschine.kennwort_anzahl()));
            f.text(kx + 8, ky + 24, &nutzer, TEXT);
            f.text(kx + 8, ky + 40, &kennwort, TEXT);
            if maschine.feld() == Feld::Nutzer {
                f.rechteck(kx + 8 + Flaeche::text_breite(&nutzer), ky + 24, 5, 7, FOKUS);
            } else {
                f.rechteck(
                    kx + 8 + Flaeche::text_breite(&kennwort),
                    ky + 40,
                    5,
                    7,
                    FOKUS,
                );
            }
            f.text(kx + 8, ky + KARTE_H as u32 - 14, status, RAND);
        }

        /// Die Schlusskarte: angemeldeter Nutzer, Rolle, Klangbeweis. Sie ist
        /// das Schlussbild des Bootes — deshalb wird sie zuletzt gemalt.
        fn male_schluss(f: &mut Flaeche, name: &str, rolle: Role, geklungen: bool) {
            let (kx, ky) = karte(f);
            f.text(
                kx + 8,
                ky + 24,
                &format!("Angemeldet: {name} ({})", rolle_text(rolle)),
                TEXT,
            );
            f.text(
                kx + 8,
                ky + 40,
                if geklungen {
                    "login.wav gespielt"
                } else {
                    "Gruessungsklang entfallen"
                },
                TEXT,
            );
            f.text(kx + 8, ky + KARTE_H as u32 - 14, "Ross steht bereit", RAND);
        }

        // ---------------------------------------------------------- Nachweis

        /// Der Nachweis: Kontentop finden, dieselbe Maschine an Konsole oder
        /// Karte fuettern, beim Erfolg `login.wav` spielen und schliessen.
        pub fn anmelde_nachweis(st: &mut SystemTable<Boot>) {
            let Some(top) = kontentop_finden(st.boot_services()) else {
                uefi::println!(
                    "Login: kein Kontentop auf einer Ross-Platte — Anmeldung vertagt (Erstinstallation steht aus)."
                );
                return;
            };
            uefi::println!(
                "Login: Kontentop gelesen — {} Konto(se), Anschlagtafel offen.",
                top.anzahl()
            );
            let mut maschine = Anmeldung::neu(&top);
            // Kein Leinwand-Handle wird ueber die Schleife gehalten: die
            // Taste braucht `&mut st`, die Karte die Boot-Services — also
            // wird die GOP fuer jeden Rahmen neu geholt und abgegeben.
            let aufloesung = super::media::leinwand(st.boot_services()).and_then(|g| lage(&g));
            let mut status = String::from("Warten auf Eingabe");
            if aufloesung.is_some() {
                zeige_eingabe(st, aufloesung, &maschine, &status);
            } else {
                uefi::println!("Login (Konsole): Nutzer eintippen, Enter, Kennwort, Enter.");
            }
            let mut ergebnis: Option<(String, Role)> = None;
            let mut verstrichen: u64 = 0;
            while verstrichen < BUDGET_MS {
                // Ross' eigene USB-Tastatur (M18-2): gebunden ist sie
                // maßgeblich — sie wird zuerst gefragt und nennt jeden
                // Anschlag; im Kennwortfeld nennt sie nur den Anschlag,
                // nie das Zeichen. ConIn liefert, solange keine
                // USB-Tastatur gebunden ist — keine Vermischung, der
                // Fallback bleibt. Die Taste kommt als Wert, danach ist
                // die Leihgabe an `st` zurueck und die Karte darf sie haben.
                let c = match super::usbhid::taste(maschine.feld() == Feld::Kennwort) {
                    Some(c) => Some(c),
                    None if super::usbhid::bereit() => None,
                    None => match st.stdin().read_key() {
                        Ok(Some(ev)) => druckbares_zeichen(ev),
                        _ => None,
                    },
                };
                if let Some(c) = c {
                    if aufloesung.is_none() {
                        echo_konsole(&maschine, c);
                    }
                    // Ein neuer Status wird nur gemeldet, wenn eine Antwort
                    // ihn geaendert hat — reines Tippen bleibt still.
                    let antwort = match maschine.gabe(c) {
                        Ereignis::Angekommen(name, rolle) => {
                            ergebnis = Some((name, rolle));
                            true
                        }
                        Ereignis::Abgewiesen(g) => {
                            status = grund_text(g, maschine.versuche());
                            true
                        }
                        Ereignis::Weiter => {
                            status = "Kennwort bitte".to_string();
                            true
                        }
                        Ereignis::Abbruch => {
                            status = "Feld geleert".to_string();
                            true
                        }
                        Ereignis::Nichts => false,
                    };
                    // Die Karte malt jeden Anschlag neu (Caret und Punkte
                    // folgen dem Zeichen); die Konsole nennt nur die Antwort.
                    if aufloesung.is_some() {
                        zeige_eingabe(st, aufloesung, &maschine, &status);
                    } else if antwort {
                        uefi::println!("Login: {status}");
                    }
                }
                if maschine.ist_gesperrt() || ergebnis.is_some() {
                    break;
                }
                verstrichen += SCHRITT_MS;
                st.boot_services().stall(POLL);
            }
            let Some((name, rolle)) = ergebnis else {
                // Der Grund wird VOR der Sperre notiert: verriegeln() setzt
                // dieselbe Flagge, die den Fall "zu viele Versuche" meldet —
                // sonst erklaert die Verfalls-Meldung sich selbst zur Sperre.
                let grund = if maschine.ist_gesperrt() {
                    "gesperrt nach zu vielen Versuchen"
                } else {
                    "Budget abgelaufen"
                };
                maschine.verriegeln();
                uefi::println!("Login: keine Anmeldung — {grund}; Boot bleibt arbeitsfaehig.");
                return;
            };
            uefi::println!("Login: {} ({}) angemeldet.", name, rolle_text(rolle));
            // Meldungen ZUERST, Karten ZULETZT: jedes spaetere println
            // malte Firmware-Text ueber die gemalten Pixel.
            let geklungen = super::media::login_klang(st.boot_services());
            if !geklungen {
                uefi::println!("Login: Gruessungsklang blieb stumm — die Karte nennt es ehrlich.");
            }
            if aufloesung.is_some() {
                if zeige_schluss(st, aufloesung, &name, rolle, geklungen) {
                    uefi::println!("Login: Schlusskarte steht — letztes Bild dieses Bootes.");
                } else {
                    uefi::println!("Login: Schlusskarte nicht gemalt — keine Leinwand mehr da.");
                }
            } else {
                uefi::println!(
                    "Login (Konsole): {} ({}) — Ross steht bereit.",
                    name,
                    rolle_text(rolle)
                );
            }
        }

        /// Ein Rahmen der Eingabekarte: frische Leinwand, Flaeche in der
        /// Aufloesung von `lage`, Blt. Ohne Leinwand bleibt es beim Text.
        fn zeige_eingabe(
            st: &mut SystemTable<Boot>,
            lage: Option<(u32, u32)>,
            maschine: &Anmeldung,
            status: &str,
        ) {
            let Some((w, h)) = lage else { return };
            let Some(mut gop) = super::media::leinwand(st.boot_services()) else {
                return;
            };
            let mut f = Flaeche::neu(w, h, DUNKEL);
            male_eingabe(&mut f, maschine, status);
            blite(&mut gop, &f);
        }

        /// Die Schlusskarte — der letzte Blt des Bootes. Rueckgabe: hat sie
        /// wirklich auf dem Bildschirm gestanden (Beweis dafuer liefert M3-7d).
        fn zeige_schluss(
            st: &mut SystemTable<Boot>,
            lage: Option<(u32, u32)>,
            name: &str,
            rolle: Role,
            geklungen: bool,
        ) -> bool {
            let Some((w, h)) = lage else { return false };
            let Some(mut gop) = super::media::leinwand(st.boot_services()) else {
                return false;
            };
            let mut f = Flaeche::neu(w, h, DUNKEL);
            male_schluss(&mut f, name, rolle, geklungen);
            // Meldung VOR dem Blt — jedes spaetere println malt
            // Firmware-Text ueber das Schlussbild. Die Lage kommt in die
            // Zeile, damit der Screenshot-Beweis (M3-7d) sie abliest,
            // statt sie zu raten; die Flaeche deckt den Text danach zu.
            let kx = (w - KARTE_B as u32) / 2;
            let ky = (h - KARTE_H as u32) / 2;
            uefi::println!("Login: Schlusskarte gemalt — {KARTE_B}x{KARTE_H} bei ({kx},{ky}).");
            blite(&mut gop, &f);
            true
        }

        /// Die Firmware meldet druckbare Tasten als `Printable(Char16)`,
        /// Sonderasten (Pfeile, Funktion) als `Special` ohne Zeichen — die
        /// Maschine nimmt Zeichen, also wird hier auf char abgebildet.
        pub(super) fn druckbares_zeichen(ev: Key) -> Option<char> {
            match ev {
                Key::Printable(c) => char::from_u32(u16::from(c) as u32),
                Key::Special(_) => None,
            }
        }

        /// Was eine Taste an der Konsole zurueckgibt: der Name sichtbar, das
        /// Kennwort nur als Punkt — die Maschine selbst gibt nie ein Passwort
        /// aus, hier wird hoechstens getipptes Echo gezeigt.
        fn echo_konsole(maschine: &Anmeldung, c: char) {
            match c {
                '\n' | '\r' => uefi::println!("Login: sende {}", maschine.feld_name()),
                '\u{8}' | '\u{7f}' => {
                    uefi::println!("Login: rueckgaenig im {}", maschine.feld_name())
                }
                '\u{1b}' => uefi::println!("Login: Feld geleert"),
                x if (x as u32) < ' ' as u32 => {}
                x => {
                    if maschine.feld() == Feld::Kennwort {
                        uefi::print!("*");
                    } else {
                        uefi::print!("{x}");
                    }
                }
            }
        }
    }

    // — Paketverwaltung (M3-9b) —

    /// Die Paketverwaltung dockt an: rohe `.rpp`-Bytes von der Scheibe
    /// (Depot-Partition §8, Ablage `/Pakete` auf der Btrfs-Root) werden
    /// durch `rosspaket` zu geprueften Angeboten; die §10-Uebung laeuft
    /// durch dieselbe Huelle wie der Desktop, die Konsole nennt
    /// dasselbe Wort (§18). Die Konsent-Karte (§17) braucht eine echte
    /// Taste — ohne Antwort bleibt das Programm zu. Dieselbe Architektur
    /// wie bei Desktop und Anmeldung: die Logik wohnt in den
    /// host-geprueften Crates, hier wohnen Andock und Beweis.
    mod pakete {
        use super::{vec, BltOp, BltPixel, BltRegion, GraphicsOutput};
        use alloc::format;
        use alloc::string::{String, ToString};
        use alloc::vec::Vec;
        use rossblk::{gpt, plan, BlockDevice};
        use rossbtrfs::{Art, Btrfs, Direintrag};
        use rossdisplay::{Farbe, Flaeche, DUNKEL, FOKUS, KOERPER, RAND, TEXT};
        use rossmod::depot;
        use rossmod::identity::{Role, User};
        use rosspaket::{ausfuehren, Angebot, Antwort, Verwaltung};
        use rossshell::Ziel;
        use uefi::prelude::*;
        use uefi::proto::media::block::BlockIO;
        use uefi::table::boot::{BootServices, EventType, SearchType, TimerTrigger, Tpl};
        use uefi::table::SystemTable;

        /// Zeit fuer die echte Antwort auf der Konsent-Karte: 60 s Wandzeit —
        /// gemessen an der Firmware-Uhr, nicht an Zaehlerzahlen (Poll-Schleifen
        /// driften auf echtem Grund um Faktor ~10). Das Boot-Skript sendet die
        /// Taste per QMP. Kommt keine, bleibt das Programm zu (§17: Schweigen
        /// ist kein Ja) und der Boot geht arbeitsfaehig weiter.
        const BUDGET_MS: u64 = 60_000;
        /// Poll-Abstand: stall in Mikrosekunden (10 ms = 10_000).
        const POLL: usize = 10_000;
        /// Poll-Fortschritt in ms — der Zaehler, der BUDGET_MS errechnet.
        const SCHRITT_MS: u64 = 10;
        /// Konsent-Karte in Pixeln; der Pixelbeweis greift auf dieser
        /// Karte zu, weil sie hier steht und nicht irgendwo.
        const KARTE_B: usize = 440;
        const KARTE_H: usize = 120;
        /// Obergrenze fuer Depot-Paketbytes: die Partition selbst ist der
        /// Rahmen (kopf_lesen prueft gegen sie), die Kappe nur gegen
        /// Wahnsinnige mit riesigen Layouts.
        const PAKET_MAX: u64 = 8 << 20;
        /// Ablagepfad der Modulpakete auf der Root und deren Einzelkappe:
        /// hier wohnen Programme, keine Scheibenbilder.
        pub(super) const ABLAGE: &str = "/Pakete";
        const ABLAGE_MAX: u64 = 1 << 20;

        // ---------------------------------------------------------------- Lesewege

        /// Depot-Partition -> Paketbytes: Kopf streng, Body nur wenn die
        /// vom Kopf versprochene Pruefsumme trifft (Transportseite — die
        /// Bindung prueft danach die Aufnahme). None heisst: hier liegt
        /// kein glaubwuerdiges Paket, nicht: es ist passiert.
        fn depot_bytes(dev: &dyn BlockDevice, part: &gpt::Part) -> Option<Vec<u8>> {
            let lbas = part.last_lba.checked_sub(part.first_lba)?.checked_add(1)?;
            let kapazitaet = lbas.checked_mul(dev.block_size() as u64)?;
            let mut kopf = vec![0u8; depot::KOPF_GROESSE];
            dev.read_blocks(part.first_lba, &mut kopf).ok()?;
            let kopf = depot::kopf_lesen(&kopf, kapazitaet)?;
            if kopf.paket_len > PAKET_MAX {
                return None;
            }
            // Der Body wird in Sektorenrunden gelesen (BlockDevice-Regel):
            // kopf_lesen garantiert paket_len + KOPF_GROESSE <= lbas*bs.
            // Die Aufrundung kann am Rand (paket_len knapp unter der
            // Kapazitaet) ueber den letzten Sektor hinausragen — dann meldet
            // die Blockebene OutOfRange und depot_bytes verwirft das Depot
            // sauber, ein Panic liegt ausserhalb dieses Pfads.
            let runde = dev.block_size();
            let gepolstert = (kopf.paket_len as usize).next_multiple_of(runde);
            let mut puffer = vec![0u8; gepolstert];
            let anfang = part.first_lba.checked_add(1)?;
            dev.read_blocks(anfang, &mut puffer).ok()?;
            puffer.truncate(kopf.paket_len as usize);
            depot::paket_passt(&kopf, &puffer).then_some(puffer)
        }

        /// Alle Paket-Bytes der Ross-Platten an diesem Rechner, je mit
        /// Quellenangabe: Depot-Rolle und die `.rpp`-Dateien aus `/Pakete`
        /// der ersten lesbaren Root. Pruefen tut später allein die
        /// Aufnahme — hier wird nur gelesen, was das Medium hergibt. Die
        /// Sperrliste (§9) steht am Eingang: eine Datei eines gesperrten
        /// Moduls wird nicht einmal gelesen, ihr Name steht im Dateistamm.
        fn platten_bytes(
            bs: &BootServices,
            sperren: &rossrecovery::Sperren,
        ) -> Vec<(String, Vec<u8>)> {
            let mut funde = Vec::new();
            let Ok(handles) = bs.locate_handle_buffer(SearchType::from_proto::<BlockIO>()) else {
                return funde;
            };
            for &handle in handles.iter() {
                let Ok(io) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                    continue;
                };
                let Some(dev) = super::disks::UefiDisk::new(&io) else {
                    continue;
                };
                let dev = &dev as &dyn BlockDevice;
                let Ok(tabelle) = gpt::parse(dev) else {
                    continue;
                };
                let Ok(layout) = plan::resolve(&tabelle) else {
                    continue;
                };
                if let Some(part) = layout.depot {
                    match depot_bytes(dev, &part) {
                        Some(bytes) => funde.push(("Depot".to_string(), bytes)),
                        None => uefi::println!(
                            "Paket: Depot-Rolle vorhanden, kein glaubwuerdiges Paket darin."
                        ),
                    }
                }
                // /Pakete: die erste geoeffnete Root zaehlt — die zweite
                // (Rettungsstand) koennte ein anderes Lager zeigen.
                let mut wurzel_geoeffnet = false;
                for part in [&layout.root_a, &layout.root_b] {
                    let Ok(fs) = Btrfs::oeffnen(dev, part.first_lba) else {
                        continue;
                    };
                    wurzel_geoeffnet = true;
                    let Ok(eintraege) = fs.liste(ABLAGE) else {
                        break;
                    };
                    eintrage_lesen(&fs, &mut funde, &eintraege, sperren);
                    break;
                }
                if !wurzel_geoeffnet {
                    uefi::println!("Paket: Ross-Layout ohne lesbare Btrfs-Root — keine Ablage.");
                }
            }
            funde
        }

        /// Die Ablage-Eintraege in geprüften Bytes: nur Dateien mit
        /// `.rpp`-Endung in den Groessengrenzen; der Rest wird benannt.
        fn eintrage_lesen(
            fs: &Btrfs<&dyn BlockDevice>,
            funde: &mut Vec<(String, Vec<u8>)>,
            eintraege: &[Direintrag],
            sperren: &rossrecovery::Sperren,
        ) {
            for e in eintraege {
                let Some(name) = core::str::from_utf8(&e.name).ok() else {
                    uefi::println!("Paket: Ablage-Eintrag mit unlesbarer Name — uebergangen.");
                    continue;
                };
                if e.art != Art::Datei {
                    continue;
                }
                if !name.ends_with(".rpp") {
                    continue;
                }
                // §9 vor dem ersten Byte: im Dateistamm steht der Modul-
                // name — was auf der Liste steht, wird nicht gelesen.
                let stamm = &name[..name.len() - ".rpp".len()];
                if sperren.ist_gesperrt(stamm) {
                    uefi::println!(
                        "Paket: {ABLAGE}/{name} — Modul steht auf der Sperrliste — gelesen wird es nicht (§9)."
                    );
                    continue;
                }
                if e.groesse < 12 || e.groesse > ABLAGE_MAX {
                    uefi::println!(
                        "Paket: {ABLAGE}/{name} ausserhalb der Groessenkappe — uebergangen."
                    );
                    continue;
                }
                let pfad = format!("{ABLAGE}/{name}");
                let mut puffer = vec![0u8; e.groesse as usize];
                match fs.lies_datei(&pfad, &mut puffer) {
                    Ok(n) if n == e.groesse as usize => funde.push((pfad, puffer)),
                    _ => uefi::println!("Paket: {pfad} nicht vollstaendig gelesen — uebergangen."),
                }
            }
        }

        // ------------------------------------------------------------- Konsole

        /// Ein Befehl durch das CLI-Gegenstueck, die Antwort unveraendert
        /// auf den Leitstand — so ist die Konsole der Beweis-Zwilling des
        /// Desktops (§18), Wort fuer Wort.
        fn konsole_zeile(v: &mut Verwaltung, zeile: &str) {
            let antwort = ausfuehren(v, zeile);
            uefi::println!("Paket CLI: {zeile}");
            uefi::print!("{antwort}");
        }

        // ----------------------------------------------------------------- Karte

        /// Flaeche -> BltPuffer: Ross' RGBA in das BGRX der Firmware.
        fn puffer(flaeche: &Flaeche) -> Vec<BltPixel> {
            let (w, h) = (flaeche.breite() as usize, flaeche.höhe() as usize);
            let mut buf = vec![BltPixel::new(0, 0, 0); w * h];
            for y in 0..h {
                for x in 0..w {
                    if let Some([r, g, b, _]) = flaeche.pixel(x as u32, y as u32) {
                        buf[y * w + x] = BltPixel::new(r, g, b);
                    }
                }
            }
            buf
        }

        fn blite(gop: &mut GraphicsOutput, f: &Flaeche) {
            let (w, h) = (f.breite() as usize, f.höhe() as usize);
            let buf = puffer(f);
            let _ = gop.blt(BltOp::BufferToVideo {
                buffer: &buf,
                src: BltRegion::Full,
                dest: (0, 0),
                dims: (w, h),
            });
        }

        /// Video -> Puffer: die Realitaetsprobe — was der Framebuffer
        /// wirklich zeigt, nachdem die Karte geblittet wurde.
        fn lese_zurueck(gop: &mut GraphicsOutput, w: usize, h: usize) -> Result<Vec<BltPixel>, ()> {
            let mut buf = vec![BltPixel::new(0, 0, 0); w * h];
            gop.blt(BltOp::VideoToBltBuffer {
                buffer: &mut buf,
                src: (0, 0),
                dest: BltRegion::Full,
                dims: (w, h),
            })
            .map_err(|_| ())?;
            Ok(buf)
        }

        fn pixel_ist(buf: &[BltPixel], w: usize, x: usize, y: usize, farbe: Farbe) -> bool {
            let idx = match y.checked_mul(w).and_then(|v| v.checked_add(x)) {
                Some(i) => i,
                None => return false,
            };
            buf.get(idx)
                .is_some_and(|p| p.red == farbe[0] && p.green == farbe[1] && p.blue == farbe[2])
        }

        /// Kartenlage auf diesem Bildschirm: None, wenn die Karte nicht
        /// ganz faesst — dann bleibt es beim Konsolenpfad.
        fn lage(gop: &GraphicsOutput) -> Option<(u32, u32)> {
            let (w, h) = gop.current_mode_info().resolution();
            let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
            (w as usize >= KARTE_B && h as usize >= KARTE_H).then_some((w, h))
        }

        /// Zeilentext auf Kartebreite kuerzen — die Karte luegt nicht,
        /// indem sie Text abschneidet, ohne es zu zeigen.
        fn kuerzen(t: &str, zeichen: usize) -> String {
            if t.chars().count() <= zeichen {
                return t.to_string();
            }
            let mut k: String = t.chars().take(zeichen.saturating_sub(3)).collect();
            k.push_str("...");
            k
        }

        /// Die Konsent-Karte: Angebotszeile aus `rosspaket` (Paritaet mit
        /// der Konsole), darunter Status. Wer entscheidet, ist die Taste.
        fn male_karte(f: &mut Flaeche, angebot: &Angebot, status: &str) -> (u32, u32) {
            let (w, h) = (f.breite(), f.höhe());
            f.rechteck(0, 0, w, h, DUNKEL);
            let kx = (w as usize - KARTE_B) as u32 / 2;
            let ky = (h as usize - KARTE_H) as u32 / 2;
            f.rechteck(kx, ky, KARTE_B as u32, KARTE_H as u32, KOERPER);
            f.rand(kx, ky, KARTE_B as u32, KARTE_H as u32, RAND);
            f.text(kx + 8, ky + 6, "Konsent: was wird erlaubt?", FOKUS);
            f.text(
                kx + 8,
                ky + 24,
                &kuerzen(
                    &format!(
                        "{} {}",
                        angebot.name,
                        Angebot::versions_text(&angebot.version)
                    ),
                    52,
                ),
                TEXT,
            );
            f.text(
                kx + 8,
                ky + 40,
                &kuerzen(
                    &format!(
                        "von {} / Klasse {}",
                        angebot.hersteller,
                        angebot.klasse_text()
                    ),
                    52,
                ),
                TEXT,
            );
            let caps = if angebot.faehigkeiten.is_empty() {
                String::from("Faehigkeiten: keine")
            } else {
                kuerzen(
                    &format!("Faehigkeiten: {}", angebot.faehigkeiten.join(", ")),
                    52,
                )
            };
            f.text(kx + 8, ky + 56, &caps, TEXT);
            f.text(kx + 8, ky + KARTE_H as u32 - 14, &kuerzen(status, 52), RAND);
            (kx, ky)
        }

        /// Ein Rahmen der Karte: frische Leinwand, Blt, Leinwand weg —
        /// dieselbe Leihgabe-Regel wie bei der Login-Karte.
        fn zeige_karte(
            st: &mut SystemTable<Boot>,
            aufloesung: (u32, u32),
            angebot: &Angebot,
            status: &str,
        ) -> (u32, u32) {
            let (w, h) = aufloesung;
            let mut lage_karte = (0, 0);
            if let Some(mut gop) = super::media::leinwand(st.boot_services()) {
                let mut f = Flaeche::neu(w, h, DUNKEL);
                lage_karte = male_karte(&mut f, angebot, status);
                blite(&mut gop, &f);
            }
            lage_karte
        }

        // -------------------------------------------------------------- Nachweis

        /// Der Nachweis: Vorrat von der Scheibe, §10-Uebung durch die
        /// Huelle, Konsent an der Karte (oder als Konsolenbefehl),
        /// Erststart-Waechter davor und dahinter.
        pub fn paket_nachweis(st: &mut SystemTable<Boot>, sperren: &rossrecovery::Sperren) {
            let mut v = Verwaltung::neu();
            // M15-2 (V3): der Vorrat wird **nicht mehr direkt** hingelegt,
            // sondern durch die Pforte gefüllt (`vorrat_durch_pforte`) — gegen
            // die *aktive* Anker-Tafel, pflichtgebunden: ein Depot verlangt
            // den gültigen `update`-Anker, ein Modul den `modul`- **oder**
            // `update`-Anker (Unterordnung, docs/33 und docs/39). Die
            // Allowliste **ist** diese Tafel — eine zweite Vertrauensliste
            // gibt es nicht, und die Prüfung geschieht bei jedem Fund aufs
            // Neue, nicht einmal bei der Aufnahme. Fail-closed: ohne lesbare
            // Wurzel ruht die Verwaltung — niemand beglaubigt.
            let Some(wurzel) = super::nvme::wurzel_bytes() else {
                uefi::println!(
                    "Paket: Anker-Tafel unlesbar oder kein Stand — Paketverwaltung ruht (fail-closed)."
                );
                return;
            };
            // Die Tafel muss auch selbst etwas tragen: kein gültiger Anker,
            // der für irgendeine Startpflicht bürgt ⇒ die Pforte hat nichts,
            // wogegen sie prüfen könnte (fail-closed, wie seit M21-2-B).
            if super::nvme::verleger_anker()
                .map(|a| a.is_empty())
                .unwrap_or(true)
            {
                uefi::println!("Paket: Tafel ohne gültige update-/modul-Anker — Verwaltung ruht.");
                return;
            }
            let funde = platten_bytes(st.boot_services(), sperren);
            if funde.is_empty() {
                uefi::println!(
                    "Paket: keine geprüften Paket-Bytes auf den Scheiben — Verwaltung ruht."
                );
                return;
            }
            // M21-2-C: die Seitenstücke zur dritten Frage — die Buendel reisen
            // mit den Paket-Bytes; gebunden wird nicht per Name, sondern per
            // Digest (und der Pruefer-Schluessel muss auf der Tafel stehen).
            let buendel = super::nvme::buendel_suchen(st.boot_services());
            let mut abgewiesen = 0usize;
            for (quelle, bytes) in &funde {
                match v.vorrat_durch_pforte(bytes, wurzel, None) {
                    Ok(freigabe) => {
                        let a = &freigabe.angebot;
                        // §9 am Depot-Angebot: die Bytes tragen keinen
                        // Dateinamen, den Namen kennt erst die Pforte —
                        // was auf der Liste steht, nimmt die Liste zurueck.
                        if sperren.ist_gesperrt(&a.name) {
                            v.vorrat_entnehmen(&a.name);
                            uefi::println!(
                                "Paket: {quelle} — {} steht auf der Sperrliste — Angebot zurueckgenommen (§9).",
                                a.name
                            );
                        } else {
                            let (gezahlt, gruende) =
                                super::nvme::urkunden_gegen_tafel(bytes, &buendel);
                            if gezahlt < super::nvme::GEGENPRUEFUNGEN_MIN {
                                // Die zweite Stufe (M21-2-C): echtes Siegel allein
                                // macht ein Fremd-Paket noch nicht aufnehmbar —
                                // „keine Übernahme ohne Gegenprüfung" (§17, docs/39)
                                // ist hier maschinell erzwungen. Der Name des
                                // Grundes steht im Journal (S-3).
                                v.vorrat_entnehmen(&a.name);
                                abgewiesen += 1;
                                let grund = if gruende.is_empty() {
                                    String::from("keine gueltige Pruefer-Urkunde gefunden")
                                } else {
                                    gruende.join(", ")
                                };
                                uefi::println!("Gegenpruefung: {quelle} — {grund}");
                                super::journal::melde_gegenpruefung(&alloc::format!(
                                    "Paket {quelle} — Gegenpruefung nicht erreicht: {grund}"
                                ));
                            } else {
                                uefi::println!(
                                    "Paket: {quelle} — {anzeige}",
                                    anzeige = a.anzeige()
                                );
                            }
                        }
                    }
                    Err(abweisung) => {
                        abgewiesen += 1;
                        // §17 und S-3: die Pforte nennt den *wirklichen* Grund
                        // ihrer Stufe — „Schluessel nicht auf der Tafel" ist
                        // etwas anderes als eine unechte Signatur, und ein
                        // Struktur- oder Zweckmangel ist kein V3-Fund. Der
                        // Fund wandert ins Journal (die Konsole meldet ihn
                        // ohnehin); das Journal kuerset nur, wenn der Text die
                        // Kappe uebersteigt.
                        let grund = abweisung.grund();
                        if abweisung.ist_vertrauenssache() {
                            // V3: eine Absage der Ausführungspforte ist der
                            // gemeldete Fund — `Art::FremdeQuelle`.
                            super::journal::melde_start(&alloc::format!(
                                "Paket {quelle} abgewiesen — {grund}"
                            ));
                        } else {
                            super::journal::melde_signatur(&alloc::format!(
                                "Paket {quelle} abgewiesen — {grund}"
                            ));
                        }
                        uefi::println!("Paket: {quelle} abgewiesen — {grund}");
                    }
                }
            }
            let inventar = v.inventar();
            uefi::println!(
                "Paket: Vorrat gebaut — {} Paket(e), {abgewiesen} abgewiesen.",
                inventar.len()
            );

            // Sitzung: wer sitzt, greift — die Rolle kommt ehrlich aus
            // dem Kontentop, das die Installation geschrieben hat.
            let Some(top) = super::anmeldung::kontentop_finden(st.boot_services()) else {
                uefi::println!("Paket: kein Kontentop — kein Sitzender; Paketgriff vertagt (Erstinstallation steht aus).");
                return;
            };
            let Some(konto) = top.konten().iter().find(|k| k.rolle == Role::Standard) else {
                uefi::println!(
                    "Paket: kein Standard-Konto auf der Anschlagtafel — §10-Uebung vertagt."
                );
                return;
            };
            let Ok(nutzer) = User::new(konto.name.als_str(), Role::Standard) else {
                uefi::println!("Paket: Konto-Name erfuellt die Form nicht — vertagt.");
                return;
            };
            v.huelle.anmelden(nutzer, Ziel::Desktop);
            uefi::println!(
                "Paket: Sitzung — {} (Standard), Ziel Desktop.",
                konto.name.als_str()
            );

            // — §10-Uebung durch das CLI-Gegenstueck (§18) —
            konsole_zeile(&mut v, "paket liste");
            if let Some(k) = inventar
                .iter()
                .find(|s| v.angebot(&s.name).is_some_and(|a| a.ist_kernel))
                .map(|s| s.name.clone())
            {
                konsole_zeile(&mut v, &format!("paket installieren {k}"));
            }
            if let Some(sys) = inventar
                .iter()
                .find(|s| s.klasse == "system" || s.klasse == "core")
                .map(|s| s.name.clone())
            {
                konsole_zeile(&mut v, &format!("paket installieren {sys}"));
            }
            let Some(ziel) = inventar
                .iter()
                .filter(|s| s.status == rosspaket::PaketStatus::Verfuegbar)
                .find(|s| s.klasse == "optional" || s.klasse == "standard")
                .map(|s| s.name.clone())
            else {
                uefi::println!(
                    "Paket: kein ladbares Programm im Vorrat — §17 bleibt ohne Gegenstand."
                );
                return;
            };
            konsole_zeile(&mut v, &format!("paket installieren {ziel}"));

            // Erststart-Waechter VOR dem Dialog: ohne passenden Konsent
            // bleibt das Programm zu — derselbe Wächter, der spaeter die
            // App-Starts im Leben prueft.
            if v.start_frei(&ziel) {
                uefi::println!("Erststart: {ziel} war schon frei — Konsent lag vor.");
                return;
            }
            uefi::println!("Erststart: {ziel} bleibt zu — Konsent fehlt (§17).");
            let Some(angebot) = v.angebot(&ziel).cloned() else {
                uefi::println!("Paket: Angebot entschwindend — Dialog ohne Gegenstand.");
                return;
            };

            // — Der Konsent: Karte mit Taste, oder Konsole mit Befehl —
            let aufloesung = super::media::leinwand(st.boot_services()).and_then(|g| lage(&g));
            let antwort: Option<Antwort> = if let Some(aufloesung) = aufloesung {
                zeige_karte(st, aufloesung, &angebot, "Antwort: j = ja, n = nein");
                uefi::println!(
                    "Paket: Konsent-Karte — {zeige}. Antwort j oder n.",
                    zeige = angebot.anzeige()
                );
                // Ross' eigene USB-Tastatur (M18-2): gebunden ist sie
                // maßgeblich — auch die Karte fragt zuerst ihren Pfad.
                if super::usbhid::bereit() {
                    usb_konsent(st)
                } else {
                    taste_warten(st)
                }
            } else {
                uefi::println!(
                    "Paket (Konsole): {zeige} — die Konsole antwortet mit dem Befehl (§18).",
                    zeige = angebot.anzeige()
                );
                konsole_zeile(&mut v, &format!("konsent {ziel} ja"));
                Some(Antwort::Ja)
            };

            match antwort {
                Some(a) => {
                    if v.konsent(&ziel, a).is_err() {
                        uefi::println!("Paket: Konsent nicht moeglich — {ziel} bleibt zu.");
                    } else {
                        let text = if a == Antwort::Ja { "ja" } else { "nein" };
                        uefi::println!("Paket: Konsent beantwortet — {ziel}: {text}.");
                    }
                }
                None => uefi::println!("Paket: Konsent ohne Antwort — {ziel} bleibt zu (§17)."),
            }
            let frei = v.start_frei(&ziel);
            uefi::println!(
                "Erststart: {ziel} {} — {}.",
                if frei { "frei" } else { "bleibt zu" },
                if frei {
                    "Startmenue bereit (§17)"
                } else {
                    "Konsent fehlt (§17)"
                }
            );
            if frei {
                let zahl = v.huelle.startmenue().map(|m| m.len()).unwrap_or(0);
                uefi::println!("Paket: Startmenue — {zahl} App(s) bereit.");
                konsole_zeile(&mut v, &format!("paket entfernen {ziel}"));
                let zahl = v.huelle.startmenue().map(|m| m.len()).unwrap_or(0);
                uefi::println!("Paket: Startmenue nach Entfernung — {zahl} App(s).");
            }

            // Schlusskarte mit Pixelbeweis: sie zeigt die Antwort, der
            // Ruecklese-Guard glaubt dem Blt nicht, sondern dem
            // Framebuffer. Anmeldung malt danach ihr Schlussbild.
            if let Some(aufloesung) = aufloesung {
                let status = if frei {
                    "Antwort: JA / startbereit"
                } else {
                    match antwort {
                        Some(Antwort::Nein) | None => "ohne Ja bleibt zu",
                        Some(Antwort::Ja) => "Antwort ohne Freiheit / zu",
                    }
                };
                let (kx, ky) = zeige_karte(st, aufloesung, &angebot, status);
                let (w, h) = aufloesung;
                let rand =
                    super::media::leinwand(st.boot_services()).map(|mut g| {
                        match lese_zurueck(&mut g, w as usize, h as usize) {
                            Ok(buf) => {
                                pixel_ist(&buf, w as usize, kx as usize, ky as usize, RAND)
                                    && pixel_ist(
                                        &buf,
                                        w as usize,
                                        kx as usize + 4,
                                        ky as usize + 4,
                                        KOERPER,
                                    )
                                    && pixel_ist(&buf, w as usize, 1, 1, DUNKEL)
                            }
                            Err(()) => false,
                        }
                    });
                uefi::println!(
                    "Paket: Pixelprobe der Konsent-Karte: {}",
                    match rand {
                        Some(true) => "ja",
                        Some(false) => "nein",
                        None => "keine Leinwand",
                    }
                );
            }
        }

        /// Die Taste der Karte: echte Ereignisse statt Pollen — die Firmware
        /// meldet, wann eine Taste da ist, ein relativer Timer setzt das
        /// Budget an der Wanduhr. Pollzaehler mit `stall()` driften auf
        /// diesem Grund um Faktor ~10 (gemessen: ein 12-s-Fenster wurde zu
        /// 119 s), und ein Konsent-Budget, das nach Wunsch-Arithmetik
        /// rechnet, ist kein Budget. `j` oder `n` antwortet, alles andere
        /// verschluckt die Karte (die Tastatur gehoert dem Dialog); ohne
        /// Antwort im Budget `None` — Schweigen ist kein Ja.
        /// Ross' eigene USB-Tastatur (M18-2): dieselbe Karten-Regeln wie
        /// `taste_warten`, nur auf dem eigenen xHCI-Pfad — `j` oder `n`
        /// antwortet, alles andere verschluckt die Karte, und ohne Antwort
        /// im Budget bleibt Schweigen kein Ja. ConIn wird nicht gelesen,
        /// solange das Werk gebunden ist — keine Vermischung der Pfade.
        fn usb_konsent(st: &mut SystemTable<Boot>) -> Option<Antwort> {
            let mut verstrichen: u64 = 0;
            while verstrichen < BUDGET_MS {
                if let Some(c) = super::usbhid::taste(false) {
                    match c {
                        'j' | 'J' => return Some(Antwort::Ja),
                        'n' | 'N' => return Some(Antwort::Nein),
                        _ => {}
                    }
                }
                st.boot_services().stall(POLL);
                verstrichen += SCHRITT_MS;
            }
            None
        }

        fn taste_warten(st: &mut SystemTable<Boot>) -> Option<Antwort> {
            // SAFETY: Timer-Ereignis ohne Benachrichtigungsfunktion — die
            //Parameter-Kombination (EventType::TIMER, CALLBACK, keine Funktion)
            // fuehrt die Firmware wie spezifiziert.
            let zeit = match unsafe {
                st.boot_services()
                    .create_event(EventType::TIMER, Tpl::CALLBACK, None, None)
            } {
                Ok(e) => e,
                Err(_) => return taste_poll(st),
            };
            if st
                .boot_services()
                .set_timer(&zeit, TimerTrigger::Relative(BUDGET_MS * 10_000))
                .is_err()
            {
                let _ = st.boot_services().close_event(zeit);
                return taste_poll(st);
            }
            let taste = match st.stdin().wait_for_key_event() {
                Some(e) => e,
                None => {
                    let _ = st.boot_services().close_event(zeit);
                    return taste_poll(st);
                }
            };
            let antwort = loop {
                // SAFETY: die Duplikate leben nur bis zum Ende dieser
                // Schleife; der Timer wird erst nach ihr geschlossen, das
                // Warte-Ereignis der Konsole nie. Indexverweis und
                // Identitaet werden zusammen gelesen, weil `wait_for_event`
                // das Feld umordnen darf.
                let zeit_gegenprobe = unsafe { zeit.unsafe_clone() };
                let mut warten = [unsafe { taste.unsafe_clone() }, zeit_gegenprobe];
                match st.boot_services().wait_for_event(&mut warten) {
                    Ok(i) if warten[i].as_ptr() == zeit.as_ptr() => break None,
                    Ok(_) => match st.stdin().read_key() {
                        Ok(Some(ev)) => {
                            match super::anmeldung::druckbares_zeichen(ev) {
                                Some('j' | 'J') => break Some(Antwort::Ja),
                                Some('n' | 'N') => break Some(Antwort::Nein),
                                // Muelltaste: verschluckt, die Karte wartet weiter.
                                _ => {}
                            }
                        }
                        // Scheinbares Ereignis ohne Zeichen: kurz atmen,
                        // nie heiss schleifen.
                        _ => st.boot_services().stall(POLL),
                    },
                    // Warten selbst defekt: ehrlich aufgeben statt drehen.
                    Err(_) => break None,
                }
            };
            // Firmware-Raum aufraeumen: der Timer gehoert dem Dialog und
            // stirbt mit ihm; das Warte-Ereignis der Konsole gehoert der
            // Protokollinstanz und bleibt, wo es ist.
            let _ = st.boot_services().set_timer(&zeit, TimerTrigger::Cancel);
            let _ = st.boot_services().close_event(zeit);
            antwort
        }

        /// Notpfad, wenn die Firmware keine Ereignisse anlegt: pollen wie
        /// frueher. Kann auf langschem Grund driften — besser als eine
        /// Karte, die gar nicht mehr hoert.
        fn taste_poll(st: &mut SystemTable<Boot>) -> Option<Antwort> {
            let mut verstrichen: u64 = 0;
            while verstrichen < BUDGET_MS {
                if let Ok(Some(ev)) = st.stdin().read_key() {
                    if let Some(c) = super::anmeldung::druckbares_zeichen(ev) {
                        match c {
                            'j' | 'J' => return Some(Antwort::Ja),
                            'n' | 'N' => return Some(Antwort::Nein),
                            _ => {}
                        }
                    }
                }
                verstrichen += SCHRITT_MS;
                st.boot_services().stall(POLL);
            }
            None
        }
    }

    // — Modellager (M4-6) —

    /// Das Modellager dockt an: GGUF-Bilder aus `/Modelle` der Btrfs-Root
    /// (dieselbe Ablage-Sitte wie `/Pakete`) werden durch `rossmodell` zu
    /// gelesenen Koepfen — Bauart, Wortschatz, Groesse — und zu einem
    /// Vorrat mit Auswahl. Die Store-Zeile steht im Boot-Protokoll; das
    /// gewaehlte Wort sprechen Konsole und Karte wortgleich (§18-Paritaet:
    /// dasselbe String-Objekt, zwei Medien). Ein Bild ueber der Kopf-Kappe
    /// wird nicht halb gelesen und als ganz ausgegeben: es wird benannt
    /// uebergangen. Der Boot kippt bei nichts.
    mod modelle {
        use super::{vec, BltOp, BltPixel, BltRegion, GraphicsOutput};
        use alloc::format;
        use alloc::string::String;
        use alloc::string::ToString;
        use alloc::vec::Vec;
        use rossblk::{gpt, plan, BlockDevice};
        use rossbtrfs::{Art, Btrfs};
        use rossdisplay::{Flaeche, DUNKEL, FOKUS, KOERPER, RAND, TEXT};
        use rossmodell::lager::BAUART;
        use rossmodell::{ausfuehren, Auswahl, Lager};
        use uefi::prelude::*;
        use uefi::proto::media::block::BlockIO;
        use uefi::table::boot::{BootServices, SearchType};
        use uefi::table::SystemTable;

        /// Ablagepfad der Modellbilder auf der Root.
        const ABLAGE: &str = "/Modelle";
        /// Groessenkappe je Bild fuer den Lagerblick: ein GGUF dieser
        /// Groesse ist auf diesem Rechner keine Lagerware — und sein
        /// halber Kopf waere eine Luege im Protokoll.
        const KOPF_MAX: u64 = 64 << 20;
        /// Gesamtetat ueber alle Bilder einer Ablage: die Kappe je Datei
        /// begrenzt kein Verzeichnis — 40 Dateien a 64 MiB waeren 2,5 GiB
        /// resident, bevor das Lager das erste Bild ablehnen koennte.
        const GESAMT_MAX: u64 = 128 << 20;
        /// Auswahl-Karte in Pixeln; faest sie nicht auf den Schirm,
        /// bleibt es beim Konsolenpfad — die Karte tut nicht so, als waere sie da.
        const KARTE_B: usize = 440;
        const KARTE_H: usize = 150;

        /// Die GGUF-Dateien der ersten geoeffneten Root jeder Ross-Platte,
        /// je mit Pfad und vollen Bytes. Was die Kappe sprengt oder nicht
        /// ganz lesbar ist, wird zur benannten Warnung — nie zum Schweigen.
        fn platten_koepfe(bs: &BootServices) -> (Vec<(String, Vec<u8>)>, Vec<String>) {
            let mut funde = Vec::new();
            let mut gesamt: u64 = 0;
            let mut warnungen = Vec::new();
            let Ok(handles) = bs.locate_handle_buffer(SearchType::from_proto::<BlockIO>()) else {
                return (funde, warnungen);
            };
            for &handle in handles.iter() {
                let Ok(io) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                    continue;
                };
                let Some(dev) = super::disks::UefiDisk::new(&io) else {
                    continue;
                };
                let dev = &dev as &dyn BlockDevice;
                let Ok(tabelle) = gpt::parse(dev) else {
                    continue;
                };
                let Ok(layout) = plan::resolve(&tabelle) else {
                    continue;
                };
                // Wie beim Paketlager: die erste geoeffnete Root zaehlt —
                // die zweite (Rettungsstand) koennte ein anderes Lager zeigen.
                for part in [&layout.root_a, &layout.root_b] {
                    let Ok(fs) = Btrfs::oeffnen(dev, part.first_lba) else {
                        continue;
                    };
                    let Ok(eintraege) = fs.liste(ABLAGE) else {
                        break;
                    };
                    for e in &eintraege {
                        let Some(name) = core::str::from_utf8(&e.name).ok() else {
                            warnungen.push(format!(
                                "{ABLAGE}: Eintrag mit unlesbarer Name — uebergangen."
                            ));
                            continue;
                        };
                        if e.art != Art::Datei || !name.ends_with(".gguf") {
                            continue;
                        }
                        let pfad = format!("{ABLAGE}/{name}");
                        if e.groesse > KOPF_MAX {
                            warnungen.push(format!(
                                "{pfad} — {groesse} Bytes ueber der Kopf-Kappe — nicht gelesen.",
                                groesse = e.groesse
                            ));
                            continue;
                        }
                        if gesamt.saturating_add(e.groesse) > GESAMT_MAX {
                            warnungen.push(format!(
                                "{pfad} — Gesamtetat der Ablage ({GESAMT_MAX} Bytes) erschoepft — nicht gelesen."
                            ));
                            continue;
                        }
                        let mut puffer = vec![0u8; e.groesse as usize];
                        match fs.lies_datei(&pfad, &mut puffer) {
                            Ok(n) if n == e.groesse as usize => {
                                gesamt += e.groesse;
                                funde.push((pfad, puffer));
                            }
                            _ => warnungen
                                .push(format!("{pfad} nicht vollstaendig gelesen — uebergangen.")),
                        }
                    }
                    break;
                }
            }
            (funde, warnungen)
        }

        // ------------------------------------------------------------- Konsole

        /// Ein Befehl durch das CLI-Gegenstueck, die Antwort unveraendert
        /// auf den Leitstand — Konsole als Beweis-Zwilling der Karte (§18).
        fn konsole_zeile(lager: &Lager, wahl: &mut Auswahl, zeile: &str) {
            let antwort = ausfuehren(lager, wahl, zeile);
            uefi::println!("Modell CLI: {zeile}");
            uefi::print!("{antwort}");
        }

        // ----------------------------------------------------------------- Karte

        /// Flaeche -> BltPuffer: Ross' RGBA in das BGRX der Firmware.
        fn puffer(flaeche: &Flaeche) -> Vec<BltPixel> {
            let (w, h) = (flaeche.breite() as usize, flaeche.höhe() as usize);
            let mut buf = vec![BltPixel::new(0, 0, 0); w * h];
            for y in 0..h {
                for x in 0..w {
                    if let Some([r, g, b, _]) = flaeche.pixel(x as u32, y as u32) {
                        buf[y * w + x] = BltPixel::new(r, g, b);
                    }
                }
            }
            buf
        }

        fn blite(gop: &mut GraphicsOutput, f: &Flaeche) {
            let (w, h) = (f.breite() as usize, f.höhe() as usize);
            let buf = puffer(f);
            let _ = gop.blt(BltOp::BufferToVideo {
                buffer: &buf,
                src: BltRegion::Full,
                dest: (0, 0),
                dims: (w, h),
            });
        }

        /// Kartenlage auf diesem Bildschirm: None, wenn die Karte nicht
        /// ganz faesst — dann bleibt es beim Konsolenpfad.
        fn lage(gop: &GraphicsOutput) -> Option<(u32, u32)> {
            let (w, h) = gop.current_mode_info().resolution();
            let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
            (w as usize >= KARTE_B && h as usize >= KARTE_H).then_some((w, h))
        }

        /// Zeilentext auf Kartebreite kuerzen — die Karte luegt nicht,
        /// indem sie Text abschneidet, ohne es zu zeigen.
        fn kuerzen(t: &str, zeichen: usize) -> String {
            if t.chars().count() <= zeichen {
                return t.to_string();
            }
            let mut k: String = t.chars().take(zeichen.saturating_sub(3)).collect();
            k.push_str("...");
            k
        }

        /// Die Auswahl-Karte: oben das Auswahl-Wort — wortgleich mit der
        /// Konsole, weil dasselbe Objekt — darunter der Vorrat, Zeile fuer
        /// Zeile dieselben Anzeigen wie im CLI.
        fn male_karte(f: &mut Flaeche, lager: &Lager, wort: &str) {
            let (w, h) = (f.breite(), f.höhe());
            f.rechteck(0, 0, w, h, DUNKEL);
            let kx = (w as usize - KARTE_B) as u32 / 2;
            let ky = (h as usize - KARTE_H) as u32 / 2;
            f.rechteck(kx, ky, KARTE_B as u32, KARTE_H as u32, KOERPER);
            f.rand(kx, ky, KARTE_B as u32, KARTE_H as u32, RAND);
            f.text(kx + 8, ky + 6, "Modell-Auswahl", FOKUS);
            f.text(kx + 8, ky + 24, &kuerzen(wort, 52), RAND);
            for (i, sicht) in lager.inventar().iter().take(6).enumerate() {
                f.text(
                    kx + 8,
                    ky + 44 + 14 * i as u32,
                    &kuerzen(&sicht.anzeige(), 52),
                    TEXT,
                );
            }
        }

        /// Ein Rahmen der Karte: frische Leinwand, Blt, Leinwand weg —
        /// dieselbe Leihgabe-Regel wie bei Konsent und Login.
        fn zeige_karte(st: &mut SystemTable<Boot>, lager: &Lager, wort: &str) {
            if let Some(mut gop) = super::media::leinwand(st.boot_services()) {
                if let Some((w, h)) = lage(&gop) {
                    let mut f = Flaeche::neu(w, h, DUNKEL);
                    male_karte(&mut f, lager, wort);
                    blite(&mut gop, &f);
                } else {
                    uefi::println!(
                        "Modell: Schirm zu klein fuer die Karte — Auswahl bleibt auf der Konsole."
                    );
                }
            }
        }

        // -------------------------------------------------------------- Nachweis

        /// Der Nachweis: Vorrat von der Scheibe, Auswahl durch dasselbe
        /// CLI-Gegenstueck wie die Karte, Store-Zeile im Protokoll.
        /// Rueckgabe: das gewaehlte Bild mit Namen und vollen Bytes —
        /// der KI-Dienst (M4-8) richtet seinen Redner daraus auf, ohne
        /// die Scheibe ein zweites Mal zu lesen.
        pub fn modell_nachweis(st: &mut SystemTable<Boot>) -> Option<(String, Vec<u8>)> {
            let (funde, warnungen) = platten_koepfe(st.boot_services());
            for w in warnungen {
                uefi::println!("Modell: {w}");
            }
            let lager = Lager::lesen(&funde, KOPF_MAX);
            for f in lager.abgelehnt() {
                uefi::println!("Modell: abgelehnt — {}", f.text());
            }
            // Uebung durch das CLI-Gegenstueck (§18): wenn das Lager ein
            // Bild traegt, setzt Ross es — per Befehlszeile, nicht per Gunst.
            let mut wahl = Auswahl::neu();
            let mut gewaehlt: Option<String> = None;
            if let Some(erstes) = lager.inventar().iter().find(|s| s.baumuster == BAUART) {
                gewaehlt = Some(erstes.name.clone());
                let zeile = format!("modell setzen {}", erstes.name);
                konsole_zeile(&lager, &mut wahl, &zeile);
            }
            // Store-Zeile im Protokoll (M4-6-Abnahme) — mit dem Auswahlwort.
            let wort = wahl.wort(&lager);
            uefi::println!(
                "Modell-Lager: {n} Modell(e), {a} abgelehnt — {wort}",
                n = lager.inventar().len(),
                a = lager.abgelehnt().len(),
            );
            // Und dasselbe Wort auf die Karte: ein String, zwei Medien —
            // aber nur, wo etwas zu waehlen steht. Eine Karte, die nichts
            // als die Absage traegt, uebermalte per Vollflaechen-Blt die
            // Bildbeweise dieses Bootes (Filmkarte, M3-5/M3-6); wo kein
            // Bild im Lager liegt, bleibt die Absage auf Konsole und
            // Protokoll — die Auswahl-Karte zeigt das Bild, wo eines da ist.
            if !lager.inventar().is_empty() {
                zeige_karte(st, &lager, &wort);
            }
            // Das gewaehlte Bild als Handreichung an den KI-Dienst (M4-8):
            // die vollen Bytes liegen langst im Speicher — der Dienst
            // braucht die Scheibe nicht ein zweites Mal.
            gewaehlt.and_then(|name| {
                let ende = format!("/{name}.gguf");
                funde
                    .into_iter()
                    .find(|(pfad, _)| pfad.ends_with(&ende))
                    .map(|(pfad, bytes)| {
                        uefi::println!(
                            "Modell: Bildbytes fuer den KI-Dienst — {pfad} ({} Bytes).",
                            bytes.len()
                        );
                        (name, bytes)
                    })
            })
        }
    }

    // — Ross Desktop (M3-3) —

    /// Ross' Desktop-Pfad: `rossdisplay` malt, `rossshell` entscheidet —
    /// hier docken sie zusammen: GOP als Leinwand, ConIn als Taste.
    /// Dieselbe Architektur wie die Treiber-Module: die Logik liegt in
    /// den host-geprueften Crates, hier wohnen nur Andock und Beweis.
    ///
    /// Der Beweis ist der Ruecklese-Guard (M2-Lektion: glauben ist keine
    /// Pruefung): nach jedem Blt holt `VideoToBuffer` die Pixel vom
    /// **echten** Framebuffer zurueck und verlangt Gold am richtigen Fleck
    /// — erst dann meldet der Desktop Stand.
    mod desktop {
        use super::{bild, vec, BltOp, BltPixel, BltRegion, GraphicsOutput};
        use alloc::string::String;
        use alloc::vec::Vec;
        use rossdisplay::{
            Farbe, Fenster, Flaeche, Köpfe, Stapel, DUNKEL, FOKUS, KOERPER, RAND, TEXT, TITEL_BAND,
        };
        use rosslib::{Class, Scope};
        use rossmod::{Role, User};
        use rossshell::{App, Entdecker, Huelle, Raster, Ziel};
        use uefi::prelude::*;
        use uefi::table::SystemTable;

        /// Budget für die echte Taste: 12 s — das Boot-Skript sendet sie
        /// per QMP; kommt keine, öffnet Ross das Startmenü als Vorstellung
        /// und sagt es ehrlich in der Meldung.
        const TASTEN_BUDGET_MS: u64 = 12_000;
        /// Poll-Abstand: stall in Mikrosekunden (10 ms = 10_000).
        const POLL: usize = 10_000;

        /// Flaeche -> BltPuffer: Ross' RGBA in das BGRX der Firmware.
        fn puffer(flaeche: &Flaeche) -> Vec<BltPixel> {
            let (w, h) = (flaeche.breite() as usize, flaeche.höhe() as usize);
            let mut buf = vec![BltPixel::new(0, 0, 0); w * h];
            for y in 0..h {
                for x in 0..w {
                    if let Some([r, g, b, _]) = flaeche.pixel(x as u32, y as u32) {
                        buf[y * w + x] = BltPixel::new(r, g, b);
                    }
                }
            }
            buf
        }

        /// Video -> Puffer: die Realitätsprobe — was der Framebuffer
        /// wirklich zeigt. Fehlerpfad benennt, warum; ein Panic nie.
        fn lese_zurueck(gop: &mut GraphicsOutput, w: usize, h: usize) -> Result<Vec<BltPixel>, ()> {
            let mut buf = vec![BltPixel::new(0, 0, 0); w * h];
            gop.blt(BltOp::VideoToBltBuffer {
                buffer: &mut buf,
                src: (0, 0),
                dest: BltRegion::Full,
                dims: (w, h),
            })
            .map_err(|_| ())?;
            Ok(buf)
        }

        fn pixel_ist(buf: &[BltPixel], w: usize, x: usize, y: usize, farbe: Farbe) -> bool {
            let idx = match y.checked_mul(w).and_then(|v| v.checked_add(x)) {
                Some(i) => i,
                None => return false,
            };
            buf.get(idx)
                .is_some_and(|p| p.red == farbe[0] && p.green == farbe[1] && p.blue == farbe[2])
        }

        /// Farbe -> dword 0x00RRGGBB, wie der Linearspeicher des
        /// Bildwerks liest (dieselbe Sitte wie `mod bild`).
        fn dwort(farbe: Farbe) -> u32 {
            u32::from(farbe[0]) << 16 | u32::from(farbe[1]) << 8 | u32::from(farbe[2])
        }

        fn app(name: &str, klasse: Class) -> App {
            App {
                name: name.into(),
                hersteller: "Ross".into(),
                klasse,
                scope: Scope::System,
                faehigkeiten: vec![String::from("datei.lesen")],
                icon_dabei: false,
                bereit: true,
            }
        }

        /// Die Gastkarte (M6-2b) wartet auf den Hotkey: F12 (UEFI-Scan
        /// 0x0016) — bewiesen geliefert. Die Strg-Codes (0xE01D rechts,
        /// 0x1D links) gelten auch, obwohl diese OVMF-Fassung Modifikatoren
        /// ueber ReadKeyStroke nicht liefert (Sondenlauf 2026-12-23): auf
        /// echter Hardware wirkt der Hotkey sofort mit. Welcher Scan
        /// wirklich ankam, sagt die Serienmeldung ehrlich. None beim
        /// Budgetablauf: ohne Taste bleibt die Karte unbewiesen.
        fn warte_auf_hotkey(st: &mut SystemTable<Boot>, budget_ms: u64) -> Option<u16> {
            use uefi::proto::console::text::{Key, ScanCode};
            let mut verstrichen: u64 = 0;
            loop {
                if let Ok(Some(Key::Special(code))) = st.stdin().read_key() {
                    if matches!(code, ScanCode(0x0016) | ScanCode(0xE01D) | ScanCode(0x1D)) {
                        return Some(code.0);
                    }
                }
                if verstrichen >= budget_ms {
                    return None;
                }
                st.boot_services().stall(POLL);
                verstrichen += POLL as u64 / 1000; // POLL ist Mikrosekunden
            }
        }

        pub fn desktop_beweis(st: &mut SystemTable<Boot>, zweit: Option<bild::Zweitkopf>) {
            // — Phase 1: erster Rahmen auf echtem Bildschirm —
            let bs = st.boot_services();
            let Ok(handle) = bs.get_handle_for_protocol::<GraphicsOutput>() else {
                uefi::println!("Desktop: kein Bildschirm — serieller Leitstand bleibt.");
                return;
            };
            // GOP exklusiv: dieselbe, in M0 bewiesene Regel wie beim
            // Splash-Banner — der Bildschirm ist hier Ross' Arbeitsgerät.
            let Ok(mut gop) = bs.open_protocol_exclusive::<GraphicsOutput>(handle) else {
                uefi::println!("Desktop: Bildschirm nicht oeffnbar — serieller Leitstand bleibt.");
                return;
            };
            let (w, h) = gop.current_mode_info().resolution();
            if w < 80 || h < 80 {
                uefi::println!("Desktop: Bildschirm zu klein ({w}x{h}) — kein Stapel.");
                return;
            }

            // Koepfe (M5-3): das Register kennt jeden bildhaften Ausgang.
            // GOP ist Kopf null; das geweckte Bildwerk (rossgpu) ist Kopf
            // eins, wenn `mod bild` es schalt. Der Stapel malt auf jeden
            // Kopf nur, was an ihm haengt.
            let mut köpfe = Köpfe::neu();
            if köpfe.anlegen(0, "GOP", w as u32, h as u32, 1).is_err() {
                uefi::println!("Desktop: Kopfannahme fehlgeschlagen — serieller Leitstand bleibt.");
                return;
            }
            if let Some(z) = &zweit {
                if köpfe
                    .anlegen(
                        1,
                        "rossgpu",
                        u32::from(z.rahmen.breite),
                        u32::from(z.rahmen.hoehe),
                        1,
                    )
                    .is_err()
                {
                    uefi::println!(
                        "Desktop: Zweitkopf-Anmeldung fehlgeschlagen — einkopfig weiter."
                    );
                }
            }
            let zwei_koepfe = köpfe.kopf(1).is_some();

            // Domäne: Sitzung + Apps + Startmenue-Regeln (rossshell).
            let Some(nutzer) = User::new("anna", Role::Admin).ok() else {
                uefi::println!("Desktop: Anmelde-Form invalid — kein Desktop.");
                return;
            };
            let mut huelle = Huelle::neu(Raster::neu(), Entdecker::neu(&["anna"]));
            huelle.anmelden(nutzer, Ziel::Desktop);
            for (name, klasse) in [
                ("speicher.ross", Class::System),
                ("ton.ross", Class::System),
                ("netz.ross", Class::System),
                // M7-3: das Spiel liegt als App im Startmenü — der
                // Launcher-Weg (`spiel starte game.raider`) startet es.
                ("spiel.raider", Class::Optional),
            ] {
                if huelle.installieren(app(name, klasse), Role::Admin).is_err() {
                    uefi::println!("Desktop: App-Aufnahme fehlgeschlagen — Boot kippt nicht.");
                }
            }

            // Rahmen: Fensterstapel (rossdisplay), erst malen dann bliten.
            // M5-3: jedes Fenster haengt an einem Kopf. Das Zweitkopf-
            // Fenster kommt zuerst, die Konsole zuletzt — der Fokus ist
            // das vorderste Fenster und bleibt auf Kopf null sichtbar (§21).
            let mut stapel = Stapel::neu();
            if zwei_koepfe {
                stapel
                    .öffnen(Fenster::auf_kopf(3, "Zweitkopf", 480, 400, 320, 180, 1))
                    .ok();
            }
            if stapel
                .öffnen(Fenster::auf_kopf(1, "Konsole", 40, 40, 240, 120, 0))
                .is_err()
            {
                uefi::println!("Desktop: Fensterannahme fehlgeschlagen — Boot kippt nicht.");
                return;
            }
            let mut flaeche = Flaeche::neu(w as u32, h as u32, DUNKEL);
            stapel.zeichne_grund(&mut flaeche);
            stapel.zeichne_fenster(&mut flaeche, Some(0), 1);
            let buf = puffer(&flaeche);
            if gop
                .blt(BltOp::BufferToVideo {
                    buffer: &buf,
                    src: BltRegion::Full,
                    dest: (0, 0),
                    dims: (w, h),
                })
                .is_err()
            {
                uefi::println!("Desktop: Blt verweigert — serieller Leitstand bleibt.");
                return;
            }
            // Ruecklese-Guard: der Goldring des fokussierten Fensters muss
            // im echten Framebuffer stehen — nicht im Wunschpuffer.
            let ankunft = match lese_zurueck(&mut gop, w, h) {
                Ok(zurueck) => pixel_ist(&zurueck, w, 40, 40, FOKUS),
                Err(_) => false,
            };
            if !ankunft {
                uefi::println!("Desktop: Goldring nicht zurueckgelesen — Blt kommt nicht an.");
                return;
            }
            let fokus_titel = stapel.fokussiert().map(|f| f.titel.as_str()).unwrap_or("?");
            uefi::println!(
                "Desktop (rossdisplay): {w}x{h} — Fensterstapel steht, Fokus '{fokus_titel}', Goldring bei (40,40) zurueckgelesen."
            );

            // Zweiter Kopf (M5-3): der Compositor malt auf das Bildwerk —
            // Tapete ist die Streifenfolge des gezeigten Puffers (die
            // Doppel-Puffer-Drehung aus M5-1b bleibt an den Sonden
            // sichtbar), darauf das Fenster "Zweitkopf". Guard: zwei
            // Pixel aus dem Linearspeicher zuruecklesen, nicht aus dem
            // Wunschpuffer — Koerperfarbe bei (640,550), grauer Ring bei
            // (480,400) (der Fokus liegt sichtbar auf Kopf null).
            if let Some(z) = zweit.filter(|_| zwei_koepfe) {
                let (bw, bh) = (u32::from(z.rahmen.breite), u32::from(z.rahmen.hoehe));
                let mut f2 = Flaeche::neu(bw, bh, DUNKEL);
                for i in 0..8u32 {
                    let x = (i * bw) / 8;
                    let kante = ((i + 1) * bw).div_ceil(8).max(x + 1);
                    let d = bild::streifen_farbe(z.puffer_gezeigt, x, bw);
                    let farbe: Farbe = [
                        ((d >> 16) & 0xff) as u8,
                        ((d >> 8) & 0xff) as u8,
                        (d & 0xff) as u8,
                        255,
                    ];
                    f2.rechteck(x, 0, kante - x, bh, farbe);
                }
                stapel.zeichne_fenster(&mut f2, Some(1), 1);
                unsafe {
                    let lfb = z.lfb_basis as *mut u8;
                    for y in 0..bh {
                        for x in 0..bw {
                            let Some(ort) = z.rahmen.zelle_adr(z.puffer_gezeigt, x, y) else {
                                continue;
                            };
                            if let Some([r, g, b, _]) = f2.pixel(x, y) {
                                core::ptr::write_volatile(
                                    lfb.add(ort).cast::<u32>(),
                                    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
                                );
                            }
                        }
                    }
                    let ankunft = match (
                        z.rahmen.zelle_adr(z.puffer_gezeigt, 640, 550),
                        z.rahmen.zelle_adr(z.puffer_gezeigt, 480, 400),
                    ) {
                        (Some(koerper), Some(ring)) => {
                            core::ptr::read_volatile(lfb.add(koerper).cast::<u32>())
                                == dwort(KOERPER)
                                && core::ptr::read_volatile(lfb.add(ring).cast::<u32>())
                                    == dwort(RAND)
                        }
                        _ => false,
                    };
                    if ankunft {
                        uefi::println!(
                            "Desktop zweiter Kopf (rossgpu): {bw}x{bh} — Stapel auf Streifen, Koerper und Ring zurueckgelesen."
                        );
                    } else {
                        uefi::println!(
                            "Desktop zweiter Kopf: Rueckleseguard schlug an — Kopf bleibt ungemalt."
                        );
                    }
                }
            }

            // — Phase 1b: Gast-Vollbildkarte (M6-2b) —
            // Der Beweis-Gast hat gemalt (72/72-Stichproben, Schacht 5);
            // die Karte liest das Gast-Fenster genau einmal aus und
            // streckt es naechstliegend bildschirmfuellend auf Kopf null
            // (§102). F12 zeigt die Karte, abermals F12 kehrt zum Desktop
            // zurueck — der Rueckweg bleibt am Desktop-Pixel beweisbar.
            // GOP vorher schliessen: die Taste braucht ConIn, die Karte
            // oeffnet den Bildschirm fuer jeden Blt neu.
            drop(gop);
            let gast_basis = super::vmx::gast_bild();
            if gast_basis != 0 {
                let (bw, bh) = (rosshyp::post::BILD_BREITE, rosshyp::post::BILD_HOEHE);
                // Ein Auslesezugriff pro Wort in den eigenen Puffer —
                // nach der Root kann der Gast nicht mehr schreiben, die
                // Kopie ist alles, was Ross je zeigen wird.
                let quelle = gast_basis as *const u32;
                let kopie: Vec<u32> = unsafe {
                    (0..bw * bh)
                        .map(|i| core::ptr::read_volatile(quelle.add(i)))
                        .collect()
                };
                // Bildschirmwort -> Bildwort, ganzzahlig naechstliegend.
                let streck =
                    |x: usize, y: usize| -> u32 { kopie[(y * bh) / h * bw + (x * bw) / w] };
                let farbe_des = |wort: u32| -> Farbe {
                    [
                        ((wort >> 16) & 0xff) as u8,
                        ((wort >> 8) & 0xff) as u8,
                        (wort & 0xff) as u8,
                        255,
                    ]
                };
                const KARTE_BUDGET_MS: u64 = 20_000;
                // Zweite Stichprobe: hoeher als die Konsole reicht, aber
                // noch auf jedem Bildschirm (der Kopf ist mind. 80x80).
                let stich_y = if h > 300 { 300 } else { h / 2 };
                match warte_auf_hotkey(st, KARTE_BUDGET_MS) {
                    None => uefi::println!(
                        "Gast-Vollbild: kein Hotkey (F12/Strg) im Budget — Karte unbewiesen."
                    ),
                    Some(scan) => {
                        // Karte zeigen — Guard: zwei Streifen an fester
                        // Stelle, zurueckgelesen aus dem echten Framebuffer.
                        let karte: Vec<BltPixel> = (0..h)
                            .flat_map(|y| {
                                (0..w).map(move |x| {
                                    let [r, g, b, _] = farbe_des(streck(x, y));
                                    BltPixel::new(r, g, b)
                                })
                            })
                            .collect();
                        let standsicher = match st
                            .boot_services()
                            .open_protocol_exclusive::<GraphicsOutput>(handle)
                        {
                            Ok(mut kopf) => {
                                let gelungen = kopf
                                    .blt(BltOp::BufferToVideo {
                                        buffer: &karte,
                                        src: BltRegion::Full,
                                        dest: (0, 0),
                                        dims: (w, h),
                                    })
                                    .is_ok();
                                match (gelungen, lese_zurueck(&mut kopf, w, h)) {
                                    (true, Ok(zurueck)) => {
                                        pixel_ist(&zurueck, w, 10, 10, farbe_des(streck(10, 10)))
                                            && pixel_ist(
                                                &zurueck,
                                                w,
                                                10,
                                                stich_y,
                                                farbe_des(streck(10, stich_y)),
                                            )
                                    }
                                    _ => false,
                                }
                            }
                            Err(_) => false,
                        };
                        if standsicher {
                            uefi::println!(
                                "Gast-Vollbild (rossdisplay): Karte {w}x{h} — Streifen bei (10,10) und (10,{stich_y}) zurueckgelesen, Hotkey-Scan 0x{scan:04X}."
                            );
                        } else {
                            uefi::println!(
                                "Gast-Vollbild: Rueckleseguard schlug an — Karte verworfen (Scan 0x{scan:04X})."
                            );
                        }
                        // Rueckweg: abermals die Taste, dann muss der
                        // Desktop wieder stehen — Guard ist der Goldring
                        // des Fokusfensters bei (40,40).
                        match warte_auf_hotkey(st, KARTE_BUDGET_MS) {
                            None => uefi::println!(
                                "Gast-Vollbild: kein zweiter Hotkey im Budget — Karte bleibt stehen."
                            ),
                            Some(rueck_scan) => {
                                let am_desktop = match st
                                    .boot_services()
                                    .open_protocol_exclusive::<GraphicsOutput>(handle)
                                {
                                        Ok(mut kopf) => {
                                            let gelungen = kopf
                                                .blt(BltOp::BufferToVideo {
                                                    buffer: &buf,
                                                    src: BltRegion::Full,
                                                    dest: (0, 0),
                                                    dims: (w, h),
                                                })
                                                .is_ok();
                                            match (gelungen, lese_zurueck(&mut kopf, w, h)) {
                                                (true, Ok(pixel)) => {
                                                    pixel_ist(&pixel, w, 40, 40, FOKUS)
                                                }
                                                _ => false,
                                            }
                                        }
                                        Err(_) => false,
                                    };
                                if am_desktop {
                                    uefi::println!(
                                        "Gast-Vollbild (rossdisplay): zurueck am Desktop — Goldring bei (40,40) wieder zurueckgelesen (Scan 0x{rueck_scan:04X})."
                                    );
                                } else {
                                    uefi::println!(
                                        "Gast-Vollbild: Rueckweg-Guard schlug an — Desktop nicht bestaetigt."
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // — Phase 2: die echte Taste (ConIn), bis Budget —
            // Der Bildschirm ist frei: Phase 1b hielt GOP nur fuer ihre
            // Blts offen; Phase 2 braucht nur ConIn.
            let mut taste_gesehen = false;
            let mut verstrichen: u64 = 0;
            while verstrichen < TASTEN_BUDGET_MS {
                if let Ok(Some(_)) = st.stdin().read_key() {
                    taste_gesehen = true;
                    break;
                }
                st.boot_services().stall(POLL);
                verstrichen += 10;
            }

            // — Phase 3: Startmenue aus der Domäne, Schlussbild —
            let punkte: Vec<String> = huelle
                .startmenue()
                .map(|liste| {
                    liste
                        .iter()
                        .map(|a| String::from(a.name.as_str()))
                        .collect()
                })
                .unwrap_or_default();
            let zahl = punkte.len();
            let (mx, my) = (8u32, 8u32);
            let (mb, mh) = (200u32, 72u32);
            stapel
                .öffnen(Fenster::auf_kopf(2, "Startmenue", mx, my, mb, mh, 0))
                .ok();
            stapel.zeichne_grund(&mut flaeche);
            stapel.zeichne_fenster(&mut flaeche, Some(0), 1);
            // Menuepunkte in den Koerper malen (rossgui-Baeume folgen M3-4).
            for (i, zeile) in punkte.iter().enumerate() {
                let y = my + TITEL_BAND + 2 + (i as u32) * 9;
                if y + 7 < my + mh {
                    flaeche.text(mx + 3, y, zeile, TEXT);
                }
            }
            let bs = st.boot_services();
            let Ok(handle) = bs.get_handle_for_protocol::<GraphicsOutput>() else {
                uefi::println!("Desktop: Bildschirm (Phase 3) verschwunden — Boot kippt nicht.");
                return;
            };
            let Ok(mut gop) = bs.open_protocol_exclusive::<GraphicsOutput>(handle) else {
                uefi::println!("Desktop: Bildschirm (Phase 3) nicht oeffnbar — Boot kippt nicht.");
                return;
            };
            let buf = puffer(&flaeche);
            if gop
                .blt(BltOp::BufferToVideo {
                    buffer: &buf,
                    src: BltRegion::Full,
                    dest: (0, 0),
                    dims: (w, h),
                })
                .is_err()
            {
                uefi::println!("Desktop: Menue-Blt verweigert — Boot kippt nicht.");
                return;
            }
            // Wieder der Guard: Goldring jetzt bei (8,8) (Menue vorn und
            // fokussiert). Die Konsole-Marke sitzt bei (40,159) — ihrem
            // unteren linken Eck: die obere Haelfte der Konsole liegt
            // unter dem Menue und wird korrekt von dessen Koerper
            // ueberdeckt, nur unten darf das verblasste Grau erscheinen.
            let sitz = match lese_zurueck(&mut gop, w, h) {
                Ok(zurueck) => {
                    pixel_ist(&zurueck, w, 8, 8, FOKUS) && pixel_ist(&zurueck, w, 40, 159, RAND)
                }
                Err(_) => false,
            };
            let ursprung = if taste_gesehen {
                "auf Tastendruck"
            } else {
                "Vorstellung ohne Taste"
            };
            if sitz {
                uefi::println!(
                    "Desktop: Startmenue offen — {zahl} Apps, Fokus gewandert (Goldring (8,8), Konsole bei (40,159) verblasst), {ursprung}."
                );
            } else {
                uefi::println!("Desktop: Menue-Beweis unvollstaendig — Rueckleseguard schlug an.");
            }
            // — Phase 4: Hotplug (M5-3) —
            // Das Register fuehrt die Ausgaenge fort: erst das Bildwerk,
            // dann der GOP. Die Stapel-Bergung holt jedes Fenster des
            // verlorenen Kopfes auf den groessten verbleibenden; ist der
            // letzte Kopf fort, gibt Ross die Sitzung ehrlich an die
            // Konsole zurueck (§18) — der Desktop endet, der Leitstand lebt.
            // Vor dem Schlussbild: diese Zeilen malen Firmware-Text in die
            // oberen Zeilen, der letzte Rahmen soll sauber bleiben.
            if köpfe.abmelden(1).is_ok() {
                let umzüge = stapel.bergen(&köpfe);
                uefi::println!(
                    "Desktop Hotplug: Kopf 'rossgpu' abgemeldet — {umzüge} Fenster geborgen."
                );
            }
            if köpfe.abmelden(0).is_ok() {
                stapel.bergen(&köpfe);
            }
            uefi::println!("Desktop: kein Kopf mehr — Rueckgabe an die Konsole (§18).");

            // Schlussbild: derselbe Puffer ein zweites Mal — die Status-
            // zeilen malte die Firmware ueber die oberen Zeilen; der letzte
            // Rahmen gehoert dem Desktop (darauf zielt der Screenshot).
            let _ = gop.blt(BltOp::BufferToVideo {
                buffer: &buf,
                src: BltRegion::Full,
                dest: (0, 0),
                dims: (w, h),
            });
        }
    }
}

// Host-Bau des Bins ist nur mit `--features efi` vorgesehen (required-features);
// dieser Zweig haelt das Package fuer Fremd-Targets trotzdem gueltig.
#[cfg(not(target_os = "uefi"))]
fn main() {}
