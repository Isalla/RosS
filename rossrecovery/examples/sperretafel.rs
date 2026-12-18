//! Sperrtafel (M3-8c): die Modulsperrliste eines Plattenbildes von Hand.
//!
//! Derselbe Satz Bytes, den der Rescue-Bau auf dem echten Geraet liest
//! und schreibt — hier vom Host gelegt, damit der Boot-Beweis eine Liste
//! vorfindet, die kein Boot selbst hervorbringt (etwa die Simulation des
//! Falls „netz.e1000 hat das System gerissen"). Geschrieben wird durch
//! `rossrecovery::sperren` selbst, nicht durch eine zweite Implementie-
//! rung — das Bild bekommt exakt das Format, das der Mini-Build erwartet.
//!
//! Nutzung:
//!   cargo run --release -q -p rossrecovery --example sperretafel -- \
//!       <disk.img> --state-lba N (--sperren name,name | --lesen)
//!
//! Die State-LBA nennt der Plan (`rossinstall::STATE_ANFANG` beim
//! Installer-Layout: 24 582). Die Liste sitzt auf State-LBA + 2.

use rossblk::{BlockDevice, BlockError, LBA_BYTES};
use rossrecovery::sperren::{Sperren, SPERR_LBA_ABSTAND};
use std::io::{Read, Seek, SeekFrom, Write};

/// Eine Bilddatei als Scheibe — gelesen und geschrieben ueber Seek;
/// Grenzen hart geprueft wie beim Plattenbauer.
struct DateiScheibe {
    fh: std::fs::File,
    lbas: u64,
}

impl DateiScheibe {
    fn oeffne(weg: &str) -> std::io::Result<Self> {
        let fh = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(weg)?;
        let lbas = fh.metadata()?.len() / LBA_BYTES as u64;
        Ok(DateiScheibe { fh, lbas })
    }

    fn trag(&self, first_lba: u64, anzahl: u64) -> bool {
        anzahl > 0
            && first_lba
                .checked_add(anzahl)
                .is_some_and(|ende| ende <= self.lbas)
    }
}

impl BlockDevice for DateiScheibe {
    fn block_size(&self) -> usize {
        LBA_BYTES
    }

    fn block_count(&self) -> u64 {
        self.lbas
    }

    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        if out.is_empty() || !out.len().is_multiple_of(LBA_BYTES) {
            return Err(BlockError::BadLength);
        }
        if !self.trag(first_lba, out.len() as u64 / LBA_BYTES as u64) {
            return Err(BlockError::OutOfRange);
        }
        let mut f = &self.fh;
        f.seek(SeekFrom::Start(first_lba * LBA_BYTES as u64))
            .map_err(|_| BlockError::Io)?;
        f.read_exact(out).map_err(|_| BlockError::Io)
    }

    fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
        if data.is_empty() || !data.len().is_multiple_of(LBA_BYTES) {
            return Err(BlockError::BadLength);
        }
        if !self.trag(first_lba, data.len() as u64 / LBA_BYTES as u64) {
            return Err(BlockError::OutOfRange);
        }
        let mut f = &self.fh;
        f.seek(SeekFrom::Start(first_lba * LBA_BYTES as u64))
            .map_err(|_| BlockError::Io)?;
        f.write_all(data).map_err(|_| BlockError::Io)?;
        f.sync_all().map_err(|_| BlockError::Io)
    }
}

fn schalte(args: &[String], flag: &str) -> Option<String> {
    let pos = args.iter().position(|a| a == flag)?;
    args.get(pos + 1).cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0].starts_with("--") {
        eprintln!("nutzung: sperretafel <disk.img> --state-lba N (--sperren name,name | --lesen)");
        std::process::exit(2);
    }
    let weg = &args[0];
    let state_lba: u64 = schalte(&args, "--state-lba")
        .expect("--state-lba fehlt")
        .parse()
        .expect("--state-lba ist keine Zahl");
    let lba = state_lba
        .checked_add(SPERR_LBA_ABSTAND)
        .expect("State-LBA am Ende der Welt");
    let mut dev = DateiScheibe::oeffne(weg).expect("Bild nicht oeffnbar");

    if let Some(namen) = schalte(&args, "--sperren") {
        let mut liste = Sperren::lies(&dev, lba).ok().flatten().unwrap_or_default();
        for name in namen.split(',').filter(|n| !n.is_empty()) {
            liste
                .sperren(name)
                .unwrap_or_else(|f| panic!("sperren {name:?}: {f:?}"));
        }
        liste
            .schreibe(&mut dev, lba)
            .unwrap_or_else(|f| panic!("schreiben: {f:?}"));
        let nach = Sperren::lies(&dev, lba)
            .expect(" Ruecklesung")
            .expect("Liste nach Schreiben");
        assert_eq!(nach.anzahl(), liste.anzahl(), "Ruecklesung zahlt anders");
        println!(
            "Sperrliste geschrieben: {} Modul(e) @LBA {lba} — {}",
            nach.anzahl(),
            nach.namen().join(", ")
        );
    } else if args.iter().any(|a| a == "--lesen") {
        match Sperren::lies(&dev, lba).expect("lesen") {
            Some(liste) => println!(
                "Sperrliste @LBA {lba}: {} Modul(e) — {}",
                liste.anzahl(),
                liste.namen().join(", ")
            ),
            None => println!("Sperrliste @LBA {lba}: keine"),
        }
    } else {
        panic!("kein Modus — --sperren oder --lesen waehle");
    }
}
