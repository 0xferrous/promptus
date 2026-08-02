#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
out_dir=${PROMPTUS_SCREENSHOT_DIR:-"$root/screenshots"}
resolution=${PROMPTUS_SCREENSHOT_RESOLUTION:-1280x800}
scale=${PROMPTUS_SCREENSHOT_SCALE:-1}

required=(sway swaymsg grim magick compare cargo)
for command in "${required[@]}"; do
  command -v "$command" >/dev/null || {
    echo "missing required command: $command (run through nix develop)" >&2
    exit 1
  }
done

mkdir -p "$out_dir"
runtime=$(mktemp -d "${TMPDIR:-/tmp}/promptus-screenshots.XXXXXX")
chmod 700 "$runtime"
log_dir="$runtime/logs"
mkdir -p "$log_dir"

sway_pid=
app_pid=
cleanup() {
  if [[ -n ${app_pid:-} ]] && kill -0 "$app_pid" 2>/dev/null; then
    kill "$app_pid" 2>/dev/null || true
    wait "$app_pid" 2>/dev/null || true
  fi
  if [[ -n ${sway_pid:-} ]] && kill -0 "$sway_pid" 2>/dev/null; then
    kill "$sway_pid" 2>/dev/null || true
    wait "$sway_pid" 2>/dev/null || true
  fi
  rm -rf "$runtime"
}
trap cleanup EXIT INT TERM

cat >"$runtime/sway.conf" <<EOF
output HEADLESS-1 mode $resolution scale $scale position 0 0 bg #111827 solid_color
seat seat0 hide_cursor 1
input * xkb_layout us
font pango:DejaVu Sans 10
default_border none
default_floating_border none
for_window [app_id="dev.ash.promptus"] floating enable, border none
focus_follows_mouse no
mouse_warping none
workspace_layout default
EOF

export XDG_RUNTIME_DIR="$runtime"
export WLR_BACKENDS=headless
export WLR_LIBINPUT_NO_DEVICES=1
export WLR_RENDERER=pixman
export XDG_SESSION_TYPE=wayland
unset DISPLAY
unset WAYLAND_DISPLAY
unset SWAYSOCK

sway --unsupported-gpu --config "$runtime/sway.conf" >"$log_dir/sway.log" 2>&1 &
sway_pid=$!

for _ in $(seq 1 100); do
  wayland_socket=$(find "$runtime" -maxdepth 1 -type s -name 'wayland-*' -print -quit 2>/dev/null || true)
  sway_socket=$(find "$runtime" -maxdepth 1 -type s -name 'sway-ipc.*.sock' -print -quit 2>/dev/null || true)
  if [[ -n $wayland_socket && -n $sway_socket ]]; then
    export WAYLAND_DISPLAY=${wayland_socket##*/}
    export SWAYSOCK=$sway_socket
    break
  fi
  if ! kill -0 "$sway_pid" 2>/dev/null; then
    cat "$log_dir/sway.log" >&2
    echo "headless sway exited before creating its sockets" >&2
    exit 1
  fi
  sleep 0.05
done

if [[ -z ${WAYLAND_DISPLAY:-} || -z ${SWAYSOCK:-} ]]; then
  cat "$log_dir/sway.log" >&2
  echo "timed out waiting for headless sway" >&2
  exit 1
fi

swaymsg -q output HEADLESS-1 enable
for _ in $(seq 1 50); do
  if grim -o HEADLESS-1 "$runtime/baseline.png" 2>/dev/null; then
    break
  fi
  sleep 0.1
done
if [[ ! -s "$runtime/baseline.png" ]]; then
  cat "$log_dir/sway.log" >&2
  echo "could not capture the headless output" >&2
  exit 1
fi

screenshot_target=${PROMPTUS_SCREENSHOT_TARGET_DIR:-"$root/target/screenshots"}
if [[ ${PROMPTUS_SKIP_BUILD:-0} != 1 ]]; then
  CARGO_TARGET_DIR="$screenshot_target" cargo build -q -j 1 -p promptus-cli
fi
promptus_bin=${PROMPTUS_BIN:-"$screenshot_target/debug/promptus"}
[[ -x $promptus_bin ]] || { echo "missing Promptus binary: $promptus_bin" >&2; exit 1; }

all_scenarios=(permission destructive command-review form chooser progress notification indicator)
if (( $# > 0 )); then
  scenarios=("$@")
  for scenario in "${scenarios[@]}"; do
    if [[ ! " ${all_scenarios[*]} " =~ " $scenario " ]]; then
      echo "unknown scenario: $scenario" >&2
      exit 1
    fi
  done
else
  scenarios=("${all_scenarios[@]}")
fi

for scenario in "${scenarios[@]}"; do
  echo "capturing $scenario"
  app_log="$log_dir/$scenario.log"
  "$promptus_bin" demo "$scenario" --socket "$runtime/no-daemon.sock" >"$app_log" 2>&1 &
  app_pid=$!

  changed=0
  for _ in $(seq 1 100); do
    if ! kill -0 "$app_pid" 2>/dev/null; then
      cat "$app_log" >&2
      echo "Promptus exited before $scenario could be captured" >&2
      exit 1
    fi
    grim -o HEADLESS-1 "$runtime/current.png"
    difference=$(compare -metric AE "$runtime/baseline.png" "$runtime/current.png" null: 2>&1 || true)
    difference=${difference%%.*}
    if [[ $difference =~ ^[0-9]+$ ]] && (( difference > 1000 )); then
      changed=1
      break
    fi
    sleep 0.1
  done

  if (( changed == 0 )); then
    cat "$app_log" >&2
    echo "timed out waiting for the $scenario surface" >&2
    exit 1
  fi

  # Let text shaping and the first complete frame settle before the final capture.
  sleep 0.35
  grim -o HEADLESS-1 "$runtime/$scenario-full.png"
  magick "$runtime/$scenario-full.png" -fuzz 2% -trim +repage \
    -bordercolor '#111827' -border 20 "$out_dir/$scenario.png"

  kill "$app_pid" 2>/dev/null || true
  wait "$app_pid" 2>/dev/null || true
  app_pid=
  sleep 0.15
done

contact_sheet_inputs=()
for scenario in "${all_scenarios[@]}"; do
  [[ -s "$out_dir/$scenario.png" ]] && contact_sheet_inputs+=("$out_dir/$scenario.png")
done
if (( ${#contact_sheet_inputs[@]} == ${#all_scenarios[@]} )); then
  magick montage "${contact_sheet_inputs[@]}" \
    -tile 2x4 -geometry '640x440+18+18' -background '#0f172a' \
    "$out_dir/contact-sheet.png"
fi

echo "wrote screenshots to $out_dir"
