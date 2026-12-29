#!/usr/bin/env python3
"""Session-level trace validation against models/Detach.tla (#999).

`strop session serve --bridge-log=BASE` writes one wire log per connection
(`BASE.1`, `BASE.2`, ...). This validator groups connection logs by session
base name, maps each connection's wire events onto `models/DetachTrace.tla`
(which extends `models/Detach.tla`), and asks TLC whether the merged session
is a behaviour of `Detach.tla`.

On rejection, it diagnoses the violated DETACH rule(s) (DETACH-3, DETACH-4,
DETACH-5, DETACH-6, DETACH-10) so a broken server fails naming the rule it
broke.

    validate_detach_trace.py [--jar tla2tools.jar | --image IMAGE]
                             [--expect accept|reject] [--expect-rule RULE]
                             LOG...
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
import re
import shutil
import subprocess
import sys
import tempfile

from validate_trace import BadLog, read_log, tla_string

HERE = os.path.dirname(os.path.abspath(__file__))
CONN_RE = re.compile(r"^(.*)\.(\d+)$")


def group_sessions(paths):
    """Group `BASE.1`, `BASE.2`, ... by `BASE`, ordered by connection number."""
    groups = {}
    for path in paths:
        m = CONN_RE.match(path)
        if not m:
            raise BadLog(f"{path}: expected session wire log named BASE.<n>")
        base, num = m.group(1), int(m.group(2))
        groups.setdefault(base, []).append((num, path))
    ordered = {}
    for base, items in sorted(groups.items()):
        items.sort(key=lambda pair: pair[0])
        ordered[base] = [p for _, p in items]
    return ordered


def compatible(server_hello, client_hello):
    s_hi = server_hello["protocol"]
    s_lo = server_hello.get("lowest", s_hi)
    c_hi = client_hello["protocol"]
    c_lo = client_hello.get("lowest", c_hi)
    hi = min(s_hi, c_hi)
    return hi >= s_lo and hi >= c_lo


class ConnTrace:
    """Extracted session-level summary of one connection log `BASE.<n>`."""

    def __init__(self, number, path):
        self.number = number
        self.path = path
        self.ok = False
        self.caps = set()
        self.agreed_detach = False
        self.events = []
        self.raw_frames = []
        self.sent_detach = False
        self.bye_kind = None
        self.input_after_bye = False


def extract_connection(number, path):
    lines = read_log(path)
    ct = ConnTrace(number, path)
    srv_hello = None
    cli_hello = None
    saw_bye = False

    def push_collapsed(ev):
        # Collapse consecutive identical events of the same kind so large typing
        # bursts stay tiny in TLC without dropping any ordering relative to
        # Frame / Close / Detach / Bye / Eof.
        if ev == "Input" and ct.events and ct.events[-1] == "Input":
            return
        if ev == "FrameDiff" and ct.events and ct.events[-1] == "FrameDiff":
            return
        ct.events.append(ev)

    for line in lines:
        kind = line["kind"]
        d = line.get("dir", "recv")
        if kind == "Hello" and d == "send":
            srv_hello = line
        elif kind == "Hello" and d == "recv":
            cli_hello = line
            if srv_hello is None:
                raise BadLog(f"{path}:{line['n']}: recv Hello before send Hello")
            ct.ok = compatible(srv_hello, cli_hello)
            srv_caps = set(srv_hello.get("capabilities", []))
            cli_caps = set(cli_hello.get("capabilities", []))
            ct.caps = cli_caps & {"detach"}
            ct.agreed_detach = "detach" in (srv_caps & cli_caps)
            if ct.ok:
                ct.events.append("Accept")
        elif kind == "Bye" and d == "send":
            bye = line.get("bye")
            ct.bye_kind = bye
            saw_bye = True
            if not ct.ok and bye == "Mismatch":
                ct.events.append("Refuse")
            elif bye == "Detached":
                ct.events.append("ByeDetached")
            elif bye == "Quit":
                ct.events.append("ByeQuit")
            elif bye == "Failed":
                ct.events.append("ByeFailed")
            else:
                raise BadLog(f"{path}:{line['n']}: unexpected Bye kind {bye!r}")
        elif kind == "Frame" and d == "send":
            _, height = line["size"]
            is_full = line["rows"] == height
            ct.raw_frames.append(is_full)
            push_collapsed("FrameFull" if is_full else "FrameDiff")
        elif kind in ("Input", "Focus", "Open", "Resize") and d == "recv":
            if saw_bye:
                ct.input_after_bye = True
            push_collapsed("Input")
        elif kind == "Close" and d == "recv":
            if saw_bye:
                ct.input_after_bye = True
            ct.events.append("Close")
        elif kind == "Detach" and d == "recv":
            if saw_bye:
                ct.input_after_bye = True
            ct.sent_detach = True
            ct.events.append("Detach")
        elif kind == "Eof":
            # Trailing EOF after server already sent Bye is normal socket teardown.
            if not saw_bye and ct.ok:
                ct.events.append("Eof")
        elif kind in ("FrameAck", "ClipboardRead", "ClipboardReply", "SetClipboard",
                      "SetClipboardBegin", "SetClipboardChunk", "SetClipboardCancel",
                      "ClipboardReadCancel", "ClipboardReplyBegin", "ClipboardReplyChunk"):
            continue
        elif kind == "Bye" and d == "recv":
            if not saw_bye and ct.ok:
                ct.events.append("Eof")
        else:
            raise BadLog(f"{path}:{line['n']}: unhandled kind {kind!r}")

    if cli_hello is None:
        raise BadLog(f"{path}: connection never completed Hello")
    return ct


def diagnose_rules(conns):
    """Identify the specific DETACH rules violated by a rejected session trace."""
    rules = []
    for i, c in enumerate(conns):
        if c.raw_frames and not c.raw_frames[0]:
            rules.append(
                f"DETACH-10 (AttachFullFrame): conn {c.number} first frame was a diff"
            )
        if c.sent_detach and not c.agreed_detach and c.bye_kind == "Detached":
            rules.append(
                f"DETACH-4 (DetachNeedsCapability): conn {c.number} detached without agreed capability"
            )
        if c.input_after_bye:
            rules.append(
                f"DETACH-6 (StaleInputNeverApplied): conn {c.number} received input after Bye({c.bye_kind})"
            )
        later_ok = [o for o in conns[i + 1:] if o.ok]
        if c.bye_kind == "Quit" and later_ok:
            rules.append(
                f"DETACH-3 (ByeKindMatches): conn {c.number} got Bye(Quit) while later conn {later_ok[0].number} attached"
            )
        if c.bye_kind == "Detached" and not c.sent_detach and not later_ok:
            later_refused = [o for o in conns[i + 1:] if not o.ok]
            if later_refused:
                rules.append(
                    f"DETACH-5 (RefusedNeverDisplaces): conn {c.number} was displaced by refused conn {later_refused[0].number}"
                )
            else:
                rules.append(
                    f"DETACH-3 (ByeKindMatches): conn {c.number} got Bye(Detached) without Detach or take-over"
                )
    return rules


def write_trace(workdir, conns):
    for name in ("Detach.tla", "DetachTrace.tla"):
        shutil.copy(os.path.join(HERE, name), workdir)

    oks = ", ".join("TRUE" if c.ok else "FALSE" for c in conns)
    caps = ", ".join(
        "{" + ", ".join(tla_string(x) for x in sorted(c.caps)) + "}"
        for c in conns
    )
    evs_lines = []
    for c in conns:
        seq = ", ".join(tla_string(e) for e in c.events)
        evs_lines.append(f"    <<{seq}>>")

    with open(os.path.join(workdir, "DetachTraceMC.tla"), "w") as f:
        f.write("---- MODULE DetachTraceMC ----\nEXTENDS DetachTrace\n")
        f.write(f"MCConnOk == <<{oks}>>\n")
        f.write(f"MCConnCap == <<{caps}>>\n")
        f.write("MCConnEvs == <<\n" + ",\n".join(evs_lines) + "\n>>\n")
        f.write("====\n")

    with open(os.path.join(workdir, "DetachTraceMC.cfg"), "w") as f:
        f.write(f"""SPECIFICATION TraceSpec
CONSTANTS
    MaxConns = {len(conns)}
    MaxInputs = 0
    MaxBg = 0
    OkChoices = {{TRUE, FALSE}}
    CapChoices = {{{{}}, {{"detach"}}}}
    Mut = "None"
    ConnOk <- MCConnOk
    ConnCap <- MCConnCap
    ConnEvs <- MCConnEvs
INVARIANT NotDone
""")


def run_tlc(args, workdir):
    tlc = ["tlc2.TLC", "-cleanup", "-deadlock", "-workers", str(args.workers),
           "-metadir", "states", "-config", "DetachTraceMC.cfg", "DetachTraceMC.tla"]
    if args.image:
        cmd = ["docker", "run", "--rm", "-u", f"{os.getuid()}:{os.getgid()}",
               "-v", f"{workdir}:/work", "-w", "/work", args.image,
               "java", "-Djava.io.tmpdir=/work", "-Xmx3g", "-XX:+UseParallelGC", "-cp", "/tla/tla2tools.jar"] + tlc
    else:
        cmd = ["java", f"-Djava.io.tmpdir={workdir}", "-Xmx3g", "-XX:+UseParallelGC", "-cp", args.jar] + tlc
    p = subprocess.run(cmd, cwd=workdir, capture_output=True, text=True)
    text = p.stdout + p.stderr
    if args.verbose:
        print("\n".join(l for l in text.splitlines() if "states generated" in l or "Finished in" in l))
    if "Invariant NotDone is violated" in text:
        return True, text
    if "Model checking completed. No error has been found" in text:
        return False, text
    raise SystemExit(f"TLC failed:\n{text}")


def validate_session(args, base, paths):
    conns = [extract_connection(i + 1, p) for i, p in enumerate(paths)]
    with tempfile.TemporaryDirectory() as workdir:
        os.chmod(workdir, 0o777)
        write_trace(workdir, conns)
        ok, _ = run_tlc(args, workdir)
    rules = diagnose_rules(conns)
    return ok, conns, rules


def validate_one(args, item):
    base, paths = item
    try:
        ok, conns, rules = validate_session(args, base, paths)
    except BadLog as e:
        return False, f"FAIL {base}: {e}"

    total_evs = sum(len(c.events) for c in conns)
    if args.expect == "accept":
        if ok:
            return True, f"accept {base} ({len(conns)} conns, {total_evs} session events)"
        detail = "; ".join(rules) if rules else "no Detach.tla execution matches"
        return False, f"FAIL {base}: rejected by Detach.tla ({detail})"
    if not ok:
        detail = "; ".join(rules) if rules else "no Detach.tla execution matches"
        if args.expect_rule and args.expect_rule not in detail:
            return False, f"FAIL {base}: rejected, but expected rule {args.expect_rule!r}, got: {detail}"
        return True, f"reject {base} ({detail})"
    return False, f"FAIL {base}: unexpectedly accepted by Detach.tla"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--jar")
    ap.add_argument("--image", help="a docker image with java and /tla/tla2tools.jar")
    ap.add_argument("--expect", choices=["accept", "reject"], default="accept")
    ap.add_argument("--expect-rule", help="substring that must appear in the diagnosed DETACH rule on reject")
    ap.add_argument("--verbose", action="store_true")
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--jobs", type=int, default=min(16, os.cpu_count() or 4))
    ap.add_argument("logs", nargs="+")
    args = ap.parse_args()
    if not args.jar and not args.image:
        ap.error("give --jar or --image")

    try:
        sessions = group_sessions(args.logs)
    except BadLog as e:
        print(f"FAIL: {e}")
        sys.exit(1)

    items = list(sessions.items())
    jobs = max(1, min(args.jobs, len(items)))
    if jobs == 1:
        results = [validate_one(args, item) for item in items]
    else:
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            results = list(pool.map(lambda item: validate_one(args, item), items))

    failed = 0
    for passed, line in results:
        print(line)
        if not passed:
            failed += 1

    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
