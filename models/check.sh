#!/bin/sh
# The model gate (#515, #999, #1196): TLC over models/{Bridge,Clipboard,Detach,Tickets}*.tla.
#
# models/NAME.cfg is a protocol check and must pass. models/mutants/NAME-*.cfg
# carries one `\* expect:` line and must FAIL exactly that way:
#   expect: invariant X   exit 12, "Invariant X is violated", and X the only invariant
#   expect: property X    exit 13, the temporal property X violated, the only property
#   expect: deadlock      exit 11, "Deadlock reached", no invariant, no property
# A parse error, another violation or a pass fails the gate, so each mutant
# calibrates one property: a model that cannot reject its mutant is deleted.
#
#   check.sh /path/to/tla2tools.jar [config...]
#     TLC_WORKERS (default 4)   TLC worker threads per config
#     TLC_JOBS    (default 4 on >=8 CPUs, else 1)  concurrent configs
set -eu
jar=${1:?usage: check.sh /path/to/tla2tools.jar [config...]}
shift
root=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
# TLC writes states and traces beside what it reads: run it on a private copy.
cp -R "$root/." "$work/"
workers=${TLC_WORKERS:-4}
if [ -n "${TLC_JOBS:-}" ]; then
    jobs=$TLC_JOBS
else
    cpus=$(nproc 2>/dev/null || echo 4)
    if [ "$cpus" -ge 8 ]; then jobs=4; else jobs=1; fi
fi

check_one() {
    name=$1
    idx=$2
    module=$(basename "$name" .cfg)
    module=${module%%-*}.tla
    log="$work/job-${idx}.log"
    out="$work/job-${idx}.out"
    jobtmp="$work/tmp-${idx}"
    mkdir -p "$jobtmp"
    start=$(date +%s)
    status=0
    (cd "$work" && java -Djava.io.tmpdir="$jobtmp" -Xmx4g -XX:+UseParallelGC -cp "$jar" tlc2.TLC \
        -cleanup -workers "$workers" -metadir "$work/states-${idx}" -config "$name" "$module") >"$log" 2>&1 || status=$?
    rm -rf "$work/states-${idx}" "$jobtmp"
    secs=$(($(date +%s) - start))
    summary=$(sed -n 's/^\([0-9]*\) states generated, \([0-9]*\) distinct states found.*/\1 generated, \2 distinct/p' "$log" | tail -1)

    fail_one() {
        cat "$log" >"$out"
        echo "FAIL: $1" >>"$out"
        return 1
    }

    case "$name" in
    mutants/*)
        expect=$(sed -n 's/^\\\* expect: //p' "$work/$name")
        kind=${expect%% *}
        what=${expect#* }
        case "$kind" in
        invariant)
            [ "$status" -eq 12 ] && grep -q "Invariant $what is violated" "$log" \
                && [ "$(grep -c '^INVARIANT' "$work/$name")" -eq 1 ] && grep -qx "INVARIANT $what" "$work/$name" \
                || fail_one "$name must violate the invariant $what and nothing else"
            ;;
        property)
            [ "$status" -eq 13 ] && grep -q 'Temporal properties were violated' "$log" \
                && ! grep -q '^INVARIANT' "$work/$name" && grep -qx "PROPERTY $what" "$work/$name" \
                || fail_one "$name must violate the property $what and nothing else"
            ;;
        deadlock)
            [ "$status" -eq 11 ] && grep -q 'Deadlock reached' "$log" \
                && ! grep -q '^INVARIANT\|^PROPERTY' "$work/$name" \
                || fail_one "$name must deadlock"
            ;;
        *) fail_one "$name has no \`\\* expect:\` line" ;;
        esac
        echo "rejected: $name ($expect; $summary; ${secs}s)" >"$out"
        ;;
    *)
        [ "$status" -eq 0 ] && grep -q 'Model checking completed. No error has been found' "$log" \
            || fail_one "$name must pass"
        echo "pass: $name ($summary; ${secs}s)" >"$out"
        ;;
    esac
}

if [ "$#" -gt 0 ]; then
    configs=$*
else
    configs=$(cd "$work" && ls *.cfg mutants/*.cfg)
fi

if [ "$jobs" -le 1 ]; then
    idx=0
    for name in $configs; do
        idx=$((idx + 1))
        if check_one "$name" "$idx"; then
            cat "$work/job-${idx}.out"
        else
            cat "$work/job-${idx}.out" >&2
            exit 1
        fi
    done
    exit 0
fi

# Bounded parallel pool in POSIX sh: launch up to $jobs configs concurrently,
# reporting results in deterministic order and failing if any config failed.
idx=0
pids=""
failed=0
wait_oldest() {
    oldest=${pids%% *}
    pids=${pids#"$oldest"}
    pids=${pids# }
    pid=${oldest%%:*}
    id=${oldest#*:}
    if wait "$pid"; then
        cat "$work/job-${id}.out"
    else
        cat "$work/job-${id}.out" >&2
        failed=1
    fi
}

active=0
for name in $configs; do
    idx=$((idx + 1))
    check_one "$name" "$idx" &
    pids="$pids $!:$idx"
    pids=${pids# }
    active=$((active + 1))
    if [ "$active" -ge "$jobs" ]; then
        wait_oldest
        active=$((active - 1))
    fi
done
while [ -n "$pids" ]; do
    wait_oldest
done
[ "$failed" -eq 0 ]
