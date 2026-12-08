"""Regenerate strop.ico from the square app mark (Python 3 + rsvg-convert)."""
from pathlib import Path
from struct import pack
from subprocess import run
from xml.etree import ElementTree as ET

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[1] / "assets/icon.svg"
SIZES = (16, 20, 24, 30, 32, 36, 40, 48, 64, 256)


def render(n):
    svg = ET.parse(SOURCE).getroot()
    if n <= 24:
        # At tray sizes the cursor is the mark. Give it integer device edges
        # and even width so it sits exactly in the middle at *each* size.
        svg.remove(svg.find("*[@id='letter']"))
        svg.set("viewBox", f"0 0 {n} {n}")
        svg.find("*[@id='tile']").attrib.update(x="0", y="0", width=str(n), height=str(n), rx=str(n // 5))
        width, y = 2 * round(n / 6), n // 5
        svg.find("*[@id='cursor']").attrib.update(x=str((n - width) // 2), y=str(y), width=str(width), height=str(n - y * 2), rx="0")
    return run(["rsvg-convert", "-w", str(n), "-h", str(n)], input=ET.tostring(svg), capture_output=True, check=True).stdout


if __name__ == "__main__":
    entries, images = bytearray(), bytearray()
    for size in SIZES:
        png = render(size)
        offset = 6 + 16 * len(SIZES) + len(images)
        entries.extend(pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), offset))
        images.extend(png)
    (HERE / "strop.ico").write_bytes(pack("<HHH", 0, 1, len(SIZES)) + entries + images)
