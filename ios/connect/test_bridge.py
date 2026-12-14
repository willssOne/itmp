"""Exercise the actual player in a private terminal with two generated silent songs."""
from contextlib import closing
import http.client
import json
import os
from pathlib import Path
import pty
import ssl
import subprocess as sp
import tempfile
import threading
import time
from bridge import Desktop, Server


def test():
    binary = Path.home()/".local/lib/pear-connect/desktop"
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        library = root/"tracks"
        library.mkdir()
        for title in ("First", "Second"):
            sp.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "anullsrc", "-t", "20",
                    str(library/(title+".m4a"))], check=True)
        master, slave = pty.openpty()
        app = sp.Popen([binary, "--tui"], stdin=slave, stdout=slave, stderr=slave, start_new_session=True,
                       env={**os.environ, "ITMP_CACHE_DIR": path+"/tracks", "PEAR_CONNECT_DIR": path,
                            "TERM": "xterm-256color"})
        def drain():
            try:
                while os.read(master, 8192):
                    pass
            except OSError:
                pass
        threading.Thread(target=drain, daemon=True).start()
        pc = Desktop(root, library)
        try:
            with Server("127.0.0.1", pc) as server:
                threading.Thread(target=server.serve_forever, daemon=True).start()
                context = ssl.create_default_context(cafile=str(root/"cert.pem"))
                def call(endpoint, method="GET", token=pc.token, expected=200):
                    with closing(http.client.HTTPSConnection("127.0.0.1", server.server_port, context=context, timeout=8)) as conn:
                        conn.request(method, "/"+endpoint, headers={"Authorization": "Bearer "+token})
                        result = conn.getresponse()
                        data = result.read()
                        assert result.status == expected, (endpoint, result.status, data[:100])
                        if expected == 200:
                            return data if endpoint.startswith("audio/") else json.loads(data)
                def wait_for(predicate):
                    until = time.monotonic()+7
                    while time.monotonic() < until:
                        state = call("state")
                        if predicate(state):
                            return state
                        time.sleep(.15)
                    raise AssertionError(state)
                for _ in range(60):
                    if (root/"desktop").exists(): break
                    time.sleep(.1)
                assert (root/"desktop").exists(), app.poll()
                call("state", token="wrong", expected=401)
                call("next", expected=404)
                call("play", "POST")
                first = wait_for(lambda s: s["playing"] and s["seconds"] > 0)
                call("pause", "POST")
                wait_for(lambda s: not s["playing"])
                call("play", "POST")
                wait_for(lambda s: s["playing"])
                call("volume/35", "POST")
                wait_for(lambda s: s["volume"] == 35)
                call("seek/6500", "POST")
                wait_for(lambda s: s["seconds"] >= 6)
                call("seek/invalid", "POST", expected=404)
                call("audio/expired", expected=409)
                media = call("audio/"+first["id"])
                assert media[4:8] == b"ftyp"
                call("next", "POST")
                wait_for(lambda s: s["id"] != first["id"] and s["playing"])
                call("previous", "POST")
                wait_for(lambda s: s["id"] == first["id"])
                print("PASS: TLS, authorization, playback state, pause, resume, audio, next and previous")
                server.shutdown()
        finally:
            app.terminate()
            app.wait(timeout=5)
            os.close(slave)
            os.close(master)


if __name__ == "__main__":
    test()
