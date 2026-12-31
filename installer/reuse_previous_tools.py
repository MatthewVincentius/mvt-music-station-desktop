"""Reuse verified bundled binaries from the previous owner-published installer.
No music, provider API calls or extractor configuration changes.
"""
import argparse
import hashlib
import io
import json
import struct
import zipfile
from pathlib import Path

PREVIOUS_SHA = "526f33d2e5731e5532e49360ee8326e27a4414d14bc0568d16bb3821d82c497d"
TOOLS = ("bin/yt-dlp.exe", "bin/ffmpeg.exe")


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def embedded_payload(path):
    data = path.read_bytes()
    candidates = []
    pos = 0
    while True:
        eocd = data.find(b"PK\x05\x06", pos)
        if eocd < 0:
            break
        pos = eocd + 4
        if eocd + 22 > len(data):
            continue
        _, disk, cdisk, count, total, size, offset, comment = struct.unpack_from(
            "<4s4H2LH", data, eocd)
        start, end = eocd-size-offset, eocd+22+comment
        if (disk or cdisk or count != total or total < 3 or start < 0
                or end > len(data) or data[start:start+4] != b"PK\x03\x04"
                or data[eocd-size:eocd-size+4] != b"PK\x01\x02"):
            continue
        payload = data[start:end]
        try:
            with zipfile.ZipFile(io.BytesIO(payload)) as z:
                if "mvt-music-station.exe" in z.namelist() and all(
                    tool in z.namelist() for tool in TOOLS
                ):
                    candidates.append(payload)
        except zipfile.BadZipFile:
            continue
    if len(candidates) != 1:
        raise ValueError("Expected exactly one installer payload")
    return candidates[0]


def prepare(previous, stage, payload, report):
    assert sha(previous) == PREVIOUS_SHA, "Previous installer SHA mismatch"
    assert (stage / "mvt-music-station.exe").is_file(), "Missing built app"
    assert (stage / "assets").is_dir(), "Missing app assets"
    (stage / "bin").mkdir(exist_ok=True)
    with zipfile.ZipFile(io.BytesIO(embedded_payload(previous))) as z:
        assert z.testzip() is None
        for name in TOOLS:
            target = stage / name
            with z.open(name) as src, target.open("xb") as dst:
                while chunk := src.read(1024 * 1024):
                    dst.write(chunk)
    files = sorted(p for p in stage.rglob("*") if p.is_file())
    with zipfile.ZipFile(payload, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as out:
        for p in files:
            out.write(p, p.relative_to(stage).as_posix())
    hashes = {}
    with zipfile.ZipFile(payload) as z:
        assert z.testzip() is None
        assert set(z.namelist()) == {p.relative_to(stage).as_posix() for p in files}
        for p in files:
            name = p.relative_to(stage).as_posix()
            with z.open(name) as stream:
                packed = hashlib.file_digest(stream, "sha256").hexdigest()
            assert packed == sha(p), name
            hashes[name] = {"size": p.stat().st_size, "sha256": packed}
    report.write_text(json.dumps({
        "previous_tool_installer_sha256": PREVIOUS_SHA,
        "payload_sha256": sha(payload), "payload_files": hashes,
    }, indent=2), encoding="utf-8")


def verify(setup, payload):
    assert hashlib.sha256(embedded_payload(setup)).hexdigest() == sha(payload), (
        "Compiled installer payload does not match verified staged package")
    print("Compiled installer embeds exactly the verified payload")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("prepare")
    for arg in ("previous", "stage", "payload", "report"):
        p.add_argument(arg, type=Path)
    v = sub.add_parser("verify")
    for arg in ("setup", "payload"):
        v.add_argument(arg, type=Path)
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.previous, args.stage, args.payload, args.report)
    else:
        verify(args.setup, args.payload)
