#!/usr/bin/env python3
"""Ross M0: Screenshot des Gastes — QMP-Screendump + PPM->PNG in einem.

QEMU braucht -monitor unix:<sock>,server,nowait. Reine Stdlib (kein PIL),
damit der Boot-Test auf jeder Maschine ohne zusaetzliche Pakete laeuft.

Nutzung: qmp-shot.py <qmp.sock> <out.ppm> <out.png>
"""
import json
import socket
import struct
import sys
import zlib


def qmp_call(w, r, cmd, args=None):
    msg = {"execute": cmd}
    if args:
        msg["arguments"] = args
    w.write(json.dumps(msg) + "\n")
    w.flush()
    while True:
        line = r.readline()
        if not line:
            raise SystemExit("QMP: Verbindung vor Antwort beendet")
        m = json.loads(line)
        if "error" in m:
            raise SystemExit(
                f"QMP-Fehler bei {cmd}: {json.dumps(m['error'])}"
            )
        if m.get("event") is None and "return" in m:
            return m


def qmp_try(w, r, cmd, args=None):
    """Wie qmp_call, bricht aber bei einem Fehler nicht ab — antwortet
    mit der Rohtaste, damit der Aufrufer auf einen Fallback schalten kann."""
    msg = {"execute": cmd}
    if args:
        msg["arguments"] = args
    w.write(json.dumps(msg) + "\n")
    w.flush()
    while True:
        line = r.readline()
        if not line:
            raise SystemExit(f"QMP: Verbindung vor Antwort von {cmd} beendet")
        m = json.loads(line)
        if m.get("event") is None and ("return" in m or "error" in m):
            return m


def ppm_to_png(ppm_path, png_path):
    data = open(ppm_path, "rb").read()
    if data[:2] != b"P6":
        raise SystemExit("keine P6-PPM aus QEMU")
    pos, vals = 2, []
    while len(vals) < 3:
        while data[pos:pos + 1].isspace():
            pos += 1
        if data[pos:pos + 1] == b"#":
            pos = data.index(b"\n", pos) + 1
            continue
        end = pos
        while not data[end:end + 1].isspace():
            end += 1
        vals.append(int(data[pos:end]))
        pos = end
    pos += 1  # ein Whitespace (usually \n) vor den Bilddaten
    w, h, maxval = vals
    if maxval != 255:
        raise SystemExit(f"unerwarteter PPM-Maximalwert {maxval} (erwartet 255)")
    raw = data[pos:]
    comp = zlib.compress(
        b"".join(b"\x00" + raw[y * w * 3:(y + 1) * w * 3] for y in range(h)), 6
    )

    def chunk(tag, body):
        return struct.pack(">I", len(body)) + tag + body + struct.pack(
            ">I", zlib.crc32(tag + body)
        )

    with open(png_path, "wb") as f:
        f.write(
            b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", comp)
            + chunk(b"IEND", b"")
        )


def main():
    if len(sys.argv) not in (3, 4):
        sys.exit("usage: qmp-shot.py <qmp.sock> (<out.ppm> <out.png> | --quit | --sendkey KEY)")
    sock_path = sys.argv[1]
    quit_only = sys.argv[2] == "--quit"
    sendkey = sys.argv[2] == "--sendkey"
    if not quit_only and not sendkey and len(sys.argv) != 4:
        sys.exit("usage: qmp-shot.py <qmp.sock> <out.ppm> <out.png>")
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(20)
    s.connect(sock_path)
    r = s.makefile("r")
    w = s.makefile("w")
    json.loads(r.readline())  # Beguessigungszeile
    qmp_call(w, r, "qmp_capabilities")
    if quit_only:
        try:
            qmp_call(w, r, "quit")
        except SystemExit:
            pass  # quit fuehrt zum Socket-Ende — gewuenscht
        s.close()
        return
    if sendkey:
        # Echte Taste fuer den Gast (M3-3 Desktop-Nachweis). Diese
        # projekt-lokale QEMU-Fassung fuehrt sendkey NICHT als QMP-Befehl
        # (diagnostiziert: CommandNotFound) — der HMP-Weg ueber
        # human-monitor-command wirkt dagegen. Erst QMP versuchen, dann
        # HMP-Fallback; beide Fehlschlaege werden benannt.
        key = sys.argv[3]
        m = qmp_try(w, r, "sendkey", {"key": key})
        if "error" in m:
            h = qmp_try(
                w, r, "human-monitor-command", {"command-line": f"sendkey {key}"}
            )
            if "error" in h:
                raise SystemExit(
                    f"Taste nicht uebergeben: QMP {json.dumps(m['error'])} / "
                    f"HMP {json.dumps(h['error'])}"
                )
        s.close()
        return
    ppm_path, png_path = sys.argv[2], sys.argv[3]
    qmp_call(w, r, "screendump", {"filename": ppm_path})
    s.close()
    ppm_to_png(ppm_path, png_path)
    print(f"Screenshot: {png_path}")


if __name__ == "__main__":
    main()
