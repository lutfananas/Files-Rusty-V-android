# record.sh LOG PACKAGE SECONDS [INTERVAL]
# Samples a game from outside: nothing is injected into it and its memory is not read.
# The app creates LOG; it is only appended to, so that it keeps the app's owner and SELinux label.
# Removing or emptying LOG.run stops the recording. $SYS is a path prefix used by the tests.
log=$1 pkg=$2 secs=$3 step=${4:-5}
# With KernelSU this process sits in the app's cgroup, and Android freezes that once the game is in front.
echo $$ > $SYS/sys/fs/cgroup/cgroup.procs
exec >>"$log" 2>/dev/null
trap 'dumpsys SurfaceFlinger --timestats -disable >/dev/null; rm -f "$log.run"; echo END' EXIT
trap 'exit 1' HUP INT TERM

first() { v=; read -r v < "$1" || [ -n "$v" ]; }

echo "PKG $pkg"
echo "STEP $step"
for z in $SYS/sys/class/thermal/thermal_zone*; do first $z/type && echo "TZ ${z##*zone} $v"; done
dumpsys SurfaceFlinger --timestats -clear -enable >/dev/null

now=$(date +%s); end=$((now + secs)); gone=0
while [ $now -lt $end ] && [ -s "$log.run" ]; do
  sleep $step
  now=$(date +%s)
  echo "S $now"
  dumpsys SurfaceFlinger --timestats -dump | awk -v pkg="$pkg" '
    { sub(/^[ \t]+/, "") }
    /^layerName = / { keep = index($0, pkg); hist = 0; if (keep) print "L " substr($0, 13); next }
    !keep { next }
    /^totalFrames = / { print "N " $3; next }
    /^averageFPS = / { print "A " $3; next }
    /^presentToPresent histogram/ { hist = 1; next }
    hist && /^[0-9]+ms=/ { print "H " $0; next }
    { hist = 0 }'
  dumpsys SurfaceFlinger --timestats -clear -enable >/dev/null
  for c in $SYS/sys/devices/system/cpu/cpufreq/policy*; do
    first $c/scaling_cur_freq; a=$v; first $c/scaling_max_freq; b=$v; first $c/cpuinfo_max_freq
    echo "P ${c##*policy} $a $b $v"
  done
  grep '^cpu' $SYS/proc/stat | while read -r n u ni s i w q sq st rest; do
    echo "C $n $((u + ni + s + i + w + q + sq + st)) $((i + w))"
  done
  t=T; for z in $SYS/sys/class/thermal/thermal_zone*; do first $z/temp || v=x; t="$t ${z##*zone}:$v"; done; echo "$t"
  first $SYS/sys/kernel/ged/hal/gpu_utilization && echo "GU $v"
  first $SYS/proc/gpufreqv2/gpufreq_status && echo "GF $(tr '\n' '|' < $SYS/proc/gpufreqv2/gpufreq_status)"
  b=$SYS/sys/class/power_supply/battery
  first $b/temp; a=$v; first $b/status; echo "B $a $v"
  echo "TS $(dumpsys thermalservice | grep -m1 'Thermal Status')"
  echo "M $(grep MemAvailable $SYS/proc/meminfo)"
  if pidof "$pkg" >/dev/null; then gone=0; else gone=$((gone + 1)); fi
  # Closed for about half a minute: the session is over.
  [ $((gone * step)) -ge 30 ] && break
done
