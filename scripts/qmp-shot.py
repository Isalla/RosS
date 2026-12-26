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
    # Optionale Kopf-Wahl (M5-1b): --device <Geraete-id> --head N dumpen
    # den zweiten Ausgang (QEMU screendump sucht die Geraete-id, nicht
    # den QOM-Pfad — am Spiegel verifiziert).
    argv = sys.argv[1:]
    device, head, freeze, stelle = None, None, False, []
    i = 0
    while i < len(argv):
        if argv[i] == "--device":
            device = argv[i + 1]
            i += 2
        elif argv[i] == "--head":
            head = int(argv[i + 1])
            i += 2
        elif argv[i] == "--freeze":
            # Gast anhalten (QMP stop), bevor der Frame gedumpt wird. Haelt
            # das aktuelle Bild fest, damit ein spaeterer uebermalender Blt
            # (z. B. der Start von game.raider nach den Medienkarten) den
            # Screenshot-Beweis nicht verwischen kann.
            freeze = True
            i += 1
        else:
            stelle.append(argv[i])
            i += 1
    if len(stelle) not in (1, 2, 3):
        sys.exit(
            "usage: qmp-shot.py <qmp.sock> (<out.ppm> <out.png> | --quit | --sendkey KEY)"
            " [--device GERAT] [--head N]"
        )
    sock_path = stelle[0]
    quit_only = len(stelle) >= 2 and stelle[1] == "--quit"
    sendkey = len(stelle) >= 2 and stelle[1] == "--sendkey"
    freeze_only = freeze and len(stelle) == 1
    if not quit_only and not sendkey and not freeze_only and len(stelle) != 3:
        sys.exit("usage: qmp-shot.py <qmp.sock> <out.ppm> <out.png> [--device GERAT] [--head N]")
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(20)
    s.connect(sock_path)
    r = s.makefile("r")
    w = s.makefile("w")
    json.loads(r.readline())  # Beguessigungszeile
    qmp_call(w, r, "qmp_capabilities")
    if len(stelle) == 1 and freeze:
        # Nur einfrieren: der Gast wird angehalten (QMP stop), damit ein
        # schneller Aufrufer den Frame exakt beim Serial-Ereignis festhaelt,
        # bevor die langsamere Screendump+PNG-Pipeline dran ist.
        qmp_try(w, r, "stop")
        s.close()
        print("Gast eingefroren (QMP stop).")
        return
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
        key = stelle[2]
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
    ppm_path, png_path = stelle[1], stelle[2]
    if freeze:
        qmp_try(w, r, "stop")  # Frame halten, bevor QEMU ihn dumpft
    zeuge = {"filename": ppm_path}
    if device:
        zeuge["device"] = device
    if head is not None:
        zeuge["head"] = head
    qmp_call(w, r, "screendump", zeuge)
    s.close()
    ppm_to_png(ppm_path, png_path)
    zusatz = f" (Geraet {device}, Kopf {head})" if device else ""
    print(f"Screenshot: {png_path}{zusatz}")


if __name__ == "__main__":
    main()
