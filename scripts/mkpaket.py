#!/usr/bin/env python3
"""Baut Modulpakete (.rpp) fuer die Ablage /Pakete (M3-9c).

Zweit-Implementierung des `rossmod::container`-Layouts (RPP1) — wie
`mkupdate.py` fuer den A/B-Pfad transkribiert dieses Skript das Format
aus der Doku, nicht aus dem Rust-Code: treffen sich beide an denselben
Bytes, sitzt das Format. Ein Host-Test (`rosspaket/tests/paket_bild.rs`)
haelt die von `mkbtrfs.py --pakete` eingebetteten Bilder gegen die Rust-
Kette Angebot/Konsent fest.

Krypto-Stand (ehrlich): dasselbe dokumentierte Platzhalter-Backend wie in
`mkupdate.py` und den Container-Goldproben — FNV-1a-Digest, Signatur =
Digest, Schluessel "verlag-1" (docs/08). Echtes Krypto aendert nur das
Backend, nicht diese Bytes.

Layout (little-endian):
    "RPP1" | manifest_len u32 | Deskriptor | n_files u32 |
      [ path_len u16 | pfad | data_len u32 | daten ]* |
      sig_block_len u32 | sig_block
    sig_block = key_id_len u16 | key_id | signatur

Der Deskriptor (target/version/nonce) wohnt im Manifest-Feld des
Containers; das Modul-Manifest (name/version/class/abi/capabilities) ist
der Eintrag `manifest` — dieselbe Zwei-Zeugnisse-Regel, die
`rosspaket::angebot` beim Aufnehmen prueft.

Nutzung:  python3 scripts/mkpaket.py --name NAME --version F --nonce N \
              --class optional [--caps display,audio] [--out DATEI]
        (wird von mkbtrfs.py --pakete auch als Bibliothek importiert)
"""

import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ed25519  # noqa: E402  reine Python-Kurve (RFC 8032), nur hashlib
import hashlib  # noqa: E402

# ------------------------------------------------------------ Bausteine


def signatur(body: bytes) -> tuple:
    """Echte Signatur der signierten Region (M13): Digest = SHA-256 ueber
    `body` (hash-then-sign, exakt wie `rossmod::container::Signer::sign`),
    Signatur = Ed25519 ueber diesem 32-Byte-Digest, key_id = Public-Key.
    Zweite unabhaengige Implementierung zu `rosslib::ed25519`/`rosslib::sha`."""
    digest = hashlib.sha256(body).digest()
    sig = ed25519.sign(ed25519.ROSS_SAAMEN, digest)
    return digest, sig


# Platzhalter-Binary: ELF64-Kennung vorn, dann Nullen — die Signatur
# bindet, was liegt; die Groesse ist hier Absicht (klein und fest).
PROGRAMM = b"\x7fELF" + bytes(60)


def modul_rpp(name, version, nonce, klasse, caps=()):
    """Ein signiertes Modulpaket: Deskriptor + Manifest + Programm.

    M13: echte Vertrauenskette — key_id ist der 32-Byte-Public-Key des
    RosS-Verlegers, sig die 64-Byte-Ed25519-Signatur ueber dem SHA-256-Digest
    der signierten Region. Kein Schluessel-Parameter mehr: alle Fixtures
    teilen denselben Anker wie der Kernel."""
    deskriptor = 'target = "{}"\nversion = "{}"\nnonce = {}\n'.format(name, version, nonce).encode()
    manifest = 'name = "{}"\nversion = "{}"\nclass = "{}"\nabi = "ross/1"\n'.format(
        name, version, klasse
    )
    if caps:
        manifest += "capabilities = [" + ", ".join('"{}"'.format(c) for c in caps) + "]\n"
    eintraege = [(b"manifest", manifest.encode()), (b"programm.rex", PROGRAMM)]

    body = bytearray(b"RPP1")
    body += struct.pack("<I", len(deskriptor)) + deskriptor
    body += struct.pack("<I", len(eintraege))
    for pfad, daten in eintraege:
        body += struct.pack("<H", len(pfad)) + pfad
        body += struct.pack("<I", len(daten)) + daten
    _, sig = signatur(bytes(body))  # Digest ueber alles bisher — wie pack()
    key_id = ed25519.ROSS_PKEY
    sig_block = struct.pack("<H", len(key_id)) + key_id + sig
    return bytes(body) + struct.pack("<I", len(sig_block)) + sig_block


# ------------------------------------------------------------ Kommandozeile
# Importfest (mustergueltig wie mkmjpeg.py): mkbtrfs.py importiert
# modul_rpp, ohne dass die Argumentauswertung mitlaeuft.


def main():
    arge = sys.argv[1:]

    def flag(name, standard=None):
        if name in arge:
            return arge[arge.index(name) + 1]
        return standard

    name = flag("--name")
    fassung = flag("--version", "0.1.0")
    nonce = int(flag("--nonce", "1"))
    klasse = flag("--class", "optional")
    caps = [c for c in (flag("--caps", "") or "").split(",") if c]
    aus = flag("--out")
    if not name:
        sys.exit("mkpaket.py braucht --name NAME (--version, --nonce, --class, --caps, --out)")
    paket = modul_rpp(name, fassung, nonce, klasse, caps)
    if aus is None:
        sys.stdout.buffer.write(paket)
        return
    os.makedirs(os.path.dirname(aus) or ".", exist_ok=True)
    with open(aus, "wb") as fh:
        fh.write(paket)
    print(
        "Paket gebaut: {} — {} {} (nonce {}, Klasse {}), {} Byte, Faehigkeiten: {}".format(
            aus, name, fassung, nonce, klasse, len(paket), ", ".join(caps) if caps else "keine"
        )
    )


if __name__ == "__main__":
    main()
