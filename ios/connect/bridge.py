#!/usr/bin/python3
"""Session-scoped controller for the optional Linux player."""
import hashlib
import hmac
import ipaddress
import json
import os
from pathlib import Path
import secrets
import re
import shutil
import socket
import ssl
import subprocess as sp
import tempfile
import threading
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def address():
    routes = json.loads(sp.check_output(["ip", "-j", "-4", "route", "show", "default"]))
    interfaces = json.loads(sp.check_output(["ip", "-j", "-4", "addr", "show", "scope", "global"]))
    for route in routes:
        for interface in interfaces:
            if interface["ifname"] != route.get("dev"):
                continue
            for addr in interface["addr_info"]:
                ip = ipaddress.ip_address(addr["local"])
                if any(ip in ipaddress.ip_network(net) for net in ("10.0.0.0/8", "192.168.0.0/16", "172.16.0.0/12")):
                    return str(ip), ipaddress.ip_network((str(ip), addr["prefixlen"]), strict=False)
    raise RuntimeError("Connect this PC and the iPhone to the same private network.")


class Desktop:
    def __init__(self, directory, library):
        self.directory = directory
        self.library = library.resolve()
        self.token = secrets.token_hex(32)
        self.lock = threading.Lock()
        self.audio = None

    def request(self, action):
        path = self.directory / secrets.token_hex(6)
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as sock:
                sock.settimeout(2)
                sock.bind(str(path))
                sock.sendto(action.encode(), str(self.directory / "desktop"))
                return json.loads(sock.recv(16384))
        finally:
            path.unlink(missing_ok=True)

    def state(self):
        started = time.monotonic()
        result = self.request("state")
        filename = result.pop("file")
        result["id"] = hashlib.sha256(filename.encode()).hexdigest() if filename else ""
        result["delay"] = time.monotonic() - started
        return result, filename

    def media(self, track):
        with self.lock:
            state, name = self.state()
            if not name or state["id"] != track or Path(name).name != name:
                raise ValueError("Track changed")
            source = self.library / name
            if source.is_symlink() or not source.is_file() or source.suffix.lower() not in {
                ".webm", ".opus", ".ogg", ".mp3", ".m4a", ".aac", ".flac", ".wav", ".mp4", ".mka", ".wma", ".aiff"
            }:
                raise ValueError("Unsupported track")
            target = self.directory / (track + ".m4a")
            if self.audio != target:
                if self.audio:
                    self.audio.unlink(missing_ok=True)
                self.audio = None
                sp.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-protocol_whitelist", "file",
                        "-i", str(source), "-map", "0:a:0", "-map_metadata", "-1", "-vn",
                        "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", str(target)],
                       check=True, timeout=100)
                self.audio = target
            return target.open("rb")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def handle_request(self):
        pc = self.server.pc
        if not hmac.compare_digest(self.headers.get("Authorization", "").encode(), ("Bearer " + pc.token).encode()):
            return self.send_error(401)
        try:
            if self.command == "GET" and self.path == "/state":
                result = pc.state()[0]
            elif self.command == "POST" and self.path in ("/next", "/previous", "/play", "/pause"):
                result = pc.request(self.path[1:])
            elif self.command == "POST" and re.fullmatch(r"/(seek/[0-9]{1,9}|volume/[0-9]{1,3})", self.path):
                result = pc.request(self.path[1:])
            elif self.command == "GET" and self.path.startswith("/audio/"):
                with pc.media(self.path[7:]) as audio:
                    self.start(200, "audio/mp4", os.fstat(audio.fileno()).st_size)
                    shutil.copyfileobj(audio, self.wfile)
                return
            else:
                return self.send_error(404)
            body = json.dumps(result).encode()
            self.start(200, "application/json", len(body))
            self.wfile.write(body)
        except ValueError:
            self.send_error(409)
        except (BrokenPipeError, ConnectionResetError):
            return
        except (OSError, sp.SubprocessError):
            self.send_error(503)

    def start(self, code, mime, size):
        self.send_response(code)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(size))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()

    do_GET = do_POST = handle_request


class Server(ThreadingHTTPServer):
    def __init__(self, ip, pc, subnet=None, port=0):
        directory = pc.directory
        cert, key = directory / "cert.pem", directory / "key.pem"
        sp.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
                "-nodes", "-days", "7", "-subj", "/CN=Pear Music", "-addext", "subjectAltName=IP:" + ip,
                "-keyout", str(key), "-out", str(cert)], check=True, stderr=sp.DEVNULL)
        self.pc = pc
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.context.minimum_version = ssl.TLSVersion.TLSv1_2
        self.context.load_cert_chain(cert, key)
        digest = hashlib.sha256(ssl.PEM_cert_to_DER_cert(cert.read_text())).hexdigest()
        self.subnet = subnet or ipaddress.ip_network(ip + "/32")
        super().__init__((ip, port), Handler)
        self.pairing = dict(host=ip, port=self.server_port, token=pc.token, pin=digest, name=socket.gethostname())

    def verify_request(self, request, client_address):
        return ipaddress.ip_address(client_address[0]) in self.subnet

    def finish_request(self, request, client_address):
        request.settimeout(12)
        try:
            with self.context.wrap_socket(request, server_side=True) as secure:
                super().finish_request(secure, client_address)
        except (ssl.SSLError, ConnectionError, TimeoutError):
            pass


def display(qr):
    import gi
    gi.require_version("Gtk", "4.0")
    from gi.repository import Gtk, Gio
    app = Gtk.Application(application_id="org.pearmusic.Pair", flags=Gio.ApplicationFlags.NON_UNIQUE)

    def show(app):
        win = Gtk.ApplicationWindow(application=app, title="Pear Music Connect")
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14,
                      margin_top=18, margin_bottom=18, margin_start=20, margin_end=20)
        box.append(Gtk.Label(label="Pair your iPhone", css_classes=["title-1"]))
        box.append(Gtk.Label(label="On the same network, open Pear Music.\nTap Devices → Pair PC and scan this code.",
                             justify=Gtk.Justification.CENTER))
        image = Gtk.Picture.new_for_filename(qr)
        image.set_size_request(380, 380)
        box.append(image)
        box.append(Gtk.Label(label="Keep this code private. Close the player to end sharing."))
        close = Gtk.Button(label="Hide code")
        close.connect("clicked", lambda _: win.close())
        box.append(close)
        win.set_child(box)
        win.present()
    app.connect("activate", show)
    app.run([])


def launch():
    ip, subnet = address()
    with tempfile.TemporaryDirectory(prefix="pear-", dir=os.getenv("XDG_RUNTIME_DIR")) as folder:
        directory = Path(folder)
        library = Path(os.getenv("XDG_DATA_HOME", Path.home()/".local/share")) / "itmp"
        pc = Desktop(directory, Path(os.getenv("ITMP_CACHE_DIR") or library))
        with Server(ip, pc, subnet, 5000) as server:
            qr = directory / "pair.png"
            sp.run(["qrencode", "-s", "6", "-o", str(qr)], input=json.dumps(server.pairing).encode(), check=True)
            binary = Path(__file__).resolve().with_name("desktop")
            app = sp.Popen([binary], env={**os.environ, "PEAR_CONNECT_DIR": folder, "MANGOHUD": "0", "DISABLE_MANGOHUD": "1"})
            popup = None
            try:
                threading.Thread(target=server.serve_forever, daemon=True).start()
                popup = sp.Popen([sys.executable, __file__, "--display", str(qr)])
                app.wait()
            finally:
                server.shutdown()
                if popup and popup.poll() is None:
                    popup.terminate()
                if app.poll() is None:
                    app.terminate()


if __name__ == "__main__":
    try:
        if len(sys.argv) == 3 and sys.argv[1] == "--display":
            display(sys.argv[2])
        else:
            launch()
    except (OSError, RuntimeError, sp.SubprocessError) as error:
        sp.run(["zenity", "--error", "--no-markup", "--text=" + str(error)])

