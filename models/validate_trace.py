#!/usr/bin/env python3
"""Trace validation of the bridge (#515, RFC V5).

Checks that `strop --ui-stdio --bridge-log=FILE` logs are behaviours of
models/Bridge.tla. Each log is turned into a sequence of server-visible events,
written as a TLA+ definition, and given to TLC with models/BridgeTrace.tla: TLC
finds the log's events in a run of the model (the log is accepted) or proves
there is none (it is rejected, and the longest accepted prefix is reported).

    validate_trace.py [--jar tla2tools.jar | --image IMAGE] [--expect reject] LOG...

The log format is docs/specs/bridge.md, "The wire log". A key outside the
documented set fails the check: a log never holds content (BRIDGE-15).
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
KEYS = {"n", "dir", "kind", "seq", "size", "rows", "facts", "id", "ok", "bytes",
        "protocol", "lowest", "capabilities", "bye", "transfer", "total"}
BYES = {"Quit", "Detached", "Mismatch", "Failed"}


class BadLog(Exception):
    pass


def read_log(path):
    lines = []
    with open(path) as f:
        for number, text in enumerate(f, 1):
            try:
                line = json.loads(text)
            except ValueError as e:
                raise BadLog(f"{path}:{number}: not JSON: {e}")
            extra = set(line) - KEYS
            if extra:
                raise BadLog(f"{path}:{number}: keys outside the log format: {sorted(extra)}")
            if line.get("n") != number:
                raise BadLog(f"{path}:{number}: n is {line.get('n')}, expected {number}")
            if "kind" not in line or (line["kind"] != "Eof" and line.get("dir") not in ("send", "recv")):
                raise BadLog(f"{path}:{number}: needs kind and dir")
            lines.append(line)
    if not lines:
        raise BadLog(f"{path}: empty")
    return lines


def tla_string(s):
    return json.dumps(s)


class Trace:
    """The server-visible events of a log, and the messages the client sent."""

    def __init__(self):
        self.events = []          # TLA+ records of the model's events, in log order
        self.received = []        # the client's messages, as the model's pipe holds them
        self.eof = False
        self.sizes = {}
        self.frame_bytes = []
        self.hello = {"send": (1, 1), "recv": (1, 1)}
        self.caps = {"send": [], "recv": []}
        self.count = {"Input": 0, "Resize": 0, "Frame": 0, "ClipboardRead": 0, "Close": 0}

    def size_id(self, size):
        return self.sizes.setdefault(tuple(size), len(self.sizes) + 1)

    def add(self, d, kind, attr="0", message=None, wild=False):
        self.events.append(
            f'[d |-> {tla_string(d)}, k |-> {tla_string(kind)}, a |-> {attr}, '
            f'w |-> {"TRUE" if wild else "FALSE"}]')
        if message:
            self.received.append(message)


def events(lines):
    t = Trace()
    for line in lines:
        kind, d = line["kind"], line.get("dir", "recv")
        if kind == "Eof":
            t.add("recv", "Eof")
            t.eof = True
        elif kind == "Hello":
            hi = line["protocol"]
            lo = line.get("lowest", hi)
            caps = "{" + ", ".join(tla_string(c) for c in line.get("capabilities", [])) + "}"
            t.hello[d] = (lo, hi)
            t.caps[d] = list(line.get("capabilities", []))
            t.add(d, "Hello", f"<<{lo}, {hi}, {caps}>>",
                  f'[k |-> "Hello", lo |-> {lo}, hi |-> {hi}, caps |-> {caps}]' if d == "recv" else None)
        elif kind == "Bye":
            bye = line.get("bye")
            if bye is not None and bye not in BYES:
                raise BadLog(f"line {line['n']}: unknown Bye kind {bye}")
            # Protocol 1's Bye has only a reason, never logged: any kind will do.
            t.add(d, "Bye", tla_string(bye or "?"),
                  f'[k |-> "Bye", bk |-> {tla_string(bye or "Quit")}]' if d == "recv" else None,
                  wild=bye is None)
        elif kind == "Frame":
            _, height = line["size"]
            all_rows = "TRUE" if line["rows"] == height else "FALSE"
            facts = "TRUE" if line.get("facts") else "FALSE"
            fbytes = int(line.get("bytes", 0))
            t.frame_bytes.append(fbytes)
            t.add("send", "Frame",
                  f"<<{line['seq']}, {t.size_id(line['size'])}, {all_rows}, {facts}, {fbytes}>>")
            t.count["Frame"] += 1
        elif kind == "FrameAck":
            t.add("recv", "FrameAck", str(line["seq"]),
                  f'[k |-> "FrameAck", seq |-> {line["seq"]}]')
        elif kind == "Resize":
            sid = t.size_id(line["size"])
            t.add("recv", "Resize", str(sid), f'[k |-> "Resize", size |-> {sid}]')
            t.count["Resize"] += 1
        elif kind == "Open":
            t.add("recv", "Open", "0", '[k |-> "Open"]')    # a request: unagreed, it ends the connection
        elif kind in ("Input", "Focus"):
            t.add("recv", "Input", "0", '[k |-> "Input"]')     # a focus change is input to the model
            t.count["Input"] += 1
        elif kind == "Close":
            t.add("recv", "Close", "0", '[k |-> "Close"]')
            t.count["Close"] += 1
        elif kind == "Detach":
            t.add("recv", "Detach", "0", '[k |-> "Detach"]')
        elif kind == "ClipboardRead":
            t.add("send", "ClipboardRead", str(line["id"]))
            t.count["ClipboardRead"] += 1
        elif kind == "ClipboardReply":
            t.add("recv", "ClipboardReply", str(line["id"]),
                  f'[k |-> "ClipboardReply", id |-> {line["id"]}]')
        elif kind == "SetClipboard":
            continue            # a copy has no answer and no state the model keeps
        elif kind in ("SetClipboardBegin", "SetClipboardChunk", "SetClipboardCancel",
                      "ClipboardReadCancel", "ClipboardReplyBegin", "ClipboardReplyChunk"):
            # Chunked clipboard (#408) has its own model, Clipboard.tla. A chunked reply is
            # never logged as a ClipboardReply, so a log that has one is not checked here.
            continue
        else:
            raise BadLog(f"line {line['n']}: unknown kind {kind}")
    return t


def write_trace(workdir, t, upto=None):
    keep = t.events if upto is None else t.events[:upto]
    for name in ("Bridge.tla", "BridgeTrace.tla"):
        shutil.copy(os.path.join(HERE, name), workdir)
    sizes = len(t.sizes) + 1       # one more for the editor's size before any Resize or Frame
    # The client's messages the server read within the prefix, in order.
    wanted = sum(1 for e in keep if '"recv"' in e and '"Eof"' not in e)
    received = t.received[:wanted]
    eof = t.eof and upto is None
    with open(os.path.join(workdir, "TraceMC.tla"), "w") as f:
        f.write("---- MODULE TraceMC ----\nEXTENDS BridgeTrace\n")
        f.write("LogEvents == <<\n    " + ",\n    ".join(keep) + "\n>>\n")
        f.write("MCPreload == <<" + ", ".join(received) + ">>\n")
        f.write(f"MCEof == {'TRUE' if eof else 'FALSE'}\n")
        f.write("MCFrameSeqBytes == <<" + ", ".join(str(b) for b in t.frame_bytes) + ">>\n")
        f.write("MCFrameBytesFor(seq) == IF seq <= Len(MCFrameSeqBytes) THEN {MCFrameSeqBytes[seq]} ELSE {0}\n====\n")
    server, client = t.hello["send"], t.hello["recv"]

    def caps(side):
        return ", ".join(tla_string(c) for c in t.caps[side])
    with open(os.path.join(workdir, "TraceMC.cfg"), "w") as f:
        f.write(f"""SPECIFICATION TraceSpec
CONSTANTS
    Log <- LogEvents
    PreloadC2S <- MCPreload
    InputEof <- MCEof
    FrameBytesFor <- MCFrameBytesFor
    SLows = {{{server[0]}}}
    SHighs = {{{server[1]}}}
    CLows = {{{client[0]}}}
    CHighs = {{{client[1]}}}
    SCaps = {{{caps("send")}}}
    CCaps = {{{caps("recv")}}}
    CapsFixed = TRUE
    Sizes = {{{", ".join(str(i) for i in range(1, sizes + 1))}}}
    CellVals = {{0, 1}}
    PrefixShapes = TRUE
    FrameCap = 8
    ByteBudget = 32768
    FrameSizes = {{0}}
    PipeCap = 8
    OutCap = 2
    InCap = {t.count["Resize"] + t.count["Close"] + 2}
    MaxPaints = {t.count["Frame"] + 1}
    MaxInputs = 0
    MaxResizes = 0
    MaxClip = {t.count["ClipboardRead"]}
    CloseKinds = {{}}
    ConcurrentClient = TRUE
    FaultyClient = FALSE
    ClientMayVanish = FALSE
    CloseMayBeRefused = TRUE
    Tracing = TRUE
    Mut = "None"
INVARIANT NotDone
""")


def run_tlc(args, workdir):
    tlc = ["tlc2.TLC", "-cleanup", "-deadlock", "-workers", str(args.workers), "-metadir", "states",
           "-config", "TraceMC.cfg", "TraceMC.tla"]
    if args.image:
        cmd = ["docker", "run", "--rm", "-u", f"{os.getuid()}:{os.getgid()}", "-v", f"{workdir}:/work", "-w", "/work", args.image,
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


def accepted(args, t, upto=None):
    with tempfile.TemporaryDirectory() as workdir:
        os.chmod(workdir, 0o777)
        write_trace(workdir, t, upto)
        return run_tlc(args, workdir)


def longest_prefix(args, t):
    lo, hi = 0, len(t.events)      # events[:lo] is accepted, events[:hi] is not
    while hi - lo > 1:
        mid = (lo + hi) // 2
        if accepted(args, t, mid)[0]:
            lo = mid
        else:
            hi = mid
    return lo


def validate_one(args, path):
    try:
        lines = read_log(path)
        t = events(lines)
    except BadLog as e:
        return False, f"FAIL {path}: {e}"
    ok, _ = accepted(args, t)
    if ok:
        line = f"{'accepted':9} {path}: {len(lines)} lines, {len(t.events)} events"
    else:
        keep = longest_prefix(args, t)
        line = (
            f"{'rejected':9} {path}: the model forbids event {keep + 1} of {len(t.events)}: "
            f"{t.events[min(keep, len(t.events) - 1)]}"
        )
    return ok == (args.expect == "accept"), line


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--jar")
    ap.add_argument("--image", help="a docker image with java and /tla/tla2tools.jar")
    ap.add_argument("--expect", choices=["accept", "reject"], default="accept")
    ap.add_argument("--verbose", action="store_true")
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--jobs", type=int, default=min(16, os.cpu_count() or 4))
    ap.add_argument("logs", nargs="+")
    args = ap.parse_args()
    if not args.jar and not args.image:
        ap.error("give --jar or --image")
    failed = 0
    jobs = max(1, min(args.jobs, len(args.logs)))
    if jobs == 1:
        results = [validate_one(args, p) for p in args.logs]
    else:
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            results = list(pool.map(lambda p: validate_one(args, p), args.logs))
    for passed, line in results:
        print(line)
        if not passed:
            failed += 1
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
