#!/usr/bin/env python3
"""Diagnostic: what does a GitHub runner actually get from YouTube?

Prints only structural metadata (status codes, counts, presence flags).
Never prints media URLs, titles of private content, cookies or tokens.
No video bytes are downloaded.
"""
import json
import urllib.request
import urllib.error

VIDEO_ID = "XFW3S_Rf0NQ"   # public, freely available test video
LINES = []


def emit(s):
    s = str(s)
    LINES.append(s)
    print(s)
KEY = "AIzaSyAO_FJ2SlqU8Q4STEHLGCilw_Y9_11qcW8"

CLIENTS = [
    ("ANDROID", "19.09.37", "3", {"androidSdkVersion": 30}),
    ("IOS", "19.09.3", "5", {"deviceMake": "Apple", "deviceModel": "iPhone16,2",
                             "osName": "iPhone", "osVersion": "17.4.1.21E236"}),
    ("WEB", "2.20250312.01.00", "1", {}),
    ("TVHTML5", "7.20250310.18.00", "7", {}),
    ("WEB_EMBEDDED_PLAYER", "1.20250310.01.00", "56", {"clientScreen": "EMBED"}),
    ("MWEB", "2.20250311.03.00", "2", {}),
]

UA = ("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
      "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")


def post(url, body, headers, timeout=20):
    data = json.dumps(body).encode()
    req = urllib.request.Request(url, data=data, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")
    except Exception as e:
        return -1, str(e)


def get(url, timeout=20):
    req = urllib.request.Request(url, headers={"User-Agent": UA,
                                               "Accept-Language": "en-US,en;q=0.9"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")
    except Exception as e:
        return -1, str(e)


def describe(d):
    if not isinstance(d, dict):
        return {"parse": "not-json"}
    ps = d.get("playabilityStatus") or {}
    sd = d.get("streamingData") or {}
    fmts = sd.get("formats") or []
    adap = sd.get("adaptiveFormats") or []
    out = {
        "status": ps.get("status"),
        "reason": (ps.get("reason") or "")[:60],
        "progressive": len(fmts),
        "progressive_with_url": sum(1 for f in fmts if isinstance(f, dict) and "url" in f),
        "progressive_with_cipher": sum(1 for f in fmts if isinstance(f, dict) and "signatureCipher" in f),
        "adaptive": len(adap),
        "adaptive_with_url": sum(1 for f in adap if isinstance(f, dict) and "url" in f),
        "adaptive_video_mp4": sum(1 for f in adap if isinstance(f, dict)
                                  and "video/mp4" in (f.get("mimeType") or "")
                                  and "url" in f),
        "adaptive_audio_m4a": sum(1 for f in adap if isinstance(f, dict)
                                   and "audio/mp4" in (f.get("mimeType") or "")
                                   and "url" in f),
        "hls": bool(sd.get("hlsManifestUrl")),
        "dash": bool(sd.get("dashManifestUrl")),
        "server_abr_streaming_url": bool(d.get("serverAbrStreamingUrl")),
        "has_attestation": "attestation" in json.dumps(d)[:200000],
    }
    # One representative progressive format's shape (no URL value).
    for f in fmts:
        if isinstance(f, dict) and "url" in f:
            out["sample_progressive"] = {
                "itag": f.get("itag"),
                "quality": f.get("qualityLabel"),
                "mime": (f.get("mimeType") or "").split(";")[0],
                "has_audio": "mp4a" in (f.get("mimeType") or "") or "audio" in (f.get("mimeType") or ""),
                "url_has_n_param": "&n=" in f.get("url", "") or "?n=" in f.get("url", ""),
                "content_length": bool(f.get("contentLength")),
            }
            break
    return out


emit("=== YouTube reachability probe (metadata only) ===")

# 1) watch page
code, body = get("https://www.youtube.com/watch?v=%s&hl=en&gl=US" % VIDEO_ID)
emit("watch_page: http=%s bytes=%s has_player_response=%s has_streaming_data=%s"
      % (code, len(body), "ytInitialPlayerResponse" in body, "streamingData" in body))

# 2) player API per client
for name, ver, cname, extra in CLIENTS:
    client = {"clientName": name, "clientVersion": ver, "hl": "en", "gl": "US"}
    client.update(extra)
    body_obj = {
        "videoId": VIDEO_ID,
        "context": {"client": client},
        "contentCheckOk": True,
        "racyCheckOk": True,
    }
    headers = {
        "Content-Type": "application/json",
        "User-Agent": UA if name.startswith("WEB") or name == "MWEB"
                      else "com.google.android.youtube/%s (Linux; U; Android 11) gzip" % ver,
        "X-Youtube-Client-Name": cname,
        "X-Youtube-Client-Version": ver,
        "Origin": "https://www.youtube.com",
    }
    code, text = post("https://www.youtube.com/youtubei/v1/player?key=%s&prettyPrint=false" % KEY,
                      body_obj, headers)
    try:
        d = json.loads(text)
    except Exception:
        d = {}
    print("client=%-20s http=%s %s" % (name, code, json.dumps(describe(d), ensure_ascii=False)))

# 3) alternate API hosts that sometimes bypass edge restrictions
for host in ["https://www.youtube.com", "https://youtubei.googleapis.com",
             "https://music.youtube.com"]:
    url = host + "/youtubei/v1/player?key=%s&prettyPrint=false" % KEY
    client = {"clientName": "ANDROID", "clientVersion": "19.09.37",
              "androidSdkVersion": 30, "hl": "en", "gl": "US"}
    code, text = post(url, {"videoId": VIDEO_ID, "context": {"client": client}},
                      {"Content-Type": "application/json", "User-Agent": UA,
                       "X-Youtube-Client-Name": "3",
                       "X-Youtube-Client-Version": "19.09.37"})
    try:
        d = json.loads(text)
    except Exception:
        d = {}
    print("host=%-42s http=%s %s" % (host, code, json.dumps(describe(d), ensure_ascii=False)))
emit("=== end probe ===")
