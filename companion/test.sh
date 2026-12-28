#!/bin/bash
# Checks nexus-mac against stand-ins for adb and scrcpy. No phone needed.
set -u
cd "$(dirname "$0")" || exit 1
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
export PATH="$TMP:/usr/bin:/bin" HOME="$TMP"
unset ANDROID_SERIAL

cat > "$TMP/adb" <<'S'
#!/bin/bash
[ -f "$TMP/devices" ] && DEVICES=$(cat "$TMP/devices")
[ "$1" = devices ] && { printf 'List of devices attached\n%b\n' "$DEVICES"; exit; }
[ "$1" = connect ] && { echo "connected to $2"; echo connect >> "$LOG"; exit; }
[ "$1" = version ] && { printf 'Android Debug Bridge\nVersion 36\n'; exit; }
[ "$1" = -s ] && { [ "$2" = "$WANT" ] || [ "$2" = "$IP:5555" ] || { echo "wrong device $2" >&2; exit 1; }; shift 2; }
case "$*" in
  "shell pm path dev.nexus.desktop") [ -n "$INSTALLED" ] && echo package:/data/app/base.apk ;;
  "shell getprop service.adb.tcp.port") printf '%s\r\n' "$PORT" ;;
  "shell ip route") printf '192.168.1.0/24 dev wlan0 proto kernel scope link src %s \r\n' "$IP" ;;
  tcpip*) echo "tcpip" >> "$LOG" ;;
  "shell getprop sys.boot_completed") printf '%s\r\n' "$(cat "$TMP/booted" 2>/dev/null)" ;;
  "shell dumpsys window") printf '    isKeyguardShowing=%s\r\n' "$(cat "$TMP/locked" 2>/dev/null)" ;;
  "shell CLASSPATH="*) echo "$2" >> "$LOG" ;;
  *) echo "adb $*" ;;
esac
S
cat > "$TMP/scrcpy" <<'S'
#!/bin/bash
case "$1" in
  --help) echo "--new-display" ;;
  --list-encoders) [ -z "$HEVC" ] || echo "    --video-codec=h265 --video-encoder=c2.mtk.hevc.encoder (hw)" ;;
  *)
    echo "scrcpy[$ANDROID_SERIAL] $*"
    [ -f "$TMP/exit" ] || exit 0
    # As long as the window of the desktop is open.
    echo opened >> "$TMP/opened"
    while [ ! -s "$TMP/exit" ]; do sleep 0.05; done
    code=$(cat "$TMP/exit"); : > "$TMP/exit"; exit "$code" ;;
esac
S
cat > "$TMP/launchctl" <<'S'
#!/bin/bash
echo "$*" >> "$TMP/launchctl.log"
[ "$1" != bootstrap ] || [ -z "$REFUSE" ]
S
cat > "$TMP/osascript" <<'S'
#!/bin/bash
echo "$*" >> "$TMP/notes"
S
chmod +x "$TMP/adb" "$TMP/scrcpy" "$TMP/launchctl" "$TMP/osascript"
export TMP REFUSE=
export DEVICES='abc123\tdevice' WANT=abc123 INSTALLED=1 HEVC=1 PORT= IP=192.168.1.7 LOG="$TMP/log"
: > "$LOG"

failed=0
# expect <description> <pattern> <arguments...>
expect() {
  local name=$1 pattern=$2 out; shift 2
  out=$(./nexus-mac "$@" 2>&1)
  if echo "$out" | grep -Eq -- "$pattern"; then echo "ok    $name"; else echo "FAIL  $name: $out"; failed=1; fi
}

expect "default starts NEXUS on its own display" 'scrcpy\[abc123\].*h265.*--fullscreen.*--new-display=2560x1600/320 --start-app=dev.nexus.desktop'
expect "options without a command" '--new-display=1920x1200/240' --light
expect "extra options go last" ' --max-fps=60$' desktop --window -- --max-fps=60
expect "custom size" '--new-display=3840x2160/320' --size 3840x2160/320
expect "bad size" 'Not a size' --size 'big;rm'
expect "missing value" 'needs a value' --size
expect "unknown option" 'Unknown option' --what
expect "Wi-Fi" 'scrcpy\[192.168.1.7:5555\]' --wifi
IP= expect "Wi-Fi is off" 'not connected to Wi-Fi' --wifi
expect "windows without the desktop" 'apps now open in windows' windows

# logged <description> <expected first words of the log> <arguments...>
logged() {
  local name=$1 want=$2 got; shift 2
  : > "$LOG"; ./nexus-mac "$@" >/dev/null 2>&1
  got=$(cut -d' ' -f1 "$LOG" | tr '\n' ' ')
  if [ "$got" = "$want " ]; then echo "ok    $name"; else echo "FAIL  $name: $got"; failed=1; fi
}
logged "app windows are started" "CLASSPATH='/data/app/base.apk'" desktop
logged "the connection moves before app windows start" "tcpip connect CLASSPATH='/data/app/base.apk'" --wifi
PORT=5555 logged "adb already listens on Wi-Fi" "connect CLASSPATH='/data/app/base.apk'" --wifi
HEVC= expect "no hardware HEVC" 'scrcpy\[abc123\] --video-bit-rate=16M'
INSTALLED= expect "app missing" 'not installed' desktop
DEVICES='' expect "no phone" 'No phone found' desktop
DEVICES='abc123\tunauthorized' expect "not authorised" 'allow USB debugging' desktop
DEVICES='abc123\tdevice\n10.0.0.5:5555\tdevice' expect "cable wins over Wi-Fi" 'scrcpy\[abc123\]' desktop
DEVICES='abc123\tdevice\nxyz\tdevice' expect "two phones" 'Several devices' desktop
expect "install names the file" 'No such file: nope.apk' install nope.apk
expect "permissions" 'allow_listener dev.nexus.desktop/dev.nexus.desktop.data.NotificationListener' permissions
expect "help" 'Usage: nexus-mac' help
# --- auto ---
is() { if eval "$2"; then echo "ok    $1"; else echo "FAIL  $1"; failed=1; fi; }
AUTO="$TMP/Library/Application Support/NEXUS"
AGENT="$TMP/Library/LaunchAgents/dev.nexus.desktop.plist"
APP="$TMP/Applications/NEXUS Desktop.app"

expect "auto rejects a bad option" 'Not a size' auto --size nope
is "and leaves nothing behind" '[ ! -e "$AGENT" ] && [ ! -e "$APP" ]'
expect "auto is turned on" 'opens by itself' auto --light -- --window-title='A & <B>'
is "a copy of the script outside of Downloads" 'cmp -s nexus-mac "$AUTO/nexus-mac"'
is "macOS is asked to start it" 'tail -n 1 "$TMP/launchctl.log" | grep -q "^bootstrap gui/[0-9]* $AGENT$"'
if command -v python3 >/dev/null; then
  is "the settings for macOS are valid and complete" 'python3 -c "
import plistlib, sys
a = plistlib.load(open(sys.argv[1], \"rb\")); b = plistlib.load(open(sys.argv[2] + \"/Contents/Info.plist\", \"rb\"))
assert a[\"ProgramArguments\"] == [\"/bin/bash\", sys.argv[3] + \"/nexus-mac\", \"watch\", \"--light\", \"--\", \"--window-title=A & <B>\"], a
assert a[\"RunAtLoad\"] and a[\"KeepAlive\"] and b[\"CFBundleExecutable\"] == \"open\"
" "$AGENT" "$APP" "$AUTO"'
fi
expect "check reports it" 'auto: +on' check
expect "auto can be turned on from its own copy" 'opens by itself' auto
is "which stays complete" 'cmp -s nexus-mac "$AUTO/nexus-mac"'

# until_opened <times>: waits until the desktop has been opened that often, and not more often.
until_opened() {
  local i
  for i in $(seq 100); do [ "$(grep -c . "$TMP/opened")" -ge "$1" ] && break; sleep 0.05; done
  sleep 0.6
  [ "$(grep -c . "$TMP/opened")" = "$1" ]
}
close() { echo "$1" > "$TMP/exit"; sleep 0.3; }
: > "$TMP/opened"; : > "$TMP/exit"; : > "$TMP/notes"; : > "$TMP/devices"; echo true > "$TMP/locked"; : > "$TMP/booted"
WATCH_SECONDS=0.1 "$BASH" "$AUTO/nexus-mac" watch --light > "$TMP/watch.log" 2>&1 &
watcher=$!
is "nothing opens without a phone" 'until_opened 0'
touch "$AUTO/open"; sleep 0.5
is "the app says that the phone is missing" 'grep -q "Connect the phone" "$TMP/notes"'
echo 'abc123\tunauthorized' > "$TMP/devices"
is "nothing opens before the Mac is allowed" 'until_opened 0'
echo 'abc123\tdevice' > "$TMP/devices"
is "nothing opens while the phone is starting" 'until_opened 0'
echo 1 > "$TMP/booted"
is "nothing opens while the phone is locked" 'until_opened 0'
echo false > "$TMP/locked"
is "the desktop opens after unlocking" 'until_opened 1'
is "with the chosen options" 'grep -q "new-display=1920x1200/240" "$TMP/watch.log"'
close 0
is "a desktop that was closed stays closed" 'until_opened 1'
"$APP/Contents/MacOS/open"
is "the app opens it again" 'until_opened 2'
close 0; : > "$TMP/devices"; sleep 0.5; echo 'abc123\tdevice' > "$TMP/devices"
is "plugging in again opens it" 'until_opened 3'
close 2
is "a lost connection opens it again" 'until_opened 4'
: > "$TMP/notes"; close 1; close 1; close 1; sleep 0.5
is "after three failures it gives up and says so" 'until_opened 6 && grep -q "could not be opened" "$TMP/notes"'
kill $watcher; wait $watcher 2>/dev/null
rm "$TMP/devices" "$TMP/exit"

expect "auto is turned off" 'no longer opens' auto off
is "and everything is gone" '[ ! -e "$AGENT" ] && [ ! -e "$APP" ] && [ ! -e "$AUTO" ]'
REFUSE=1 expect "macOS refuses" 'refused to start' auto
is "and nothing is left behind" '[ ! -e "$AGENT" ] && [ ! -e "$APP" ] && [ ! -e "$AUTO" ]'
exit $failed
