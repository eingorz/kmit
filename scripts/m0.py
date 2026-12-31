#!/usr/bin/env python3
"""Milestone 0: kmit against MangoHud on vkcube, then the overlay check.

Run from anywhere; needs one click in the window picker (choose vkcube).
Results go to m0-results/ in the repository.
"""
import glob
import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "m0-results" / time.strftime("%Y%m%d-%H%M%S")
KMIT = ROOT / "target" / "release" / "kmit"
RATES = [60, 120, 180, 0]  # 0 = uncapped, to see the range
PHASE_S = 15
MEASURE = (3.0, 13.0)


def set_limit(limit):
    (OUT / "mangohud.conf").write_text(
        f"fps_limit={limit}\nautostart_log=1\nlog_interval=0\noutput_folder={OUT}\n"
    )


def mangohud_frametimes():
    """Frametimes (ms) in the measured part of the newest MangoHud log."""
    logs = [p for p in glob.glob(f"{OUT}/vkcube_*.csv") if "summary" not in p]
    rows = Path(max(logs, key=os.path.getmtime)).read_text().splitlines()
    head = next(i for i, r in enumerate(rows) if r.startswith("fps,"))
    names = rows[head].split(",")
    ft, elapsed = names.index("frametime"), names.index("elapsed")
    out = []
    for row in rows[head + 1 :]:
        cells = row.split(",")
        try:
            value, at = float(cells[ft]), float(cells[elapsed]) / 1e9
        except (ValueError, IndexError):
            continue
        # MangoHud writes one garbage row (hours long) per log.
        if MEASURE[0] - 1 <= at < MEASURE[1] - 1 and value < 1000:
            out.append(value)
    return out


def summary(frametimes_ms):
    """(average FPS, 1% low FPS)."""
    if not frametimes_ms:
        return (0.0, 0.0)
    worst = sorted(frametimes_ms, reverse=True)[: -(-len(frametimes_ms) // 100)]
    return (
        1000 * len(frametimes_ms) / sum(frametimes_ms),
        1000 * len(worst) / sum(worst),
    )


def read_frames(path):
    return [tuple(map(int, l.split(","))) for l in path.read_text().split()]


def kmit_window(frames, start_ns):
    """Frametimes (ms) and lost frames between the measure marks."""
    lo, hi = start_ns + MEASURE[0] * 1e9, start_ns + MEASURE[1] * 1e9
    part = [f for f in frames if lo <= f[2] < hi]
    times = [(b[0] - a[0]) / 1e6 for a, b in zip(part, part[1:])]
    lost = sum(max(b[1] - a[1] - 1, 0) for a, b in zip(part, part[1:]))
    return times, lost


def cpu_seconds(pid):
    cells = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(cells[11]) + int(cells[12])) / os.sysconf("SC_CLK_TCK")


def rates():
    set_limit(RATES[0])
    env = dict(os.environ, MANGOHUD_CONFIGFILE=str(OUT / "mangohud.conf"))
    env.pop("MANGOHUD_CONFIG", None)
    cube = subprocess.Popen(
        ["mangohud", "vkcube", "--wsi", "wayland", "--present_mode", "1"],
        env=env,
        stdout=(OUT / "vkcube.log").open("w"),
        stderr=subprocess.STDOUT,
    )
    probe = None
    lines = []
    try:
        time.sleep(2)
        print("\n>>> In the system dialog pick the VKCUBE window and share it.")
        print(">>> Then leave it visible (ideally on the 180 Hz monitor) for ~75 s.\n")
        probe = subprocess.Popen(
            [KMIT, "probe", "--log", OUT],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=(OUT / "probe.err").open("w"),
            env=dict(os.environ, PIPEWIRE_DEBUG="2"),
            text=True,
        )

        def pump():
            for line in probe.stdout:
                lines.append(line.rstrip())
                print("  kmit:", line.rstrip())

        threading.Thread(target=pump, daemon=True).start()
        deadline = time.time() + 600
        while not any(l.startswith("format") for l in lines):
            if probe.poll() is not None or time.time() > deadline:
                raise RuntimeError("no stream: picker cancelled or negotiation failed")
            time.sleep(0.2)

        phases = []
        for limit in RATES:
            set_limit(limit)
            start = time.monotonic_ns()
            time.sleep(MEASURE[0])
            cpu0 = cpu_seconds(probe.pid)
            time.sleep(MEASURE[1] - MEASURE[0])
            cpu = (cpu_seconds(probe.pid) - cpu0) / (MEASURE[1] - MEASURE[0])
            time.sleep(PHASE_S - MEASURE[1])
            phases.append((limit, start, mangohud_frametimes(), cpu * 100))

        # Control: Mutter's 60 FPS cap, at 180 FPS.
        set_limit(180)
        probe.stdin.write("control\n")
        probe.stdin.flush()
        control_start = time.monotonic_ns()
        time.sleep(PHASE_S)
    finally:
        cube.terminate()
        if probe:
            try:
                probe.wait(timeout=5)
            except subprocess.TimeoutExpired:
                probe.kill()

    frames = read_frames(OUT / "frames.csv")
    table = [
        next(l for l in lines if l.startswith("format")),
        "",
        "| limit | MangoHud FPS | kmit FPS | error | MangoHud 1% low | kmit 1% low | lost | kmit CPU (1 core) |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for limit, start, mango, cpu in phases:
        times, lost = kmit_window(frames, start)
        (mf, ml), (kf, kl) = summary(mango), summary(times)
        err = f"{100 * (kf / mf - 1):+.2f} %" if mf else "n/a"
        table.append(
            f"| {limit or 'uncapped'} | {mf:.2f} | {kf:.2f} | {err} | {ml:.1f} | {kl:.1f} | {lost} | {cpu:.1f} % |"
        )
    control = OUT / "control.csv"
    if control.exists():
        times, _ = kmit_window(read_frames(control), control_start)
        table += ["", f"Control with maxFramerate 60/1 at limit 180: {summary(times)[0]:.2f} FPS"]
    return table


def overlay():
    print("\n>>> Overlay check: follow the text in the fullscreen window.\n")
    window = subprocess.Popen(
        [sys.executable, "-I", ROOT / "scripts" / "m0_fullscreen.py"],
        stdout=subprocess.PIPE,
        text=True,
    )
    time.sleep(3)
    boxes = subprocess.Popen([KMIT, "overlay-test", "130"])
    out, _ = window.communicate()
    boxes.kill()
    r = json.loads(out.strip().splitlines()[-1])
    return [
        f"Overlay over fullscreen Wayland window: visible = {r['answer']}, "
        f"clicks passed through = {r['clicks_through_box']}, "
        f"window was fullscreen = {r['was_fullscreen']}"
    ]


def main():
    subprocess.run(["cargo", "build", "-q", "--release"], cwd=ROOT, check=True)
    OUT.mkdir(parents=True)
    report = []
    for step in (rates, overlay):
        try:
            report += step() + [""]
        except Exception as e:  # keep the other half of the results
            report += [f"{step.__name__} FAILED: {e!r}", ""]
        (OUT / "results.md").write_text("\n".join(report))
    print("\n" + "\n".join(report))
    print(f"Saved to {OUT / 'results.md'}")


if __name__ == "__main__":
    main()
