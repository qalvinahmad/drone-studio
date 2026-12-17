#!/usr/bin/env python3
"""Compares where SITL drones really flew with the uploaded show.

The station sees only each autopilot's own estimate of its position. With
simulated GPS error that estimate is wrong, and the drone is wrong with it.
This reads every drone's dataflash log in a run of examples/sitl.rs and prints
the deviation from the uploaded track twice: for the simulator's true position
(SIM) and for the autopilot's estimate (POS).

    AP_ROOT=~/ardupilot python3 scripts/sitl_truth.py /tmp/ds-sitl-12345

Uses pymavlink from the ArduPilot checkout. Time zero is taken from the switch
to LAND at the end of the show, so expect about 0.05 s of timing error.
"""
import math
import os
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(os.environ["AP_ROOT"]) / "modules" / "mavlink"))
from pymavlink import DFReader  # noqa: E402

MODE_LAND = 9


def read_track(path):
    b = Path(path).read_bytes()
    _ver, _flags, _idx, k, _c, dur, lat, lon, hdg = struct.unpack_from("<HHiiifiif", b, 4)
    keys = [struct.unpack_from("<7f", b, 40 + i * 28) for i in range(k)]
    return keys, dur, lat * 1e-7, lon * 1e-7, math.radians(hdg)


def hermite(keys, t):
    """Same curve as the onboard player: cubic Hermite between keys."""
    if t <= keys[0][0]:
        return keys[0][1:4]
    for a, b in zip(keys, keys[1:]):
        if a[0] <= t < b[0]:
            h = b[0] - a[0]
            s = (t - a[0]) / h
            s2, s3 = s * s, s * s * s
            w = (2 * s3 - 3 * s2 + 1, s3 - 2 * s2 + s, -2 * s3 + 3 * s2, s3 - s2)
            return tuple(w[0] * a[k] + w[1] * h * a[k + 3] + w[2] * b[k] + w[3] * h * b[k + 3] for k in (1, 2, 3))
    return keys[-1][1:4]


def drone(log, dstr):
    keys, dur, lat0, lon0, hdg = read_track(dstr)
    sn, cs = math.sin(hdg), math.cos(hdg)
    m = DFReader.DFReader_binary(str(log))
    rows = {"SIM": [], "POS": []}
    land = None
    while (msg := m.recv_match(type=["SIM", "POS", "MODE"])) is not None:
        d = msg.to_dict()
        t = d["TimeUS"] / 1e6
        if msg.get_type() == "MODE":
            if d["Mode"] == MODE_LAND and land is None:
                land = t
        else:
            rows[msg.get_type()].append((t, d["Lat"], d["Lng"], d["Alt"]))
    if land is None:
        raise SystemExit(f"{log}: the show never reached LAND")
    t0 = land - dur
    out = {}
    for kind, samples in rows.items():
        ground, errs = None, []
        for t, la, lo, alt in samples:
            st = t - t0
            if st < -3:
                ground = alt
            if 0 <= st <= dur and ground is not None:
                x, y, z = hermite(keys, st)
                n = (la - lat0) * 111319.49
                e = (lo - lon0) * 111319.49 * math.cos(math.radians(lat0))
                dn, de = y * cs - x * sn, y * sn + x * cs
                errs.append(math.sqrt((n - dn) ** 2 + (e - de) ** 2 + ((alt - ground) - z) ** 2))
        out[kind] = (math.sqrt(sum(v * v for v in errs) / len(errs)), max(errs))
    return out


def main():
    run = Path(sys.argv[1])
    for d in sorted(p for p in run.iterdir() if p.is_dir()):
        logs = sorted((d / "logs").glob("*.BIN"))
        if not logs:
            continue
        r = drone(logs[-1], d / "APM" / "show.dstr")
        print(f"drone {int(d.name) + 1:03d}  true RMS {r['SIM'][0]:.2f} m, worst {r['SIM'][1]:.2f} m"
              f"   estimate RMS {r['POS'][0]:.2f} m, worst {r['POS'][1]:.2f} m")


if __name__ == "__main__":
    main()
