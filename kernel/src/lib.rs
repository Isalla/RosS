//! Ross-Kernel-Skelett (M0/M2). Als `no_std`-Bibliothek ist die reine Logik
//! bereits auf dem HOST-Target baubar. Der `#![no_std] #![no_main]`-Einstieg +
//! Framebuffer (UEFI GOP) laufen; Interrupte + erster Userspace-Task folgen
//! (docs/TOOLCHAIN.md, Spec §13).

#![cfg_attr(not(test), no_std)]

extern crate alloc;

/// Untergrenze an RAM, damit der Desktop-Modus startet (KiB). Headless braucht weniger.
pub const MIN_DESKTOP_RAM_KIB: u64 = 16 * 1024;

/// Reicht der vorhandene RAM fuer den Desktop-Start?
pub fn desktop_boot_moeglich(ram_kib: u64) -> bool {
    ram_kib >= MIN_DESKTOP_RAM_KIB
}

/// Feuerprobe des Modul-Mechanismus auf dem echten Target: der UEFI-Kernel
/// ruft das beim Boot auf, der Hosttest ruft dieselbe Routine auf. Kein
/// Krypto hier (Signatur-Wege prueft rossmod auf dem Host) — dafuer laufen
/// Manifest-Strenge, Lifecycle, Broker-Andockung (§22), Update-Deskriptor,
/// Identitaeten-Scopes (§5) und der Mischer durch echten `no_std`-Code mit
/// `alloc` auf `x86_64-unknown-uefi`. Fund einer Abweichung: Boot meldet
/// sichtbar, statt still weiterzulaufen.
pub fn mechanism_selftest() -> Result<&'static str, &'static str> {
    use rosslib::Class;
    use rossmod::{
        ipc::{Broker, IpcError},
        lifecycle::{Event, Module, State},
        policy::AllowList,
    };

    // 1) Manifest: gueltig parst, unbekannter Schluessel wird verworfen.
    let m = rossmod::manifest::parse(
        "name = \"self.test\"\nversion = \"1.0.0\"\nclass = \"system\"\nabi = \"ross/1\"\n",
    )
    .map_err(|_| "manifest: parse")?;
    if m.class != Class::System {
        return Err("manifest: class");
    }
    if rossmod::manifest::parse(
        "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/1\"\nboese = \"1\"\n",
    )
    .is_ok()
    {
        return Err("manifest: Unbekannter Schluessel akzeptiert");
    }

    // 2) Lifecycle: Consent-Pflicht bis Enabled.
    let mut modul = Module::new(Class::Optional);
    modul
        .handle(Event::CheckOk)
        .map_err(|_| "lifecycle: check")?;
    if modul.state == State::Enabled {
        return Err("lifecycle: Enable ohne Consent");
    }
    modul
        .handle(Event::ConsentGranted)
        .map_err(|_| "lifecycle: consent")?;
    if modul.state != State::Enabled {
        return Err("lifecycle: state");
    }

    // 3) Broker: Andocken nur mit Capability — die §22-Regel auf dem Target.
    let liste = AllowList::new().allow(Class::Optional, &["audio", "display"]);
    let mut broker = Broker::new();
    let diene = broker.register(b"audio.ross", Class::System);
    let spiel = broker.register(b"game.raider", Class::Optional);
    let port = broker
        .offer(diene, b"audio.mix")
        .map_err(|_| "broker: offer")?;
    broker
        .offer(diene, b"fs.root")
        .map_err(|_| "broker: offer fs")?;
    if broker.dock(spiel, b"audio.mix", &liste).is_err() {
        return Err("broker: erlaubtes Dock verweigert");
    }
    if broker.dock(spiel, b"fs.root", &liste) != Err(IpcError::Denied) {
        return Err("broker: fs-Dock ohne Capability nicht gebremst");
    }
    broker.send(port, b"ping").map_err(|_| "broker: send")?;
    if broker.recv(port).map_err(|_| "broker: recv")?.as_slice() != b"ping" {
        return Err("broker: Nachricht veraendert");
    }

    // 4) Update-Deskriptor: strenge Parse lebt auf dem Target.
    let u =
        rossmod::update::parse_descriptor("target = \"kernel\"\nversion = \"0.2.0\"\nnonce = 1\n")
            .map_err(|_| "update: parse")?;
    if u.nonce != 1 {
        return Err("update: nonce");
    }

    // 5) Identitaeten (§5): Saves pro Nutzer, Traversierung unmeglich.
    let tree = rossmod::identity::Tree { root: "/ross" };
    let ana = rossmod::identity::User::new("ana", rossmod::identity::Role::Standard)
        .map_err(|_| "ident: user")?;
    if !tree
        .user_app(&ana, "game.raider")
        .ok_or("ident: user_app")?
        .contains("ana")
    {
        return Err("ident: user_app-Pfad");
    }
    if tree.shared_bin("../x").is_some() {
        return Err("ident: Pfad-Traversierung moeglich");
    }

    // 6) Mischer: ohne Capability kein Stream; Mischung saettigt nicht ueber.
    let mut mix = rossaudio::Mixer::new();
    if mix.dock(Class::Standard, &liste, rossaudio::Latency::Realtime)
        != Err(rossaudio::AudioError::Denied)
    {
        return Err("audio: Dock ohne Capability gewaehrt");
    }
    let stream = mix
        .dock(Class::Optional, &liste, rossaudio::Latency::Realtime)
        .map_err(|_| "audio: dock")?;
    mix.submit(stream, &[30_000, -30_000, 32_767, -32_768])
        .map_err(|_| "audio: submit")?;
    let mut ton = [0i16; 4];
    mix.pull(&mut ton);
    if ton[0] != 30_000 || ton[2] != 32_767 {
        return Err("audio: Mischung falsch");
    }

    Ok("manifest+lifecycle+broker+update+identitaeten+audio")
}

/// Feuerprobe der Blockebene auf dem echten Target: eine kleine GPT wird im
/// Speicher gebaut, streng zurueckgelesen, den Ross-Rollen zugeordnet (§8:
/// aktiver Slot = System, inaktiver = Update-Ziel) und die Read-only-Root
/// auf Schreibabweisung geprueft. Kein einziger Treiber noetig — reine
/// `no_std`-Logik, dieselbe Routine im Host-Test.
pub fn storage_selftest() -> Result<&'static str, &'static str> {
    use rossblk::gpt::{self, PartSpec};
    use rossblk::{plan, BlockDevice, BlockError, Guid, ImageDisk};

    // 22 LBAs: Eintragsbereich LBA 2, nutzbar 6..=19, Sicherung 20, Sicherungsheader 21.
    let mut disk = [0u8; 22 * 512];
    let teile = [
        PartSpec {
            type_guid: plan::T_ROOT_A,
            guid: Guid(*b"ROSS-part-A\0\0\0\0\0"),
            first_lba: 6,
            last_lba: 9,
            attrs: 0,
            name: "ross-root-a",
        },
        PartSpec {
            type_guid: plan::T_ROOT_B,
            guid: Guid(*b"ROSS-part-B\0\0\0\0\0"),
            first_lba: 10,
            last_lba: 13,
            attrs: 0,
            name: "ross-root-b",
        },
        PartSpec {
            type_guid: plan::T_SCRATCH,
            guid: Guid(*b"ROSS-scr\0\0\0\0\0\0\0\0"),
            first_lba: 14,
            last_lba: 19,
            attrs: 0,
            name: "ross-scratch",
        },
    ];
    gpt::build(&mut disk, &teile, Guid(*b"ROSS-test\0\0\0\0\0\0\0")).map_err(|_| "gpt: build")?;
    let layout = {
        let dev = ImageDisk::new(&disk).ok_or("bild: groesse")?;
        let tabelle = gpt::parse(&dev).map_err(|_| "gpt: parse")?;
        plan::resolve(&tabelle).map_err(|_| "plan: resolve")?
    };
    if !(layout.root_a.first_lba == 6 && layout.root_b.first_lba == 10) {
        return Err("plan: Root-Ranges");
    }

    // §8 auf echter Logik: aktiver Slot bestimmt das System, Ziel des
    // Hintergrund-Updates ist immer der inaktive.
    let bootset = rosslib::Bootset {
        active: rosslib::Slot::B,
        good: rosslib::Slot::A,
    };
    if layout.system_fuer(&bootset).first_lba != 10 {
        return Err("plan: Slot-Zuordnung");
    }
    if layout.update_ziel(&bootset).first_lba != 6 {
        return Err("plan: Update-Ziel");
    }

    // Ein korrumpiertes Eintragsbyte muss an der CRC scheitern — der Parser
    // darf niemals Inhalt vertrauen, ehe die Pruefung spricht.
    disk[2 * 512 + 16] ^= 0xFF;
    if gpt::parse(&ImageDisk::new(&disk).ok_or("bild")?).is_ok() {
        return Err("gpt: korrumpierte Eintraege akzeptiert");
    }

    // Read-only-Root (§8): das gemietete Bild weist Schreibzugriff zurueck.
    let mut dev = ImageDisk::new(&disk).ok_or("bild")?;
    let puffer = [0u8; 512];
    if dev.write_blocks(6, &puffer) != Err(BlockError::ReadOnly) {
        return Err("root: Schreibzugriff aufs Read-only-Bild");
    }

    // §7 Speicherschonung: Kompression wirkt, der Pool haelt sein Budget,
    // und die Scratch-Slots speichern pruefbar — bei jedem Boot geleert.
    {
        use alloc::vec;
        use rosszram::lz77;
        use rosszram::pool::{Config, Zram};
        use rosszram::scratch::{Scratch, SlotState, PAGE_BYTES};

        let mut seite = [0u8; PAGE_BYTES];
        for (i, b) in seite.iter_mut().enumerate() {
            *b = b"ROSS"[i % 4];
        }
        let mut rahmen = [0u8; PAGE_BYTES];
        let n = lz77::encode(&seite, &mut rahmen).ok_or("zram: encode")?;
        if n >= PAGE_BYTES / 4 {
            return Err("zram: Kompression wirkt nicht");
        }
        let mut zurueck = [0u8; PAGE_BYTES];
        if lz77::decode(&rahmen[..n], &mut zurueck).map_err(|_| "zram: decode")? != PAGE_BYTES {
            return Err("zram: Laenge");
        }
        if zurueck != seite {
            return Err("zram: Runde nicht dicht");
        }

        let mut pool = Zram::new(Config {
            budget_bytes: 8 * PAGE_BYTES,
            max_pages: 8,
        });
        pool.store(3, &seite).map_err(|_| "zram: store")?;
        zurueck = [0u8; PAGE_BYTES];
        pool.load(3, &mut zurueck).map_err(|_| "zram: load")?;
        if zurueck != seite {
            return Err("zram: Pool-Runde nicht dicht");
        }
        if !pool.forget(3) || pool.load(3, &mut zurueck) != Err(rosszram::pool::PoolError::Empty) {
            return Err("zram: forget wirkungslos");
        }

        /// Beschreibbares Pruef-Geraet: Scratch darf kein Read-only-Bild sein.
        struct PruefDisk(vec::Vec<u8>);
        impl rossblk::BlockDevice for PruefDisk {
            fn block_size(&self) -> usize {
                512
            }
            fn block_count(&self) -> u64 {
                (self.0.len() / 512) as u64
            }
            fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
                let a = first_lba as usize * 512;
                if out.is_empty() || !out.len().is_multiple_of(512) || a + out.len() > self.0.len()
                {
                    return Err(BlockError::OutOfRange);
                }
                out.copy_from_slice(&self.0[a..a + out.len()]);
                Ok(())
            }
            fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
                let a = first_lba as usize * 512;
                if data.is_empty()
                    || !data.len().is_multiple_of(512)
                    || a + data.len() > self.0.len()
                {
                    return Err(BlockError::OutOfRange);
                }
                self.0[a..a + data.len()].copy_from_slice(data);
                Ok(())
            }
        }

        let ger = PruefDisk(vec![0u8; 256 * 1024]);
        let mut feld = Scratch::mount(ger, 0, 16).map_err(|_| "scratch: mount")?;
        if feld.generation() != 1 {
            return Err("scratch: erste Generation");
        }
        if feld.write_page(5, &seite).map_err(|_| "scratch: write")? != SlotState::Compressed {
            return Err("scratch: nicht komprimiert");
        }
        zurueck = [0u8; PAGE_BYTES];
        if feld
            .read_page(5, &mut zurueck)
            .map_err(|_| "scratch: read")?
            != Some(SlotState::Compressed)
            || zurueck != seite
        {
            return Err("scratch: Runde nicht dicht");
        }
        // §7: bei jedem Boot geleert — ein zweites Mount findet frei vor.
        let ger = feld.into_device();
        let feld2 = Scratch::mount(ger, 0, 16).map_err(|_| "scratch: remount")?;
        if feld2.generation() != 2 {
            return Err("scratch: Generation erbt nicht");
        }
        if feld2
            .read_page(5, &mut zurueck)
            .map_err(|_| "scratch: leer-lesbar")?
            .is_some()
        {
            return Err("scratch: Boot-Leerung fehlt");
        }
    }

    // §13/M2-7 Btrfs-Lesefundament: das goldene Bild (von scripts/mkbtrfs.py,
    // einer unabhaengigen Zweit-Implementierung) durch den Read-only-Leser.
    // Mount, Verzeichnis, Inline-Datei, datenpruefsummen-gedeckte REG-Datei
    // und ein Fehlerpfad — jeder Fehlschlag benannt.
    {
        use rossbtrfs::{Art, Btrfs, BtrfsError};

        /// Read-only-RAM-Scheibe fuer das eingebettete Goldbild.
        struct GoldBild(&'static [u8]);
        impl BlockDevice for GoldBild {
            fn block_size(&self) -> usize {
                512
            }
            fn block_count(&self) -> u64 {
                (self.0.len() / 512) as u64
            }
            fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
                let a = first_lba as usize * 512;
                if out.is_empty() || !out.len().is_multiple_of(512) || a + out.len() > self.0.len()
                {
                    return Err(BlockError::OutOfRange);
                }
                out.copy_from_slice(&self.0[a..a + out.len()]);
                Ok(())
            }
        }

        const GOLD: &[u8] = include_bytes!("../../rossbtrfs/testfixtures/btrfs_gold.img");
        let fs = Btrfs::oeffnen(GoldBild(GOLD), 0).map_err(|_| "btrfs: mount")?;
        if fs.superblock().label != b"ROSS-TEST" || fs.chunk_anzahl() != 3 {
            return Err("btrfs: Superblock");
        }
        let eintraege = fs.liste("/").map_err(|_| "btrfs: liste")?;
        if eintraege.len() != 10 {
            return Err("btrfs: Wurzeleintraege");
        }
        if !eintraege
            .iter()
            .any(|e| e.name == b"daten.bin" && e.art == Art::Datei && e.groesse == 4096)
        {
            return Err("btrfs: daten.bin");
        }
        // M3-7: login.wav wohnt als mehrsektriges REG-Extent — der einzige
        // Dateipfad im Bild, der den vollen csum-geprueften Scheibenweg geht.
        if !eintraege
            .iter()
            .any(|e| e.name == b"login.wav" && e.art == Art::Datei && e.groesse == 1_843_244)
        {
            return Err("btrfs: login.wav");
        }
        let mut text = [0u8; 32];
        let n = fs
            .lies_datei("/hallo.txt", &mut text)
            .map_err(|_| "btrfs: inline")?;
        if &text[..n] != b"Hallo Ross!\n" {
            return Err("btrfs: Inline-Inhalt");
        }
        let mut block = [0u8; 4096];
        let n = fs
            .lies_datei("/daten.bin", &mut block)
            .map_err(|_| "btrfs: reg")?;
        if n != 4096 {
            return Err("btrfs: REG-Laenge");
        }
        // Inhalt hinter der gelesenen Datenpruefsumme: Muster muss sitzen.
        if block
            .iter()
            .enumerate()
            .any(|(i, &b)| b != ((i * 7 + 13) % 251) as u8)
        {
            return Err("btrfs: REG-Muster");
        }
        if fs.lies_datei("/fehlt", &mut block) != Err(BtrfsError::PfadNichtGefunden) {
            return Err("btrfs: fehlender Pfad akzeptiert");
        }
        // M3-7: der Greeting-Klang liegt als mehrsektriges REG-Extent —
        // der einzige Pfad im Bild, der alle 451 Sektoren einzeln gegen
        // die Pruefsummensteine antreten laesst. 1,8 MB voller csum-Blick.
        let mut klang = alloc::vec![0u8; 1_843_244];
        let n = fs
            .lies_datei("/login.wav", &mut klang)
            .map_err(|_| "btrfs: login.wav")?;
        if n != 1_843_244 || &klang[..4] != b"RIFF" || &klang[8..12] != b"WAVE" {
            return Err("btrfs: login.wav Inhalt");
        }
        // M3-5 Medienkette: der Inline-Ton muss Leser, Decoder und Spieler
        // auch im eingebetteten Bild ueberstehen — wer hier keinen Ton
        // rekonstruiert, hat am DMA-Pfad nichts zu suchen.
        let mut ton = [0u8; 8192];
        let n = fs
            .lies_datei("/ton.wav", &mut ton)
            .map_err(|_| "btrfs: ton.wav")?;
        let stueck = rossmedia::dekodieren(&ton[..n]).map_err(|_| "media: dekodieren")?;
        if (stueck.rate, stueck.kanale, stueck.rahmen_zahl()) != (8000, 1, 2000) {
            return Err("media: Kopf");
        }
        if stueck.spitze() < 7000 || stueck.spitze() > 8000 {
            return Err("media: Spitze");
        }
        let mut sp = rossmedia::Spieler::neu(&stueck);
        let mut gesamt = 0usize;
        while sp.naechster().is_some() {
            gesamt += 1;
            if gesamt > 4000 {
                return Err("media: Spieler endlos");
            }
        }
        if gesamt != 2000 || !sp.ist_fertig() {
            return Err("media: Spielerzahl");
        }
        // M3-6 Filmkette: die drei JPEG-Blenden müssen sich lesen,
        // dekodieren und im Takt stellen lassen — Bewegung inklusive.
        let mut blenden: [alloc::vec::Vec<u8>; 3] = [
            alloc::vec![0u8; 4096],
            alloc::vec![0u8; 4096],
            alloc::vec![0u8; 4096],
        ];
        let mut groessen = [0usize; 3];
        for i in 0..3 {
            let pfad = match i {
                0 => "/film-0.jpg",
                1 => "/film-1.jpg",
                _ => "/film-2.jpg",
            };
            let n = fs
                .lies_datei(pfad, &mut blenden[i])
                .map_err(|_| "btrfs: film.jpg")?;
            if n == 0 || n > 4096 {
                return Err("btrfs: film-laenge");
            }
            groessen[i] = n;
        }
        let bilder: [rossvideo::Bild; 3] = [
            rossvideo::dekodieren(&blenden[0][..groessen[0]]).map_err(|_| "video: dekodieren 0")?,
            rossvideo::dekodieren(&blenden[1][..groessen[1]]).map_err(|_| "video: dekodieren 1")?,
            rossvideo::dekodieren(&blenden[2][..groessen[2]]).map_err(|_| "video: dekodieren 2")?,
        ];
        if bilder.iter().any(|b| (b.breite, b.hoehe) != (64, 48)) {
            return Err("video: Bildkopf");
        }
        if bilder[0].unterschied(&bilder[2]).unwrap_or(0) <= 20 {
            return Err("video: keine Bewegung");
        }
        // Takt: bei 8000 Hz und 10 Blenden/s wechselt die Blende alle
        // 800 Proben; die letzte bleibt stehen, 2000 Proben sind fertig.
        let takt = rossvideo::Takt::neu(stueck.rate, 10, 3).ok_or("video: takt")?;
        if takt.schritt() != 800 {
            return Err("video: schritt");
        }
        if takt.rahmen(0) != 0
            || takt.rahmen(799) != 0
            || takt.rahmen(800) != 1
            || takt.rahmen(2000) != 2
        {
            return Err("video: blendengrenze");
        }
        if !takt.fertig(2400) || takt.fertig(2399) {
            return Err("video: filmende");
        }
    }

    Ok("gpt+slot-plan+read-only-root+zram+scratch+btrfs")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kleiner_ram_reicht_nicht_fuer_desktop() {
        assert!(!desktop_boot_moeglich(MIN_DESKTOP_RAM_KIB - 1));
    }

    #[test]
    fn genugender_ram_reicht() {
        assert!(desktop_boot_moeglich(MIN_DESKTOP_RAM_KIB));
        assert!(desktop_boot_moeglich(1_048_576)); // 1 GiB
    }

    #[test]
    fn mechanismus_selbsttest_gruen() {
        assert_eq!(
            mechanism_selftest(),
            Ok("manifest+lifecycle+broker+update+identitaeten+audio")
        );
    }

    #[test]
    fn speicher_selbsttest_gruen() {
        assert_eq!(
            storage_selftest(),
            Ok("gpt+slot-plan+read-only-root+zram+scratch+btrfs")
        );
    }
}
