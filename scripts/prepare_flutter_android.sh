#!/usr/bin/env bash
# Generate the Flutter Android shell (native .so files must already be built).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/flutter"

cp -R lib /tmp/uracle_dart_lib
cp pubspec.yaml /tmp/uracle_pubspec.yaml
flutter create --platforms=android --org dev.uracle --project-name uracle . >/dev/null
cp -R /tmp/uracle_dart_lib/. lib/
cp /tmp/uracle_pubspec.yaml pubspec.yaml

mkdir -p android/app/src/main/jniLibs

# ---------------------------------------------------------------------------
# Bundle / application id. `flutter create --org dev.uracle --project-name
# uracle` produces `dev.uracle.uracle`; the product is `dev.uracle.app`.
APP_ID="dev.uracle.app"
python3 - "$APP_ID" <<'PYID'
import sys, re
from pathlib import Path
app_id = sys.argv[1]
gradle = Path("android/app/build.gradle")
if not gradle.exists():
    raise SystemExit("android/app/build.gradle missing")
t = gradle.read_text()
t, n = re.subn(r'applicationId\s*=?\s*"dev\.uracle\.uracle"',
               'applicationId = "' + app_id + '"', t)
if n == 0:
    raise SystemExit("applicationId dev.uracle.uracle not found in build.gradle")
gradle.write_text(t)
print("Android applicationId set to", app_id, "(", n, "occurrence(s) )")

# Android 11+ package visibility: let open_file hand the file to another app.
mf = Path("android/app/src/main/AndroidManifest.xml")
if mf.exists():
    t = mf.read_text()
    if "<queries>" not in t:
        q = ("    <queries>\n"
             "        <intent>\n"
             "            <action android:name=\"android.intent.action.VIEW\" />\n"
             "            <data android:mimeType=\"*/*\" />\n"
             "        </intent>\n"
             "    </queries>\n")
        t = t.replace("</manifest>", q + "</manifest>")
        mf.write_text(t)
    print("Android <queries> added")
PYID

echo "Flutter Android shell ready; jniLibs:"
ls -R android/app/src/main/jniLibs | head -20
