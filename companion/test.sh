#!/bin/bash
# Checks nexus-mac against stand-ins for adb and scrcpy. No phone needed.
set -u
cd "$(dirname "$0")" || exit 1
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
export PATH="$TMP:/usr/bin:/bin" HOME="$TMP"
unset ANDROID_SERIAL

cat > "$TMP/adb" <<'S'
#!/bin/bash
[ "$1" = devices ] && { printf 'List of devices attached\n%b\n' "$DEVICES"; exit; }
[ "$1" = connect ] && { echo "connected to $2"; echo connect >> "$LOG"; exit; }
[ "$1" = version ] && { printf 'Android Debug Bridge\nVersion 36\n'; exit; }
[ "$1" = -s ] && { [ "$2" = "$WANT" ] || [ "$2" = "$IP:5555" ] || { echo "wrong device $2" >&2; exit 1; }; shift 2; }
case "$*" in
  "shell pm path dev.nexus.desktop") [ -n "$INSTALLED" ] && echo package:/data/app/base.apk ;;
  "shell getprop service.adb.tcp.port") printf '%s\r\n' "$PORT" ;;
  "shell ip route") printf '192.168.1.0/24 dev wlan0 proto kernel scope link src %s \r\n' "$IP" ;;
  tcpip*) echo "tcpip" >> "$LOG" ;;
  "shell CLASSPATH="*) echo "$2" >> "$LOG" ;;
  *) echo "adb $*" ;;
esac
S
cat > "$TMP/scrcpy" <<'S'
#!/bin/bash
case "$1" in
  --help) echo "--new-display" ;;
  --list-encoders) [ -z "$HEVC" ] || echo "    --video-codec=h265 --video-encoder=c2.mtk.hevc.encoder (hw)" ;;
  *) echo "scrcpy[$ANDROID_SERIAL] $*" ;;
esac
S
chmod +x "$TMP/adb" "$TMP/scrcpy"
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
exit $failed
