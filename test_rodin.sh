#!/bin/bash
# Comprehensive test script for rodin
# Usage: ./test_rodin.sh [device_path] [test_number]
#
# Arguments:
#   device_path  - USB device path (e.g., /dev/bus/usb/003/009)
#                  If omitted, auto-detects download mode device (04e8:685d)
#   test_number  - Run a single test (1-18). If omitted, runs all tests.
#
# Notes:
#   - Device must be in download mode (04e8:685d) for most tests
#   - After each command, device reboots to Android mode (04e8:6860)
#   - Use 'adb reboot download' to return to download mode
#   - Run individual tests: ./test_rodin.sh /dev/bus/usb/003/009 1
#   - Run all tests: ./test_rodin.sh /dev/bus/usb/003/009

set +e  # Don't exit on first failure

RODIN="$(cd "$(dirname "$0")" && pwd)/target/release/rodin"
DEVICE="${1:-}"
TEST_NUM="${2:-}"
PASS=0
FAIL=0
SKIP=0

pass() { echo "  ✅ PASS: $1"; ((PASS++)); }
fail() { echo "  ❌ FAIL: $1"; ((FAIL++)); }
skip() { echo "  ⏭️  SKIP: $1"; ((SKIP++)); }

# Find Samsung device (download mode 04e8:685d or Android mode 04e8:6860)
find_device() {
    local pid="$1"  # 685d or 6860
    local path=$(lsusb 2>/dev/null | grep "04e8:${pid}" | awk '{print $6}' | sed 's/://' | head -1)
    if [ -n "$path" ]; then
        echo "/dev/bus/usb/$(lsusb 2>/dev/null | grep "04e8:${pid}" | awk '{print $2}' | sed 's/://' | head -1)/$path"
    fi
}

wait_for_device() {
    local pid="$1"  # 685d or 6860
    local timeout="${2:-30}"
    local elapsed=0
    while [ $elapsed -lt $timeout ]; do
        local dev=$(find_device "$pid")
        if [ -n "$dev" ]; then
            echo "  Device found: $dev"
            echo "$dev"
            return 0
        fi
        sleep 1
        ((elapsed++))
    done
    echo "  Device not found after ${timeout}s"
    return 1
}

# Check if rodin binary exists
if [ ! -f "$RODIN" ]; then
    echo "  Build rodin first: cargo build --release"
    exit 1
fi

echo "========================================"
echo "  rodin Feature Test Suite"
echo "========================================"
echo ""

# ─── Test 1: list ───────────────────────────────────────────────────────────
run_test_1() {
    echo "[1/18] list - List Samsung USB devices"
    local output=$($RODIN list 2>&1)
    if echo "$output" | grep -qE "(Download|Android|Recovery)"; then
        pass "list shows Samsung devices"
    else
        fail "list doesn't show Samsung devices"
    fi
    echo ""
}

# ─── Test 2: connect ────────────────────────────────────────────────────────
run_test_2() {
    echo "[2/18] connect - Handshake and session"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "connect (no download mode device)"; return; }
    echo "  Device: $DEVICE"
    local output=$($RODIN connect -d "$DEVICE" 2>&1)
    if echo "$output" | grep -q "LOKE"; then
        pass "connect handshake"
    else
        fail "connect handshake"
    fi
    echo ""
}

# ─── Test 3: device-info ────────────────────────────────────────────────────
run_test_3() {
    echo "[3/18] device-info - Dump device information"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "device-info (no download mode device)"; return; }
    local output=$($RODIN device-info -d "$DEVICE" 2>&1)
    if echo "$output" | grep -q "SM-G991"; then
        pass "device-info shows model"
    else
        fail "device-info shows model"
    fi
    echo ""
}

# ─── Test 4: pit ────────────────────────────────────────────────────────────
run_test_4() {
    echo "[4/18] pit - Dump and print PIT table"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "pit (no download mode device)"; return; }
    local output=$($RODIN pit -d "$DEVICE" 2>&1)
    if echo "$output" | grep -q "VBMETA"; then
        pass "pit shows partitions"
    else
        fail "pit shows partitions"
    fi
    echo ""
}

# ─── Test 5: dump-pit ───────────────────────────────────────────────────────
run_test_5() {
    echo "[5/18] dump-pit - Dump PIT to file"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "dump-pit (no download mode device)"; return; }
    local pit_file="/tmp/test_pit.bin"
    local output=$($RODIN dump-pit -d "$DEVICE" "$pit_file" 2>&1)
    if echo "$output" | grep -q "PIT dumped"; then
        if [ -f "$pit_file" ] && [ "$(stat -c%s "$pit_file")" -gt 0 ]; then
            pass "dump-pit creates file"
        else
            fail "dump-pit file is empty"
        fi
    else
        fail "dump-pit command"
    fi
    echo ""
}

# ─── Test 6: session (device-info + pit) ────────────────────────────────────
run_test_6() {
    echo "[6/18] session - Multi-command session (device-info + pit)"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "session (no download mode device)"; return; }
    local output=$($RODIN session -d "$DEVICE" -c device-info -c pit 2>&1)
    if echo "$output" | grep -q "Session closed"; then
        pass "session multi-command"
    else
        fail "session multi-command"
    fi
    echo ""
}

# ─── Test 7: second session (recovery test) ─────────────────────────────────
run_test_7() {
    echo "[7/18] session - Second session after EndSession (recovery test)"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "second session (no download mode device)"; return; }
    local output=$($RODIN session -d "$DEVICE" -c device-info 2>&1)
    if echo "$output" | grep -q "SM-G991"; then
        pass "second session after EndSession"
    else
        fail "second session after EndSession"
    fi
    echo ""
}

# ─── Test 8: flash (small file) ─────────────────────────────────────────────
run_test_8() {
    echo "[8/18] flash - Flash a small file to partition"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "flash (no download mode device)"; return; }
    local flash_file="/home/hunter/Documents/Software/rom/g991u1/firmware/bl_extracted/vbmeta_patched.img"
    if [ ! -f "$flash_file" ]; then
        skip "flash small file (file not found)"
        return
    fi
    local output=$($RODIN flash -d "$DEVICE" --partition VBMETA "$flash_file" 2>&1)
    if echo "$output" | grep -q "Flash complete"; then
        pass "flash small file"
    else
        fail "flash small file"
    fi
    echo ""
}

# ─── Test 9: flash-reboot ───────────────────────────────────────────────────
run_test_9() {
    echo "[9/18] flash-reboot - Flash and reboot"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "flash-reboot (no download mode device)"; return; }
    local flash_file="/home/hunter/Documents/Software/rom/g991u1/firmware/bl_extracted/vbmeta_patched.img"
    if [ ! -f "$flash_file" ]; then
        skip "flash-reboot (file not found)"
        return
    fi
    local output=$($RODIN flash-reboot -d "$DEVICE" --partition VBMETA "$flash_file" 2>&1)
    if echo "$output" | grep -q "Rebooting"; then
        pass "flash-reboot"
        echo "  Waiting for device to reboot..."
        sleep 15
    else
        fail "flash-reboot"
    fi
    echo ""
}

# ─── Test 10: reboot-odin ───────────────────────────────────────────────────
run_test_10() {
    echo "[10/18] reboot-odin - Reboot to download mode via rodin"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "reboot-odin (no download mode device)"; return; }
    local output=$($RODIN reboot-odin -d "$DEVICE" 2>&1)
    if echo "$output" | grep -q "Rebooting"; then
        pass "reboot-odin command"
        echo "  Waiting for device to reboot..."
        sleep 15
    else
        fail "reboot-odin command"
    fi
    echo ""
}

# ─── Test 11: reboot ────────────────────────────────────────────────────────
run_test_11() {
    echo "[11/18] reboot - Reboot device"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "reboot (no download mode device)"; return; }
    local output=$($RODIN reboot -d "$DEVICE" 2>&1)
    if echo "$output" | grep -q "Rebooting"; then
        pass "reboot command"
        echo "  Waiting for device to reboot..."
        sleep 15
    else
        fail "reboot command"
    fi
    echo ""
}

# ─── Test 12: pre-cmd dvif ──────────────────────────────────────────────────
run_test_12() {
    echo "[12/18] pre-cmd dvif - Pre-handshake DVIF command"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "pre-cmd dvif (no download mode device)"; return; }
    local output=$($RODIN pre-cmd -d "$DEVICE" dvif 2>&1)
    if echo "$output" | grep -q "DVIF"; then
        pass "pre-cmd dvif"
    else
        fail "pre-cmd dvif"
    fi
    echo ""
}

# ─── Test 13: pre-cmd reset ─────────────────────────────────────────────────
run_test_13() {
    echo "[13/18] pre-cmd reset - Pre-handshake RESET command"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "pre-cmd reset (no download mode device)"; return; }
    local output=$($RODIN pre-cmd -d "$DEVICE" reset 2>&1)
    if echo "$output" | grep -q "RESET"; then
        pass "pre-cmd reset"
        echo "  Waiting for device to reboot..."
        sleep 15
    else
        fail "pre-cmd reset"
    fi
    echo ""
}

# ─── Test 14: session (flash + reboot-odin) ─────────────────────────────────
run_test_14() {
    echo "[14/18] session - Flash + reboot-odin (atomic)"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "session flash+reboot (no download mode device)"; return; }
    local flash_file="/home/hunter/Documents/Software/rom/g991u1/firmware/bl_extracted/vbmeta_patched.img"
    if [ ! -f "$flash_file" ]; then
        skip "session flash+reboot (file not found)"
        return
    fi
    local output=$($RODIN session -d "$DEVICE" -c "flash?file=$flash_file&partition=VBMETA" -c reboot-odin 2>&1)
    if echo "$output" | grep -q "Session closed"; then
        pass "session flash + reboot-odin"
        echo "  Waiting for device to reboot..."
        sleep 15
    else
        fail "session flash + reboot-odin"
    fi
    echo ""
}

# ─── Test 15: session (options) ─────────────────────────────────────────────
run_test_15() {
    echo "[15/18] session - Set flash options"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "session options (no download mode device)"; return; }
    local output=$($RODIN session -d "$DEVICE" -c "option?name=efsclear&value=true" -c device-info 2>&1)
    if echo "$output" | grep -q "efsclear"; then
        pass "session set options"
    else
        fail "session set options"
    fi
    echo ""
}

# ─── Test 16: options (standalone) ──────────────────────────────────────────
run_test_16() {
    echo "[16/18] options - Set and query flash options"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "options (no download mode device)"; return; }
    local output=$($RODIN options -d "$DEVICE" efsclear true 2>&1)
    if echo "$output" | grep -q "EFS Clear set to true"; then
        pass "options set efsclear"
    else
        fail "options set efsclear"
    fi
    echo ""
}

# ─── Test 17: set-region ────────────────────────────────────────────────────
run_test_17() {
    echo "[17/18] set-region - Set region code"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "set-region (no download mode device)"; return; }
    local output=$($RODIN set-region -d "$DEVICE" XYZ 2>&1)
    if echo "$output" | grep -q "Region code set"; then
        pass "set-region"
    else
        fail "set-region"
    fi
    echo ""
}

# ─── Test 18: raw-write / raw-read ──────────────────────────────────────────
run_test_18() {
    echo "[18/18] raw-write / raw-read - Raw I/O"
    DEVICE="${DEVICE:-$(find_device 685d)}"
    [ -z "$DEVICE" ] && { skip "raw I/O (no download mode device)"; return; }
    local output=$($RODIN raw-write -d "$DEVICE" string "ODIN" 2>&1)
    if echo "$output" | grep -q "Raw write"; then
        pass "raw-write string"
    else
        fail "raw-write string"
    fi
    echo ""
}

# ─── Run tests ──────────────────────────────────────────────────────────────
if [ -n "$TEST_NUM" ]; then
    # Run single test
    case "$TEST_NUM" in
        1)  run_test_1 ;;
        2)  run_test_2 ;;
        3)  run_test_3 ;;
        4)  run_test_4 ;;
        5)  run_test_5 ;;
        6)  run_test_6 ;;
        7)  run_test_7 ;;
        8)  run_test_8 ;;
        9)  run_test_9 ;;
        10) run_test_10 ;;
        11) run_test_11 ;;
        12) run_test_12 ;;
        13) run_test_13 ;;
        14) run_test_14 ;;
        15) run_test_15 ;;
        16) run_test_16 ;;
        17) run_test_17 ;;
        18) run_test_18 ;;
        *)  echo "  Unknown test: $TEST_NUM (valid: 1-18)"; exit 1 ;;
    esac
else
    # Run all tests
    run_test_1
    run_test_2
    run_test_3
    run_test_4
    run_test_5
    run_test_6
    run_test_7
    run_test_8
    run_test_9
    run_test_10
    run_test_11
    run_test_12
    run_test_13
    run_test_14
    run_test_15
    run_test_16
    run_test_17
    run_test_18
fi

echo "========================================"
echo "  Results: $PASS passed, $FAIL failed, $SKIP skipped"
echo "========================================"

if [ "$FAIL" -gt 0 ]; then
    exit 1
fi
