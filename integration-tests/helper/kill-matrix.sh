#!/usr/bin/env bash
# Kill matrix: SIGKILL the privileged helper after every step of a session's
# start and end; the cleanup always returns the kernel to baseline.
#
#   ./kill-matrix.sh userns              # no root: lab netns, helper run directly,
#                                        #   cleanup invoked the way ExecStopPost would
#   sudo ./kill-matrix.sh systemd LAN_IF PHONE_IP   # real units on the real host netns
#                                        #   (/etc/routedroid/helper.toml must allow both)
#
# For every crash stage the helper (or client) is SIGKILLed there, cleanup runs,
# and route (every table) / rule / nft / sysctl / proxy ARP / link state is compared with the baseline snapshot.
set -u -o pipefail
MODE=${1:?userns|systemd}
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../lib.sh
source "$HERE/../lib.sh"
# Both binaries come from `cargo build --release -p routedroid-helper --features testing`.
BIN=${BIN:-$HERE/../../host/target/release/routedroid-helper}
CLIENT=${CLIENT:-$HERE/../../host/target/release/routedroid-helper-client}
rig_tmp helper
log() { printf '\n== %s\n' "$*"; }

TUN=phone0
if [[ $MODE == userns ]]; then
    LAN_IF=lan0; PHONE_IP=10.90.0.7
    userns_start || exit 1
    in_ns ip link add $LAN_IF type dummy
    in_ns ip addr add 10.90.0.1/24 dev $LAN_IF
    in_ns ip link set $LAN_IF up
    SOCK=$S/helper.sock; CRASH=$S/crash-at
    printf '[[interface]]\nname = "%s"\nphone_addresses = ["%s/32"]\n' "$LAN_IF" "$PHONE_IP" > "$S/helper.toml"
    HELPER=("${NS[@]}" "$BIN" --state-dir "$S/state" --policy "$S/helper.toml" --crash-file "$CRASH")
    # A killed helper leaves its socket file; wait for the new one, not that.
    start_helper() { rm -f "$SOCK"; "${HELPER[@]}" serve --once --socket "$SOCK" > "$S/helper-$1.log" 2>&1 & HPID=$!; for _ in $(seq 1 30); do [[ -S $SOCK ]] && break; sleep 0.1; done; }
    wait_helper_exit() { for _ in $(seq 1 100); do kill -0 "$HPID" 2>/dev/null || return 0; sleep 0.1; done; return 1; }
    run_cleanup() { "${HELPER[@]}" cleanup >> "$S/cleanup-$1.log" 2>&1; }
    run_check() { "${HELPER[@]}" check >/dev/null 2>&1; }
    kill_helper() { kill -KILL "$HPID" 2>/dev/null || true; }
    snapshot() { in_ns ip -4 route show table all > "$1/route"; in_ns ip -4 rule > "$1/rule"; in_ns nft list ruleset > "$1/nft" 2>/dev/null || true
                 for k in "net.ipv4.conf.$LAN_IF.forwarding" "net.ipv4.conf.$LAN_IF.proxy_arp"; do printf '%s=%s\n' "$k" "$(in_ns sysctl -n "$k")"; done > "$1/sysctl"
                 in_ns ip -4 neigh show proxy > "$1/proxies"
                 in_ns ip -br link | awk '{print $1}' | sort > "$1/links"; }
    cleanup_all() { kill "$NSPID" 2>/dev/null || true; }
else
    [[ $EUID -eq 0 ]] || { echo "systemd mode needs root"; exit 2; }
    LAN_IF=${2:?lan if}; PHONE_IP=${3:?phone ip}
    UNIT=routedroid-helper
    SOCK=/run/routedroid/helper.sock; CRASH=/run/routedroid/crash-at
    CLIENT_USER=${SUDO_USER:-$USER}
    systemctl is-active --quiet "$UNIT.socket" || { echo "$UNIT.socket not active; run host/install.sh"; exit 2; }
    HELPER=("$BIN" --crash-file "$CRASH")
    NS=()
    start_helper() { systemctl reset-failed "$UNIT@*.service" "$UNIT.socket" 2>/dev/null || true; :; }   # socket activation starts it on connect
    # "deactivating" still counts as running: ExecStopPost=cleanup is in flight.
    unit_settled() { [[ -z $(systemctl list-units "$UNIT@*.service" --state=active,activating,deactivating --no-legend --plain) ]]; }
    wait_helper_exit() { for _ in $(seq 1 100); do unit_settled && break; sleep 0.1; done; unit_settled; }
    run_cleanup() { :; }     # ExecStopPost already ran; journalctl shows it
    run_check() { "${HELPER[@]}" check >/dev/null 2>&1; }
    kill_helper() { systemctl kill -s KILL "$UNIT@*.service" 2>/dev/null || true; }
    # Live counters (Docker/firewalld chains) change on their own; compare structure only.
    snapshot() { ip -4 route show table all > "$1/route"; ip -4 rule > "$1/rule"; nft list ruleset 2>/dev/null | sed -E 's/counter packets [0-9]+ bytes [0-9]+/counter/g' > "$1/nft" || true
                 for k in "net.ipv4.conf.$LAN_IF.forwarding" "net.ipv4.conf.$LAN_IF.proxy_arp"; do printf '%s=%s\n' "$k" "$(sysctl -n "$k")"; done > "$1/sysctl"
                 ip -4 neigh show proxy > "$1/proxies"
                 ip -br link | awk '{print $1}' | sort > "$1/links"; }
    cleanup_all() { rm -f "$CRASH"; }
fi
trap 'rm -f "$CRASH" 2>/dev/null; cleanup_all' EXIT

client() { # client NAME args...   (runs as the unprivileged user in systemd mode)
    local name=$1; shift
    local as=()
    # The log is the rig's (root-owned) file; only the client runs as the user.
    [[ $MODE == systemd ]] && as=(sudo -u "$CLIENT_USER")
    "${as[@]}" "$CLIENT" --socket "$SOCK" --lan-if "$LAN_IF" --phone-ip "$PHONE_IP" --tun "$TUN" "$@" > "$S/client-$name.log" 2>&1
}
baseline_ok() { snapshot "$S/after"; diff -r "$S/before" "$S/after" > "$S/diff-$1.txt" && [[ ! -e /sys/class/net/$TUN || $MODE == userns ]]; }
tun_absent() { ! "${NS[@]}" ip link show "$TUN" >/dev/null 2>&1; }

mkdir -p "$S/before" "$S/after"; snapshot "$S/before"
echo "baseline: $(tr '\n' ' ' < "$S/before/sysctl")"

# ---------------------------------------------------------------- happy path
log "happy path: start, 2000 echo requests through the relay, stop"
rm -f "$CRASH"; start_helper happy
client happy --bench 2000 || true
grep -E "STARTED|BENCH|STOPPED" "$S/client-happy.log" || true
check "session started"                 grep -q "^STARTED" "$S/client-happy.log"
check "2000/2000 echo replies via relay" grep -q "replies=2000" "$S/client-happy.log"
check "clean stop acknowledged"         grep -q "^STOPPED" "$S/client-happy.log"
check "helper exited"                   wait_helper_exit
check "nothing left (check passes)"     run_check
check "baseline restored"               baseline_ok happy
check "tun gone"                        tun_absent

# ------------------------------------------------- client dies, helper alive
for stage in after_start during_traffic before_stop; do
    log "client SIGKILL at $stage"
    rm -f "$CRASH"; start_helper "c-$stage"
    client "c-$stage" --bench 400 --hold 1 --crash-at "$stage" || true
    check "helper noticed disconnect and exited" wait_helper_exit
    check "check passes (nothing left)"          run_check
    check "baseline restored"                    baseline_ok "c-$stage"
    check "tun gone"                             tun_absent
done
log "client disconnects without Stop"
rm -f "$CRASH"; start_helper c-nostop
client c-nostop --no-stop || true
check "helper exited"     wait_helper_exit
check "check passes"      run_check
check "baseline restored" baseline_ok c-nostop

# --------------------------------------------- helper dies after every step
STAGES=(recorded applied:{tun,firewall,forwarding,proxy,egress,route} active
    undone:{tun,egress,proxy,forwarding,firewall,lease,record})
for stage in "${STAGES[@]}"; do
    log "helper SIGKILL at $stage"
    echo "$stage" > "$CRASH"; [[ $MODE == systemd ]] && chmod 600 "$CRASH"
    tag="h-${stage//[^A-Za-z0-9_.-]/_}"
    start_helper "$tag"
    client "$tag" --bench 200 --hold 1 || true
    check "helper is gone"                        wait_helper_exit
    rm -f "$CRASH"
    if [[ $MODE == userns ]]; then
        # ExecStopPost stand-in: cleanup must succeed, then check must pass.
        check "cleanup exit 0"                    run_cleanup "$tag"
    fi
    check "check passes (nothing left)"           run_check
    check "baseline restored"                     baseline_ok "$tag"
    check "tun gone"                              tun_absent
    check "client saw the helper vanish"          grep -q 'helper closed' "$S/client-$tag.log"
done

# ------------------------------------- a dead session until the next starts
if [[ $MODE == userns ]]; then
    log "check fails while a dead session remains; the next session sweeps it up"
    echo applied:route > "$CRASH"
    start_helper dead; client dead --hold 1 || true; wait_helper_exit || true; rm -f "$CRASH"
    check "check fails before cleanup"           eval '! run_check'
    start_helper next; client next --bench 20 || true
    check "the next session got its names"       grep -q "^STARTED .*tun=$TUN .*phone_ip=$PHONE_IP" "$S/client-next.log"
    check "helper exited"                        wait_helper_exit
    check "check passes"                         run_check
    check "baseline restored"                    baseline_ok next
fi

echo; rig_end
