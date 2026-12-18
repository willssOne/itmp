# Pear Music Connect protocol (v2)

The desktop app is the server; phones are clients. Plain HTTP/1.1 on the local network,
every request after pairing is signed. One port, default **47853** (next free port up to 47863
if taken).

## Discovery
- Desktop advertises Bonjour/mDNS service **`_pear-music._tcp`**, instance name = PC name
  ("Pear Music on <hostname>"), TXT records: `id=<pc id>` (16 hex chars, stable, stored in config),
  `v=2`.
  - Linux: spawn `avahi-publish -s <name> _pear-music._tcp <port> id=<id> v=2` (kill on exit / when turned off).
  - Windows 10+: `DnsServiceRegister` (dnsapi.dll) FFI.
  - macOS: spawn `dns-sd -R <name> _pear-music._tcp local <port> id=<id> v=2`.
- iPhone browses with `NWBrowser(for: .bonjourWithTXTRecord(type: "_pear-music._tcp", domain: nil))`
  (Info.plist: `NSBonjourServices = ["_pear-music._tcp"]`, `NSLocalNetworkUsageDescription`).
- Phone also remembers the last `host:port` per PC and tries it when Bonjour finds nothing.

## Pairing (once per phone)
1. On the PC: Settings → Devices → **Pair a phone** shows a 6-digit code (valid 2 minutes).
2. Phone: picks the PC from the Bonjour list, user types the code.
3. `POST /pair` JSON `{"device_id": "<uuid>", "name": "Will's iPhone", "code": "123456"}`
   - 200 `{"pc_id": "<id>", "pc_name": "...", "key": "<base64 32 bytes>"}`; desktop stores the device.
   - 403 `{"error": "Wrong code"}` (max 5 wrong tries per code, then the code is cancelled).
   - 409 `{"error": "Pairing isn't open on the PC"}`.
4. Phone stores `{pc_id, pc_name, key, last host:port}` in the Keychain. Pairing again with the
   same `device_id` replaces the old key. Removing the device on the PC makes every later
   request return 401, and the phone then shows "This PC removed your iPhone — pair again".

## Signed requests
Headers on every request except `/pair` and `/hello`:
- `X-Pear-Device: <device_id>`
- `X-Pear-Time: <unix seconds>` (rejected if more than 120 s off)
- `X-Pear-Sig: hex(HMAC-SHA256(key, METHOD + "\n" + PATH_WITH_QUERY + "\n" + TIME + "\n" + hex(SHA256(body))))`
Errors: 401 unknown device / bad signature / stale time. JSON error bodies `{"error": "..."}`.

## Endpoints
- `GET /hello` (unsigned): `{"pc_id","pc_name","v":2}` — reachability check.
- `GET /state`: `{"title","artist","album","file","duration","position","playing":bool,"volume":0-100,"version":<u64 changes when song/state changes>,"cover":bool}`.
- `POST /play`, `/pause`, `/next`, `/previous`, `/seek/<secs>`, `/volume/<0-100>`: `{"ok":true}`.
- `GET /audio/current` and `GET /audio/<file>`: the song as AAC in M4A (`audio/mp4`) for the
  phone's player ("listen along" and copying). Files already AAC/MP3/M4A/WAV/FLAC are served as
  is with their own content type; others are transcoded once with ffmpeg (`-c:a aac -b:a 256k`)
  into a cache dir and reused. Supports `Range` (206) and `Content-Length`.
- `GET /cover/<file>`: JPEG cover. `GET /lyrics/<file>`: LRC text (404 if none).
- `GET /library`: `{"songs":[{"file","title","artist","album","duration","liked":bool}],"playlists":[{"name","files":[...]}]}`.
- `GET /outbox`: `{"files":[...]}` — songs the PC user chose "Send to phone" for.
  `POST /outbox/done/<file>` removes one after the phone saved it.
- `<file>` path segments are percent-encoded library filenames; the server rejects anything that
  isn't a key of the library index (no path traversal).
