//! Plattenbauer (M3-7d): der Installer-Weg als Host-Werkzeug.
//!
//! Leere Bilddatei rein, fertig installierte Ross-Platte raus — und zwar
//! ueber **denselben Weg, den die Ersteinrichtung geht**: `Fluss` mit den
//! fuenf Schritten (Scheibe → Admin → Weitere → Zeit/Land → Ziel), dann
//! `ausfuehren`, das Layout schreiben und die Konten haerten. Kein
//! Nachbauen des Layouts in Skript-Logik, keine zweite Wahrheit.
//!
//! Das Ergebnis ist die Zielplatte des Boot-Beweises: QEMU bootet sie, der
//! Kernel findet das Kontentop auf der State-Partition und laesst sich
//! damit anmelden.
//!
//! Nutzung:
//!   cargo run --release -q -p rossinstall --example plattenbauer -- \
//!       <aus.img> --groesse 32 --bild <btrfs.img> \
//!       --admin anna/sicher-geheim [--nutzer bob/standard/klein-1234] \
//!       [--depot depot.bin] [--guid <32 hex>] [--salzquelle text]
//!
//! Rollen im `--nutzer`-Feld: `admin` oder `standard`.

use rossblk::{BlockDevice, BlockError, Guid};
use rossinstall::fluss::{Fluss, ScheibeInfo};
use rossinstall::nutzer::{Kontentop, KONTO_LBA_ABSTAND};
use rossmod::Role;
use rossshell::sitzung::Ziel;
use std::io::{Read, Seek, SeekFrom, Write};

const LBA: u64 = 512;

/// Eine Bilddatei als beschreibbare Scheibe: LBA-Zugriff ueber Seek und
/// Read/Write, Grenzen hart geprueft — beim Schreiben waechst du nicht.
struct DateiScheibe {
    fh: std::fs::File,
    lbas: u64,
}

impl DateiScheibe {
    fn oeffne(weg: &str, groesse_lbas: u64) -> std::io::Result<Self> {
        let fh = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(weg)?;
        fh.set_len(groesse_lbas * LBA)?;
        Ok(DateiScheibe {
            fh,
            lbas: groesse_lbas,
        })
    }

    /// Bereichspruefung fuer beide Richtungen: `checked_add`, weil ein
    /// first_lba nahe u64::MAX sonst als kleiner Anfang durchgeht.
    fn trag(&self, first_lba: u64, anzahl: u64) -> bool {
        anzahl > 0
            && first_lba
                .checked_add(anzahl)
                .is_some_and(|ende| ende <= self.lbas)
    }
}

impl BlockDevice for DateiScheibe {
    fn block_size(&self) -> usize {
        LBA as usize
    }

    fn block_count(&self) -> u64 {
        self.lbas
    }

    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        if out.is_empty() || !out.len().is_multiple_of(LBA as usize) {
            return Err(BlockError::BadLength);
        }
        if !self.trag(first_lba, out.len() as u64 / LBA) {
            return Err(BlockError::OutOfRange);
        }
        let mut f = &self.fh;
        f.seek(SeekFrom::Start(first_lba * LBA))
            .map_err(|_| BlockError::Io)?;
        f.read_exact(out).map_err(|_| BlockError::Io)
    }

    fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
        if data.is_empty() || !data.len().is_multiple_of(LBA as usize) {
            return Err(BlockError::BadLength);
        }
        if !self.trag(first_lba, data.len() as u64 / LBA) {
            return Err(BlockError::OutOfRange);
        }
        let mut f = &self.fh;
        f.seek(SeekFrom::Start(first_lba * LBA))
            .map_err(|_| BlockError::Io)?;
        f.write_all(data).map_err(|_| BlockError::Io)
    }
}

/// Die Platten-GUID: ohne Angabe eine feste, bestimmte — der Installer
/// waehlt nie aus dem Zufall (Doktrin aus `rossinstall`), und Null ist als
/// GUID unzulässig.
fn guid_aus(hex: &str) -> Result<Guid, String> {
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("--guid braucht 32 Hex-Zeichen, fand {hex}"));
    }
    let mut bytes = [0u8; 16];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    if bytes.iter().all(|&x| x == 0) {
        return Err("die Platten-GUID darf nicht Null sein".to_string());
    }
    Ok(Guid(bytes))
}

/// `<name>/<rolle>/<kennwort>` — fehlt die Rolle, gilt `rolle_fehlt`.
/// So ist `--admin anna/geheim` kurz (Rolle Admin) und `--nutzer
/// bob/standard/geheim` vollstaendig.
fn nutzer_lesen(feld: &str, rolle_fehlt: Role) -> Result<(String, Role, String), String> {
    // splitn(3): das Kennwort darf Schraegstriche enthalten — nur die
    // ersten beiden Felder sind Name und Rolle.
    let teile: Vec<&str> = feld.splitn(3, '/').collect();
    let (name, rolle, pw) = match teile.len() {
        2 => (teile[0], rolle_fehlt, teile[1]),
        3 => {
            let rolle = match teile[1].to_ascii_lowercase().as_str() {
                "admin" => Role::Admin,
                "standard" => Role::Standard,
                anderes => return Err(format!("unbekannte Rolle '{anderes}' (admin|standard)")),
            };
            (teile[0], rolle, teile[2])
        }
        _ => {
            return Err(format!(
                "Feld '<name>/<rolle>/<kennwort>' erwartet, fand: {feld}"
            ))
        }
    };
    if name.is_empty() || pw.is_empty() {
        return Err(format!("Name und Kennwort dürfen nicht leer sein: {feld}"));
    }
    Ok((name.to_string(), rolle, pw.to_string()))
}

fn haupt() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--hilfe" || args[0] == "-h" {
        return Err(
            "nutzung: plattenbauer <aus.img> --groesse <MiB> --bild <btrfs.img> \
             --admin <name>/<kennwort> [--nutzer <name>/<rolle>/<kennwort>] \
             [--depot <bin>] [--guid <32 hex>] [--salzquelle <text>]"
                .to_string(),
        );
    }
    let aus = args[0].clone();
    let mut groesse: Option<u64> = None;
    let mut bild: Option<String> = None;
    let mut depot: Option<String> = None;
    let mut admin: Option<(String, String)> = None;
    let mut weitere: Vec<(String, Role, String)> = Vec::new();
    let mut guid = Guid(*b"ROSS-platte\0\0\0\0\0");
    let mut salzquelle = b"ross-plattenbauer".to_vec();

    let mut i = 1;
    while i < args.len() {
        let schalter = args[i].clone();
        let wert = || -> Result<String, String> {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{schalter} braucht einen Wert"))
        };
        match schalter.as_str() {
            "--groesse" => {
                let v = wert()?;
                groesse = Some(v.parse::<u64>().map_err(|e| format!("--groesse: {e}"))?);
            }
            "--bild" => bild = Some(wert()?),
            "--depot" => depot = Some(wert()?),
            "--guid" => guid = guid_aus(&wert()?)?,
            "--salzquelle" => salzquelle = wert()?.into_bytes(),
            "--admin" => {
                let v = wert()?;
                // `--admin anna/geheim` — fehlt die Rolle, ist sie Admin.
                let (name, _, pw) = nutzer_lesen(&v, Role::Admin)?;
                admin = Some((name, pw));
            }
            "--nutzer" => weitere.push(nutzer_lesen(&wert()?, Role::Standard)?),
            anderes => return Err(format!("unbekannter Schalter: {anderes}")),
        }
        i += 2;
    }

    let groesse = groesse.ok_or("--groesse <MiB> fehlt")?;
    let bild_weg = bild.ok_or("--bild <btrfs.img> fehlt")?;
    let (admin_name, admin_pw) = admin.ok_or("--admin <name>/<kennwort> fehlt")?;
    let system = std::fs::read(&bild_weg).map_err(|e| format!("bild {bild_weg}: {e}"))?;
    if system.is_empty() || !system.len().is_multiple_of(LBA as usize) {
        return Err(format!(
            "bild {bild_weg} ist {} B — die Laenge muss ein Vielfaches von 512 sein",
            system.len()
        ));
    }
    let depot_daten = match &depot {
        Some(weg) => Some(std::fs::read(weg).map_err(|e| format!("depot {weg}: {e}"))?),
        None => None,
    };

    let mut scheibe = DateiScheibe::oeffne(&aus, groesse * (1024 * 1024 / LBA))
        .map_err(|e| format!("{aus}: {e}"))?;

    // — Der gefuehrte Flow, Schritt fuer Schritt, wie die Ersteinrichtung.
    let mut fluss = Fluss::neu();
    fluss
        .biete_scheiben(vec![ScheibeInfo {
            lbas: scheibe.block_count(),
            betrieb: false,
            name: aus.clone(),
        }])
        .map_err(|e| format!("angebot: {e:?}"))?;
    fluss
        .waehle_scheibe(0, true)
        .map_err(|e| format!("scheibe: {e:?}"))?;
    fluss
        .setze_admin(&admin_name, &admin_pw, &admin_pw)
        .map_err(|e| format!("admin: {e:?}"))?;
    for (name, rolle, pw) in &weitere {
        fluss
            .weiterer_nutzer(name, *rolle, pw)
            .map_err(|e| format!("nutzer {name}: {e:?}"))?;
    }
    fluss
        .weitere_fertig()
        .map_err(|e| format!("weitere: {e:?}"))?;
    fluss
        .setze_zeitland("Europe/Berlin", "DE")
        .map_err(|e| format!("zeit/land: {e:?}"))?;
    fluss
        .setze_ziel(Ziel::Desktop)
        .map_err(|e| format!("ziel: {e:?}"))?;

    let lauf = fluss
        .ausfuehren(
            &mut scheibe,
            guid,
            &system,
            depot_daten.as_deref(),
            &salzquelle,
        )
        .map_err(|e| format!("ausfuehren: {e:?}"))?;
    scheibe.fh.sync_all().map_err(|e| format!("sync: {e}"))?;

    // Nachpruefung ueber denselben Leseweg, den spaeter der Boot nimmt:
    // das geschriebene Kontentop muss die Konten kennen und die Kennwoerter
    // wiedererkennen — glauben ist keine Pruefung.
    let top = Kontentop::lies(&scheibe, rossinstall::STATE_ANFANG + KONTO_LBA_ABSTAND)
        .map_err(|e| format!("kontentop lesen: {e:?}"))?
        .ok_or("Kontentop fehlt nach der Installation")?;
    if top.anzahl() != lauf.kontos {
        return Err(format!(
            "Kontentop traegt {} Konten, der Flow meldete {}",
            top.anzahl(),
            lauf.kontos
        ));
    }
    let admin_treffer = top
        .pruefe(admin_pw.as_bytes())
        .ok_or("Admin-Kennwort trifft nicht zurueck")?;
    if admin_treffer != (0, Role::Admin) {
        return Err(format!(
            "Admin-Konto ist nicht Index 0/Admin: {admin_treffer:?}"
        ));
    }
    for (nr, (name, rolle, pw)) in weitere.iter().enumerate() {
        let treffer = top
            .pruefe(pw.as_bytes())
            .ok_or_else(|| format!("Kennwort von {name} trifft nicht zurueck"))?;
        if treffer != (nr + 1, *rolle) {
            return Err(format!(
                "Konto {name} ist nicht Index {}: {treffer:?}",
                nr + 1
            ));
        }
    }

    println!(
        "plattenbauer: {aus} — {} LBAs, Root A {} B, Depot {} B, Konten {} (nachgeprueft), Ziel {:?}",
        lauf.bericht.scheiben_lbas,
        lauf.bericht.system_b,
        lauf.bericht.depot_b,
        top.anzahl(),
        lauf.ziel
    );
    Ok(())
}

fn main() {
    match haupt() {
        Ok(()) => {}
        Err(f) => {
            eprintln!("plattenbauer: {f}");
            std::process::exit(2);
        }
    }
}
