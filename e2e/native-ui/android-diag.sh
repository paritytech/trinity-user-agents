#!/usr/bin/env bash
# Throwaway diagnostics for #2361: who ends the emulator process.
#   android-diag.sh start <dir>   trace fatal signals and emulator exits, sample host pressure
#   android-diag.sh stop <dir>    stop sampling and collect the trace and the journal
set -uo pipefail
cmd=$1
dir=$2
mkdir -p "$dir"
T=/sys/kernel/tracing
[ -d "$T/events" ] || T=/sys/kernel/debug/tracing

if [ "$cmd" = start ]; then
  sudo sh -c "echo 16384 > $T/buffer_size_kb
    echo 'sig == 9 || sig == 6 || sig == 7 || sig == 11 || sig == 15 || sig == 4 || sig == 8' > $T/events/signal/signal_generate/filter
    echo 1 > $T/events/signal/signal_generate/enable
    echo 'comm ~ \"qemu*\" || comm ~ \"emulator*\"' > $T/events/sched/sched_process_exit/filter
    echo 1 > $T/events/sched/sched_process_exit/enable
    echo 1 > $T/tracing_on"
  systemctl status systemd-oomd --no-pager > "$dir/oomd-status.txt" 2>&1
  oomctl > "$dir/oomctl-start.txt" 2>&1
  nohup setsid bash -c '
    while true; do
      pid=$(pgrep -f qemu-system | head -1)
      rss=""; [ -n "$pid" ] && rss=$(ps -o rss= -p "$pid")
      echo "$(date -u +%T) pid=${pid:-none} rss_kb=${rss:-} mem[$(tr "\n" " " < /proc/pressure/memory)] cpu[$(head -1 /proc/pressure/cpu)] io[$(head -1 /proc/pressure/io)] $(free -m | awk "/Mem/{print \"used=\"\$3\" avail=\"\$7}") $(free -m | awk "/Swap/{print \"swap_used=\"\$3}") load=$(cut -d" " -f1 /proc/loadavg)"
      sleep 5
    done' > "$dir/host-samples.txt" 2>&1 < /dev/null &
  echo $! > "$dir/.sampler.pid"
  exit 0
fi

kill "$(cat "$dir/.sampler.pid")" 2>/dev/null
rm -f "$dir/.sampler.pid"
sudo cat "$T/trace" > "$dir/signal-trace.txt" 2>&1
sudo sh -c "echo 0 > $T/events/signal/signal_generate/enable; echo 0 > $T/events/sched/sched_process_exit/enable"
oomctl > "$dir/oomctl-stop.txt" 2>&1
sudo journalctl -u systemd-oomd --no-pager > "$dir/journal-oomd.txt" 2>&1
sudo journalctl -k --no-pager --since "-3h" > "$dir/journal-kernel.txt" 2>&1
sudo journalctl --no-pager --since "-3h" | grep -iE 'oom|kill|qemu|emulator|memory pressure|segfault' > "$dir/journal-matches.txt" 2>&1
coredumpctl info --no-pager > "$dir/coredumps.txt" 2>&1
find /tmp "${HOME}/.android" -path '*emu-crash*' -type f 2>/dev/null | head -50 > "$dir/crash-files.txt"
echo "== fatal signals and emulator exits"
grep -vE '^#' "$dir/signal-trace.txt" | tail -40
echo "== oomd"
tail -20 "$dir/journal-oomd.txt"
echo "== coredumps"
grep -E "Signal:|Executable:|^ +#[0-9]+ " "$dir/coredumps.txt" | head -40
echo "== journal matches"
tail -20 "$dir/journal-matches.txt"
exit 0
