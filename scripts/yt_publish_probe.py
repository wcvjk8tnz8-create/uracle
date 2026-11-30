#!/usr/bin/env python3
"""Publish the metadata-only probe text to the binaries branch via API."""
import base64, json, os, urllib.request, urllib.error
repo = os.environ.get("GITHUB_REPOSITORY", "wcvjk8tnz8-create/uracle")
tok = os.environ["GH_TOKEN"]
path = "yt-probe.txt"
api = "https://api.github.com/repos/%s/contents/%s" % (repo, path)
hdr = {"Authorization": "Bearer " + tok, "User-Agent": "uracle-probe",
       "Accept": "application/vnd.github+json", "Content-Type": "application/json"}
try:
    data = open(path, "rb").read()
except OSError:
    data = b"probe produced no output"
sha = None
try:
    with urllib.request.urlopen(urllib.request.Request(
            api + "?ref=binaries", headers=hdr), timeout=20) as r:
        sha = json.load(r).get("sha")
except urllib.error.HTTPError:
    pass
body = {"message": "chore: update yt reachability probe", "branch": "binaries",
        "content": base64.b64encode(data).decode()}
if sha:
    body["sha"] = sha
req = urllib.request.Request(api, data=json.dumps(body).encode(), headers=hdr,
                             method="PUT")
try:
    with urllib.request.urlopen(req, timeout=30) as r:
        print("published", r.status)
except urllib.error.HTTPError as e:
    print("publish failed", e.code, e.read().decode()[:300])
