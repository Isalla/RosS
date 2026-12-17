//! Ross-Kernel-Skelett (M0/M2). Als `no_std`-Bibliothek ist die reine Logik
//! bereits auf dem HOST-Target baubar. Der `#![no_std] #![no_main]`-Einstieg +
//! Framebuffer (UEFI GOP) laufen; Interrupte + erster Userspace-Task folgen
//! (docs/TOOLCHAIN.md, Spec §13).

#![cfg_attr(not(test), no_std)]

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
}
