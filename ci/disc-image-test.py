#!/usr/bin/env python3
"""Import from disc, end to end, with a real disc image standing in for a CD-R.

Run by CI (.github/workflows/ci.yml, job "Disc image") on Linux, macOS and
Windows:

    python ci/disc-image-test.py path/to/taper

It makes a show of generated FLAC files with .ffp and .md5 checksum files,
burns it into an ISO 9660 image the way old trading CD-Rs were made (8.3
upper-case names with ;1 version suffixes, no Joliet or Rock Ridge long
names), has the operating system mount the image as a read-only disc
(mount -o loop on Linux, hdiutil on macOS, Mount-DiskImage on Windows),
then checks that:

  * `taper import --list` finds the mounted disc by itself,
  * `taper import` copies the show, gets the long names back from the
    checksum files, and verifies every file, and
  * a disc with a damaged file is caught (MISMATCH, failing exit status).

Mounting needs administrator rights: sudo on Linux, which GitHub's runners
allow without a password; Windows runners run as an administrator. Nothing
here uses a real disc drive or any file other than ones it generates.

Needs pycdlib (pip install pycdlib), only for making the image.
"""

import io
import os
import platform
import shutil
import struct
import subprocess
import sys
import tempfile
import time

import pycdlib

SYSTEM = platform.system()


def wav(path, frames, seed):
    """A CD-quality WAV of deterministic, non-silent noise."""
    x = (seed * 2654435761 + 1) & 0xFFFFFFFF
    data = bytearray()
    for _ in range(frames * 2):
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        data += struct.pack("<h", ((x >> 16) & 0xFFFF) - 32768 >> 3)
    header = b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt "
    header += struct.pack("<IHHIIHH", 16, 1, 2, 44100, 176400, 4, 16)
    header += b"data" + struct.pack("<I", len(data))
    with open(path, "wb") as f:
        f.write(header + data)


def run(cmd, check=True, **kw):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    p = subprocess.run(cmd, capture_output=True, text=True, **kw)
    out = p.stdout + p.stderr
    print(out, flush=True)
    if check and p.returncode != 0:
        sys.exit(f"FAILED (exit {p.returncode}): {' '.join(str(c) for c in cmd)}")
    return p.returncode, out


def make_show(taper, work):
    show = os.path.join(work, "tb2024-05-04")
    os.makedirs(show)
    for i in range(1, 4):
        wav(os.path.join(show, f"tb2024-05-04d1t0{i}.wav"), 44100 + i * 588, i)
    run([taper, "encode", "--ffp", "--md5", show])
    for i in range(1, 4):
        os.remove(os.path.join(show, f"tb2024-05-04d1t0{i}.wav"))
    with open(os.path.join(show, "tb2024-05-04.txt"), "w") as f:
        f.write("Test Band\n2024-05-04\nMade-up Hall, Nowhere\n")
    return show


def make_iso(show, iso_path, damage=False):
    """An ISO 9660 level 1 image: 8.3 names only, as many old burns were."""
    iso = pycdlib.PyCdlib()
    iso.new(interchange_level=1, vol_ident="TB20240504")
    names = {
        "tb2024-05-04d1t01.flac": "TB2024_1.FLA",
        "tb2024-05-04d1t02.flac": "TB2024_2.FLA",
        "tb2024-05-04d1t03.flac": "TB2024_3.FLA",
        "tb2024-05-04.ffp": "TB202405.FFP",
        "tb2024-05-04.md5": "TB202405.MD5",
        "tb2024-05-04.txt": "TB202405.TXT",
    }
    for long, short in names.items():
        with open(os.path.join(show, long), "rb") as f:
            data = f.read()
        if damage and long.endswith("t02.flac"):
            data = bytearray(data)
            data[len(data) // 2] ^= 0xFF
            data = bytes(data)
        iso.add_fp(io.BytesIO(data), len(data), f"/{short};1")
    iso.write(iso_path)
    iso.close()


def mount(iso_path, work, n):
    """Mounts the image read-only and returns (mount point, how to unmount)."""
    if SYSTEM == "Linux":
        point = os.path.join(work, f"mnt{n}")
        os.makedirs(point)
        run(["sudo", "mount", "-o", "loop,ro", iso_path, point])
        return point, ["sudo", "umount", point]
    if SYSTEM == "Darwin":
        point = os.path.join(work, f"mnt{n}")
        os.makedirs(point)
        run(["hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", point, iso_path])
        return point, ["hdiutil", "detach", point]
    if SYSTEM == "Windows":
        run(["powershell", "-NoProfile", "-Command", f"Mount-DiskImage -ImagePath '{iso_path}' -Access ReadOnly | Out-Null"])
        # Windows gives the new volume its drive letter a moment after the
        # mount returns, so ask until it has one.
        ask = f"(Get-DiskImage -ImagePath '{iso_path}' | Get-Volume).DriveLetter"
        letter = ""
        for _ in range(60):
            _, out = run(["powershell", "-NoProfile", "-Command", ask], check=False)
            lines = [line.strip() for line in out.splitlines() if line.strip()]
            if lines and len(lines[-1]) == 1 and lines[-1].isalpha():
                letter = lines[-1]
                point = f"{letter}:\\"
                if os.path.isdir(point):
                    break
            time.sleep(0.5)
        if not letter:
            sys.exit(f"{iso_path} was mounted but never got a drive letter")
        return point, ["powershell", "-NoProfile", "-Command", f"Dismount-DiskImage -ImagePath '{iso_path}'"]
    sys.exit(f"unsupported system {SYSTEM}")


def same_path(a, b):
    return os.path.normcase(os.path.normpath(a)).rstrip("\\/") == os.path.normcase(os.path.normpath(b)).rstrip("\\/")


def main():
    taper = os.path.abspath(sys.argv[1])
    work = tempfile.mkdtemp(prefix="disc-image-")
    env_cfg = os.path.join(work, "config")
    os.environ["TAPERTOOLS_CONFIG_DIR"] = env_cfg
    show = make_show(taper, work)
    good_iso = os.path.join(work, "good.iso")
    bad_iso = os.path.join(work, "bad.iso")
    make_iso(show, good_iso)
    make_iso(show, bad_iso, damage=True)

    # A good disc: found, copied, names restored, verified.
    point, unmount = mount(good_iso, work, 1)
    try:
        print("The disc as the system shows it:", sorted(os.listdir(point)), flush=True)
        _, listed = run([taper, "import", "--list"])
        if not any(same_path(line.split("  ")[0].strip(), point) or point.rstrip("\\/") in line for line in listed.splitlines()):
            sys.exit(f"`taper import --list` didn't find the mounted disc at {point}")
        dest = os.path.join(work, "copied")
        code, out = run([taper, "import", point, "--to", dest], check=False)
        if code != 0:
            sys.exit("importing the good disc failed")
        folders = [d for d in os.listdir(dest) if os.path.isdir(os.path.join(dest, d))]
        if len(folders) != 1:
            sys.exit(f"expected one show folder, got {folders}")
        copied = os.path.join(dest, folders[0])
        have = set(os.listdir(copied))
        print("Copied:", sorted(have), flush=True)
        for i in range(1, 4):
            if f"tb2024-05-04d1t0{i}.flac" not in have:
                sys.exit(f"the long name of track {i} wasn't restored")
        ffp = [f for f in have if f.lower().endswith(".ffp")][0]
        _, out = run([taper, "checksum", "verify", os.path.join(copied, ffp)])
        if "3 OK" not in out:
            sys.exit("the copies don't verify")
    finally:
        run(unmount, check=False)

    # A damaged disc: the bad file is reported and the import fails.
    point, unmount = mount(bad_iso, work, 2)
    try:
        code, out = run([taper, "import", point, "--to", os.path.join(work, "damaged")], check=False)
        if code == 0:
            sys.exit("a disc with a damaged file imported without complaint")
        if "MISMATCH" not in out.upper():
            sys.exit("the damaged file wasn't reported as a MISMATCH")
    finally:
        run(unmount, check=False)

    shutil.rmtree(work, ignore_errors=True)
    print("Disc image test passed.")


if __name__ == "__main__":
    main()
