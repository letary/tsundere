"""Measure and plot tsundere CPU cycles with or without Chisel on Windows x64."""
import argparse
import math
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

from matplotlib.figure import Figure
from matplotlib.patches import Rectangle

ROOT = Path(__file__).resolve().parents[1]
DEFAULT = ROOT / "docs/figures"
sys.path.insert(0, str(ROOT / "bench"))
from article import ROUNDS, measure

ORDER = "intloop particles mandelbrot mat4 mat4struct fib nbody vecmath raysphere".split()
MODES = {"plain": "JS", "typed": "Typed", "jit": "JIT"}
# The order also determines the stacking of segments.
COLORS = {
    "Math & comparisons": "#3758be",
    "Fields & elements": "#007f81",
    "Calls & returns": "#7444a9",
    "Basic operations": "#53677f",
    "Built-ins": "#c25723",
    "Object creation (New*)": "#a93261",
    "Other": "#c2cedc",
    "JIT code": "#457415",
    "JIT runtime calls": "#884820",
    "JIT compilation": "#f4bb36",
}
INK, MUTED, RULE = "#15273f", "#50657b", "#dce4ec"
MODULES = dict(re.findall(
    r"^\s*(\w+)\(\d, .*?=> (\w+)::",
    (ROOT / "crates/core/src/interp/mod.rs").read_text("utf8"), re.M,
))


def category(key):
    kind, op = key.split("/")
    if kind in ("builtin", "native", "fast", "host"):
        return "Built-ins"
    if kind != "op":
        return {"jit": "JIT code", "helper": "JIT runtime calls",
                "compile": "JIT compilation"}.get(kind, "Other")
    if op.startswith("New"):
        return "Object creation (New*)"
    module = MODULES[op]
    if module in ("numbers", "typed", "math", "ops"):
        return "Math & comparisons"
    if module in ("props", "fields", "elems", "elements", "define", "private",
                  "named", "accessors", "poly", "guards"):
        return "Fields & elements"
    if module in ("calls", "classes"):
        return "Calls & returns"
    return "Basic operations" if module == "base" else "Other"


def render(rows, names, limit, title, path):
    height = 134 + len(names) * 84
    fig = Figure(figsize=(11, height / 100), dpi=250, facecolor="white")
    ax = fig.add_axes([0, 0, 1, 1], xlim=(0, 1100), ylim=(height, 0))
    ax.set_axis_off()

    def text(x, y, value, size=11, color=INK, weight="normal", align="left"):
        ax.text(x, y, str(value), fontsize=size, color=color, fontweight=weight,
                ha=align, va="center", fontfamily="DejaVu Sans")

    for i, (label, color) in enumerate(COLORS.items()):
        x, y = (22, 254, 488, 686, 904)[i % 5], 26 + 30 * (i // 5)
        ax.add_patch(Rectangle((x, y - 7), 14, 14, color=color, linewidth=0))
        text(x + 22, y, label)

    left, width = 216, 680
    ax.hlines(79, 22, 1078, colors=RULE, linewidth=0.8)
    text(22, 101, "CPU cycles (millions)", 10.5, MUTED, "bold")
    text(1078, 101, "JIT compile %", 10.5, MUTED, "bold", "right")
    for i in range(7):
        x = left + width * i / 6
        ax.vlines(x, 118, height - 18, colors=RULE, linewidth=0.65, zorder=0)
        text(x, 101, limit * i // 6, 10.5, MUTED, align="center")

    for i, name in enumerate(names):
        y = 134 + i * 84
        text(22, y + 22, name, 12, weight="bold")
        if i:
            ax.hlines(y - 20, 22, 1078, colors=RULE, linewidth=0.7)
        for j, (mode, label) in enumerate(MODES.items()):
            yy = y + j * 22
            text(left - 14, yy, label, 10.5, MUTED, align="right")
            row = rows[name, mode]
            total = row.total()
            x = left
            for key, color in COLORS.items():
                if not row[key]:
                    continue
                w = row[key] * width / limit
                ax.barh(yy, w, height=17, left=x, color=color, linewidth=0)
                x += w
            text(x + 7, yy, round(total), 10.5)
            if mode == "jit":
                share = 100 * row["JIT compilation"] / total
                text(1078, yy, f"{share:.1f}%", 11, "#805600", "bold", "right")
    fig.savefig(path, format="png", dpi=250, metadata={"Title": title})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chisel", type=Path, help="Use the Chisel checkout or executable at this path.")
    parser.add_argument("--output", type=Path, default=DEFAULT, help="Output directory (default: docs/figures).")
    args = parser.parse_args()
    rows = defaultdict(Counter)
    for name, mode, marks in measure(args.chisel):
        for key, cycles in marks.items():
            rows[name, mode][category(key)] += cycles / ROUNDS / 1e6

    names = sorted({name for name, _ in rows}, key=lambda n: (ORDER.index(n) if n in ORDER else len(ORDER), n))
    # Keep the same scale for both runs, expanding only for larger workloads.
    limit = max(1500, math.ceil(max(r.total() for r in rows.values()) / 300) * 300)
    path = args.output / ("chisel.png" if args.chisel else "cycles.png")
    path.parent.mkdir(parents=True, exist_ok=True)
    render(rows, names, limit, "With Chisel" if args.chisel else "Without Chisel", path)
    print(path)


if __name__ == "__main__":
    main()
