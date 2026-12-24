#!/usr/bin/env bash
# Adds the HID language keys Lang1..Lang5 (usages 0x90..0x94) to the key map of a GL.iNet Comet Q's kvmd (G-67, Phase 0-8).
#
#   scripts/comet/patch-lang-keys.sh              apply (idempotent) and restart kvmd
#   scripts/comet/patch-lang-keys.sh --check      only report whether the keys are present (no change)
#   scripts/comet/patch-lang-keys.sh --remove     undo: delete the added file and restart kvmd
#   scripts/comet/patch-lang-keys.sh --dry-run    print what apply would do
#   --host USER@HOST                             the Comet over SSH (or DESKMELT_COMET_SSH / local test config)
#
# How: the stock key map is compiled only (kvmd/keyboard/mappings.pyc). Python reads a `mappings.py` in the same directory
# before a `.pyc`, so the added `mappings.py` loads the original module, takes over its names and adds five keys
# (`Lang1`..`Lang5` -> an artificial evdev number 1001..1005 -> usb usage 0x90..0x94). The original file is not touched, so
# `--remove` is the whole undo. Only /etc/init.d/S98kvmd is restarted (the USB gadget, S50kvmd-otg, is left alone): the
# machine the Comet is plugged into sees its keyboard reset for a moment. A firmware update may delete the file: run again.
set -euo pipefail

HOST="${DESKMELT_COMET_SSH:-}"
MODE=apply
DRY=0
while [ $# -gt 0 ]; do
  case "$1" in
    --check) MODE=check ;;
    --remove) MODE=remove ;;
    --dry-run) DRY=1 ;;
    --host) HOST="$2"; shift ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

if [ -z "$HOST" ]; then
  HOST="$(python3 -I "$(dirname "$0")/../testlib/lab.py" comet ssh)"
fi
if [ -z "$HOST" ]; then
  echo "Supply --host, DESKMELT_COMET_SSH, or comet.ssh in Config/LiveTest.local.json." >&2
  exit 2
fi

SSH=(ssh -o BatchMode=yes -o ConnectTimeout=10 "$HOST")
MARK="DeskMelt test helper (G-67)"

say() { printf '%s\n' "$*"; }
run_remote() { "${SSH[@]}" "$@"; }

DIR="$(run_remote 'python3 -c "import kvmd,os; print(os.path.dirname(kvmd.__file__))"')/keyboard"
[ -f /dev/null ] || true
run_remote "test -f $DIR/mappings.pyc" || { say "the stock mappings.pyc is not at $DIR: not a Comet kvmd this script knows"; exit 1; }

CHECK_PY='
from kvmd.keyboard import mappings as m
want = {"Lang1": 0x90, "Lang2": 0x91, "Lang3": 0x92, "Lang4": 0x93, "Lang5": 0x94}
ok = all(n in m.WEB_TO_EVDEV and m.KEYMAP[m.WEB_TO_EVDEV[n]].usb.code == u for n, u in want.items())
stock = all(n in m.WEB_TO_EVDEV for n in ("KanaMode", "Convert", "NonConvert", "IntlRo", "IntlYen", "ControlLeft"))
print("present" if ok else "absent", "stock-keys-ok" if stock else "STOCK-KEYS-MISSING", len(m.KEYMAP))
'
check() { run_remote "python3 -c '$CHECK_PY'"; }

NEW_PY="# $MARK: adds Lang1..Lang5 (usages 0x90..0x94) to kvmd's key map.
# The stock compiled module stays next to this file as mappings.pyc; delete this file and restart kvmd to undo.
import importlib.util as _u
import pathlib as _p
import sys as _sys

_name = __name__ + \"_stock\"
_spec = _u.spec_from_file_location(_name, _p.Path(__file__).with_name(\"mappings.pyc\"))
_mod = _u.module_from_spec(_spec)
_sys.modules[_name] = _mod
_spec.loader.exec_module(_mod)
globals().update({k: v for k, v in vars(_mod).items() if not k.startswith(\"__\")})

_next_mcu = max(k.mcu.code for k in KEYMAP.values()) + 1
for _i, _usage in enumerate(range(0x90, 0x95), 1):
    _evdev = 1000 + _i
    KEYMAP[_evdev] = Key(mcu=McuKey(code=_next_mcu + _i - 1), usb=UsbKey(code=_usage, is_modifier=False))
    WEB_TO_EVDEV[\"Lang%d\" % _i] = _evdev
"

restart_kvmd() {
  say "restarting kvmd (/etc/init.d/S98kvmd restart) ..."
  run_remote '/etc/init.d/S98kvmd restart >/dev/null 2>&1'
  # kvmd is back when its keyboard process (a child of kvmd/main) is up again: the main process comes first
  run_remote 'for i in $(seq 1 120); do pgrep -f "kvmd/hid-keyboard" >/dev/null && exit 0; sleep 0.5; done; exit 1' \
    || { say "kvmd's keyboard process did not come back within 60 s: check with ssh $HOST"; exit 1; }
  sleep 2
  say "kvmd is running"
}

say "Comet: $HOST   keyboard map: $DIR"
state="$(check 2>&1 || true)"
say "now: $state"

case "$MODE" in
  check)
    case "$state" in present*) exit 0 ;; *) exit 1 ;; esac ;;
  remove)
    if run_remote "test -f $DIR/mappings.py && grep -q '$MARK' $DIR/mappings.py"; then
      [ "$DRY" = 1 ] && { say "dry run: would delete $DIR/mappings.py and restart kvmd"; exit 0; }
      run_remote "rm -f $DIR/mappings.py; rm -rf $DIR/__pycache__/mappings.cpython-*.pyc"
      restart_kvmd
      say "after: $(check 2>&1 || true)"
    else
      say "nothing to remove (no file of ours at $DIR/mappings.py)"
    fi ;;
  apply)
    if run_remote "test -f $DIR/mappings.py"; then
      if run_remote "grep -q '$MARK' $DIR/mappings.py"; then
        case "$state" in present*) say "already applied"; exit 0 ;; esac
        say "our file is there but the keys are not loadable: rewriting"
      else
        say "$DIR/mappings.py exists and is not ours: not touching it"; exit 1
      fi
    fi
    if [ "$DRY" = 1 ]; then say "dry run: would write $DIR/mappings.py (Lang1..Lang5) and restart kvmd"; exit 0; fi
    printf '%s' "$NEW_PY" | run_remote "cat > $DIR/mappings.py"
    result="$(check 2>&1 || true)"
    case "$result" in
      present*stock-keys-ok*) say "import check passed: $result" ;;
      *) say "import check FAILED ($result): removing the file, kvmd was not restarted"; run_remote "rm -f $DIR/mappings.py"; exit 1 ;;
    esac
    restart_kvmd
    say "after: $(check 2>&1 || true)" ;;
esac
