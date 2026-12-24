#!/usr/bin/env python3
"""Wirts-Server fuer Ross' Cloud-Beweis (M6-4) — nur Standardbibliothek.

Er nennt einen Ordner wie eine Wolke:

  GET /liste      eine Zeile je Datei: "Name Groesse" (Roesschen-Liste,
                  wie rossshell::Wolke sie haertet)
  GET /<name>     die Bytes der Datei (JPEG fuer den Pixelbeweis)

Er antwortet HTTP/1.1 mit `Connection: close` — genau das, was Ross'
Antwort-Leser (rossnet::http::lese_antwort) als Gegenueber erwartet.
Namen mit Pfadtrennern oder fuehrendem Punkt sind raus (Wolke-Regeln);
es gibt keine Schreibseite: die Wolke ist nur lesbar.

Aufruf:
  cloudserver.py --ordner PFAD --port 8099
"""
import argparse
import mimetypes
import os
import socketserver
from http.server import BaseHTTPRequestHandler

TYP = {".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".txt": "text/plain; charset=utf-8"}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, form, *args):  # leise auf der Konsole
        print("cloudserver:", form % args, flush=True)

    def _antwort(self, status, typ, koerper):
        self.send_response(status)
        self.send_header("Content-Type", typ)
        self.send_header("Content-Length", str(len(koerper)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(koerper)
        self.close_connection = True

    def do_GET(self):
        ordner = self.server.ordner
        if self.path == "/liste":
            zeilen = []
            for name in sorted(os.listdir(ordner)):
                pfad = os.path.join(ordner, name)
                if not os.path.isfile(pfad):
                    continue
                if "/" in name or name.startswith("."):
                    continue  # Wolke-Regeln: kein Pfad, kein Punkt
                zeilen.append(f"{name} {os.path.getsize(pfad)}\n")
            self._antwort(200, "text/plain; charset=utf-8", "".join(zeilen).encode())
            return
        name = self.path.lstrip("/")
        # Kein Pfadtrenner, kein fuehrender Punkt — die Wolke kennt nur
        # flache, ehrliche Namen (dieselbe Haerte wie der Leser in Ross).
        if not name or "/" in name or "\\" in name or name.startswith("."):
            self._antwort(404, "text/plain; charset=utf-8", b"den Knoten gibt es nicht\n")
            return
        pfad = os.path.join(ordner, name)
        if not os.path.isfile(pfad):
            self._antwort(404, "text/plain; charset=utf-8", b"den Knoten gibt es nicht\n")
            return
        typ = TYP.get(os.path.splitext(name)[1].lower()) or mimetypes.guess_type(name)[0] or "application/octet-stream"
        with open(pfad, "rb") as quelle:
            self._antwort(200, typ, quelle.read())

    def do_POST(self):
        self._antwort(405, "text/plain; charset=utf-8", b"die Wolke ist nur lesbar\n")


class Server(socketserver.TCPServer):
    allow_reuse_address = True


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--ordner", required=True)
    ap.add_argument("--port", type=int, default=8099)
    args = ap.parse_args()
    ordner = os.path.abspath(args.ordner)
    if not os.path.isdir(ordner):
        raise SystemExit(f"kein Ordner: {ordner}")
    with Server(("127.0.0.1", args.port), Handler) as dienest:
        dienest.ordner = ordner
        print(f"cloudserver: {ordner} auf 127.0.0.1:{args.port} (Ross sieht 10.0.2.2:{args.port})", flush=True)
        dienest.serve_forever()


if __name__ == "__main__":
    main()
