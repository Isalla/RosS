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
        // Realitaetsanschluss: die BlockIO-Geraete der Firmware durch die
        // echte rossblk-Ebene lesen — wer seine Platten nicht kennt, bootet
        // kein Systembild. Fund wie Nicht-Fund werden gemeldet; beides ist
        // fuer diesen Boot-Zustand okay (die ESP ist ein nacktes FAT-Volumen,
        // eine Ross-Platte traegt Root A/B + Scratch).
        disks::platten_suche(st.boot_services());
        uefi::println!("Als Nächstes: Interrupts, erster Task.");

        // Der Bildschirm-Banner kommt zum Schluss: jeder spaetere println!
        // wuerde zurueck ins Firmware-Textkonsolen-Rendering zeichnen und die
        // gemalten Pixel wieder ueberschreiben.
        if splash::banner(&st, mechanismus_ok, speicher_ok).is_err() {
            uefi::println!("GOP: kein zeichenbarer Bildschirm — serieller Leitstand bleibt.");
        }

        // M0 steht bewusst hier: kein Reboot, kein Panic. Der Scheduler-Rahmen
        // (M1) wird spaeter an dieser Stelle aufgespannt; stall() haelt die
        // Firmware-aetige Kontrolle, ohne die CPU heiss zu drehen.
        loop {
            st.boot_services().stall(1_000_000);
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
        use rossblk::probe;
        use rossblk::{gpt, plan, BlockDevice, BlockError};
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

            pub fn groesse_mb(&self) -> u64 {
                self.lbas.saturating_mul(self.bytes_per_lba as u64) / 1_048_576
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
                match gpt::parse(&dev) {
                    Ok(tabelle) => match plan::resolve(&tabelle) {
                        Ok(layout) => uefi::println!(
                            "Speicher-Suche: Disk {i}: {} MB — Ross-Layout (Root A ab LBA {}, Root B ab LBA {}, Scratch ab LBA {}).",
                            dev.groesse_mb(),
                            layout.root_a.first_lba,
                            layout.root_b.first_lba,
                            layout.scratch.first_lba
                        ),
                        Err(grund) => {
                            uefi::println!(
                                "Speicher-Suche: Disk {i}: {} MB — GPT ohne Ross-Rollen ({:?}).",
                                dev.groesse_mb(),
                                grund
                            );
                            benenne_partitionen(&dev, &tabelle);
                        }
                    },
                    Err(grund) => {
                        // Kein GPT: immerhin den Platteninhalt benennen
                        // (z.B. nacktes FAT-ESP oder eine MBR-Datenplatte).
                        let inhalt = match dev.block_count().checked_sub(1) {
                            Some(letzter) => probe::fs_typ(&dev, 0, letzter),
                            None => probe::Fs::Unknown,
                        };
                        uefi::println!(
                            "Speicher-Suche: Disk {i}: {} MB — keine Ross-GPT ({:?}, Inhalt: {}).",
                            dev.groesse_mb(),
                            grund,
                            inhalt.name()
                        );
                    }
                }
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
}

// Host-Bau des Bins ist nur mit `--features efi` vorgesehen (required-features);
// dieser Zweig haelt das Package fuer Fremd-Targets trotzdem gueltig.
#[cfg(not(target_os = "uefi"))]
fn main() {}
