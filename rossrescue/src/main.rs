//! Ross Rescue (M3-8, §9): der autarke Mini-Build als zweites `.efi`.
//!
//! Rescue ist das **Werkzeug**, nicht das System: es haengt an der
//! Firmware-BlockIO, montiert das Hauptsystem **read-only** (§9) und kann
//! den Rettungsstand wieder einsetzen (Rollback auf den guten Slot) sowie
//! die Modulsperrliste zeigen. Alle Entscheidungen liegen in
//! `rossrecovery` — dieses Crate ist das duenne Andock, wie der Kernel das
//! fuer `rossinstall` auch tut (§18-Zwilling: Host-Logik, duestere
//! Andockstelle).
//!
//! Bedienung am echten Geraet (ConIn, Budget 60 s):
//! `r` Rollback auf den Rettungsstand · `s` Sperrliste zeigen ·
//! ESC, Enter nach Tat oder Budget-Ende: der Bau endet, die Firmware
//! faehrt fort.
//!
//! Signierung des Images (`.img`-Format, geschuetzter Firmware-Eintrag) ist
//! Gegenstand der Folgepakete (docs/10 M3-8b/c); dieser Build beweist den
//! Werkzeugweg auf echtem Medium.

#![no_std]
#![no_main]

extern crate alloc;

#[cfg(target_os = "uefi")]
mod efi {
    use rossblk::{gpt, plan, BlockDevice, BlockError, LBA_BYTES};
    use rosslib::Slot;
    use rossrecovery::sperren::SPERR_LBA_ABSTAND;
    use rossrecovery::{bericht, bestand, inventur, rollback, rollen_text, Sperren};
    use uefi::entry;
    use uefi::prelude::*;
    use uefi::proto::console::text::{Key, ScanCode};
    use uefi::proto::media::block::BlockIO;
    use uefi::table::boot::{BootServices, SearchType};
    use uefi::table::SystemTable;

    /// Poll-Raster und Wanduhr-Budget der Warteschleife — wie die
    /// Anschlagtafel: kausal warten, nie auf gut Glueck raten.
    const POLL: usize = 100_000; // 100 ms in 100-ns-Einheiten der Firmware
    const BUDGET_MS: u64 = 60_000;

    /// BlockIO der Firmware, als **schreibende** Ross-Scheibe — das
    /// Werkzeug darf Boot-Zustand und Sperrliste schreiben; das
    /// Hauptsystem oeffnet es trotzdem read-only (§9).
    struct UefiScheibe<'a> {
        io: &'a mut BlockIO,
        media_id: u32,
        bytes_per_lba: usize,
        lbas: u64,
    }

    impl<'a> UefiScheibe<'a> {
        fn neu(io: &'a mut BlockIO) -> Option<Self> {
            let (present, bytes, last, media_id) = {
                let media = io.media();
                (
                    media.is_media_present(),
                    media.block_size() as usize,
                    media.last_block(),
                    media.media_id(),
                )
            };
            if !present || bytes == 0 || last == u64::MAX {
                return None;
            }
            Some(UefiScheibe {
                io,
                media_id,
                bytes_per_lba: bytes,
                lbas: last + 1,
            })
        }
    }

    impl BlockDevice for UefiScheibe<'_> {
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
            self.io
                .read_blocks(self.media_id, first_lba, out)
                .map_err(|_| BlockError::Io)
        }

        fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
            if data.is_empty() || !data.len().is_multiple_of(self.bytes_per_lba) {
                return Err(BlockError::BadLength);
            }
            let n = (data.len() / self.bytes_per_lba) as u64;
            let ende = first_lba.checked_add(n).ok_or(BlockError::OutOfRange)?;
            if ende > self.lbas {
                return Err(BlockError::OutOfRange);
            }
            self.io
                .write_blocks(self.media_id, first_lba, data)
                .map_err(|_| BlockError::Io)
        }
    }

    fn slotbuchstabe(s: Slot) -> char {
        match s {
            Slot::A => 'A',
            Slot::B => 'B',
        }
    }

    /// Index des ersten BlockIO-Geraets mit Ross-Plan und State-Rolle.
    /// Auslassung statt Abbruch: ein einzelnes unoeffnbares Geraet darf
    /// die Suche nicht beenden.
    fn platte_finden(bs: &BootServices) -> Option<usize> {
        let handles = match bs.locate_handle_buffer(SearchType::from_proto::<BlockIO>()) {
            Ok(h) => h,
            Err(_) => {
                uefi::println!("Rescue: BlockIO-Protokoll nicht auffindbar.");
                return None;
            }
        };
        for (i, &handle) in handles.iter().enumerate() {
            let Ok(mut scoped) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                continue;
            };
            let Some(dev) = UefiScheibe::neu(&mut scoped) else {
                continue;
            };
            if dev.block_size() != LBA_BYTES {
                continue;
            }
            let Ok(tabelle) = gpt::parse(&dev) else {
                continue;
            };
            let Ok(layout) = plan::resolve(&tabelle) else {
                continue;
            };
            if layout.state.is_some() {
                return Some(i);
            }
        }
        None
    }

    /// Aufnahme, Inventar und die Taste — der ganze Rescue-Bogen auf
    /// einer Platte. Leihkonflikt-Falle (wie bei der Anschlagtafel):
    /// BlockIO-Leihgaben und `stdin()` streiten sich um `st` — deshalb
    /// endet jede Aufnahme-Leihgabe VOR der Schleife, und die Befehle
    /// holen sich das Geraet pro Anschlag neu.
    fn aufnahme(st: &mut SystemTable<Boot>, nr: usize) {
        let handle = {
            let bs = st.boot_services();
            let handles = match bs.locate_handle_buffer(SearchType::from_proto::<BlockIO>()) {
                Ok(h) => h,
                Err(_) => return,
            };
            let Some(&handle) = handles.get(nr) else {
                return;
            };
            handle
        };
        let b = {
            let bs = st.boot_services();
            let Ok(mut scoped) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                return;
            };
            let Some(dev) = UefiScheibe::neu(&mut scoped) else {
                return;
            };
            match bestand(&dev) {
                Ok(b) => b,
                Err(_) => {
                    uefi::println!("Rescue: Bestand fehlgeschlagen — Platte unplausibel.");
                    return;
                }
            }
        };
        uefi::println!("Rescue: Ross-Platte {nr} — {}.", rollen_text(&b));
        for zeile in bericht(&b).lines() {
            uefi::println!("Rescue: {zeile}");
        }
        {
            let bs = st.boot_services();
            let Ok(mut scoped) = bs.open_protocol_exclusive::<BlockIO>(handle) else {
                return;
            };
            let Some(dev) = UefiScheibe::neu(&mut scoped) else {
                return;
            };
            let aktiv_lba = match b.zustand {
                Some(z) => match z.aktiv {
                    Slot::A => b.root_a_erste_lba,
                    Slot::B => b.root_b_erste_lba,
                },
                None => b.root_a_erste_lba,
            };
            match inventur(&dev, aktiv_lba) {
                Ok(i) => {
                    uefi::println!(
                        "Rescue: Inventur (ro) — {} Dateien, {} Ordner.",
                        i.dateien,
                        i.ordner
                    );
                    for e in i.eintrage.iter().take(12) {
                        uefi::println!("Rescue:   {e}");
                    }
                    if i.eintrage.len() > 12 {
                        uefi::println!("Rescue:   ... ({} weiter)", i.eintrage.len() - 12);
                    }
                }
                Err(_) => uefi::println!("Rescue: aktiver Slot traegt kein Dateisystem."),
            }
        }
        // — Die Taste: r = Rollback, s = Sperrliste, ESC = Ende.
        uefi::println!("Rescue: r = Rollback, s = Sperrliste, ESC = Ende (Budget 60 s).");
        let mut verstrichen: u64 = 0;
        while verstrichen < BUDGET_MS {
            // Die Taste als Wert holen (Key ist Copy) — die Leihgabe an
            // `st` ist danach zurueck und das Geraet darf sie haben.
            let taste = match st.stdin().read_key() {
                Ok(Some(ev)) => Some(ev),
                _ => None,
            };
            let mut ende = false;
            if let Some(ev) = taste {
                match ev {
                    Key::Special(ScanCode::ESCAPE) => ende = true,
                    Key::Printable(c) => match char::from_u32(u16::from(c) as u32) {
                        Some('r') => {
                            let bs = st.boot_services();
                            if let Ok(mut scoped) = bs.open_protocol_exclusive::<BlockIO>(handle) {
                                if let Some(mut dev) = UefiScheibe::neu(&mut scoped) {
                                    let ziel = b.zustand.map_or(Slot::A, |z| z.gut);
                                    match rollback(&mut dev, b.state_erste_lba, ziel) {
                                        Ok(neu) => uefi::println!(
                                            "Rescue: Rollback auf {} — gut {} (Gen {}).",
                                            slotbuchstabe(neu.aktiv),
                                            slotbuchstabe(neu.gut),
                                            neu.generation
                                        ),
                                        Err(f) => uefi::println!(
                                            "Rescue: Rollback fehlgeschlagen — {f:?}."
                                        ),
                                    }
                                }
                            }
                            ende = true;
                        }
                        Some('s') => {
                            let bs = st.boot_services();
                            if let Ok(mut scoped) = bs.open_protocol_exclusive::<BlockIO>(handle) {
                                if let Some(dev) = UefiScheibe::neu(&mut scoped) {
                                    match b.state_erste_lba.checked_add(SPERR_LBA_ABSTAND) {
                                        Some(sperr_lba) => match Sperren::lies(&dev, sperr_lba) {
                                            Ok(Some(liste)) => {
                                                let namen = liste.namen().join(", ");
                                                uefi::println!(
                                                    "Rescue: Sperrliste — {} Modul(e): {namen}.",
                                                    liste.anzahl()
                                                );
                                            }
                                            Ok(None) => {
                                                uefi::println!("Rescue: Sperrliste: keine.")
                                            }
                                            Err(f) => uefi::println!(
                                                "Rescue: Sperrliste unlesbar — {f:?}."
                                            ),
                                        },
                                        None => {
                                            uefi::println!("Rescue: State-Anfang unplausibel.");
                                            ende = true;
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            if ende {
                break;
            }
            verstrichen += (POLL / 1000) as u64;
            st.boot_services().stall(POLL);
        }
        uefi::println!("Rescue: Mini-Build endet — die Firmware faehrt fort.");
    }

    /// Vom UEFI-Firmware-Loader aufgerufen — dasselbe Muster wie der Kernel.
    #[entry]
    fn efi_main(_image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
        let mut st = system_table;
        if uefi::helpers::init(&mut st).is_err() {
            return Status::UNSUPPORTED;
        }
        uefi::println!("Ross Rescue (M3-8) — Mini-Build als Eigenbau (GPL-3.0).");
        let Some(nr) = platte_finden(st.boot_services()) else {
            uefi::println!("Rescue: keine Ross-Platte gefunden — nichts zu retten.");
            uefi::println!("Rescue: Mini-Build endet — die Firmware faehrt fort.");
            return Status::SUCCESS;
        };
        aufnahme(&mut st, nr);
        Status::SUCCESS
    }
}
