#!/usr/bin/env python3
"""Reine Python-Ed25519-Kurve (RFC 8032) — Zweit-Implementierung zu
`rosslib::ed25519` (M13), ohne Fremd-Pakete (nur `hashlib`).

Die Fixture-Erzeuger (`mkupdate.py`, `mkpaket.py`) signieren damit echte
Pakete, damit die RosS-Vertrauenskette im Kernel mit derselben Wurzel gefahren
wird, die spaeter im Geraet gilt. Der Roehe-Entwurf folgt woeertlich RFC 8032
Anhang A. Ein Selbsttest prueft bitgenau gegen die kanonischen Vektoren §7.1.

Krypto-Stand: bewusst SHA-512 fuer das interne H, SHA-256 fuer den Digest der
signierten Region (hash-then-sign, wie der Rust-Ruf `Signer::sign(&digest)`).
"""

import hashlib

# ------------------------------------------------------------ Koerper/Kurve
P = 2**255 - 19
L = 2**252 + 27742317777372353535851937790883648493
D = (-121665 * pow(121666, P - 2, P)) % P
I = pow(2, (P - 1) // 4, P)  # sqrt(-1)


def _inv(x: int) -> int:
    return pow(x, P - 2, P)


def _recover_x(y: int, sign: int) -> int:
    if y >= P:
        raise ValueError("y nicht kanonisch")
    xx = (y * y - 1) * _inv(D * y * y + 1) % P
    x = pow(xx, (P + 3) // 8, P)
    if (x * x - xx) % P != 0:
        x = x * I % P
    if (x * x - xx) % P != 0:
        raise ValueError("kein Quadrat — Punkt nicht auf der Kurve")
    if x % 2 != sign:
        x = P - x
    return x


_BY = 4 * _inv(5) % P
_BX = _recover_x(_BY, 0)
# Erweiterter Edwards-Speicher (X, Y, Z, T).
BASE = (_BX, _BY, 1, _BX * _BY % P)
NEUTRAL = (0, 1, 1, 0)


def _edwards(Pp, Qq):
    x1, y1, z1, t1 = Pp
    x2, y2, z2, t2 = Qq
    a = (y1 - x1) * (y2 - x2) % P
    b = (y1 + x1) * (y2 + x2) % P
    c = t1 * 2 * D * t2 % P
    dd = 2 * z1 * z2 % P
    e, f, g, h = b - a, dd - c, dd + c, b + a
    return (e * f % P, g * h % P, f * g % P, e * h % P)


def _smult(k: int, pnt):
    if k == 0:
        return NEUTRAL
    q = _smult(k // 2, pnt)
    q = _edwards(q, q)
    if k % 2:
        q = _edwards(q, pnt)
    return q


def _encode(pnt) -> bytes:
    x, y, z, _t = pnt
    zi = _inv(z)
    xn, yn = x * zi % P, y * zi % P
    val = yn | ((xn & 1) << 255)
    return val.to_bytes(32, "little")


def _hash(*parts: bytes) -> bytes:
    h = hashlib.sha512()
    for part in parts:
        h.update(part)
    return h.digest()


def _clamp(h32: bytes) -> int:
    a = bytearray(h32)
    a[0] &= 248
    a[31] &= 127
    a[31] |= 64
    return int.from_bytes(a, "little")


# ------------------------------------------------------------ oeffentliche API
def public_key(samen: bytes) -> bytes:
    """32-Byte-Public-Key aus dem 32-Byte-Samen (komprimierter Basispunkt)."""
    h = _hash(samen)
    a = _clamp(h[:32])
    return _encode(_smult(a, BASE))


def sign(samen: bytes, msg: bytes) -> bytes:
    """64-Byte-Signatur (R ‖ S) ueber `msg`. RosS: `msg` ist der SHA-256-Digest."""
    h = _hash(samen)
    a = _clamp(h[:32])
    apk = _encode(_smult(a, BASE))
    r = int.from_bytes(_hash(h[32:], msg), "little") % L
    cap = _smult(r, BASE)
    r_enc = _encode(cap)
    k = int.from_bytes(_hash(r_enc, apk, msg), "little") % L
    s = (r + k * a) % L
    return r_enc + s.to_bytes(32, "little")


def verify(pkey: bytes, msg: bytes, sig: bytes) -> bool:
    """fail-closed: jede Abweichung ⇒ False."""
    try:
        if len(pkey) != 32 or len(sig) != 64:
            return False
        r_enc, s_bytes = sig[:32], sig[32:]
        s = int.from_bytes(s_bytes, "little")
        if s >= L:
            return False
        y = int.from_bytes(r_enc[:31] + bytes([r_enc[31] & 0x7F]), "little")
        if y >= P:
            return False
        big_r_x = _recover_x(y, (r_enc[31] >> 7) & 1)
        big_r = (big_r_x, y, 1, big_r_x * y % P)
        yA = int.from_bytes(pkey[:31] + bytes([pkey[31] & 0x7F]), "little")
        if yA >= P:
            return False
        a_x = _recover_x(yA, (pkey[31] >> 7) & 1)
        a_pnt = (a_x, yA, 1, a_x * yA % P)
        k = int.from_bytes(_hash(r_enc, pkey, msg), "little") % L
        lhs = _smult(s, BASE)
        rhs = _edwards(big_r, _smult(k, a_pnt))
        return _encode(lhs) == _encode(rhs)
    except Exception:
        return False


# ------------------------------------------------------------ Ross-Verlegerkey
# Ein fester, deterministischer Samen fuer die RosS-Werkstatt. Alle
# Fixture-Erzeuger und der Kernel-Anker verwenden genau diesen Schluessel,
# damit die Vertrauenskette durchgaengig dieselbe Wurzel hat.
ROSS_SAAMEN = hashlib.sha256(b"Ross Verlagsschluessel M13").digest()
ROSS_PKEY = public_key(ROSS_SAAMEN)


def _selbsttest() -> None:
    # RFC 8032 §7.1 TEST 1 (leere Nachricht): Public-Key und Signatur bitgenau.
    seed = bytes.fromhex(
        "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"
    )
    want_pk = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    want_sig = (
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155"
        "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    )
    pk = public_key(seed)
    sg = sign(seed, b"")
    assert pk.hex() == want_pk, (pk.hex(), want_pk)
    assert sg.hex() == want_sig, (sg.hex(), want_sig)
    assert verify(pk, b"", sg)
    # Manipulation faellt durch.
    bad = bytearray(sg)
    bad[0] ^= 1
    assert not verify(pk, b"", bytes(bad))


if __name__ == "__main__":
    _selbsttest()
    print("Ed25519-Selbsttest: RFC 8032 §7.1 TEST 1 exakt ✓")
    print("Ross-Public-Key:", ROSS_PKEY.hex())
