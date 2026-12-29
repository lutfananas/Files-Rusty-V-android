# Reads the state of the system that matters for games. Changes nothing.
# Deliberately left out: files, photos, messages, accounts, the app list, serial number, IMEI.
sec() { echo; echo "## $1"; }
show() { for f in "$@"; do [ -r "$f" ] && [ -f "$f" ] && echo "$f: $(timeout 3 head -c 1500 "$f" | tr '\n\t' '| ')"; done; }
run() { echo "\$ $*"; timeout 10 "$@" 2>&1; }
private='serial|imei|meid|iccid|imsi|msisdn|mac|bssid|ssid|phone|gsm|ril|radio|uuid|cid|account|oaid|dhcp|dns|operator|persist.sys.timezone|locale'

sec "Perangkat"
for p in ro.product.model ro.product.device ro.product.vendor.model ro.product.vendor.device ro.product.system.model \
  ro.soc.model ro.soc.manufacturer ro.board.platform ro.hardware ro.build.version.release ro.build.version.sdk \
  ro.build.version.sdk_full ro.build.version.security_patch ro.build.display.id ro.vendor.build.version.release \
  ro.vendor.build.version.sdk ro.vendor.api_level ro.board.api_level ro.build.version.oplusrom ro.boot.verifiedbootstate; do
  echo "$p = $(getprop $p)"
done
uname -r -v
echo "SELinux: $(getenforce)"
echo "Menyala: $(uptime)"

sec "Root dan modul"
run su -v
for m in /data/adb/modules/*; do
  [ -f "$m/module.prop" ] || continue
  s=aktif; [ -e "$m/disable" ] && s=nonaktif
  echo "$s: $(grep -E '^(id|version)=' "$m/module.prop" | tr '\n' ' ')"
done

sec "CPU"
for c in /sys/devices/system/cpu/cpufreq/policy*; do
  for f in related_cpus cpuinfo_min_freq cpuinfo_max_freq scaling_min_freq scaling_max_freq scaling_cur_freq \
    scaling_governor scaling_available_governors scaling_available_frequencies; do show $c/$f; done
done
show /sys/devices/system/cpu/online /dev/cpuset/top-app/cpus /dev/cpuset/foreground/cpus /dev/cpuset/background/cpus
for f in /dev/cpuctl/top-app/* ; do case $f in *uclamp*|*shares*) show "$f";; esac; done

sec "GPU"
for d in /proc/gpufreqv2 /proc/gpufreq /sys/kernel/ged/hal /sys/module/ged/parameters; do
  [ -d $d ] && { echo "$d: $(ls $d | tr '\n' ' ')"; }
done
show /proc/gpufreqv2/gpufreq_status /proc/gpufreqv2/gpu_working_opp_table /proc/gpufreqv2/limit_table \
  /sys/kernel/ged/hal/gpu_utilization /sys/kernel/ged/hal/current_freqency
for d in /sys/class/devfreq/*; do
  echo "$d"; for f in governor cur_freq min_freq max_freq available_frequencies; do show $d/$f; done
done
getprop | grep -iE 'ro.hardware.(egl|vulkan)|ro.gfx|angle|hwui.renderer|renderengine|opengles'
timeout 10 dumpsys SurfaceFlinger 2>/dev/null | grep -m3 -iE '^ *GLES|RenderEngine|Vulkan'

sec "Suhu"
for z in /sys/class/thermal/thermal_zone*; do echo "${z##*zone} $(cat $z/type 2>/dev/null) $(timeout 2 cat $z/temp 2>/dev/null)"; done
for z in /sys/class/thermal/cooling_device*; do echo "pendingin ${z##*device} $(cat $z/type 2>/dev/null) $(cat $z/cur_state 2>/dev/null)/$(cat $z/max_state 2>/dev/null)"; done
show /sys/class/thermal/thermal_message/*
run dumpsys thermalservice | head -80

sec "Memori dan penyimpanan"
grep -E '^(MemTotal|MemFree|MemAvailable|Cached|SwapTotal|SwapFree|Zswap)' /proc/meminfo
show /proc/swaps /proc/sys/vm/swappiness /proc/sys/vm/watermark_scale_factor /sys/block/zram0/comp_algorithm \
  /sys/block/zram0/mm_stat /sys/kernel/mm/lru_gen/enabled /proc/pressure/memory /proc/pressure/cpu /proc/pressure/io
run am memory-limiter status | head -20
df -h /data | tail -1
for q in /sys/block/sd?/queue/scheduler; do show $q; done

sec "Layar"
timeout 10 dumpsys display 2>/dev/null | grep -oE '(mActiveModeId|mDefaultModeId)=[0-9]+|width=[0-9]+, height=[0-9]+(, [xy]Dpi=[0-9.]+)*, (fps|vsync|peakRefreshRate)=[0-9.]+' | sort -u | head -40
for k in peak_refresh_rate min_refresh_rate user_refresh_rate oplus_customize_screen_refresh_rate; do echo "$k = $(settings get system $k)"; done
run wm size; run wm density

sec "Layanan game dan performa"
service list 2>/dev/null | grep -iE 'game|perf|power|thermal|hint|horae|orms|joyose|hyper' | head -60
run cmd game help | head -40
run device_config list game_overlay | head -40
run dumpsys performance_hint | head -40
ps -A -o NAME 2>/dev/null | grep -iE 'power|perf|thermal|horae|orms|hyperboost|game|joyose|fpsgo' | sort -u | head -40
[ -d /sys/kernel/fpsgo ] && for f in /sys/kernel/fpsgo/*/*; do case ${f##*/} in *enable*|*fps*) show $f;; esac; done
[ -d /proc/perfmgr ] && ls -R /proc/perfmgr | head -60

sec "Berkas pengaturan pabrikan"
# A ColorOS port can carry tables made for another chip. The names and sizes show which ones are present.
ls -l /vendor/etc/power* /vendor/etc/*scn* /vendor/etc/*thermal* /vendor/etc/thermal /vendor/etc/perf* /odm/etc/*thermal* \
  /odm/etc/power* /odm/etc/*perf* /system_ext/etc/*thermal* /my_product/etc/*perf* /my_product/etc/*game* 2>/dev/null | head -80

sec "Properti sistem"
getprop | grep -iE 'perf|thermal|game|sched|boost|oplus.*(gpu|cpu|fps|refresh)|dalvik.vm|surface_flinger|debug.sf|lmk|zram' \
  | grep -viE "$private" | head -200

sec "Baterai"
for f in capacity status health temp voltage_now current_now cycle_count charge_full charge_full_design; do show /sys/class/power_supply/battery/$f; done

sec "Pembacaan FPS"
# One short trial, so that an unexpected format shows up in the report. Recording was off before, and is off after.
dumpsys SurfaceFlinger --timestats -clear -enable >/dev/null 2>&1; sleep 2
timeout 10 dumpsys SurfaceFlinger --timestats -dump 2>&1 | head -60
dumpsys SurfaceFlinger --timestats -disable >/dev/null 2>&1
echo; echo "## Selesai"
